//! Dosya rafı: bara bırakılan dosyalar burada bekler, sonra istenen yere
//! sürüklenir. Yalnızca dosyaların yolu tutulur; dosyanın kendisi yerinden
//! oynamaz ve kopyalanmaz.

use std::sync::atomic::{AtomicBool, AtomicI64, Ordering::Relaxed};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, Global, Timer, TimerMode};
use slint::platform::WindowEvent;
use windows::Win32::Foundation::{HWND, POINTL};
use windows::Win32::System::Com::{CoTaskMemFree, DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL};
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::*;
use windows::core::{HSTRING, Ref, Result, implement};

use crate::gauges::program_name;
use crate::jumps;
use crate::lang::tr;
use crate::cards::{line, words};
use crate::store::{Store, drop_row};
use crate::widgets::{Card, Kind};
use crate::{App, CardState, Data, Line, catalog, launch, on_app, with_app};

const MOST: usize = 60;
/// Bırakılan yerin arayüze ulaşması için beklenen süre.
const SETTLE: Duration = Duration::from_millis(80);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Files {
    files: Vec<String>,
}

impl Files {
    /// Yeni gelen üste konur, zaten rafta olan ikinci kez eklenmez.
    fn add(&mut self, paths: Vec<String>) {
        for path in paths.into_iter().rev() {
            self.files.retain(|f| !f.eq_ignore_ascii_case(&path));
            self.files.insert(0, path);
        }
        self.files.truncate(MOST);
    }
}

pub struct Shelf {
    store: Store<Files>,
    /// Sürüklenen dosyanın üstünde durduğu simge.
    aimed: RefCell<Option<String>>,
    /// O simgenin bulunduğu grup.
    aimed_group: Cell<i32>,
    timer: Timer,
}

impl Shelf {
    pub fn new(dir: &Path) -> Self {
        Self { store: Store::new(dir, "shelf.toml", "dosya rafı"), aimed: RefCell::default(), aimed_group: Cell::default(), timer: Timer::default() }
    }

    pub fn reload(&self) -> bool {
        self.store.reload()
    }

    pub fn count(&self) -> usize {
        self.store.get().files.len()
    }

    fn path(&self, row: usize) -> Option<String> {
        self.store.get().files.get(row).cloned()
    }

    fn change(&self, app: &App, change: impl FnOnce(&mut Vec<String>)) {
        self.store.change(|shelf| change(&mut shelf.files));
        self.changed(app);
    }

    pub fn changed(&self, app: &App) {
        app.tiles.show_shelf(app);
        app.cards.refresh_only(app, &[Card::Shelf]);
    }

    /// Dosya bir simgenin üstüne geldi ya da üstünden ayrıldı.
    pub fn aim(&self, app: &App, group: i32, row: Option<usize>, center: f32) {
        // Dosya bir gruptan ötekine geçince ikisi de haber verir; geç kalan ayrılık sayılmaz.
        if row.is_none() && self.aimed_group.get() != group {
            return;
        }
        self.aimed_group.set(group);
        // Sıra değil program tutulur: sürüklerken pencereler değişebilir.
        let program = row.and_then(|row| app.apps.program(row)).filter(|p| !p.is_empty());
        self.aimed.replace(program.clone());
        app.hide_tooltip();
        let Some(program) = program else { return };
        catalog::worker(move || {
            let name = catalog::display_name(&program).unwrap_or_else(|| program_name(&program));
            on_app(move |app| {
                if app.shelf.aimed.borrow().as_ref() == Some(&program) {
                    app.show_label(trf!("{} ile aç", name).into(), center);
                }
            });
        });
    }

    /// Dosyalar bırakıldı: bir simgenin üstündeyse onunla açılır, yoksa rafa girer.
    fn landed(&self, app: &App, at: Option<f32>, paths: Vec<String>) {
        aim_at(app, at);
        if at.is_none() {
            self.aimed.replace(None);
        }
        // Hangi simge olduğunu arayüz bir sonraki turda söyler.
        let paths = Cell::new(paths);
        self.timer.start(TimerMode::SingleShot, SETTLE, move || {
            let paths = paths.take();
            _ = with_app(|app| {
                let program = app.shelf.aimed.take();
                app.each_bar(|ui| Data::get(ui).set_files_over(false));
                clear_aim(app);
                match program {
                    Some(program) => jumps::open_with(program, paths),
                    None => app.shelf.dropped(app, paths),
                }
            });
        });
    }

