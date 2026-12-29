//! Tepsi simgelerinin gerçek sahibiyle konuşma.
//!
//! Uygulamalar simgelerini `Shell_TrayWnd` sınıflı pencereye bildirir. Tepsi
//! widget'ı bardayken bu adla gizli bir pencere açılır: gelen her şey önce
//! Windows'un kendi çubuğuna aynen iletilir, sonra simgenin görüntüsü ve
//! hangi pencereye ait olduğu not edilir. Böylece tıklama doğrudan uygulamaya
//! gider ve onun kendi menüsü açılır. Süreç biterse pencere de gider,
//! Windows'un tepsisi hiçbir şey kaçırmamış olur.
//!
//! Uygulamalar indirme ve kopyalama ilerlemesini de bu pencerenin
//! `TaskbandHWND` özelliğindeki pencereye söyler; o da buradadır.

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicIsize, AtomicUsize, Ordering};
use std::thread;

use slint::{Rgba8Pixel, SharedPixelBuffer};
use windows::Win32::Foundation::*;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

use crate::icon;

pub const CLASS: PCWSTR = w!("Shell_TrayWnd");
const SIGNATURE: u32 = 0x3475_3423;
const NOTIFY: usize = 1;
const PLACE: usize = 3;
/// `NIN_SELECT`: yeni sürüm simgelerde seçme.
const SELECT: u32 = WM_USER;
const RAISE: u32 = WM_APP + 1;

/// Uygulamaların `ITaskbarList` ile söylediklerinin geldiği pencerenin adı.
const BAND: PCWSTR = w!("TaskbandHWND");
const BAND_CLASS: PCWSTR = w!("mWTBand");
/// Belgelenmemiş ama Windows 7'den beri aynı: oran 0 ile `FULL` arası, durum `TBPFLAG`.
const PROGRESS_VALUE: u32 = WM_USER + 64;
const PROGRESS_STATE: u32 = WM_USER + 65;
const FULL: f32 = 0xFFFE as f32;
/// Pencere numarası ve sayı taşıyan, Windows'un çubuğuna olduğu gibi iletilebilenler.
const PLAIN: [u32; 8] = [50, 60, 64, 65, 67, 68, 71, 72];
/// Bizim sürecimiz için ayrılmış bellek taşıyanlar; bırakılmazsa birikir.
const SHARED: [u32; 5] = [76, 77, 80, 81, 85];

/// Açık pencerenin tutamağı, yoksa sıfır.
static HOST: AtomicIsize = AtomicIsize::new(0);
/// Pencere başka iş parçacığında açılırken `HOST`un değeri.
const STARTING: isize = -1;
/// Uygulamalara simgelerini yeniden bildirmelerini kaç kez söyledik?
static CALLS: AtomicUsize = AtomicUsize::new(0);

/// Simgenin görüntüsü.
#[derive(Clone)]
pub struct Picture(pub SharedPixelBuffer<Rgba8Pixel>);

impl PartialEq for Picture {
    fn eq(&self, other: &Self) -> bool {
        self.0.as_bytes() == other.0.as_bytes()
    }
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Picture")
    }
}

/// Uygulamanın bildirdiği bir simge.
#[derive(Clone, Debug, PartialEq)]
pub struct Live {
    owner: isize,
    id: u32,
    guid: [u8; 16],
    callback: u32,
    version: u32,
    pub hidden: bool,
    pub name: String,
    pub path: String,
    pub pixels: Option<Picture>,
}

impl Live {
    fn same(&self, note: &Note) -> bool {
        if note.flags & NIF_GUID.0 != 0 {
            return self.guid == note.guid;
        }
        self.owner == note.owner && self.id == note.id
    }

