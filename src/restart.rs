//! Barın kendini yeniden açması; dil değişince gerekir. Uygulama içinden
//! güncelleme yoktur: program yeni sürüm aramaz, indirmez, kurmaz.

use std::process::Command;

use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};

/// Eski bar kapanırken görev çubuğunu geri verir; yenisi onu bekler.
const AFTER: &str = "--after";

/// Bar kapanır, aynı yerden yeniden açılır.
pub fn restart() {
    let started = std::env::current_exe().and_then(|exe| Command::new(exe).args([AFTER, &std::process::id().to_string()]).spawn());
    match started {
        Ok(_) => _ = slint::quit_event_loop(),
        Err(e) => crate::log(&format!("yeniden başlatılamadı: {e}")),
    }
}

/// Yeniden başlatıldıysa eski kopyanın bitmesini bekler.
pub fn wait_for_old() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [flag, pid] = &args[..]
        && flag == AFTER
        && let Ok(pid) = pid.parse()
        && let Ok(old) = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }
    {
        unsafe {
            WaitForSingleObject(old, 20_000);
            let _ = windows::Win32::Foundation::CloseHandle(old);
        }
    }
}
