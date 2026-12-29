//! Sağ tık menüleri: bar, widget, uygulama, tepsi ve hızlı ayar kutusu.

use std::cell::{Cell, RefCell};
use std::error::Error;
use std::os::windows::process::CommandExt;
use std::rc::Rc;
use std::time::Duration;

use slint::{ComponentHandle, Global, Image, Model, ModelRc, Timer, TimerMode, VecModel};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::lang::tr;
use crate::config::Edge;
use crate::geometry::Spot;
use crate::jumps::{Jump, Jumps};
use crate::themes::Accent;
use crate::widgets::{Card, Kind};
use crate::{App, Menu, MenuRow, apps, launch, popup, search, with_app};

const WIDTH: f32 = 268.0;
const HEIGHT: f32 = 640.0;
const GAP: f32 = 8.0;
const FADE: Duration = Duration::from_millis(110);
/// Menünün sol kenarı farenin bu kadar solunda.
const POINTER: f32 = 24.0;
/// Simge ızgarasının kutu boyu ve çevresindeki boşluk. `menu.slint` ile aynı.
const CELL: f32 = 40.0;
const FRAME: f32 = 12.0;
/// Klasör kutusundaki bir uygulamanın eni; kutunun başlığı da en az iki sütunluk.
const FOLDER_CELL: f32 = 80.0;
/// Izgaradaki ad bu kadar bekleyince çıkar.
const LABEL_DELAY: Duration = Duration::from_millis(150);

const CHECK: &str = "\u{E73E}";
const MORE: &str = "\u{E76C}";

type Action = Rc<dyn Fn(&App)>;

/// Bir menü satırı ve seçilince yapılacak iş.
pub struct Item {
    row: MenuRow,
    action: Option<Action>,
    /// Satıra sağ tıklanınca.
    other: Option<Action>,
    /// Menü açık kalır; satırın işi yeni bir sayfa göstermektir.
    keeps_open: bool,
}

pub fn item(glyph: &str, text: impl Into<slint::SharedString>, action: impl Fn(&App) + 'static) -> Item {
    Item { row: MenuRow { glyph: glyph.into(), text: text.into(), ..Default::default() }, action: Some(Rc::new(action)), other: None, keeps_open: false }
}

pub fn header(icon: Image, glyph: &str, text: impl Into<slint::SharedString>) -> Item {
    Item { row: MenuRow { icon, glyph: glyph.into(), text: text.into(), header: true, ..Default::default() }, action: None, other: None, keeps_open: false }
}

pub fn separator() -> Item {
    Item { row: MenuRow { separator: true, ..Default::default() }, action: None, other: None, keeps_open: false }
}

impl Item {
    pub fn danger(mut self) -> Self {
        self.row.danger = true;
        self
    }

    fn check(mut self, on: bool) -> Self {
        self.row.mark = if on { CHECK } else { "" }.into();
        self
    }

    pub fn page(mut self) -> Self {
        self.row.mark = MORE.into();
        self.keeps_open = true;
        self
    }
}

type Page = fn(&App) -> Vec<Item>;

pub struct MenuBox {
    pub ui: Menu,
    hwnd: HWND,
    items: RefCell<Vec<Item>>,
    rows: Rc<VecModel<MenuRow>>,
    /// Pencerenin ekrandaki sol üst köşesi.
    corner: Cell<(i32, i32)>,
    /// Alt sayfadan geri dönünce gösterilecek menü.
    parent: Cell<Option<Page>>,
    /// Genişliği ya da rengi seçilen widget.
    page_of: Cell<Kind>,
    /// Açık olan uygulama klasörü.
    folder: RefCell<Option<String>>,
    /// Tepsi okuyla mı açıldı?
    of_tray: Cell<bool>,
    /// Her doldurulduğunda artar; geç gelen satırlar başka menüye girmesin.
    turn: Cell<u32>,
    before: Cell<HWND>,
    timer: Timer,
    /// Bardan çıkan fare barın etiketini susturur; ızgaranınki ayrı sayılır.
    label_timer: Timer,
}