    pub fn alive(&self) -> bool {
        unsafe { IsWindow(Some(HWND(self.owner as *mut _))) }.as_bool()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    Left,
    Double,
    Right,
}

/// Mesajdaki `NOTIFYICONDATA`, 32 bitlik tutamaklarla.
struct Note {
    message: u32,
    owner: isize,
    id: u32,
    flags: u32,
    callback: u32,
    icon: u32,
    tip: String,
    state: u32,
    state_mask: u32,
    version: u32,
    guid: [u8; 16],
}

impl Note {
    fn parse(bytes: &[u8]) -> Option<Self> {
        let word = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
        if word(0)? != SIGNATURE {
            return None;
        }
        // İlk 8 bayt imza ve komut, gerisi yapının kendisi. Eski uygulamalar kısa gönderebilir.
        let at = |offset: usize| word(8 + offset);
        let tip: Vec<u16> = bytes.get(32..288)?.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).take_while(|c| *c != 0).collect();
        Some(Self {
            message: word(4)?,
            owner: at(4)? as i32 as isize,
            id: at(8)?,
            flags: at(12)?,
            callback: at(16)?,
            icon: at(20)?,
            tip: String::from_utf16_lossy(&tip),
            state: at(280).unwrap_or(0),
            state_mask: at(284).unwrap_or(0),
            version: at(800).unwrap_or(0),
            guid: bytes.get(944..960).and_then(|b| b.try_into().ok()).unwrap_or_default(),
        })
    }
}

type Changed = Box<dyn Fn(Vec<Live>)>;

/// Uygulamanın pencere simgesinde gösterilmesini istediği ilerleme.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Progress {
    /// 0 ile 1 arası.
    Value(f32),
    /// `TBPFLAG`: 0 yok, 1 belirsiz, 2 sürüyor, 4 hata, 8 duraklatıldı.
    State(u32),
}

type Moved = Box<dyn Fn(isize, Progress)>;

thread_local! {
    static ICONS: RefCell<Vec<Live>> = const { RefCell::new(Vec::new()) };
    static CHANGED: RefCell<Option<Changed>> = const { RefCell::new(None) };
    static MOVED: RefCell<Option<Moved>> = const { RefCell::new(None) };
    static LAST: Cell<Option<(isize, Progress)>> = const { Cell::new(None) };
    static REAL: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
}

/// Windows'un kendi görev çubuğu, bizimki değil.
pub fn real() -> Option<HWND> {
    let mut last = None;
    loop {
        let hwnd = unsafe { FindWindowExW(None, last, CLASS, PCWSTR::null()) }.ok().filter(|h| !h.is_invalid())?;
        if hwnd.0 as isize != HOST.load(Ordering::Relaxed) && crate::apps::process_of(hwnd) != std::process::id() {
            return Some(hwnd);
        }
        last = Some(hwnd);
    }
}

/// İkisi de arka plandaki iş parçacığında, her değişiklikte çağrılır.
/// `moved`: bir pencerenin ilerlemesi.
pub fn start(area: RECT, changed: impl Fn(Vec<Live>) + Send + 'static, moved: impl Fn(isize, Progress) + Send + 'static) {
    // Explorer kendi görev çubuğunu kurmadan aynı adlı bir pencere açmak onu şaşırtabilir.
    if HOST.load(Ordering::Relaxed) != 0 || real().is_none() {
        return;
    }
    HOST.store(STARTING, Ordering::Relaxed);
    thread::spawn(move || {
        CHANGED.set(Some(Box::new(changed)));
        MOVED.set(Some(Box::new(moved)));
        if let Err(e) = run(area) {
            claim(0);
            crate::log(&format!("tepsi dinlenemiyor: {e}"));
        }
    });
}

/// Açılmakta olan pencerenin yerini alır; bu arada vazgeçildiyse olmaz.
fn claim(host: isize) -> bool {
    HOST.compare_exchange(STARTING, host, Ordering::Relaxed, Ordering::Relaxed).is_ok()
}

/// Eski pencere kapanırken yenisi açılabilir.
pub fn stop() {
    post(WM_CLOSE);
    HOST.store(0, Ordering::Relaxed);
}

/// Uygulamalar en üstteki `Shell_TrayWnd`'yi bulur; Windows'unki öne geçmiş olabilir.
pub fn raise() {
    post(RAISE);
}

fn post(message: u32) {
    let host = HOST.load(Ordering::Relaxed);
    if host > 0 {
        let _ = unsafe { PostMessageW(Some(HWND(host as *mut _)), message, WPARAM(0), LPARAM(0)) };
    }
}

/// `TaskbarCreated` duyurusu bizden mi çıktı? Bizimki her bara bir kez gelir,
/// sonraki Explorer'ındır. `seen`: barın gördüğü son duyurumuz.
pub fn called(seen: &Cell<usize>) -> bool {
    let calls = calls();
    seen.replace(calls) != calls
}

pub fn calls() -> usize {
    CALLS.load(Ordering::Relaxed)
}

