//! Microsoft Store'dan kurulan mWT. Orada kayıt defterine ve AppData'ya
//! yazılanlar yalnızca pakete görünür, programı da Store günceller; bu yüzden
//! birkaç iş başka yoldan yapılır.

use std::sync::OnceLock;

use windows::ApplicationModel::{StartupTask, StartupTaskState};
use windows::Win32::Foundation::APPMODEL_ERROR_NO_PACKAGE;
use windows::Win32::Storage::Packaging::Appx::GetCurrentPackageFullName;
use windows::core::{HSTRING, Result};

/// `store/AppxManifest.xml` içindeki adla aynı.
const TASK: &str = "mWTStartup";

/// Bu kopya Store paketinin içinden mi çalışıyor?
pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| unsafe { GetCurrentPackageFullName(&mut 0, None) } != APPMODEL_ERROR_NO_PACKAGE)
}

/// Kullanıcı Görev Yöneticisi'nden kapattıysa Windows açmaya izin vermez, seçimi kalır.
pub fn start_with_windows(on: bool) -> Result<()> {
    let task = StartupTask::GetAsync(&HSTRING::from(TASK))?.join()?;
    if !on {
        return task.Disable();
    }
    let state = task.RequestEnableAsync()?.join()?;
    if !matches!(state, StartupTaskState::Enabled | StartupTaskState::EnabledByPolicy) {
        crate::log(&format!("Windows açılışta başlamaya izin vermedi: {}", state.0));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ordinary_copy_is_not_packaged() {
        assert!(!on());
    }

    #[test]
    fn the_manifest_names_the_same_task_and_program() {
        let manifest = include_str!("../store/AppxManifest.xml");
        assert!(manifest.contains(&format!("TaskId=\"{TASK}\"")));
        assert_eq!(manifest.matches("Executable=\"mwt.exe\"").count(), 2);
    }
}