impl MenuBox {
    pub async fn new() -> Result<Self, Box<dyn Error>> {
        let ui = Menu::new()?;
        ui.global::<crate::Resize>().on_at(crate::icon::sized);
        let hwnd = popup::hwnd(ui.window()).await?;
        popup::prepare(hwnd, false);
        crate::glass::watch(hwnd, &ui);
        popup::on_leave(hwnd, || {
            with_app(|app| {
                app.menu.close(false);
                app.quick.close_if_left();
                app.search.close_if_left();
            });
        });
        ui.on_chosen(|row| {
            with_app(|app| app.menu.chosen(app, row as usize));
        });
        ui.on_alternate(|row| {
            with_app(|app| {
                let other = app.menu.items.borrow().get(row as usize).and_then(|item| item.other.clone());
                if let Some(other) = other {
                    app.menu.close(true);
                    other(app);
                }
            });
        });
        // Esc alt sayfadan geri döner, ana sayfada kapatır.
        ui.on_dismissed(|| {
            with_app(|app| {
                if !app.menu.back(app) {
                    app.menu.close(true);
                }
            });
        });
        ui.on_back(|| {
            with_app(|app| app.menu.back(app));
        });
        ui.on_hovered(|row, x, y| {
            with_app(|app| app.menu.hovered(app, usize::try_from(row).ok(), x, y));
        });
        ui.on_pulled(|row, x, y, out, dropped| {
            with_app(|app| {
                let Some(folder) = app.menu.folder() else { return };
                // Çekilen simge kutunun dışında da görünsün diye pencerenin tamamı açılır.
                if dropped {
                    app.menu.ui.invoke_report_shape();
                } else {
                    let size = app.menu.ui.window().size();
                    popup::clip(app.menu.hwnd, 0, 0, size.width as i32, size.height as i32);
                }
                app.menu.label_timer.stop();
                app.hide_tooltip();
                let (corner, scale) = (app.menu.corner.get(), app.menu.ui.window().scale_factor());
                let at = (corner.0 + (x * scale) as i32, corner.1 + (y * scale) as i32);
                crate::folders::dragged(app, &folder, row as usize, at, out, dropped);
            });
        });
        ui.on_renamed(|name| {
            with_app(|app| {
                if let Some(folder) = app.menu.folder() {
                    app.apps.rename_folder(&folder, &name);
                }
            });
        });
        ui.on_shaped(|y, width, height| {
            with_app(|app| {
                let [y, width, height] = [y, width, height].map(|v| (v * app.scale()).round() as i32);
                popup::clip(app.menu.hwnd, 0, y, width, height);
            });
        });
        let rows = Rc::new(VecModel::default());
        ui.set_rows(ModelRc::from(rows.clone()));
        Ok(Self {
            ui,
            hwnd,
            items: RefCell::default(),
            rows,
            corner: Cell::default(),
            parent: Cell::default(),
            page_of: Cell::new(Kind::Apps),
            folder: RefCell::default(),
            of_tray: Cell::default(),
            turn: Cell::default(),
            before: Cell::default(),
            timer: Timer::default(),
            label_timer: Timer::default(),
        })
    }

    pub fn is_open(&self) -> bool {
        self.ui.get_open()
    }

    /// Tepsi simgeleri mi açık?
    pub fn shows_grid(&self) -> bool {
        self.is_open() && self.ui.get_columns() > 0 && !self.ui.get_foldered()
    }

    /// Tepsi okunun açtığı kutu mu açık? Simge yoksa bir satırlık menüdür.
    pub fn is_tray(&self) -> bool {
        self.is_open() && self.of_tray.get()
    }

    pub fn mark_tray(&self) {
        self.of_tray.set(true);
    }

    pub fn folder(&self) -> Option<String> {
        self.folder.borrow().clone().filter(|_| self.is_open())
    }

    /// Klasörün içi: adı, simgeler ve ekleme düğmesi.
    pub fn open_folder(&self, app: &App, folder: &str, name: &str, items: Vec<Item>) {
        let columns = items.len().clamp(2, 3);
        let width = columns as f32 * FOLDER_CELL + FRAME;
        // Klavyeyle ya da düzenleme ekranından açılınca fare başka bir simgede kalmış olabilir.
        let hovered = app.apps.folder(app.here().hover_row.get()).as_deref() == Some(folder);
        let center = app.board.center_of(Kind::Apps).filter(|_| !hovered).unwrap_or(app.here().hover_center.get());
        app.close_popups();
        self.ui.set_folder_name(name.into());
        self.ui.set_foldered(true);
        self.open_at(items, columns, app.beside(center, (width, self.height(app)), GAP));
        self.folder.replace(Some(folder.to_owned()));
    }

    /// Klasörün adı yazılmaya hazır.
    pub fn edit_name(&self) {
        self.ui.invoke_edit_name();
    }

    /// Izgaradaki simgenin adı, simgenin üstünde.
    fn hovered(&self, app: &App, row: Option<usize>, x: f32, y: f32) {
        self.label_timer.stop();
        app.hide_tooltip();
        let Some(row) = row else { return };
        self.label_timer.start(TimerMode::SingleShot, LABEL_DELAY, move || {
            with_app(|app| {
                let Some(name) = app.menu.items.borrow().get(row).map(|item| item.row.text.clone()) else { return };
                let (left, top) = app.menu.corner.get();
                let scale = app.scale();
                app.show_label_at(name, left + (x * scale) as i32, (top + ((y - crate::LABEL) * scale) as i32).max(app.here().monitor().map_or(top, |m| m.area.top)));
            });
        });
    }

