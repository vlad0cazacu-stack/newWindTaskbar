//! Açık pencerelerin listesi. Windows'un olaylarıyla güncellenir.

use std::cell::{Cell, LazyCell, OnceCell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use slint::{Image, Model, ModelRc, SharedString, Timer, TimerMode, VecModel};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PCWSTR, w};

use crate::lang::tr;
use crate::icon::Face;
use crate::trayhost::Progress;
use crate::widgets::Kind;
use crate::{AppItem, SideApps, icon, popup};

/// `HSHELL_REDRAW`, pencere dikkat isterken gelen biçimi.
const HSHELL_FLASH: u32 = HSHELL_REDRAW | 0x8000;
/// Windows bir simgeyi veremediyse yeniden denemeden önceki bekleme.
const FACE_RETRY: [u64; 6] = [4, 4, 4, 30, 120, 600];
const LOOK_AGAIN: Duration = Duration::from_secs(60);

struct Window {
    hwnd: HWND,
    title: SharedString,
    face: Face,
    icon_number: isize,
    /// Programı yeniden açmaya yarayan ad: dosya yolu ya da `shell:AppsFolder\…`.
    program: String,
    /// Başlat menüsündeki adı; oradan eklenen uygulamayı penceresiyle eşler.
    menu_name: Option<String>,
}

/// Pencerenin simgesinde gösterilecekler.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Mark {
    /// Yanıp sönerek dikkat istedi, kullanıcı daha bakmadı.
    calling: bool,
    /// `Progress::State`ın değeri.
    state: u32,
    value: f32,
}

impl Mark {
    fn take(&mut self, progress: Progress) {
        match progress {
            Progress::Value(value) => {
                self.value = value;
                // Durum söylemeden yalnızca oran veren uygulama "sürüyor" demek ister.
                if matches!(self.state, 0 | 1) {
                    self.state = 2;
                }
            }
            Progress::State(0) => (self.state, self.value) = (0, 0.0),
            Progress::State(state) => self.state = state,
        }
    }
}

/// Kapalıyken de barda duran uygulama ya da bir uygulama klasörü.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Pin {
    pub name: String,
    /// Klasörlerde "folder:" ile başlayan bir numara.
    pub program: String,
    /// Hangi yan grupta durduğu (`Kind::SIDES`), 0 ise öteki uygulamaların arasında.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub side: usize,
    /// Klasörün içindekiler.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub apps: Vec<Pin>,
}

impl Pin {
    fn app(name: &str, program: &str) -> Self {
        Self { name: name.to_owned(), program: program.to_owned(), ..Default::default() }
    }

    fn is_folder(&self) -> bool {
        self.program.starts_with(FOLDER)
    }
}

fn is_zero(side: &usize) -> bool {
    *side == 0
}

const FOLDER: &str = "folder:";
/// Bir klasöre sığan uygulama sayısı.
pub const FOLDER_ROOM: usize = 18;
const SIDES: usize = Kind::SIDES.len();
/// Sırası hatırlanan program sayısı.
const REMEMBERED: usize = 80;

#[derive(Default, Serialize, Deserialize)]
struct Pins {
    /// Kullanıcının verdiği sıra, programların adıyla.
    #[serde(default)]
    order: Vec<String>,
    #[serde(default)]
    apps: Vec<Pin>,
}

/// Klasörün içindekiler (açık mı?) ve onlardan çizilen simge.
type FolderIcon = (Vec<(String, bool)>, Face);

/// Bardaki bir simge: açık pencere, `hwnd` boşsa sabitlenmiş uygulama ya da klasör.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Slot {
    hwnd: HWND,
    program: String,
}

/// Programın karşılaştırılan adı. Discord gibi uygulamalar her sürümde
/// `app-1.0.9275` gibi yeni bir klasöre taşınır, o parça sayılmaz.
fn key(program: &str) -> String {
    let parts = program.split('\\').map(|part| {
        let version = part.get(..4).is_some_and(|p| p.eq_ignore_ascii_case("app-")) && part[4..].starts_with(|c: char| c.is_ascii_digit());
        if version { "app-".to_owned() } else { part.to_lowercase() }
    });
    parts.collect::<Vec<_>>().join("\\")
}

pub fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b) || (a.len().min(b.len()) > 0 && key(a) == key(b))
}

/// Bardaki simgelerin sırası. Duranlar yerinde kalır; kapanan pencerenin yerine
/// sabitlenmiş hali, açılanın yerine penceresi geçer. Yeni gelen, aynı programın
/// yanına, yoksa kullanıcının daha önce verdiği sıraya, o da yoksa sona konur.
fn arrange(before: &[Slot], windows: &[(HWND, &str)], pins: &[Pin], order: &[String]) -> Vec<Slot> {
    // Klasördeki uygulamanın penceresi barda değil klasörün içinde durur.
    let hidden = |program: &str| pins.iter().any(|folder| folder.apps.iter().any(|app| same(&app.program, program)));
    let open: Vec<Slot> = windows.iter().filter(|(_, p)| !hidden(p)).map(|(hwnd, p)| Slot { hwnd: *hwnd, program: (*p).to_owned() }).collect();
    let pinned = |program: &str| pins.iter().find(|pin| same(&pin.program, program));
    let mut slots: Vec<Slot> = Vec::new();
    for old in before {
        if let Some(window) = open.iter().find(|w| !old.hwnd.is_invalid() && w.hwnd == old.hwnd) {
            slots.push(window.clone());
        } else if let Some(pin) = pinned(&old.program) {
            let mut fresh: Vec<Slot> =
                open.iter().filter(|w| same(&w.program, &pin.program) && !before.iter().any(|b| b.hwnd == w.hwnd) && !slots.contains(w)).cloned().collect();
            if !open.iter().any(|w| same(&w.program, &pin.program)) && !slots.iter().any(|s| same(&s.program, &pin.program)) {
                fresh.push(Slot { hwnd: HWND::default(), program: pin.program.clone() });
            }
            slots.extend(fresh);
        }
    }
    for pin in pins {
        let mut fresh: Vec<Slot> = open.iter().filter(|w| same(&w.program, &pin.program)).cloned().collect();
        if fresh.is_empty() {
            fresh.push(Slot { hwnd: HWND::default(), program: pin.program.clone() });
        }
        for slot in fresh {
            place(&mut slots, slot, order);
        }
    }
    for window in open {
        place(&mut slots, window, order);
    }
    slots
}

fn place(slots: &mut Vec<Slot>, slot: Slot, order: &[String]) {
    if slots.contains(&slot) {
        return;
    }
    let rank = |program: &str| order.iter().position(|o| same(o, program));
    let at = match slots.iter().rposition(|s| same(&s.program, &slot.program)) {
        Some(sibling) => sibling + 1,
        None => rank(&slot.program)
            .and_then(|mine| slots.iter().position(|s| rank(&s.program).is_some_and(|other| other > mine)))
            .unwrap_or(slots.len()),
    };
    slots.insert(at, slot);
}

/// Şu an barda olmayan programlar, eski sıradaki komşularının yanında kalır.
fn merge_order(old: &[String], now: impl Iterator<Item = String>) -> Vec<String> {
    let mut merged: Vec<String> = Vec::new();
    for program in now.filter(|p| !p.is_empty()) {
        if !merged.iter().any(|m| same(m, &program)) {
            merged.push(program);
        }
    }
    for (i, program) in old.iter().enumerate() {
        if !merged.iter().any(|m| same(m, program)) {
            let at = old[..i].iter().rev().find_map(|before| merged.iter().position(|m| same(m, before)));
            merged.insert(at.map_or(0, |at| at + 1), program.clone());
        }
    }
    merged.truncate(REMEMBERED);
    merged
}

