//! Tahta: yerleşimi arayüze taşır, düzenleme modunda sürüklemeyi yönetir.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::time::Duration;

use slint::platform::WindowEvent;
use slint::{ComponentHandle, Global, Image, Model, ModelRc, Timer, TimerMode, VecModel};

use crate::config::Config;
use crate::layout::{self, Accent, Align, Card, Kind, Layout, Switch, Zone};
use crate::matching::fold;
use crate::{App, Bar, CardItem, Data, PaletteItem, PillItem, WidgetItem};

/// Bu kadar uzaklaşınca widget bardan çıkmış sayılır (mantıksal piksel).
const LEAVE_DISTANCE: f32 = 24.0;
/// Bundan az oynayan fare sürükleme değil tıklamadır.
const CLICK_DISTANCE: f32 = 5.0;
/// Widget bu kadar basılı tutulunca yerinden çekilebilir.
const HOLD: Duration = Duration::from_millis(420);

struct Drag {
    kind: Kind,
    before: Layout,
    start: (f32, f32),
    /// Farenin widget'ın sol kenarına uzaklığı.
    grab: f32,
    from_palette: bool,
    moved: bool,
    x: f32,
    leaving: bool,
}

/// Düzenleme kapalıyken basılı tutulan widget.
#[derive(Clone, Copy, Default)]
enum Hold {
    #[default]
    None,
    /// Basıldı, süre dolmadı.
    Waiting(Kind, (f32, f32)),
    /// Süre doldu; fare oynarsa yerinden çekilir, oynamazsa sıradan bir tıklamadır.
    Ready(Kind, (f32, f32)),
    Dragging,
}

/// Sürüklenen bir uygulama simgesinin gireceği yer.
enum Landing {
    /// Var olan bir gruba (0 bütün uygulamalar), kaçıncı sıraya.
    Group(usize, usize),
    /// Yeni açılacak yan grup ve bardaki yeri.
    New(usize, Zone, usize),
}

/// Kenarından tutulan widget.
struct Resize {
    kind: Kind,
    before: Layout,
    start: f32,
    width: f32,
    /// Farenin bir pikseli genişliği kaç piksel değiştirir?
    share: f32,
}

/// Tahtanın bir ekrandaki görünüşü: aynı widget'lar, o barın enine göre dizili.
pub struct Face {
    ui: slint::Weak<Bar>,
    widths: Vec<Cell<f32>>,
    widgets: Rc<VecModel<WidgetItem>>,
    pills: Rc<VecModel<PillItem>>,
}

impl Face {
    /// `changed`: barın eni ya da bir widget'ın eni değişti.
    pub fn new(ui: &Bar, changed: impl Fn() + Clone + 'static) -> Rc<Self> {
        let face = Rc::new(Self {
            ui: ui.as_weak(),
            widths: vec![Cell::default(); Kind::ALL.len()],
            widgets: Rc::new(Kind::ALL.iter().copied().map(item).collect::<Vec<_>>().into()),
            pills: Rc::default(),
        });
        let names: Vec<slint::SharedString> = Kind::ALL.iter().map(|k| k.info().title.into()).collect();
        ui.global::<crate::Data>().set_widget_names(names.as_slice().into());
        ui.set_widgets(face.widgets.clone().into());
        ui.set_pills(face.pills.clone().into());
        ui.on_resized(changed.clone());
        let f = Rc::downgrade(&face);
        ui.on_widget_width(move |row, width| {
            // Gizlenen widget'ın genişliği 0 gelir; sonraki sürükleme için eskisi kalsın.
            if width > 0.0 && f.upgrade().is_some_and(|f| f.widths[row as usize].replace(width) != width) {
                changed();
            }
        });
        face
    }

    fn width(&self, kind: Kind) -> f32 {
        self.widths[index(kind)].get()
    }

    fn total(&self) -> f32 {
        self.ui.upgrade().map_or(0.0, |ui| size(&ui).0)
    }

