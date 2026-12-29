//! Aramanın kaynakları: kurulu uygulamalar ve Windows ayarları. Uygulama
//! listesi ve simgeler ayrı iş parçacığında okunur.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, mpsc};
use std::thread;
use std::time::SystemTime;

use slint::{Rgba8Pixel, SharedPixelBuffer};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Storage::FileSystem::GetDriveTypeW;
use windows::Win32::Storage::EnhancedStorage::{PKEY_Link_Arguments, PKEY_Link_TargetParsingPath};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree};
use windows::Win32::UI::Shell::*;
use windows::core::{HSTRING, Interface, Result};

use crate::icon;
use crate::lang::tr;

/// `GetDriveTypeW`: ağdaki sürücü.
const DRIVE_REMOTE: u32 = 4;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    pub name: String,
    /// `shell:AppsFolder` içindeki kimliği ya da kısayolunun yolu.
    pub id: String,
}

/// Uygulamayı açan, simgesini ve bilgilerini veren kabuk adı.
pub fn shell_name(id: &str) -> String {
    if is_shortcut(id) { id.to_owned() } else { format!("shell:AppsFolder\\{id}") }
}

pub fn is_shortcut(path: &str) -> bool {
    let end = path.to_lowercase();
    (path.contains(":\\") || path.starts_with("\\\\")) && [".lnk", ".url", ".appref-ms"].iter().any(|e| end.ends_with(e))
}

/// COM'u kurulu yeni bir iş parçacığı. Tutamak saklanmaz.
pub fn worker(work: impl FnOnce() + Send + 'static) {
    thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        work();
    });
}

/// Kurulu her uygulama. Windows'un kendi listesi mağaza uygulamalarını da bilir
/// ama kullanıcının yalnızca kendine kurduklarını (Epic Games, Discord gibi)
/// atlayabiliyor; eksikler Başlat menüsündeki ve masaüstündeki kısayollardan tamamlanır.
pub fn programs(done: impl FnOnce(Vec<Program>) + Send + 'static) {
    worker(move || match children("shell:AppsFolder") {
        Ok(items) => {
            let mut programs: Vec<Program> = items
                .iter()
                .filter_map(|item| Some(Program { name: name(item, SIGDN_NORMALDISPLAY)?, id: name(item, SIGDN_PARENTRELATIVEPARSING)? }))
                .collect();
            add_shortcuts(&mut programs, &items);
            programs.sort_by_cached_key(|p| crate::matching::fold(&p.name));
            programs.dedup_by(|a, b| a.id == b.id);
            done(programs);
        }
        Err(e) => crate::log(&format!("uygulama listesi alınamadı: {e}")),
    });
}

/// Kısayolun gösterilen adı, açtığı dosya ve ona verdiği bilgi.
#[derive(Clone, Debug, Default, PartialEq)]
struct Link {
    name: String,
    path: String,
    arguments: String,
}

impl Link {
    fn of(item: &IShellItem) -> Option<Self> {
        let item2: IShellItem2 = item.cast().ok()?;
        Some(Self {
            name: name(item, SIGDN_NORMALDISPLAY)?,
            path: string(&item2, &PKEY_Link_TargetParsingPath).unwrap_or_default(),
            arguments: string(&item2, &PKEY_Link_Arguments).unwrap_or_default(),
        })
    }

    /// Kaldırma programı, belge, internet sayfası ya da silinmiş bir programın artığı değil mi?
    fn is_program(&self) -> bool {
        let (name, path) = (crate::matching::fold(&self.name), self.path.to_lowercase());
        let file = path.rsplit('\\').next().unwrap_or_default();
        let end = file.rsplit_once('.').map_or("", |(_, end)| end);
        let removes = ["uninstall", "kaldir"].iter().any(|w| name.split(' ').any(|n| n.starts_with(w))) || file.starts_with("unins") || file == "msiexec.exe";
        let page = path.starts_with("http:") || path.starts_with("https:");
        let document = ["html", "htm", "txt", "pdf", "chm", "rtf", "md", "ini", "log"].contains(&end);
        // Uyuyan ağ sürücüsünü yoklamak uzun sürer, oradakine güvenilir.
        let lost = path.get(1..3) == Some(":\\") && unsafe { GetDriveTypeW(&HSTRING::from(&path[..3])) } != DRIVE_REMOTE && !Path::new(&self.path).exists();
        !(removes || page || document || lost)
    }

