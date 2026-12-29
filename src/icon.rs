//! Pencerelerin simgelerini Slint görüntüsüne çevirir.

use std::ffi::c_void;

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, PROPERTYKEY, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF, SIIGBF_CROPTOSQUARE, SIIGBF_ICONONLY};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HRESULT, HSTRING, PWSTR};

/// Boyu öğrenilemeyen simgenin sayılacağı boy.
const USUAL: i32 = 32;
/// Uygulama simgelerinin saklandığı boy; gösterileceği yer kendi boyuna küçültür.
const KEPT: f32 = 48.0;
/// Pencere simgelerinin arayüzdeki boyu.
pub const APP: f32 = 22.0;

type Pixels = SharedPixelBuffer<Rgba8Pixel>;

/// Pencerenin simgesi ve `number`ı.
pub fn of_window(hwnd: HWND, store_app: bool) -> (Face, isize) {
    let own = window_icon(hwnd);
    // Mağaza uygulamalarının penceresi ortak bir çerçeveye ait, simgesi kimliğinden bulunur.
    let from_window = || {
        let pixels = own.and_then(pixels_of)?;
        let most = kept() as u32;
        let given = plate(if pixels.width() > most { shrink(&pixels, most) } else { pixels });
        // Pencerelerin verdiği simge çoğu zaman programın dosyasındakinin küçük ya da
        // kaba bir hali. Aynı simgeyse dosyadaki alınır, rozet taşıyorsa penceredeki kalır.
        let own = exe_path(hwnd).and_then(|path| square(&path, kept(), SIIGBF_ICONONLY, 1)).filter(|file| alike(&given, file));
        Some(Image::from_rgba8_premultiplied(own.unwrap_or(given)))
    };
    let from_app = || app_id(hwnd).and_then(|id| shell_image(&format!("shell:AppsFolder\\{id}")));
    let from_exe = || exe_path(hwnd).and_then(|path| shell_image(&path));
    let image = if store_app { from_app().or_else(from_window) } else { from_window().or_else(from_app) };
    (Face::of(&image.or_else(from_exe).unwrap_or_default()), own.map_or(0, |icon| icon.0 as isize))
}

/// Pencerenin verdiği simgenin numarası, vermiyorsa 0. Değişmediyse simgeyi
/// yeniden çizmeye gerek yoktur.
pub fn number(hwnd: HWND) -> isize {
    window_icon(hwnd).map_or(0, |icon| icon.0 as isize)
}

fn window_icon(hwnd: HWND) -> Option<HICON> {
    let ask = |which: u32| {
        let mut result = 0usize;
        // Yanıt vermeyen uygulama barı bekletmesin.
        let ok = unsafe {
            SendMessageTimeoutW(hwnd, WM_GETICON, WPARAM(which as usize), LPARAM(0), SMTO_ABORTIFHUNG, 60, Some(&mut result))
        };
        (ok.0 != 0 && result != 0).then_some(result)
    };
    let class = |index| Some(unsafe { GetClassLongPtrW(hwnd, index) }).filter(|icon| *icon != 0);
    ask(ICON_BIG)
        .or_else(|| class(GCLP_HICON))
        .or_else(|| ask(ICON_SMALL2))
        .or_else(|| class(GCLP_HICONSM))
        .map(|icon| HICON(icon as *mut c_void))
}

pub fn app_id(hwnd: HWND) -> Option<String> {
    unsafe {
        let store: IPropertyStore = SHGetPropertyStoreForWindow(hwnd).ok()?;
        property(&store, &PKEY_AppUserModel_ID)
    }
}

/// Özelliğin yazı hali; boşsa yoktur.
pub fn property(store: &IPropertyStore, key: &PROPERTYKEY) -> Option<String> {
    unsafe {
        let text = PropVariantToStringAlloc(&store.GetValue(key).ok()?).ok()?;
        let owned = text.to_string().ok();
        CoTaskMemFree(Some(text.0 as *const c_void));
        owned.filter(|t| !t.trim().is_empty())
    }
}

/// Pencerenin söylediği kimlik, yoksa paketinin kimliği.
pub fn any_id(hwnd: HWND) -> Option<String> {
    app_id(hwnd).or_else(|| package_id(hwnd))
}

/// Mağaza paketinden çalışan sürecin kimliği. Penceresi kendi kimliğini
/// söylemeyen uygulamalar (Claude gibi) için.
pub fn package_id(hwnd: HWND) -> Option<String> {
    package_of(crate::apps::process_of(hwnd))
}

pub fn package_of(pid: u32) -> Option<String> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buffer = [0u16; 256];
        let mut len = buffer.len() as u32;
        let result = GetApplicationUserModelId(process, &mut len, Some(PWSTR(buffer.as_mut_ptr())));
        let _ = CloseHandle(process);
        (result.is_ok() && len > 1).then(|| String::from_utf16_lossy(&buffer[..len as usize - 1]))
    }
}