    /// Widget'ları dizer; yerlerini döndürür. Bar daha açılmadıysa boş döner.
    fn arrange(&self, layout: &Layout, reserved: f32, drag: Option<&Drag>, resizing: Option<Kind>) -> Vec<(Kind, f32)> {
        let total = self.total();
        let Some(ui) = self.ui.upgrade().filter(|_| total > 0.0) else { return Vec::new() };
        // Seçilen genişlikler yatay bar içindir; dik barda yalnızca bar boyunca olanlar geçer.
        let upright = Data::get(&ui).get_upright();
        let placed = layout.positions(total, reserved, |k| self.width(k));
        let pills = layout.pills(&placed, |k| self.width(k));
        crate::cards::sync_rows(&self.pills, pills.into_iter().map(|(x, width)| PillItem { x, width }).collect());
        Data::get(&ui).set_apps_max_width(layout.room_for_apps(total, reserved, |k| self.width(k)));
        ui.set_empty(layout.is_empty());
        ui.set_thirds(layout.align == Align::Center);
        for kind in Kind::ALL.iter().copied() {
            let place = placed.iter().find(|(k, _)| *k == kind).map(|(_, x)| *x);
            let dragged = drag.filter(|drag| drag.kind == kind);
            update(&self.widgets, index(kind), |item| {
                item.shown = place.is_some() || dragged.is_some_and(|drag| !drag.from_palette);
                item.dragging = dragged.is_some();
                item.leaving = dragged.is_some_and(|drag| drag.leaving);
                item.limit = layout.limit(kind).filter(|_| !upright || matches!(kind, Kind::Apps | Kind::Space | Kind::Space2)).map_or(0.0, |width| width as f32);
                item.hue = layout.hue(kind);
                item.resizing = resizing == Some(kind);
                item.handle = match layout.zone(kind) {
                    Some(zone) if kind.widths().is_some() && !upright => if layout.growth(zone) < 0.0 { -1 } else { 1 },
                    _ => 0,
                };
                if let Some(x) = dragged.map(|drag| drag.x).or(place) {
                    item.x = x;
                }
            });
        }
        placed
    }
}

pub struct Board {
    ui: slint::Weak<Bar>,
    /// Ayarlardan gelir; yerleşim dosyasının ve geri almanın parçası değildir.
    align: Cell<Align>,
    /// Asıl barın görünüşü; düzenleme yalnızca onda yapılır.
    main: Rc<Face>,
    others: RefCell<Vec<Rc<Face>>>,
    /// Kullanıcının başında olduğu bar, asıl bar değilse.
    here: RefCell<Option<Rc<Face>>>,
    dir: PathBuf,
    layout: RefCell<Layout>,
    drag: RefCell<Option<Drag>>,
    resize: RefCell<Option<Resize>>,
    hold: Cell<Hold>,
    hold_timer: Timer,
    palette: Rc<VecModel<PaletteItem>>,
    cards: Rc<VecModel<CardItem>>,
    /// Sağ uçta masaüstü düğmesine ayrılan yer.
    reserved: Cell<f32>,
    /// Kart panelinde yan yana en çok kaç kart.
    columns: Cell<usize>,
}

/// Barın boyu ve kalınlığı, mantıksal piksel.
fn size(ui: &Bar) -> (f32, f32) {
    let (size, scale) = (ui.window().size(), ui.window().scale_factor());
    turned(ui, (size.width as f32 / scale, size.height as f32 / scale))
}

/// Dik barda ölçüler yer değiştirir: önce bar boyunca olan.
fn turned(ui: &Bar, (x, y): (f32, f32)) -> (f32, f32) {
    if Data::get(ui).get_upright() { (y, x) } else { (x, y) }
}

fn index(kind: Kind) -> usize {
    kind as usize
}

fn item(kind: Kind) -> WidgetItem {
    WidgetItem { style: kind.info().style, hue: kind.info().hue, side: kind.side() as i32, ..Default::default() }
}

fn card(kind: Kind) -> PaletteItem {
    let info = kind.info();
    PaletteItem {
        icon: Image::default(),
        name: info.title.into(),
        hint: info.hint.into(),
        glyph: info.glyph.into(),
        hue: info.hue,
        place: -1,
        on_board: false,
    }
}

fn panel_card(card: Card) -> CardItem {
    let info = card.info();
    CardItem {
        kind: info.kind,
        name: info.title.into(),
        glyph: info.glyph.into(),
        hue: info.hue,
        span: info.span as i32,
        column: 0,
        row: 0,
        shown: false,
    }
}

fn update<T: Clone + PartialEq + 'static>(model: &VecModel<T>, row: usize, change: impl FnOnce(&mut T)) {
    if let Some(old) = model.row_data(row) {
        let mut new = old.clone();
        change(&mut new);
        if new != old {
            model.set_row_data(row, new);
        }
    }
}

