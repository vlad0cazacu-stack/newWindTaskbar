//! Kullanıcı ayarları: `%USERPROFILE%\.mwt\config.toml`.
//!
//! AppData yerine kullanıcı klasörü: paketlenmiş (MSIX) bir uygulamadan
//! başlatılınca AppData sanallaşıyor ve ortaya iki ayrı ayar dosyası çıkıyor.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::{fs, io};

use serde::{Deserialize, Serialize};

use crate::lang::tr;
use crate::themes::{Accent, Shape, Style, Surface, Theme};

pub const MIN_HEIGHT: u32 = 28;
pub const MAX_HEIGHT: u32 = 96;
/// Dik bar bundan dar olmaz: saat ve yüzdeler sığsın.
const UPRIGHT: u32 = 64;
/// Zeminin en saydam hali, yüzde.
pub const MIN_SOLID: u32 = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Edge {
    #[default]
    Bottom,
    Top,
    Left,
    Right,
}

impl Edge {
    pub const ALL: &[Self] = &[Self::Bottom, Self::Top, Self::Left, Self::Right];

    pub fn id(self) -> &'static str {
        match self {
            Self::Bottom => "bottom",
            Self::Top => "top",
            Self::Left => "left",
            Self::Right => "right",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Bottom => tr("Alt"),
            Self::Top => tr("Üst"),
            Self::Left => tr("Sol"),
            Self::Right => tr("Sağ"),
        }
    }

    /// Widget'lar alt alta mı durur?
    pub fn is_upright(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }

    /// Ekranın üst ya da sol kenarında mı? Bar oradan dışarı negatif yönde kayar.
    pub fn is_near(self) -> bool {
        matches!(self, Self::Top | Self::Left)
    }

    pub fn opposite(self) -> Self {
        match self {
            Self::Bottom => Self::Top,
            Self::Top => Self::Bottom,
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    /// Windows'un dili; çevirisi yoksa İngilizce.
    #[default]
    System,
    Turkish,
    English,
    German,
    Spanish,
    French,
    Portuguese,
    Russian,
    Arabic,
    Persian,
    Chinese,
    Korean,
}

impl Language {
    pub const ALL: &[Self] = &[
        Self::System,
        Self::Turkish,
        Self::English,
        Self::German,
        Self::Spanish,
        Self::French,
        Self::Portuguese,
        Self::Russian,
        Self::Arabic,
        Self::Persian,
        Self::Chinese,
        Self::Korean,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Turkish => "turkish",
            Self::English => "english",
            Self::German => "german",
            Self::Spanish => "spanish",
            Self::French => "french",
            Self::Portuguese => "portuguese",
            Self::Russian => "russian",
            Self::Arabic => "arabic",
            Self::Persian => "persian",
            Self::Chinese => "chinese",
            Self::Korean => "korean",
        }
    }

    /// Dilin kendi dilindeki adı.
    pub fn title(self) -> &'static str {
        match self {
            Self::System => crate::lang::tr("Otomatik"),
            Self::Turkish => "Türkçe",
            Self::English => "English",
            Self::German => "Deutsch",
            Self::Spanish => "Español",
            Self::French => "Français",
            Self::Portuguese => "Português",
            Self::Russian => "Русский",
            Self::Arabic => "العربية",
            Self::Persian => "فارسی",
            Self::Chinese => "中文",
            Self::Korean => "한국어",
        }
    }
}

/// Orta bölgenin bar boyunca yeri. Uygulamalar baştan oradadır.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    /// Windows 10'daki gibi en başta.
    Left,
    #[default]
    Center,
    /// Sağdaki widget'ların hemen yanında.
    Right,
}

impl Align {
    pub const ALL: &[Self] = &[Self::Left, Self::Center, Self::Right];

