//! Slint penceresini Windows'un "appbar" düzenine bağlar: ekranda yer ayırır,
//! hep üstte tutar, ekran değişimlerini ve tam ekran uygulamaları izler.
//! Her şey pencereye gelen mesajlarla yürür, yoklama yoktur.

use std::cell::Cell;
use std::time::Duration;

use slint::{Timer, TimerMode};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};

use windows::Win32::System::DataExchange::{AddClipboardFormatListener, RemoveClipboardFormatListener};
use windows::Win32::System::Power::{POWERBROADCAST_SETTING, RegisterPowerSettingNotification};
use windows::Win32::System::RemoteDesktop::{NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification};
use windows::Win32::System::SystemServices::*;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{GUID, PCWSTR, w};

use crate::config::{Config, Edge};
use crate::geometry::{self, Rect};
use crate::monitors::{self, Monitor, from_win};

const CALLBACK: u32 = WM_APP + 1;
/// Ayrılan yere bakmadan önce Windows'a ve öteki pencerelere tanınan süre.
const SPACE_WAIT: Duration = Duration::from_millis(1500);
const SPACE_TRIES: u32 = 3;

pub enum Event {
    /// Bara sağ tıklandı.
    Menu,
    /// Explorer yeniden başladı.
    ShellRestarted,
    /// Oturum kapanıyor, süreç birazdan sonlandırılacak.
    SessionEnding,
    /// Saat değişti veya bilgisayar uykudan uyandı ya da pil durumu değişti.
    TimeOrPower,
    /// Duvar kağıdı veya koyu mod değişmiş olabilir.
    Appearance,
    /// Barın yeri veya görünürlüğü değişti.
    Moved,
    /// Fare barın üstüne geldi veya ayrıldı.
    Pointer,
    /// Panoya yeni bir şey kopyalandı.
    Copied,
    /// Ekran kapandı, kilitlendi veya geri geldi.
    Sleep,
    /// Bir ekran takıldı, çıkarıldı ya da ayarı değişti.
    Screens,
    /// Sol tuşa barın üstünde basıldı.
    Pressed,
    /// Basılan sol tuş bırakıldı, tıklamanın işi bitti.
    Released,
}

pub struct AppBar {
    hwnd: HWND,
    /// Durduğu ekranın adı; boşsa birincil ekran.
    screen: Option<String>,
    config: Cell<Config>,
    /// Pencerenin durması gereken yer. Başka kim taşımak isterse istesin bu geçerli.
    rect: Cell<Option<Rect>>,
    /// Kabuk (Explorer) yeniden başlayınca yayınlanan mesaj.
    taskbar_created: u32,
    /// Tepsi için kendi yaptığımız duyurulardan sonuncusu.
    calls: Cell<usize>,
    /// Pencere açıldı, kapandı, adı değişti.
    shell_hook: u32,
    on_event: Box<dyn Fn(Event)>,
    /// Farenin üstünde durduğu pencere düğmesinin sırası. Sağ tık menüsü buna göre açılır.
    /// Camlı stillerde arkasına konan görüntünün hazırlandığı hal.
    pub slab: Cell<Option<crate::glass::Slab>>,
    pub hovered: Cell<Option<usize>>,
    /// En son üstünde durulan simgenin ortası, bara göre mantıksal piksel.
    pub hover_center: Cell<f32>,
    /// `hover_center`daki simgenin sırası; fare ayrılınca da durur.
    pub hover_row: Cell<usize>,
    pub editing: Cell<bool>,
    /// Ekranı kaplayan pencere varken çekilmesi.
    pub hiding: crate::tuck::Hiding,
    /// Windows'a göre öndeki pencere ekranı kaplıyor.
    covered: Cell<bool>,
    fullscreen: Cell<bool>,
    /// Windows'un görev çubuğu kısa süre gösterilirken bar çekilir.
    aside: Cell<bool>,
    /// Ekranı kaplayan pencere için kenara çekiliyor ya da çekildi.
    tucked: Cell<bool>,
    /// Çekilmesi bitti, artık görünmüyor.
    gone: Cell<bool>,
    /// Kayarken durması gereken yere uzaklığı, ekranın kenarına doğru.
    slide: Cell<i32>,
    pointer: Cell<bool>,
    /// Gizli masaüstündeki deneme kopyasında gerçek fare yok; yeri son mesajdan bilinir.
    test_at: Cell<Option<(i32, i32)>>,
    locked: Cell<bool>,
    screen_off: Cell<bool>,
    /// Pano dinleniyor.
    copies: Cell<bool>,
    /// Windows'a kayıtlı, yer ayırabilir.
    registered: Cell<bool>,
    space_check: Timer,
    space_tries: Cell<u32>,
}