/// Klasik düzenin yerleşimi ayrı durur; ötekine dönünce o da olduğu gibi gelir.
fn file(dir: &Path, classic: bool) -> PathBuf {
    dir.join(if classic { "layout-classic.toml" } else { "layout.toml" })
}

fn load(dir: &Path, classic: bool) -> std::io::Result<Layout> {
    Layout::load(&file(dir, classic)).map(|layout| Layout { classic, ..layout })
}

/// Hiç düzenlenmemiş tahta. Dizüstünde pil de görünür.
fn first(battery: bool) -> Layout {
    let mut layout = Layout::default();
    if battery {
        layout.put(Kind::Battery, Zone::Right, 1);
    }
    layout
}

/// Dosyadaki yerleşim; klasik düzen ilk kez açılıyorsa hazır hali.
fn open(dir: &Path, classic: bool) -> Layout {
    load(dir, classic).unwrap_or_else(|e| {
        let fresh = e.kind() == std::io::ErrorKind::NotFound;
        if !fresh {
            crate::log(&format!("yerleşim okunamadı: {e}"));
            crate::config::set_aside(&file(dir, classic));
        }
        let layout = if classic { load(dir, false).unwrap_or_default().to_classic() } else { first(crate::system::battery().present) };
        if fresh && classic {
            write(dir, &layout);
        }
        layout
    })
}

fn write(dir: &Path, layout: &Layout) {
    if let Err(e) = layout.save(&file(dir, layout.classic)) {
        crate::log(&format!("yerleşim kaydedilemedi: {e}"));
    }
}

impl Board {
    pub fn new(ui: &Bar, dir: &Path, config: &Config) -> Rc<Self> {
        let layout = open(dir, config.surface.is_classic());
        let board = Rc::new_cyclic(|board: &Weak<Self>| {
            // Bar, uygulamanın geri kalanından önce açılır; widget'ların eni o sırada belli olur.
            let board = board.clone();
            let refresh = move || {
                if let Some(board) = board.upgrade() {
                    board.refresh();
                }
            };
            Self {
                ui: ui.as_weak(),
                main: Face::new(ui, refresh),
                others: RefCell::default(),
                here: RefCell::default(),
                dir: dir.into(),
                align: Cell::new(config.align),
                layout: RefCell::new(layout),
                drag: RefCell::default(),
                resize: RefCell::default(),
                hold: Cell::default(),
                hold_timer: Timer::default(),
                palette: Rc::new(Kind::ALL.iter().copied().map(card).collect::<Vec<_>>().into()),
                cards: Rc::new(Card::ALL.iter().copied().map(panel_card).collect::<Vec<_>>().into()),
                reserved: Cell::default(),
                columns: Cell::new(3),
            }
        });
        let b = board.clone();
        ui.on_drag_started(move |row| b.drag_started(Kind::ALL[row as usize], false));
        let b = board.clone();
        ui.on_drag_moved(move || b.drag_moved());
        let b = board.clone();
        ui.on_drag_ended(move || b.drag_ended());
        let b = board.clone();
        ui.on_removed(move |row| b.change(|layout| layout.remove(Kind::ALL[row as usize])));
        let b = board.clone();
        ui.on_resize_started(move |row| b.resize_started(Kind::ALL[row as usize]));
        let b = board.clone();
        ui.on_resize_moved(move || b.resize_moved());
        let b = board.clone();
        ui.on_resize_ended(move || b.resize_ended());
        let b = board.clone();
        ui.on_resize_reset(move |row| b.set_limit(Kind::ALL[row as usize], None));
        board.refresh();
        board
    }

    pub fn palette(&self) -> ModelRc<PaletteItem> {
        self.palette.clone().into()
    }

    /// Rafta görünecekler: arama boşsa grup, doluysa adı ya da açıklaması uyanlar.
    pub fn filter(&self, group: usize, text: &str) -> i32 {
        let query = fold(text.trim());
        let mut found = 0;
        for kind in Kind::ALL.iter().copied() {
            let info = kind.info();
            // Yan gruplar uygulama sürüklenince kendiliğinden açılır.
            let fits = if kind.side() > 0 { false } else if query.is_empty() { info.group == group } else { fold(info.title).contains(&query) || fold(info.hint).contains(&query) };
            update(&self.palette, index(kind), |card| card.place = if fits { found } else { -1 });
            found += fits as i32;
        }
        found
    }