    pub fn id(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Center => "center",
            Self::Right => "right",
        }
    }

    pub fn title(self, upright: bool) -> &'static str {
        match self {
            Self::Left if upright => tr("Üstte"),
            Self::Left => tr("Solda"),
            Self::Center => tr("Ortada"),
            Self::Right if upright => tr("Altta"),
            Self::Right => tr("Sağda"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Config {
    pub edge: Edge,
    pub align: Align,
    /// %100 ölçekteki piksel cinsinden yükseklik.
    pub height: u32,
    pub hide_windows_taskbar: bool,
    /// Win tuşu bizim aramamızı açsın mı?
    pub replace_start: bool,
    /// Alt+Tab bizim ekranımızı açsın mı?
    pub replace_alt_tab: bool,
    /// Zamanlayıcı bitince ses çalsın mı?
    pub timer_sound: bool,
    pub theme: Theme,
    pub accent: Accent,
    pub shape: Shape,
    pub surface: Surface,
    pub style: Style,
    /// Bar zemininin doluluğu, yüzde. 100 saydam değil.
    pub solid: u32,
    /// Her widget kendi renginde mi olsun?
    pub widget_colors: bool,
    /// Sağ uçta masaüstü düğmesi dursun mu?
    pub show_desktop: bool,
    /// Bir pencere ekranı kaplayınca bar çekilsin mi?
    pub hide_for_maximized: bool,
    /// Ölçü widget'ları fare barın üstünde değilken de birkaç saniyede bir yenilensin mi?
    pub live_gauges: bool,
    pub start_with_windows: bool,
    /// Bar bağlı bütün ekranlarda dursun.
    pub every_screen: bool,
    /// Win+V'yi mWT'nin kopyalama geçmişi açsın.
    pub replace_clipboard: bool,
    /// Alınan ekran görüntüsü adanın yanında belirsin.
    pub show_captures: bool,
    /// Klavyenin ses tuşlarında Windows'un kutusu yerine mWT'ninki belirsin.
    pub replace_volume: bool,
    /// Gelen bildirim adada bir an görünsün.
    pub show_news: bool,
    /// Saat widget'ı saniyeyi de göstersin. Dik bara sığmaz.
    pub clock_seconds: bool,
    /// Yılbaşı süsü: barda renkli ışıklar.
    pub snow: bool,
    /// Hafif mod: süsler kıpırdamaz.
    pub calm: bool,
    pub language: Language,
    /// Karşılamada "Önce dene" seçildi: sonraki açılışta yeniden sorulur.
    pub trial: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            edge: Edge::default(),
            align: Align::default(),
            height: 44,
            hide_windows_taskbar: true,
            replace_start: true,
            replace_alt_tab: true,
            timer_sound: true,
            theme: Theme::default(),
            accent: Accent::default(),
            shape: Shape::default(),
            surface: Surface::default(),
            style: Style::default(),
            solid: 100,
            widget_colors: true,
            show_desktop: true,
            hide_for_maximized: false,
            live_gauges: false,
            start_with_windows: true,
            every_screen: true,
            replace_clipboard: true,
            show_captures: true,
            replace_volume: true,
            show_news: true,
            clock_seconds: true,
            snow: false,
            calm: false,
            language: Language::System,
            trial: false,
        }
    }
}

impl Config {
    /// Süsler dursun mu? Windows enerji tasarrufundayken de durur.
    pub fn is_still(&self) -> bool {
        self.calm || crate::screen::is_saving()
    }

    pub fn parse(text: &str) -> Result<Self, toml::de::Error> {
        let mut config: Self = toml::from_str(text)?;
        config.height = config.height.clamp(MIN_HEIGHT, MAX_HEIGHT);
        config.solid = config.solid.clamp(MIN_SOLID, 100);
        // Temalardan önceki sürümün ayarı: duvar kağıdına uymasın demek nötr koyu demekti.
        let old: toml::Table = toml::from_str(text)?;
        if !old.contains_key("theme") && old.get("wallpaper_colors").and_then(toml::Value::as_bool) == Some(false) {
            config.theme = Theme::Graphite;
        }
        Ok(config)
    }

    /// Barın kalınlığı: yatayken boyu, dikken eni.
    pub fn thickness(self) -> u32 {
        if self.edge.is_upright() { self.height.max(UPRIGHT) } else { self.height }
    }