    fn back(&self, app: &App) -> bool {
        let Some(parent) = self.parent.take() else { return false };
        self.fill(parent(app));
        true
    }

    fn fill(&self, items: Vec<Item>) {
        self.turn.set(self.turn.get().wrapping_add(1));
        let rows: Vec<MenuRow> = items.iter().map(|item| item.row.clone()).collect();
        self.items.replace(items);
        self.rows.set_vec(rows);
        self.ui.invoke_reset();
    }

    /// Tepsi simgeleri: yalnızca logolar. `center` okun bardaki yeri.
    pub fn open_grid(&self, app: &App, items: Vec<Item>, center: f32) {
        let columns = columns(items.len());
        let width = columns as f32 * CELL + FRAME;
        self.ui.set_foldered(false);
        self.open_at(items, columns, app.beside(center, (width, self.height(app)), GAP));
    }

    /// Izgara açıkken simgeler değişti. Sayısı aynıysa seçim yerinde kalır.
    pub fn refill_grid(&self, items: Vec<Item>) {
        if items.len() != self.rows.row_count() {
            let foldered = self.ui.get_foldered();
            self.ui.set_columns(if foldered { items.len().clamp(2, 3) } else { columns(items.len()) } as i32);
            return self.fill(items);
        }
        for (row, item) in items.iter().enumerate() {
            if self.rows.row_data(row).as_ref() != Some(&item.row) {
                self.rows.set_row_data(row, item.row.clone());
            }
        }
        self.items.replace(items);
    }

    /// Farenin hizasında, bardan dışarı doğru açılır.
    pub fn open(&self, app: &App, items: Vec<Item>) {
        let at = app.here().along().map_or(0.0, |at| at as f32 / app.scale());
        // Yatay barda menünün sol kenarı farenin biraz solundan başlar.
        let center = if app.here().config().edge.is_upright() { at } else { at - POINTER + WIDTH / 2.0 };
        self.ui.set_foldered(false);
        self.open_at(items, 0, app.beside(center, (WIDTH, self.height(app)), GAP));
    }

    /// Bir panelin içinden, farenin tam yanında açılır.
    pub fn open_here(&self, app: &App, items: Vec<Item>) {
        let (bar, scale) = (app.here().rect(), app.scale());
        let screen = app.here().monitor().map_or(bar, |m| m.area);
        let [width, height, gap] = [WIDTH, self.height(app), GAP].map(|v| (v * scale) as i32);
        let (x, y) = app.here().cursor().map_or((bar.left, bar.top), |(x, y)| (bar.left + x, bar.top + y));
        let from_top = match app.here().config().edge {
            Edge::Top => true,
            Edge::Bottom => false,
            Edge::Left | Edge::Right => y * 2 < screen.top + screen.bottom,
        };
        let x = (x - (POINTER * scale) as i32).min(screen.right - width - gap).max(screen.left + gap);
        self.ui.set_foldered(false);
        // Boş yer içeriğin öbür ucundadır; pencere yine de ekranda kalsın.
        let y = if from_top { y.min(screen.bottom - height) } else { (y - height).max(screen.top) };
        self.open_at(items, 0, Spot { x, y, from_top });
    }