    fn lay(&self, layout: Layout) -> Layout {
        let upright = self.ui.upgrade().is_some_and(|ui| Data::get(&ui).get_upright());
        // Simge başına yer ve hiçbiri yokkenki yazı, `AppsWidget`taki gibi.
        let (each, none) = if upright { (38, 38) } else { (42, 132) };
        let pinned = crate::apps::pinned() as u32;
        Layout { align: self.align.get(), settled: if pinned == 0 { none } else { pinned * each }, ..layout }
    }

    /// Bardaki dizilişi: yerleşim ve ayarlardaki hizalama birlikte.
    fn laid(&self) -> Layout {
        self.lay(self.layout())
    }

    pub fn layout(&self) -> Layout {
        self.layout.borrow().clone()
    }

    /// Yerleşimi, ait olduğu düzenle birlikte değiştirir.
    pub fn replace(&self, layout: Layout, classic: bool) {
        self.change(|old| *old = Layout { classic, ..layout });
    }

    /// Barın düzenini ve uygulamaların yerini uygular. Klasik düzen de öteki de
    /// kendi widget'larını hatırlar.
    pub fn dress(&self, config: &Config) {
        let classic = config.surface.is_classic();
        let turned = self.layout.borrow().classic != classic;
        if turned {
            self.drag.take();
            self.resize.take();
            self.layout.replace(open(&self.dir, classic));
        }
        if self.align.replace(config.align) != config.align || turned {
            self.refresh();
        }
    }

    pub fn cards(&self) -> ModelRc<CardItem> {
        self.cards.clone().into()
    }

    /// Ayarlardaki listede Windows'un parçaları kendi simgeleriyle durur.
    pub fn load_icons(&self) {
        for kind in Kind::ALL.iter().copied() {
            let Some(program) = kind.program() else { continue };
            if self.palette.row_data(index(kind)).is_none_or(|item| item.icon.size().width > 0) {
                continue;
            }
            crate::catalog::icons(vec![program.to_owned()], move |_, pixels| {
                let Some(pixels) = pixels else { return };
                crate::on_app(move |app| {
                    let icon = Image::from_rgba8_premultiplied(pixels);
                    update(&app.board.palette, index(kind), |item| item.icon = icon);
                });
            });
        }
    }

    /// Paneldeki sütun sayısı: ekrana sığan kadar, az kart varsa daha az.
    pub fn columns(&self) -> usize {
        let needed = self.layout.borrow().panel.iter().map(|card| card.info().span).sum::<usize>();
        needed.clamp(2, self.columns.get())
    }

    /// Panelin eni değişti; `most` sığabilecek en çok sütun, 2 ya da 3.
    pub fn set_columns(&self, most: usize) {
        if self.columns.replace(most) != most {
            self.refresh();
        }
    }

    /// Paneldeki kartlar ve kapladıkları satır.
    pub fn panel(&self) -> (Vec<Card>, usize) {
        let cards = self.layout.borrow().panel.clone();
        let rows = layout::grid(&cards, self.columns()).iter().map(|(_, row)| row + 1).max().unwrap_or(1);
        (cards, rows)
    }

    pub fn has_card(&self, card: Card) -> bool {
        self.layout.borrow().panel.contains(&card)
    }

    pub fn switches(&self) -> Vec<Switch> {
        self.layout.borrow().quick.clone()
    }

    pub fn keys(&self) -> Vec<Kind> {
        self.layout.borrow().keys.clone()
    }

    pub fn toggle_key(&self, kind: Kind) {
        self.change(|layout| layout.toggle_key(kind));
    }

    pub fn toggle_switch(&self, switch: Switch) {
        self.change(|layout| layout.toggle_switch(switch));
    }

    pub fn remove(&self, kind: Kind) {
        self.change(|layout| layout.remove(kind));
    }

    /// Sağ uçta `width` kadar yer bırakır.
    pub fn reserve(&self, width: f32) {
        if self.reserved.replace(width) != width {
            self.refresh();
        }
    }

    fn here(&self) -> Rc<Face> {
        self.here.borrow().as_ref().unwrap_or(&self.main).clone()
    }

    pub fn set_here(&self, face: Option<Rc<Face>>) {
        self.here.replace(face);
    }

    pub fn set_faces(&self, faces: Vec<Rc<Face>>) {
        self.others.replace(faces);
        self.refresh();
    }

