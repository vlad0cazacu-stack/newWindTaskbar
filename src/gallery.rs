//! Bütün ekranları pencere açmadan, örnek verilerle dosyaya çizer. Tasarımı
//! görmek için: `MWT_GALLERY=klasör cargo test gallery -- --ignored`

use std::path::PathBuf;
use std::rc::Rc;

use slint::platform::software_renderer::{MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType};
use slint::platform::{Platform, WindowAdapter};
use slint::{ComponentHandle, Global, Image, PhysicalSize, PlatformError, Rgba8Pixel, SharedPixelBuffer};

use crate::cards::{list, words};
use crate::layout::Kind;
use crate::widgets::{Card, GROUPS};
use crate::*;

struct Paper;

thread_local!(static LAST: std::cell::RefCell<Option<Rc<MinimalSoftwareWindow>>> = const { std::cell::RefCell::new(None) });

impl Platform for Paper {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        LAST.set(Some(window.clone()));
        Ok(window)
    }

    fn duration_since_start(&self) -> Duration {
        // Bütün geçişler bitmiş görünsün.
        thread_local!(static AT: Cell<u64> = const { Cell::new(0) });
        AT.set(AT.get() + 2000);
        Duration::from_millis(AT.get())
    }
}

fn icon(r: u8, g: u8, b: u8) -> Image {
    let mut pixels = SharedPixelBuffer::<Rgba8Pixel>::new(48, 48);
    for (i, p) in pixels.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = ((i % 48) as i32 - 24, (i / 48) as i32 - 24);
        let inside = x.abs().max(y.abs()) < 21 && x * x + y * y < 700;
        *p = Rgba8Pixel::new(r, g, b, if inside { 255 } else { 0 });
    }
    Image::from_rgba8(pixels)
}

/// Örnek albüm kapağı: iki tonlu zemin, açık bir güneş.
fn album(r: u8, g: u8, b: u8) -> Image {
    let mut pixels = SharedPixelBuffer::<Rgba8Pixel>::new(160, 160);
    for (i, p) in pixels.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = ((i % 160) as i32, (i / 160) as i32);
        let sun = (x - 104).pow(2) + (y - 56).pow(2) < 900;
        let dim = |c: u8| if x + 2 * y > 230 { c / 3 } else { c };
        *p = if sun { Rgba8Pixel::new(250, 236, 200, 255) } else { Rgba8Pixel::new(dim(r), dim(g), dim(b), 255) };
    }
    Image::from_rgba8(pixels)
}

fn play(data: &Data<'_>, cover: Image) {
    data.set_media_record(crate::icon::record(&cover));
    data.set_media_hue(crate::icon::tone(&cover).hue().unwrap_or(-1.0));
}

/// Çizgili bir duvar kağıdı: camın ne yaptığı çizgilerde görünür.
fn wall(x: u32, y: u32) -> [u8; 4] {
    let line = (x + y) % 60 < 14;
    let [r, g, b] = [70 + x * 120 / 1920, 92 + (x / 9) % 90, 150 - x * 60 / 1920].map(|c| if line { c + 70 } else { c } as u8);
    [b, g, r, 0]
}

fn shoot(name: &str, width: u32, height: u32, show: impl Fn()) {
    let window = LAST.with_borrow(|w| w.clone()).unwrap();
    window.set_size(PhysicalSize::new(width, height));
    show();
    let mut pixels = vec![PremultipliedRgbaColor::default(); (width * height) as usize];
    // İkinci çizimde yerleşim ve geçişler oturmuş olur.
    for _ in 0..4 {
        slint::platform::update_timers_and_animations();
        window.request_redraw();
        pixels.fill(PremultipliedRgbaColor::default());
        window.draw_if_needed(|r| {
            r.render(&mut pixels, width as usize);
        });
    }
    let mut out = format!("P6\n{width} {height}\n255\n").into_bytes();
    for (i, p) in pixels.iter().enumerate() {
        // Arkada duvar kağıdı varmış gibi yumuşak bir geçiş.
        let (x, y) = (i as u32 % width, i as u32 / width);
        let striped = name.starts_with("stil-");
        let back = if striped { let [b, g, r, _] = wall(x, y + 44); [r, g, b].map(u32::from) } else { [70 + x * 60 / width, 92 + y * 50 / height, 110 + (x + y) * 40 / (width + height)] };
        for (c, b) in [p.red, p.green, p.blue].into_iter().zip(back) {
            out.push((c as u32 + b * (255 - p.alpha as u32) / 255).min(255) as u8);
        }
    }
    let folder = PathBuf::from(std::env::var("MWT_GALLERY").expect("MWT_GALLERY"));
    std::fs::write(folder.join(format!("{name}.ppm")), out).unwrap();
}

/// Küçük ekranda kalan yere sığmış hali.
macro_rules! small {
    ($ui:expr, $name:expr, $width:expr, $height:expr) => {{
        $ui.set_space_width($width as f32);
        $ui.set_space_height($height as f32);
        shoot($name, $width, $height, || $ui.show().unwrap());
    }};
}

fn line(glyph: &str, title: &str, detail: &str, value: &str, share: f32) -> Line {
    Line { glyph: glyph.into(), title: title.into(), detail: detail.into(), value: value.into(), share, ..Default::default() }
}

/// `MWT_TEMA=paper` gibi bir ortam değişkeniyle başka bir tema denenir.
fn tint(theme: Theme<'_>) {
    let text = std::env::var("MWT_TEMA").map(|t| format!("theme = \"{t}\"")).unwrap_or_default();
    let config = Config { height: 40, ..Config::parse(&text).unwrap() };
    if config.theme.is_glass() {
        // Arkada renkli bir masaüstü ve beyaz bir pencere varmış gibi.
        let area = crate::geometry::Rect { left: 0, top: 0, right: 1920, bottom: 1100 };
        let light = config.theme.colors(Tone::default(), false).light;
        crate::glass::sample(&theme, area, light);
    }
    paint(theme, &config, config.accent.apply(config.theme.colors(Tone { h: 0.62, accent_s: 0.7, surface_s: 0.16 }, false)));
}

fn data(data: Data<'_>) {
    data.set_time("18:21".into());
    data.set_long_date("24 Aralık Perşembe".into());
    data.set_sun(0.5);
    data.set_greeting("İyi akşamlar".into());
    data.set_day_note("19:00 Spor".into());
    data.set_hour(18);
    data.set_minute(21);
    data.set_second(38);
    data.set_network_glyph("\u{E839}".into());
    data.set_volume_glyph("\u{E767}".into());
    data.set_cpu_history(list((0..24).map(|i| 0.2 + 0.6 * ((i * 7 % 11) as f32 / 11.0)).collect()));
    data.set_hours(list(
        (0..7)
            .map(|i| Hour { name: format!("{}", 18 + i).into(), sky: i % 8, degrees: format!("{}°", 9 - i).into(), rain: "%20".into() })
            .collect(),
    ));
    let colors = [(255, 170, 40), (40, 200, 90), (235, 50, 90), (217, 119, 87), (88, 101, 242), (230, 230, 235)];
    data.set_apps(list(
        colors
            .iter()
            .enumerate()
            .map(|(i, c)| AppItem {
                active: i == 5,
                closed: i == 4,
                calling: i == 1,
                progress: 0.6,
                progress_state: [0, 0, 2, 1, 0, 0][i],
                ..crate::apps::item(crate::icon::Face::of(&icon(c.0, c.1, c.2)))
            })
            .collect(),
    ));
    data.set_media_active(true);
    data.set_media_playing(true);
    play(&data, album(40, 150, 84));
    data.set_media_can_next(true);
    data.set_media_can_previous(true);
    data.set_media_title("Gece Yarısı".into());
    data.set_media_artist("Örnek Sanatçı".into());
    data.set_media_progress(0.4);
    data.set_media_position("1:24".into());
    data.set_media_length("3:32".into());
    data.set_media_has_volume(true);
    data.set_media_volume(0.6);
    data.set_media_volume_glyph("\u{E994}".into());
}