    /// Bara bırakılan dosyalar. Raf açılır ki nereye gittikleri görünsün.
    fn dropped(&self, app: &App, paths: Vec<String>) {
        self.store.change(|shelf| shelf.add(paths));
        if !app.island.visible_cards(app).contains(&Card::Shelf) {
            let pointer = app.here().along().map_or(0.0, |at| at as f32 / app.scale());
            let center = app.board.center_of(Kind::Shelf).unwrap_or(pointer);
            app.island.toggle_card(app, Card::Shelf, center);
        }
        self.changed(app);
    }

    pub fn open(&self, app: &App, row: usize) {
        if let Some(path) = self.path(row) {
            launch(&path);
            app.island.close();
        }
    }

    pub fn remove(&self, app: &App, row: usize) {
        self.change(app, |files| drop_row(files, row));
    }

    pub fn clear(&self, app: &App) {
        self.change(app, Vec::clear);
    }

    /// Dosyaları panoya koyar; Gezgin'de Ctrl+V ile kopyalanırlar.
    pub fn copy_all(&self, app: &App) {
        let files = self.store.get().files.clone();
        if files.is_empty() {
            return;
        }
        match copy(&files) {
            Ok(()) => app.tiles.done(Kind::Shelf, tr("Kopyalandı")),
            Err(e) => crate::log(&format!("raftakiler kopyalanamadı: {e}")),
        }
    }

    /// Satırı tutup sürüklemek dosyayı sürüklemektir. Bırakılana kadar dönmez.
    pub fn drag(&self, app: &App, row: usize) {
        let Some(path) = self.path(row) else { return };
        app.island.hold_open(true);
        drag_out(app.island.hwnd(), app.island.panel().window(), &path);
        app.island.hold_open(false);
        self.tidy();
    }

    /// Taşınmış veya silinmiş dosyalar raftan düşer. Takılı olmayan diskteki
    /// dosya durur. Ağdaki dosya bekletebilir, o yüzden arka planda bakılır.
    pub fn tidy(&self) {
        let files = self.store.get().files.clone();
        if files.is_empty() {
            return;
        }
        catalog::worker(move || {
            let gone: Vec<String> = files.into_iter().filter(|f| is_gone(Path::new(f))).collect();
            if !gone.is_empty() {
                on_app(move |app| app.shelf.change(app, |files| files.retain(|f| !gone.contains(f))));
            }
        });
    }

    pub fn card(&self, app: &App) -> (CardState, Vec<Line>) {
        let files = self.store.get().files.clone();
        let lines: Vec<Line> = files
            .iter()
            .map(|file| {
                let path = PathBuf::from(file);
                let part = |p: Option<&std::ffi::OsStr>| p.map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let name = part(path.file_name());
                // Uzun adın sonu kesilince türü de görünmez olurdu.
                let kind = part(path.extension()).to_uppercase();
                let place = part(path.parent().and_then(Path::file_name));
                Line {
                    icon: app.cards.icon(file),
                    detail: [place, kind].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" · ").into(),
                    ..line("\u{E8A5}", if name.is_empty() { file.clone() } else { name })
                }
            })
            .collect();
        let state = CardState {
            note: tr("Dosyaları bara sürükleyip bırak, burada beklesinler. Sonra istediğin yere sürükle.").into(),
            actions: if lines.is_empty() { words(&[]) } else { words(&[tr("Kopyala"), tr("Boşalt")]) },
            value: -1.0,
            ..Default::default()
        };
        (state, lines)
    }
}

/// Dosyaları panoya koyar.
pub fn copy(files: &[String]) -> Result<()> {
    // Pano, içeriği bizden sonra da versin.
    data_of(files).and_then(|data| unsafe { OleSetClipboard(&data).and_then(|()| OleFlushClipboard()) })
}

/// Dosyayı pencereden dışarı sürükletir, bırakılana kadar dönmez. Bir yere
/// bırakıldıysa doğru döner.
pub fn drag_out(from: HWND, window: &slint::Window, path: &str) -> bool {
    // "Taşı" izni verilmez: aynı diskte Gezgin asıl dosyayı yerinden alırdı.
    let result = data_of(&[path.to_owned()]).and_then(|data| unsafe { SHDoDragDrop(Some(from), &data, None, DROPEFFECT_COPY | DROPEFFECT_LINK) });
    // Fare tuşunun bırakıldığını Windows bize söylemez.
    window.dispatch_event(WindowEvent::PointerExited);
    match result {
        Ok(effect) => effect != DROPEFFECT_NONE,
        Err(e) => {
            crate::log(&format!("dosya sürüklenemedi: {e}"));
            false
        }
    }
}

