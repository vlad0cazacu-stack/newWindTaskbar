//! Windows'un kendi görev çubuğunu gizler ve geri getirir.
//!
//! Yalnızca pencereyi gizlemek yetmez, ayırdığı yer boş kalır. Bu yüzden önce
//! "otomatik gizle" açılır, sonra pencere gizlenir. Kullanıcının asıl ayarı,
//! hiçbir şeye dokunulmadan önce dosyaya yazılır: bar çökerse bekçi süreç,
//! o da çökerse bir sonraki açılış oradan geri yükler.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::{fs, io};

use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

const PRIMARY: PCWSTR = crate::trayhost::CLASS;
const SECONDARY: PCWSTR = w!("Shell_SecondaryTrayWnd");

static HIDDEN: AtomicBool = AtomicBool::new(false);

thread_local! {
    static HOOK: Cell<Option<HWINEVENTHOOK>> = const { Cell::new(None) };
}

fn state_file() -> io::Result<PathBuf> {
    Ok(crate::config::dir()?.join("taskbar.state"))
}

/// Mesaj döngüsü olan iş parçacığından çağrılmalı. Explorer yeniden
/// başladığında tekrar çağırmak güvenlidir.
pub fn hide() -> io::Result<()> {
    let tray = primary().ok_or_else(|| io::Error::other("Windows görev çubuğu bulunamadı"))?;
    let original = remember(&state_file()?, state(tray))?;
    HIDDEN.store(true, Ordering::Relaxed);
    hook(tray);
    set_state(tray, original | ABS_AUTOHIDE);
    for_each(|hwnd| unsafe {
        let _ = ShowWindowAsync(hwnd, SW_HIDE);
    });
    Ok(())
}

/// mWT kapanıp hemen açılınca Windows bazen "otomatik gizle" dediği halde
/// çubuğunun yerini boşaltmıyor. Ayarı kapatıp açmak yeri geri verir.
pub fn free_space(done: impl FnOnce() + 'static) {
    let Some(tray) = primary().filter(|_| HIDDEN.load(Ordering::Relaxed)) else { return done() };
    set_state(tray, state(tray) & !ABS_AUTOHIDE);
    slint::Timer::single_shot(std::time::Duration::from_millis(500), move || {
        if let Some(tray) = primary().filter(|_| HIDDEN.load(Ordering::Relaxed)) {
            set_state(tray, state(tray) | ABS_AUTOHIDE);
        }
        done();
    });
}

/// Gizlenmemişse hiçbir şey yapmaz. Explorer o an çalışmıyorsa hata döner ve
/// kayıt dosyası yerinde kalır.
pub fn restore() -> io::Result<()> {
    HIDDEN.store(false, Ordering::Relaxed);
    unhook();
    let file = state_file()?;
    let Some(original) = recall(&file)? else { return Ok(()) };
    let tray = primary().ok_or_else(|| io::Error::other("Windows görev çubuğu bulunamadı"))?;
    set_state(tray, original);
    for_each(|hwnd| unsafe {
        let _ = ShowWindowAsync(hwnd, SW_SHOWNA);
    });
    fs::remove_file(&file)
}

/// Gizli görev çubuğunu, asıl ayara dokunmadan geçici olarak gösterir.
/// Bitince `hide` çağrılır.
pub fn peek() {
    HIDDEN.store(false, Ordering::Relaxed);
    if let Some(tray) = primary() {
        unsafe {
            let _ = ShowWindowAsync(tray, SW_SHOWNA);
            let _ = SetForegroundWindow(tray);
        }
    }
}

/// Öndeki pencere görev çubuğuna veya onun açtığı bir şeye mi ait?
pub fn in_use() -> bool {
    unsafe {
        let front = GetForegroundWindow();
        let (mut owner, mut shell) = (0, 0);
        GetWindowThreadProcessId(front, Some(&mut owner));
        primary().is_some_and(|tray| {
            GetWindowThreadProcessId(tray, Some(&mut shell));
            let mut name = [0u16; 64];
            let len = GetClassNameW(front, &mut name) as usize;
            // Dosya Gezgini ile masaüstü de aynı süreçte çalışır, onlar sayılmaz.
            let name = String::from_utf16_lossy(&name[..len]);
            owner == shell && !["CabinetWClass", "Progman", "WorkerW"].contains(&name.as_str())
        })
    }
}