fn tile(kind: Kind) -> Tile {
    let info = kind.info();
    if kind == Kind::Agenda {
        return Tile { text: "25".into(), sub: "CUM".into(), value: 0.42, more: list(vec![0.38, 0.6, 0.75]), names: words(&["Toplantı", "14:30, 2 sa sonra"]), ..Default::default() };
    }
    let shop = |text: &str, sub: &str| Tile { glyph: info.glyph.into(), text: text.into(), sub: sub.into(), ..Default::default() };
    match kind {
        Kind::FreeGame => return shop("Kayıp Orman", "3 sa 12 dk kaldı"),
        Kind::Deals => return shop("Yıldız Yolu", "-%75 $4,99"),
        Kind::Limits => return Tile { text: "%42".into(), sub: "Claude".into(), value: 0.42, chars: 4, ..Default::default() },
        Kind::AppTime => return shop("Tarayıcı", "2 sa 14 dk"),
        Kind::Sunny => return Tile { on: true, ..Default::default() },
        _ => {}
    }
    Tile {
        glyph: info.glyph.into(),
        text: "%42".into(),
        sub: "RAM".into(),
        value: 0.42,
        more: list(vec![0.3, 0.8, 0.5, 0.95]),
        names: list(["1", "8", "2", "1"].map(slint::SharedString::from).to_vec()),
        path: "M 0 30 L 20 22 L 40 28 L 60 12 L 80 18 L 100 4".into(),
        ..Default::default()
    }
}

fn number(name: &str, value: &str) -> Setting {
    Setting { name: name.into(), value: value.into(), ..Default::default() }
}

fn state(card: Card) -> CardState {
    let mut state = CardState { title: "".into(), big: "42".into(), sub: "Bugün".into(), value: 0.42, ..Default::default() };
    let rows = |rows: Vec<Line>| list(rows);
    match card {
        Card::Asset => {
            state.title = "Bitcoin".into();
            state.big = "$96.420".into();
            state.sub = "%2,4".into();
            state.note = "Bir gün".into();
            state.path = "M 0 120 L 60 100 L 120 110 L 180 60 L 240 80 L 300 40 L 360 55 L 434 20".into();
            state.fill = "M 0 120 L 60 100 L 120 110 L 180 60 L 240 80 L 300 40 L 360 55 L 434 20 L 434 160 L 0 160 Z".into();
            let mut days = ["1 gün", "1 hafta", "1 ay", "1 yıl"].map(|d| line("", d, "", "", -1.0)).to_vec();
            days[0].on = true;
            state.lines = rows(days);
        }
        Card::Year => {
            state.title = "2026".into();
            state.sub = "7 gün kaldı".into();
            state.value = 358.0;
        }
        Card::System => {
            state.lines = rows(vec![
                line("", "İşlemci", "3,9 GHz", "%34", 0.34),
                line("", "Bellek", "12,6 / 16 GB", "%79", 0.79),
                line("", "Ekran kartı", "RTX", "%12", 0.12),
                Line { warn: true, ..line("", "Disk", "C:", "%93", 0.93) },
            ]);
        }
        Card::Pomodoro => {
            state.big = "18:42".into();
            state.sub = "Çalışma".into();
            state.settings = list(vec![number("Çalışma", "25 dk"), number("Mola", "5 dk"), Setting { switch: true, on: true, ..number("Kendiliğinden sürsün", "") }]);
            state.actions = words(&["Duraklat", "Sıfırla"]);
        }
        Card::Timer => {
            state.big = "25:00".into();
            state.sub = "".into();
            state.value = 0.0;
            state.lines = rows(["5", "10", "15", "30", "60"].map(|m| line("", m, "", "", -1.0)).to_vec());
            state.settings = list(vec![number("Süre", "25 dk")]);
            state.actions = words(&["Başlat"]);
        }
        Card::Alarm => {
            state.big = "07:30".into();
            state.sub = "Kurulu".into();
            state.note = "7 sa 12 dk sonra çalacak".into();
            state.value = -1.0;
            state.settings = list(vec![number("Saat", "07"), number("Dakika", "30"), Setting { switch: true, ..number("Her gün çalsın", "") }]);
            state.actions = words(&["Alarmı kapat"]);
        }
        Card::Workend => {
            state.big = "3 sa 24 dk".into();
            state.sub = "".into();
            state.note = "sonra mesai bitiyor".into();
            state.value = -1.0;
            state.settings = list(vec![number("Çıkış saati", "18:00")]);
        }
        Card::Break => {
            state.big = "32 dk".into();
            state.sub = "Bugün 4 sa 12 dk".into();
            state.settings = list(vec![number("Haber ver", "50 dk")]);
            state.actions = words(&["Ara verdim"]);
        }
        Card::Counter => {
            state.sub = "".into();
            state.value = -1.0;
            state.settings = list(vec![number("Adım", "1")]);
            state.actions = words(&["Artır", "Azalt", "Sıfırla"]);
        }
        Card::Stopwatch => {
            state.big = "12:41".into();
            state.sub = "".into();
            state.value = -1.0;
            state.actions = words(&["Durdur", "Sıfırla"]);
        }
        Card::Water => {
            state.big = "5".into();
            state.sub = "/ 8 bardak".into();
            state.value = 0.62;
            state.settings = list(vec![number("Günlük hedef", "8")]);
        }
        Card::Moon => {
            state.big = "Dolunay".into();
            state.value = 0.45;
            state.lines = rows(vec![line("\u{E708}", "Sonraki yeni ay", "", "8 Oca", -1.0)]);
        }
        Card::Agenda => {
            state.title = "25 Aralık Cuma".into();
            state.big = "Aralık 2026".into();
            state.note = "3 iş kaldı".into();
            state.lines = rows(vec![
                Line { warn: true, ..line("", "Raporu gönder", "Dün", "", -1.0) },
                line("\u{EA8F}", "Toplantı", "", "14:30", 0.604),
                line("\u{E7ED}", "Spor", "", "18:00", 0.75),
                Line { on: true, ..line("", "Kahvaltı", "", "09:00", 0.375) },
            ]);
        }
        Card::Profiles => {
            state = CardState { value: -1.0, ask: "Barı yeni adla kaydet, Enter".into(), ..Default::default() };
            state.lines = rows(vec![Line { on: true, ..line("\u{E748}", "İş", "Açık", "", -1.0) }, line("\u{E748}", "Oyun", "", "", -1.0), line("\u{E748}", "Okul", "", "", -1.0)]);
        }
        Card::Scenes => {
            state = CardState { value: -1.0, ask: "Düzene ad ver, Enter'a bas".into(), ..Default::default() };
            state.lines = rows(vec![line("\u{E90D}", "Ders çalışma", "3 pencere", "", -1.0), line("\u{E90D}", "Yayın", "5 pencere", "", -1.0)]);
        }
        Card::Shelf => {
            state = CardState { value: -1.0, actions: words(&["Kopyala", "Boşalt"]), ..Default::default() };
            state.lines = rows(vec![
                Line { icon: icon(90, 160, 240), ..line("", "Sunum son hali.pptx", "Masaüstü", "", -1.0) },
                Line { icon: icon(240, 170, 60), ..line("", "Çok uzun adı olan bir fotoğraf dosyası.png", "İndirilenler", "", -1.0) },
                line("\u{E8A5}", "notlar.txt", "Belgeler", "", -1.0),
            ]);
        }
        Card::Snippets => {
            state = CardState { value: -1.0, ask: "Yeni metin, Enter'a bas".into(), actions: words(&["Panodakini ekle"]), ..Default::default() };
            state.lines = rows(vec![line("\u{E8C8}", "Merhaba, ilginiz için teşekkürler.", "4 satır", "", -1.0), line("\u{E8C8}", "ornek@ornek.com", "", "", -1.0)]);
        }
        Card::Gifts => {
            state = CardState { value: -1.0, sub: "Epic Games".into(), ..Default::default() };
            state.lines = rows(vec![
                Line { on: true, ..line("\u{E7FC}", "Kayıp Orman", "3 sa 12 dk kaldı", "Bedava", -1.0) },
                line("\u{E7FC}", "Gizemli oyun", "3 sa 12 dk sonra", "Sırada", -1.0),
            ]);
        }
        Card::Deals => {
            state = CardState { value: -1.0, ..Default::default() };
            let deals = [("Yıldız Yolu", "%75 indirim, eskiden $19,99", "$4,99"), ("Uzak Kıyı", "%50 indirim, eskiden $39,99", "$19,99"), ("Çok uzun adı olan bir macera oyunu", "%20 indirim, eskiden $49,99", "$39,99")];
            state.lines = rows(deals.map(|(name, before, price)| line("\u{E8EC}", name, before, price, -1.0)).to_vec());
        }
        Card::Limits => {
            state = CardState { value: -1.0, ..Default::default() };
            state.lines = rows(vec![
                line("", "Claude Code", "5 saatlik limit · 2 sa 10 dk sonra sıfırlanır", "%42", 0.42),
                Line { warn: true, ..line("", "Claude Code", "Haftalık limit · 3 gün sonra sıfırlanır", "%93", 0.93) },
                line("", "Codex", "Giriş yapılmamış, yapmak için tıkla", "›", -1.0),
                line("", "Antigravity", "5 saatlik limit · 1 sa 14 dk sonra sıfırlanır", "%8", 0.08),
                line("", "Antigravity", "Haftalık limit · 6 gün sonra sıfırlanır", "%31", 0.31),
            ]);
        }
        Card::Usage => {
            state = CardState { value: -1.0, title: "Son 7 gün".into(), sub: "21 sa 40 dk".into(), ..Default::default() };
            let used = [("Tarayıcı", "9 sa 5 dk", 1.0, icon(90, 160, 240)), ("Oyun", "6 sa 30 dk", 0.72, icon(240, 170, 60)), ("Kod düzenleyici", "4 sa 10 dk", 0.46, icon(120, 200, 130)), ("Müzik", "1 sa 55 dk", 0.21, icon(230, 90, 120))];
            state.lines = rows(used.map(|(name, time, share, icon)| Line { icon, ..line("", name, "", time, share) }).to_vec());
        }
        Card::Mail => {
            state.sub = "ornek@posta.com".into();
            state.lines = rows(vec![
                Line { on: true, ..line("", "Elif Demir", "Hafta sonu gezisi için küçük bir plan", "14:05", -1.0) },
                Line { warn: true, ..line("", "Kütüphane", "Ayırttığın kitap geldi", "11:20", -1.0) },
                line("", "Çok uzun adı olan bir gönderen", "Çok uzun bir konu satırı daha", "24 Ara", -1.0),
            ]);
        }
        Card::Inbox => {
            state.title = "27 Aralık Pazar".into();
            state.sub = "4 bildirim".into();
            state.note = "".into();
        }
        Card::Notes => {
            state.note = "Proje notları\n- tasarımı bitir\n- ölçümü yaz".into();
            state.sub = "Bugün · 41 harf".into();
            state.warn = true;
            state.lines = rows(vec![
                Line { on: true, warn: true, value: "1/3".into(), ..line("", "Proje notları", "- tasarımı bitir", "", 3.0) },
                line("", "Alışveriş", "süt, ekmek", "", 0.0),
                line("", "Çok uzun başlığı olan bir not daha", "Dün", "", 4.0),
            ]);
        }
        Card::Sun => {
            state.big = "9 sa 12 dk".into();
            state.lines = rows(vec![line("\u{E706}", "Gün doğumu", "", "08:21", -1.0), line("\u{E708}", "Gün batımı", "", "17:33", -1.0)]);
        }
        _ => {
            state.lines = rows(vec![
                line("\u{E774}", "Birinci satır", "Ayrıntısı", "18:21", 0.6),
                line("\u{E8B7}", "İkinci satır", "Biraz uzunca ayrıntı yazısı", "%42", 0.42),
                Line { on: true, ..line("\u{E734}", "Üçüncü satır", "Dün", "12 MB", -1.0) },
                Line { warn: true, ..line("\u{E814}", "Dördüncü satır", "", "%93", 0.93) },
            ])
        }
    }
    state
}