/// Klasörün içindeki bir uygulama.
pub struct FolderApp {
    pub name: String,
    pub program: String,
    pub icon: Image,
    pub windows: Vec<HWND>,
}

pub struct Apps {
    windows: RefCell<Vec<Window>>,
    active: Cell<HWND>,
    /// Barda olmasa da haber gönderen pencerelerin işaretleri.
    marks: RefCell<HashMap<isize, Mark>>,
    model: Rc<VecModel<AppItem>>,
    /// Yan grupların simgeleri ve arayüze giden hali.
    side_models: [Rc<VecModel<AppItem>>; SIDES],
    sides: Rc<VecModel<SideApps>>,
    /// Hangi yan gruplar barda? Kaldırılanın uygulamaları ötekilerin arasına döner.
    open_sides: Cell<[bool; SIDES]>,
    refresh: Timer,
    pins: RefCell<Vec<Pin>>,
    order: RefCell<Vec<String>>,
    /// Bir simge sürükleniyor; sıra o sırada değişmesin.
    held: Cell<bool>,
    /// Klasör simgeleri ve neyden çizildikleri.
    folder_icons: RefCell<HashMap<String, FolderIcon>>,
    pin_faces: RefCell<HashMap<String, Face>>,
    pin_file: PathBuf,
    /// Dosya açılışta okunamadı: ilk yazmadan önce yedeği alınır.
    locked: Cell<bool>,
    name_timer: Timer,
    slots: RefCell<Vec<Slot>>,
    /// Duvar kağıdına masaüstü öne gelince en son bakılan an.
    looked: Cell<Option<Instant>>,
}

thread_local! {
    static APPS: OnceCell<Rc<Apps>> = const { OnceCell::new() };
}

/// Sabitlenmiş programın simgesini okur; Windows veremezse (açılışın yoğunluğu, süren
/// bir güncelleme) `FACE_RETRY` aralıklarıyla yeniden dener.
fn read_face(program: String, tried: usize) {
    crate::catalog::icons(vec![program], move |program, pixels| {
        // Uygulamanın geri kalanı beklenmez: bar ondan önce görünür.
        let _ = slint::invoke_from_event_loop(move || match pixels {
            Some(pixels) => with(|apps| {
                apps.pin_faces.borrow_mut().insert(program, Face::of(&Image::from_rgba8_premultiplied(pixels)));
                apps.publish();
                crate::with_app(crate::folders::refresh);
            }),
            None => {
                if let Some(wait) = FACE_RETRY.get(tried) {
                    Timer::single_shot(Duration::from_secs(*wait), move || {
                        let mut missing = false;
                        with(|apps| missing = apps.pin_faces.borrow().get(&program).is_some_and(|face| face.icon.size().width == 0));
                        if missing {
                            read_face(program, tried + 1);
                        }
                    });
                }
            }
        });
    });
}

