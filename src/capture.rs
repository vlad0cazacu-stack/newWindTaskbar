//! Alınan ekran görüntüsü adanın yanına uçar; oradan bir sohbete ya da klasöre
//! sürüklenir. Diske ancak sürüklenince ya da açılınca, geçici olarak yazılır.

use std::cell::{Cell, RefCell};
use std::error::Error;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use slint::{ComponentHandle, Image, Timer, TimerMode};
use windows::Win32::Foundation::HWND;

use crate::shot::Shot;
use crate::widgets::Kind;
use crate::{App, Capture, launch, monitors, popup, shelf, with_app};

const WIDTH: f32 = 300.0;
const HEIGHT: f32 = 230.0;
const GAP: f32 = 6.0;
const SHOWN: Duration = Duration::from_secs(8);
const FADE: Duration = Duration::from_millis(210);
/// Ekran görüntüsü alan programlar.
const TOOLS: [&str; 9] =
    ["snippingtool.exe", "screenclippinghost.exe", "screensketch.exe", "sharex.exe", "lightshot.exe", "greenshot.exe", "flameshot.exe", "picpick.exe", "snipaste.exe"];

/// Panodaki resim ekran görüntüsü mü? `owner`: onu koyan program.
pub fn is_screenshot(owner: &str, size: (u32, u32)) -> bool {
    let name = owner.rsplit('\\').next().unwrap_or_default().to_lowercase();
    // PrtScn'yi Windows kendisi koyar: resim ekranın tam boyundadır.
    TOOLS.contains(&name.as_str()) || (owner.is_empty() || name == "explorer.exe") && fills_a_screen(size)
}

fn fills_a_screen((width, height): (u32, u32)) -> bool {
    let all = monitors::all();
    let whole = |r: crate::geometry::Rect| ((r.right - r.left) as u32, (r.bottom - r.top) as u32) == (width, height);
    let edge = |of: fn(&crate::geometry::Rect) -> i32| all.iter().map(|m| of(&m.area)).collect::<Vec<_>>();
    let together = crate::geometry::Rect {
        left: edge(|r| r.left).into_iter().min().unwrap_or_default(),
        top: edge(|r| r.top).into_iter().min().unwrap_or_default(),
        right: edge(|r| r.right).into_iter().max().unwrap_or_default(),
        bottom: edge(|r| r.bottom).into_iter().max().unwrap_or_default(),
    };
    whole(together) || all.iter().any(|m| whole(m.area))
}

pub struct CaptureBox {
    pub ui: Capture,
    hwnd: HWND,
    shot: RefCell<Option<Arc<Shot>>>,
    /// Diske yazıldıysa dosyası.
    file: RefCell<Option<PathBuf>>,
    held: Cell<bool>,
    timer: Timer,
}

impl CaptureBox {
    pub async fn new() -> Result<Self, Box<dyn Error>> {
        let ui = Capture::new()?;
        ui.global::<crate::Resize>().on_at(crate::icon::sized);
        let hwnd = popup::hwnd(ui.window()).await?;
        popup::prepare(hwnd, false);
        crate::glass::watch(hwnd, &ui);
        ui.on_hovered(|on| _ = with_app(|app| app.capture.hovered(on)));
        ui.on_dragged(|| crate::on_app(|app| app.capture.drag()));
        ui.on_chosen(|| {
            crate::on_app(|app| {
                if let Some(path) = app.capture.path() {
                    app.capture.close();
                    launch(&path);
                }
            });
        });
        ui.on_dismissed(|| _ = with_app(|app| app.capture.close()));
        crate::catalog::worker(tidy);
        Ok(Self { ui, hwnd, shot: RefCell::default(), file: RefCell::default(), held: Cell::default(), timer: Timer::default() })
    }