    /// Bir pencerenin içinde, farenin yanında açılır; aşağıda yer yoksa yukarı doğru.
    pub fn open_at_pointer(&self, app: &App, items: Vec<Item>) {
        let mut at = POINT::default();
        let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut at) };
        let scale = app.scale();
        let [width, height, gap] = [WIDTH, self.height(app), GAP].map(|v| (v * scale) as i32);
        let screen = app.here().monitor().map_or(app.here().rect(), |m| m.area);
        let tall = (items.len() as f32 * 38.0 * scale) as i32 + gap;
        let from_top = at.y + tall < screen.bottom - gap;
        self.ui.set_foldered(false);
        let x = at.x.min(screen.right - width - gap).max(screen.left + gap);
        let y = if from_top { at.y.min(screen.bottom - height) } else { (at.y - height).max(screen.top) };
        self.open_at(items, 0, Spot { x, y, from_top });
    }

    /// Pencerenin boyu; küçük ekranda menü kısalır, içi kayar.
    fn height(&self, app: &App) -> f32 {
        fit!(app, self.ui, (WIDTH, HEIGHT), GAP).1
    }

    /// `columns` sıfırsa alt alta satırlar, değilse simge ızgarası.
    fn open_at(&self, items: Vec<Item>, columns: usize, spot: Spot) {
        self.timer.stop();
        self.of_tray.set(false);
        self.folder.replace(None);
        self.ui.set_columns(columns as i32);
        self.ui.set_upward(!spot.from_top);
        self.corner.set((spot.x, spot.y));
        popup::place(self.hwnd, spot.x, spot.y);
        self.parent.set(None);
        self.fill(items);
        // Hızlı ayarların içinden açılınca klavye daha oradayken alınsın.
        popup::show_quietly(self.hwnd);
        if let Err(e) = self.ui.show() {
            return crate::log(&format!("menü açılamadı: {e}"));
        }
        self.before.set(popup::take_keyboard(self.hwnd));
        self.ui.invoke_reset();
        self.ui.set_open(true);
    }

    pub fn close(&self, give_back: bool) {
        if !self.ui.get_open() {
            return;
        }
        self.ui.set_open(false);
        self.label_timer.stop();
        with_app(App::hide_tooltip);
        if give_back {
            popup::return_keyboard(self.hwnd, self.before.get());
        }
        self.timer.start(TimerMode::SingleShot, FADE, || {
            with_app(|app| {
                let _ = app.menu.ui.hide();
            });
        });
    }

    fn chosen(&self, app: &App, row: usize) {
        let Some((action, keeps_open)) =
            self.items.borrow().get(row).and_then(|item| Some((item.action.clone()?, item.keeps_open)))
        else {
            return;
        };
        if !keeps_open {
            self.close(true);
        }
        action(app);
    }

    /// Uygulamanın kendi kısayolları bardan en uzağa konur: farenin altındaki
    /// satırlar yerinden oynamasın.
    fn add_jumps(&self, jumps: Jumps, title: slint::SharedString) {
        let mut items = self.items.take();
        // Klavyeyle ya da fareyle seçili satır seçili kalsın.
        let selected = self.ui.get_selected();
        let mut moved = 0;
        let mut rows = jump_items(jumps, title);
        if self.ui.get_upward() {
            rows.push(separator());
            let at = items.iter().take_while(|item| item.row.header).count();
            moved = rows.len() as i32;
            items.splice(at..at, rows);
        } else {
            items.push(separator());
            items.extend(rows);
        }
        self.fill(items);
        if selected >= 0 {
            self.ui.set_selected(selected + moved);
        }
    }

    pub fn show_page(&self, parent: Option<fn(&App) -> Vec<Item>>, items: Vec<Item>) {
        self.fill(items);
        self.parent.set(parent);
    }
}

/// Barda farenin altında ne varsa onun menüsü.
pub fn open_for_pointer(app: &App) {
    app.close_popups();
    let kind = app.board.under_pointer();
    if kind.is_some_and(|kind| kind == Kind::Apps || kind.side() > 0)
        && let Some(row) = app.here().hovered.get()
    {
        if let Some(folder) = app.apps.folder(row) {
            let name = app.apps.title(row).unwrap_or_default();
            return app.menu.open(app, crate::folders::items(app, &folder, &name));
        }
        if app.apps.program(row).is_some() {
            let program = app.apps.program(row).unwrap_or_default();
            return open_for_program(app, app_items(app, row, &program), program, app.apps.hwnd(row), app.apps.title(row).unwrap_or_default());
        }
    }
    app.menu.open(app, pointer_items(app, kind));
}

/// Uygulamanın menüsünü açar; son dosyaları ve kısayolları okununca eklenir.
pub fn open_for_program(app: &App, items: Vec<Item>, program: String, window: Option<HWND>, title: slint::SharedString) {
    app.menu.open(app, items);
    let turn = app.menu.turn.get();
    let (window, title) = (window.map(|hwnd| hwnd.0 as isize), title.to_string());
    crate::catalog::worker(move || {
        let id = window.and_then(|hwnd| {
            crate::icon::any_id(HWND(hwnd as *mut _))
        });
        let jumps = crate::jumps::read(&program, id);
        if !jumps.is_empty() {
            crate::on_app(move |app| {
                if app.menu.is_open() && app.menu.turn.get() == turn {
                    app.menu.add_jumps(jumps, title.into());
                }
            });
        }
    });
}

/// Menüde görünen kısayol sayısı; kalanı ayrı sayfada.
const JUMPS: usize = 6;

/// Son dosyalar ve kısayollar arasında yeri paylaştırır: biri azsa öteki doldurur.
fn share(recent: usize, tasks: usize) -> (usize, usize) {
    let all = recent + tasks <= JUMPS;
    // Hepsi sığmıyorsa bir satır "Hepsi" için kalır.
    let room = if all { JUMPS } else { JUMPS - 1 };
    let mine = tasks.min((room / 2).max(room.saturating_sub(recent)));
    (recent.min(room - mine), mine)
}

