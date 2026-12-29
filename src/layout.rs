//! Tahtanın yerleşimi: hangi widget hangi bölgede, hangi sırada. Win32 ve
//! arayüz içermez. Dosyası `%USERPROFILE%\.mwt\layout.toml`.

use std::collections::BTreeMap;
use std::path::Path;
use std::io;

use serde::de::IntoDeserializer;
use serde::de::value::StringDeserializer;
use serde::{Deserialize, Deserializer, Serialize};

pub use crate::config::Align;
pub use crate::themes::Accent;
pub use crate::widgets::{Card, Kind};

/// Barın kenarındaki boşluk.
pub const EDGE: f32 = 8.0;
/// Gruplar arası boşluk, grubun iç payı ve grubun içindeki widget'ların arası.
const BETWEEN: f32 = 8.0;
const PAD: f32 = 5.0;
const INNER: f32 = 1.0;
/// Klasik düzende widget'ların arası.
const CLOSE: f32 = 4.0;

fn first_cards() -> Vec<Card> {
    vec![Card::Hourly, Card::Calendar, Card::Todos]
}

/// Hızlı panelin kutuları.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Switch {
    Network,
    Bluetooth,
    Output,
    Power,
    Dark,
    Night,
    Awake,
    Mic,
    Capture,
    Project,
    Focus,
    Icons,
    ScreenOff,
    Desktop,
    Lock,
    Files,
    Saver,
}

impl Switch {
    pub const ALL: [Switch; 17] = [
        Switch::Network,
        Switch::Bluetooth,
        Switch::Output,
        Switch::Power,
        Switch::Dark,
        Switch::Night,
        Switch::Awake,
        Switch::Mic,
        Switch::Capture,
        Switch::Project,
        Switch::Focus,
        Switch::Icons,
        Switch::ScreenOff,
        Switch::Desktop,
        Switch::Lock,
        Switch::Files,
        Switch::Saver,
    ];
}

/// Hızlı panele tuş olarak konabilen widget'lar.
pub const KEYS: [Kind; 54] = {
    use Kind::*;
    [
        Picker, Snippets, Clipboard, Emoji, Snip, ReadText, Calculator, Password, Note, Agenda, Todo, Timer, Pomodoro, Stopwatch, Alarm, Habit, Water, Counter,
        Shelf, Scenes, Profiles, RecentFile, LatestDownload, Favorites, Explorer, Downloads, Documents, Pictures, Screenshots, Recycle, TaskView, WindowCount, TaskManager,
        Bars, Drives, Connection, Headset, Weather, Date, World, Convert, Markets, Headlines, FreeGame, Deals, AppTime, Controls, DarkMode, Notifications, Settings, Lock,
        Dice, Coin, Decide,
    ]
};

fn first_keys() -> Vec<Kind> {
    use Kind::*;
    vec![Picker, Snippets, Clipboard, Emoji, Snip, ReadText, Calculator, Note, Agenda, Timer, Shelf, Scenes, Convert, Password, Downloads, Screenshots, Recycle, TaskManager, DarkMode, Settings, Dice]
}

fn first_switches() -> Vec<Switch> {
    Switch::ALL[..8].iter().copied().filter(|s| *s != Switch::Mic).chain([Switch::Capture]).collect()
}

/// Kendi zemini olan veya tek başına duran widget'lar komşularıyla gruplanmaz.
fn alone(kind: Kind) -> bool {
    matches!(kind, Kind::Apps | Kind::Island | Kind::Space | Kind::Space2)
}

/// Bu widget'ın arkasına koyu zemin çizilir mi?
fn has_pill(kind: Kind) -> bool {
    !matches!(kind, Kind::Island | Kind::Space | Kind::Space2)
}

fn drop_repeats<T: Copy + PartialEq>(items: &mut Vec<T>, seen: &mut Vec<T>) {
    items.retain(|item| {
        let new = !seen.contains(item);
        seen.push(*item);
        new
    });
}

/// Dosyadaki adın karşılığı; mWT'den kaldırılmış ya da yanlış yazılmışsa yok.
fn meaning<'de, T: Deserialize<'de>>(name: String) -> Option<T> {
    let from: StringDeserializer<serde::de::value::Error> = name.clone().into_deserializer();
    T::deserialize(from).inspect_err(|_| crate::log(&format!("yerleşimdeki \"{name}\" artık yok, atlandı"))).ok()
}

