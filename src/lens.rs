//! Ekrandan renk seçme ve yazı kopyalama. Ekranın o anki görüntüsü dondurulur,
//! seçim onun üstünde yapılır. Yazıyı Windows'un kendi tanıyıcısı bu
//! bilgisayarda okur; görüntü hiçbir yere kaydedilmez ve gönderilmez.

use std::cell::{Cell, RefCell};
use std::error::Error;
use std::time::Duration;

use slint::{ComponentHandle, Image, Rgb8Pixel, SharedPixelBuffer, Timer, TimerMode};
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::Win32::Foundation::{HANDLE, HWND, POINT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

use crate::lang::tr;
use crate::geometry::Rect;
use crate::notice::News;
use crate::widgets::Kind;
use crate::{App, Lens, catalog, clipboard, monitors, on_app, popup, with_app};

/// Açık kutular görüntüye girmesin diye solmaları beklenir.
const SETTLE: Duration = Duration::from_millis(300);
/// Büyütecin gösterdiği karenin kenarı, piksel. Ortası belli olsun diye tek sayı.
const ZOOM: i32 = 11;
/// Bundan küçük seçim yanlışlıkla yapılmıştır.
const LEAST: usize = 6;
/// Tanıyıcı, kenara dayanan küçük yazıları kaçırır.
const FRAME: usize = 24;

type Pixels = SharedPixelBuffer<Rgb8Pixel>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Job {
    Color,
    Text,
}

pub struct LensBox {
    pub ui: Lens,
    hwnd: HWND,
    shot: RefCell<Option<Pixels>>,
    before: Cell<Option<HWND>>,
    timer: Timer,
}

impl LensBox {
    pub async fn new() -> Result<Self, Box<dyn Error>> {
        let ui = Lens::new()?;
        ui.global::<crate::Resize>().on_at(crate::icon::sized);
        let hwnd = popup::hwnd(ui.window()).await?;
        popup::prepare(hwnd, false);
        // Bütün ekranı kaplasa da tam ekran oyun sayılmasın, bar kaçışmasın.
        let _ = unsafe { SetPropW(hwnd, w!("NonRudeHWND"), Some(HANDLE(1 as *mut _))) };
        popup::on_leave(hwnd, || {
            with_app(|app| app.lens.close(false));
        });
        ui.on_moved(|x, y| {
            with_app(|app| app.lens.moved(x, y));
        });
        // Pencere kendi tıklamasının içindeyken gizlenmesin.
        ui.on_picked(|x, y| on_app(move |app| app.lens.picked(app, x, y)));
        ui.on_grabbed(|x, y, width, height| on_app(move |app| app.lens.grabbed([x, y, width, height])));
        ui.on_cancelled(|| on_app(|app| app.lens.close(true)));
        Ok(Self { ui, hwnd, shot: RefCell::default(), before: Cell::default(), timer: Timer::default() })
    }

    pub fn start(&self, app: &App, job: Job) {
        app.close_popups();
        self.timer.start(TimerMode::SingleShot, SETTLE, move || {
            with_app(|app| app.lens.open(app, job));
        });
    }

    fn open(&self, app: &App, job: Job) {
        let screen = all_screens();
        let Some(shot) = capture(screen) else { return crate::log("ekran görüntüsü alınamadı") };
        self.ui.set_picking(job == Job::Color);
        self.ui.set_shot(Image::from_rgb8(shot.clone()));
        let mut pointer = POINT::default();
        let _ = unsafe { GetCursorPos(&mut pointer) };
        let monitor = monitors::at(pointer).area;
        self.shot.replace(Some(shot));
        let aim = |scale: f32| {
            self.ui.set_hint_x(((monitor.left + monitor.right) / 2 - screen.left) as f32 / scale);
            self.ui.set_hint_y((monitor.top - screen.top) as f32 / scale + 24.0);
            self.fit(scale);
            self.moved((pointer.x - screen.left) as f32 / scale, (pointer.y - screen.top) as f32 / scale);
        };
        let scale = app.scale();
        aim(scale);
        popup::place(self.hwnd, screen.left, screen.top);
        if let Err(e) = self.ui.show() {
            crate::log(&format!("mercek açılamadı: {e}"));
        }
        popup::place(self.hwnd, screen.left, screen.top);
        self.before.set(Some(popup::take_keyboard(self.hwnd)));
        // Pencere başka ölçekli bir ekranda açılmış olabilir.
        let own = self.ui.window().scale_factor();
        if own != scale {
            aim(own);
        }
        self.ui.invoke_start();
    }

    /// Görüntünün her pikseli ekranın bir pikseline gelsin.
    fn fit(&self, scale: f32) {
        if let Some(shot) = &*self.shot.borrow() {
            let (width, height) = (shot.width() as f32 / scale, shot.height() as f32 / scale);
            self.ui.set_board_width(width);
            self.ui.set_board_height(height);
            self.ui.window().set_size(slint::LogicalSize::new(width, height));
        }
    }

    /// Penceredeki yerin görüntüdeki karşılığı.
    fn pixel(&self, shot: &Pixels, x: f32, y: f32) -> (i32, i32) {
        let per = |size: u32, board: f32| size as f32 / board.max(1.0);
        ((x * per(shot.width(), self.ui.get_board_width())) as i32, (y * per(shot.height(), self.ui.get_board_height())) as i32)
    }

    pub fn close(&self, give_back: bool) {
        self.timer.stop();
        let before = self.before.take();
        if self.shot.take().is_none() {
            return;
        }
        if let Some(before) = before.filter(|_| give_back) {
            popup::return_keyboard(self.hwnd, before);
        }
        let _ = self.ui.hide();
        // Ekranın kopyası bellekte durmasın.
        self.ui.set_shot(Image::default());
        self.ui.set_zoom(Image::default());
    }

    fn moved(&self, x: f32, y: f32) {
        if !self.ui.get_picking() {
            return;
        }
        if let Some(shot) = &*self.shot.borrow() {
            let (x, y) = self.pixel(shot, x, y);
            let color = at(shot, x, y);
            self.ui.set_zoom(Image::from_rgb8(around(shot, x, y)));
            self.ui.set_code(code(color).into());
            self.ui.set_shade(slint::Color::from_rgb_u8(color.r, color.g, color.b));
        }
    }

    fn picked(&self, app: &App, x: f32, y: f32) {
        let color = self.shot.borrow().as_ref().map(|shot| {
            let (x, y) = self.pixel(shot, x, y);
            at(shot, x, y)
        });
        self.close(true);
        let Some(color) = color else { return };
        let code = code(color);
        if let Err(e) = clipboard::set(&code) {
            return crate::cards::tell(app, tr("Renk kopyalanamadı"), e.message());
        }
        app.tiles.show_color(&code);
        app.notice.show(app, News { glyph: "\u{EF3C}", name: code, detail: tr("Renk kopyalandı").into(), hue: hue(color), ..Default::default() });
    }

    fn grabbed(&self, [x, y, width, height]: [f32; 4]) {
        // Kopyası ucuzdur, pikseller paylaşılır.
        let Some(shot) = self.shot.borrow().clone() else { return };
        let ((x, y), (width, height)) = (self.pixel(&shot, x, y), self.pixel(&shot, width, height));
        let [x, y, width, height] = [x, y, width, height].map(|v| v.max(0) as usize);
        if width < LEAST || height < LEAST {
            return;
        }
        self.close(true);
        catalog::worker(move || {
            let limit = OcrEngine::MaxImageDimension().unwrap_or(u32::MAX) as usize;
            let (pixels, width, height) = part(&shot, x, y, width, height, limit);
            let result = read(&pixels, width, height);
            on_app(move |app| show_text(app, result));
        });
    }
}

fn show_text(app: &App, result: Result<String, String>) {
    let news = |name: &str, detail: String| News { glyph: "\u{E8D2}", name: name.into(), detail, hue: Kind::ReadText.info().hue, ..Default::default() };
    let shown = match result {
        Ok(text) if text.is_empty() => news(tr("Yazı bulunamadı"), tr("Biraz daha geniş bir alan seçmeyi dene").into()),
        Ok(text) => {
            // Ekranda parola okunduysa haberde gösterilmez, Windows'un pano geçmişine de girmez.
            let secret = clipboard::looks_secret(&text) || text.lines().any(clipboard::looks_secret);
            match if secret { clipboard::set_secret(&text) } else { clipboard::set(&text) } {
                Ok(()) if secret => news(tr("Yazı kopyalandı"), String::new()),
                Ok(()) => news(tr("Yazı kopyalandı"), text.lines().next().unwrap_or_default().chars().take(60).collect()),
                Err(e) => news(tr("Yazı kopyalanamadı"), e.message()),
            }
        }
        Err(e) => {
            crate::log(&format!("yazı okunamadı: {e}"));
            news(tr("Yazı okunamadı"), e)
        }
    };
    app.notice.show(app, shown);
}

fn all_screens() -> Rect {
    unsafe {
        let (left, top) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
        Rect { left, top, right: left + GetSystemMetrics(SM_CXVIRTUALSCREEN), bottom: top + GetSystemMetrics(SM_CYVIRTUALSCREEN) }
    }
}

fn capture(area: Rect) -> Option<Pixels> {
    let bgra = grab(area)?;
    let mut pixels = Pixels::new((area.right - area.left) as u32, (area.bottom - area.top) as u32);
    for (to, from) in pixels.make_mut_slice().iter_mut().zip(bgra.as_chunks::<4>().0) {
        *to = Rgb8Pixel::new(from[2], from[1], from[0]);
    }
    Some(pixels)
}

/// Ekranın bir parçasının o anki noktaları: mavi, yeşil, kırmızı ve bir boş bayt.
pub fn grab(area: Rect) -> Option<Vec<u8>> {
    let (width, height) = (area.right - area.left, area.bottom - area.top);
    let mut bgra = vec![0u8; (width.max(0) * height.max(0)) as usize * 4];
    let mut info = crate::icon::header(width, height);
    let done = unsafe {
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, width, height);
        let old = SelectObject(memory, bitmap.into());
        let copied = BitBlt(memory, 0, 0, width, height, Some(screen), area.left, area.top, SRCCOPY).is_ok();
        SelectObject(memory, old);
        let rows = GetDIBits(memory, bitmap, 0, height as u32, Some(bgra.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(memory);
        ReleaseDC(None, screen);
        copied && rows == height
    };
    done.then_some(bgra)
}

/// Dışarı taşan nokta en yakın kenarın rengini verir.
fn at(shot: &Pixels, x: i32, y: i32) -> Rgb8Pixel {
    let (x, y) = (x.clamp(0, shot.width() as i32 - 1), y.clamp(0, shot.height() as i32 - 1));
    shot.as_slice()[(y as u32 * shot.width() + x as u32) as usize]
}

fn around(shot: &Pixels, x: i32, y: i32) -> Pixels {
    let mut zoom = Pixels::new(ZOOM as u32, ZOOM as u32);
    for (i, to) in zoom.make_mut_slice().iter_mut().enumerate() {
        *to = at(shot, x + i as i32 % ZOOM - ZOOM / 2, y + i as i32 / ZOOM - ZOOM / 2);
    }
    zoom
}

fn code(color: Rgb8Pixel) -> String {
    format!("#{:02X}{:02X}{:02X}", color.r, color.g, color.b)
}

fn hue(color: Rgb8Pixel) -> f32 {
    slint::Color::from_rgb_u8(color.r, color.g, color.b).to_hsva().hue
}

/// Seçilen alan, sığıyorsa iki kat büyütülmüş ve çevresi kendi kenar rengiyle doldurulmuş
/// halde (BGRA). Ekran yazıları tanıyıcı için küçüktür.
fn part(shot: &Pixels, x: usize, y: usize, width: usize, height: usize, limit: usize) -> (Vec<u8>, usize, usize) {
    let times = if width.max(height) * 2 + 2 * FRAME > limit { 1 } else { 2 };
    let (wide, high) = (width * times + 2 * FRAME, height * times + 2 * FRAME);
    let mut out = Vec::with_capacity(wide * high * 4);
    let inside = |v: usize, size: usize| (v.saturating_sub(FRAME) / times).min(size - 1);
    for row in 0..high {
        for column in 0..wide {
            let c = at(shot, (x + inside(column, width)) as i32, (y + inside(row, height)) as i32);
            out.extend([c.b, c.g, c.r, 255]);
        }
    }
    (out, wide, high)
}

fn read(bgra: &[u8], width: usize, height: usize) -> Result<String, String> {
    let engine = OcrEngine::TryCreateFromUserProfileLanguages().map_err(|_| tr("Windows'ta yazı tanıma dili kurulu değil").to_owned())?;
    let text = || -> windows::core::Result<String> {
        let writer = DataWriter::new()?;
        writer.WriteBytes(bgra)?;
        let bitmap = SoftwareBitmap::CreateCopyFromBuffer(&writer.DetachBuffer()?, BitmapPixelFormat::Bgra8, width as i32, height as i32)?;
        let result = engine.RecognizeAsync(&bitmap)?.join()?;
        let lines: Vec<String> = result.Lines()?.into_iter().map(|line| line.Text().map(|t| t.to_string_lossy())).collect::<Result<_, _>>()?;
        Ok(lines.join("\r\n"))
    };
    if width.max(height) > OcrEngine::MaxImageDimension().unwrap_or(u32::MAX) as usize {
        return Err(tr("Seçilen alan çok büyük").into());
    }
    text().map_err(|e| e.message())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shot() -> Pixels {
        let mut pixels = Pixels::new(20, 10);
        for (i, p) in pixels.make_mut_slice().iter_mut().enumerate() {
            *p = Rgb8Pixel::new((i % 20) as u8, (i / 20) as u8, 200);
        }
        pixels
    }

    #[test]
    fn the_zoom_is_centred_on_the_pixel() {
        let zoom = around(&shot(), 9, 5);
        assert_eq!(zoom.as_slice()[(ZOOM * ZOOM / 2) as usize], Rgb8Pixel::new(9, 5, 200));
        // Köşede taşan yerler kenarın rengini alır.
        assert_eq!(around(&shot(), 0, 0).as_slice()[0], Rgb8Pixel::new(0, 0, 200));
        assert_eq!(code(Rgb8Pixel::new(255, 7, 171)), "#FF07AB");
    }

    #[test]
    fn the_selected_part_is_doubled_inside_a_frame() {
        let (pixels, width, height) = part(&shot(), 4, 2, 8, 6, 64);
        assert_eq!((width, height, pixels.len()), (64, 60, 64 * 60 * 4));
        let pixel = |x: usize, y: usize| &pixels[(y * width + x) * 4..][..3];
        assert_eq!(pixel(0, 0), [200, 2, 4]);
        assert_eq!(pixel(FRAME + 2, FRAME + 4), [200, 4, 5]);
        assert_eq!(pixel(63, 59), [200, 7, 11]);
        // Tanıyıcının sınırını aşacaksa büyütülmez.
        let (_, width, height) = part(&shot(), 4, 2, 8, 6, 63);
        assert_eq!((width, height), (56, 54));
    }

    /// `MWT_OCR=resim.ppm cargo test ocr -- --ignored --nocapture`
    #[test]
    #[ignore = "verilen resimdeki yazıyı okur"]
    fn ocr() {
        let file = std::fs::read(std::env::var("MWT_OCR").unwrap()).unwrap();
        let mut lines = file.splitn(4, |b| *b == b'\n');
        let mut line = || std::str::from_utf8(lines.next().unwrap()).unwrap().to_owned();
        let (_, size, _) = (line(), line(), line());
        let (width, height) = size.split_once(' ').map(|(w, h)| (w.parse().unwrap(), h.parse().unwrap())).unwrap();
        let mut pixels = Pixels::new(width, height);
        pixels.make_mut_bytes().copy_from_slice(&file[file.len() - (width * height * 3) as usize..]);
        let (part, wide, high) = part(&pixels, 0, 0, width as usize, height as usize, 10_000);
        println!("{:?}", in_worker(move || read(&part, wide, high)));
    }

    fn in_worker<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
        let (send, receive) = std::sync::mpsc::channel();
        catalog::worker(move || send.send(work()).unwrap());
        receive.recv().unwrap()
    }
}