impl Apps {
    /// Mesaj döngüsü olan iş parçacığında bir kez çağrılır.
    pub fn start(dir: &Path) -> Rc<Self> {
        let pin_file = dir.join("pins.toml");
        let read = crate::config::read_at_start(&pin_file);
        let locked = read.is_err();
        let saved = read.and_then(|text| toml::from_str(&text.unwrap_or_default()).map_err(std::io::Error::other)).unwrap_or_else(|e| {
            crate::log(&format!("sabitlenenler okunamadı: {e}"));
            // Bozuk dosyanın üstüne yazıp içindekileri kaybetme.
            crate::config::set_aside(&pin_file);
            Pins::default()
        });
        let side_models: [Rc<VecModel<AppItem>>; SIDES] = Default::default();
        let apps = Rc::new(Self {
            windows: RefCell::default(),
            active: Cell::default(),
            marks: RefCell::default(),
            model: Rc::default(),
            sides: Rc::new(side_models.iter().map(|m| SideApps { first: 0, items: m.clone().into() }).collect::<Vec<_>>().into()),
            side_models,
            open_sides: Cell::default(),
            refresh: Timer::default(),
            pins: RefCell::new(saved.apps),
            order: RefCell::new(saved.order),
            held: Cell::default(),
            folder_icons: RefCell::default(),
            pin_faces: RefCell::default(),
            pin_file,
            locked: Cell::new(locked),
            name_timer: Timer::default(),
            slots: RefCell::default(),
            looked: Cell::default(),
        });
        APPS.with(|cell| {
            let _ = cell.set(apps.clone());
        });
        // Açılan, kapanan ve adı değişen pencereleri `shell_event` bildirir.
        // Bunlar burada dinlenseydi her uygulamanın her denetimi için uyanılırdı.
        for (first, last) in [
            (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
            (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
        ] {
            let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
            if unsafe { SetWinEventHook(first, last, None, Some(on_event), 0, 0, flags) }.is_invalid() {
                crate::log("pencere olayları izlenemiyor");
            }
        }
        apps.reload();
        apps
    }

    pub fn model(&self) -> ModelRc<AppItem> {
        self.model.clone().into()
    }

    pub fn sides(&self) -> ModelRc<SideApps> {
        self.sides.clone().into()
    }

    /// Programın durduğu grup; penceresi sabit simgesinin yanındadır.
    fn side_of(&self, program: &str) -> usize {
        let side = self.pins.borrow().iter().find(|p| same(&p.program, program)).map_or(0, |p| p.side);
        if side > 0 && self.open_sides.get().get(side - 1) == Some(&true) { side } else { 0 }
    }

    /// Gruptaki simge sayısı.
    pub fn count(&self, side: usize) -> usize {
        side.checked_sub(1).map_or(self.model.row_count(), |at| self.side_models[at].row_count())
    }

    /// Simge kendi yan grubunda tek başınaysa o grup.
    pub fn alone(&self, program: &str) -> Option<usize> {
        let side = self.side_of(program);
        (side > 0 && self.pins.borrow().iter().filter(|p| p.side == side).count() == 1).then_some(side)
    }

    /// Simgenin programı ya da klasörünün numarası.
    pub fn program_at(&self, index: usize) -> Option<String> {
        self.slot(index).map(|slot| slot.program)
    }

    /// Yeni bir yan grup açılacak: başka düzenden kalan kayıtlar oraya doluşmasın.
    pub fn clear_side(&self, side: usize) {
        self.pins.borrow_mut().iter_mut().filter(|p| p.side == side).for_each(|p| p.side = 0);
    }

    /// Uygulamayı ya da klasörü `side` grubunun `at` numaralı yerine koyar. Klasörün
    /// içindeyse oradan çıkar. Yan grupta ancak sabitlenmiş olanlar durur.
    pub fn settle(&self, program: &str, name: &str, side: usize, at: usize) {
        self.held.set(false);
        {
            let mut pins = self.pins.borrow_mut();
            let mut inside = None;
            for pin in pins.iter_mut() {
                if let Some(at) = pin.apps.iter().position(|a| same(&a.program, program)) {
                    inside = Some(pin.apps.remove(at));
                }
            }
            match pins.iter_mut().find(|p| same(&p.program, program)) {
                Some(pin) => pin.side = side,
                None if inside.is_some() || side > 0 => pins.push(Pin { side, ..inside.unwrap_or_else(|| Pin::app(name, program)) }),
                None => {}
            }
        }
        {
            let sides: Vec<usize> = self.slots.borrow().iter().map(|s| self.side_of(&s.program)).collect();
            let mut slots = self.slots.borrow_mut();
            let mut mine = Vec::new();
            let mut others = Vec::new();
            for (slot, side) in slots.drain(..).zip(sides) {
                if same(&slot.program, program) { mine.push(slot) } else { others.push((slot, side)) }
            }
            if mine.is_empty() {
                mine.push(Slot { hwnd: HWND::default(), program: program.to_owned() });
            }
            // Grubun `at` numaralı simgesinin önü, grup kısaysa sonu.
            let members: Vec<usize> = others.iter().enumerate().filter(|(_, (_, s))| *s == side).map(|(i, _)| i).collect();
            let to = members.get(at).copied().or(members.last().map(|last| last + 1)).unwrap_or(others.len());
            slots.extend(others.into_iter().map(|(slot, _)| slot));
            slots.splice(to..to, mine);
        }
        self.remember_order();
        self.change_pins(|_| {});
    }

    fn slot(&self, index: usize) -> Option<Slot> {
        self.slots.borrow().get(index).cloned()
    }

    pub fn title(&self, index: usize) -> Option<SharedString> {
        let slot = self.slot(index)?;
        if slot.hwnd.is_invalid() {
            return self.pins.borrow().iter().find(|p| p.program == slot.program).map(|p| p.name.as_str().into());
        }
        self.title_of(slot.hwnd)
    }

    /// Pencere listeden çıktıysa yoktur.
    pub fn title_of(&self, hwnd: HWND) -> Option<SharedString> {
        self.windows.borrow().iter().find(|w| w.hwnd == hwnd).map(|w| w.title.clone())
    }

    pub fn hwnd(&self, index: usize) -> Option<HWND> {
        self.slot(index).map(|slot| slot.hwnd).filter(|hwnd| !hwnd.is_invalid())
    }

    pub fn icon(&self, index: usize) -> Image {
        self.slot(index).and_then(|slot| self.row(&slot)).map(|row| row.icon).unwrap_or_default()
    }

    /// Simgenin programı. Klasörlerde yoktur.
    pub fn program(&self, index: usize) -> Option<String> {
        self.slot(index).map(|slot| slot.program).filter(|p| !p.starts_with(FOLDER))
    }

    /// `from` ve sonrasında duran simgeler: penceresi, programı, adı ve görünüşü.
    pub fn rest(&self, from: usize) -> Vec<(Option<HWND>, String, String, AppItem)> {
        let slots = self.slots.borrow();
        let rest = slots.iter().take(self.model.row_count()).skip(from).filter_map(|slot| {
            let face = self.row(slot)?;
            let window = Some(slot.hwnd).filter(|hwnd| !hwnd.is_invalid());
            let name = window.map_or_else(|| face.name.to_string(), |hwnd| title(hwnd).into());
            Some((window, slot.program.clone(), name, face))
        });
        rest.collect()
    }

    /// Simge bir klasörse numarası.
    pub fn folder(&self, index: usize) -> Option<String> {
        self.slot(index).map(|slot| slot.program).filter(|p| p.starts_with(FOLDER))
    }

    pub fn program_of(&self, hwnd: HWND) -> Option<String> {
        self.windows.borrow().iter().find(|w| w.hwnd == hwnd).map(|w| w.program.clone())
    }

    /// Öndeki uygulamanın yolu ya da mağaza kimliği. Masaüstü, Başlat gibi Windows
    /// parçaları ve mWT'nin kendisi sayılmaz.
    pub fn in_use(&self) -> Option<String> {
        let hwnd = foreground();
        if hwnd.is_invalid() || process_of(hwnd) == std::process::id() {
            return None;
        }
        // Yeni açılan pencere listeye girince `reload` yeniden sorar.
        self.program_of(hwnd).filter(|p| !p.is_empty())
    }

    /// Aynı programın bütün pencereleri.
    /// Programı okunamayan pencereler birbirinin sayılmaz.
    pub fn windows_of(&self, program: &str) -> Vec<HWND> {
        if program.is_empty() {
            return Vec::new();
        }
        self.windows.borrow().iter().filter(|w| same(&w.program, program)).map(|w| w.hwnd).collect()
    }

    pub fn windows_here(&self) -> Vec<HWND> {
        self.windows.borrow().iter().map(|w| w.hwnd).collect()
    }

    /// Bir simge sürükleniyor mu?
    pub fn is_held(&self) -> bool {
        self.held.get()
    }

    pub fn open_count(&self) -> usize {
        self.windows.borrow().len()
    }

    pub fn is_pinned(&self, program: &str) -> bool {
        self.pins.borrow().iter().any(|p| same(&p.program, program))
    }

    pub fn toggle_pin(&self, program: &str, name: &str) {
        self.change_pins(|pins| match pins.iter().position(|p| same(&p.program, program)) {
            Some(at) => drop(pins.remove(at)),
            None => pins.push(Pin::app(name, program)),
        });
    }

    /// İlk açılışta Windows'un çubuğuna sabitlenmiş uygulamalar burada da dursun.
    pub fn adopt_taskbar_pins(&self) {
        if self.pin_file.exists() {
            return;
        }
        crate::catalog::taskbar_pins(|found| {
            crate::on_app(move |app| {
                let apps = &app.apps;
                // Bu arada kullanıcı kendisi sabitlediyse onun dediği kalır.
                if apps.pins.borrow().is_empty() {
                    apps.change_pins(|pins| {
                        for (name, program) in &found {
                            if !pins.iter().any(|p| same(&p.program, program)) {
                                pins.push(Pin::app(name, program));
                            }
                        }
                    });
                }
            });
        });
    }

    fn change_pins(&self, change: impl FnOnce(&mut Vec<Pin>)) {
        change(&mut self.pins.borrow_mut());
        self.save();
        self.publish();
        // Orta bölgenin yeri sabitlenenlerin sayısına bağlı.
        crate::with_app(|app| {
            let used = std::array::from_fn(|i| self.pins.borrow().iter().any(|p| p.side == i + 1));
            app.board.drop_empty_sides(used);
        });
    }

    fn save(&self) {
        if self.locked.take() {
            crate::config::set_aside(&self.pin_file);
        }
        let pins = Pins { order: self.order.borrow().clone(), apps: self.pins.borrow().clone() };
        crate::config::save_toml(&self.pin_file, &pins, "sabitlenenler");
    }

    /// Sürükleme başlayınca sıra donar, bitince birikenler işlenir.
    pub fn hold(&self, on: bool) {
        self.held.set(on);
        if !on {
            self.publish();
        }
    }

    /// Sürüklenen simge yeni yerine bırakıldı.
    pub fn move_slot(&self, from: usize, to: usize) {
        {
            let mut slots = self.slots.borrow_mut();
            if from >= slots.len() || to >= slots.len() {
                return;
            }
            let slot = slots.remove(from);
            slots.insert(to, slot);
        }
        let order = merge_order(&self.order.borrow(), self.slots.borrow().iter().map(|s| s.program.clone()));
        self.order.replace(order);
        self.save();
        self.hold(false);
    }

    /// Bütün klasörler: numarası ve adı.
    pub fn folders(&self) -> Vec<(String, String)> {
        self.pins.borrow().iter().filter(|p| p.is_folder()).map(|p| (p.program.clone(), p.name.clone())).collect()
    }

    /// Klasörün adı ve içindekiler.
    pub fn folder_apps(&self, folder: &str) -> Option<(String, Vec<FolderApp>)> {
        let pin = self.pins.borrow().iter().find(|p| p.program == folder).cloned()?;
        let apps = pin.apps.iter().map(|app| FolderApp {
            name: app.name.clone(),
            program: app.program.clone(),
            icon: self.pin_face(&app.program).icon,
            windows: self.windows_of(&app.program),
        });
        Some((pin.name, apps.collect()))
    }

    /// Uygulama hangi klasörde?
    pub fn folder_of(&self, program: &str) -> Option<String> {
        self.pins.borrow().iter().find(|f| f.apps.iter().any(|a| same(&a.program, program))).map(|f| f.program.clone())
    }

    /// Verilen uygulamalarla yeni klasör; ilkinin bardaki yerine geçer.
    pub fn new_folder(&self, apps: Vec<(String, String)>) -> String {
        let taken: Vec<u32> = self.pins.borrow().iter().filter_map(|p| p.program.strip_prefix(FOLDER)?.parse().ok()).collect();
        let number = (1..).find(|n| !taken.contains(n)).unwrap_or(1);
        let folder = format!("{FOLDER}{number}");
        let side = apps.first().map_or(0, |(program, _)| self.side_of(program));
        // Klasör, kendisine çevrilen simgenin yerinde dursun.
        if let Some((program, _)) = apps.first()
            && let Some(slot) = self.slots.borrow_mut().iter_mut().find(|s| same(&s.program, program))
        {
            *slot = Slot { hwnd: HWND::default(), program: folder.clone() };
        }
        self.remember_order();
        self.change_pins(|pins| {
            pins.retain(|pin| !apps.iter().any(|(program, _)| same(program, &pin.program)));
            for pin in pins.iter_mut() {
                pin.apps.retain(|a| !apps.iter().any(|(program, _)| same(program, &a.program)));
            }
            let inside = apps.iter().map(|(program, name)| Pin::app(name, program)).collect();
            pins.push(Pin { name: tr("Klasör").into(), program: folder.clone(), side, apps: inside });
        });
        folder
    }

    /// Bardaki sırayı kayda geçirir; diske `save` yazar.
    fn remember_order(&self) {
        let order = merge_order(&self.order.borrow(), self.slots.borrow().iter().map(|s| s.program.clone()));
        self.order.replace(order);
    }

    /// Uygulamayı klasöre koyar. Klasör doluysa ya da yoksa `false`.
    pub fn put_in_folder(&self, folder: &str, program: &str, name: &str) -> bool {
        let room = self.pins.borrow().iter().any(|p| p.program == folder && p.apps.len() < FOLDER_ROOM);
        if room && !program.is_empty() && !program.starts_with(FOLDER) {
            self.change_pins(|pins| {
                pins.retain(|pin| !same(&pin.program, program));
                for pin in pins.iter_mut() {
                    pin.apps.retain(|a| !same(&a.program, program));
                    if pin.program == folder {
                        pin.apps.push(Pin::app(name, program));
                    }
                }
            });
        }
        room
    }

    /// Uygulamayı klasöründen çıkarır; `keep`: barda sabitlenmiş olarak kalır.
    pub fn take_out(&self, program: &str, keep: bool) {
        self.change_pins(|pins| {
            let mut found = None;
            for pin in pins.iter_mut() {
                if let Some(at) = pin.apps.iter().position(|a| same(&a.program, program)) {
                    found = Some(pin.apps.remove(at));
                }
            }
            pins.extend(found.filter(|_| keep));
        });
    }

    pub fn rename_folder(&self, folder: &str, name: &str) {
        if let Some(pin) = self.pins.borrow_mut().iter_mut().find(|p| p.program == folder) {
            pin.name = name.trim().to_owned();
        }
        self.publish();
        // Her harfte değil, yazmaya ara verilince diske yazılır.
        self.name_timer.start(TimerMode::SingleShot, Duration::from_millis(600), || {
            crate::with_app(|app| app.apps.save());
        });
    }

    /// Klasörü kaldırır. İçindekiler onun yerinde sabitlenmiş olarak kalır.
    pub fn dissolve(&self, folder: &str) {
        let inside = {
            let pins = self.pins.borrow();
            pins.iter().find(|p| p.program == folder).map(|p| p.apps.clone()).unwrap_or_default()
        };
        {
            let mut slots = self.slots.borrow_mut();
            if let Some(at) = slots.iter().position(|s| s.program == folder) {
                let fresh = inside.iter().map(|a| Slot { hwnd: HWND::default(), program: a.program.clone() });
                slots.splice(at..=at, fresh);
            }
        }
        self.remember_order();
        self.change_pins(|pins| {
            pins.retain(|p| p.program != folder);
            pins.extend(inside);
        });
    }

    /// Klasörün küçük resmi: içindeki ilk dört uygulama.
    fn folder_face(&self, folder: &Pin) -> Face {
        let icons: Vec<Image> = folder.apps.iter().take(4).map(|a| self.pin_face(&a.program).icon).collect();
        let made_of: Vec<(String, bool)> = folder.apps.iter().take(4).zip(&icons).map(|(a, i)| (a.program.clone(), i.size().width > 0)).collect();
        let mut known = self.folder_icons.borrow_mut();
        match known.get(&folder.program) {
            Some((old, face)) if *old == made_of => face.clone(),
            _ => {
                let face = Face::group(&icons);
                known.insert(folder.program.clone(), (made_of, face.clone()));
                face
            }
        }
    }

    /// Kapalı uygulamanın simgesi, ilk istendiğinde arka planda okunur.
    fn pin_face(&self, program: &str) -> Face {
        if let Some(face) = self.pin_faces.borrow().get(program) {
            return face.clone();
        }
        self.pin_faces.borrow_mut().insert(program.to_owned(), Face::default());
        read_face(program.to_owned(), 0);
        Face::default()
    }

    pub fn describe(&self, hwnd: HWND) -> (SharedString, Image) {
        let known = self.windows.borrow().iter().find(|w| w.hwnd == hwnd).map(|w| (w.title.clone(), w.face.icon.clone()));
        known.unwrap_or_else(|| (title(hwnd), icon::of_window(hwnd, class(hwnd) == "ApplicationFrameWindow").0.icon))
    }

    /// Görev çubuğu davranışı: öndekini küçült, diğerini öne getir.
    pub fn click(&self, index: usize) {
        let Some(hwnd) = self.hwnd(index) else {
            if let Some(program) = self.program(index) {
                crate::launch(&newest(&program));
            }
            return;
        };
        self.toggle_window(hwnd);
    }

    pub fn toggle_window(&self, hwnd: HWND) {
        unsafe {
            if !IsIconic(hwnd).as_bool() && foreground() == hwnd {
                let _ = ShowWindowAsync(hwnd, SW_MINIMIZE);
            } else {
                popup::focus(hwnd);
            }
        }
    }

    /// Klasördeki uygulama: açıksa penceresine geçer, birden çoksa sırayla.
    pub fn open_program(&self, program: &str) {
        let mine = self.windows_of(program);
        // En son kullanılan önce; öndeki zaten onunsa en eskisine geçilir.
        let recent: Vec<HWND> = by_recency().into_iter().filter(|h| mine.contains(h)).collect();
        match recent.as_slice() {
            [] => crate::launch(&newest(program)),
            [only] => self.toggle_window(*only),
            [first, .., last] => popup::focus(if self.active.get() == *first { *last } else { *first }),
        }
    }

    /// Art arda gelen olayları tek yenilemede toplar.
    fn reload_soon(&self) {
        if !self.refresh.running() {
            self.refresh.start(TimerMode::SingleShot, Duration::from_millis(30), || {
                with(|apps| apps.reload());
            });
        }
    }

    fn reload(&self) {
        let open = by_recency();
        let known: Vec<HWND> = self.windows.borrow().iter().map(|w| w.hwnd).collect();
        // Simge sorgusu başka süreçlere mesaj gönderir; liste ödünç alınmışken yapılmaz.
        let processes = LazyCell::new(processes);
        let new: Vec<Window> = open
            .iter()
            .rev() // Windows en üsttekini önce verir, listede eskiler solda dursun.
            .filter(|hwnd| !known.contains(hwnd))
            .map(|&hwnd| {
                let (face, icon_number) = icon::of_window(hwnd, class(hwnd) == "ApplicationFrameWindow");
                let menu_name = icon::app_id(hwnd).map(|id| format!("shell:AppsFolder\\{id}"));
                Window { hwnd, title: title(hwnd), face, icon_number, program: program_of(hwnd, &processes), menu_name }
            })
            .collect();
        let fresh: Vec<HWND> = new.iter().map(|w| w.hwnd).collect();
        {
            let mut windows = self.windows.borrow_mut();
            windows.retain(|w| open.contains(&w.hwnd));
            for window in windows.iter_mut() {
                window.title = title(window.hwnd);
            }
            windows.extend(new);
        }
        self.follow_versions();
        self.lend_faces();
        // Yeni açılan pencere simgesini biraz sonra veriyor olabilir.
        let late: Vec<HWND> = self.windows.borrow().iter().filter(|w| fresh.contains(&w.hwnd) && w.face.icon.size().width == 0).map(|w| w.hwnd).collect();
        if !late.is_empty() {
            Timer::single_shot(Duration::from_secs(FACE_RETRY[0]), move || {
                with(|apps| {
                    late.iter().for_each(|hwnd| apps.reload_icon(*hwnd));
                    apps.publish();
                })
            });
        }
        self.marks.borrow_mut().retain(|hwnd, _| unsafe { IsWindow(Some(HWND(*hwnd as *mut _))) }.as_bool());
        self.arrived();
        self.publish();
        crate::with_app(|app| {
            app.tiles.windows_changed(app);
            app.preview.windows_changed(app);
            app.scenes.opened(app, &fresh);
            if !fresh.is_empty() {
                app.usage.settle(app);
            }
            crate::folders::refresh(app);
            app.tuck.sync(app);
        });
    }

    /// Simgesi okunamamış sabit uygulama, penceresi açılınca onun simgesini alır.
    fn lend_faces(&self) {
        let windows = self.windows.borrow();
        for (program, face) in self.pin_faces.borrow_mut().iter_mut().filter(|(_, face)| face.icon.size().width == 0) {
            if let Some(window) = windows.iter().find(|w| w.face.icon.size().width > 0 && same(&w.program, program)) {
                *face = window.face.clone();
            }
        }
    }

    /// Güncellenip klasör değiştiren uygulamanın kaydı da yeni yerini gösterir.
    fn follow_versions(&self) {
        let mut changed = false;
        {
            let mut windows = self.windows.borrow_mut();
            let mut pins = self.pins.borrow_mut();
            for pin in pins.iter_mut().flat_map(|p| if p.is_folder() { p.apps.iter_mut().collect::<Vec<_>>() } else { vec![p] }) {
                // Tarayıcıyla kurulmuş site uygulamasının penceresi tarayıcınındır; kaydı ona dönmesin.
                if pin.program.contains("._crx_") {
                    continue;
                }
                // Programı başka bilgiyle açan kayıt (tarayıcı profili, Discord) kısayolunda
                // kalır; dosyasına dönerse o bilgi kaybolur. Penceresi ona katılır.
                if pin.program.starts_with("shell:") {
                    for window in windows.iter_mut().filter(|w| w.menu_name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(&pin.program))) {
                        window.program = pin.program.clone();
                    }
                    continue;
                }
                let mine = |w: &&Window| same(&w.program, &pin.program);
                if let Some(window) = windows.iter().find(mine).filter(|w| !w.program.is_empty() && !w.program.eq_ignore_ascii_case(&pin.program)) {
                    pin.program = window.program.clone();
                    changed = true;
                }
            }
        }
        if changed {
            self.save();
        }
    }

    /// Bazı uygulamalar simgesini pencere açıldıktan sonra verir.
    fn reload_icon(&self, hwnd: HWND) {
        let number = icon::number(hwnd);
        if self.windows.borrow().iter().any(|w| w.hwnd == hwnd && w.icon_number == number && w.face.icon.size().width > 0) {
            return;
        }
        let (fresh, number) = icon::of_window(hwnd, class(hwnd) == "ApplicationFrameWindow");
        if fresh.icon.size().width == 0 {
            return;
        }
        if let Some(window) = self.windows.borrow_mut().iter_mut().find(|w| w.hwnd == hwnd) {
            (window.face, window.icon_number) = (fresh, number);
        }
    }

    /// Öne gelen pencerenin beklediği dikkat verilmiş olur.
    fn arrived(&self) {
        let front = foreground();
        self.active.set(front);
        if let Some(mark) = self.marks.borrow_mut().get_mut(&(front.0 as isize)) {
            mark.calling = false;
        }
    }

    /// Pencere dikkat istiyor. Öndeyse zaten bakılıyordur.
    fn called(&self, hwnd: HWND) {
        let hwnd = root_owner(hwnd);
        if hwnd == foreground() || !self.lists(hwnd) {
            return;
        }
        let before = std::mem::replace(&mut self.marks.borrow_mut().entry(hwnd.0 as isize).or_default().calling, true);
        if !before {
            self.publish();
            crate::with_app(|app| app.tuck.call(app));
        }
    }

    /// Uygulama bir penceresinin ilerlemesini bildirdi.
    pub fn progressed(&self, hwnd: HWND, progress: Progress) {
        let hwnd = root_owner(hwnd);
        let before = self.mark(hwnd);
        let mut mark = before;
        mark.take(progress);
        if mark != before {
            self.marks.borrow_mut().insert(hwnd.0 as isize, mark);
            if self.lists(hwnd) {
                self.publish();
            }
        }
    }

    fn lists(&self, hwnd: HWND) -> bool {
        self.windows.borrow().iter().any(|w| w.hwnd == hwnd)
    }

    fn mark(&self, hwnd: HWND) -> Mark {
        self.marks.borrow().get(&(hwnd.0 as isize)).copied().unwrap_or_default()
    }

    /// Bir simgenin bardaki görünüşü.
    fn row(&self, slot: &Slot) -> Option<AppItem> {
        if !slot.hwnd.is_invalid() {
            let mark = self.mark(slot.hwnd);
            return self.windows.borrow().iter().find(|w| w.hwnd == slot.hwnd).map(|w| AppItem {
                calling: mark.calling,
                progress: mark.value,
                progress_state: mark.state as i32,
                active: w.hwnd == self.active.get(),
                minimized: unsafe { IsIconic(w.hwnd) }.as_bool(),
                name: w.menu_name.clone().unwrap_or_else(|| file_name(&w.program)).into(),
                ..item(w.face.clone())
            });
        }
        let pin = self.pins.borrow().iter().find(|p| p.program == slot.program).cloned()?;
        if !pin.is_folder() {
            return Some(AppItem { closed: true, name: pin.name.into(), ..item(self.pin_face(&pin.program)) });
        }
        let open: Vec<HWND> = pin.apps.iter().flat_map(|app| self.windows_of(&app.program)).collect();
        let marks: Vec<Mark> = open.iter().map(|hwnd| self.mark(*hwnd)).collect();
        let busy = marks.iter().find(|m| m.state != 0).copied().unwrap_or_default();
        Some(AppItem {
            calling: marks.iter().any(|m| m.calling),
            progress: busy.value,
            progress_state: busy.state as i32,
            active: open.contains(&self.active.get()),
            closed: open.is_empty(),
            folder: true,
            name: pin.name.as_str().into(),
            ..item(self.folder_face(&pin))
        })
    }

    fn publish(&self) {
        if self.held.get() {
            return;
        }
        let slots = {
            let windows = self.windows.borrow();
            let open: Vec<(HWND, &str)> = windows.iter().map(|w| (w.hwnd, w.program.as_str())).collect();
            arrange(&self.slots.borrow(), &open, &self.pins.borrow(), &self.order.borrow())
        };
        let mut slots = slots;
        slots.sort_by_cached_key(|slot| self.side_of(&slot.program));
        let (slots, mut rows): (Vec<Slot>, Vec<AppItem>) = slots.into_iter().filter_map(|slot| self.row(&slot).map(|row| (slot, row))).unzip();
        let start = |side: usize| slots.iter().position(|slot| self.side_of(&slot.program) >= side).unwrap_or(slots.len());
        for side in (1..=SIDES).rev() {
            let (first, model) = (start(side), &self.side_models[side - 1]);
            crate::cards::sync_rows(model, rows.split_off(first));
            if self.sides.row_data(side - 1).is_some_and(|old| old.first != first as i32) {
                self.sides.set_row_data(side - 1, SideApps { first: first as i32, items: model.clone().into() });
            }
        }
        crate::cards::sync_rows(&self.model, rows);
        self.slots.replace(slots);
    }

    fn handle(&self, event: u32, hwnd: HWND) {
        let listed = self.windows.borrow().iter().any(|w| w.hwnd == hwnd);
        match event {
            EVENT_SYSTEM_FOREGROUND => {
                if listed {
                    // Liste değişmedi, yalnızca öndeki değişti.
                    self.reload_icon(hwnd);
                    self.arrived();
                    self.publish();
                } else {
                    self.reload_soon();
                }
                crate::trayhost::raise();
                crate::with_app(|app| {
                    app.usage.settle(app);
                    app.bar.update_fullscreen();
                    app.twins.each(|twin| twin.bar.update_fullscreen());
                    if listed {
                        app.tuck.sync(app);
                    }
                    // Hareketli duvar kağıdı programları değişikliği haber
                    // vermez; masaüstüne dönüşte, en çok dakikada bir bakmak yeter.
                    let due = self.looked.get().is_none_or(|at| at.elapsed() > LOOK_AGAIN);
                    if due && desktop_in_front() {
                        self.looked.set(Some(Instant::now()));
                        app.appearance_changed();
                    }
                });
            }
            _ if listed || is_top_level(hwnd) => self.reload_soon(),
            _ => {}
        }
    }

    /// Sekme başlığı veya simge değişti; listeyi baştan taramaz.
    fn renamed(&self, hwnd: HWND) {
        if !self.windows.borrow().iter().any(|w| w.hwnd == hwnd) {
            return self.reload_soon();
        }
        self.reload_icon(hwnd);
        if let Some(window) = self.windows.borrow_mut().iter_mut().find(|w| w.hwnd == hwnd) {
            window.title = title(hwnd);
        }
        self.publish();
        crate::with_app(|app| app.preview.windows_changed(app));
    }
}

/// Windows'un kendi görev çubuğuna da verdiği haber: yalnızca çubukta yeri
/// olan pencereler için gelir.
pub fn shell_event(code: usize, hwnd: HWND) {
    with(|apps| match code as u32 {
        HSHELL_WINDOWCREATED | HSHELL_WINDOWDESTROYED | HSHELL_WINDOWREPLACED => apps.reload_soon(),
        HSHELL_FLASH => {
            apps.renamed(hwnd);
            apps.called(hwnd);
        }
        HSHELL_REDRAW => apps.renamed(hwnd),
        _ => {}
    });
}

/// Kapalıyken de barda duran simgelerin sayısı.
pub fn pinned() -> usize {
    let mut count = 0;
    with(|apps| count = apps.pins.borrow().iter().filter(|p| p.side == 0 || !apps.open_sides.get()[p.side - 1]).count());
    count
}

/// Barda duran yan gruplar değişmiş olabilir.
pub fn set_sides(open: [bool; SIDES]) {
    with(|apps| {
        if apps.open_sides.replace(open) != open {
            apps.publish();
        }
    });
}

fn with(action: impl FnOnce(&Apps)) {
    APPS.with(|cell| {
        if let Some(apps) = cell.get() {
            action(apps);
        }
    });
}

unsafe extern "system" fn on_event(_: HWINEVENTHOOK, event: u32, hwnd: HWND, object: i32, child: i32, _: u32, _: u32) {
    if object == OBJID_WINDOW.0 && child == 0 && !hwnd.is_invalid() {
        with(|apps| apps.handle(event, hwnd));
    }
}

unsafe extern "system" fn collect(hwnd: HWND, list: LPARAM) -> BOOL {
    if belongs_on_taskbar(hwnd) {
        // reload() içindeki liste, EnumWindows dönene kadar yaşar.
        unsafe { (*(list.0 as *mut Vec<HWND>)).push(hwnd) };
    }
    true.into()
}

/// Windows'un kendi görev çubuğunun kuralları.
fn belongs_on_taskbar(hwnd: HWND) -> bool {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            return false;
        }
        let style = WINDOW_EX_STYLE(GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32);
        if !style.contains(WS_EX_APPWINDOW) {
            let owned = GetWindow(hwnd, GW_OWNER).is_ok_and(|owner| !owner.is_invalid());
            if owned || style.contains(WS_EX_TOOLWINDOW) || style.contains(WS_EX_NOACTIVATE) {
                return false;
            }
        }
        // Askıdaki mağaza uygulamaları ve başka sanal masaüstündeki pencereler.
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4);
        cloaked == 0
            && !title(hwnd).is_empty()
            && !matches!(class(hwnd).as_str(), "Progman" | "WorkerW" | "Windows.UI.Core.CoreWindow")
    }
}