fn jump_items(jumps: Jumps, title: slint::SharedString) -> Vec<Item> {
    let rows = |list: &[Jump], glyph: &'static str| -> Vec<Item> {
        list.iter()
            .map(|jump| {
                let open = jump.open.clone();
                item(glyph, jump.name.as_str(), move |app| {
                    app.make_way();
                    crate::jumps::open(open.clone());
                })
            })
            .collect()
    };
    let both = move |recent: &[Jump], tasks: &[Jump]| {
        let mut items = rows(recent, "\u{E8A5}");
        if !recent.is_empty() && !tasks.is_empty() {
            items.push(separator());
        }
        items.extend(rows(tasks, "\u{E8A7}"));
        items
    };
    let (recent, tasks) = share(jumps.recent.len(), jumps.tasks.len());
    let mut items = both(&jumps.recent[..recent], &jumps.tasks[..tasks]);
    if recent + tasks < jumps.recent.len() + jumps.tasks.len() {
        items.push(item("\u{E712}", tr("Hepsi"), move |app| {
            let mut page = vec![header(Image::default(), "\u{E737}", title.clone())];
            page.extend(both(&jumps.recent, &jumps.tasks));
            app.menu.show_page(None, page);
        }).page());
    }
    items
}

fn pointer_items(app: &App, kind: Option<Kind>) -> Vec<Item> {
    let mut items = kind.map(|kind| widget_items(app, kind)).unwrap_or_default();
    if !items.is_empty() {
        items.push(separator());
    }
    items.extend(general_items(app));
    items
}

/// Bir widget'ın hazır genişlikleri.
fn width_items(app: &App, kind: Kind) -> Vec<Item> {
    let info = kind.info();
    let ready: &[(&str, u32)] = match kind {
        Kind::Apps => &[(tr("En çok 3 simge"), 126), (tr("En çok 5 simge"), 210), (tr("En çok 8 simge"), 336), (tr("En çok 12 simge"), 504)],
        Kind::Island => &[(tr("Yalnızca kapak"), 64), (tr("Kısa"), 190), (tr("Orta"), 250), (tr("Uzun"), 360)],
        Kind::Space | Kind::Space2 => &[(tr("Dar"), 12), (tr("Geniş"), 56), (tr("Çok geniş"), 120)],
        Kind::Hourly => &[(tr("Bir saat"), 72), (tr("İki saat"), 140), (tr("Üç saat"), 206)],
        Kind::CpuGraph => &[(tr("Yalnızca sayı"), 52), (tr("Yalnızca grafik"), 92)],
        Kind::Bars => &[(tr("Yazısız"), 56)],
        _ if kind.is_plain() => &[(tr("Kısa"), 64), (tr("Orta"), 110), (tr("Uzun"), 180)],
        _ => &[(tr("Yalnızca simge"), 40), (tr("Kısa"), 84), (tr("Orta"), 130), (tr("Uzun"), 200)],
    };
    let limit = app.board.limit(kind);
    let mut items = vec![header(Image::default(), info.glyph, info.title)];
    items.push(item("\u{E9A6}", tr("Kendiliğinden"), move |app| app.board.set_limit(kind, None)).check(limit.is_none()));
    for &(name, width) in ready {
        items.push(item("", name, move |app| app.board.set_limit(kind, Some(width))).check(limit == Some(width.max(kind.widths().map_or(0, |w| w.0)))));
    }
    items.push(separator());
    items.push(item("\u{E70F}", tr("Kenarından tutup ayarla"), |app| app.set_editing(true)));
    items
}

/// Rengin kendisini gösteren yuvarlak.
fn dot(color: Accent, light: bool) -> Image {
    let ink = match color.hue() {
        Some(hue) if hue < 2000.0 => slint::Color::from_oklch(if light { 0.5 } else { 0.84 }, if light { 0.13 } else { 0.125 }, hue - 1000.0, 1.0),
        _ => slint::Color::from_rgb_u8(128, 128, 134),
    };
    let mut pixels = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(44, 44);
    for (i, pixel) in pixels.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = ((i % 44) as f32 - 21.5, (i / 44) as f32 - 21.5);
        let cover = (15.5 - x.hypot(y)).clamp(0.0, 1.0);
        *pixel = slint::Rgba8Pixel::new(ink.red(), ink.green(), ink.blue(), (cover * 255.0) as u8);
    }
    Image::from_rgba8(pixels)
}