    /// Farenin altındaki widget.
    pub fn under_pointer(&self) -> Option<Kind> {
        let x = crate::with_app(|app| app.here().along().map(|at| at as f32 / app.scale()))??;
        let face = self.here();
        self.laid().at(x, face.total(), self.reserved.get(), |k| face.width(k))
    }

    /// Widget'ın ortası, bara göre mantıksal piksel.
    pub fn center_of(&self, kind: Kind) -> Option<f32> {
        let face = self.here();
        let placed = self.laid().positions(face.total(), self.reserved.get(), |k| face.width(k));
        placed.into_iter().find(|(k, _)| *k == kind).map(|(_, x)| x + face.width(kind) / 2.0)
    }

    /// Kartı panelde sütun ve satırıyla verilen yere taşır.
    pub fn card_dropped(&self, row: usize, column: f32, line: f32) {
        let card = Card::ALL[row];
        let cards: Vec<Card> = self.layout.borrow().panel.iter().copied().filter(|c| *c != card).collect();
        let columns = self.columns();
        let slot = layout::grid(&cards, columns)
            .iter()
            .zip(&cards)
            .filter(|((c, r), other)| {
                let middle = *c as f32 + other.info().span as f32 / 2.0;
                (*r as f32) < line.floor() || (*r as f32 == line.floor() && card.info().span < columns && middle < column)
            })
            .count();
        self.card_moved(row, slot);
    }

    pub fn card_moved(&self, row: usize, slot: usize) {
        let card = Card::ALL[row];
        let already = {
            let panel = &self.layout.borrow().panel;
            panel.get(slot.min(panel.len().saturating_sub(1))) == Some(&card)
        };
        if !already {
            self.change(|layout| layout.put_card(card, slot));
        }
    }

    pub fn card_removed(&self, row: usize) {
        self.change(|layout| layout.remove_card(Card::ALL[row]));
    }

    pub fn shows(&self, kind: Kind) -> bool {
        self.layout.borrow().contains(kind)
    }

    /// Dosya elle değiştirildiyse uygular. Sürüklerken dokunmaz.
    pub fn reload(&self) {
        if self.drag.borrow().is_some() || self.resize.borrow().is_some() {
            return;
        }
        if let Ok(layout) = load(&self.dir, self.layout().classic)
            && *self.layout.borrow() != layout
        {
            self.layout.replace(layout);
            self.refresh();
        }
    }

    fn change(&self, change: impl FnOnce(&mut Layout)) {
        change(&mut self.layout.borrow_mut());
        self.save();
        self.refresh();
    }

    fn save(&self) {
        write(&self.dir, &self.layout.borrow());
        crate::with_app(|app| app.studio.layout_changed(&self.layout()));
    }

    fn width(&self, kind: Kind) -> f32 {
        self.main.width(kind)
    }

    fn total(&self) -> f32 {
        self.main.total()
    }

    pub fn limit(&self, kind: Kind) -> Option<u32> {
        self.layout.borrow().limit(kind)
    }

    pub fn set_limit(&self, kind: Kind, width: Option<u32>) {
        self.change(|layout| layout.set_limit(kind, width));
    }

    pub fn color(&self, kind: Kind) -> Accent {
        self.layout.borrow().colors.get(&kind).copied().unwrap_or_default()
    }

    pub fn set_color(&self, kind: Kind, color: Accent) {
        self.change(|layout| layout.set_color(kind, color));
    }

    /// Kart, kendisini açan widget'ın rengini alır.
    pub fn tint_card(&self, card: Card, opener: Option<Kind>) {
        let hue = self.laid().card_hue(card, opener);
        update(&self.cards, card as usize, |item| item.hue = hue);
    }

    fn resize_started(&self, kind: Kind) {
        let (Some((start, _)), Some(zone)) = (self.pointer(), self.layout.borrow().zone(kind)) else { return };
        let share = self.laid().growth(zone);
        let before = self.layout.borrow().clone();
        self.resize.replace(Some(Resize { kind, before, start, width: self.width(kind), share }));
    }

    fn resize_moved(&self) {
        let Some((x, _)) = self.pointer() else { return };
        {
            let resize = self.resize.borrow();
            let Some(resize) = resize.as_ref() else { return };
            if (x - resize.start).abs() < 2.0 {
                return;
            }
            let width = ((resize.width + (x - resize.start) * resize.share) / 4.0).round().max(0.0) as u32 * 4;
            let mut layout = self.layout.borrow_mut();
            let old = layout.limit(resize.kind);
            layout.set_limit(resize.kind, Some(width));
            if layout.limit(resize.kind) == old {
                return;
            }
        }
        self.refresh();
    }