impl AppBar {
    /// Pencere program boyunca yaşadığı için bar da bilerek sızdırılır.
    pub fn attach(hwnd: HWND, config: Config, on_event: Box<dyn Fn(Event)>) -> &'static Self {
        let bar = Self::place(hwnd, None, config, on_event);
        bar.listen();
        bar
    }

    /// Birincil olmayan bir ekrana. Bütün bilgisayarı ilgilendiren haberleri
    /// asıl bar dinler.
    pub fn attach_beside(hwnd: HWND, config: Config, screen: &str, on_event: Box<dyn Fn(Event)>) -> &'static Self {
        Self::place(hwnd, Some(screen.to_owned()), config, on_event)
    }

    fn place(hwnd: HWND, screen: Option<String>, config: Config, on_event: Box<dyn Fn(Event)>) -> &'static Self {
        let bar: &'static Self = Box::leak(Box::new(Self {
            hwnd,
            screen,
            config: Cell::new(config),
            rect: Cell::new(None),
            taskbar_created: unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) },
            calls: Cell::new(crate::trayhost::calls()),
            shell_hook: unsafe { RegisterWindowMessageW(w!("SHELLHOOK")) },
            on_event,
            slab: Cell::default(),
            hovered: Cell::new(None),
            hover_center: Cell::default(),
            hover_row: Cell::default(),
            editing: Cell::new(false),
            hiding: Default::default(),
            covered: Cell::new(false),
            fullscreen: Cell::new(false),
            aside: Cell::new(false),
            tucked: Cell::new(false),
            gone: Cell::new(false),
            slide: Cell::new(0),
            pointer: Cell::new(false),
            test_at: Cell::default(),
            locked: Cell::new(false),
            screen_off: Cell::new(false),
            copies: Cell::new(false),
            registered: Cell::new(false),
            space_check: Timer::default(),
            space_tries: Cell::new(0),
        }));
        unsafe {
            if !SetWindowSubclass(hwnd, Some(subclass), 1, bar as *const Self as usize).as_bool() {
                crate::log("pencere mesajları bağlanamadı");
            }
            // WM_STYLECHANGING bizim bitleri eklediği için aynı değeri yazmak yeterli.
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, GetWindowLongPtrW(hwnd, GWL_EXSTYLE));
            crate::popup::no_backdrop(hwnd);
        }
        bar.register();
        bar
    }

    fn listen(&self) {
        let hwnd = self.hwnd;
        if !unsafe { RegisterShellHookWindow(hwnd) }.as_bool() {
            crate::log("açılan pencereler izlenemiyor");
        }
        for setting in [&GUID_BATTERY_PERCENTAGE_REMAINING, &GUID_ACDC_POWER_SOURCE, &GUID_CONSOLE_DISPLAY_STATE, &crate::screen::SAVER_STATUS] {
            // Tutamak saklanmaz, süreç bitince Windows bırakır.
            if let Err(e) = unsafe { RegisterPowerSettingNotification(HANDLE(hwnd.0), setting, DEVICE_NOTIFY_WINDOW_HANDLE) } {
                crate::log(&format!("pil ve ekran olayları izlenemiyor: {e}"));
            }
        }
        if let Err(e) = unsafe { WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) } {
            crate::log(&format!("kilit ekranı izlenemiyor: {e}"));
        }
    }

    pub fn monitor(&self) -> Option<Monitor> {
        let Some(name) = &self.screen else { return monitors::primary() };
        // Çıkarılan ekranın barı birazdan kapanır.
        let name = name.trim_end_matches(crate::twins::PRETEND);
        monitors::all().into_iter().find(|m| m.name == name)
    }

    pub fn apply(&'static self, config: Config) {
        if config.edge != self.config().edge {
            // Çekilmişse kayma payı eski kenara göredir.
            self.slide.set(0);
        }
        self.config.set(config);
        self.reposition();
    }

    pub fn config(&self) -> Config {
        self.config.get()
    }

    /// Ayrılan yeri Windows'a geri verir.
    pub fn remove(&self) {
        self.registered.set(false);
        self.space_check.stop();
        unsafe { SHAppBarMessage(ABM_REMOVE, &mut self.data()) };
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub fn rect(&self) -> Rect {
        self.rect.get().unwrap_or_default()
    }

    pub fn is_fullscreen(&self) -> bool {
        self.fullscreen.get()
    }

    pub fn is_hidden(&self) -> bool {
        self.fullscreen.get() || self.aside.get() || self.gone.get()
    }

    pub fn is_tucked(&self) -> bool {
        self.tucked.get()
    }

    pub fn set_tucked(&self, on: bool) {
        self.tucked.set(on);
    }

    pub fn set_gone(&self, on: bool) {
        self.gone.set(on);
    }

    /// Barı yerinden `by` piksel kaydırır; ayrılan yer değişmez.
    pub fn slide(&self, by: i32) {
        self.slide.set(by);
        // Yeri WM_WINDOWPOSCHANGING yazar.
        self.set_pos(None, to_win(self.rect()), SWP_NOACTIVATE | SWP_NOZORDER);
    }

    /// Barı şu an kimse göremez.
    pub fn is_asleep(&self) -> bool {
        self.is_hidden() || self.locked.get() || self.screen_off.get()
    }

    /// Ekran kilitli ya da kapalı: başında kimse yok.
    pub fn is_away(&self) -> bool {
        self.locked.get() || self.screen_off.get()
    }

    /// Fare barın üstünde mi?
    pub fn has_pointer(&self) -> bool {
        self.pointer.get()
    }

    /// Panodaki değişiklikler yalnızca onu gösteren widget varken dinlenir.
    pub fn watch_clipboard(&self, on: bool) {
        if self.copies.replace(on) == on {
            return;
        }
        let result = unsafe { if on { AddClipboardFormatListener(self.hwnd) } else { RemoveClipboardFormatListener(self.hwnd) } };
        if let Err(e) = result {
            crate::log(&format!("pano dinlenemiyor: {e}"));
        }
    }

    fn set_pointer(&self, on: bool) {
        if self.pointer.replace(on) != on {
            (self.on_event)(Event::Pointer);
        }
    }

    /// Farenin barın sol üst köşesine göre yeri, fiziksel piksel.
    pub fn cursor(&self) -> Option<(i32, i32)> {
        if crate::autostart::testing() {
            return self.test_at.get();
        }
        let mut at = POINT::default();
        unsafe { GetCursorPos(&mut at) }.ok()?;
        let rect = self.rect();
        Some((at.x - rect.left, at.y - rect.top))
    }

    /// Farenin bar boyunca yeri, fiziksel piksel.
    pub fn along(&self) -> Option<i32> {
        self.cursor().map(|at| self.axis(at))
    }

    /// Bir noktanın bar boyunca olan yanı.
    fn axis(&self, (x, y): (i32, i32)) -> i32 {
        if self.config().edge.is_upright() { y } else { x }
    }

    /// Ekrandaki bir noktanın bar boyunca yeri.
    pub fn along_at(&self, x: i32, y: i32) -> i32 {
        let rect = self.rect();
        self.axis((x - rect.left, y - rect.top))
    }

    /// Barın boyu: yatayken eni, dikken yüksekliği.
    pub fn length(&self) -> i32 {
        let rect = self.rect();
        if self.config().edge.is_upright() { rect.bottom - rect.top } else { rect.right - rect.left }
    }

    fn data(&self) -> APPBARDATA {
        APPBARDATA {
            cbSize: size_of::<APPBARDATA>() as u32,
            hWnd: self.hwnd,
            uCallbackMessage: CALLBACK,
            ..Default::default()
        }
    }

    fn register(&'static self) {
        // Oturum açılırken Explorer henüz hazır olmayabilir; hazır olunca yeniden gelinir.
        if unsafe { SHAppBarMessage(ABM_NEW, &mut self.data()) } == 0 && crate::trayhost::real().is_some() {
            crate::log("bar Windows'a kaydedilemedi");
        }
        self.registered.set(true);
        self.reposition();
    }

    /// Windows'un ayırdığı yer barın durduğu yer mi? Kayıt eski kenarda kalırsa
    /// orada boşluk oluşur, büyütülmüş pencerenin altı da barın arkasında kalır.
    fn check_space(&'static self) {
        let Some(place) = self.rect.get().filter(|_| self.registered.get()) else { return };
        let Some(screen) = self.monitor() else { return };
        let own = !self.config.get().hide_for_maximized;
        // Açılışta Windows'un çubuğu henüz gizlenmemişken yer alınırsa bar onun
        // üstünde asılı kalır; altında boşluk olur.
        // Bar yerindeyken bile Windows'un çubuğu yerini tutmayı sürdürebiliyor;
        // o zaman büyütülmüş pencereyle bar arasında boşluk kalır.
        let Config { edge, hide_windows_taskbar, .. } = self.config.get();
        let hangs = hide_windows_taskbar && (!place.touches(screen.area, edge) || own && place.gap(screen.work, edge));
        if !hangs && (!own || !place.overlaps(screen.work)) {
            return self.space_tries.set(0);
        }
        // Tam ekran bir uygulama öndeyken Explorer yer hesabını tazelemiyor;
        // o kapanınca yeniden bakılır.
        if self.fullscreen.get() {
            return;
        }
        let tries = self.space_tries.get();
        if tries == SPACE_TRIES {
            return;
        }
        self.space_tries.set(tries + 1);
        crate::log(&format!("barın yeri yanlış, yeniden isteniyor ({}): bar {place:?}, boş alan {:?}", tries + 1, screen.work));
        if hangs {
            crate::taskbar::free_space(|| self.reposition());
        } else if tries == 0 {
            self.reposition();
        } else {
            self.remove();
            self.register();
        }
    }

    /// Ardı ardına gelen haberlerde tek kez, ortalık durulunca bakılır.
    fn check_space_soon(&'static self) {
        self.space_check.start(TimerMode::SingleShot, SPACE_WAIT, || self.check_space());
    }

    fn reposition(&'static self) {
        let Some(Monitor { area: screen, dpi, .. }) = self.monitor() else { return };
        let config = self.config.get();
        let Config { edge, hide_for_maximized, .. } = config;
        let height = geometry::scale(config.thickness(), dpi);

        let mut data = self.data();
        data.uEdge = match edge {
            Edge::Top => ABE_TOP,
            Edge::Bottom => ABE_BOTTOM,
            Edge::Left => ABE_LEFT,
            Edge::Right => ABE_RIGHT,
        };
        data.rc = to_win(geometry::strip(screen, edge, height));
        unsafe {
            // Windows, dolu yerlerden (kendi görev çubuğu gibi) kaçınan alanı döndürür.
            SHAppBarMessage(ABM_QUERYPOS, &mut data);
            data.rc = to_win(geometry::strip(from_win(data.rc), edge, height));
        }
        // Çekilen bar yer ayırmaz: büyüyen pencere bütün ekranı kaplar. Kaydı
        // yine de durur, tam ekran haberleri onunla gelir.
        let kept = if hide_for_maximized { 0 } else { height };
        let mut asked = APPBARDATA { rc: to_win(geometry::strip(from_win(data.rc), edge, kept)), ..data };
        unsafe { SHAppBarMessage(ABM_SETPOS, &mut asked) };
        if !hide_for_maximized {
            data.rc = asked.rc;
        }
        let place = Some(from_win(data.rc));
        let moved = self.rect.replace(place) != place;
        let rc = data.rc;
        self.set_pos(Some(HWND_TOPMOST), rc, SWP_NOACTIVATE);
        self.check_space_soon();
        // Windows tema değişince de haber verir; yer aynıysa açık panel kapanmasın.
        if moved {
            (self.on_event)(Event::Moved);
        }
    }

    fn set_pos(&self, after: Option<HWND>, rc: RECT, flags: SET_WINDOW_POS_FLAGS) {
        let result = unsafe {
            SetWindowPos(self.hwnd, after, rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top, flags)
        };
        if let Err(e) = result {
            crate::log(&format!("bar yerleştirilemedi: {e}"));
        }
    }

    pub fn step_aside(&self, aside: bool) {
        if self.aside.replace(aside) != aside {
            (self.on_event)(Event::Moved);
        }
    }

    /// Tam ekran uygulama varken gizlenir. Alta gönderilmez, çünkü Windows arka
    /// plandaki bir sürecin "hep üstte" özelliğini geri almasına izin vermeyebiliyor.
    /// Windows, görev çubuğu gizliyken masaüstünü de tam ekran uygulama sayar;
    /// Win+D'ye basınca ya da masaüstünün menüsü açılınca bar kaybolmasın diye
    /// ekranı gerçekten kaplayan bir pencere de aranır. Öndeki pencere değişince
    /// de çağrılır.
    pub fn update_fullscreen(&self) {
        // Yer ayrılmayınca büyütülmüş pencere de ekranı kaplar; onu `tuck` yönetir.
        let counts = |hwnd| !(self.config.get().hide_for_maximized && crate::apps::is_maximized(hwnd));
        let app = || self.monitor().and_then(|m| crate::apps::covering(m.area));
        let fullscreen = self.covered.get() && !crate::apps::desktop_in_front() && app().is_some_and(counts);
        if fullscreen == self.fullscreen.replace(fullscreen) {
            return;
        }
        (self.on_event)(Event::Moved);
    }
}