fn color_items(app: &App, kind: Kind) -> Vec<Item> {
    let info = kind.info();
    let (now, light) = (app.board.color(kind), crate::Theme::get(&app.menu.ui).get_light());
    let mut items = vec![header(Image::default(), info.glyph, info.title)];
    items.push(item("\u{E790}", tr("Kendi rengi"), move |app| app.board.set_color(kind, Accent::Auto)).check(now == Accent::Auto));
    for &color in &Accent::ALL[1..] {
        let mut choice = item("", color.title(), move |app| app.board.set_color(kind, color)).check(now == color);
        choice.row.icon = dot(color, light);
        items.push(choice);
    }
    items
}

fn widget_items(app: &App, kind: Kind) -> Vec<Item> {
    let info = kind.info();
    let mut items = vec![header(Image::default(), info.glyph, info.title)];
    if let Some(text) = app.tiles.quick_action(app, kind) {
        items.push(item("\u{E768}", text, move |app| app.tiles.pressed(app, kind)));
    }
    if info.card.is_some() && kind != Kind::Apps {
        items.push(item("\u{E8A7}", tr("Kartını aç"), move |app| app.tiles.open_card(app, kind)));
    }
    match kind {
        Kind::Island => items.push(item("\u{E8A7}", tr("Paneli aç"), |app| app.island.open_from_menu(app))),
        Kind::Tray => items.push(item("\u{E70E}", tr("Windows tepsisini göster"), |app| app.peek_taskbar())),
        Kind::Clock if !app.bar.config().edge.is_upright() => {
            let on = app.bar.config().clock_seconds;
            items.push(item("\u{E916}", tr("Saniyeyi göster"), move |app| crate::change_config(app, |c| c.clock_seconds = !on)).check(on));
        }
        Kind::Pomodoro => items.push(item("\u{E72C}", tr("Baştan başlat"), |app| app.tiles.reset_pomodoro(app))),
        Kind::Stopwatch => items.push(item("\u{E72C}", tr("Sıfırla"), |app| app.tiles.reset_stopwatch(app))),
        Kind::Counter => items.push(item("\u{E72C}", tr("Sıfırla"), |app| app.tiles.change_saved(|s| s.counter = 0))),
        Kind::Water => items.push(item("\u{E738}", tr("Bir bardak azalt"), |app| {
            app.tiles.change_saved(|s| s.water = s.water.saturating_sub(1));
        })),
        Kind::AppTime => items.push(item("\u{E72C}", tr("Sıfırla"), |app| {
            app.usage.clear();
            app.tiles.usage_changed(app);
            app.cards.refresh(app);
        })),
        _ => {}
    }
    if let Some((text, uri)) = settings_of(kind) {
        items.push(item("\u{E713}", text, move |_| launch(uri)));
    }
    if matches!(kind, Kind::Stock) {
        items.push(item("\u{E70F}", tr("Hisse listesini düzenle"), |app| app.edit_file("widgets.toml")));
    }
    if kind.widths().is_some() {
        items.push(item("\u{E9A6}", tr("Genişlik"), move |app| {
            app.menu.page_of.set(kind);
            app.menu.show_page(Some(|app| pointer_items(app, Some(app.menu.page_of.get()))), width_items(app, kind));
        }).page());
    }
    if kind.has_color() {
        items.push(item("\u{E790}", tr("Renk"), move |app| {
            app.menu.page_of.set(kind);
            app.menu.show_page(Some(|app| pointer_items(app, Some(app.menu.page_of.get()))), color_items(app, kind));
        }).page());
    }
    items.push(item("\u{E711}", tr("Bardan kaldır"), move |app| app.board.remove(kind)));
    items
}

fn settings_of(kind: Kind) -> Option<(&'static str, &'static str)> {
    use Kind::*;
    Some(match kind {
        Clock | Seconds | Analog | Flip | Words | Binary | World | Utc | Date | Week => (tr("Tarih ve saat ayarlarına git"), "ms-settings:dateandtime"),
        Volume | Mic => (tr("Ses ayarlarına git"), "ms-settings:sound"),
        Brightness => (tr("Ekran ayarlarına git"), "ms-settings:display"),
        DarkMode => (tr("Renk ayarlarına git"), "ms-settings:colors"),
        Connection | Net | LocalIp | Ping => (tr("Ağ ayarlarına git"), "ms-settings:network"),
        Headset => (tr("Bluetooth ayarlarına git"), "ms-settings:bluetooth"),
        Battery => (tr("Güç ayarlarına git"), "ms-settings:powersleep"),
        Notifications => (tr("Bildirim ayarlarına git"), "ms-settings:notifications"),
        Clipboard | Copied => (tr("Pano ayarlarına git"), "ms-settings:clipboard"),
        Disk | Drives => (tr("Depolama ayarlarına git"), "ms-settings:storagesense"),
        QuickPanel => (tr("Ayarlara git"), "ms-settings:"),
        Ram | Cpu | Gpu | CpuGraph | Bars | TopApp | Processes => (tr("Görev Yöneticisi'ni aç"), "taskmgr.exe"),
        _ => return None,
    })
}