fn is_gone(path: &Path) -> bool {
    !path.exists() && path.parent().is_some_and(Path::exists)
}

/// Windows'un kendi dosya paketi: Gezgin'den sürüklenmiş gibi davranır.
fn data_of(paths: &[String]) -> Result<IDataObject> {
    unsafe { items_of(paths)?.BindToHandler(None, &BHID_DataObject) }
}

pub fn items_of(paths: &[String]) -> Result<IShellItemArray> {
    let mut ids: Vec<*const ITEMIDLIST> = Vec::new();
    for path in paths {
        let mut id = std::ptr::null_mut();
        // Bulunamayan dosya ötekileri engellemesin.
        if unsafe { SHParseDisplayName(&HSTRING::from(path), None, &mut id, 0, None) }.is_ok() {
            ids.push(id);
        }
    }
    unsafe {
        let items = SHCreateShellItemArrayFromIDLists(&ids);
        ids.iter().for_each(|id| CoTaskMemFree(Some(id.cast())));
        items
    }
}

/// Bırakılan dosyaları alan taraf. winit'inki bıraktığı izni bildirmez;
/// Gezgin bunu "taşındı" sanabilir. Biz her zaman yalnızca "kopya" deriz.
#[implement(IDropTarget)]
struct Target {
    /// Barın ya da ada panelinin penceresi; `HWND` iş parçacıkları arasında taşınamaz.
    bar: isize,
    files: AtomicBool,
    /// Son sorulan nokta.
    last: AtomicI64,
}

pub fn accept(hwnd: HWND) {
    let target: IDropTarget = Target { bar: hwnd.0 as isize, files: AtomicBool::new(false), last: AtomicI64::new(i64::MIN) }.into();
    unsafe {
        let _ = RevokeDragDrop(hwnd);
        if let Err(e) = RegisterDragDrop(hwnd, &target) {
            crate::log(&format!("dosya bırakma açılamadı: {e}"));
        }
    }
}

const FILES: FORMATETC =
    FORMATETC { cfFormat: CF_HDROP.0, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };

/// Dosyaya hiçbir şey yapmayacağımızı söyleyen izin.
fn harmless(allowed: DROPEFFECT, files: bool) -> DROPEFFECT {
    [DROPEFFECT_COPY, DROPEFFECT_LINK].into_iter().find(|e| files && allowed.contains(*e)).unwrap_or(DROPEFFECT_NONE)
}

fn show_ready(on: bool) {
    on_app(move |app| {
        app.each_bar(|ui| Data::get(ui).set_files_over(on));
        if !on {
            clear_aim(app);
        }
    });
}

/// Dosyanın o anki barda bar boyunca yeri, mantıksal piksel.
fn aim_at(app: &App, at: Option<f32>) {
    // Önceki barda iz kalmasın.
    app.each_bar(|ui| Data::get(ui).set_files_at(-1.0));
    app.here_ui(|ui| Data::get(ui).set_files_at(at.unwrap_or(-1.0)));
}

fn clear_aim(app: &App) {
    app.shelf.aimed.replace(None);
    app.each_bar(|ui| Data::get(ui).set_files_at(-1.0));
    app.hide_tooltip();
}

impl Target {
    /// Dosya `bar`ın üstünde: o barın başına geçilir, altındaki simge aranır.
    /// Ada panelinin üstündeyse simge aranmaz.
    fn over(&self, point: &POINTL) -> impl FnOnce(&App) -> Option<f32> + Send + 'static {
        let (bar, x, y) = (self.bar, point.x, point.y);
        move |app| {
            if !app.sit_at(HWND(bar as *mut _)) {
                return None;
            }
            Some(app.here().along_at(x, y) as f32 / app.scale())
        }
    }

    /// Windows, fare kıpırdamasa da sık sık sorar.
    fn moved(&self, point: &POINTL) {
        let now = point.x as u32 as i64 | (point.y as i64) << 32;
        if self.files.load(Relaxed) && self.last.swap(now, Relaxed) != now {
            let over = self.over(point);
            on_app(move |app| {
                let at = over(app);
                aim_at(app, at);
            });
        }
    }
}

