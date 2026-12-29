//! Bilgisayarla birlikte açılma. Program, taşınıp silinmesin diye
//! `%USERPROFILE%\.mwt\bin` klasörüne kopyalanır, Windows oradan açar.
//!
//! Windows `Run` listesini tek tek ve sırayla açar, sona kalan bir dakika
//! bekler. Zamanlanmış görev ise oturum açılır açılmaz çalışır; asıl yol odur.
//! `Run` kaydı, görev kurulamazsa diye ve Görev Yöneticisi'nin başlangıç
//! listesinden kapatılabilsin diye durur. İkisi birden açarsa ikinci kopya kapanır.

use std::path::Path;
use std::sync::Mutex;
use std::{fs, io};

use windows::Win32::Foundation::{CloseHandle, ERROR_FILE_NOT_FOUND, HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::TaskScheduler::{ITaskFolder, ITaskService, TASK_CREATE_OR_UPDATE, TASK_LOGON_INTERACTIVE_TOKEN, TaskScheduler};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::System::Variant::VARIANT;
use windows::core::{BSTR, PWSTR};

use crate::{packaged, registry};

const RUN: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
/// Görev Yöneticisi'nin başlangıç listesinden kapatılanlar.
const APPROVED: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run";
/// Eski sürümlerin bıraktığı kayıt; Windows bunu `Run`'dan da sonra çalıştırıyor.
const LAST: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\RunOnce";
const NAME: &str = "mWT";
/// Programın eski adı; onunla kurulmuş kayıtlar silinir ki iki bar açılmasın.
const OLD_NAME: &str = "Feta";
const LOGON: &str = "--logon";

/// Denemelerde bilgisayarın açılışına dokunulmaz.
pub fn testing() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var_os("MWT_TEST").is_some());
    *ON
}

/// Zamanlanmış görev mi açtı?
pub fn at_logon() -> bool {
    std::env::args().skip(1).eq([LOGON])
}

/// Kullanıcı mWT'yi Görev Yöneticisi'nin başlangıç listesinden kapattıysa görev de açmaz.
pub fn is_refused() -> bool {
    at_logon() && turned_off(registry::bytes(APPROVED, NAME))
}

/// Kapatılan kaydın ilk baytı tek sayıdır.
fn turned_off(approval: Option<Vec<u8>>) -> bool {
    approval.is_some_and(|bytes| bytes.first().is_some_and(|b| b & 1 == 1))
}

/// Kopyalama uzun sürebilir, arayüz iş parçacığında çağrılmaz.
pub fn sync(on: bool) {
    if testing() {
        return;
    }
    // Art arda iki değişiklik aynı dosyayı aynı anda kopyalamasın.
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    if packaged::on() {
        if let Err(e) = packaged::start_with_windows(on) {
            crate::log(&format!("açılışta başlama ayarlanamadı: {e}"));
        }
        return;
    }
    for name in [NAME, OLD_NAME] {
        let _ = registry::remove(LAST, name);
    }
    if let Err(e) = registry::remove(RUN, OLD_NAME).and_then(|()| remove_task(&task_name(OLD_NAME))) {
        crate::log(&format!("eski açılış kaydı silinemedi: {e}"));
    }
    let result = if on { enable() } else { disable() };
    if let Err(e) = result {
        crate::log(&format!("açılışta başlama ayarlanamadı: {e}"));
    }
}

fn enable() -> io::Result<()> {
    let folder = crate::config::dir()?.join("bin");
    let installed = folder.join("mwt.exe");
    let current = std::env::current_exe()?;
    if !same(&current, &installed) {
        fs::create_dir_all(&folder)?;
        put_in_place(&current, &installed)?;
    }
    let command = format!("\"{}\"", installed.display());
    if registry::text(RUN, NAME).as_deref() != Some(&command) {
        registry::set_text(RUN, NAME, &command).map_err(io::Error::other)?;
    }
    add_task(&task_name(NAME), &installed).map_err(io::Error::other)
}

/// Çalışan programın dosyası üstüne yazılamaz ama adı değiştirilebilir. Yenisi
/// önce yanına kopyalanır; yarıda kalan bir kopya eskisini bozmaz.
pub fn put_in_place(from: &Path, to: &Path) -> io::Result<()> {
    let fresh = to.with_extension("yeni");
    if let Err(e) = fs::copy(from, &fresh) {
        let _ = fs::remove_file(&fresh);
        return Err(e);
    }
    // Önceki değişimde kenara alınan hâlâ çalışıyorsa silinemez, başka ad gerekir.
    let old = (0..9).map(|n| to.with_extension(if n == 0 { "eski".into() } else { format!("eski{n}") })).find(|old| {
        let _ = fs::remove_file(old);
        !old.exists()
    });
    let old = old.ok_or_else(|| io::Error::other("eski sürümler hâlâ çalışıyor"))?;
    if to.exists() {
        fs::rename(to, &old)?;
    }
    if let Err(e) = fs::rename(&fresh, to) {
        let _ = fs::rename(&old, to);
        return Err(e);
    }
    let _ = fs::remove_file(&old);
    Ok(())
}

fn disable() -> io::Result<()> {
    // Görev Yöneticisi'nden kapatılmışsa o kayıt da gider; yoksa ayar yeniden açılınca işe yaramaz.
    let _ = registry::remove(APPROVED, NAME);
    registry::remove(RUN, NAME).map_err(io::Error::other)?;
    remove_task(&task_name(NAME)).map_err(io::Error::other)
}