    fn key(&self) -> (String, String) {
        (self.path.to_lowercase(), self.arguments.trim().to_lowercase())
    }
}

/// Kısayolun okunduğu dosyanın tarihi ve içindekiler; arama her açıldığında baştan okunmasın.
type Links = HashMap<String, (Option<SystemTime>, Option<Link>)>;

fn known_link(name: &str, changed: Option<SystemTime>, read: impl FnOnce() -> Option<Link>) -> Option<Link> {
    static LINKS: LazyLock<Mutex<Links>> = LazyLock::new(Mutex::default);
    if let Some((_, link)) = LINKS.lock().ok()?.get(name).filter(|(at, _)| *at == changed) {
        return link.clone();
    }
    let link = Some(read()?);
    LINKS.lock().ok()?.insert(name.to_owned(), (changed, link.clone()));
    link
}

/// Listede olmayan kısayolları ekler.
fn add_shortcuts(programs: &mut Vec<Program>, items: &[IShellItem]) {
    let listed = items.iter().filter_map(|item| known_link(&name(item, SIGDN_PARENTRELATIVEPARSING)?, None, || Link::of(item)));
    let found = shortcuts().into_iter().filter_map(|(path, changed)| {
        let read = || Link::of(&unsafe { SHCreateItemFromParsingName(&HSTRING::from(&path), None) }.ok()?);
        Some((known_link(&path, changed, read)?, path))
    });
    programs.extend(missing(listed.collect(), found.collect()));
}

/// Aynı adla ya da aynı işi yapan bir kayıtla zaten listede olanlar bir daha eklenmez.
fn missing(listed: Vec<Link>, found: Vec<(Link, String)>) -> Vec<Program> {
    let mut names: HashSet<String> = listed.iter().map(|l| crate::matching::fold(&l.name)).collect();
    let mut keys: HashSet<(String, String)> = listed.iter().filter(|l| !l.path.is_empty()).map(Link::key).collect();
    found
        .into_iter()
        .filter(|(link, _)| {
            link.is_program() && (link.path.is_empty() || !keys.contains(&link.key())) && names.insert(crate::matching::fold(&link.name)) && {
                keys.insert(link.key());
                true
            }
        })
        .map(|(link, path)| Program { name: link.name, id: path })
        .collect()
}

/// Başlat menüsündeki ve masaüstündeki kısayollar. Bilgisayarla açılanların
/// klasörü atlanır, oradakiler zaten kurulu uygulamalarındır.
fn shortcuts() -> Vec<(String, Option<SystemTime>)> {
    let skip = [&FOLDERID_Startup, &FOLDERID_CommonStartup].map(crate::recent::known);
    let mut found = vec![];
    for (folder, depth) in [(&FOLDERID_StartMenu, 6), (&FOLDERID_CommonStartMenu, 6), (&FOLDERID_Desktop, 2), (&FOLDERID_PublicDesktop, 2)] {
        let mut waiting: Vec<(PathBuf, usize)> = crate::recent::known(folder).map(|f| (f, depth)).into_iter().collect();
        while let Some((folder, depth)) = waiting.pop() {
            for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
                let (path, Ok(kind)) = (entry.path(), entry.file_type()) else { continue };
                if kind.is_dir() {
                    if depth > 1 && !skip.iter().flatten().any(|s| *s == path) {
                        waiting.push((path, depth - 1));
                    }
                } else if let Some(name) = path.to_str().filter(|p| is_shortcut(p)) {
                    found.push((name.to_owned(), entry.metadata().and_then(|m| m.modified()).ok()));
                }
            }
        }
    }
    found
}

fn children(folder: &str) -> Result<Vec<IShellItem>> {
    unsafe {
        let folder: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(folder), None)?;
        let list: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        let mut items = Vec::new();
        loop {
            let mut next = [None];
            let mut fetched = 0;
            if list.Next(&mut next, Some(&mut fetched)).is_err() || fetched == 0 {
                break;
            }
            items.extend(next.into_iter().flatten());
        }
        Ok(items)
    }
}

/// Mağaza uygulamasının Başlat'taki adı.
pub fn display_name(shell_name: &str) -> Option<String> {
    if !shell_name.starts_with("shell:") {
        return None;
    }
    let item: IShellItem = unsafe { SHCreateItemFromParsingName(&HSTRING::from(shell_name), None) }.ok()?;
    name(&item, SIGDN_NORMALDISPLAY)
}