    fn resize_ended(&self) {
        let Some(resize) = self.resize.take() else { return };
        if *self.layout.borrow() != resize.before {
            self.save();
        }
        self.refresh();
    }

    /// Bara basıldı. Düzenleme ekranı açılmadan da widget'lar basılı tutulup taşınabilir.
    pub fn press(&self, app: &crate::App) {
        self.release();
        if app.bar.editing.get() {
            return;
        }
        let (Some(kind), Some(at)) = (self.under_pointer(), self.pointer()) else { return };
        self.hold.set(Hold::Waiting(kind, at));
        self.hold_timer.start(TimerMode::SingleShot, HOLD, || {
            crate::with_app(|app| app.board.held());
        });
    }

    fn held(&self) {
        if let Hold::Waiting(kind, at) = self.hold.get() {
            self.hold.set(Hold::Ready(kind, at));
            self.show_ready(index(kind) as i32);
        }
    }

    fn show_ready(&self, row: i32) {
        if let Some(ui) = self.ui.upgrade() {
            ui.set_ready(row);
        }
    }

    /// Fare bar üstünde oynadı. Taşınan widget varsa olay başkasına gitmez.
    pub fn pointer_moved(&self, pressed: bool) -> bool {
        let far = |from: (f32, f32)| self.pointer().is_some_and(|at| (at.0 - from.0).hypot(at.1 - from.1) >= CLICK_DISTANCE);
        match self.hold.get() {
            Hold::None => return false,
            // Tuş başka bir pencerede bırakılmış.
            _ if !pressed => {
                self.release();
                return false;
            }
            // Beklemeden çekilen simge kendi sırasında yer değiştirir.
            Hold::Waiting(_, at) => {
                if far(at) {
                    self.release();
                }
                return false;
            }
            Hold::Ready(kind, at) => {
                if !far(at) {
                    return false;
                }
                self.hold.set(Hold::Dragging);
                self.show_ready(-1);
                // Widget kendi tıklamasını beklemeyi bıraksın.
                if let Some(ui) = self.ui.upgrade() {
                    let _ = ui.window().dispatch_event_with_result(WindowEvent::PointerExited);
                }
                crate::with_app(|app| {
                    app.close_popups();
                    app.hide_tooltip();
                });
                self.drag_from(kind, at, false);
            }
            Hold::Dragging => {}
        }
        self.drag_moved();
        true
    }

    /// Tuş bırakıldı.
    pub fn release(&self) {
        self.hold_timer.stop();
        match self.hold.take() {
            Hold::Ready(..) => self.show_ready(-1),
            Hold::Dragging => self.drag_ended(),
            _ => {}
        }
    }

    pub fn drag_started(&self, kind: Kind, from_palette: bool) {
        if let Some(start) = self.pointer() {
            self.drag_from(kind, start, from_palette);
        }
    }

    fn drag_from(&self, kind: Kind, start: (f32, f32), from_palette: bool) {
        let x = self.main.widgets.row_data(index(kind)).map_or(0.0, |item| item.x);
        self.drag.replace(Some(Drag {
            kind,
            before: self.layout.borrow().clone(),
            start,
            grab: if from_palette { (self.width(kind) / 2.0).max(30.0) } else { start.0 - x },
            from_palette,
            moved: false,
            x: 0.0,
            leaving: false,
        }));
    }

    pub fn drag_moved(&self) {
        let Some((x, y)) = self.pointer() else { return };
        let (total, height) = self.ui.upgrade().map_or((0.0, 0.0), |ui| size(&ui));
        {
            let mut guard = self.drag.borrow_mut();
            let Some(drag) = guard.as_mut() else { return };
            if !drag.moved && (x - drag.start.0).hypot(y - drag.start.1) < CLICK_DISTANCE {
                return;
            }
            drag.moved = true;
            drag.x = x - drag.grab;
            drag.leaving = y < -LEAVE_DISTANCE || y > height + LEAVE_DISTANCE;
            let mut layout = self.layout.borrow_mut();
            // Düzenleme kapalıyken bardan uzaklaşan widget silinmez, eski yerine döner.
            if drag.leaving && matches!(self.hold.get(), Hold::Dragging) {
                *layout = drag.before.clone();
            } else if drag.leaving {
                layout.remove(drag.kind);
            } else {
                let laid = self.lay(layout.clone());
                let (zone, at) = laid.target(drag.kind, x, total, self.reserved.get(), |k| self.width(k));
                layout.put(drag.kind, zone, at);
            }
        }
        self.refresh();
    }