fn run(area: RECT) -> windows::core::Result<()> {
    unsafe {
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let class = WNDCLASSW { lpfnWndProc: Some(receive), hInstance: instance, lpszClassName: CLASS, ..Default::default() };
        // İkinci açılışta sınıf zaten kayıtlıdır.
        RegisterClassW(&class);
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            CLASS,
            PCWSTR::null(),
            WS_POPUP,
            area.left,
            area.top,
            area.right - area.left,
            area.bottom - area.top,
            None,
            None,
            Some(instance),
            None,
        )?;
        if let Err(e) = open_band(hwnd, instance) {
            crate::log(&format!("ilerleme bilgisi alınamıyor: {e}"));
        }
        if !claim(hwnd.0 as isize) {
            return DestroyWindow(hwnd);
        }
        for message in [WM_COPYDATA, WM_COMMAND] {
            // Yönetici olmayan bir bar da her uygulamadan haber alabilsin.
            let _ = ChangeWindowMessageFilterEx(hwnd, message, MSGFLT_ALLOW, None);
        }
        lift(hwnd);
        CALLS.fetch_add(1, Ordering::Relaxed);
        let _ = SendNotifyMessageW(HWND_BROADCAST, RegisterWindowMessageW(w!("TaskbarCreated")), WPARAM(0), LPARAM(0));
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}

/// Tepsi penceresiyle birlikte kapanır; özelliği Windows'unkine dokunmaz.
fn open_band(host: HWND, instance: HINSTANCE) -> windows::core::Result<()> {
    unsafe {
        let class = WNDCLASSW { lpfnWndProc: Some(listen), hInstance: instance, lpszClassName: BAND_CLASS, ..Default::default() };
        RegisterClassW(&class);
        let band = CreateWindowExW(WS_EX_NOACTIVATE, BAND_CLASS, PCWSTR::null(), WS_CHILD, 0, 0, 1, 1, Some(host), None, Some(instance), None)?;
        // Yönetici olarak çalışan bir bar da her uygulamadan haber alabilsin.
        for number in PLAIN.into_iter().chain(SHARED) {
            let _ = ChangeWindowMessageFilterEx(band, WM_USER + number, MSGFLT_ALLOW, None);
        }
        SetPropW(host, BAND, Some(HANDLE(band.0)))
    }
}

unsafe extern "system" fn listen(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // Sekme ekleyip kaldırma, kabuğun kendi haberi olarak gelir.
    let shell = msg == unsafe { RegisterWindowMessageW(w!("SHELLHOOK")) };
    let Some(number) = msg.checked_sub(WM_USER).filter(|n| *n < 0x400 || shell) else {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    };
    let owner = wparam.0 as isize;
    match msg {
        PROGRESS_VALUE => report(owner, Progress::Value(((lparam.0 as f32 / FULL).clamp(0.0, 1.0) * 100.0).round() / 100.0)),
        PROGRESS_STATE => report(owner, Progress::State(lparam.0 as u32)),
        _ if SHARED.contains(&number) && lparam.0 != 0 => unsafe {
            let _ = SHFreeShared(HANDLE(lparam.0 as *mut _), GetCurrentProcessId());
        },
        _ => {}
    }
    // mWT kapanınca Windows'un çubuğu kaldığı yerden sürdürsün.
    if (shell || PLAIN.contains(&number))
        && let Some(tray) = windows_own()
    {
        let band = HWND(unsafe { GetPropW(tray, BAND) }.0);
        if !band.is_invalid() {
            let _ = unsafe { SendNotifyMessageW(band, msg, wparam, lparam) };
        }
    }
    LRESULT(0)
}

/// Yüzdesi değişmeyen haber arayüzü uyandırmaz.
fn report(owner: isize, progress: Progress) {
    if LAST.replace(Some((owner, progress))) != Some((owner, progress)) {
        MOVED.with_borrow(|to| {
            if let Some(to) = to {
                to(owner, progress);
            }
        });
    }
}