pub fn name(item: &IShellItem, kind: SIGDN) -> Option<String> {
    unsafe {
        let text = item.GetDisplayName(kind).ok()?;
        let name = text.to_string().ok();
        CoTaskMemFree(Some(text.0.cast()));
        name.filter(|n| !n.is_empty())
    }
}

pub type Pixels = SharedPixelBuffer<Rgba8Pixel>;

/// Başlat'taki uygulamanın barda tutulan adı: dosya yolu, dosyası yoksa ya da
/// yanında başka bilgi veriliyorsa `shell:AppsFolder\…`.
pub fn program_of(id: &str) -> String {
    let shell_name = shell_name(id);
    let item = unsafe { SHCreateItemFromParsingName(&HSTRING::from(&shell_name), None) }.ok();
    item.and_then(|item| target(&item)).unwrap_or(shell_name)
}

/// Windows'un görev çubuğuna sabitlenmiş programların adı ve yolu, eklendikleri
/// sırayla. Mağaza uygulamaları bu klasörde durmaz, onlar gelmez.
pub fn taskbar_pins(done: impl FnOnce(Vec<(String, String)>) + Send + 'static) {
    worker(move || {
        let Some(data) = std::env::var_os("APPDATA") else { return };
        let folder = std::path::Path::new(&data).join("Microsoft\\Internet Explorer\\Quick Launch\\User Pinned\\TaskBar");
        let Ok(entries) = std::fs::read_dir(folder) else { return };
        let mut links: Vec<_> = entries.flatten().filter(|e| is_shortcut(&e.path().to_string_lossy())).collect();
        links.sort_by_key(|e| e.metadata().and_then(|m| m.created()).ok());
        done(links.iter().filter_map(|link| pinned(&link.path())).collect());
    });
}

fn pinned(link: &std::path::Path) -> Option<(String, String)> {
    let stem = link.file_stem()?.to_string_lossy().into_owned();
    // Dosya Gezgini'nin kısayolu bir dosyayı değil bir kabuk klasörünü gösterir.
    if stem == "File Explorer" {
        let explorer = std::path::Path::new(&std::env::var_os("windir")?).join("explorer.exe");
        return Some((tr("Dosya Gezgini").into(), explorer.to_string_lossy().into_owned()));
    }
    let program = program_of(&link.to_string_lossy());
    (program.to_lowercase().ends_with(".exe") && std::path::Path::new(&program).exists()).then_some((stem, program))
}

/// Kısayolun açtığı program. Tarayıcının kurduğu uygulamalar gibi aynı dosyayı
/// başka bilgiyle açanların programı sayılmaz.
fn target(item: &IShellItem2) -> Option<String> {
    string(item, &PKEY_Link_Arguments).is_none().then(|| string(item, &PKEY_Link_TargetParsingPath))?.filter(|path| path.to_lowercase().ends_with(".exe"))
}

fn string(item: &IShellItem2, key: &PROPERTYKEY) -> Option<String> {
    unsafe {
        let text = item.GetString(key).ok()?;
        let owned = text.to_string().ok();
        CoTaskMemFree(Some(text.0.cast()));
        owned.filter(|t| !t.is_empty())
    }
}

/// Programın Başlat'taki kimliği: `program_of`un tersi.
pub fn id_of(program: &str) -> Option<String> {
    let items = children("shell:AppsFolder").ok()?;
    let mine = |item: &&IShellItem| item.cast().ok().and_then(|item| target(&item)).is_some_and(|path| crate::apps::same(&path, program));
    name(items.iter().find(mine)?, SIGDN_PARENTRELATIVEPARSING)
}

type IconJob = (VecDeque<String>, Box<dyn Fn(String, Option<Pixels>) + Send>);

/// Verilen kabuk adlarının simgelerini tek bir STA iş parçacığında sırayla okur;
/// eşzamanlı `GetImage` çağrıları Windows'tan `E_PENDING` dönebiliyor.
pub fn icons(names: Vec<String>, each: impl Fn(String, Option<Pixels>) + Send + 'static) {
    static QUEUE: LazyLock<mpsc::Sender<IconJob>> = LazyLock::new(|| {
        let (send, receive) = mpsc::channel::<IconJob>();
        worker(move || {
            // Her istekten sırayla bir simge okunur: aramanın yüzlerce simgesi
            // barınkileri bekletmez.
            let mut jobs = VecDeque::new();
            loop {
                if jobs.is_empty() {
                    let Ok(job) = receive.recv() else { return };
                    jobs.push_back(job);
                }
                jobs.extend(receive.try_iter());
                let Some((mut names, each)): Option<IconJob> = jobs.pop_front() else { continue };
                let Some(name) = names.pop_front() else { continue };
                // Uygulama güncellenip eski klasörünü silmiş olabilir.
                let pixels = icon::shell_pixels(&crate::apps::newest(&name), icon::kept());
                each(name, pixels);
                jobs.push_back((names, each));
            }
        });
        send
    });
    let _ = QUEUE.send((names.into(), Box::new(each)));
}

