//! Pencere ekranı kaplayınca barın çekilmesi, fare ekranın kenarına
//! dokununca ya da bir uygulama dikkat isteyince geri gelmesi.
//!
//! Çekiliyken kenarda iki noktalık, gözle görülmeyen bir pencere durur; fare
//! ona değince Windows haber verir. Bar geri geldiğinde yalnızca görünür
//! kaldığı sürece ara sıra bakılır.

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use slint::{Timer, TimerMode};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{HMONITOR, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL, MonitorFromPoint, MonitorFromRect, MonitorFromWindow};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

use crate::appbar::AppBar;
use crate::config::Edge;
use crate::geometry::{self, Rect};
use crate::{App, apps, on_ui, with_app};

/// Fare bardan ayrılınca çekilmeden önceki bekleme.
const LINGER: Duration = Duration::from_millis(450);
/// Dikkat isteyen uygulama için barın görünür kaldığı süre.
const CALL: Duration = Duration::from_secs(4);
const FRAME: Duration = Duration::from_millis(15);
/// Kayarak gelip gitme bu kadar karede biter.
const STEPS: i32 = 6;
/// Kenardaki pencerenin kalınlığı, fiziksel piksel.
const THIN: i32 = 2;
const CLASS: PCWSTR = w!("mWTEdge");

/// Bütün barların ortak yanı: öndeki pencereyi dinleyen kanca.
#[derive(Default)]
pub struct Tuck {
    hook: RefCell<Option<Hook>>,
}

/// Tek bir barın çekilme hali; her bar kendi ekranındaki pencerelere bakar.
#[derive(Default)]
pub struct Hiding {
    /// Çekilmesi gerekirken geçici olarak gösteriliyor.
    out: Cell<bool>,
    until: Cell<Option<Instant>>,
    timer: Timer,
    slide: Timer,
    /// Kayma: 0 yerinde, `STEPS` tamamen dışarıda.
    step: Cell<i32>,
    sensor: Cell<Option<HWND>>,
}

/// Öndeki pencerenin büyümesi ve küçülmesi ayrıca haber verilmez; yalnızca o
/// pencerenin iş parçacığının hareketleri dinlenir.
struct Hook {
    handle: HWINEVENTHOOK,
    window: HWND,
    /// Kapladığı ekran; büyük pencere başka ekrana da taşınabilir.
    fills: Cell<Option<HMONITOR>>,
}

impl Drop for Hook {
    fn drop(&mut self) {
        let _ = unsafe { UnhookWinEvent(self.handle) };
    }
}

fn bars(app: &App) -> Vec<&'static AppBar> {
    let mut all = vec![app.bar];
    app.twins.each(|twin| all.push(twin.bar));
    all
}

impl Tuck {
    /// Pencereler, öndeki pencere, ekranlar ya da ayar değişti.
    pub fn sync(&self, app: &App) {
        let on = app.bar.config().hide_for_maximized;
        self.follow(on);
        let filled: Vec<HMONITOR> = if on { app.apps.windows_here().into_iter().filter_map(filled_screen).collect() } else { Vec::new() };
        for bar in bars(app) {
            let hide = !filled.is_empty() && filled.contains(&screen_of(bar));
            if !hide {
                bar.hiding.rest();
            }
            settle(app, bar, hide);
        }
    }

    /// Bir uygulama dikkat istiyor; simgesi her barda durur.
    pub fn call(&self, app: &App) {
        for bar in bars(app) {
            bar.hiding.until.set(Some(Instant::now() + CALL));
            reveal(app, bar);
        }
    }

    fn follow(&self, on: bool) {
        let front = apps::foreground();
        if !on {
            self.hook.take();
            return;
        }
        if self.hook.borrow().as_ref().is_some_and(|h| h.window == front) {
            return;
        }
        self.hook.take();
        let mut pid = 0;
        let thread = unsafe { GetWindowThreadProcessId(front, Some(&mut pid)) };
        if thread == 0 || pid == std::process::id() {
            return;
        }
        let handle = unsafe { SetWinEventHook(EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE, None, Some(on_resized), pid, thread, WINEVENT_OUTOFCONTEXT) };
        if !handle.is_invalid() {
            self.hook.replace(Some(Hook { handle, window: front, fills: Cell::new(filled_screen(front)) }));
        }
    }
}

impl Hiding {
    fn rest(&self) {
        self.timer.stop();
        self.out.set(false);
        self.until.set(None);
    }