/// Ad yazmak için kart açılır.
fn add_item(text: &str, card: Card) -> Item {
    item("\u{E710}", text, move |app| {
        let center = app.bar_length() / 2.0;
        app.island.toggle_card(app, card, center);
    })
}

fn profile_items(app: &App) -> Vec<Item> {
    let names = app.profiles.names().into_iter().enumerate();
    let mut items = vec![header(Image::default(), "\u{E748}", tr("Profiller"))];
    items.extend(names.map(|(row, (name, on))| item("\u{E748}", name, move |app| app.profiles.switch(app, row)).check(on)));
    items.push(add_item(tr("Profil ekle veya sil"), Card::Profiles));
    items
}

fn scene_items(app: &App) -> Vec<Item> {
    let names = app.scenes.names().into_iter().enumerate();
    let mut items = vec![header(Image::default(), "\u{E90D}", tr("Pencere düzenleri"))];
    items.extend(names.map(|(row, (name, _))| item("\u{E90D}", name, move |app| app.scenes.apply(app, row))));
    items.push(add_item(tr("Düzen kaydet veya sil"), Card::Scenes));
    items
}

/// Barın kendi menüsü.
fn general_items(app: &App) -> Vec<Item> {
    vec![
        item("\u{E70F}", tr("Barı düzenle"), |app| {
            app.studio.ui.set_page(0);
            app.set_editing(!app.bar.editing.get());
        }).check(app.bar.editing.get()),
        item("\u{E713}", tr("Görünüm ve davranış"), |app| {
            app.studio.ui.set_page(1);
            app.set_editing(true);
        }),
        item("\u{E8B7}", tr("Yeni klasör"), crate::folders::create),
        item("\u{E748}", tr("Profiller"), |app| app.menu.show_page(Some(general_items), profile_items(app))).page(),
        item("\u{E90D}", tr("Pencere düzenleri"), |app| app.menu.show_page(Some(general_items), scene_items(app))).page(),
        item("\u{E9D9}", tr("Görev Yöneticisi"), |_| launch("taskmgr.exe")),
        separator(),
        item("\u{E7E8}", tr("mWT'yi kapat"), |_| {
            let _ = slint::quit_event_loop();
        }),
    ]
}

fn app_items(app: &App, row: usize, program: &str) -> Vec<Item> {
    let window = app.apps.hwnd(row);
    let title = app.apps.title(row).unwrap_or_default();
    let mut items = vec![header(app.apps.icon(row), "\u{E737}", title.clone())];
    items.extend(program_items(app, program, window));
    items
}

pub fn program_items(app: &App, program: &str, window: Option<HWND>) -> Vec<Item> {
    let mut items = Vec::new();
    let known = crate::folders::can_hold(program);
    // Dosyası olmayan mağaza uygulamalarının klasörü açılamaz.
    let file = !program.is_empty() && !program.starts_with("shell:");
    if known {
        let p = program.to_owned();
        items.push(item("\u{E78B}", if window.is_some() { tr("Yeni pencere") } else { tr("Aç") }, move |_| launch(&p)));
        let p = program.to_owned();
        items.push(item("\u{E7EF}", tr("Yönetici olarak aç"), move |_| search::open(&p, true)));
    }
    if file {
        let p = program.to_owned();
        items.push(item("\u{E838}", tr("Dosya konumunu aç"), move |_| reveal(&p)));
    }
    if known && app.apps.folder_of(program).is_none() {
        let pinned = app.apps.is_pinned(program);
        let p = program.to_owned();
        let text = if pinned { tr("Sabitlemeyi kaldır") } else { tr("Bara sabitle") };
        items.push(item(if pinned { "\u{E77A}" } else { "\u{E718}" }, text, move |app| {
            if app.apps.is_pinned(&p) {
                return app.apps.toggle_pin(&p, "");
            }
            crate::folders::named(p.clone(), |app, p, name| app.apps.toggle_pin(&p, &name));
        }));
        let p = program.to_owned();
        items.push(item("\u{E8B7}", tr("Klasöre koy"), move |app| {
            app.menu.show_page(None, crate::folders::choices(app, &p));
        }).page());
    }
    let Some(hwnd) = window else { return items };
    if !items.is_empty() {
        items.push(separator());
    }
    unsafe {
        if IsIconic(hwnd).as_bool() {
            items.push(item("\u{E923}", tr("Geri getir"), move |_| popup::focus(hwnd)));
        } else {
            items.push(item("\u{E921}", tr("Küçült"), move |_| apps::show(hwnd, SW_MINIMIZE)));
        }
        if IsZoomed(hwnd).as_bool() {
            items.push(item("\u{E923}", tr("Önceki boyuta getir"), move |_| apps::show(hwnd, SW_RESTORE)));
        } else {
            items.push(item("\u{E922}", tr("Ekranı kapla"), move |_| {
                apps::show(hwnd, SW_MAXIMIZE);
                popup::focus(hwnd);
            }));
        }
    }
    items.push(separator());
    items.push(item("\u{E8BB}", tr("Pencereyi kapat"), move |_| {
        apps::close(hwnd);
    }));
    let all = app.apps.windows_of(program);
    // Dosyası okunamayan veya başka programları çalıştıran programların
    // pencereleri birbirinin olmayabilir.
    if known && all.len() > 1 {
        items.push(item("\u{E8BB}", trf!("{} pencerenin hepsini kapat", all.len()), move |_| {
            for hwnd in &all {
                apps::close(*hwnd);
            }
        }));
    }
    items.push(
        item("\u{E7BA}", tr("Kapanmaya zorla"), move |app| {
            app.menu.show_page(None, vec![
                header(Image::default(), "\u{E7BA}", tr("Kaydedilmemiş iş silinir")),
                item("\u{E7BA}", tr("Evet, zorla kapat"), move |_| apps::kill(hwnd)).danger(),
                item("\u{E711}", tr("Vazgeç"), |_| {}),
            ]);
        })
        .danger()
        .page(),
    );
    items
}