    pub fn show(&self, app: &App, shot: Arc<Shot>) {
        if app.here().is_fullscreen() || self.held.get() {
            return;
        }
        self.ui.set_picture(Image::from_rgba8(shot.thumb.clone()));
        self.shot.replace(Some(shot));
        self.file.take();
        let center = app.board.center_of(Kind::Island).unwrap_or(app.bar_length() / 2.0);
        let spot = app.beside(center, (WIDTH, HEIGHT), GAP);
        self.ui.set_at_top(spot.from_top);
        popup::place(self.hwnd, spot.x, spot.y);
        popup::show_quietly(self.hwnd);
        if let Err(e) = self.ui.show() {
            return crate::log(&format!("ekran görüntüsü gösterilemedi: {e}"));
        }
        self.ui.set_open(true);
        self.wait();
    }

    fn wait(&self) {
        self.timer.start(TimerMode::SingleShot, SHOWN, || _ = with_app(|app| app.capture.close()));
    }

    /// Fare üstündeyken gitmez.
    fn hovered(&self, on: bool) {
        if self.ui.get_open() && !self.held.get() {
            if on { self.timer.stop() } else { self.wait() }
        }
    }

    pub fn close(&self) {
        if !self.ui.get_open() {
            return;
        }
        self.ui.set_open(false);
        self.timer.start(TimerMode::SingleShot, FADE, || {
            with_app(|app| {
                let capture = &app.capture;
                let _ = capture.ui.hide();
                capture.ui.set_picture(Image::default());
                capture.shot.take();
            });
        });
    }

    /// Görüntünün dosyası; ilk gerektiğinde yazılır.
    fn path(&self) -> Option<String> {
        if self.file.borrow().is_none() {
            let shot = self.shot.borrow().clone()?;
            let path = folder().join(trf!("Ekran görüntüsü {}.png", stamp()));
            let written = std::fs::create_dir_all(folder()).and_then(|()| std::fs::write(&path, &shot.png));
            if let Err(e) = written {
                crate::log(&format!("ekran görüntüsü yazılamadı: {e}"));
                return None;
            }
            self.file.replace(Some(path));
        }
        self.file.borrow().as_ref().map(|p| p.to_string_lossy().into_owned())
    }

    /// Bırakılana kadar dönmez.
    fn drag(&self) {
        let Some(path) = self.path() else { return };
        self.timer.stop();
        self.held.set(true);
        let dropped = shelf::drag_out(self.hwnd, self.ui.window(), &path);
        self.held.set(false);
        if dropped { self.close() } else { self.wait() }
    }
}

fn stamp() -> String {
    let now = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    let (day, time) = (format!("{}-{:02}-{:02}", now.wYear, now.wMonth, now.wDay), format!("{:02}.{:02}.{:02}", now.wHour, now.wMinute, now.wSecond));
    format!("{day} {time}.{:03}", now.wMilliseconds)
}

fn folder() -> PathBuf {
    // Store paketinin geçici klasörünü öteki programlar göremez.
    if crate::packaged::on()
        && let Ok(dir) = crate::config::dir()
    {
        return dir.join("captures");
    }
    std::env::temp_dir().join("mWT")
}

/// Önceki açılıştan kalan geçici görüntüler. Bırakılan uygulama dosyayı çoktan
/// almıştır; yine de bir gün beklenir.
fn tidy() {
    let Ok(files) = std::fs::read_dir(folder()) else { return };
    for file in files.flatten() {
        let old = file.metadata().and_then(|m| m.modified()).is_ok_and(|at| at.elapsed().is_ok_and(|age| age > Duration::from_secs(86_400)));
        if old && file.path().extension().is_some_and(|e| e == "png") {
            let _ = std::fs::remove_file(file.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copied_pictures_are_not_mistaken_for_screenshots() {
        assert!(is_screenshot("C:\\Program Files\\WindowsApps\\X\\SnippingTool.exe", (300, 200)));
        let screen = monitors::primary().unwrap().area;
        let size = ((screen.right - screen.left) as u32, (screen.bottom - screen.top) as u32);
        assert!(is_screenshot("", size) && !is_screenshot("", (301, 200)));
        assert!(!is_screenshot("C:\\chrome.exe", size));
    }
}