unsafe extern "system" fn subclass(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    data: usize,
) -> LRESULT {
    // attach() içinde sızdırılan AppBar, program boyunca geçerli.
    let bar = unsafe { &*(data as *const AppBar) };
    let next = || unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };

    match msg {
        CALLBACK => {
            match wparam.0 as u32 {
                ABN_POSCHANGED => bar.reposition(),
                ABN_FULLSCREENAPP => {
                    bar.covered.set(lparam.0 != 0);
                    bar.update_fullscreen();
                    bar.check_space_soon();
                }
                _ => {}
            }
            LRESULT(0)
        }
        // winit stilleri baştan yazabiliyor; Alt+Tab'da görünmeme ve odağı
        // çalmama özelliklerini her seferinde koru.
        WM_STYLECHANGING if wparam.0 as i32 == GWL_EXSTYLE.0 => {
            let result = next();
            let style = unsafe { &mut *(lparam.0 as *mut STYLESTRUCT) };
            style.styleNew = (style.styleNew | (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED).0) & !WS_EX_APPWINDOW.0;
            result
        }
        // Çerçevemiz yok; Windows'un çizdiği başlık bir an görünebiliyordu.
        WM_NCPAINT => LRESULT(0),
        WM_WINDOWPOSCHANGING => {
            if let Some(rect) = bar.rect.get() {
                let pos = unsafe { &mut *(lparam.0 as *mut WINDOWPOS) };
                (pos.x, pos.y) = (rect.left, rect.top);
                *(if bar.config().edge.is_upright() { &mut pos.x } else { &mut pos.y }) += bar.slide.get();
                (pos.cx, pos.cy) = (rect.right - rect.left, rect.bottom - rect.top);
                // Gösterilirken veya taşınırken kullanıcının penceresinden odağı alma.
                pos.flags |= SWP_NOACTIVATE;
                // Tam ekran bir oyunun üstünde açılırsa oyun bitene kadar beklesin.
                if bar.fullscreen.get() {
                    pos.flags &= !SWP_SHOWWINDOW;
                }
            }
            next()
        }
        WM_WINDOWPOSCHANGED => {
            crate::popup::visibility_changed(hwnd, lparam);
            if bar.slide.get() == 0 {
                unsafe { SHAppBarMessage(ABM_WINDOWPOSCHANGED, &mut bar.data()) };
            }
            next()
        }
        WM_ACTIVATE => {
            unsafe { SHAppBarMessage(ABM_ACTIVATE, &mut bar.data()) };
            next()
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED => {
            let result = next();
            bar.reposition();
            // Yeni ekran veya çözünürlük kendi renkleriyle gelir.
            crate::screen::refresh_warm();
            (bar.on_event)(Event::Screens);
            result
        }
        WM_WTSSESSION_CHANGE if matches!(wparam.0 as u32, WTS_SESSION_LOCK | WTS_SESSION_UNLOCK) => {
            bar.locked.set(wparam.0 as u32 == WTS_SESSION_LOCK);
            (bar.on_event)(Event::Sleep);
            next()
        }
        WM_POWERBROADCAST if let Some(on) = screen_state(wparam, lparam) => {
            bar.screen_off.set(!on);
            (bar.on_event)(Event::Sleep);
            next()
        }
        WM_POWERBROADCAST if let Some(state) = power_state(wparam, lparam, &crate::screen::SAVER_STATUS) => {
            crate::screen::saver_changed(state);
            (bar.on_event)(Event::TimeOrPower);
            next()
        }
        WM_TIMECHANGE | WM_POWERBROADCAST => {
            (bar.on_event)(Event::TimeOrPower);
            next()
        }
        WM_SETTINGCHANGE => {
            let what = PCWSTR(lparam.0 as *const u16);
            let colors = !what.is_null() && unsafe { what.to_string() }.is_ok_and(|w| w == "ImmersiveColorSet");
            if colors || wparam.0 == SPI_SETDESKWALLPAPER.0 as usize {
                (bar.on_event)(Event::Appearance);
            }
            if wparam.0 == SPI_SETWORKAREA.0 as usize {
                bar.check_space_soon();
            }
            next()
        }
        WM_CLIPBOARDUPDATE => {
            (bar.on_event)(Event::Copied);
            next()
        }
        WM_MOUSEMOVE => {
            bar.set_pointer(true);
            if crate::autostart::testing() {
                bar.test_at.set(Some((lparam.0 as i16 as i32, (lparam.0 >> 16) as i16 as i32)));
            }
            if crate::with_app(|app| app.board.pointer_moved(wparam.0 as u32 & MK_LBUTTON.0 != 0)) == Some(true) {
                return LRESULT(0);
            }
            next()
        }
        WM_MOUSELEAVE => {
            bar.set_pointer(false);
            next()
        }
        // Klavye mWT'nin bir penceresindeyken Windows, tıklanan barı yine de öne
        // alıyor: menü kapanıyor, okun tıklaması da onu yeniden açıyordu.
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_LBUTTONDOWN => {
            (bar.on_event)(Event::Pressed);
            next()
        }
        WM_LBUTTONUP => {
            let result = next();
            crate::with_app(|app| app.board.release());
            (bar.on_event)(Event::Released);
            result
        }
        WM_RBUTTONUP => {
            let result = next();
            (bar.on_event)(Event::Menu);
            result
        }
        WM_ENDSESSION if wparam.0 != 0 => {
            (bar.on_event)(Event::SessionEnding);
            next()
        }
        WM_DESTROY => {
            bar.remove();
            next()
        }
        _ if msg == bar.shell_hook => {
            crate::apps::shell_event(wparam.0, HWND(lparam.0 as *mut _));
            LRESULT(0)
        }
        // Tepsi simgelerini toplamak için bu duyuruyu biz de yaparız.
        _ if msg == bar.taskbar_created && !crate::trayhost::called(&bar.calls) => {
            bar.register();
            (bar.on_event)(Event::ShellRestarted);
            next()
        }
        _ => next(),
    }
}

/// Ekranın açılıp kapandığı haberi mi, ve açık mı?
fn screen_state(wparam: WPARAM, lparam: LPARAM) -> Option<bool> {
    // 0 kapalı, 1 açık, 2 kısık.
    power_state(wparam, lparam, &GUID_CONSOLE_DISPLAY_STATE).map(|state| state != 0)
}

/// Bu güç ayarının haberiyse yeni değeri; dinlenenlerin değeri tek bayta sığar.
fn power_state(wparam: WPARAM, lparam: LPARAM, which: &GUID) -> Option<u32> {
    if wparam.0 as u32 != PBT_POWERSETTINGCHANGE || lparam.0 == 0 {
        return None;
    }
    // Windows'un verdiği yapı mesaj boyunca geçerli.
    let setting = unsafe { &*(lparam.0 as *const POWERBROADCAST_SETTING) };
    (setting.PowerSetting == *which && setting.DataLength > 0).then(|| setting.Data[0].into())
}

fn to_win(r: Rect) -> RECT {
    RECT { left: r.left, top: r.top, right: r.right, bottom: r.bottom }
}