pub fn exe_path(hwnd: HWND) -> Option<String> {
    process_path(crate::apps::process_of(hwnd))
}

pub fn process_path(pid: u32) -> Option<String> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buffer = [0u16; 1024];
        let mut len = buffer.len() as u32;
        let result = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buffer.as_mut_ptr()), &mut len);
        let _ = CloseHandle(process);
        result.ok()?;
        Some(String::from_utf16_lossy(&buffer[..len as usize]))
    }
}

pub fn header(width: i32, height: i32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height, // Satırlar yukarıdan aşağı.
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    }
}

/// Simgelerin saklandığı boy, ekranın noktalarıyla.
pub fn kept() -> i32 {
    (KEPT * scale().max(1.0)).round() as i32
}

fn shell_image(name: &str) -> Option<Image> {
    square(name, kept(), SIIGBF_ICONONLY, 1).map(Image::from_rgba8_premultiplied)
}

/// Dosyanın veya `shell:` adının simgesi. Windows hazır değilse kısa süre bekler;
/// arayüzün iş parçacığından çağrılmaz.
pub fn shell_pixels(name: &str, size: i32) -> Option<Pixels> {
    let pixels = square(name, size, SIIGBF_ICONONLY, 3)?;
    // Büyüğü olmayan simgeyi Windows geniş bir boşluğun ortasına koyar.
    if size > KEPT as i32 && is_lost(&pixels) { square(name, KEPT as i32, SIIGBF_ICONONLY, 3) } else { Some(pixels) }
}

/// Resim dosyasının ortasından kare bir küçük görüntü.
pub fn thumbnail(path: &str, size: i32) -> Option<Pixels> {
    square(path, size, SIIGBF_CROPTOSQUARE, 1)
}

/// `E_PENDING`: kabuk simgeyi henüz hazırlamadı.
const E_PENDING: HRESULT = HRESULT(0x8000_000Au32 as i32);

fn get_image(factory: &IShellItemImageFactory, size: i32, flags: SIIGBF, tries: u32) -> Option<HBITMAP> {
    for attempt in 1..=tries {
        match unsafe { factory.GetImage(SIZE { cx: size, cy: size }, flags) } {
            Ok(bitmap) => return Some(bitmap),
            Err(e) if e.code() == E_PENDING && attempt < tries => std::thread::sleep(std::time::Duration::from_millis(25)),
            Err(_) => return None,
        }
    }
    None
}