    pub fn drag_ended(&self) {
        let Some(drag) = self.drag.take() else { return };
        if !drag.moved && drag.from_palette {
            let mut layout = self.layout.borrow_mut();
            if layout.contains(drag.kind) {
                layout.remove(drag.kind);
            } else {
                layout.put(drag.kind, Zone::Right, usize::MAX);
            }
        }
        if *self.layout.borrow() != drag.before {
            self.save();
        }
        self.refresh();
    }

    /// Farenin bar boyunca ve barın kalınlığınca yeri, mantıksal piksel. Sürükleme başka pencerede
    /// başlasa da aynı ölçü geçerli olsun diye doğrudan Windows'tan okunur.
    fn pointer(&self) -> Option<(f32, f32)> {
        let ui = self.ui.upgrade()?;
        let scale = ui.window().scale_factor();
        let (x, y) = crate::with_app(|app| app.bar.cursor())??;
        Some(turned(&ui, (x as f32 / scale, y as f32 / scale)))
    }

    /// Uygulamalar değişti: içi boşalan yan gruplar bardan kalkar, bar yeniden dizilir.
    pub fn drop_empty_sides(&self, used: [bool; Kind::SIDES.len()]) {
        let empty = |kind: &Kind| kind.side() > 0 && !used[kind.side() - 1];
        if Kind::SIDES.iter().any(|kind| empty(kind) && self.shows(*kind)) {
            self.change(|layout| Kind::SIDES.iter().filter(|k| empty(k)).for_each(|k| layout.remove(*k)));
        } else {
            self.refresh();
        }
    }

    /// Bara, `x` noktasına bırakılan `program` nereye girer? Gösterilecek izin yeri ve eniyle.
    fn landing(&self, app: &App, program: &str, x: f32) -> (Landing, f32, f32) {
        let (face, layout, reserved) = (self.here(), self.laid(), self.reserved.get());
        let (total, alone) = (face.total(), app.apps.alone(program));
        let each = if app.here().config().edge.is_upright() { 38.0 } else { 42.0 };
        let group = |kind: Kind| (kind == Kind::Apps || kind.side() > 0) && Some(kind.side()) != alone;
        let placed = layout.positions(total, reserved, |k| face.width(k));
        // Bir grubun içi: iki simgenin arası.
        let join = |kind: Kind, at: usize| {
            let left = placed.iter().find(|(k, _)| *k == kind).map_or(0.0, |(_, left)| *left);
            let step = face.width(kind) / app.apps.count(kind.side()).max(1) as f32;
            (Landing::Group(kind.side(), at), left + at as f32 * step - 1.5, 3.0)
        };
        if let Some((kind, left)) = placed.iter().find(|(k, left)| group(*k) && (*left..left + face.width(*k)).contains(&x)) {
            let count = app.apps.count(kind.side());
            let at = (x - left) / face.width(*kind) * count as f32;
            return join(*kind, (at.round() as usize).min(count));
        }
        let free = alone.or_else(|| Kind::SIDES.iter().position(|k| !layout.contains(*k)).map(|at| at + 1));
        let Some(side) = free else {
            // Yan grupların hepsi dolu: en yakınına katılır.
            let middle = |(kind, left): &(Kind, f32)| (left + face.width(*kind) / 2.0 - x).abs();
            let near = placed.iter().filter(|(k, _)| k.side() > 0).min_by(|a, b| middle(a).total_cmp(&middle(b)));
            return near.map_or((Landing::Group(0, usize::MAX), 0.0, 0.0), |(kind, _)| join(*kind, app.apps.count(kind.side())));
        };
        let kind = Kind::SIDES[side - 1];
        let width = |k: Kind| if k == kind && alone.is_none() { each } else { face.width(k) };
        let (zone, at) = layout.target(kind, x, total, reserved, width);
        let mut after = layout;
        after.put(kind, zone, at);
        let beside = after.beside(kind);
        // Komşusu zaten bir uygulama grubuysa ayrı bir grup açılmaz.
        if let Some(before) = beside[0].filter(|k| group(*k)) {
            return join(before, app.apps.count(before.side()));
        }
        if let Some(next) = beside[1].filter(|k| group(*k)) {
            return join(next, 0);
        }
        let left = after.positions(total, reserved, width).into_iter().find(|(k, _)| *k == kind).map_or(0.0, |(_, left)| left);
        (Landing::New(side, zone, at), left, width(kind))
    }

