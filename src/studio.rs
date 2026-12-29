//! Barı düzenleme ekranı: widget rafı, temalar ve davranış. Düzenlerken
//! yapılan her değişiklik geri alınabilir.

use std::cell::{Cell, RefCell};
use std::error::Error;

use slint::{ComponentHandle, ModelRc, SharedString};
use windows::Win32::Foundation::HWND;

use crate::lang::tr;
use crate::cards::list;
use crate::config::{Align, Config, Edge, Language, MAX_HEIGHT, MIN_HEIGHT, MIN_SOLID};
use crate::layout::Layout;
use crate::themes::{Accent, Shape, Style, Surface, Theme};
use crate::widgets::{GROUPS, Kind};
use crate::{App, Bead, Studio, SwitchCard, ThemeCard, change_config, popup, quick, with_app};

const SIZE: (f32, f32) = (960.0, 490.0);
/// Geri alınabilen adım sayısı.
const STEPS: usize = 60;

/// Aç kapa ayarları: simge, ad, açıklama, şimdiki hali, değiştiren.
pub type Switch = (&'static str, &'static str, &'static str, fn(&Config) -> bool, fn(&mut Config));

pub const SWITCHES: [Switch; 16] = [
    ("\u{E90E}", "Windows görev çubuğunu gizle", "mWT kapanınca kendiliğinden geri gelir", |c| c.hide_windows_taskbar, |c| {
        c.hide_windows_taskbar = !c.hide_windows_taskbar
    }),
    ("\u{E740}", "Pencere ekranı kaplayınca gizlensin", "Fareyi ekranın kenarına götürünce geri gelir", |c| c.hide_for_maximized, |c| {
        c.hide_for_maximized = !c.hide_for_maximized
    }),
    ("\u{E721}", "Win tuşu Uygulamalar'ı açsın", "Kapalıyken Windows'un Başlat menüsü açılır", |c| c.replace_start, |c| c.replace_start = !c.replace_start),
    ("\u{E7C4}", "Alt+Tab'ı mWT göstersin", "Arama ve pencere kapatma düğmesiyle", |c| c.replace_alt_tab, |c| c.replace_alt_tab = !c.replace_alt_tab),
    ("\u{E790}", "Her widget kendi renginde", "Kapalıyken hepsi vurgu renginde olur", |c| c.widget_colors, |c| c.widget_colors = !c.widget_colors),
    ("\u{E9D9}", "Göstergeler hep canlı kalsın", "Kapalıyken fare barın üstündeyken canlanır", |c| c.live_gauges, |c| c.live_gauges = !c.live_gauges),
    ("\u{E90D}", "Masaüstü düğmesi", "Barın sonundaki ince şerit", |c| c.show_desktop, |c| c.show_desktop = !c.show_desktop),
    ("\u{E767}", "Alarm ve sayaç ses çıkarsın", "Süre bitince kısa bir ses", |c| c.timer_sound, |c| c.timer_sound = !c.timer_sound),
    ("\u{E7E8}", "Bilgisayarla birlikte açılsın", "Oturum açılınca bar hazır olur", |c| c.start_with_windows, |c| c.start_with_windows = !c.start_with_windows),
    ("\u{E7F4}", "Bar bütün ekranlarda dursun", "Birden çok ekran bağlıyken her birinde", |c| c.every_screen, |c| c.every_screen = !c.every_screen),
    ("\u{E77F}", "Win+V'yi mWT açsın", "Kopyaladıkların bellekte durur, sabitlediklerin kalır", |c| c.replace_clipboard, |c| c.replace_clipboard = !c.replace_clipboard),
    ("\u{E722}", "Ekran görüntüsü dinamik adada belirsin", "Oradan istediğin yere sürüklenir", |c| c.show_captures, |c| c.show_captures = !c.show_captures),
    ("\u{F133}", "Yılbaşı efekti", "Barın üstüne renkli ışıklar asılır", |c| c.snow, |c| c.snow = !c.snow),
    ("\u{E995}", "Ses tuşlarında mWT göstergesi", "Windows'un ses kutusu çıkmaz, ses adada görünür", |c| c.replace_volume, |c| c.replace_volume = !c.replace_volume),
    ("\u{EA8F}", "Bildirimler adada belirsin", "Gelen bildirim adada birkaç saniye görünür", |c| c.show_news, |c| c.show_news = !c.show_news),
    ("\u{E8BE}", "Hafif mod", "Süsler kıpırdamaz; enerji tasarrufu açıkken de böyledir", |c| c.calm, |c| c.calm = !c.calm),
];

#[derive(Clone, PartialEq)]
struct State {
    layout: Layout,
    config: Config,
}

/// Adımlar ve şu an hangisinde olduğumuz.
#[derive(Default)]
struct History {
    states: Vec<State>,
    at: usize,
}

impl History {
    fn note(&mut self, change: impl FnOnce(&mut State)) {
        let Some(mut state) = self.states.get(self.at).cloned() else { return };
        change(&mut state);
        if state == self.states[self.at] {
            return;
        }
        self.states.truncate(self.at + 1);
        self.states.push(state);
        if self.states.len() > STEPS {
            self.states.remove(0);
        }
        self.at = self.states.len() - 1;
    }

    fn step(&mut self, by: isize) -> Option<State> {
        let to = self.at.checked_add_signed(by).filter(|to| *to < self.states.len())?;
        self.at = to;
        Some(self.states[to].clone())
    }
}

pub struct StudioBox {
    pub ui: Studio,
    hwnd: HWND,
    history: RefCell<History>,
    before: Cell<HWND>,
}

fn color([r, g, b]: [u8; 3]) -> slint::Color {
    slint::Color::from_rgb_u8(r, g, b)
}

fn names<T: Copy>(all: &[T], title: impl Fn(T) -> &'static str) -> ModelRc<SharedString> {
    list(all.iter().map(|item| title(*item).into()).collect())
}

fn place<T: PartialEq>(all: &[T], item: T) -> i32 {
    all.iter().position(|other| *other == item).unwrap_or(0) as i32
}

/// Grupların boncukları; simge ve renk grubun ilk widget'ından gelir.
pub fn beads() -> Vec<Bead> {
    let first = |group| Kind::ALL.iter().map(|k| k.info()).find(|i| i.group == group && i.hue >= 0.0);
    GROUPS.iter().enumerate().map(|(i, name)| Bead { name: tr(name).into(), glyph: first(i).map_or("", |f| f.glyph).into(), hue: first(i).map_or(0.0, |f| f.hue) }).collect()
}

pub fn switch_card((glyph, name, detail, on, _): &Switch, config: &Config) -> SwitchCard {
    SwitchCard { glyph: (*glyph).into(), name: tr(name).into(), detail: tr(detail).into(), on: on(config) }
}

/// Ayarların ekrandaki karşılığı.
pub fn show(ui: &Studio, config: &Config, tone: crate::palette::Tone, light: bool) {
    let cards = Theme::ALL.iter().map(|theme| {
        let c = theme.colors(tone, light);
        ThemeCard { name: theme.title().into(), board: color(c.board), panel: color(c.panel), accent: color(config.accent.apply(c).accent), light: c.light, glass: theme.is_glass(), duo: c.other.is_some(), second: color(c.other.map_or(c.panel, |o| o[0])), twin: color(c.other.map_or(c.accent, |o| o[1])) }
    });
    ui.set_themes(list(cards.collect()));
    ui.set_theme(place(Theme::ALL, config.theme));
    let colors = config.theme.colors(tone, light);
    ui.set_accents(list(Accent::ALL.iter().map(|a| color(a.apply(colors).accent)).collect()));
    ui.set_accent_names(names(Accent::ALL, Accent::title));
    ui.set_accent(place(Accent::ALL, config.accent));
    ui.set_shapes(names(Shape::ALL, Shape::title));
    ui.set_shape(place(Shape::ALL, config.shape));
    ui.set_surfaces(names(Surface::ALL, Surface::title));
    ui.set_surface(place(Surface::ALL, config.surface));
    ui.set_styles(names(Style::ALL, Style::title));
    ui.set_style(place(Style::ALL, config.style));
    ui.set_least_solid(MIN_SOLID as i32);
    ui.set_least_size(MIN_HEIGHT as i32);
    ui.set_most_size(MAX_HEIGHT as i32);
    ui.set_solid((config.solid - MIN_SOLID) as f32 / (100 - MIN_SOLID) as f32);
    ui.set_size((config.height - MIN_HEIGHT) as f32 / (MAX_HEIGHT - MIN_HEIGHT) as f32);
    ui.set_edges(names(Edge::ALL, Edge::title));
    ui.set_edge(place(Edge::ALL, config.edge));
    ui.set_aligns(names(Align::ALL, |align| align.title(config.edge.is_upright())));
    ui.set_align(place(Align::ALL, config.align));
    ui.set_languages(names(Language::ALL, Language::title));
    ui.set_language(place(Language::ALL, config.language));
    ui.set_version(env!("CARGO_PKG_VERSION").into());
    ui.set_switches(list(
        SWITCHES.iter().map(|switch| switch_card(switch, config)).collect(),
    ));
}

fn between(share: f32, least: u32, most: u32) -> u32 {
    least + (share.clamp(0.0, 1.0) * (most - least) as f32).round() as u32
}

impl StudioBox {
    pub async fn new() -> Result<Self, Box<dyn Error>> {
        let ui = Studio::new()?;
        ui.global::<crate::Resize>().on_at(crate::icon::sized);
        let hwnd = popup::hwnd(ui.window()).await?;
        popup::prepare(hwnd, false);
        crate::glass::watch(hwnd, &ui);
        ui.set_groups(list(beads()));
        ui.on_drag_started(|row| _ = with_app(|app| app.board.drag_started(Kind::ALL[row as usize], true)));
        ui.on_drag_moved(|| _ = with_app(|app| app.board.drag_moved()));
        ui.on_drag_ended(|| _ = with_app(|app| app.board.drag_ended()));
        ui.on_filtered(|group, text| _ = with_app(|app| app.studio.ui.set_found(app.board.filter(group as usize, &text))));
        ui.on_wants_keyboard(|| _ = with_app(|app| app.studio.before.set(popup::take_keyboard(app.studio.hwnd))));
        ui.on_leave_keyboard(|| _ = with_app(|app| app.studio.leave_keyboard()));
        ui.on_pick_theme(|i| pick(move |c| c.theme = Theme::ALL[i as usize]));
        ui.on_pick_accent(|i| pick(move |c| c.accent = Accent::ALL[i as usize]));
        ui.on_pick_shape(|i| pick(move |c| c.shape = Shape::ALL[i as usize]));
        // Düzen seçilince hazır görünüş bırakılır, yoksa seçilen görünmezdi.
        ui.on_pick_surface(|i| pick(move |c| (c.surface, c.style) = (Surface::ALL[i as usize], Style::Own)));
        ui.on_pick_style(|i| pick(move |c| c.style = Style::ALL[i as usize]));
        ui.on_set_solid(|to| pick(move |c| c.solid = between(to, MIN_SOLID, 100)));
        ui.on_set_size(|to| pick(move |c| c.height = between(to, MIN_HEIGHT, MAX_HEIGHT)));
        ui.on_flip(|i| pick(SWITCHES[i as usize].4));
        ui.on_pick_edge(|i| pick(move |c| c.edge = Edge::ALL[i as usize]));
        ui.on_pick_align(|i| pick(move |c| c.align = Align::ALL[i as usize]));
        ui.on_pick_language(|i| pick(move |c| c.language = Language::ALL[i as usize]));
        ui.on_undo(|| _ = with_app(|app| app.studio.step(app, -1)));
        ui.on_redo(|| _ = with_app(|app| app.studio.step(app, 1)));
        ui.on_new_folder(|| _ = with_app(crate::folders::create));
        ui.on_open_file(|| _ = with_app(|app| app.edit_file("config.toml")));
        ui.on_done(|| _ = with_app(|app| app.set_editing(false)));
        Ok(Self { ui, hwnd, history: RefCell::default(), before: Cell::default() })
    }

    fn leave_keyboard(&self) {
        let before = self.before.take();
        if !before.is_invalid() {
            popup::return_keyboard(self.hwnd, before);
        }
    }

    pub fn opened(&self, app: &App) {
        let start = State { layout: app.board.layout(), config: app.bar.config() };
        self.history.replace(History { states: vec![start], at: 0 });
        self.ui.invoke_reset();
        app.board.load_icons();
        self.ui.set_found(app.board.filter(self.ui.get_group() as usize, ""));
        self.show_steps();
        self.sync(app);
        self.place(app);
    }

    /// Buraya kadarki adımlar unutulur, şu anki hal ilk adım olur.
    pub fn forget_steps(&self) {
        {
            let mut history = self.history.borrow_mut();
            let last = history.states.get(history.at).cloned();
            *history = History { states: last.into_iter().collect(), at: 0 };
        }
        self.show_steps();
    }

    pub fn closed(&self) {
        self.leave_keyboard();
        self.history.take();
        let _ = self.ui.hide();
    }

    pub fn place(&self, app: &App) {
        let spot = app.beside_middle(app.bar_length() / 2.0, fit!(app, self.ui, SIZE, 12.0), 12.0);
        popup::place(self.hwnd, spot.x, spot.y);
    }

    /// Ayar, tema ya da duvar kağıdı değişti.
    pub fn sync(&self, app: &App) {
        if app.bar.editing.get() {
            show(&self.ui, &app.bar.config(), app.tone.get(), !quick::is_dark());
        }
    }

    pub fn layout_changed(&self, layout: &Layout) {
        self.note(|state| state.layout = layout.clone());
    }

    pub fn config_changed(&self, config: Config, layout: Layout) {
        self.note(|state| *state = State { layout, config });
    }

    fn note(&self, change: impl FnOnce(&mut State)) {
        self.history.borrow_mut().note(change);
        self.show_steps();
    }

    fn step(&self, app: &App, by: isize) {
        let state = self.history.borrow_mut().step(by);
        if let Some(state) = state {
            let classic = state.layout.classic;
            app.board.replace(state.layout, classic);
            change_config(app, |config| *config = state.config);
        }
        self.show_steps();
    }

    fn show_steps(&self) {
        let history = self.history.borrow();
        self.ui.set_can_undo(history.at > 0);
        self.ui.set_can_redo(history.at + 1 < history.states.len());
    }
}

fn pick(change: impl FnOnce(&mut Config)) {
    with_app(|app| change_config(app, change));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_go_back_and_forth() {
        let config = Config { height: 40, ..Default::default() };
        let mut history = History { states: vec![State { layout: Layout::default(), config }], at: 0 };
        for height in [41, 42, 42] {
            history.note(|s| s.config.height = height);
        }
        assert_eq!(history.states.len(), 3);
        assert_eq!(history.step(-1).unwrap().config.height, 41);
        // Geri alınan hali uygulamak yeni bir adım sayılmaz.
        history.note(|s| s.config.height = 41);
        assert_eq!(history.step(1).unwrap().config.height, 42);
        assert!(history.step(1).is_none());
        history.step(-2);
        history.note(|s| s.config.height = 50);
        assert_eq!((history.states.len(), history.at), (2, 1));
        for height in 0..200 {
            history.note(|s| s.config.height = height);
        }
        assert_eq!((history.states.len(), history.at), (STEPS, STEPS - 1));
    }

    #[test]
    fn sliders_reach_both_ends() {
        assert_eq!((between(0.0, 28, 64), between(1.0, 28, 64), between(0.5, 20, 100)), (28, 64, 60));
    }

    #[test]
    fn every_switch_flips_what_it_shows() {
        for (_, name, _, on, flip) in SWITCHES {
            let mut config = Config::default();
            let before = on(&config);
            flip(&mut config);
            assert_ne!(before, on(&config), "{name}");
        }
    }
}