    /// Barı kapanan ekrandan geriye bir şey kalmasın.
    pub fn forget(&self) {
        self.rest();
        self.slide.stop();
        if let Some(sensor) = self.sensor.take() {
            let _ = unsafe { DestroyWindow(sensor) };
        }
    }
}

/// Fare kenara değdi ya da Win tuşuna basıldı.
pub fn reveal(app: &App, bar: &'static AppBar) {
    if !bar.is_tucked() {
        return;
    }
    bar.hiding.out.set(true);
    watch(bar);
    settle(app, bar, true);
}

fn watch(bar: &'static AppBar) {
    bar.hiding.timer.start(TimerMode::Repeated, LINGER, move || {
        with_app(|app| {
            if bar.hiding.until.get().is_some_and(|until| Instant::now() < until) || in_use(app, bar) {
                return;
            }
            bar.hiding.rest();
            app.tuck.sync(app);
        });
    });
}

/// Barı olması gereken yere kaydırır.
fn settle(app: &App, bar: &'static AppBar, hide: bool) {
    let hiding = &bar.hiding;
    if hide && !hiding.out.get() && !bar.is_tucked() && in_use(app, bar) {
        // Kullanıcı şu an barı kullanıyor; işi bitince çekilir.
        hiding.out.set(true);
        watch(bar);
    }
    let away = hide && !hiding.out.get();
    if away == bar.is_tucked() {
        return guard_edge(bar);
    }
    bar.set_tucked(away);
    guard_edge(bar);
    if away {
        app.hide_tooltip();
    }
    // Kenarın ötesinde başka bir ekran varsa bar oraya kaymasın.
    let jumps = has_neighbour(bar);
    if jumps {
        hiding.step.set(if away { STEPS } else { 0 });
    }
    if !away {
        bar.set_gone(false);
        bar.slide(offset(bar));
        app.shown_changed();
    }
    if jumps {
        return frame(app, bar);
    }
    hiding.slide.start(TimerMode::Repeated, FRAME, move || {
        with_app(|app| frame(app, bar));
    });
}

fn frame(app: &App, bar: &AppBar) {
    let hiding = &bar.hiding;
    let goal = if bar.is_tucked() { STEPS } else { 0 };
    let step = hiding.step.get() + (goal - hiding.step.get()).signum();
    hiding.step.set(step);
    if step == goal {
        hiding.slide.stop();
        if goal == STEPS {
            // Dışarıdaki bar çizilmesin, bellek de tutmasın.
            bar.set_gone(true);
            app.shown_changed();
        }
    }
    bar.slide(offset(bar));
}

fn offset(bar: &AppBar) -> i32 {
    let rect = bar.rect();
    let edge = bar.config().edge;
    let thickness = if edge.is_upright() { rect.right - rect.left } else { rect.bottom - rect.top };
    let far = eased(bar.hiding.step.get(), thickness);
    if edge.is_near() { -far } else { far }
}

fn guard_edge(bar: &AppBar) {
    let sensor = &bar.hiding.sensor;
    let on = bar.is_tucked() && !bar.is_fullscreen();
    if !on && sensor.get().is_none() {
        return;
    }
    let Some(hwnd) = sensor.get().or_else(|| {
        let made = open_sensor().map_err(|e| crate::log(&format!("ekran kenarı izlenemiyor: {e}"))).ok();
        sensor.set(made);
        made
    }) else {
        return;
    };
    let Rect { left, top, right, bottom } = geometry::strip(bar.rect(), bar.config().edge, THIN);
    let flags = SWP_NOACTIVATE | if on { SWP_SHOWWINDOW } else { SWP_HIDEWINDOW };
    let _ = unsafe { SetWindowPos(hwnd, Some(HWND_TOPMOST), left, top, right - left, bottom - top, flags) };
}

/// `step` adımda alınan yol; sona doğru yavaşlar.
fn eased(step: i32, height: i32) -> i32 {
    let left = 1.0 - step as f32 / STEPS as f32;
    (height as f32 * (1.0 - left * left)).round() as i32
}

/// Fare barda, ondan açılmış bir kutu duruyor ya da bar düzenleniyor.
fn in_use(app: &App, bar: &AppBar) -> bool {
    let rect = bar.rect();
    let inside = bar.cursor().is_some_and(|(x, y)| (0..rect.right - rect.left).contains(&x) && (0..rect.bottom - rect.top).contains(&y));
    let here = app.here().hwnd() == bar.hwnd();
    inside || app.bar.editing.get() || here && (app.has_open_box() || app.island.is_open() || app.preview.is_open() || app.apps.is_held())
}