/// En son kullanılan önce.
pub fn by_recency() -> Vec<HWND> {
    let mut open: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&raw mut open as isize));
    }
    open
}

/// Verilen programın açık penceresi.
pub fn window_of(path: &str) -> Option<HWND> {
    by_recency().into_iter().find(|hwnd| icon::exe_path(*hwnd).is_some_and(|p| p.eq_ignore_ascii_case(path)))
}

fn program_of(hwnd: HWND, processes: &Processes) -> String {
    let path = icon::exe_path(hwnd).unwrap_or_default();
    // Mağaza uygulamaları dosyasından değil kimliğinden açılır.
    let packaged = class(hwnd) == "ApplicationFrameWindow" || path.to_lowercase().contains("\\windowsapps\\");
    match packaged.then(|| icon::any_id(hwnd)).flatten() {
        Some(id) => format!("shell:AppsFolder\\{id}"),
        None => launcher(hwnd, &path, processes).unwrap_or(path),
    }
}

/// Çalışan süreçler: numarası, onu başlatanın numarası ve dosya adı.
pub type Processes = HashMap<u32, (u32, String)>;

pub fn processes() -> Processes {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::*;
    let mut list = HashMap::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return list };
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            let len = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(entry.szExeFile.len());
            list.insert(entry.th32ProcessID, (entry.th32ParentProcessID, String::from_utf16_lossy(&entry.szExeFile[..len])));
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    list
}