/// Bilinmeyen adlar atlanır, yerleşimin geri kalanı durur. İki kez yazılanın ilki geçerli.
fn known<'de, D: Deserializer<'de>, T: Deserialize<'de> + Copy + PartialEq>(from: D) -> Result<Vec<T>, D::Error> {
    let names = Vec::<String>::deserialize(from)?.into_iter();
    // "Hızlı ayarlar" 1.0.4'te hızlı panelle birleşti; koyduğu yerde artık o durur.
    let mut items = names.map(|name| if name == "status" { "quickpanel".into() } else { name }).filter_map(meaning).collect();
    drop_repeats(&mut items, &mut Vec::new());
    Ok(items)
}

fn known_widths<'de, D: Deserializer<'de>>(from: D) -> Result<BTreeMap<Kind, u32>, D::Error> {
    Ok(BTreeMap::<String, u32>::deserialize(from)?.into_iter().filter_map(|(name, width)| Some((meaning(name)?, width))).collect())
}

fn known_colors<'de, D: Deserializer<'de>>(from: D) -> Result<BTreeMap<Kind, Accent>, D::Error> {
    Ok(BTreeMap::<String, String>::deserialize(from)?.into_iter().filter_map(|(name, color)| Some((meaning(name)?, meaning(color)?))).collect())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Layout {
    #[serde(default, deserialize_with = "known")]
    pub left: Vec<Kind>,
    #[serde(default, deserialize_with = "known")]
    pub center: Vec<Kind>,
    #[serde(default, deserialize_with = "known")]
    pub right: Vec<Kind>,
    /// Ada panelindeki kartlar, soldan sağa ve yukarıdan aşağı.
    #[serde(default = "first_cards", deserialize_with = "known")]
    pub panel: Vec<Card>,
    /// Hızlı panelin kutuları.
    #[serde(default = "first_switches", deserialize_with = "known")]
    pub quick: Vec<Switch>,
    /// Hızlı panelin ikinci sayfasındaki tuşlar.
    #[serde(default = "first_keys", deserialize_with = "known")]
    pub keys: Vec<Kind>,
    /// Kullanıcının seçtiği genişlikler, mantıksal piksel. Yazılmayanlar içeriğine göre.
    #[serde(default, deserialize_with = "known_widths", skip_serializing_if = "BTreeMap::is_empty")]
    pub widths: BTreeMap<Kind, u32>,
    /// Kullanıcının widget'lara kendi seçtiği renkler. Yazılmayanlar temaya uyar.
    #[serde(default, deserialize_with = "known_colors", skip_serializing_if = "BTreeMap::is_empty")]
    pub colors: BTreeMap<Kind, Accent>,
    /// Klasik düzen: grupların kendi zemini olmadığı için aralarında boşluk da olmaz.
    #[serde(skip)]
    pub classic: bool,
    /// Orta bölgenin yeri; ayar dosyasından gelir.
    #[serde(skip)]
    pub align: Align,
    /// Ortadaki uygulamaların hiçbiri açık değilken kapladığı yer. Açılanlar orta
    /// bölgeyi kaydırmaz, sona doğru büyütür. 0: bilinmiyor.
    #[serde(skip)]
    pub settled: u32,
}

impl Default for Layout {
    /// Windows'un çubuğunda alışılan her şey ve dinamik ada hazır gelir, geri
    /// kalanı kullanıcıya kalmış.
    fn default() -> Self {
        use Kind::*;
        Self { left: vec![Start, SearchBox], center: vec![Island, Apps], right: vec![Tray, QuickPanel, Clock], panel: first_cards(), quick: first_switches(), keys: first_keys(), widths: BTreeMap::new(), colors: BTreeMap::new(), classic: false, align: Align::Center, settled: 0 }
    }
}

impl Layout {
    /// Windows'un kendi çubuğundaki gibi: ortada başlat, arama ve uygulamalar,
    /// sağda tepsi, ağ ile ses ve saat. Adanın ve hızlı panelin içi eskisi gibi kalır.
    pub fn to_classic(&self) -> Self {
        use Kind::*;
        Self { left: vec![], center: vec![Start, SearchBox, Apps], right: vec![Tray, QuickPanel, Clock], widths: BTreeMap::new(), classic: true, ..self.clone() }
    }

    fn pad(&self, kind: Kind) -> f32 {
        if has_pill(kind) && !self.classic { PAD } else { 0.0 }
    }

    fn gap(&self, left: Kind, right: Kind) -> f32 {
        if self.classic {
            CLOSE
        } else if alone(left) || alone(right) {
            self.pad(left) + BETWEEN + self.pad(right)
        } else {
            INNER
        }
    }

    pub fn parse(text: &str) -> Result<Self, toml::de::Error> {
        let mut layout: Self = toml::from_str(text)?;
        // Elle düzenlenmiş dosyada iki kez yazılan widget'ın ilki geçerli.
        let mut seen = Vec::new();
        for zone in [&mut layout.left, &mut layout.center, &mut layout.right] {
            drop_repeats(zone, &mut seen);
        }
        Ok(layout)
    }

    pub fn load(path: &Path) -> io::Result<Self> {
        Self::parse(&crate::config::read(path)?).map_err(io::Error::other)
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        let body = toml::to_string(self).map_err(io::Error::other)?;
        fn names<T: std::fmt::Debug>(all: &[T]) -> String {
            let names: Vec<String> = all.iter().map(|item| format!("{item:?}").to_lowercase()).collect();
            names.chunks(10).map(|row| format!("#   {}\n", row.join(", "))).collect()
        }
        let colors = Accent::ALL[1..].iter().map(|color| color.id()).collect::<Vec<_>>().join(", ");
        crate::config::write(
            path,
            &format!(
                "# Barın yerleşimi. Sağ tık > Düzenle bu dosyayı yazar.\n# Widget'lar:\n{}\
                 # Ada panelinin kartları (panel):\n{}# Hızlı panelin kutuları (quick):\n{}# Hızlı panelin ikinci sayfasındaki tuşlar (keys):\n{}\
                 # Widget genişlikleri (piksel): [widths] altına todo = 120 gibi.\n\
                 # Widget renkleri: [colors] altına clock = \"red\" gibi ({colors}).\n\n{body}",
                names(Kind::ALL),
                names(Card::ALL),
                names(&Switch::ALL),
                names(&KEYS),
            ),
        )
    }

    /// Seçilen genişlik; seçilmediyse yok.
    pub fn limit(&self, kind: Kind) -> Option<u32> {
        let (least, most) = kind.widths()?;
        self.widths.get(&kind).map(|width| (*width).clamp(least, most))
    }

    pub fn set_limit(&mut self, kind: Kind, width: Option<u32>) {
        match (width, kind.widths()) {
            (Some(width), Some((least, most))) => drop(self.widths.insert(kind, width.clamp(least, most))),
            _ => drop(self.widths.remove(&kind)),
        }
    }

    /// Widget'ın tonu: seçilen renk, seçilmediyse kendisininki.
    pub fn hue(&self, kind: Kind) -> f32 {
        self.colors.get(&kind).and_then(|color| color.hue()).unwrap_or(kind.info().hue)
    }

    /// Kartın tonu: onu açan widget'a, o renksizse aynı kartı açan bardaki bir
    /// widget'a seçilen renk; hiçbirine seçilmediyse kartın kendisininki.
    pub fn card_hue(&self, card: Card, opener: Option<Kind>) -> f32 {
        let chosen = |kind: Kind| (kind.info().card == Some(card)).then(|| self.colors.get(&kind)?.hue()).flatten();
        opener.and_then(chosen).or_else(|| Kind::ALL.iter().copied().filter(|k| self.zone(*k).is_some()).find_map(chosen)).unwrap_or(card.info().hue)
    }

    pub fn set_color(&mut self, kind: Kind, color: Accent) {
        match color {
            Accent::Auto => drop(self.colors.remove(&kind)),
            _ => drop(self.colors.insert(kind, color)),
        }
    }

    pub fn zone(&self, kind: Kind) -> Option<Zone> {
        let zones = [Zone::Left, Zone::Center, Zone::Right];
        self.zones().iter().zip(zones).find(|(members, _)| members.contains(&kind)).map(|(_, zone)| zone)
    }

    pub fn contains(&self, kind: Kind) -> bool {
        self.zones().iter().any(|zone| zone.contains(&kind))
    }

    /// Widget'ın kendi bölgesindeki iki komşusu.
    pub fn beside(&self, kind: Kind) -> [Option<Kind>; 2] {
        let zones = self.zones();
        let Some((zone, at)) = zones.iter().find_map(|zone| Some((*zone, zone.iter().position(|k| *k == kind)?))) else { return [None; 2] };
        [at.checked_sub(1).map(|before| zone[before]), zone.get(at + 1).copied()]
    }

    pub fn is_empty(&self) -> bool {
        self.zones().iter().all(|zone| zone.is_empty())
    }

    pub fn remove(&mut self, kind: Kind) {
        for zone in [&mut self.left, &mut self.center, &mut self.right] {
            zone.retain(|k| *k != kind);
        }
    }

    /// Widget'ı taşır veya ekler.
    pub fn put(&mut self, kind: Kind, zone: Zone, index: usize) {
        self.remove(kind);
        let zone = match zone {
            Zone::Left => &mut self.left,
            Zone::Center => &mut self.center,
            Zone::Right => &mut self.right,
        };
        zone.insert(index.min(zone.len()), kind);
    }

    /// Panel kartını verilen sıraya koyar, yoksa ekler.
    pub fn put_card(&mut self, card: Card, index: usize) {
        self.remove_card(card);
        self.panel.insert(index.min(self.panel.len()), card);
    }

    pub fn remove_card(&mut self, card: Card) {
        self.panel.retain(|c| *c != card);
    }

    fn zones(&self) -> [&Vec<Kind>; 3] {
        [&self.left, &self.center, &self.right]
    }

    /// Bölgenin genişleyen widget'ı hangi yöne büyür? 2: ortada, iki yana birden.
    pub fn growth(&self, zone: Zone) -> f32 {
        match (zone, self.align) {
            (Zone::Left, _) | (Zone::Center, Align::Left) => 1.0,
            (Zone::Center, Align::Center) => 2.0,
            (Zone::Right, _) | (Zone::Center, Align::Right) => -1.0,
        }
    }

    /// Sol, orta ve sağ bölgenin başı ile eni. Orta bölge `align`a göre ortalanır,
    /// en başa ya da sağ bölgenin yanına geçer; yanlara taşacaksa kayar.
    fn spans(&self, total: f32, reserved: f32, width: impl Fn(Kind) -> f32) -> [(f32, f32); 3] {
        let zone_width = |zone: &[Kind]| match (zone.first(), zone.last()) {
            (Some(first), Some(last)) => {
                let gaps: f32 = zone.windows(2).map(|pair| self.gap(pair[0], pair[1])).sum();
                self.pad(*first) + zone.iter().map(|k| width(*k)).sum::<f32>() + gaps + self.pad(*last)
            }
            _ => 0.0,
        };
        let [left_width, center_width, right_width] = self.zones().map(|zone| zone_width(zone));
        let after = |width: f32| EDGE + if width > 0.0 { width + BETWEEN } else { 0.0 };
        let right = total - EDGE - reserved - right_width;
        let grown = if self.settled > 0 && self.center.contains(&Kind::Apps) { (width(Kind::Apps) - self.settled as f32).max(0.0) } else { 0.0 };
        let before_right = if self.right.is_empty() { right } else { right - BETWEEN };
        let (left, center) = match self.align {
            Align::Left => (after(center_width), EDGE),
            Align::Center => (EDGE, ((total - center_width + grown) / 2.0).min(before_right - center_width).max(after(left_width))),
            Align::Right => (EDGE, (before_right - center_width).max(after(left_width))),
        };
        [(left, left_width), (center, center_width), (right, right_width)]
    }

    /// Her widget'ın sol kenarı.
    /// `reserved`: sağ uçta masaüstü düğmesine ayrılan yer.
    pub fn positions(&self, total: f32, reserved: f32, width: impl Fn(Kind) -> f32) -> Vec<(Kind, f32)> {
        let mut placed = Vec::new();
        for (zone, (start, _)) in self.zones().into_iter().zip(self.spans(total, reserved, &width)) {
            let mut x = start + zone.first().map_or(0.0, |k| self.pad(*k));
            for (i, &kind) in zone.iter().enumerate() {
                placed.push((kind, x));
                x += width(kind) + zone.get(i + 1).map_or(0.0, |next| self.gap(kind, *next));
            }
        }
        placed
    }

    /// Yan yana duran widget'ların ortak zeminleri: sol kenar ve genişlik.
    pub fn pills(&self, placed: &[(Kind, f32)], width: impl Fn(Kind) -> f32) -> Vec<(f32, f32)> {
        let at = |kind: Kind| placed.iter().find(|(k, _)| *k == kind).map_or(0.0, |(_, x)| *x);
        let mut pills = Vec::new();
        for zone in self.zones() {
            let mut open: Option<f32> = None;
            for (i, &kind) in zone.iter().enumerate() {
                if !has_pill(kind) {
                    continue;
                }
                let start = *open.get_or_insert(at(kind) - PAD);
                if zone.get(i + 1).is_none_or(|next| alone(kind) || alone(*next)) {
                    pills.push((start, at(kind) + width(kind) + PAD - start));
                    open = None;
                }
            }
        }
        pills
    }

    /// `x` noktasındaki widget.
    pub fn at(&self, x: f32, total: f32, reserved: f32, width: impl Fn(Kind) -> f32) -> Option<Kind> {
        let placed = self.positions(total, reserved, &width);
        placed.into_iter().find(|(kind, left)| (*left..left + width(*kind)).contains(&x)).map(|(kind, _)| kind)
    }

    /// `kind` widget'ı `x` noktasına bırakılırsa nereye girer?
    pub fn target(&self, kind: Kind, x: f32, total: f32, reserved: f32, width: impl Fn(Kind) -> f32) -> (Zone, usize) {
        let mut others = self.clone();
        others.remove(kind);
        let [(left, left_width), (center, center_width), (right, _)] = others.spans(total, reserved, &width);
        let (first, last) = (x < total / 3.0, x >= total * 2.0 / 3.0);
        let half = |kind: Option<&Kind>| kind.map(|k| self.pad(*k) + width(*k) / 2.0);
        let zone = match self.align {
            Align::Center if first => Zone::Left,
            Align::Center if last => Zone::Right,
            Align::Center => Zone::Center,
            // Yan yana duran iki bölgenin sınırı aralarındaki boşluktur. Kenardaki boşsa
            // yanındaki bölgenin ilk yarım widget'ı, o da boşsa barın üçte biri onundur.
            // Üçüncü bölgeyle sınır, aradaki açıklığın ortasıdır.
            Align::Left => {
                let near = if others.center.is_empty() { half(others.left.first()).map_or(first, |half| x < left + half) } else { x < center + center_width + BETWEEN / 2.0 };
                let end = (left + left_width).max(center + center_width);
                if near {
                    Zone::Center
                } else if x < (end + right) / 2.0 {
                    Zone::Left
                } else {
                    Zone::Right
                }
            }
            Align::Right => {
                let near = if others.right.is_empty() { half(others.center.last()).map_or(last, |half| x >= center + center_width - half) } else { x >= right - BETWEEN / 2.0 };
                if near {
                    Zone::Right
                } else if x < (left + left_width + center) / 2.0 {
                    Zone::Left
                } else {
                    Zone::Center
                }
            }
        };
        let members = match zone {
            Zone::Left => &others.left,
            Zone::Center => &others.center,
            Zone::Right => &others.right,
        };
        let index = others
            .positions(total, reserved, &width)
            .iter()
            .filter(|(k, left)| members.contains(k) && left + width(*k) / 2.0 < x)
            .count();
        (zone, index)
    }

    /// Diğer widget'lardan sonra pencere listesine kalan genişlik.
    pub fn room_for_apps(&self, total: f32, reserved: f32, width: impl Fn(Kind) -> f32) -> f32 {
        let others: f32 = self
            .zones()
            .into_iter()
            .filter(|zone| !zone.is_empty())
            .map(|zone| {
                let gaps: f32 = zone.windows(2).map(|pair| self.gap(pair[0], pair[1])).sum();
                let widths: f32 = zone.iter().filter(|k| **k != Kind::Apps).map(|k| width(*k)).sum();
                widths + gaps + self.pad(zone[0]) + self.pad(zone[zone.len() - 1])
            })
            .sum();
        (total - 2.0 * (EDGE + BETWEEN) - reserved - others).max(0.0)
    }

    pub fn toggle_switch(&mut self, switch: Switch) {
        match self.quick.iter().position(|s| *s == switch) {
            Some(at) => drop(self.quick.remove(at)),
            None => self.quick.push(switch),
        }
    }

    pub fn toggle_key(&mut self, kind: Kind) {
        match self.keys.iter().position(|k| *k == kind) {
            Some(at) => drop(self.keys.remove(at)),
            None => self.keys.push(kind),
        }
    }
}

/// Kartların panelde oturduğu sütun ve satır. Her kart sığdığı ilk boşluğa
/// girer: geniş kartın bıraktığı yere sonraki dar kart geçer, arada delik kalmaz.
pub fn grid(cards: &[Card], columns: usize) -> Vec<(usize, usize)> {
    let mut taken: Vec<Vec<bool>> = Vec::new();
    cards
        .iter()
        .map(|card| {
            let span = card.info().span.min(columns);
            let mut row = 0;
            loop {
                if row == taken.len() {
                    taken.push(vec![false; columns]);
                }
                if let Some(column) = (0..=columns - span).find(|c| !taken[row][*c..c + span].contains(&true)) {
                    taken[row][column..column + span].fill(true);
                    return (column, row);
                }
                row += 1;
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use Kind::*;

    fn hundred(_: Kind) -> f32 {
        100.0
    }

    /// Klasik düzende uygulamalar başlatın hemen yanında durur, orta bölge ortalanır.
    #[test]
    fn classic_layout_sits_close_together() {
        let layout = Layout { left: vec![Clock], ..Layout::default() }.to_classic();
        assert_eq!((layout.left.len(), layout.panel.clone()), (0, first_cards()));
        let width = |kind| if kind == Apps { 420.0 } else { 40.0 };
        let placed = layout.positions(1920.0, 10.0, width);
        let at = |kind| placed.iter().find(|(k, _)| *k == kind).unwrap().1;
        assert_eq!(at(Apps) - at(SearchBox), 40.0 + CLOSE);
        assert_eq!(at(Start) + at(Apps) + 420.0, 1920.0);
        assert_eq!(at(Clock) + 40.0, 1920.0 - EDGE - 10.0);
        // Dosyaya yazılmaz; hangi dosyadan okunduğundan bellidir.
        assert!(!toml::to_string(&layout).unwrap().contains("classic"));
    }

    fn sample() -> Layout {
        Layout { left: vec![Clock], center: vec![Apps], right: vec![Ram, Battery], ..Layout::default() }
    }

    #[test]
    fn the_first_board_has_what_a_taskbar_has() {
        let first = Layout::default();
        assert!([Start, SearchBox, Island, Apps, Tray, QuickPanel, Clock].iter().all(|kind| first.contains(*kind)));
        // Dar ekranda, müzik çalarken de hiçbiri ötekinin üstüne binmez.
        let fixed = |kind| match kind {
            Island => 320.0,
            SearchBox => 188.0,
            Clock => 90.0,
            _ => 44.0,
        };
        let width = |kind| if kind == Apps { first.room_for_apps(1280.0, 10.0, fixed) } else { fixed(kind) };
        assert!(width(Apps) > 300.0, "{}", width(Apps));
        let placed = first.positions(1280.0, 10.0, width);
        assert!(placed.windows(2).all(|pair| pair[0].1 + width(pair[0].0) <= pair[1].1), "{placed:?}");
    }

    /// Eskiden iki ayrı widget'tı ve ikisi de aynı paneli açıyordu.
    #[test]
    fn old_quick_settings_become_the_quick_panel() {
        let right = |text: &str| Layout::parse(&format!("right = [{text}]")).unwrap().right;
        assert_eq!(right(r#""tray", "status", "clock""#), [Tray, QuickPanel, Clock]);
        assert_eq!(right(r#""quickpanel", "status", "tray""#), [QuickPanel, Tray]);
    }

    #[test]
    fn a_widget_keeps_the_color_it_was_given() {
        let mut layout = sample();
        layout.set_color(Clock, Accent::Red);
        layout.set_color(Ram, Accent::Plain);
        let read = Layout::parse(&toml::to_string(&layout).unwrap()).unwrap();
        assert_eq!((read.hue(Clock), read.hue(Ram), read.hue(Battery)), (1025.0, 2000.0, Battery.info().hue));
        assert_eq!(read.to_classic().colors, layout.colors);
        layout.set_color(Clock, Accent::Auto);
        layout.set_color(Ram, Accent::Auto);
        assert_eq!(layout, sample());
        // Bilinmeyen ad ya da renk yerleşimin geri kalanını bozmaz.
        let odd = Layout::parse("left = [\"clock\"]\n[colors]\nclock = \"kirmizi\"\nyok = \"red\"\nram = \"teal\"\n").unwrap();
        assert_eq!((odd.left, odd.colors.len()), (vec![Clock], 1));
    }

    #[test]
    fn zones_are_laid_out_from_their_edges() {
        assert_eq!(
            sample().positions(1000.0, 0.0, hundred),
            [(Clock, 13.0), (Apps, 450.0), (Ram, 786.0), (Battery, 887.0)]
        );
        assert_eq!(sample().positions(1000.0, 10.0, hundred)[3], (Battery, 877.0));
    }

    #[test]
    fn neighbours_share_a_background_and_apps_stand_alone() {
        let layout = Layout { left: vec![Clock, Ram, Apps, Island, Battery], center: vec![], right: vec![], ..Layout::default() };
        let placed = layout.positions(2000.0, 0.0, hundred);
        // Saat ile RAM birlikte, pencereler ayrı, ada kendi zeminini çizer, pil ayrı.
        assert_eq!(layout.pills(&placed, hundred), [(8.0, 211.0), (227.0, 110.0), (453.0, 110.0)]);
        assert_eq!(layout.at(placed[1].1 + 50.0, 2000.0, 0.0, hundred), Some(Ram));
        assert_eq!(layout.at(1900.0, 2000.0, 0.0, hundred), None);
    }

    /// Windows 10'daki gibi: uygulamalar en solda, soldaki widget'lar onlardan sonra.
    #[test]
    fn the_middle_can_lean_to_either_side() {
        let starts = |align| Layout { align, ..sample() }.positions(1000.0, 0.0, hundred);
        assert_eq!(starts(Align::Left), [(Clock, 131.0), (Apps, 13.0), (Ram, 786.0), (Battery, 887.0)]);
        assert_eq!(starts(Align::Right), [(Clock, 13.0), (Apps, 668.0), (Ram, 786.0), (Battery, 887.0)]);
        let alone = Layout { align: Align::Right, left: vec![], right: vec![], ..sample() };
        assert_eq!(alone.positions(1000.0, 10.0, hundred), [(Apps, 877.0)]);
    }

    #[test]
    fn drops_follow_a_leaning_middle() {
        let target = |align, x| Layout { align, ..sample() }.target(Weather, x, 1000.0, 0.0, hundred);
        assert_eq!([20.0, 110.0, 140.0, 400.0, 700.0].map(|x| target(Align::Left, x)), [(Zone::Center, 0), (Zone::Center, 1), (Zone::Left, 0), (Zone::Left, 1), (Zone::Right, 0)]);
        assert_eq!([20.0, 300.0, 670.0, 770.0, 900.0].map(|x| target(Align::Right, x)), [(Zone::Left, 0), (Zone::Left, 1), (Zone::Center, 0), (Zone::Center, 1), (Zone::Right, 1)]);
        // Boş kalan bölgelere yine girilir, dolu komşularının sırası da bozulmaz.
        let empty = |align, x| Layout { align, center: vec![], ..sample() }.target(Apps, x, 1000.0, 0.0, hundred);
        assert_eq!([20.0, 90.0].map(|x| empty(Align::Left, x)), [(Zone::Center, 0), (Zone::Left, 1)]);
        assert_eq!(empty(Align::Right, 700.0), (Zone::Center, 0));
        let bare = |align, x| Layout { align, left: vec![], center: vec![], right: vec![], ..Layout::default() }.target(Apps, x, 1000.0, 0.0, hundred).0;
        assert_eq!([100.0, 400.0, 900.0].map(|x| bare(Align::Left, x)), [Zone::Center, Zone::Left, Zone::Right]);
        assert_eq!([100.0, 600.0, 900.0].map(|x| bare(Align::Right, x)), [Zone::Left, Zone::Center, Zone::Right]);
        // Uygulamalar barın çoğunu kaplasa da ondan sonraki sol bölgeye bırakılabilir.
        let wide = |k| if k == Apps { 700.0 } else { 40.0 };
        assert_eq!(Layout { align: Align::Left, right: vec![], ..sample() }.target(Weather, 760.0, 1000.0, 0.0, wide), (Zone::Left, 1));
    }

    #[test]
    fn wide_center_moves_away_from_the_sides() {
        let width = |k| if k == Apps { 600.0 } else { 100.0 };
        let layout = Layout { left: vec![], center: vec![Apps], right: vec![Clock, Ram, Battery], ..Layout::default() };
        let placed = layout.positions(1000.0, 0.0, width);
        assert_eq!(placed[0].1 + 600.0 + PAD + BETWEEN + PAD, placed[1].1);
    }

    #[test]
    fn drop_point_picks_zone_and_order() {
        let layout = sample();
        let target = |x| layout.target(Clock, x, 1000.0, 0.0, hundred);
        assert_eq!(target(300.0), (Zone::Left, 0));
        assert_eq!(target(440.0), (Zone::Center, 0));
        assert_eq!(target(560.0), (Zone::Center, 1));
        assert_eq!(target(880.0), (Zone::Right, 1));
        assert_eq!(target(990.0), (Zone::Right, 2));
    }

    #[test]
    fn wide_cards_wrap_to_the_next_row() {
        use Card::*;
        assert_eq!(grid(&[Hourly, Clock, News, Clock], 2), [(0, 0), (0, 1), (0, 2), (1, 1)]);
        assert_eq!(grid(&[Clock, Clock, Clock, Clock, Clock], 2).last(), Some(&(0, 2)));
    }

    #[test]
    fn putting_an_existing_widget_moves_it() {
        let mut layout = sample();
        layout.put(Clock, Zone::Right, 1);
        assert_eq!(layout, Layout { left: vec![], center: vec![Apps], right: vec![Ram, Clock, Battery], ..Layout::default() });
    }

    #[test]
    fn removing_everything_leaves_an_empty_board() {
        let mut layout = sample();
        for kind in Kind::ALL {
            layout.remove(*kind);
        }
        assert!(layout.is_empty());
        assert_eq!(Layout::parse(&toml::to_string(&layout).unwrap()).unwrap(), layout);
    }

    #[test]
    fn every_widget_name_in_the_file_comment_is_accepted() {
        for kind in Kind::ALL {
            let layout = Layout::parse(&format!("left = [\"{}\"]", format!("{kind:?}").to_lowercase())).unwrap();
            assert_eq!(layout.left, [*kind]);
        }
    }

    #[test]
    fn widgets_that_no_longer_exist_are_skipped() {
        let old = "left = [\"gemini\", \"clock\", \"instagram\"]\npanel = [\"x\", \"deepseek\", \"calendar\", \"todos\"]\nquick = [\"yok\", \"dark\"]\n[widths]\ngoogle = 90\nclock = 96";
        let layout = Layout::parse(old).unwrap();
        assert_eq!((layout.left, layout.panel, layout.quick), (vec![Clock], vec![Card::Calendar, Card::Todos], vec![Switch::Dark]));
        assert_eq!(layout.widths, BTreeMap::from([(Clock, 96)]));
    }

    #[test]
    fn duplicates_in_the_file_are_dropped() {
        let layout = Layout::parse("left = [\"clock\"]\nright = [\"clock\", \"ram\"]").unwrap();
        assert_eq!(layout, Layout { left: vec![Clock], center: vec![], right: vec![Ram], ..Layout::default() });
    }

    #[test]
    fn panel_cards_move_and_leave() {
        let mut layout = Layout::parse("panel = [\"todos\", \"timer\", \"todos\"]").unwrap();
        assert_eq!(layout.panel, [Card::Todos, Card::Timer]);
        layout.put_card(Card::Todos, 1);
        layout.put_card(Card::Calendar, 9);
        assert_eq!(layout.panel, [Card::Timer, Card::Todos, Card::Calendar]);
        layout.remove_card(Card::Timer);
        assert_eq!(layout.panel, [Card::Todos, Card::Calendar]);
    }

    #[test]
    fn narrow_cards_fill_the_holes_of_wide_ones() {
        // Haberler iki sütun kaplar.
        let cards = [Card::Todos, Card::News, Card::Timer, Card::News, Card::Clock];
        assert_eq!(grid(&cards, 3), [(0, 0), (1, 0), (0, 1), (1, 1), (0, 2)]);
        assert_eq!(grid(&cards, 2), [(0, 0), (0, 1), (1, 0), (0, 2), (0, 3)]);
        assert_eq!(grid(&[Card::News, Card::News, Card::Todos], 3), [(0, 0), (0, 1), (2, 0)]);
    }

    #[test]
    fn opened_apps_grow_towards_the_end() {
        let start = |apps: f32, right: Vec<Kind>| {
            let layout = Layout { left: vec![], center: vec![Start, Apps], right, settled: 100, ..Layout::default() };
            layout.positions(1000.0, 0.0, |k| if k == Apps { apps } else { 100.0 })[0].1
        };
        assert_eq!(start(100.0, vec![]), start(300.0, vec![]));
        assert_eq!(start(60.0, vec![]), start(100.0, vec![]) + 20.0);
        // Sağdakilere dayanınca sola kayar, üstlerine binmez.
        assert!(start(600.0, vec![Clock, Ram]) < start(300.0, vec![Clock, Ram]));
    }

    #[test]
    fn apps_get_the_remaining_room() {
        let layout = sample();
        let room = layout.room_for_apps(1000.0, 0.0, hundred);
        let width = |k| if k == Apps { room } else { 100.0 };
        let placed = layout.positions(1000.0, 0.0, width);
        assert!((placed[1].1 + room + 2.0 * PAD + BETWEEN - placed[2].1).abs() < 0.01, "{placed:?}");
    }

    #[test]
    fn chosen_widths_are_kept_within_reason() {
        let mut layout = sample();
        layout.set_limit(Ram, Some(3));
        layout.set_limit(Clock, Some(96));
        layout.set_limit(Separator, Some(50));
        assert_eq!((layout.limit(Ram), layout.limit(Clock), layout.limit(Separator)), (Some(40), Some(96), None));
        assert_eq!(Layout::parse(&toml::to_string(&layout).unwrap()).unwrap(), layout);
        layout.set_limit(Ram, None);
        assert_eq!((layout.limit(Ram), layout.zone(Ram), layout.zone(Gpu)), (None, Some(Zone::Right), None));
    }

    #[test]
    fn quick_keys_come_and_go() {
        let mut layout = Layout::parse("left = []").unwrap();
        assert_eq!(layout.keys, first_keys());
        assert!(first_keys().iter().all(|k| KEYS.contains(k)));
        assert!(KEYS.iter().enumerate().all(|(i, k)| !KEYS[..i].contains(k)));
        layout.toggle_key(Kind::Picker);
        layout.toggle_key(Kind::Coin);
        assert!(!layout.keys.contains(&Kind::Picker) && layout.keys.last() == Some(&Kind::Coin));
        // Hepsi kaldırılınca boş kalır, ilk hali geri gelmez.
        layout.keys.clear();
        assert_eq!(Layout::parse(&toml::to_string(&layout).unwrap()).unwrap().keys, []);
    }

    #[test]
    fn quick_switches_come_and_go() {
        let mut layout = Layout::default();
        layout.toggle_switch(Switch::Lock);
        assert_eq!(layout.quick.last(), Some(&Switch::Lock));
        layout.toggle_switch(Switch::Lock);
        assert_eq!(layout.quick, first_switches());
    }
}