pub struct Setting {
    pub name: &'static str,
    pub words: &'static str,
    pub uri: &'static str,
}

const fn setting(name: &'static str, words: &'static str, uri: &'static str) -> Setting {
    Setting { name, words, uri }
}

/// Belgelenmiş ms-settings adresleri.
pub const SETTINGS: &[Setting] = &[
    setting("Ayarlar", "settings windows", "ms-settings:"),
    setting("Ekran", "çözünürlük ölçek monitör yenileme hızı display", "ms-settings:display"),
    setting("Gece ışığı", "mavi ışık night light", "ms-settings:nightlight"),
    setting("Ses", "hoparlör mikrofon sound", "ms-settings:sound"),
    setting("Ses düzeyi karıştırıcısı", "uygulama sesi mixer", "ms-settings:apps-volume"),
    setting("Bildirimler", "rahatsız etme notifications", "ms-settings:notifications"),
    setting("Güç ve pil", "uyku ekran kapanma power", "ms-settings:powersleep"),
    setting("Depolama", "disk alanı temizlik storage", "ms-settings:storagesense"),
    setting("Çoklu görev", "yaslama pencere sanal masaüstü multitasking", "ms-settings:multitasking"),
    setting("Pano", "kopyala geçmiş clipboard", "ms-settings:clipboard"),
    setting("Sistem hakkında", "bilgisayar adı sürüm işlemci about", "ms-settings:about"),
    setting("Bluetooth ve cihazlar", "kulaklık eşleştir", "ms-settings:bluetooth"),
    setting("Yazıcılar ve tarayıcılar", "printer", "ms-settings:printers"),
    setting("Fare", "imleç hızı mouse", "ms-settings:mousetouchpad"),
    setting("Dokunmatik yüzey", "touchpad", "ms-settings:devices-touchpad"),
    setting("Klavye ve yazma", "typing keyboard", "ms-settings:typing"),
    setting("Ağ ve internet", "network bağlantı", "ms-settings:network-status"),
    setting("Wi-Fi", "kablosuz wifi internet", "ms-settings:network-wifi"),
    setting("Ethernet", "kablolu ip dns", "ms-settings:network-ethernet"),
    setting("VPN", "", "ms-settings:network-vpn"),
    setting("Mobil etkin nokta", "hotspot internet paylaş", "ms-settings:network-mobilehotspot"),
    setting("Proxy", "vekil", "ms-settings:network-proxy"),
    setting("Kişiselleştirme", "tema personalization", "ms-settings:personalization"),
    setting("Arka plan", "duvar kağıdı wallpaper", "ms-settings:personalization-background"),
    setting("Renkler", "koyu açık mod vurgu colors", "ms-settings:colors"),
    setting("Kilit ekranı", "lock screen", "ms-settings:lockscreen"),
    setting("Yazı tipleri", "font", "ms-settings:fonts"),
    setting("Yüklü uygulamalar", "kaldır sil program ekle apps", "ms-settings:appsfeatures"),
    setting("Varsayılan uygulamalar", "tarayıcı default apps", "ms-settings:defaultapps"),
    setting("Başlangıç uygulamaları", "açılışta startup", "ms-settings:startupapps"),
    setting("Hesap bilgileri", "account kullanıcı", "ms-settings:yourinfo"),
    setting("Oturum açma seçenekleri", "parola pin parmak izi", "ms-settings:signinoptions"),
    setting("Tarih ve saat", "saat dilimi time", "ms-settings:dateandtime"),
    setting("Dil ve bölge", "language klavye düzeni", "ms-settings:regionlanguage"),
    setting("Oyun modu", "game mode", "ms-settings:gaming-gamemode"),
    setting("Erişilebilirlik", "büyüteç metin boyutu accessibility", "ms-settings:easeofaccess-display"),
    setting("Gizlilik ve güvenlik", "izinler privacy", "ms-settings:privacy"),
    setting("Windows Güvenliği", "virüs defender antivirüs security", "ms-settings:windowsdefender"),
    setting("Windows Update", "güncelleme güncelle", "ms-settings:windowsupdate"),
    setting("Kurtarma", "sıfırla format recovery", "ms-settings:recovery"),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn link(name: &str, path: &str, arguments: &str) -> Link {
        Link { name: name.into(), path: path.into(), arguments: arguments.into() }
    }

    #[test]
    fn shortcuts_fill_the_gaps_without_repeating() {
        let listed = vec![link("Steam", "Q:\\Steam.exe", ""), link("Karakter Eşlem", "x:charmap.exe", "")];
        let found = [
            ("Epic Games Launcher", "", ""),
            ("steam", "x:other.exe", ""),
            ("Character Map", "X:CharMap.exe", ""),
            ("Oyun 1", "x:launcher.exe", "run 1"),
            ("Oyun 2", "x:launcher.exe", "run 2"),
            ("Oyun 2 kopya", "x:launcher.exe", "run 2"),
            ("Uninstall Tool", "x:a.exe", ""),
            ("Lightshot Programını Kaldır", "x:b.exe", ""),
            ("Release Notes", "x:notes.html", ""),
            ("Site", "https://example.com/", ""),
            ("Rocket", "steam://rungameid/1", ""),
            ("Silinmiş", "C:\\yok-boyle-bir-yer\\a.exe", ""),
        ];
        let found = found.iter().map(|(n, p, a)| (link(n, p, a), format!("C:\\m\\{n}.lnk"))).collect();
        let names: Vec<String> = missing(listed, found).into_iter().map(|p| p.name).collect();
        assert_eq!(names, ["Epic Games Launcher", "Oyun 1", "Oyun 2", "Rocket"]);
    }

    #[test]
    fn programs_are_opened_by_their_own_names() {
        assert_eq!(shell_name("C:\\Menü\\Epic Games Launcher.lnk"), "C:\\Menü\\Epic Games Launcher.lnk");
        assert_eq!(shell_name("C:\\Riot Games\\Riot.exe"), "shell:AppsFolder\\C:\\Riot Games\\Riot.exe");
        assert_eq!(shell_name("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"), "shell:AppsFolder\\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App");
    }

    /// Bu bilgisayarın Başlat menüsünde çalışan her kısayol listede olmalı.
    #[test]
    fn everything_in_the_start_menu_can_be_found() {
        let (send, receive) = std::sync::mpsc::channel();
        programs(move |all| send.send(all).unwrap());
        let all = receive.recv_timeout(std::time::Duration::from_secs(30)).unwrap();
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let listed: HashSet<String> = all.iter().map(|p| crate::matching::fold(&p.name)).collect();
        let targets: HashSet<String> = all.iter().map(|p| program_of(&p.id).to_lowercase()).collect();
        for (path, _) in shortcuts() {
            let Some(link) = unsafe { SHCreateItemFromParsingName(&HSTRING::from(&path), None) }.ok().and_then(|i: IShellItem| Link::of(&i)) else { continue };
            let same_job = !link.arguments.is_empty() || targets.contains(&link.path.to_lowercase());
            assert!(!link.is_program() || listed.contains(&crate::matching::fold(&link.name)) || same_job, "aramada yok: {path}");
        }
        if std::env::var_os("MWT_LISTE").is_some() {
            all.iter().for_each(|p| println!("{} | {}", p.name, p.id));
        }
    }

    #[test]
    fn burst_icon_requests_all_resolve() {
        let windir = std::env::var("windir").unwrap();
        let exes = [
            format!("{windir}\\explorer.exe"),
            format!("{windir}\\notepad.exe"),
            format!("{windir}\\System32\\cmd.exe"),
            format!("{windir}\\System32\\taskmgr.exe"),
        ];
        let (send, receive) = mpsc::channel();
        for _ in 0..4 {
            for exe in &exes {
                let send = send.clone();
                icons(vec![exe.clone()], move |name, pixels| {
                    send.send((name, pixels.is_some())).unwrap();
                });
            }
        }
        drop(send);
        let results: Vec<_> = receive.iter().collect();
        assert_eq!(results.len(), exes.len() * 4);
        assert!(results.iter().all(|(_, ok)| *ok), "eksik simge: {results:?}");
    }
}