fn same(a: &Path, b: &Path) -> bool {
    matches!((fs::canonicalize(a), fs::canonicalize(b)), (Ok(a), Ok(b)) if a == b)
}

/// Görevler bilgisayarın bütün kullanıcıları için ortak bir yerde durur.
fn task_name(name: &str) -> String {
    format!("{name} {}", std::env::var("USERNAME").unwrap_or_default()).trim().to_owned()
}

fn tasks() -> windows::core::Result<ITaskFolder> {
    // `catalog::worker` COM'u açmış olarak çalıştırır.
    unsafe {
        let service: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        let none = VARIANT::default();
        service.Connect(&none, &none, &none, &none)?;
        service.GetFolder(&BSTR::from("\\"))
    }
}

fn add_task(name: &str, program: &Path) -> windows::core::Result<()> {
    let (folder, xml, none) = (tasks()?, definition(&user()?, program), VARIANT::default());
    unsafe {
        // Kullanıcının Görev Zamanlayıcı'da değiştirdiği görev ezilmesin.
        let written = folder.GetTask(&BSTR::from(name)).and_then(|task| task.Xml()).map(|xml| String::from_utf16_lossy(&xml)).unwrap_or_default();
        if !written.contains(&escape(&program.display().to_string())) || !written.contains(LOGON) {
            folder.RegisterTask(&BSTR::from(name), &BSTR::from(xml.as_str()), TASK_CREATE_OR_UPDATE.0, &none, &none, TASK_LOGON_INTERACTIVE_TOKEN, &none)?;
        }
    }
    Ok(())
}

/// Görev zaten yoksa da başarılı sayılır.
fn remove_task(name: &str) -> windows::core::Result<()> {
    match unsafe { tasks()?.DeleteTask(&BSTR::from(name), 0) } {
        Err(e) if e.code() == ERROR_FILE_NOT_FOUND.to_hresult() => Ok(()),
        result => result,
    }
}

/// Oturum açan kullanıcının güvenlik kimliği.
fn user() -> windows::core::Result<String> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        // TOKEN_USER sekiz bayta hizalı durmalı; kimlik onun ardına yazılır.
        let mut buffer = [0u64; 32];
        let read = GetTokenInformation(token, TokenUser, Some(buffer.as_mut_ptr().cast()), size_of_val(&buffer) as u32, &mut 0);
        let _ = CloseHandle(token);
        read?;
        let mut text = PWSTR::null();
        ConvertSidToStringSidW((*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid, &mut text)?;
        let sid = text.to_string().unwrap_or_default();
        LocalFree(Some(HLOCAL(text.0.cast())));
        Ok(sid)
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Öncelik 4 sıradan bir programınkidir; belirtilmezse Windows görevi yavaşlatır.
fn definition(user: &str, program: &Path) -> String {
    let program = escape(&program.display().to_string());
    format!(
        "<Task version=\"1.2\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\
         <RegistrationInfo><Description>mWT görev çubuğunu oturum açılınca başlatır.</Description></RegistrationInfo>\
         <Triggers><LogonTrigger><UserId>{user}</UserId></LogonTrigger></Triggers>\
         <Principals><Principal id=\"Author\"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType></Principal></Principals>\
         <Settings><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>\
         <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>\
         <ExecutionTimeLimit>PT0S</ExecutionTimeLimit><Priority>4</Priority></Settings>\
         <Actions Context=\"Author\"><Exec><Command>{program}</Command><Arguments>{LOGON}</Arguments></Exec></Actions></Task>"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_manager_choice_is_read() {
        assert!(turned_off(Some(vec![3, 0, 0, 0])));
        assert!(!turned_off(Some(vec![2, 0, 0, 0])));
        assert!(!turned_off(None));
    }

    #[test]
    fn a_running_program_can_be_replaced() {
        let dir = std::env::temp_dir().join(format!("mwt-kur-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let (installed, next) = (dir.join("mwt.exe"), dir.join("yeni-surum"));
        fs::copy("C:\\Windows\\System32\\ping.exe", &installed).unwrap();
        fs::write(&next, "yeni").unwrap();
        let mut running = std::process::Command::new(&installed).args(["-n", "30", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        let result = put_in_place(&next, &installed);
        let _ = running.kill();
        let _ = running.wait();
        result.unwrap();
        assert_eq!(fs::read_to_string(&installed).unwrap(), "yeni");
        put_in_place(&next, &installed).unwrap();
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn odd_folder_names_stay_valid_xml() {
        assert!(definition("S-1-5-21", Path::new("C:\\R&D\\mwt.exe")).contains("<Command>C:\\R&amp;D\\mwt.exe</Command>"));
    }

    #[test]
    #[ignore = "geçici bir zamanlanmış görev kurar ve siler"]
    fn task_comes_and_goes() {
        let done = std::sync::mpsc::channel();
        crate::catalog::worker(move || {
            let name = format!("mWT deneme {}", std::process::id());
            let result = add_task(&name, Path::new("C:\\Windows\\System32\\whoami.exe")).and_then(|()| {
                let found = String::from_utf16_lossy(&unsafe { tasks()?.GetTask(&BSTR::from(name.as_str()))?.Xml()? });
                remove_task(&name)?;
                remove_task(&name)?;
                Ok(found)
            });
            done.0.send(result).unwrap();
        });
        let xml = done.1.recv().unwrap().unwrap();
        println!("{xml}");
        assert!(xml.contains("LogonTrigger") && xml.contains(LOGON));
    }
}