/// Windows'un dosya listesindeki yollar.
pub fn paths(list: HDROP) -> Vec<String> {
    let name = |i: u32| unsafe {
        let mut name = vec![0u16; DragQueryFileW(list, i, None) as usize + 1];
        let len = DragQueryFileW(list, i, Some(&mut name)) as usize;
        String::from_utf16_lossy(&name[..len])
    };
    let count = unsafe { DragQueryFileW(list, u32::MAX, None) };
    (0..count).map(name).filter(|path| !path.is_empty()).collect()
}

fn read(data: &IDataObject) -> Result<Vec<String>> {
    unsafe {
        let mut medium = data.GetData(&FILES)?;
        let paths = paths(HDROP(medium.u.hGlobal.0));
        ReleaseStgMedium(&mut medium);
        Ok(paths)
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(&self, data: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, point: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        self.files.store(data.as_ref().is_some_and(|data| unsafe { data.QueryGetData(&FILES) }.is_ok()), Relaxed);
        self.last.store(i64::MIN, Relaxed);
        unsafe { *effect = harmless(*effect, self.files.load(Relaxed)) };
        show_ready(self.files.load(Relaxed));
        self.moved(point);
        Ok(())
    }

    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, point: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        unsafe { *effect = harmless(*effect, self.files.load(Relaxed)) };
        self.moved(point);
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        show_ready(false);
        Ok(())
    }

    fn Drop(&self, data: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, point: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        unsafe { *effect = harmless(*effect, self.files.load(Relaxed)) };
        let paths = data.as_ref().filter(|_| self.files.load(Relaxed)).and_then(|data| read(data).ok()).unwrap_or_default();
        if paths.is_empty() {
            show_ready(false);
        } else {
            let over = self.over(point);
            on_app(move |app| {
                let at = over(app);
                app.shelf.landed(app, at, paths);
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropped_files_go_on_top_once() {
        let mut shelf = Files::default();
        shelf.add(vec!["C:\\a".into(), "C:\\b".into()]);
        shelf.add(vec!["C:\\c".into(), "c:\\B".into()]);
        assert_eq!(shelf.files, ["C:\\c", "c:\\B", "C:\\a"]);
        shelf.add((0..100).map(|i| i.to_string()).collect());
        assert_eq!(shelf.files.len(), MOST);
    }

    #[test]
    fn a_drop_never_asks_for_the_file_to_be_moved() {
        let all = DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK;
        assert_eq!(harmless(all, true), DROPEFFECT_COPY);
        assert_eq!(harmless(DROPEFFECT_MOVE | DROPEFFECT_LINK, true), DROPEFFECT_LINK);
        assert_eq!(harmless(DROPEFFECT_MOVE, true), DROPEFFECT_NONE);
        assert_eq!(harmless(all, false), DROPEFFECT_NONE);
    }

    #[test]
    fn dragged_files_arrive_with_their_whole_path() {
        let folder = std::env::temp_dir().join(format!("mwt-raf-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let files: Vec<String> = ["ilk dosya.txt", "şöğüı.png"].map(|n| folder.join(n).to_string_lossy().into_owned()).to_vec();
        files.iter().for_each(|f| std::fs::write(f, "x").unwrap());
        unsafe { OleInitialize(None) }.unwrap();
        // Bulunamayan dosya ötekilerle gelmez.
        let asked = [files.as_slice(), &[folder.join("yok").to_string_lossy().into_owned()]].concat();
        let data = data_of(&asked).unwrap();
        assert!(unsafe { data.QueryGetData(&FILES) }.is_ok());
        let long = |path: &String| std::fs::canonicalize(path).unwrap();
        assert_eq!(read(&data).unwrap().iter().map(long).collect::<Vec<_>>(), files.iter().map(long).collect::<Vec<_>>());
        files.iter().for_each(|f| std::fs::remove_file(f).unwrap());
        std::fs::remove_dir(&folder).unwrap();
    }

    #[test]
    fn only_really_missing_files_leave_the_shelf() {
        let here = std::env::temp_dir();
        assert!(!is_gone(&here));
        assert!(is_gone(&here.join("mwt-olmayan-dosya")));
        assert!(!is_gone(&here.join("olmayan-klasör").join("dosya")));
    }
}