fn lift(hwnd: HWND) {
    let _ = unsafe { SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
}

unsafe extern "system" fn receive(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_COPYDATA if lparam.0 != 0 => {
            let data = unsafe { &*(lparam.0 as *const COPYDATASTRUCT) };
            let bytes = if data.lpData.is_null() {
                &[]
            } else {
                unsafe { std::slice::from_raw_parts(data.lpData.cast::<u8>(), data.cbData as usize) }
            };
            if data.dwData == PLACE
                && let Some(answer) = place(bytes)
            {
                return answer;
            }
            let answer = forward(msg, wparam, lparam);
            if data.dwData == NOTIFY
                && let Some(note) = Note::parse(bytes)
            {
                // Windows bu simgeyi zaten tanıyorsa eklemeye "hayır" der, uygulama vazgeçmesin.
                let added = note.message == NIM_ADD.0;
                let known = apply(note);
                return LRESULT(if added && known { 1 } else { answer.0 });
            }
            answer
        }
        RAISE => {
            lift(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = HOST.compare_exchange(hwnd.0 as isize, 0, Ordering::Relaxed, Ordering::Relaxed);
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        // Başkalarının görev çubuğuna verdiği komutlar.
        WM_COMMAND | WM_USER..=0x7FFF => forward(msg, wparam, lparam),
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// `real`, bir kez aranır; Explorer yeniden başlayınca tazelenir.
fn windows_own() -> Option<HWND> {
    let known = REAL.get();
    if unsafe { IsWindow(Some(known)) }.as_bool() {
        return Some(known);
    }
    let found = real()?;
    REAL.set(found);
    Some(found)
}

fn forward(msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let Some(to) = windows_own() else { return LRESULT(0) };
    let mut answer = 0usize;
    unsafe { SendMessageTimeoutW(to, msg, wparam, lparam, SMTO_ABORTIFHUNG, 3000, Some(&mut answer)) };
    LRESULT(answer as isize)
}

/// Simgenin ekrandaki yeri sorulunca farenin olduğu nokta söylenir; uygulama
/// penceresini oranın yanına açar.
fn place(bytes: &[u8]) -> Option<LRESULT> {
    let word = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    let (what, owner, id) = (word(4)?, word(16)? as i32 as isize, word(20)?);
    let guid: [u8; 16] = bytes.get(24..40)?.try_into().ok()?;
    let known = ICONS.with_borrow(|icons| {
        icons.iter().any(|i| if guid != [0; 16] { i.guid == guid } else { i.owner == owner && i.id == id })
    });
    if !known {
        return None;
    }
    let mut at = POINT::default();
    let _ = unsafe { GetCursorPos(&mut at) };
    match what {
        1 => Some(LRESULT(pack(at.x - 8, at.y - 8))),
        2 => Some(LRESULT(pack(16, 16))),
        _ => None,
    }
}

fn pack(low: i32, high: i32) -> isize {
    ((high as u16 as u32) << 16 | low as u16 as u32) as i32 as isize
}

/// Simge listemizde kaldıysa `true`.
fn apply(note: Note) -> bool {
    let changed = ICONS.with_borrow_mut(|icons| update(icons, note));
    if changed.0 {
        let list = ICONS.with_borrow(Clone::clone);
        CHANGED.with_borrow(|to| {
            if let Some(to) = to {
                to(list);
            }
        });
    }
    changed.1
}

/// Değişti mi, listede mi?
fn update(icons: &mut Vec<Live>, note: Note) -> (bool, bool) {
    let count = icons.len();
    icons.retain(Live::alive);
    let gone = icons.len() != count;
    let at = icons.iter().position(|i| i.same(&note));
    let has = |flag: NOTIFY_ICON_DATA_FLAGS| note.flags & flag.0 != 0;
    let row = match (NOTIFY_ICON_MESSAGE(note.message), at) {
        (NIM_DELETE, Some(at)) => {
            icons.remove(at);
            return (true, false);
        }
        (NIM_ADD | NIM_MODIFY | NIM_SETVERSION, Some(at)) => at,
        // Değişiklik haberi yeterince bilgi taşıyorsa eklenmiş sayılır.
        (NIM_ADD, None) => icons.len(),
        (NIM_MODIFY, None) if has(NIF_ICON) && has(NIF_MESSAGE) => icons.len(),
        _ => return (gone, at.is_some()),
    };
    if row == icons.len() {
        icons.push(Live {
            owner: note.owner,
            id: note.id,
            guid: if has(NIF_GUID) { note.guid } else { [0; 16] },
            callback: 0,
            version: 0,
            hidden: false,
            name: String::new(),
            path: icon::exe_path(HWND(note.owner as *mut _)).unwrap_or_default(),
            pixels: None,
        });
    }
    let live = &mut icons[row];
    let before = live.clone();
    if note.message == NIM_SETVERSION.0 {
        live.version = note.version;
        return (gone || *live != before, true);
    }
    live.owner = note.owner;
    if has(NIF_MESSAGE) {
        live.callback = note.callback;
    }
    if has(NIF_TIP) {
        live.name = note.tip;
    }
    if has(NIF_STATE) && note.state_mask & NIS_HIDDEN.0 != 0 {
        live.hidden = note.state & NIS_HIDDEN.0 != 0;
    }
    if has(NIF_ICON) {
        live.pixels = icon::pixels_of(HICON(note.icon as i32 as isize as *mut _)).map(icon::rim).map(Picture);
    }
    (gone || *live != before, true)
}

/// Tıklamayı simgenin sahibine, Windows'un göndereceği biçimde iletir.
pub fn click(icon: &Live, click: Click) {
    let owner = HWND(icon.owner as *mut _);
    let mut at = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut at);
        // Tıklama bize geldi; menüsünü öne getirme hakkını uygulamaya verelim.
        let _ = AllowSetForegroundWindow(crate::apps::process_of(owner));
    }
    for event in events(click, icon.version) {
        let (wparam, lparam) = if icon.version >= 4 {
            (pack(at.x, at.y) as usize, pack(event as i32, icon.id as i32))
        } else {
            (icon.id as usize, event as isize)
        };
        let _ = unsafe { SendNotifyMessageW(owner, icon.callback, WPARAM(wparam), LPARAM(lparam)) };
    }
}

fn events(click: Click, version: u32) -> Vec<u32> {
    let mut events = match click {
        Click::Left => vec![WM_LBUTTONDOWN, WM_LBUTTONUP],
        Click::Double => vec![WM_LBUTTONDBLCLK, WM_LBUTTONUP],
        Click::Right => vec![WM_RBUTTONDOWN, WM_RBUTTONUP],
    };
    if version >= 3 {
        match click {
            Click::Left => events.push(SELECT),
            Click::Right => events.push(WM_CONTEXTMENU),
            Click::Double => {}
        }
    }
    events
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(command: NOTIFY_ICON_MESSAGE, owner: u32, flags: u32, tip: &str) -> Vec<u8> {
        let mut bytes = vec![0u8; 8 + 956];
        let mut put = |at: usize, value: u32| bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
        put(0, SIGNATURE);
        put(4, command.0);
        put(8, 956);
        put(12, owner);
        put(16, 7);
        put(20, flags);
        put(24, 0x401);
        put(808, 4);
        for (i, c) in tip.encode_utf16().enumerate() {
            bytes[32 + i * 2..34 + i * 2].copy_from_slice(&c.to_le_bytes());
        }
        bytes
    }

    #[test]
    fn icons_are_added_changed_and_removed() {
        // Yaşayan bir pencere gerekir.
        let owner = unsafe { GetDesktopWindow() }.0 as usize as u32;
        let mut icons = Vec::new();
        let send = |icons: &mut Vec<Live>, command, flags, tip: &str| update(icons, Note::parse(&message(command, owner, flags, tip)).unwrap());
        let all = NIF_MESSAGE.0 | NIF_TIP.0;
        assert_eq!(send(&mut icons, NIM_ADD, all, "Müzik"), (true, true));
        assert_eq!((icons[0].name.as_str(), icons[0].callback, icons[0].id), ("Müzik", 0x401, 7));
        assert_eq!(send(&mut icons, NIM_MODIFY, all, "Müzik"), (false, true));
        assert_eq!(send(&mut icons, NIM_SETVERSION, 0, ""), (true, true));
        assert_eq!(icons[0].version, 4);
        assert_eq!(send(&mut icons, NIM_DELETE, 0, ""), (true, false));
        assert!(icons.is_empty());
    }

    #[test]
    fn strangers_and_short_messages_are_ignored() {
        assert!(Note::parse(&[0; 1000]).is_none());
        assert!(Note::parse(&SIGNATURE.to_le_bytes()).is_none());
    }

    #[test]
    fn newer_icons_also_get_the_menu_event() {
        assert_eq!(events(Click::Right, 0), [WM_RBUTTONDOWN, WM_RBUTTONUP]);
        assert_eq!(events(Click::Right, 4), [WM_RBUTTONDOWN, WM_RBUTTONUP, WM_CONTEXTMENU]);
        assert_eq!(pack(-5, 10) as u32, 0x000A_FFFB);
    }
}