/// Pencere bir ekranı kaplıyorsa o ekran.
fn filled_screen(hwnd: HWND) -> Option<HMONITOR> {
    unsafe { (IsZoomed(hwnd).as_bool() && !IsIconic(hwnd).as_bool()).then(|| MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST)) }
}

fn screen_of(bar: &AppBar) -> HMONITOR {
    let Rect { left, top, right, bottom } = bar.rect();
    unsafe { MonitorFromPoint(POINT { x: (left + right) / 2, y: (top + bottom) / 2 }, MONITOR_DEFAULTTONEAREST) }
}

/// Barın çekildiği yönde, bir ucunda bile olsa, başka bir ekran var mı?
fn has_neighbour(bar: &AppBar) -> bool {
    let Rect { left, top, right, bottom } = beyond(bar.rect(), bar.config().edge);
    !unsafe { MonitorFromRect(&RECT { left, top, right, bottom }, MONITOR_DEFAULTTONULL) }.is_invalid()
}

/// Barın kayarken geçeceği, durduğu kenarın hemen dışındaki alan.
fn beyond(Rect { left, top, right, bottom }: Rect, edge: Edge) -> Rect {
    let (width, height) = (right - left, bottom - top);
    let (x, y) = match edge {
        Edge::Top => (0, -height),
        Edge::Bottom => (0, height),
        Edge::Left => (-width, 0),
        Edge::Right => (width, 0),
    };
    Rect { left: left + x, top: top + y, right: right + x, bottom: bottom + y }
}

unsafe extern "system" fn on_resized(_: HWINEVENTHOOK, _: u32, hwnd: HWND, object: i32, _: i32, _: u32, _: u32) {
    if object != OBJID_WINDOW.0 {
        return;
    }
    with_app(|app| {
        let changed = app.tuck.hook.borrow().as_ref().filter(|h| h.window == hwnd).is_some_and(|h| {
            let now = filled_screen(hwnd);
            h.fills.replace(now) != now
        });
        if changed {
            app.tuck.sync(app);
        }
    });
}

fn open_sensor() -> windows::core::Result<HWND> {
    unsafe {
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let class = WNDCLASSW { lpfnWndProc: Some(touched), hInstance: instance, lpszClassName: CLASS, ..Default::default() };
        RegisterClassW(&class);
        let style = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let hwnd = CreateWindowExW(style, CLASS, PCWSTR::null(), WS_POPUP, 0, 0, 0, 0, None, None, Some(instance), None)?;
        // Tamamen saydam pencereye fare değmez.
        SetLayeredWindowAttributes(hwnd, COLORREF(0), 1, LWA_ALPHA)?;
        Ok(hwnd)
    }
}

unsafe extern "system" fn touched(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        // Tuş basılıyken kenara gelen fare bir şey sürüklüyordur.
        WM_MOUSEMOVE if wparam.0 == 0 => {
            let sensor = hwnd.0 as isize;
            on_ui(move || {
                with_app(|app| {
                    let bar = bars(app).into_iter().find(|bar| bar.hiding.sensor.get().is_some_and(|s| s.0 as isize == sensor));
                    if let Some(bar) = bar {
                        reveal(app, bar);
                    }
                });
            });
            LRESULT(0)
        }
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_slide_starts_in_place_and_ends_outside() {
        assert_eq!((eased(0, 44), eased(STEPS, 44)), (0, 44));
        assert!((0..STEPS).all(|s| eased(s, 44) < eased(s + 1, 44)));
    }

    #[test]
    fn the_place_beyond_touches_the_edge() {
        let bar = Rect { left: 1920, top: 0, right: 3840, bottom: 45 };
        assert_eq!(beyond(bar, Edge::Top), Rect { top: -45, bottom: 0, ..bar });
        assert_eq!(beyond(bar, Edge::Bottom), Rect { top: 45, bottom: 90, ..bar });
        let side = Rect { left: 1920, top: 0, right: 1965, bottom: 1080 };
        assert_eq!(beyond(side, Edge::Left), Rect { left: 1875, right: 1920, ..side });
        assert_eq!(beyond(side, Edge::Right), Rect { left: 1965, right: 2010, ..side });
    }
}