/// Dosyayı klasöründe seçili gösterir.
pub fn reveal(path: &str) {
    if let Err(e) = std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{path}\"")).spawn() {
        crate::log(&format!("dosya konumu açılamadı: {e}"));
    }
}

/// Hızlı ayarlardan: kutunun Windows'taki ayarı.
pub fn settings_items_of(name: &str, uri: &'static str) -> Vec<Item> {
    vec![
        header(Image::default(), "\u{E713}", name),
        item("\u{E713}", tr("Ayarlara git"), move |app| {
            app.quick.close(false);
            launch(uri);
        }),
    ]
}

/// Izgaranın sütun sayısı. Kareye yakın dursun, Windows'unki gibi en çok beş sütun.
fn columns(count: usize) -> usize {
    (1..5).find(|c| c * c >= count).unwrap_or(5)
}

/// Klasördeki bir uygulama.
pub fn cell(name: String, icon: Image, running: bool, open: impl Fn(&App) + 'static, more: impl Fn(&App) + 'static) -> Item {
    let mut cell = item("\u{E737}", name, open);
    cell.row.icon = icon;
    cell.row.mark = if running { "•" } else { "" }.into();
    cell.other = Some(Rc::new(more));
    cell
}

/// Bir tepsi simgesi: tıklama uygulamaya, sağ tıklama uygulamanın menüsüne gider.
/// `stays`: ızgara açık kalır ki çift tıklama da ulaşsın.
pub fn tray_cell(row: usize, name: String, icon: Image, stays: bool) -> Item {
    let mut cell = item("\u{E70E}", name, move |app| app.tiles.tray_clicked(app, row));
    cell.row.icon = icon;
    cell.other = Some(Rc::new(move |app| app.tiles.tray_menu(app, row)));
    cell.keeps_open = stays;
    cell
}

/// Tepside hiç simge yokken.
pub fn empty_tray() -> Vec<Item> {
    vec![header(Image::default(), "\u{E70E}", tr("Arka planda çalışan yok"))]
}

/// Asıl menüsü okunamayan tepsi uygulaması için.
pub fn tray_items(app: &App, name: &str, icon: Image, path: String) -> Vec<Item> {
    let mut items = vec![header(icon, "\u{E70E}", name)];
    items.extend(program_items(app, &path, apps::window_of(&path)));
    items.push(separator());
    items.push(item("\u{E70E}", tr("Windows tepsisini göster"), |app| app.peek_taskbar()));
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_and_shortcuts_share_the_room() {
        assert_eq!([share(0, 0), share(2, 3), share(0, 6), share(6, 0)], [(0, 0), (2, 3), (0, 6), (6, 0)]);
        assert_eq!([share(8, 0), share(8, 8), share(1, 8), share(8, 1)], [(5, 0), (3, 2), (1, 4), (4, 1)]);
    }

    #[test]
    fn grids_stay_close_to_square() {
        assert_eq!([1, 2, 4, 5, 9, 10, 17, 40].map(columns), [1, 2, 2, 3, 3, 4, 5, 5]);
    }
}