/// Steam gibi uygulamalarda pencere yardımcı bir programındır; asıl program
/// onu başlatan ve üst klasörde duran programdır.
fn launcher(hwnd: HWND, path: &str, processes: &Processes) -> Option<String> {
    let mut pid = process_of(hwnd);
    let mut found = None;
    // Zincir kısadır; numarası yeniden kullanılmış bir süreçte dönüp durmasın.
    for _ in 0..4 {
        pid = processes.get(&pid)?.0;
        let Some(parent) = icon::process_path(pid) else { break };
        if is_above(&parent, found.as_deref().unwrap_or(path)) {
            found = Some(parent);
        } else if !parent.eq_ignore_ascii_case(found.as_deref().unwrap_or(path)) {
            break;
        }
    }
    found
}

/// `parent` programı, `child` programının bir üst klasöründe mi?
fn is_above(parent: &str, child: &str) -> bool {
    let (parent, child) = (parent.to_lowercase(), child.to_lowercase());
    // Steam'in açtığı oyun onun yardımcısı değildir.
    if child.contains("\\steamapps\\common\\") {
        return false;
    }
    let folder = |path: &str| path.rfind('\\').map(|at| path[..=at].to_owned()).unwrap_or_default();
    let (above, below) = (folder(&parent), folder(&child));
    above.matches('\\').count() > 2 && below.len() > above.len() && below.starts_with(&above)
}