fn square(name: &str, size: i32, flags: SIIGBF, tries: u32) -> Option<Pixels> {
    unsafe {
        let factory: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(name), None).ok()?;
        let bitmap = get_image(&factory, size, flags, tries)?;
        let dc = CreateCompatibleDC(None);
        let mut pixels = vec![0u8; (size * size * 4) as usize];
        let mut info = header(size, size);
        let rows = GetDIBits(dc, bitmap, 0, size as u32, Some(pixels.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
        let _ = DeleteDC(dc);
        let _ = DeleteObject(bitmap.into());
        (rows == size).then(|| pixels_from(&pixels, size)).map(|p| if flags == SIIGBF_ICONONLY { plate(p) } else { p })
    }
}

/// Simge siyah ve beyaz zemine çizilir, aradaki fark saydamlığı verir. Böylece
/// saydamlık bilgisi olmayan eski simgeler de doğru çıkar.
///
/// Windows simgeyi başka boyda çizerken noktaları atlar, o yüzden kendi boyunda
/// çizilir; çok küçük olanı ancak tam katına büyütülür.
pub fn pixels_of(icon: HICON) -> Option<Pixels> {
    let real = real_size(icon);
    let size = real * (USUAL + real - 1).div_euclid(real);
    let black = unsafe { draw_on(icon, size, 0x00)? };
    let white = unsafe { draw_on(icon, size, 0xff)? };
    let mut pixels = black;
    for (pixel, white) in pixels.as_chunks_mut::<4>().0.iter_mut().zip(white.as_chunks::<4>().0) {
        pixel[3] = alpha([pixel[0], pixel[1], pixel[2]], [white[0], white[1], white[2]]);
    }
    pixels.iter().any(|b| *b != 0).then(|| pixels_from(&pixels, size))
}

/// Simgenin kendi boyu.
fn real_size(icon: HICON) -> i32 {
    unsafe {
        let mut info = ICONINFO::default();
        if GetIconInfo(icon, &mut info).is_err() {
            return USUAL;
        }
        let shape = if info.hbmColor.is_invalid() { info.hbmMask } else { info.hbmColor };
        let mut map = BITMAP::default();
        let known = GetObjectW(shape.into(), size_of::<BITMAP>() as i32, Some((&raw mut map).cast())) != 0;
        for bitmap in [info.hbmColor, info.hbmMask] {
            if !bitmap.is_invalid() {
                let _ = DeleteObject(bitmap.into());
            }
        }
        if known && (1..=256).contains(&map.bmWidth) { map.bmWidth } else { USUAL }
    }
}

/// Çizim, görüntünün yarısından küçük mü?
fn is_lost(pixels: &Pixels) -> bool {
    let width = pixels.width();
    let far = pixels.as_slice().iter().enumerate().filter(|(_, p)| p.a > 24).map(|(i, _)| {
        let (x, y) = (i as u32 % width, i as u32 / width);
        x.abs_diff(width / 2).max(y.abs_diff(pixels.height() / 2))
    });
    // Windows'un çizdiği ince çerçeve sayılmaz.
    let edge = width / 2 - width / 16;
    far.filter(|far| *far < edge).max().unwrap_or(0) * 4 < width * 3 / 2
}

/// İki görüntü aynı simgenin küçüğü ve büyüğü mü? Köşesindeki bir okunmadı
/// sayısı bile onu başka bir simge yapar.
fn alike(one: &Pixels, other: &Pixels) -> bool {
    let (one, other) = (shrink(one, 12), shrink(other, 12));
    let apart = one.as_slice().iter().zip(other.as_slice()).map(|(a, b)| [(a.r, b.r), (a.g, b.g), (a.b, b.b), (a.a, b.a)].map(|(a, b)| a.abs_diff(b) as u32));
    let (mut sum, mut far) = (0, 0);
    for cell in apart {
        sum += cell.iter().sum::<u32>();
        far += (cell.into_iter().max() > Some(100)) as u32;
    }
    sum / (12 * 12 * 4) < 22 && far < 4
}

fn alpha(on_black: [u8; 3], on_white: [u8; 3]) -> u8 {
    let see_through = (0..3).map(|i| on_white[i].saturating_sub(on_black[i])).max().unwrap_or(0);
    // Çarpılmış renk, saydamlıktan büyük olamaz.
    (255 - see_through).max(on_black.into_iter().max().unwrap_or(0))
}

unsafe fn draw_on(icon: HICON, size: i32, background: u8) -> Option<Vec<u8>> {
    unsafe {
        let dc = CreateCompatibleDC(None);
        let mut bits: *mut c_void = std::ptr::null_mut();
        let pixels = CreateDIBSection(Some(dc), &header(size, size), DIB_RGB_COLORS, &mut bits, None, 0).ok().and_then(|bitmap| {
            let old = SelectObject(dc, bitmap.into());
            let bytes = (size * size * 4) as usize;
            std::ptr::write_bytes(bits.cast::<u8>(), background, bytes);
            let drawn = DrawIconEx(dc, 0, 0, icon, size, size, 0, None, DI_NORMAL);
            let _ = GdiFlush();
            let pixels = std::slice::from_raw_parts(bits.cast::<u8>(), bytes).to_vec();
            SelectObject(dc, old);
            let _ = DeleteObject(bitmap.into());
            drawn.ok().map(|()| pixels)
        });
        let _ = DeleteDC(dc);
        pixels
    }
}

/// Ekranda `width` x `height` nokta tutacak görüntü. Çizici boyu uymayan resimde
/// nokta atlar ya da tekrarlar; bu yüzden arayüzdeki her simge `Photo` ile çizilir,
/// o da resmi buradan ister. Oranı uymayanın ortası alınır.
pub fn sized(image: Image, width: i32, height: i32) -> Image {
    let (Ok(width @ 1..), Ok(height @ 1..)) = (u32::try_from(width), u32::try_from(height)) else { return image };
    match image.to_rgba8_premultiplied() {
        Some(pixels) if pixels.width().min(pixels.height()) > 0 && (pixels.width(), pixels.height()) != (width, height) => Image::from_rgba8_premultiplied(resize(&pixels, width, height)),
        _ => image,
    }
}

/// Görüntünün `size` boyunda duracak hali. Büyütme yapılmaz.
pub fn fit(image: &Image, size: f32) -> Image {
    let size = (size * scale()).round() as u32;
    match image.to_rgba8_premultiplied() {
        Some(pixels) if pixels.width().min(pixels.height()) > size && size > 0 => Image::from_rgba8_premultiplied(shrink(&pixels, size)),
        _ => image.clone(),
    }
}

/// Barda duran simge, yansıması ve rengi.
#[derive(Clone, Default, PartialEq)]
pub struct Face {
    pub icon: Image,
    /// Simgenin aşağı doğru solan yansıması.
    pub mirror: Image,
    pub glow: slint::Color,
}

impl Face {
    pub fn of(image: &Image) -> Self {
        let Some(pixels) = image.to_rgba8_premultiplied().filter(|p| p.width() > 0) else { return Self::default() };
        Self { mirror: mirror(&fit(image, APP)), icon: image.clone(), glow: glow(&pixels) }
    }

    /// Klasörün içindeki ilk dört uygulama.
    pub fn group(icons: &[Image]) -> Self {
        // Tam iki katı: yarıya inerken kenarlar keskin kalır.
        let pixels = group(icons, (APP * scale()).round() as u32 * 2);
        let icon = Image::from_rgba8_premultiplied(pixels.clone());
        Self { glow: glow(&pixels), mirror: mirror(&fit(&icon, APP)), icon }
    }
}

/// Alttaki satırlar ters sırayla, giderek saydam.
fn mirror(icon: &Image) -> Image {
    let Some(pixels) = icon.to_rgba8_premultiplied().filter(|p| p.width() > 0) else { return Image::default() };
    let (width, rows) = (pixels.width() as usize, pixels.height() as usize / 2);
    let mut whole = Pixels::new(width as u32, rows as u32);
    let from = pixels.as_slice().chunks(width).rev();
    for (y, (to, from)) in whole.make_mut_slice().chunks_mut(width).zip(from).enumerate() {
        let share = 0.5 * (1.0 - y as f32 / rows as f32);
        for (to, from) in to.iter_mut().zip(from) {
            let dim = |v: u8| (v as f32 * share) as u8;
            *to = slint::Rgba8Pixel { r: dim(from.r), g: dim(from.g), b: dim(from.b), a: dim(from.a) };
        }
    }
    Image::from_rgba8_premultiplied(whole)
}

/// Simgenin baskın rengi, koyu ve açık zeminde görünecek parlaklıkta.
fn glow(pixels: &Pixels) -> slint::Color {
    let [r, g, b] = tone_of(pixels).glow();
    slint::Color::from_rgb_u8(r, g, b)
}

fn tone_of(pixels: &Pixels) -> crate::palette::Tone {
    crate::palette::from_pixels(pixels.as_slice().iter().filter(|p| p.a > 200).map(|p| [p.r, p.g, p.b]))
}

/// Görüntünün baskın tonu.
pub fn tone(image: &Image) -> crate::palette::Tone {
    image.to_rgba8_premultiplied().map(|pixels| tone_of(&pixels)).unwrap_or_default()
}

/// Plağın adadaki eni ve bir dönüşündeki kare sayısı; `Disc` ile aynı.
const RECORD: f32 = 28.0;
const TURNS: u32 = 48;

/// Kapağı ortasında taşıyan plak, dönüşünün bütün kareleriyle alt alta. Işığın
/// yansıması dönmez: plak döner, lamba yerinde durur.
pub fn record(cover: &Image) -> Image {
    let Some(cover) = cover.to_rgba8_premultiplied().filter(|p| p.width().min(p.height()) > 0) else { return Image::default() };
    let side = (RECORD * scale()).round().max(8.0) as u32;
    let (label, fine) = (0.74, 3);
    let cover = shrink(&cover, ((side as f32 * label).ceil() as u32 * 2).min(cover.width().min(cover.height())));
    let (texels, edge) = (cover.as_slice(), cover.width() as i32);
    // Noktaların içindeki örnekler: merkezden yönü, uzaklığı ve üstüne vuran ışık.
    let mut spots = Vec::with_capacity((side * side * fine * fine) as usize);
    for i in 0..side * side * fine * fine {
        let along = |v: u32| (v as f32 + 0.5) / (side * fine) as f32 * 2.0 - 1.0;
        let (within, at) = (i % (fine * fine), i / (fine * fine));
        let (x, y) = (along(at % side * fine + within % fine), along(at / side * fine + within / fine));
        let shine = (2.0 * (y.atan2(x) - 0.9)).cos().max(0.0).powi(6);
        spots.push((x, y, x.hypot(y), shine));
    }
    let mut whole = Pixels::new(side, side * TURNS);
    for (at, pixel) in whole.make_mut_slice().iter_mut().enumerate() {
        let (turn, at) = (at as u32 / (side * side), at as u32 % (side * side));
        let (sin, cos) = (-(turn as f32) / TURNS as f32 * std::f32::consts::TAU).sin_cos();
        let mut sum = [0f32; 4];
        for (x, y, far, shine) in &spots[(at * fine * fine) as usize..((at + 1) * fine * fine) as usize] {
            let color = if *far > 1.0 {
                continue;
            } else if *far > label {
                // Oluklar: iç içe ince halkalar.
                let groove = ((far - label) * 46.0).sin() * 5.0;
                [24.0 + groove + shine * 84.0; 3]
            } else if *far < 0.09 {
                [14.0; 3]
            } else if *far < 0.14 {
                [208.0; 3]
            } else {
                let texel = |v: f32| (((v / label + 1.0) / 2.0 * edge as f32) as i32).clamp(0, edge - 1);
                let texel = texels[(texel(x * sin + y * cos) * edge + texel(x * cos - y * sin)) as usize];
                [texel.r, texel.g, texel.b].map(|c| c as f32 * (1.0 - shine * 0.16) + shine * 41.0)
            };
            for (sum, c) in sum.iter_mut().zip([color[0], color[1], color[2], 255.0]) {
                *sum += c;
            }
        }
        let [r, g, b, a] = sum.map(|c| (c / (fine * fine) as f32).round() as u8);
        *pixel = Rgba8Pixel { r, g, b, a };
    }
    Image::from_rgba8_premultiplied(whole)
}

/// En çok dört küçük simge, `side` boyunda tek bir simgede.
fn group(icons: &[Image], side: u32) -> Pixels {
    let small = (if icons.len() == 1 { 14.0 } else { 10.0 } / APP * side as f32).round() as u32;
    let mut whole = Pixels::new(side, side);
    for (i, icon) in icons.iter().take(4).enumerate() {
        let Some(pixels) = icon.to_rgba8_premultiplied().filter(|p| p.width() > 0) else { continue };
        let pixels = shrink(&pixels, small);
        let end = side - small;
        let (left, top) = match (icons.len(), i) {
            (1, _) => (end / 2, end / 2),
            (2, i) => (end * i as u32, end / 2),
            (_, i) => (end * (i as u32 % 2), end * (i as u32 / 2)),
        };
        for y in 0..small {
            let to = ((top + y) * side + left) as usize;
            let from = (y * small) as usize;
            whole.make_mut_slice()[to..to + small as usize].copy_from_slice(&pixels.as_slice()[from..from + small as usize]);
        }
    }
    whole
}

fn scale() -> f32 {
    crate::monitors::primary().map_or(1.0, |m| m.scale())
}

fn shrink(from: &Pixels, size: u32) -> Pixels {
    resize(from, size, size)
}

/// Küçültürken alan ortalaması, büyütürken komşu noktaların arası.
fn resize(from: &Pixels, width: u32, height: u32) -> Pixels {
    // Kaynağın, istenen orandaki ortası.
    let step = (from.width() as f32 / width as f32).min(from.height() as f32 / height as f32);
    // Hedef noktanın kapladığı kaynak noktalar ve payları.
    let spans = |size: u32, whole: u32| -> Vec<Vec<(u32, f32)>> {
        let first = ((whole as f32 - size as f32 * step) / 2.0).max(0.0);
        let last = whole as f32 - 1.0;
        let span = |i: u32| {
            if step < 1.0 {
                let at = (first + (i as f32 + 0.5) * step - 0.5).clamp(0.0, last);
                return vec![(at as u32, 1.0 - at.fract()), ((at + 1.0).min(last) as u32, at.fract())];
            }
            let (start, end) = (first + i as f32 * step, (first + (i + 1) as f32 * step).min(whole as f32));
            (start as u32..(end.ceil() as u32).min(whole)).map(|p| (p, end.min(p as f32 + 1.0) - start.max(p as f32))).filter(|(_, share)| *share > 0.001).collect()
        };
        (0..size).map(span).collect()
    };
    let (across, down) = (spans(width, from.width()), spans(height, from.height()));
    let source = from.as_slice();
    let mut to = Pixels::new(width, height);
    for (at, pixel) in to.make_mut_slice().iter_mut().enumerate() {
        let mut sum = [0f32; 4];
        let mut weight = 0f32;
        for (y, share_y) in &down[at / width as usize] {
            for (x, share_x) in &across[at % width as usize] {
                let p = source[(y * from.width() + x) as usize];
                let share = share_x * share_y;
                weight += share;
                for (total, value) in sum.iter_mut().zip([p.r, p.g, p.b, p.a]) {
                    *total += value as f32 * share;
                }
            }
        }
        let [r, g, b, a] = sum.map(|v| (v / weight).round() as u8);
        *pixel = Rgba8Pixel { r, g, b, a };
    }
    to
}

/// Windows bazı simgeleri saydamlığıyla çarpılmış verir, bazılarını çarpılmamış.
/// Rengi saydamlığını aşan bir nokta varsa çarpılmamıştır; öyle çizilirse
/// kenarlarda taşan renkler belirir.
fn pixels_from(bgra: &[u8], size: i32) -> Pixels {
    let pixels = bgra.as_chunks::<4>().0;
    let raw = pixels.iter().any(|&[b, g, r, a]| r.max(g).max(b) > a.saturating_add(2));
    let opaque = raw && pixels.iter().all(|p| p[3] == 0);
    let mut buffer = Pixels::new(size as u32, size as u32);
    for (to, &[b, g, r, a]) in buffer.make_mut_slice().iter_mut().zip(pixels) {
        let a = if opaque { 255 } else { a };
        let by = |c: u8| if raw { ((c as u32 * a as u32 + 127) / 255) as u8 } else { c };
        *to = Rgba8Pixel { r: by(r), g: by(g), b: by(b), a };
    }
    buffer
}

/// Başka yerden hazır gelen simge de her temada görünsün.
pub fn visible(image: Image) -> Image {
    image.to_rgba8_premultiplied().filter(|p| p.width() > 0).map_or(image, |p| Image::from_rgba8_premultiplied(rim(p)))
}

/// Bembeyaz simge açık temada, simsiyah simge koyu temada kaybolur. Öyle olan
/// simgeye yakışan zeminin tonu: beyaza siyah (0), siyaha beyaz (255).
fn ink(pixels: &Pixels) -> Option<u32> {
    let (mut full, mut pale, mut dark) = (0, 0, 0);
    for p in pixels.as_slice().iter().filter(|p| p.a > 128) {
        full += 1;
        pale += (p.r.min(p.g).min(p.b) as u32 * 100 >= p.a as u32 * 88) as usize;
        dark += (p.r.max(p.g).max(p.b) as u32 * 100 <= p.a as u32 * 22) as usize;
    }
    let most = full * 97 / 100;
    if pale > most {
        Some(0)
    } else if dark > most {
        Some(255)
    } else {
        None
    }
}

/// Tek renk uygulama simgesi (ChatGPT'ninki gibi), ters renkte yuvarlak köşeli
/// bir zemine oturur. Gölge, ince çizgilerin arasını doldurup logoyu bozardı.
fn plate(pixels: Pixels) -> Pixels {
    let Some(ink) = ink(&pixels) else { return pixels };
    let side = pixels.width().min(pixels.height());
    let at = |i: usize| (i as u32 % pixels.width(), i as u32 / pixels.width());
    let drawn: Vec<(u32, u32)> = pixels.as_slice().iter().enumerate().filter(|(_, p)| p.a > 24).map(|(i, _)| at(i)).collect();
    // Zaten dolu bir kare olan simgenin kendi zemini vardır.
    if drawn.len() * 10 > pixels.as_slice().len() * 9 || drawn.is_empty() {
        return pixels;
    }
    let ends = |of: fn(&(u32, u32)) -> u32| (drawn.iter().map(of).min().unwrap_or(0), drawn.iter().map(of).max().unwrap_or(0) + 1);
    let ((left, right), (top, bottom)) = (ends(|p| p.0), ends(|p| p.1));
    // Çizimin kendisi, boş kenarları olmadan, bir karenin ortasında.
    let (wide, high) = (right - left, bottom - top);
    let square = wide.max(high);
    let mut mark = Pixels::new(square, square);
    for y in 0..high {
        let to = ((y + (square - high) / 2) * square + (square - wide) / 2) as usize;
        let from = ((top + y) * pixels.width() + left) as usize;
        mark.make_mut_slice()[to..to + wide as usize].copy_from_slice(&pixels.as_slice()[from..from + wide as usize]);
    }
    let size = (side * 74 / 100).clamp(1, square);
    let mark = shrink(&mark, size);
    let mut out = Pixels::new(side, side);
    let (half, radius) = (side as f32 / 2.0, side as f32 * 0.24);
    let start = (side - size) / 2;
    let ground = if ink == 0 { [24u32, 24, 28] } else { [244, 244, 246] };
    for (i, to) in out.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = (i as u32 % side, i as u32 / side);
        // Yuvarlak köşeli karenin kenarına uzaklık; kenar noktaları yarı saydam.
        let far = |v: u32| ((v as f32 + 0.5 - half).abs() - (half - radius)).max(0.0);
        let cover = ((radius - far(x).hypot(far(y)) + 0.5).clamp(0.0, 1.0) * 255.0) as u32;
        let over = if (start..start + size).contains(&x) && (start..start + size).contains(&y) {
            mark.as_slice()[((y - start) * size + x - start) as usize]
        } else {
            Rgba8Pixel::default()
        };
        let mix = |top: u8, ground: u32| (top as u32 + ground * cover / 255 * (255 - over.a as u32) / 255).min(255) as u8;
        *to = Rgba8Pixel { r: mix(over.r, ground[0]), g: mix(over.g, ground[1]), b: mix(over.b, ground[2]), a: mix(over.a, 255) };
    }
    out
}

