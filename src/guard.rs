//! Bekçi süreç. Barın bittiğini, nasıl biterse bitsin, işletim sisteminden
//! öğrenir ve görev çubuğunu geri getirir. Bar da bekçiyi izler, ölürse
//! yenisini başlatır. İki taraf da bekleyerek çalışır, yoklama yoktur.

use std::error::Error;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::*;
use windows::core::{PCWSTR, w};

/// Bekçi yaşadığı sürece bu kilidi tutar. Tek olduğu için yeni bekçi,
/// eskisi geri yüklemeyi bitirmeden hazır olamaz.
fn alive_name() -> PCWSTR {
    if crate::autostart::testing() { w!("Local\\mWTGuardTest") } else { w!("Local\\mWTGuard") }
}
fn ready_name() -> PCWSTR {
    if crate::autostart::testing() { w!("Local\\mWTGuardReadyTest") } else { w!("Local\\mWTGuardReady") }
}
/// Oturum açılırken disk çok meşgul olabilir.
const PATIENCE: Duration = Duration::from_secs(60);

const LAUNCH: &str = "--guard-launch";
const GUARD: &str = "--guard";

/// Süreç bekçi olarak başlatıldıysa işini yapar ve `true` döner.
pub fn run_if_requested() -> Result<bool, Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        // Ara süreç hemen biter. Böylece bekçi barın alt süreci sayılmaz ve
        // Görev Yöneticisi'nin "işlem ağacını sonlandır" komutundan etkilenmez.
        [LAUNCH, pid] => spawn(GUARD, pid).map(|_| true),
        [GUARD, pid] => guard(pid.parse()?).map(|_| true),
        _ => Ok(false),
    }
}

/// Bekçiyi başlatır ve ayakta tutar. `on_change(true)` bekçi hazır olunca,
/// `on_change(false)` ayakta tutmaktan vazgeçilince ayrı iş parçacığında çağrılır.
pub fn keep_alive(on_change: impl Fn(bool) + Send + 'static) {
    thread::spawn(move || {
        let mut quick_deaths = 0;
        while quick_deaths < 3 {
            let alive = match start() {
                Ok(alive) => alive,
                Err(e) => {
                    crate::log(&format!("bekçi başlatılamadı: {e}"));
                    quick_deaths += 1;
                    thread::sleep(Duration::from_secs(5));
                    continue;
                }
            };
            on_change(true);
            let started = Instant::now();
            unsafe {
                WaitForSingleObject(alive, INFINITE);
                let _ = ReleaseMutex(alive);
                let _ = CloseHandle(alive);
            }
            crate::log("bekçi kapandı, yeniden başlatılıyor");
            quick_deaths = if started.elapsed() < Duration::from_secs(5) { quick_deaths + 1 } else { 0 };
        }
        on_change(false);
    });
}

fn start() -> Result<HANDLE, Box<dyn Error>> {
    unsafe {
        let ready = CreateEventW(None, false, false, ready_name())?;
        spawn(LAUNCH, &std::process::id().to_string())?.wait()?;
        let result = WaitForSingleObject(ready, PATIENCE.as_millis() as u32);
        CloseHandle(ready)?;
        if result != WAIT_OBJECT_0 {
            return Err("bekçi hazır olmadı".into());
        }
        Ok(CreateMutexW(None, false, alive_name())?)
    }
}

fn spawn(mode: &str, pid: &str) -> Result<std::process::Child, Box<dyn Error>> {
    Ok(Command::new(std::env::current_exe()?)
        .args([mode, pid])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?)
}

fn guard(pid: u32) -> Result<(), Box<dyn Error>> {
    unsafe {
        let bar = OpenProcess(PROCESS_SYNCHRONIZE, false, pid)?;
        // Kilit bırakılmaz, süreç bitince Windows bırakır.
        let alive = CreateMutexW(None, false, alive_name())?;
        WaitForSingleObject(alive, INFINITE);
        SetEvent(OpenEventW(EVENT_MODIFY_STATE, false, ready_name())?)?;
        WaitForSingleObject(bar, INFINITE);
    }
    crate::screen::restore();
    // Explorer da aynı anda çökmüşse geri gelmesi için kısa süre tanı.
    let mut result = crate::taskbar::restore();
    for _ in 0..20 {
        if result.is_ok() {
            break;
        }
        thread::sleep(Duration::from_millis(500));
        result = crate::taskbar::restore();
    }
    Ok(result?)
}