/// Sürüm klasörü silinmişse aynı programın en yeni sürümü.
pub fn newest(program: &str) -> String {
    let path = Path::new(program);
    let found = || {
        let (name, version) = (path.file_name()?, path.parent()?);
        if key(program) == program.to_lowercase() || path.exists() {
            return None;
        }
        let siblings = std::fs::read_dir(version.parent()?).ok()?.flatten().map(|entry| entry.path().join(name));
        siblings.filter(|p| same(&p.to_string_lossy(), program)).max_by_key(|p| p.metadata().and_then(|m| m.modified()).ok())
    };
    found().map_or_else(|| program.to_owned(), |p| p.to_string_lossy().into_owned())
}

pub fn process_of(hwnd: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

/// Pencerenin asıl uygulaması. Mağaza uygulamalarının çerçevesi ortak bir
/// süreçtedir, uygulamanın kendisi içindeki penceredir.
fn real_process(hwnd: HWND) -> Option<u32> {
    if class(hwnd) != "ApplicationFrameWindow" {
        return Some(process_of(hwnd));
    }
    let inside = unsafe { FindWindowExW(Some(hwnd), None, w!("Windows.UI.Core.CoreWindow"), PCWSTR::null()) };
    inside.ok().map(process_of)
}

/// Kapanmayan uygulamayı zorla sonlandırır. Kaydedilmemiş iş kaybolur.
pub fn kill(hwnd: HWND) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_TERMINATE, TerminateProcess};
    // Dosya Gezgini masaüstüyle aynı süreçte: onu sonlandırmak masaüstünü de götürür.
    let desktop = process_of(unsafe { GetShellWindow() });
    let Some(pid) = real_process(hwnd).filter(|pid| *pid != desktop) else {
        close(hwnd);
        return;
    };
    let result = unsafe {
        OpenProcess(PROCESS_TERMINATE, false, pid).and_then(|process| {
            let result = TerminateProcess(process, 1);
            let _ = CloseHandle(process);
            result
        })
    };
    if let Err(e) = result {
        crate::log(&format!("uygulama sonlandırılamadı: {e}"));
    }
}