/// Tepsinin küçük simgelerine zemin sığmaz; tek renk olanın çevresine ters
/// renkte ince bir gölge girer. Kendi zemininde gölge görünmez.
pub fn rim(pixels: Pixels) -> Pixels {
    let Some(ink) = ink(&pixels) else { return pixels };
    let (width, height) = (pixels.width() as usize, pixels.height() as usize);
    let from = pixels.as_slice();
    let reach = (width / 24).max(1);
    let mut out = pixels.clone();
    for (i, to) in out.make_mut_slice().iter_mut().enumerate().filter(|(i, _)| from[*i].a < 255) {
        let (x, y) = (i % width, i / width);
        let rows = y.saturating_sub(reach)..=(y + reach).min(height - 1);
        let near = rows.flat_map(|y| &from[y * width + x.saturating_sub(reach)..=y * width + (x + reach).min(width - 1)]).map(|p| p.a).max().unwrap_or(0);
        let shade = near as u32 * 6 / 10 * (255 - to.a as u32) / 255;
        let add = |c: u8| (c as u32 + shade * ink / 255).min(255) as u8;
        *to = Rgba8Pixel { r: add(to.r), g: add(to.g), b: add(to.b), a: (to.a as u32 + shade).min(255) as u8 };
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn white_icons_get_a_dark_rim_and_colored_ones_stay() {
        let dot = |color: Rgba8Pixel| {
            let mut pixels = Pixels::new(5, 5);
            pixels.make_mut_slice()[12] = color;
            pixels
        };
        let white = rim(dot(Rgba8Pixel::new(255, 255, 255, 255)));
        assert_eq!(white.as_slice()[12], Rgba8Pixel::new(255, 255, 255, 255));
        assert_eq!((white.as_slice()[11], white.as_slice()[0].a), (Rgba8Pixel::new(0, 0, 0, 153), 0));
        assert_eq!(rim(dot(Rgba8Pixel::new(0, 0, 0, 255))).as_slice()[13], Rgba8Pixel::new(153, 153, 153, 153));
        assert_eq!(rim(dot(Rgba8Pixel::new(200, 30, 30, 255))).as_slice()[11].a, 0);
    }

    #[test]
    fn one_colored_app_icons_sit_on_a_plate() {
        let ring = |c: u8| {
            let mut pixels = Pixels::new(48, 48);
            for (i, p) in pixels.make_mut_slice().iter_mut().enumerate() {
                let far = (i as f32 % 48.0 - 23.5).hypot((i / 48) as f32 - 23.5);
                *p = if (16.0..20.0).contains(&far) { Rgba8Pixel::new(c, c, c, 255) } else { Rgba8Pixel::default() };
            }
            pixels
        };
        let middle = 24 * 48 + 24;
        let white = plate(ring(255));
        assert_eq!((white.width(), white.as_slice()[middle]), (48, Rgba8Pixel::new(24, 24, 28, 255)));
        assert_eq!(white.as_slice()[0].a, 0);
        assert!(white.as_slice().iter().any(|p| p.r == 255));
        assert_eq!(plate(ring(0)).as_slice()[middle], Rgba8Pixel::new(244, 244, 246, 255));
        // Renkli simge ve kendi zemini olan simge olduğu gibi kalır.
        assert_eq!(plate(ring(120)).as_slice(), ring(120).as_slice());
        let mut full = Pixels::new(48, 48);
        full.make_mut_slice().fill(Rgba8Pixel::new(255, 255, 255, 255));
        assert_eq!(plate(full.clone()).as_slice(), full.as_slice());
    }

    /// Bu bilgisayardaki uygulama simgeleri, 48 noktalık kareler halinde ham RGBA.
    #[test]
    #[ignore = "gerçek simgeleri dosyaya yazar"]
    fn write_real_icons() {
        let (send, receive) = std::sync::mpsc::channel();
        crate::catalog::programs(move |programs| send.send(programs).unwrap());
        let names = receive.recv().unwrap().into_iter().map(|p| format!("shell:AppsFolder\\{}", p.id)).collect();
        let (send, receive) = std::sync::mpsc::channel();
        crate::catalog::icons(names, move |_, pixels| send.send(pixels).unwrap());
        let bytes: Vec<u8> = receive.iter().flatten().flat_map(|p| p.as_slice().iter().flat_map(|p| [p.r, p.g, p.b, p.a]).collect::<Vec<u8>>()).collect();
        std::fs::write(std::env::var("MWT_OUT").unwrap(), bytes).unwrap();
    }

    #[test]
    fn colors_never_exceed_their_alpha() {
        let first = |bgra: [u8; 4]| pixels_from(&[bgra, [0; 4], [0; 4], [0; 4]].concat(), 2).as_slice()[0];
        assert_eq!(first([255, 100, 0, 128]), Rgba8Pixel { r: 0, g: 50, b: 128, a: 128 });
        assert_eq!(first([60, 100, 0, 128]), Rgba8Pixel { r: 0, g: 100, b: 60, a: 128 });
        assert_eq!(first([60, 100, 0, 0]), Rgba8Pixel { r: 0, g: 100, b: 60, a: 255 });
    }

    #[test]
    fn the_record_turns_and_its_light_stays() {
        let mut cover = Pixels::new(200, 200);
        for (i, p) in cover.make_mut_slice().iter_mut().enumerate() {
            *p = if i < 200 * 100 { Rgba8Pixel { r: 220, g: 20, b: 20, a: 255 } } else { Rgba8Pixel { r: 20, g: 20, b: 220, a: 255 } };
        }
        let disc = record(&Image::from_rgba8_premultiplied(cover)).to_rgba8_premultiplied().unwrap();
        let side = disc.width();
        assert_eq!(disc.height(), side * TURNS);
        let at = |turn: u32, x: u32, y: u32| disc.as_slice()[((turn * side + y) * side + x) as usize];
        // Yarım dönüşte üstteki renk alta iner; köşeler saydam, kenar yerinde kalır.
        let top = side * 3 / 10;
        assert!(at(0, side / 2, top).r > 150 && at(TURNS / 2, side / 2, top).b > 150);
        assert_eq!(at(7, 0, 0).a, 0);
        assert_eq!(at(0, 2, side / 2), at(TURNS / 4, 2, side / 2));
        assert_eq!(record(&Image::default()).size().width, 0);
    }

    #[test]
    fn shrinking_averages_and_crops_the_middle() {
        let mut wide = Pixels::new(8, 4);
        for (i, p) in wide.make_mut_slice().iter_mut().enumerate() {
            let inside = (2..6).contains(&(i % 8));
            *p = Rgba8Pixel { r: if i % 2 == 0 { 200 } else { 100 }, g: if inside { 0 } else { 255 }, b: 9, a: 255 };
        }
        let small = shrink(&wide, 2);
        assert_eq!((small.width(), small.height()), (2, 2));
        assert!(small.as_slice().iter().all(|p| *p == Rgba8Pixel { r: 150, g: 0, b: 9, a: 255 }));
        assert_eq!(shrink(&wide, 3).as_slice()[4].b, 9);
    }

    #[test]
    fn every_size_is_drawn_without_skipping_a_dot() {
        // Tek noktalık çizgiler: nokta atlayan bir küçültme bazılarını yok ederdi.
        let mut lines = Pixels::new(48, 48);
        for (i, p) in lines.make_mut_slice().iter_mut().enumerate() {
            *p = if i % 48 % 4 == 0 { Rgba8Pixel::new(255, 255, 255, 255) } else { Rgba8Pixel::new(0, 0, 0, 255) };
        }
        let source = Image::from_rgba8_premultiplied(lines);
        for size in [16, 20, 22, 28, 30, 33, 47] {
            let small = sized(source.clone(), size, size).to_rgba8_premultiplied().unwrap();
            assert_eq!((small.width(), small.height()), (size as u32, size as u32));
            let light: u32 = small.as_slice()[..size as usize].iter().map(|p| p.r as u32).sum();
            assert!((light as f32 / size as f32 - 63.75).abs() < 2.0, "{size}: {light}");
        }
        // Büyütürken basamak değil geçiş olur.
        let large = sized(source.clone(), 96, 96).to_rgba8_premultiplied().unwrap();
        assert!(large.as_slice()[..96].iter().any(|p| (40..200).contains(&p.r)));
        assert_eq!(sized(source.clone(), 48, 48), source);
        assert_eq!(sized(source.clone(), 0, 5), source);
        let wide = sized(source, 30, 10).to_rgba8_premultiplied().unwrap();
        assert_eq!((wide.width(), wide.height()), (30, 10));
    }

    #[test]
    fn a_small_icon_is_recognised_in_its_larger_copy() {
        let disc = |size: u32, color: Rgba8Pixel, part: f32| {
            let mut pixels = Pixels::new(size, size);
            let half = size as f32 / 2.0;
            for (i, p) in pixels.make_mut_slice().iter_mut().enumerate() {
                let far = ((i as u32 % size) as f32 + 0.5 - half).hypot((i as u32 / size) as f32 + 0.5 - half);
                if far < half * part {
                    *p = color;
                }
            }
            pixels
        };
        let (red, blue) = (Rgba8Pixel::new(220, 30, 30, 255), Rgba8Pixel::new(20, 60, 230, 255));
        assert!(alike(&disc(16, red, 1.0), &disc(48, red, 1.0)));
        assert!(!alike(&disc(16, red, 1.0), &disc(48, blue, 1.0)));
        // Sağ altında rozet olan.
        let mut marked = disc(48, red, 1.0);
        for (i, p) in marked.make_mut_slice().iter_mut().enumerate() {
            if (i % 48) as f32 > 30.0 && i / 48 > 30 {
                *p = Rgba8Pixel::new(250, 250, 250, 255);
            }
        }
        assert!(!alike(&marked, &disc(48, red, 1.0)));
        assert!(is_lost(&disc(96, red, 0.5)) && !is_lost(&disc(96, red, 0.95)));
    }

    #[test]
    fn alpha_comes_from_the_difference_between_backgrounds() {
        assert_eq!(alpha([0, 0, 0], [255, 255, 255]), 0);
        assert_eq!(alpha([10, 200, 30], [10, 200, 30]), 255);
        assert_eq!(alpha([64, 0, 0], [191, 127, 127]), 128);
    }
}