    pub fn to_toml(self) -> String {
        let (edge, align) = (self.edge.id(), self.align.id());
        format!(
            "# mWT ayarları. Kaydettiğin anda uygulanır.\n\n\
             # Barın yeri: bottom (alt), top (üst), left (sol) veya right (sağ)\n\
             edge = \"{edge}\"\n\n\
             # Ortadaki widget'ların yeri: left (Windows 10'daki gibi en solda), center (ortada)\n\
             # veya right (sağdaki widget'ların yanında)\n\
             align = \"{align}\"\n\n\
             # Barın kalınlığı, {MIN_HEIGHT} ile {MAX_HEIGHT} arası. Solda ve sağda en az {UPRIGHT} olur\n\
             height = {}\n\n\
             # mWT açıkken Windows'un görev çubuğu gizlensin mi: true (evet) veya false (hayır)\n\
             hide_windows_taskbar = {}\n\n\
             # Win tuşu Başlat yerine mWT aramasını açsın mı\n\
             replace_start = {}\n\n\
             # Alt+Tab yerine mWT'nin pencere ekranı açılsın mı\n\
             replace_alt_tab = {}\n\n\
             # Zamanlayıcı bitince ses çalsın mı\n\
             timer_sound = {}\n\n\
             # Tema: {}\n\
             theme = \"{}\"\n\n\
             # Vurgu rengi: {}\n\
             accent = \"{}\"\n\n\
             # Köşeler: {}\n\
             shape = \"{}\"\n\n\
             # Zemin: islands (adacıklar), strip (tek şerit), bare (zeminsiz),\n\
             # classic (Windows'un kendi çubuğu gibi; yerleşimi layout-classic.toml dosyasında)\n\
             surface = \"{}\"\n\n\
             # Barın hazır görünüşü: own (temanınki), liquid (sıvı cam), frosted (buzlu cam),\n\
             # crystal (kristal), flat (buzlu şerit), mirror (yansıma), clear (tam saydam),\n\
             # windows (Windows 11)\n\
             style = \"{}\"\n\n\
             # Zeminin doluluğu, {MIN_SOLID} (saydam) ile 100 arası\n\
             solid = {}\n\n\
             # Her widget kendi renginde mi olsun\n\
             widget_colors = {}\n\n\
             # En sağda masaüstünü gösteren düğme dursun mu\n\
             show_desktop = {}\n\n\
             # Bir pencere ekranı kaplayınca bar çekilsin mi. Fareyi ekranın kenarına\n\
             # götürünce geri gelir\n\
             hide_for_maximized = {}\n\n\
             # İşlemci, bellek gibi göstergeler sürekli yenilensin mi. Kapalıyken fare barın\n\
             # üstündeyken canlıdır, diğer zamanlarda dakikada bir yenilenir\n\
             live_gauges = {}\n\n\
             # Bilgisayar açılınca mWT de açılsın mı\n\
             start_with_windows = {}\n\n\
             # Bar bağlı bütün ekranlarda dursun mu\n\
             every_screen = {}\n\n\
             # Win+V mWT'nin resimli kopyalama geçmişini açsın mı. Geçmiş yalnızca bellekte\n\
             # durur; sabitlediklerin şifrelenip .mwt\\sabitler klasörüne yazılır\n\
             replace_clipboard = {}\n\n\
             # Ekran görüntüsü alınca adanın yanında belirsin mi\n\
             show_captures = {}\n\n\
             # Klavyenin ses tuşlarında Windows'un kutusu yerine mWT'nin göstergesi çıksın mı\n\
             replace_volume = {}\n\n\
             # Gelen bildirim dinamik adada bir an görünsün mü\n\
             show_news = {}\n\n\
             # Saat saniyeyi de göstersin mi\n\
             clock_seconds = {}\n\n\
             # Yılbaşı efekti: bara renkli ışıklar asılsın mı\n\
             snow = {}\n\n\
             # Hafif mod: güneş, ışıklar ve müzik çubukları kıpırdamasın mı\n\
             calm = {}\n\n\
             # Dil: {}\n\
             language = \"{}\"\n{}",
            self.height,
            self.hide_windows_taskbar,
            self.replace_start,
            self.replace_alt_tab,
            self.timer_sound,
            names(Theme::ALL, Theme::id),
            self.theme.id(),
            names(Accent::ALL, Accent::id),
            self.accent.id(),
            names(Shape::ALL, Shape::id),
            self.shape.id(),
            self.surface.id(),
            self.style.id(),
            self.solid,
            self.widget_colors,
            self.show_desktop,
            self.hide_for_maximized,
            self.live_gauges,
            self.start_with_windows,
            self.every_screen,
            self.replace_clipboard,
            self.show_captures,
            self.replace_volume,
            self.show_news,
            self.clock_seconds,
            self.snow,
            self.calm,
            names(Language::ALL, Language::id),
            self.language.id(),
            if self.trial { "\n# \"Önce dene\" seçildi; mWT açılınca yeniden sorar\ntrial = true\n" } else { "" }
        )
    }