pub fn show(hwnd: HWND, how: SHOW_WINDOW_CMD) {
    let _ = unsafe { ShowWindowAsync(hwnd, how) };
}

fn is_top_level(hwnd: HWND) -> bool {
    unsafe { GetAncestor(hwnd, GA_ROOT) == hwnd }
}

/// Öndeki pencere bir iletişim kutusuysa onu açan ana pencere.
pub fn foreground() -> HWND {
    root_owner(unsafe { GetForegroundWindow() })
}

fn root_owner(hwnd: HWND) -> HWND {
    unsafe { GetAncestor(hwnd, GA_ROOTOWNER) }
}

pub fn desktop_in_front() -> bool {
    matches!(class(foreground()).as_str(), "Progman" | "WorkerW")
}

/// Ekranı kaplayan en üstteki pencere. Masaüstünün sağ tık menüsü ve Alt+Tab
/// da öne geçer ama uygulama değildir, onlar sayılmaz.
pub fn covering(screen: crate::geometry::Rect) -> Option<HWND> {
    let covers = |hwnd: &HWND| {
        let mut r = RECT::default();
        let known = unsafe { !IsIconic(*hwnd).as_bool() && GetWindowRect(*hwnd, &mut r).is_ok() };
        known && r.left <= screen.left && r.top <= screen.top && r.right >= screen.right && r.bottom >= screen.bottom
    };
    // Barda listelenmeyen bir pencere de ekranı kaplıyor olabilir.
    let front = foreground();
    std::iter::once(front).filter(|hwnd| !is_shell_surface(&class(*hwnd))).chain(by_recency()).find(covers)
}

/// Masaüstü ya da Windows'un onun üstünde açtığı menü ve geçiş ekranı.
fn is_shell_surface(class: &str) -> bool {
    matches!(class, "Progman" | "WorkerW") || class.starts_with("XamlExplorerHostIslandWindow")
}

/// Pencere yalnızca büyütülmüş mü? Oyunlar ve tarayıcının tam ekranı
/// çerçevesini bırakır, onlar tam ekrandır.
pub fn is_maximized(hwnd: HWND) -> bool {
    unsafe { IsZoomed(hwnd).as_bool() && WINDOW_STYLE(GetWindowLongPtrW(hwnd, GWL_STYLE) as u32).contains(WS_THICKFRAME) }
}

fn title(hwnd: HWND) -> SharedString {
    let mut buffer = [0u16; 256];
    let len = unsafe { GetWindowTextW(hwnd, &mut buffer) } as usize;
    String::from_utf16_lossy(&buffer[..len]).into()
}

fn class(hwnd: HWND) -> String {
    let mut buffer = [0u16; 128];
    let len = unsafe { GetClassNameW(hwnd, &mut buffer) } as usize;
    String::from_utf16_lossy(&buffer[..len])
}

/// Pencereye kapanmasını söyler; kaydedilmemiş iş varsa uygulama sorar.
/// SC_CLOSE değil: yeni Windows sürümü onu başka süreçten gelince sessizce yutuyor.
/// Mesaj gönderilemediyse `false`.
pub fn close(hwnd: HWND) -> bool {
    let sent = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    if let Err(e) = &sent {
        crate::log(&format!("pencere kapatılamadı: {e}"));
    }
    sent.is_ok()
}

fn file_name(program: &str) -> String {
    Path::new(program).file_stem().unwrap_or_default().to_string_lossy().into_owned()
}