fn panel_data(p: PanelData<'_>) {
    p.set_note_books(list(vec![2, 0, 1, 0, 3, 0]));
    p.set_note_items(list(vec![("Taslağı oku", true), ("Renkleri seç", false), ("Uzunca bir madde daha, satıra sığmayacak kadar uzun", false)].into_iter().map(|(text, done)| TodoItem { text: text.into(), done, ..Default::default() }).collect()));
    let notice = |glyph: &str, app: &str, title: &str, text: &str, time: &str, hue: f32| crate::NoticeRow { glyph: glyph.into(), app: app.into(), title: title.into(), text: text.into(), time: time.into(), hue, ..Default::default() };
    p.set_inbox(list(vec![
        notice("\u{E8BD}", "Mesajlar", "Elif", "Akşam geliyor musun? Biletleri senin adına aldım, kapıda buluşuruz. Geç kalırsan haber ver lütfen, film sekizde başlıyor.", "14:05", 150.0),
        crate::NoticeRow { icon: icon(240, 170, 60), ..notice("", "Takvim", "Toplantı", "10 dakika sonra", "13:50", 40.0) },
        notice("\u{E715}", "Posta", "Kütüphane", "Ayırttığın kitap geldi", "11:20", 215.0),
        notice("\u{E7F4}", "Güncelleme", "Yeniden başlatma gerekiyor", "", "09:02", 300.0),
    ]));
    p.set_weather_city("Ankara".into());
    p.set_weather_text("Parçalı bulutlu".into());
    p.set_weather_temperature("9°".into());
    p.set_weather_feels("Hissedilen 6°".into());
    p.set_weather_sky(2);
    p.set_weather_days(list(
        ["Bugün", "Cuma", "Cumartesi", "Pazar"]
            .iter()
            .enumerate()
            .map(|(i, d)| ForecastDay { name: (*d).into(), sky: i as i32 + 2, high: "11°".into(), low: "3°".into() })
            .collect(),
    ));
    p.set_todos(list(vec![
        TodoItem { text: "Tasarımı bitir".into(), done: true, ..Default::default() },
        TodoItem { text: "Ölçümü yaz".into(), day: "Yarın".into(), ..Default::default() },
        TodoItem { text: "Market".into(), day: "Dün".into(), late: true, ..Default::default() },
    ]));
    p.set_month("Aralık 2026".into());
    p.set_weekdays(list(["Pt", "Sa", "Ça", "Pe", "Cu", "Ct", "Pz"].map(slint::SharedString::from).to_vec()));
    p.set_days(list(
        (0..42)
            .map(|i: i32| DayCell {
                number: format!("{}", (i + 29) % 31 + 1).into(),
                in_month: (1..32).contains(&i),
                today: i == 24,
                selected: i == 26,
                marked: i == 10,
                ..Default::default()
            })
            .collect(),
    ));
    p.set_agenda_days(list((0..42).map(|i: i32| DayCell { number: ((i + 29) % 31 + 1).to_string().into(), in_month: (1..32).contains(&i), today: i == 27, selected: i == 25, marked: i % 5 == 0, count: [0, 2, 0, 1, 0, 0, 4][i as usize % 7] }).collect()));
    p.set_note_color(3);
    let slot = |x: f32, y: f32, width: f32, height: f32, name: &str| SlotItem { x, y, width, height, icon: if name.is_empty() { Image::default() } else { icon(90, 160, 240) }, name: name.into(), filled: !name.is_empty() };
    p.set_scenes(list(
        [("Ders", 2), ("Oyun", 3), ("İş", 3), ("Yayın düzeni uzun ad", 2)]
            .iter()
            .map(|(name, count)| SceneItem {
                name: (*name).into(),
                detail: format!("{count} pencere").into(),
                editable: true,
                slots: list(if *count == 2 { vec![slot(0.0, 0.0, 0.66, 1.0, "a"), slot(0.66, 0.0, 0.34, 1.0, "b")] } else { vec![slot(0.0, 0.0, 0.6, 1.0, "a"), slot(0.6, 0.0, 0.4, 0.5, "b"), slot(0.6, 0.5, 0.4, 0.5, "c")] }),
            })
            .collect(),
    ));
    p.set_scene_shapes(list((0..7).map(|_| SceneItem { slots: list(vec![slot(0.0, 0.0, 0.6, 1.0, ""), slot(0.6, 0.0, 0.4, 0.5, ""), slot(0.6, 0.5, 0.4, 0.5, "")]), ..Default::default() }).collect()));
    p.set_scene_slots(list(vec![slot(0.0, 0.0, 0.6, 1.0, "Tarayıcı"), slot(0.6, 0.0, 0.4, 0.5, "Notlar"), slot(0.6, 0.5, 0.4, 0.5, "")]));
    p.set_scene_active(2);
    p.set_scene_alone(true);
    p.set_scene_choices(list(["Tarayıcı", "Notlar", "Müzik", "Kod düzenleyici", "Çok uzun adlı bir uygulama"].iter().enumerate().map(|(i, name)| Line { icon: icon(240, 170, 60), on: i < 2, title: (*name).into(), ..Default::default() }).collect()));
    p.set_states(list(Card::ALL.iter().map(|c| state(*c)).collect()));
}