    pub fn load(path: &Path) -> io::Result<Self> {
        Self::parse(&read(path)?).map_err(io::Error::other)
    }

    pub fn save(self, path: &Path) -> io::Result<()> {
        write(path, &self.to_toml())
    }

    /// Kullanıcı daha seçim yapmadı: Windows'un tuşlarına, görev çubuğuna ve
    /// açılışına dokunulmaz.
    pub fn untouched() -> Self {
        Self {
            hide_windows_taskbar: false,
            replace_start: false,
            replace_alt_tab: false,
            replace_clipboard: false,
            show_captures: false,
            replace_volume: false,
            show_news: false,
            start_with_windows: false,
            ..Self::default()
        }
    }

    /// Ayarlar ve bunun ilk açılış olup olmadığı. Dosya var da okunamıyorsa ona
    /// dokunmaz, varsayılanla devam eder.
    pub fn open(path: &Path) -> (Self, bool) {
        match Self::load(path) {
            Ok(config) => (config, config.trial),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (Self::untouched(), true),
            Err(e) => {
                crate::log(&format!("ayar dosyası okunamadı: {e}"));
                (Self::default(), false)
            }
        }
    }
}

fn names<T: Copy>(all: &[T], id: fn(T) -> &'static str) -> String {
    all.iter().map(|item| id(*item)).collect::<Vec<_>>().join(", ")
}

/// Boş dosya, düzenleyicinin o an yeniden yazdığı dosyadır; ayarlar varsayılana dönmesin.
pub fn read(path: &Path) -> io::Result<String> {
    let text = fs::read_to_string(path)?;
    if text.trim().is_empty() { Err(io::Error::other("dosya boş")) } else { Ok(text) }
}