pub fn item(face: Face) -> AppItem {
    AppItem { icon: face.icon, mirror: face.mirror, glow: face.glow, ..Default::default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_that_moved_to_a_new_version_keeps_its_icon() {
        let dir = std::env::temp_dir().join(format!("mwt-simge-{}", std::process::id()));
        let new = dir.join("app-1.0.2");
        std::fs::create_dir_all(&new).unwrap();
        let windows = std::env::var("windir").unwrap();
        std::fs::copy(Path::new(&windows).join("System32\\cmd.exe"), new.join("deneme.exe")).unwrap();
        let (send, receive) = std::sync::mpsc::channel();
        let old = dir.join("app-1.0.1\\deneme.exe").to_string_lossy().into_owned();
        crate::catalog::icons(vec![old], move |_, pixels| _ = send.send(pixels.is_some()));
        let found = receive.recv_timeout(Duration::from_secs(20));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(found, Ok(true));
    }

    #[test]
    fn the_desktop_and_its_menu_are_not_apps() {
        for class in ["Progman", "WorkerW", "XamlExplorerHostIslandWindow", "XamlExplorerHostIslandWindow_WASDK"] {
            assert!(is_shell_surface(class), "{class}");
        }
        // Dosya Gezgini'nin F11 tam ekranı ve oyunlar uygulamadır.
        for class in ["CabinetWClass", "UnrealWindow", "Chrome_WidgetWin_1", ""] {
            assert!(!is_shell_surface(class), "{class}");
        }
    }

    #[test]
    fn progress_follows_what_the_app_says() {
        let mut mark = Mark::default();
        mark.take(Progress::Value(0.25));
        assert_eq!((mark.state, mark.value), (2, 0.25));
        mark.take(Progress::State(4));
        mark.take(Progress::Value(0.5));
        assert_eq!((mark.state, mark.value), (4, 0.5));
        mark.take(Progress::State(0));
        assert_eq!(mark, Mark::default());
    }

    #[test]
    #[ignore = "ölçüm"]
    fn how_long_the_list_takes() {
        let clock = |what: &str, work: &dyn Fn()| {
            work();
            let start = Instant::now();
            (0..20).for_each(|_| work());
            println!("{what}: {:?}", start.elapsed() / 20);
        };
        let open = by_recency();
        println!("{} pencere", open.len());
        clock("pencereleri tara", &|| _ = by_recency());
        clock("öndeki", &|| _ = foreground());
        clock("başlıklar", &|| open.iter().for_each(|h| _ = title(*h)));
        for hwnd in &open {
            let store = class(*hwnd) == "ApplicationFrameWindow";
            println!("{}", class(*hwnd));
            clock("  simge", &|| _ = icon::of_window(*hwnd, store));
            clock("  simge numarası", &|| _ = icon::number(*hwnd));
            clock("  program", &|| _ = program_of(*hwnd, &processes()));
        }
    }

    #[test]
    fn helpers_belong_to_the_program_above_them() {
        assert!(is_above("C:\\Apps\\Steam\\steam.exe", "C:\\Apps\\Steam\\bin\\cef\\helper.exe"));
        assert!(!is_above("C:\\Apps\\Steam\\steam.exe", "C:\\Apps\\Steam\\steamapps\\common\\Oyun\\oyun.exe"));
        assert!(!is_above("C:\\Windows\\explorer.exe", "C:\\Windows\\System32\\notepad.exe"));
        assert!(!is_above("C:\\Apps\\Other\\a.exe", "C:\\Apps\\Steam\\b.exe"));
        assert!(!is_above("C:\\Apps\\Steam\\a.exe", "C:\\Apps\\Steam\\b.exe"));
    }

    fn hwnd(n: usize) -> HWND {
        HWND(n as *mut _)
    }

    fn pin(program: &str) -> Pin {
        Pin::app(program, program)
    }

    /// "a1 b c2": a'nın 1 numaralı penceresi, sabitlenmiş b, c'nin 2 numarası.
    fn text(slots: &[Slot]) -> String {
        let one = |s: &Slot| if s.hwnd.is_invalid() { s.program.clone() } else { format!("{}{}", s.program, s.hwnd.0 as usize) };
        slots.iter().map(one).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn pinned_apps_keep_their_place_and_swallow_their_windows() {
        let open = [(hwnd(1), "a"), (hwnd(2), "b"), (hwnd(3), "a")];
        let pins = [pin("b"), pin("z")];
        let first = arrange(&[], &open, &pins, &[]);
        assert_eq!(text(&first), "b2 z a1 a3");
        // Sabitlenmiş uygulamanın penceresi kapanınca yerinde simgesi kalır, açılınca geri gelir.
        let closed = arrange(&first, &open[2..], &pins, &[]);
        assert_eq!(text(&closed), "b z a3");
        let again = arrange(&closed, &[(hwnd(3), "a"), (hwnd(9), "b"), (hwnd(10), "z"), (hwnd(11), "z")], &pins, &[]);
        assert_eq!(text(&again), "b9 z10 z11 a3");
        assert_eq!(text(&arrange(&[], &open, &[], &[])), "a1 a3 b2");
    }

    #[test]
    fn the_users_order_survives_everything() {
        let open = [(hwnd(1), "a"), (hwnd(2), "b"), (hwnd(3), "c")];
        // Kullanıcı c'yi başa çekmiş: yeni pencere sırayı bozmaz.
        let mine: Vec<Slot> = [(3, "c"), (1, "a"), (2, "b")].map(|(n, p)| Slot { hwnd: hwnd(n), program: p.into() }).to_vec();
        let more = [open[0], open[1], open[2], (hwnd(4), "d"), (hwnd(5), "a")];
        assert_eq!(text(&arrange(&mine, &more, &[], &[])), "c3 a1 a5 b2 d4");
        // Kapatılıp yeniden açılan pencere ve yeniden başlayan bar da.
        let order: Vec<String> = ["c", "a", "b"].map(String::from).to_vec();
        assert_eq!(text(&arrange(&mine[1..], &[open[0], open[1], (hwnd(8), "c")], &[], &order)), "c8 a1 b2");
        assert_eq!(text(&arrange(&[], &more, &[pin("b")], &order)), "c3 a1 a5 b2 d4");
        let kept = merge_order(&["x", "c", "y", "a"].map(String::from), ["a", "c", "a"].map(String::from).into_iter());
        assert_eq!(kept, ["x", "a", "c", "y"]);
    }

    #[test]
    fn windows_of_a_folder_stay_inside_it() {
        let folder = Pin { name: "Oyunlar".into(), program: "folder:1".into(), side: 0, apps: vec![pin("a"), pin("c")] };
        let open = [(hwnd(1), "a"), (hwnd(2), "b")];
        let slots = arrange(&[], &open, &[pin("z"), folder.clone()], &[]);
        assert_eq!(text(&slots), "z folder:1 b2");
        let saved = toml::to_string(&Pins { order: vec!["b".into()], apps: vec![pin("z"), folder.clone()] }).unwrap();
        let read: Pins = toml::from_str(&saved).unwrap();
        assert_eq!((read.order, read.apps), (vec!["b".to_owned()], vec![pin("z"), folder]));
        // Önceki sürümün dosyası.
        let old: Pins = toml::from_str("[[apps]]\nname = \"A\"\nprogram = \"a\"\n").unwrap();
        assert_eq!(old.apps.len(), 1);
    }

    #[test]
    fn a_new_version_is_still_the_same_program() {
        assert!(same("C:\\D\\app-1.0.9275\\Discord.exe", "c:\\d\\app-1.0.9300\\discord.exe"));
        assert!(!same("C:\\D\\app-1.0\\a.exe", "C:\\D\\app-1.0\\b.exe"));
        assert!(!same("C:\\D\\app-data\\a.exe", "C:\\D\\app-1.0\\a.exe"));
    }
}