    /// Sürüklenen simgenin bırakılırsa gireceği yeri gösterir; program yoksa izi siler.
    pub fn mark(&self, app: &App, program: Option<&str>, x: f32) {
        let (left, width) = program.map_or((0.0, 0.0), |program| {
            let (_, left, width) = self.landing(app, program, x);
            (left, width)
        });
        app.here_ui(|ui| {
            ui.set_slot_x(left);
            ui.set_slot_width(width);
        });
    }

    /// Simge `x` noktasına bırakıldı.
    pub fn land(&self, app: &App, program: &str, name: &str, x: f32) {
        let (landing, ..) = self.landing(app, program, x);
        self.mark(app, None, 0.0);
        match landing {
            Landing::Group(side, at) => app.apps.settle(program, name, side, at),
            Landing::New(side, zone, at) => {
                if app.apps.alone(program) != Some(side) {
                    app.apps.clear_side(side);
                    app.apps.settle(program, name, side, 0);
                }
                app.apps.hold(false);
                self.change(|layout| layout.put(Kind::SIDES[side - 1], zone, at));
            }
        }
    }

    pub fn refresh(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        crate::apps::set_sides(Kind::SIDES.map(|kind| self.shows(kind)));
        let layout = self.laid();
        let drag = self.drag.borrow();
        let drag = drag.as_ref().filter(|drag| drag.moved);
        let resizing = self.resize.borrow().as_ref().map(|resize| resize.kind);
        let reserved = self.reserved.get();
        if self.total() <= 0.0 {
            return;
        }
        let placed = self.main.arrange(&layout, reserved, drag, resizing);
        for face in self.others.borrow().iter() {
            face.arrange(&layout, reserved, None, None);
        }
        let slot = drag.and_then(|drag| placed.iter().find(|(kind, _)| *kind == drag.kind));
        ui.set_slot_width(slot.map_or(0.0, |(kind, _)| self.width(*kind)));
        if let Some((_, x)) = slot {
            ui.set_slot_x(*x);
        }

        ui.set_dragged(drag.map_or(-1, |drag| index(drag.kind) as i32));
        for kind in Kind::ALL.iter().copied() {
            let on_board = placed.iter().any(|(k, _)| *k == kind);
            update(&self.palette, index(kind), |card| card.on_board = on_board);
        }
        let grid = layout::grid(&layout.panel, self.columns());
        for (row, card) in Card::ALL.iter().enumerate() {
            let place = layout.panel.iter().position(|c| c == card).map(|slot| grid[slot]);
            update(&self.cards, row, |item| {
                item.shown = place.is_some();
                item.hue = layout.card_hue(*card, None);
                if let Some((column, line)) = place {
                    (item.column, item.row) = (column as i32, line as i32);
                }
            });
        }
        crate::with_app(|app| {
            app.tiles.sync(app);
            app.island.cards_changed(app);
            app.quick.refresh(app);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn laptops_start_with_their_battery_shown() {
        assert_eq!(first(true).right, [Kind::Tray, Kind::Battery, Kind::QuickPanel, Kind::Clock]);
        assert_eq!(first(false), Layout::default());
    }

    #[test]
    fn each_arrangement_keeps_its_own_file() {
        let dir = std::env::temp_dir().join(format!("mwt-duzen-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mine = Layout { left: vec![Kind::Todo], ..Layout::default() };
        write(&dir, &mine);
        let before = std::fs::read(file(&dir, false)).unwrap();
        // İlk açılışta hazır gelir ve kaydedilir.
        let classic = open(&dir, true);
        assert!(classic.classic && classic.left.is_empty() && file(&dir, true).exists());
        write(&dir, &Layout { left: vec![Kind::Weather], ..classic });
        assert_eq!(open(&dir, true).left, [Kind::Weather]);
        assert_eq!(open(&dir, false), mine);
        assert_eq!(std::fs::read(file(&dir, false)).unwrap(), before);
        // Bozuk dosyanın üstüne yazılmaz.
        std::fs::write(file(&dir, true), "left = [").unwrap();
        assert!(open(&dir, true).classic);
        assert_eq!(std::fs::read(file(&dir, true)).unwrap(), b"left = [");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