/// Açılışta okur. `None`: dosya hiç yok ya da boş. Başka bir program o an
/// tutuyorsa biraz bekler; yine okunamazsa hata döner ki üstüne yazılmasın.
pub fn read_at_start(path: &Path) -> io::Result<Option<String>> {
    let mut tries = 0;
    loop {
        match fs::read_to_string(path) {
            Ok(text) if !text.trim().is_empty() => return Ok(Some(text)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Ok(_) if tries == 5 => return Ok(None),
            Err(e) if tries == 5 => return Err(e),
            _ => {}
        }
        tries += 1;
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// Önce yanına yazar, sonra yerine koyar: elektrik kesilse bile dosya yarım kalmaz.
pub fn write(path: &Path, text: &str) -> io::Result<()> {
    write_bytes(path, text.as_bytes())
}

pub fn write_bytes(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let draft = path.with_extension("yeni");
    let put = || {
        let mut file = fs::File::create(&draft)?;
        file.write_all(bytes)?;
        file.sync_data()?;
        drop(file);
        fs::rename(&draft, path)
    };
    // Taslak yarıda kalmasın.
    put().inspect_err(|_| _ = fs::remove_file(&draft))
}

/// Bir kaydı dosyasına yazar; yazılamazsa `what` adıyla günlüğe düşer.
pub fn save_toml(path: &Path, value: &impl Serialize, what: &str) {
    let text = toml::to_string(value).map_err(io::Error::other);
    if let Err(e) = text.and_then(|text| write(path, &text)) {
        crate::log(&format!("{what} kaydedilemedi: {e}"));
    }
}

/// Okunamayan dosyanın üstüne birazdan yazılacak: içindekiler yanına kopyalansın.
pub fn set_aside(path: &Path) {
    if path.exists() && let Err(e) = fs::copy(path, path.with_extension("bozuk.toml")) {
        crate::log(&format!("{} yedeklenemedi: {e}", path.display()));
    }
}

/// Programın adı Feta'yken tutulan klasör. Oradakiler silinmez, kopyası alınır.
pub fn old_dir() -> Option<PathBuf> {
    Some(std::env::home_dir()?.join(".feta")).filter(|dir| dir.is_dir())
}

/// İlk açılışta eski adıyla kayıtlı ayarları ve listeleri yeni klasöre taşır.
pub fn bring_old_files(from: &Path, to: &Path) -> io::Result<()> {
    if to.join("config.toml").exists() {
        return Ok(());
    }
    for entry in fs::read_dir(from)?.flatten() {
        let (path, copy) = (entry.path(), to.join(entry.file_name()));
        let wanted = path.extension().is_some_and(|e| e == "toml" || e == "txt" || e == "state");
        if wanted && path.is_file() && !copy.exists() {
            fs::copy(&path, &copy)?;
        }
    }
    Ok(())
}

pub fn dir() -> io::Result<PathBuf> {
    let home = std::env::home_dir().ok_or_else(|| io::Error::other("kullanıcı klasörü bulunamadı"))?;
    let dir = home.join(".mwt");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_files_are_copied_once() {
        let root = std::env::temp_dir().join(format!("mwt-tasima-{}", std::process::id()));
        let (from, to) = (root.join("a"), root.join("b"));
        fs::create_dir_all(from.join("bin")).unwrap();
        fs::create_dir_all(&to).unwrap();
        for name in ["config.toml", "todos.toml", "feta.log"] {
            fs::write(from.join(name), name).unwrap();
        }
        fs::write(to.join("todos.toml"), "yeni").unwrap();
        bring_old_files(&from, &to).unwrap();
        assert_eq!(fs::read_to_string(to.join("config.toml")).unwrap(), "config.toml");
        assert_eq!(fs::read_to_string(to.join("todos.toml")).unwrap(), "yeni");
        assert!(!to.join("feta.log").exists() && !to.join("bin").exists() && from.join("config.toml").exists());
        fs::write(to.join("config.toml"), "benim").unwrap();
        bring_old_files(&from, &to).unwrap();
        assert_eq!(fs::read_to_string(to.join("config.toml")).unwrap(), "benim");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn missing_keys_use_defaults() {
        assert_eq!(Config::parse("").unwrap(), Config::default());
        assert_eq!(
            Config::parse("edge = \"top\"").unwrap(),
            Config { edge: Edge::Top, ..Config::default() }
        );
    }

    #[test]
    fn a_file_being_rewritten_is_not_the_default() {
        let path = std::env::temp_dir().join(format!("mwt-ayar-{}.toml", std::process::id()));
        write(&path, "height = 60").unwrap();
        assert_eq!(Config::load(&path).unwrap().height, 60);
        write(&path, "").unwrap();
        assert!(Config::load(&path).is_err());
        fs::remove_file(&path).unwrap();
    }

    #[test]
    fn height_is_clamped() {
        assert_eq!(Config::parse("height = 1").unwrap().height, MIN_HEIGHT);
        assert_eq!(Config::parse("height = 5000").unwrap().height, MAX_HEIGHT);
    }

    #[test]
    fn the_old_wallpaper_setting_still_counts() {
        assert_eq!(Config::parse("wallpaper_colors = false").unwrap().theme, Theme::Graphite);
        assert_eq!(Config::parse("wallpaper_colors = true").unwrap().theme, Theme::Wallpaper);
        assert_eq!(Config::parse("wallpaper_colors = false\ntheme = \"rose\"").unwrap().theme, Theme::Rose);
        assert_eq!(Config::parse("solid = 3").unwrap().solid, MIN_SOLID);
    }

    #[test]
    fn unknown_edge_is_an_error() {
        assert!(Config::parse("edge = \"middle\"").is_err());
    }

    #[test]
    fn saved_text_reads_back_the_same() {
        for &edge in Edge::ALL {
            let top = edge == Edge::Top;
            let config = Config {
                edge,
                align: if top { Align::Left } else { Align::Right },
                height: 52,
                hide_windows_taskbar: top,
                replace_start: !top,
                replace_alt_tab: top,
                timer_sound: !top,
                theme: if top { Theme::Paper } else { Theme::WallpaperLight },
                accent: if top { Accent::Violet } else { Accent::Auto },
                shape: if top { Shape::Round } else { Shape::Sharp },
                surface: if top { Surface::Classic } else { Surface::Bare },
                style: if top { Style::Liquid } else { Style::Mirror },
                solid: if top { 60 } else { 100 },
                widget_colors: !top,
                show_desktop: top,
                hide_for_maximized: !top,
                live_gauges: !top,
                start_with_windows: !top,
                every_screen: top,
                replace_clipboard: !top,
                show_captures: top,
                replace_volume: !top,
                show_news: top,
                clock_seconds: !top,
                snow: true,
                calm: top,
                language: if top { Language::English } else { Language::Turkish },
                trial: top,
            };
            assert_eq!(Config::parse(&config.to_toml()).unwrap(), config);
        }
    }
}