#[test]
#[ignore = "resim dosyaları yazar"]
fn gallery() {
    slint::platform::set_platform(Box::new(Paper)).unwrap();
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    let _first = Bar::new().unwrap();
    let wanted = std::env::var("MWT_DIL").unwrap_or("turkish".into());
    lang::start(config::Language::ALL.iter().copied().find(|l| l.id() == wanted).unwrap());

    let mut boards: Vec<(String, Vec<(Kind, f32)>)> =
        Kind::ALL.chunks(16).enumerate().map(|(page, kinds)| (format!("bar{page}"), kinds.iter().map(|k| (*k, 0.0)).collect())).collect();
    use Kind::*;
    let narrow = [Clock, Todo, Ram, Weather, Tomorrow, Hourly, Dollar, Bars, CpuGraph, Battery, Moon, Music, Headset, Island, Apps, Greeting];
    for width in [40.0, 84.0, 130.0, 200.0] {
        let limit = |k: &Kind| k.widths().map_or(0.0, |(least, most)| f32::clamp(width, least as f32, most as f32));
        boards.push((format!("dar{width}"), narrow.iter().map(|k| (*k, limit(k))).collect()));
    }
    boards.push(("edit".into(), [Headset, Tomorrow, Bars, Island, Apps, Explorer, QuickPanel, Clock, Tray, Todo].map(|k| (k, 0.0)).to_vec()));
    for i in 0..3 {
        boards.push((format!("ustunde{i}"), [Apps, Start, QuickPanel, Volume, Tray].map(|k| (k, 0.0)).to_vec()));
    }
    // Solda ve sağda duran bar.
    let tall = |k: &Kind| (*k, 0.0);
    boards.extend(Kind::ALL.chunks(18).enumerate().map(|(page, kinds)| (format!("dik{page}"), kinds.iter().map(tall).collect())));
    for name in ["dik-duzen", "dik-dosya"] {
        boards.push((name.into(), [Headset, Tomorrow, Bars, Apps, Island, TaskView, Start, Explorer, QuickPanel, Clock, Tray, Todo].iter().map(tall).collect()));
    }
    boards.push(("klasik".into(), [Start, SearchBox, Apps, Tray, QuickPanel, Clock, Weather, Island].map(|k| (k, 0.0)).to_vec()));
    for name in ["sekil", "sekil-acik", "sekil-cam", "sekil-cam-acik"] {
        boards.push((name.into(), [Apps, Clock, QuickPanel, Volume, Ram, Net, Bars, Island, Date].map(|k| (k, 0.0)).to_vec()));
    }
    for name in ["ada-ses", "ada-haber", "ada-krono", "ada-durmus", "ada-sayac", "ada-alarm", "ada-bitti"] {
        boards.push((name.into(), [Start, Explorer, Settings, Downloads, Recycle, Apps, Sunny, Island, Clock].map(|k| (k, 0.0)).to_vec()));
    }
    for name in ["ada-plak-yesil", "ada-plak-kirmizi", "ada-plak-gri", "ada-plak-cam", "ada-plak-cam-acik", "ada-plak-acik"] {
        boards.push((name.into(), [Start, Explorer, Apps, Island, Clock, Volume, Music].map(|k| (k, 0.0)).to_vec()));
    }
    for name in ["kar", "kar-acik", "kar-serit", "kar-cam", "dik-kar"] {
        boards.push((name.into(), [Apps, Sunny, FreeGame, Deals, AppTime, Clock, Island].map(|k| (k, 0.0)).to_vec()));
    }
    for style in themes::Style::ALL {
        for light in [false, true] {
            boards.push((format!("stil-{}{}", style.id(), if light { "-acik" } else { "" }), [Start, Apps, Clock, QuickPanel, Volume, Ram, Net, Island, Date].map(|k| (k, 0.0)).to_vec()));
        }
    }
    for theme in &themes::Theme::ALL[18..] {
        boards.push((format!("tema-{}", theme.id()), [Start, Apps, Clock, QuickPanel, Volume, Ram, Net, Bars, Island, Date].map(|k| (k, 0.0)).to_vec()));
    }
    for (name, kinds) in boards {
        let shaped = name.starts_with("sekil");
        let editing = name == "edit";
        let bar = Bar::new().unwrap();
        bar.global::<crate::Resize>().on_at(crate::icon::sized);
        tint(Theme::get(&bar));
        // Barın arkasına resim konmaz, duvar kağıdının kendisi görünür.
        Theme::get(&bar).set_behind(Image::default());
        bar.set_editing(editing || name == "dik-duzen");
        let upright = name.starts_with("dik");
        Data::get(&bar).set_upright(upright);
        let (width, height) = if upright { (64, 1080) } else { (1920, if shaped { 48 } else { 40 }) };
        if shaped {
            let theme = Theme::get(&bar);
            theme.set_corner(20.0);
            theme.set_glass(name.contains("cam"));
            if name.contains("acik") {
                theme.set_light(true);
                theme.set_panel(slint::Color::from_rgb_u8(246, 247, 250));
            }
        }
        if name.contains("plak") {
            let theme = Theme::get(&bar);
            theme.set_glass(name.contains("cam"));
            if name.contains("acik") {
                theme.set_light(true);
                theme.set_panel(slint::Color::from_rgb_u8(246, 247, 250));
            }
        }
        if name.contains("kar") {
            let theme = Theme::get(&bar);
            theme.set_snow(true);
            theme.set_glass(name.contains("cam"));
            theme.set_strip(name.contains("serit"));
            if name.contains("acik") {
                theme.set_light(true);
                theme.set_panel(slint::Color::from_rgb_u8(246, 247, 250));
            }
        }
        if let Some(theme) = name.strip_prefix("tema-") {
            let config = Config { height: 40, ..Config::parse(&format!("theme = \"{theme}\"")).unwrap() };
            paint(Theme::get(&bar), &config, config.theme.colors(Tone::default(), false));
        }
        if let Some(style) = name.strip_prefix("stil-") {
            let light = style.ends_with("-acik");
            let config = Config { height: 40, ..Config::parse(&format!("style = \"{}\"\ntheme = \"{}\"", style.trim_end_matches("-acik"), if light { "cloud" } else { "graphite" })).unwrap() };
            let colors = config.theme.colors(Tone::default(), false);
            paint(Theme::get(&bar), &config, colors);
            dress(Theme::get(&bar), &config, colors);
            if config.style.is_pane() {
                let bar_at = crate::geometry::Rect { left: 0, top: 1040, right: 1920, bottom: 1080 };
                let slab = crate::glass::Slab { bar: bar_at, screen: crate::geometry::Rect { left: 0, top: 0, right: 1920, bottom: 1080 }, upright: false, style: config.style, light, scale: 1.0 };
                // `shoot`un zeminiyle aynı renkler, üstünde çapraz çizgiler.
                let rows = 40 + 44;
                let pixels: Vec<[u8; 4]> = (0..rows * 1920u32).map(|i| wall(i % 1920, i / 1920)).collect();
                let theme = Theme::get(&bar);
                theme.set_behind(Image::from_rgb8(slab.bend(&pixels)));
                theme.set_behind_width(1920.0);
                theme.set_behind_height(40.0);
            }
        }
        if name == "klasik" {
            Theme::get(&bar).set_strip(true);
            Theme::get(&bar).set_plain(true);
        }
        data(Data::get(&bar));
        match name.as_str() {
            "ada-plak-kirmizi" | "ada-plak-acik" => play(&Data::get(&bar), album(214, 40, 44)),
            "ada-plak-gri" => play(&Data::get(&bar), album(120, 120, 120)),
            "ada-plak-cam" => play(&Data::get(&bar), album(60, 90, 226)),
            _ => {}
        }
        // Boştaki ada: günün yolu ve saat.
        Data::get(&bar).set_media_active(!matches!(name.as_str(), "klasik" | "edit" | "dar84" | "dar130"));
        Data::get(&bar).set_night(name == "klasik");
        // Windows'un parçaları özgün simgeleriyle.
        let own = |kind: Kind| {
            let face = kind.program().filter(|_| name.starts_with("ada")).and_then(|program| crate::icon::shell_pixels(program, 48));
            let face = face.map(|pixels| crate::icon::Face::of(&Image::from_rgba8_premultiplied(pixels))).unwrap_or_default();
            Tile { icon: face.icon, ..tile(kind) }
        };
        Data::get(&bar).set_tiles(list(kinds.iter().map(|(k, _)| own(*k)).collect()));
        match name.as_str() {
            "ada-ses" => Data::get(&bar).set_flash(crate::Flash { kind: 1, glyph: "\u{E995}".into(), value: "%45".into(), level: 0.45, ..Default::default() }),
            "ada-krono" | "ada-durmus" | "ada-sayac" | "ada-alarm" | "ada-bitti" => {
                let data = Data::get(&bar);
                data.set_timer_kind(match name.as_str() {
                    "ada-krono" | "ada-durmus" => 1,
                    "ada-alarm" => 3,
                    _ => 0,
                });
                data.set_timer_active(true);
                data.set_timer_running(name != "ada-durmus");
                data.set_timer_over(matches!(name.as_str(), "ada-alarm" | "ada-bitti"));
                data.set_timer_text(if name == "ada-krono" { "12:48" } else { "4:05" }.into());
                data.set_timer_progress(0.4);
                data.set_alarm_text("07:30".into());
            }
            "ada-haber" => Data::get(&bar).set_flash(crate::Flash { kind: 2, icon: icon(80, 190, 120), title: "Elif".into(), text: "Akşam sekizde buluşuyoruz, geç kalma!".into(), hue: 150.0, ..Default::default() }),
            _ => {}
        }
        let widths = Rc::new(std::cell::RefCell::new(vec![100.0f32; kinds.len()]));
        let seen = widths.clone();
        bar.on_widget_width(move |i, w| seen.borrow_mut()[i as usize] = w);
        let pointed = match name.as_str() {
            "ustunde0" => 110.0,
            "ustunde1" => 290.0,
            "ustunde2" => 366.0,
            _ if shaped => 110.0,
            _ => -1.0,
        };
        let aimed = Rc::new(std::cell::Cell::new(-1));
        let told = aimed.clone();
        Data::get(&bar).on_files_aimed(move |_, row, _| told.set(row));
        if name == "dik-dosya" {
            Data::get(&bar).set_files_over(true);
            Data::get(&bar).set_files_at(330.0);
        }
        shoot(&name, width, height, || {
            for _ in 0..3 {
                let mut x = 14.0;
                let mut items = vec![];
                for ((kind, limit), width) in kinds.iter().zip(widths.borrow().iter()) {
                    let handle = (editing && kind.widths().is_some()) as i32;
                    // Şekil örneklerinde üç widget'a elle renk verilmiştir.
                    let color = match kind {
                        Clock | QuickPanel if shaped => themes::Accent::Red,
                        Ram if shaped => themes::Accent::Yellow,
                        Bars if shaped => themes::Accent::Plain,
                        _ => themes::Accent::Auto,
                    };
                    items.push(WidgetItem { style: kind.info().style, hue: color.hue().unwrap_or(kind.info().hue), x, shown: true, limit: *limit, handle, ..Default::default() });
                    x += width + if editing { 12.0 } else { 4.0 };
                }
                bar.set_pills(list(vec![PillItem { x: 8.0, width: x + 2.0 }]));
                bar.set_widgets(list(items));
                bar.show().unwrap();
                if pointed > 0.0 {
                    bar.window().dispatch_event(slint::platform::WindowEvent::PointerMoved { position: slint::LogicalPosition::new(pointed, 20.0) });
                }
                let window = LAST.with_borrow(|w| w.clone()).unwrap();
                let mut scrap = vec![PremultipliedRgbaColor::default(); (width * height) as usize];
                slint::platform::update_timers_and_animations();
                window.request_redraw();
                window.draw_if_needed(|r| {
                    r.render(&mut scrap, width as usize);
                });
            }
        });
        if name == "dik-dosya" {
            // Simge yalnızca değiştiğinde söylenir.
            for at in [-1.0, 330.0] {
                Data::get(&bar).set_files_at(at);
                slint::platform::update_timers_and_animations();
            }
            assert_eq!(aimed.get(), 3, "dosya dördüncü simgenin üstünde");
        }
    }

    for (page, cards) in Card::ALL.chunks(5).enumerate() {
        let panel = Panel::new().unwrap();
        panel.global::<crate::Resize>().on_at(crate::icon::sized);
        tint(Theme::get(&panel));
        data(Data::get(&panel));
        panel_data(PanelData::get(&panel));
        let places = crate::layout::grid(cards, 3);
        let items = Card::ALL.iter().map(|card| {
            let info = card.info();
            let place = cards.iter().position(|c| c == card).map(|i| places[i]);
            let (column, row) = place.unwrap_or_default();
            CardItem {
                kind: info.kind,
                name: info.title.into(),
                glyph: info.glyph.into(),
                hue: info.hue,
                span: info.span as i32,
                column: column as i32,
                row: row as i32,
                shown: place.is_some(),
            }
        });
        panel.set_cards(list(items.collect()));
        panel.set_rows(places.iter().map(|(_, row)| *row as i32 + 1).max().unwrap_or(1));
        panel.set_room(1100.0);
        panel.set_anchor(365.0);
        panel.set_open(true);
        // Günün başka saatleri, müziksiz hali, dar panel ve düzenleme.
        let day = Data::get(&panel);
        let (sun, night, media, greeting) = [
            (0.86, false, true, "İyi akşamlar"),
            (0.45, true, true, "İyi geceler"),
            (0.08, false, false, "Günaydın"),
            (0.55, false, false, "İyi günler"),
            (0.7, true, false, "İyi geceler"),
            (0.3, false, true, "Günaydın"),
        ][page % 6];
        day.set_sun(sun);
        day.set_night(night);
        day.set_media_active(media);
        day.set_greeting(greeting.into());
        panel.set_editing(page == 6 || page == 9);
        shoot(&format!("panel{page}"), 730, 1100, || panel.show().unwrap());
        if page == 0 {
            panel.set_wide(440.0);
            panel.set_columns(2);
            shoot("kucuk-panel", 440, 1100, || panel.show().unwrap());
        }
    }

    // Uygulama gibi kullanılan kartlar tek başına.
    for card in [Card::Limits, Card::Agenda, Card::Notes, Card::Calculator, Card::Scenes, Card::Mail, Card::Inbox] {
        let panel = Panel::new().unwrap();
        panel.global::<crate::Resize>().on_at(crate::icon::sized);
        tint(Theme::get(&panel));
        data(Data::get(&panel));
        panel_data(PanelData::get(&panel));
        panel.set_cards(list(
            Card::ALL
                .iter()
                .map(|c| CardItem { kind: c.info().kind, name: c.info().title.into(), glyph: c.info().glyph.into(), hue: c.info().hue, span: c.info().span as i32, column: 0, row: 0, shown: *c == card })
                .collect(),
        ));
        panel.set_solo(card as i32);
        panel.set_room(460.0);
        panel.set_anchor(250.0);
        panel.set_wide(500.0);
        panel.set_open(true);
        shoot(&format!("tek-{card:?}").to_lowercase(), 500, 460, || panel.show().unwrap());
        if card == Card::Scenes {
            PanelData::get(&panel).set_scene_draft(true);
            shoot("tek-scenes2", 500, 460, || panel.show().unwrap());
        }
        let p = PanelData::get(&panel);
        if card == Card::Mail {
            for stage in 1..4 {
                p.set_mail_stage(stage);
                if stage == 2 {
                    p.set_mail_letter(crate::MailLetter {
                        name: "Elif Demir".into(),
                        address: "elif@ornek.com".into(),
                        subject: "Hafta sonu gezisi için küçük bir plan değişikliği".into(),
                        time: "14:05".into(),
                        text: "Merhaba,\n\nCumartesi sabahı dokuzda buluşuyoruz. Yağmur görünüyor, yanına mont al.\n\nGelemezsen akşama kadar yazman yeter, bileti başkasına veririm.\n\nGörüşürüz,\nElif\n\nEkler: harita.pdf".into(),
                    });
                }
                shoot(&format!("tek-mail{stage}"), 500, 460, || panel.show().unwrap());
            }
        }
    }

    // Şehir seçilmemişken hava kartı: önce arama kutusu, sonra bulunan yerler.
    for (name, found) in [("sehir", 0), ("sehir-bulundu", 4)] {
        let panel = Panel::new().unwrap();
        panel.global::<crate::Resize>().on_at(crate::icon::sized);
        tint(Theme::get(&panel));
        data(Data::get(&panel));
        let info = Card::Hourly.info();
        panel.set_cards(list(
            Card::ALL
                .iter()
                .map(|card| CardItem { kind: card.info().kind, name: card.info().title.into(), glyph: info.glyph.into(), hue: info.hue, span: info.span as i32, column: 0, row: 0, shown: *card == Card::Hourly })
                .collect(),
        ));
        PanelData::get(&panel).set_states(list(vec![Default::default(); Card::ALL.len()]));
        PanelData::get(&panel).set_weather_places(list((0..found).map(|i| PlaceItem { name: "Ankara".into(), region: format!("Türkiye {i}").into() }).collect()));
        panel.set_solo(Card::Hourly as i32);
        panel.set_rows(1);
        panel.set_room(320.0);
        panel.set_anchor(350.0);
        panel.set_open(true);
        shoot(name, 730, 320, || panel.show().unwrap());
    }

    let quick = Quick::new().unwrap();
    quick.global::<crate::Resize>().on_at(crate::icon::sized);
        tint(Theme::get(&quick));
    data(Data::get(&quick));
    let names = [("\u{E839}", "Ethernet", "Bağlı"), ("\u{E702}", "Bluetooth", "Yok"), ("\u{E708}", "Gece ışığı", "Açık"), ("\u{E793}", "Koyu tema", ""), ("\u{E7E8}", "Güç", "Dengeli"), ("\u{E720}", "Mikrofon", "Açık"), ("\u{E722}", "Ekran al", "")];
    quick.set_tiles(list(
        names
            .iter()
            .enumerate()
            .map(|(i, (g, n, d))| QuickTile { glyph: (*g).into(), name: (*n).into(), detail: (*d).into(), on: i % 3 != 1, expands: i < 2, ..Default::default() })
            .collect(),
    ));
    quick.set_volume_present(true);
    quick.set_volume(0.64);
    quick.set_microphone_present(true);
    quick.set_microphone(0.9);
    quick.set_open(true);
    shoot("quick", 364, 620, || quick.show().unwrap());
    small!(quick, "kucuk-hizli", 364, 300);
    quick.set_brightness_present(true);
    small!(quick, "mini-hizli", 364, 243);
    let keys = |all: bool| {
        let chosen = crate::layout::Layout::default().keys;
        list(crate::layout::KEYS.iter().filter(|k| all || chosen.contains(k)).map(|k| QuickKey { glyph: k.info().glyph.into(), name: k.info().title.into(), hue: k.info().hue, chosen: chosen.contains(k), ..Default::default() }).collect())
    };
    quick.set_keys(keys(false));
    quick.set_side(1);
    small!(quick, "tuslar", 364, 620);
    quick.set_keys(keys(true));
    quick.set_editing(true);
    small!(quick, "tuslar-duzen", 364, 620);

    let quick = Quick::new().unwrap();
    quick.global::<crate::Resize>().on_at(crate::icon::sized);
        tint(Theme::get(&quick));
    quick.set_page("Ses çıkışı".into());
    quick.set_page_has_switch(true);
    quick.set_page_on(true);
    quick.set_rows(list(vec![
        QuickRow { glyph: "\u{E7F5}".into(), title: "Hoparlör".into(), detail: "Kullanılıyor".into(), on: true, clickable: true, asking: false },
        QuickRow { glyph: "\u{E7F6}".into(), title: "Kulaklık".into(), detail: "Hazır".into(), clickable: true, ..Default::default() },
    ]));
    quick.set_open(true);
    shoot("quick2", 364, 620, || quick.show().unwrap());
    quick.set_page_has_switch(false);
    quick.set_page_mixes(true);
    let voice = |name: &str, volume: f32, muted: bool, i: u8| MixerRow {
        icon: crate::icon::fit(&icon(90 + i * 40, 200 - i * 40, 120), 20.0),
        name: name.into(),
        glyph: if muted { "\u{E74F}" } else { "\u{E994}" }.into(),
        volume,
        muted,
    };
    quick.set_mixer(list(vec![
        voice("Discord", 0.8, false, 0),
        voice("Opera GX Internet Browser", 0.45, false, 1),
        voice("Oldukça uzun adı olan bir uygulama", 1.0, true, 2),
        MixerRow { icon: Image::default(), ..voice("Sistem sesleri", 0.3, false, 3) },
    ]));
    shoot("mixer", 364, 620, || quick.show().unwrap());
    small!(quick, "kucuk-ses", 364, 300);

    for (at, start) in [(0, true), (1, false), (2, false)] {
        let grid = at < 2;
        let search = Search::new().unwrap();
        search.global::<crate::Resize>().on_at(crate::icon::sized);
        tint(Theme::get(&search));
        search.set_grid(grid);
        search.set_start(start);
        search.set_person("Deniz".into());
        search.set_selected(if grid { -1 } else { 0 });
        if !grid {
            search.set_query("not".into());
        }
        let row = |i: u8, size: f32| SearchRow {
            icon: if i % 5 == 4 { Image::default() } else { crate::icon::fit(&icon(90 + i * 6, 200 - i * 5, 120 + i * 4), size) },
            glyph: "\u{E8B7}".into(),
            title: ["Not Defteri", "Ayarlar", "Roblox Studio", "Belgeler"][i as usize % 4].into(),
            detail: "Uygulama".into(),
            letter: if i.is_multiple_of(4) { "A" } else { "" }.into(),
            kind: 1,
            ..Default::default()
        };
        search.set_results(list((0..[24, 9, 6u8][at]).map(|i| SearchRow { letter: if start { row(i, 34.0).letter } else { "".into() }, ..row(i, if grid { 30.0 } else { 34.0 }) }).collect()));
        if grid {
            search.set_pins(if start { 10 } else { 0 });
        }
        if start {
            search.set_letters(list("#ABCDEFGHIKLMNOPRSTUVWXYZ".chars().map(|c| Letter { name: c.to_string().into(), row: 0 }).collect()));
        }
        if grid {
            search.set_aside(list((0..if start { 18u8 } else { 16 }).map(|i| row(i, 34.0)).collect()));
        }
        search.set_open(true);
        shoot(["baslat", "search", "search2"][at], 760, 700, || search.show().unwrap());
        search.set_powering(true);
        shoot(["guc", "guc1", "guc2"][at], 760, 700, || {});
        search.set_powering(false);
        small!(search, ["kucuk-baslat", "kucuk-arama", "kucuk-arama2"][at], 760, 440);
        small!(search, ["mini-baslat", "mini-arama", "mini-arama2"][at], 545, 300);
    }

    let menu = Menu::new().unwrap();
    menu.global::<crate::Resize>().on_at(crate::icon::sized);
        tint(Theme::get(&menu));
    let row = |glyph: &str, text: &str| MenuRow { glyph: glyph.into(), text: text.into(), ..Default::default() };
    menu.set_rows(list(vec![
        MenuRow { header: true, icon: icon(230, 230, 235), ..row("", "Roblox Studio") },
        row("\u{E710}", "Yeni pencere"),
        MenuRow { mark: "\u{E73E}".into(), ..row("\u{E718}", "Çubuğa sabitle") },
        MenuRow { mark: "\u{E76C}".into(), ..row("\u{E790}", "Renk") },
        MenuRow { separator: true, ..Default::default() },
        MenuRow { disabled: true, ..row("\u{E7EF}", "Yönetici olarak aç") },
        MenuRow { danger: true, ..row("\u{E711}", "Pencereyi kapat") },
    ]));
    menu.set_open(true);
    menu.set_selected(1);
    shoot("menu", 268, 300, || menu.show().unwrap());
    menu.set_rows(list((0..20).map(|i| row("\u{E710}", &format!("Satır {i}"))).collect()));
    menu.set_upward(true);
    small!(menu, "kucuk-menu", 268, 400);

    let tray = Menu::new().unwrap();
    tray.global::<crate::Resize>().on_at(crate::icon::sized);
        tint(Theme::get(&tray));
    tray.set_columns(4);
    tray.set_rows(list((0..11u8).map(|i| MenuRow { icon: crate::icon::fit(&icon(90 + i * 12, 220 - i * 10, 120), 16.0), ..row("", "Uygulama") }).collect()));
    tray.set_open(true);
    tray.set_selected(5);
    shoot("tray", 268, 160, || tray.show().unwrap());

    for page in 0..3 {
        let studio = Studio::new().unwrap();
        studio.global::<crate::Resize>().on_at(crate::icon::sized);
        tint(Theme::get(&studio));
        studio.set_groups(list(crate::studio::beads()));
        let mut place = -1;
        let group = GROUPS.len() - 1;
        studio.set_group(group as i32);
        studio.set_items(list(
            Kind::ALL
                .iter()
                .map(|k| {
                    let info = k.info();
                    place += (info.group == group) as i32;
                    PaletteItem { icon: Image::default(),
                        name: info.title.into(),
                        hint: info.hint.into(),
                        glyph: info.glyph.into(),
                        hue: info.hue,
                        place: if info.group == group { place } else { -1 },
                        on_board: place % 3 == 0,
                    }
                })
                .collect(),
        ));
        studio.set_found(place + 1);
        studio.set_can_undo(true);
        crate::studio::show(&studio, &crate::config::Config { height: 44, solid: 80, ..Default::default() }, Default::default(), false);
        studio.set_page(page);
        shoot(&format!("studio{page}"), 960, 490, || studio.show().unwrap());
        if page == 2 {
            studio.set_choosing_language(true);
            shoot("studio-dil", 960, 490, || studio.show().unwrap());
            studio.set_choosing_language(false);
        }
        small!(studio, &format!("kucuk-studio{page}"), 832, 440);
        small!(studio, &format!("mini-studio{page}"), 744, 364);
    }

    let folder = Menu::new().unwrap();
    folder.global::<crate::Resize>().on_at(crate::icon::sized);
    tint(Theme::get(&folder));
    folder.set_columns(3);
    folder.set_foldered(true);
    folder.set_folder_name("Oyunlar".into());
    folder.set_rows(list((0..6u8).map(|i| MenuRow { icon: crate::icon::fit(&icon(90 + i * 20, 220 - i * 20, 120), 22.0), ..row("", "Uygulama") }).collect()));
    folder.set_open(true);
    folder.set_selected(1);
    shoot("klasor", 268, 220, || folder.show().unwrap());

    let level = Tooltip::new().unwrap();
    level.global::<crate::Resize>().on_at(crate::icon::sized);
    tint(Theme::get(&level));
    level.set_board_width(240.0);
    level.set_anchor(120.0);
    level.set_glyph("\u{E994}".into());
    level.set_label("%42".into());
    level.set_level(0.42);
    shoot("ses", 240, 36, || level.show().unwrap());

    let notice = Notice::new().unwrap();
    notice.global::<crate::Resize>().on_at(crate::icon::sized);
        tint(Theme::get(&notice));
    notice.set_glyph("\u{E7F6}".into());
    notice.set_name("Kulaklık".into());
    notice.set_detail("Bağlandı".into());
    notice.set_share(0.8);
    notice.set_open(true);
    shoot("notice", 340, 84, || notice.show().unwrap());

    for (name, count, chosen) in [("switcher", 3, 1), ("switcher-cok", 9, 4)] {
        let switcher = Switcher::new().unwrap();
        switcher.global::<crate::Resize>().on_at(crate::icon::sized);
        tint(Theme::get(&switcher));
        let ratios: Vec<f32> = (0..count).map(|i| [1.78, 1.5, 0.8, 1.6][i % 4]).collect();
        let (items, board, height) = crate::switcher::sample(&ratios, chosen, 1766.0);
        switcher.set_board_width(board);
        switcher.set_board_height(height);
        switcher.set_selected(chosen as i32);
        switcher.set_items(list(
            items
                .into_iter()
                .enumerate()
                .map(|(i, item)| SwitchItem { icon: icon(90 + 16 * i as u8, 160, 240 - 20 * i as u8), title: ["Belgeler", "Uzunca bir pencere başlığı burada", "Not"][i % 3].into(), blank: true, closable: true, ..item })
                .collect(),
        ));
        shoot(name, board as u32, height as u32, || switcher.show().unwrap());
    }

    let preview = Preview::new().unwrap();
    preview.global::<crate::Resize>().on_at(crate::icon::sized);
    tint(Theme::get(&preview));
    preview.set_board_width(260.0);
    preview.set_board_height(198.0);
    preview.set_picture(icon(90, 160, 240));
    preview.set_name("Uzunca bir pencere başlığı burada".into());
    shoot("preview", 260, 198, || preview.show().unwrap());

    let clips = Clips::new().unwrap();
    clips.global::<crate::Resize>().on_at(crate::icon::sized);
    tint(Theme::get(&clips));
    let mut y = 0.0;
    let row = |(glyph, text, detail, height): (&str, &str, &str, f32)| {
        let picture = if height > 80.0 { icon(90, 160, 240) } else { Image::default() };
        y += height + 6.0;
        ClipRow { y: y - height - 6.0, height, picture, glyph: glyph.into(), text: text.into(), detail: detail.into(), pinned: glyph == "\u{E8A5}" || y < 70.0 }
    };
    clips.set_rows(list(
        [
            ("\u{E8C8}", "Toplantı yarın 14.00'te, sunumu unutma", "38 karakter", 58.0),
            ("\u{E8B9}", "Resim", "1920 × 1080", 128.0),
            ("\u{E8A5}", "rapor.pdf", "Dosya", 58.0),
            ("\u{E8C8}", "https://www.example.com/uzunca/bir/adres/burada", "Bağlantı", 58.0),
        ]
        .into_iter()
        .map(row)
        .collect(),
    ));
    clips.set_full(320.0);
    clips.set_clearable(true);
    clips.set_selected(1);
    clips.set_open(true);
    shoot("kopya", 420, 580, || clips.show().unwrap());
    clips.set_full(900.0);
    small!(clips, "kucuk-kopya", 420, 440);
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    let book = crate::emoji::Book::new(&std::env::temp_dir().join("mwt-emoji-yok"));
    clips.set_groups(list(crate::emoji::GROUPS.iter().map(|g| (*g).into()).collect()));
    let grid = |columns: usize, height: f32, items: Vec<(String, Image)>| {
        list(items.into_iter().enumerate().map(|(i, (text, picture))| PickItem { x: (i % columns) as f32 * 388.0 / columns as f32, y: (i / columns) as f32 * height, width: 388.0 / columns as f32, height, picture, name: text.into() }).collect())
    };
    let texts: Vec<String> = book.find("", 1).into_iter().take(80).map(|(text, _)| text).collect();
    let drawn = crate::emoji::draw(&texts, 30, 30, 0.74).unwrap();
    let pictures = |texts: Vec<String>, wide: u32, side: u32, share: f32| {
        let drawn = crate::emoji::draw(&texts, wide, side, share).unwrap();
        texts.into_iter().zip(drawn.into_iter().map(Image::from_rgba8_premultiplied)).collect::<Vec<_>>()
    };
    clips.set_tab(1);
    clips.set_group(1);
    clips.set_cells(grid(8, 46.0, texts.into_iter().zip(drawn.into_iter().map(Image::from_rgba8_premultiplied)).collect()));
    clips.set_cells_full(900.0);
    small!(clips, "emoji", 420, 580);
    clips.set_tab(2);
    clips.set_cells(Default::default());
    small!(clips, "gif", 420, 580);
    clips.set_gifs(false);
    clips.set_tab(3);
    clips.set_cells(grid(3, 42.0, pictures(crate::emoji::FACES.iter().map(|f| (*f).to_owned()).collect(), 120, 30, 0.44)));
    small!(clips, "ifadeler", 420, 580);
    clips.set_tab(4);
    clips.set_cells(grid(8, 46.0, pictures(crate::emoji::SYMBOLS.split(' ').map(str::to_owned).collect(), 40, 40, 0.48)));
    small!(clips, "semboller", 420, 580);

    let welcome = Welcome::new().unwrap();
    welcome.global::<crate::Resize>().on_at(crate::icon::sized);
    tint(Theme::get(&welcome));
    let config = crate::config::Config::default();
    welcome.set_switches(list([0, 2, 3, 10, 8].map(|at| crate::studio::switch_card(&crate::studio::SWITCHES[at], &config)).to_vec()));
    shoot("karsilama", 460, 494, || welcome.show().unwrap());
    small!(welcome, "mini-karsilama", 460, 287);

    let capture = Capture::new().unwrap();
    capture.global::<crate::Resize>().on_at(crate::icon::sized);
    tint(Theme::get(&capture));
    capture.set_picture(icon(90, 160, 240));
    capture.set_open(true);
    shoot("goruntu", 300, 230, || capture.show().unwrap());

    let lens = Lens::new().unwrap();
    lens.global::<crate::Resize>().on_at(crate::icon::sized);
    tint(Theme::get(&lens));
    lens.set_board_width(900.0);
    lens.set_board_height(420.0);
    lens.set_shot(icon(90, 160, 240));
    lens.set_zoom(icon(240, 90, 60));
    lens.set_code("#F05A3C".into());
    lens.set_shade(slint::Color::from_rgb_u8(240, 90, 60));
    for (name, picking) in [("renk", true), ("yazi", false)] {
        lens.set_picking(picking);
        shoot(name, 900, 420, || {
            lens.show().unwrap();
            lens.window().dispatch_event(slint::platform::WindowEvent::PointerMoved { position: slint::LogicalPosition::new(300.0, 200.0) });
        });
    }
}