/// Asıl ayarı kaydeder. Önceki bir çökmeden kalan kayıt varsa o geçerlidir,
/// çünkü şu anki durum bizim değiştirdiğimiz durum olabilir.
fn remember(file: &Path, current: u32) -> io::Result<u32> {
    if let Some(original) = recall(file)? {
        return Ok(original);
    }
    fs::write(file, current.to_string())?;
    Ok(current)
}

fn recall(file: &Path) -> io::Result<Option<u32>> {
    match fs::read_to_string(file) {
        // Okunamayan kayıt: Windows'un varsayılanı, yani hep görünür.
        Ok(text) => Ok(Some(text.trim().parse().unwrap_or(0))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn data(tray: HWND) -> APPBARDATA {
    APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: tray, ..Default::default() }
}

fn state(tray: HWND) -> u32 {
    unsafe { SHAppBarMessage(ABM_GETSTATE, &mut data(tray)) as u32 }
}

fn set_state(tray: HWND, state: u32) {
    let mut data = data(tray);
    data.lParam = LPARAM(state as isize);
    unsafe { SHAppBarMessage(ABM_SETSTATE, &mut data) };
}

fn primary() -> Option<HWND> {
    crate::trayhost::real()
}

fn for_each(mut action: impl FnMut(HWND)) {
    if let Some(hwnd) = primary() {
        action(hwnd);
    }
    // İkinci ve sonraki monitörlerdeki görev çubukları.
    let mut last = None;
    while let Ok(hwnd) = unsafe { FindWindowExW(None, last, SECONDARY, PCWSTR::null()) } {
        if hwnd.is_invalid() {
            break;
        }
        action(hwnd);
        last = Some(hwnd);
    }
}

/// Explorer görev çubuğunu kendi başına yeniden gösterirse haberimiz olsun.
fn hook(tray: HWND) {
    unhook();
    let mut pid = 0;
    let hook = unsafe {
        let thread = GetWindowThreadProcessId(tray, Some(&mut pid));
        SetWinEventHook(EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW, None, Some(on_show), pid, thread, WINEVENT_OUTOFCONTEXT)
    };
    if hook.is_invalid() {
        crate::log("görev çubuğu olayları izlenemiyor");
    } else {
        HOOK.set(Some(hook));
    }
}

fn unhook() {
    if let Some(hook) = HOOK.take() {
        let _ = unsafe { UnhookWinEvent(hook) };
    }
}

unsafe extern "system" fn on_show(_: HWINEVENTHOOK, _: u32, hwnd: HWND, object: i32, _: i32, _: u32, _: u32) {
    if object != OBJID_WINDOW.0 || !HIDDEN.load(Ordering::Relaxed) {
        return;
    }
    let mut name = [0u16; 64];
    unsafe {
        let len = GetClassNameW(hwnd, &mut name) as usize;
        if name[..len] == *PRIMARY.as_wide() || name[..len] == *SECONDARY.as_wide() {
            let _ = ShowWindowAsync(hwnd, SW_HIDE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let file = std::env::temp_dir().join(format!("mwt-{name}-{}", std::process::id()));
        let _ = fs::remove_file(&file);
        file
    }

    #[test]
    fn first_hide_records_the_original_state() {
        let file = temp("first");
        assert_eq!(recall(&file).unwrap(), None);
        assert_eq!(remember(&file, 2).unwrap(), 2);
        assert_eq!(recall(&file).unwrap(), Some(2));
        fs::remove_file(file).unwrap();
    }

    #[test]
    fn record_left_by_a_crash_wins_over_the_current_state() {
        let file = temp("crash");
        remember(&file, 0).unwrap();
        assert_eq!(remember(&file, ABS_AUTOHIDE).unwrap(), 0);
        fs::remove_file(file).unwrap();
    }

    #[test]
    fn unreadable_record_means_always_visible() {
        let file = temp("bad");
        fs::write(&file, "???").unwrap();
        assert_eq!(recall(&file).unwrap(), Some(0));
        fs::remove_file(file).unwrap();
    }
}
