#![windows_subsystem = "windows"]

use crate::lang::tr;
// `trf!` ötekilerden önce tanımlanmalı.
/// Pencereyi, kullanılan barın yanında kalan yere sığdırır; büyük ekranda
/// `$size` boyunda kalır. Sonuç mantıksal piksel.
macro_rules! fit {
    ($app:expr, $ui:expr, $size:expr, $gap:expr) => {{
        let (width, height) = $app.fit($size, $gap);
        if ($ui.get_space_width(), $ui.get_space_height()) != (width, height) {
            $ui.set_space_width(width);
            $ui.set_space_height(height);
            slint::ComponentHandle::window(&$ui).set_size(slint::LogicalSize::new(width, height));
        }
        (width, height)
    }};
}

#[macro_use]
mod lang;
mod almanac;
mod appbar;
mod appearance;
mod apps;
mod audio;
mod autostart;
mod backlight;
mod bluetooth;
mod board;
mod brightness;
mod calculator;
mod calendar;
mod cards;
mod catalog;
mod capture;
mod clips;
mod emoji;
mod gifs;
mod inbox;
mod mail;
mod mime;
mod tls;
mod vault;
mod clipboard;
mod config;
mod countdown;
mod facts;
mod feeds;
mod files;
mod finance;
mod folders;
#[cfg(test)]
mod gallery;
mod games;
mod gauges;
mod geometry;
mod glass;
mod guard;
mod headset;
mod habits;
mod http;
mod icon;
mod island;
mod jumps;
mod keys;
mod layout;
mod lens;
mod live;
mod logos;
mod leftovers;
mod limits;
mod matching;
mod media;
mod menu;
mod meters;
mod mixer;
mod monitors;
mod network;
mod news;
mod notes;
mod notice;
mod packaged;
mod palette;
mod pins;
mod popup;
mod preview;
mod privilege;
mod profiles;
mod quick;
mod reader;
mod recent;
mod registry;
mod restart;
mod scenes;
mod screen;
mod search;
mod shelf;
mod shot;
mod snippets;
mod spoken;
mod store;
mod studio;
mod switcher;
mod system;
mod taskbar;
mod themes;
mod tiles;
mod todos;
mod tray;
mod trayhost;
mod tuck;
mod twins;
mod uninstall;
mod usage;
mod watch;
mod weather;
mod welcome;
mod widgets;
mod when;
mod wifi;

use std::cell::{Cell, OnceCell, RefCell};
use std::error::Error;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use slint::{ComponentHandle, Global, Timer, TimerMode};
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HWND};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_D, VK_LWIN};
use windows::core::w;

use appbar::{AppBar, Event};
use apps::Apps;
use bluetooth::Bluetooth;
use board::Board;
use capture::CaptureBox;
use cards::Cards;
use clips::ClipsBox;
use config::{Config, Edge};
use geometry::Spot;
use facts::Facts;
use feeds::Feeds;
use island::Island;
use layout::Kind;
use lens::LensBox;
use menu::MenuBox;
use mixer::Mixer;
use notice::{News, NoticeBox};
use palette::Tone;
use preview::PreviewBox;
use profiles::Profiles;
use quick::QuickBox;
use scenes::Scenes;
use search::SearchBox;
use shelf::Shelf;
use snippets::Snippets;
use studio::StudioBox;
use switcher::WindowSwitcher;
use tiles::Tiles;
use tuck::Tuck;
use twins::Twins;
use welcome::WelcomeBox;
use wifi::Wifi;

slint::include_modules!();

/// Tekerlek durunca ses çubuğu bu kadar daha görünür.
const LEVEL_SHOWN: Duration = Duration::from_millis(1300);
const TOOLTIP_DELAY: Duration = Duration::from_millis(350);
/// Duvar kağıdı değişirken art arda gelen haberler tek seferde işlenir.
const APPEARANCE_DELAY: Duration = Duration::from_millis(700);
/// Duvar kağıdının eskisinden yenisine geçişi bu kadarda biter.
const WALLPAPER_SETTLES: Duration = Duration::from_millis(1500);
const PEEK_CHECK: Duration = Duration::from_millis(400);
/// Etiket şeridinin boyu.
const LABEL: f32 = 36.0;
/// Dik barın yanındaki etiketin en geniş hali.
const LABEL_ROOM: f32 = 440.0;
/// Dik barda açılan pencere widget'ın ortasından bu kadar önce başlar.
const REACH: f32 = 28.0;
/// Sağ uçtaki masaüstü düğmesinin eni.
const CORNER: f32 = 12.0;

struct App {
    ui: Bar,
    bar: &'static AppBar,
    board: Rc<Board>,
    apps: Rc<Apps>,
    island: Island,
    search: SearchBox,
    switcher: WindowSwitcher,
    quick: QuickBox,
    tiles: Tiles,
    cards: Cards,
    facts: Facts,
    feeds: Feeds,
    bluetooth: Bluetooth,
    wifi: Wifi,
    mixer: Mixer,
    menu: MenuBox,
    notice: NoticeBox,
    live: live::Live,
    config_path: PathBuf,
    charging: Cell<Option<bool>>,
    /// Duvar kağıdının en son okunan tonu.
    tone: Cell<Tone>,
    tooltip: Tooltip,
    tooltip_hwnd: HWND,
    preview: PreviewBox,
    clips: ClipsBox,
    capture: CaptureBox,
    /// Son işlenen kopyanın sırası.
    last_copy: Cell<u32>,
    lens: LensBox,
    profiles: Profiles,
    scenes: Scenes,
    shelf: Shelf,
    snippets: Snippets,
    usage: usage::Usage,
    mail: mail::Post,
    inbox: inbox::Inbox,
    studio: StudioBox,
    tuck: Tuck,
    twins: Twins,
    /// İlk açılıştaki soru; cevaplanınca bırakılır.
    welcome: RefCell<Option<WelcomeBox>>,
    clock_timer: Timer,
    appearance_timer: Timer,
    settle_timer: Timer,
    peek_timer: Timer,
    tooltip_timer: Timer,
    /// Sol tuşa basıldığında açık bir kutu vardı ve ona daha dokunulmadı.
    armed: Cell<bool>,
    /// Bekçi ayakta mı? Değilse görev çubuğu gizlenmez.
    guarded: Cell<bool>,
}

thread_local! {
    static APP: OnceCell<App> = const { OnceCell::new() };
}

type Job = Box<dyn FnOnce()>;

thread_local! {
    /// Kurulum sürerken arka plandan gelen haberler; kaybolmasın diye bekler.
    static WAITING: RefCell<Vec<Job>> = const { RefCell::new(Vec::new()) };
}

/// Başka iş parçacığından arayüze iş gönderir.
pub fn on_ui(work: impl FnOnce() + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || {
        if with_app(|_| ()).is_some() {
            work();
        } else {
            WAITING.with_borrow_mut(|jobs| jobs.push(Box::new(work)));
        }
    });
}

/// `on_ui`, uygulamanın kendisiyle.
fn on_app(work: impl FnOnce(&App) + Send + 'static) {
    on_ui(move || _ = with_app(work));
}

/// Kurulum bitmeden çağrılırsa hiçbir şey yapmaz.
fn with_app<T>(action: impl FnOnce(&App) -> T) -> Option<T> {
    APP.with(|cell| cell.get().map(action))
}

/// `%USERPROFILE%\.mwt\mwt.log` dosyasına bir satır ekler.
pub fn log(message: &str) {
    // Denemeler kullanıcının günlüğüne yazmaz.
    if cfg!(test) {
        return;
    }
    let Ok(dir) = config::dir() else { return };
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("mwt.log")) {
        let _ = writeln!(file, "{message}");
    }
}

/// Günlük büyüdüyse eskisi kenara alınır, bir öncekinin yerine geçer.
fn trim_log() {
    let Ok(path) = config::dir().map(|dir| dir.join("mwt.log")) else { return };
    if path.metadata().is_ok_and(|m| m.len() > 1 << 20) {
        let _ = std::fs::rename(&path, path.with_extension("eski.log"));
    }
}

fn main() {
    trim_log();
    if let Err(e) = run() {
        log(&format!("başlatılamadı: {e}"));
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    if leftovers::is_status_line() || guard::run_if_requested()? || autostart::is_refused() {
        return Ok(());
    }

    restart::wait_for_old();

    // Tek kopya. Tutamak kapatılmaz, süreç bitince Windows bırakır.
    // Deneme kopyası, kullanılan barla yan yana çalışabilsin.
    let name = if autostart::testing() { w!("Local\\mWTBarTest") } else { w!("Local\\mWTBar") };
    let _instance = unsafe { CreateMutexW(None, false, name)? };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        return Ok(());
    }

    let dir = config::dir()?;
    if let Some(old) = config::old_dir()
        && let Err(e) = config::bring_old_files(&old, &dir)
    {
        log(&format!("eski ayarlar taşınamadı: {e}"));
    }
    std::thread::spawn(leftovers::clean);
    slint::BackendSelector::new().backend_name("winit".into()).select()?;

    // Bekçinin hazır olması kurulumla aynı anda sürer. Haberi, uygulama
    // kurulana kadar bekler; Windows'un çubuğu ondan önce gizlenmez.
    guard::keep_alive(|alive| {
        on_app(move |app| {
            app.guarded.set(alive);
            app.sync_taskbar();
        });
    });

    let setup_dir = dir.clone();
    slint::spawn_local(async move {
        if let Err(e) = setup(setup_dir).await {
            log(&format!("bar açılamadı: {e}"));
            let _ = slint::quit_event_loop();
        }
    })?;

    let config_path = dir.join("config.toml");
    // Günlük ve `write`ın taslakları da bu klasörde.
    watch::directory(&dir, |name| name.ends_with(".toml") && name != usage::FILE || name.ends_with(".txt"), move || {
        // Yarım yazılmış veya hatalı dosyada son geçerli ayar kalır.
        let config = Config::load(&config_path).ok();
        on_app(move |app| app.files_changed(config));
    });

    let result = slint::run_event_loop_until_quit();
    restore_taskbar();
    screen::restore();
    with_app(|app| {
        app.usage.close(app);
        app.bar.remove();
    });
    Ok(result?)
}

async fn setup(dir: PathBuf) -> Result<(), Box<dyn Error>> {
    let config_path = dir.join("config.toml");
    // Dosya yoksa ilk açılış: Windows'un işleri, kullanıcı seçene kadar onda kalır.
    let (config, first) = Config::open(&config_path);

    let ui = Bar::new()?;
    ui.global::<crate::Resize>().on_at(crate::icon::sized);
    lang::start(config.language);
    show_edge(&ui, config.edge);
    ui.window().on_close_requested(|| {
        let _ = slint::quit_event_loop();
        slint::CloseRequestResponse::HideWindow
    });

    // Önce yerine oturt, sonra göster: bar yanlış yerde belirmez, odağı da almaz.
    let hwnd = popup::hwnd(ui.window()).await?;
    let bar = AppBar::attach(hwnd, config, Box::new(on_event));

    shelf::accept(hwnd);

    let apps = Apps::start(&dir);
    if first {
        apps.adopt_taskbar_pins();
    }
    let data = Data::get(&ui);
    data.set_apps(apps.model());
    data.set_side_apps(apps.sides());
    connect(&data);
    let board = Board::new(&ui, &dir, &config);
    let tiles = Tiles::new(&dir);
    tiles.connect(&data);
    first_look(&ui, bar, &board)?;

    // Bar artık ekranda; kullanıcı açana kadar görünmeyen pencereler arkadan hazırlanır.
    let tooltip = Tooltip::new()?;
    tooltip.global::<crate::Resize>().on_at(crate::icon::sized);
    let tooltip_hwnd = popup::hwnd(tooltip.window()).await?;
    popup::prepare(tooltip_hwnd, true);
    let preview = PreviewBox::new().await?;
    let lens = LensBox::new().await?;
    let clips = ClipsBox::new(&dir).await?;
    let capture = CaptureBox::new().await?;
    let studio = StudioBox::new().await?;

    studio.ui.set_items(board.palette());
    let island = Island::new(&ui, &dir).await?;
    island.panel().set_cards(board.cards());
    let cards = Cards::new();
    cards::connect(island.panel(), &cards);

    let search = SearchBox::new(&dir).await?;
    let switcher = WindowSwitcher::new().await?;
    let mixer = Mixer::new();
    let quick = QuickBox::new().await?;
    quick.ui.set_mixer(mixer.rows());
    let menu = MenuBox::new().await?;
    let notice = NoticeBox::new().await?;
    let welcome = if first { Some(WelcomeBox::new().await?) } else { None };
    keys::stop_raw_input();

    let app = App {
        ui,
        bar,
        board,
        apps,
        island,
        search,
        switcher,
        quick,
        tiles,
        cards,
        facts: Facts::new(),
        feeds: Feeds::default(),
        bluetooth: Bluetooth::start(),
        wifi: Wifi::new(),
        mixer,
        menu,
        notice,
        live: Default::default(),
        config_path,
        charging: Cell::default(),
        tone: Cell::default(),
        tooltip,
        tooltip_hwnd,
        preview,
        clips,
        capture,
        last_copy: Cell::default(),
        lens,
        profiles: Profiles::new(&dir),
        scenes: Scenes::new(&dir),
        shelf: Shelf::new(&dir),
        snippets: Snippets::new(&dir),
        usage: usage::Usage::new(&dir),
        mail: mail::Post::new(&dir),
        inbox: inbox::Inbox::default(),
        studio,
        tuck: Tuck::default(),
        twins: Twins::default(),
        welcome: RefCell::new(welcome),
        clock_timer: Timer::default(),
        appearance_timer: Timer::default(),
        settle_timer: Timer::default(),
        peek_timer: Timer::default(),
        tooltip_timer: Timer::default(),
        armed: Cell::default(),
        guarded: Cell::new(false),
    };
    APP.with(|cell| {
        let _ = cell.set(app);
    });
    with_app(|app| {
        app.update_clock();
        app.update_battery();
        app.sync_keys();
        app.sync_corner();
        app.sync_autostart();
        app.tiles.devices_changed(app);
        app.island.update_todos();
        app.island.show_place();
        app.update_colors();
        app.show_bar()?;
        app.board.refresh();
        app.mail.start();
        app.tuck.sync(app);
        app.twins.sync(app);
        if let Some(welcome) = app.welcome.borrow().as_ref() {
            welcome.show(app);
        }
        Ok::<_, slint::PlatformError>(())
    })
    .transpose()?;
    WAITING.take().into_iter().for_each(|work| work());

    // Windows, işlenmiş duvar kağıdını bu klasörde tutar. Spotlight resmi
    // değiştirdiğinde ayrıca mesaj gelmeyebiliyor.
    if let Some(data) = std::env::var_os("APPDATA") {
        watch::directory(&Path::new(&data).join("Microsoft\\Windows\\Themes"), |_| true, || {
            on_ui(|| {
                with_app(|app| app.appearance_changed());
            });
        });
    }
    Ok(())
}

/// Barı, geri kalan her şey hazırlanmadan önce gösterir: renkleri, saati,
/// simgeleri ve widget'ların yeri bellidir, değerleri birazdan gelir.
fn first_look(ui: &Bar, bar: &AppBar, board: &Board) -> Result<(), slint::PlatformError> {
    let config = bar.config();
    let colors = config.accent.apply(config.theme.colors(Tone::default(), !quick::is_dark()));
    paint(Theme::get(ui), &config, colors);
    Theme::get(ui).set_plain(config.surface.is_classic());
    let data = Data::get(ui);
    show_clock(&data, &system::clock().time, &long_date());
    show_battery(&data, &system::battery());
    let corner = corner_width(&config);
    ui.set_desktop_width(corner);
    board.reserve(corner);
    if !bar.is_hidden() {
        ui.show()?;
        board.refresh();
    }
    Ok(())
}

fn corner_width(config: &Config) -> f32 {
    if config.show_desktop { CORNER } else { 0.0 }
}

fn long_date() -> slint::SharedString {
    calendar::Date::today().format("d MMMM dddd").into()
}

fn show_clock(data: &Data, time: &str, long_date: &slint::SharedString) {
    let now = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    data.set_time(time.into());
    data.set_long_date(long_date.clone());
    data.set_hour(now.wHour as i32);
    data.set_minute(now.wMinute as i32);
    data.set_second(now.wSecond as i32);
}

fn show_battery(data: &Data, battery: &system::Battery) {
    data.set_battery_present(battery.present);
    data.set_battery_charging(battery.charging);
    data.set_battery_percent(battery.percent);
}

/// Bardaki uygulama simgelerinin işleri; her ekranın barında aynıdır.
fn connect(data: &Data) {
    data.on_flash_clicked(|| on_app(|app| app.live.clicked(app)));
    data.on_app_clicked(|row| {
        with_app(|app| {
            app.hide_tooltip();
            match app.apps.folder(row as usize) {
                Some(folder) => folders::open(app, &folder),
                None => {
                    app.make_way();
                    app.apps.click(row as usize);
                }
            }
        });
    });
    data.on_app_hovered(|row, center| {
        with_app(|app| app.app_hovered(usize::try_from(row).ok(), center));
    });

    data.on_files_aimed(|group, row, center| _ = with_app(|app| app.shelf.aim(app, group, usize::try_from(row).ok(), center)));

    data.on_app_another(|row| {
        with_app(|app| {
            if let Some(program) = app.apps.program(row as usize) {
                launch(&program);
            }
        });
    });
    data.on_app_scrolled(|row, by| {
        with_app(|app| {
            if let Some(hwnd) = app.apps.hwnd(row as usize) {
                app.mixer.nudge_app(app, hwnd, by as f32 * 0.04);
            }
        });
    });
    data.on_app_drag(|on| {
        with_app(|app| {
            app.hide_tooltip();
            app.apps.hold(on);
        });
    });
    data.on_app_moved(|from, to| {
        with_app(|app| app.apps.move_slot(from as usize, to as usize));
    });
    data.on_app_over(|row, at| {
        with_app(|app| app.board.mark(app, app.apps.program_at(row as usize).as_deref().filter(|_| at >= 0.0), at));
    });
    data.on_app_left(|row, at| {
        with_app(|app| match app.apps.program_at(row as usize) {
            Some(program) => folders::land(app, program, at),
            None => app.apps.hold(false),
        });
    });
    data.on_app_joined(|from, into| {
        with_app(|app| folders::join(app, from as usize, into as usize));
    });
    data.on_apps_more(|from, center| {
        with_app(|app| folders::open_rest(app, from as usize, center));
    });
    data.on_show_desktop(|| {
        with_app(|app| app.hide_tooltip());
        keys::shortcut(&[VK_LWIN, VK_D]);
    });
    data.on_desktop_hovered(|on| {
        with_app(|app| app.desktop_hovered(on));
    });
}

/// Barın hangi kenarda durduğunu arayüze söyler.
fn show_edge(ui: &Bar, edge: Edge) {
    ui.set_at_top(edge.is_near());
    Data::get(ui).set_upright(edge.is_upright());
}

impl App {
    fn files_changed(&self, config: Option<Config>) {
        if let Some(config) = config.filter(|config| *config != self.bar.config()) {
            let start = self.bar.config().start_with_windows != config.start_with_windows;
            // Dosyada elle yapılan değişiklik de geri alınabilsin, geri alırken ezilmesin.
            self.board.dress(&config);
            self.studio.config_changed(config, self.board.layout());
            show_edge(&self.ui, config.edge);
            self.bar.apply(config);
            self.twins.apply(self, config);
            self.sync_taskbar();
            self.sync_keys();
            self.sync_corner();
            self.tuck.sync(self);
            self.inbox.sync(self);
            // Saatin saniyesi açılıp kapanmış olabilir.
            self.tiles.second(self);
            if start {
                self.sync_autostart();
            }
            self.update_colors();
            if lang::differs(config.language) {
                restart::restart();
            }
        }
        self.board.reload();
        self.tiles.reload(self);
        self.tiles.notes.reload();
        self.tiles.update_note();
        self.cards.refresh_only(self, &[widgets::Card::Notes]);
        self.island.reload_todos();
        if self.profiles.reload() | self.scenes.reload() | self.shelf.reload() | self.snippets.reload() {
            self.tiles.show_profile(self);
            self.tiles.show_shelf(self);
            self.cards.refresh(self);
        }
    }

    /// Windows görev çubuğunu ayara ve bekçinin durumuna uydurur.
    fn sync_taskbar(&self) {
        if self.bar.config().hide_windows_taskbar && self.guarded.get() {
            if let Err(e) = taskbar::hide() {
                log(&format!("görev çubuğu gizlenemedi: {e}"));
            }
        } else {
            restore_taskbar();
        }
    }

    fn sync_corner(&self) {
        let width = corner_width(&self.bar.config());
        self.each_bar(|ui| ui.set_desktop_width(width));
        self.board.reserve(width);
    }

    fn sync_autostart(&self) {
        let on = self.bar.config().start_with_windows;
        catalog::worker(move || autostart::sync(on));
    }

    /// Kullanıcının elle değiştirebildiği dosyalardan birini açar.
    fn edit_file(&self, name: &str) {
        let path = self.config_path.with_file_name(name);
        if let Err(e) = std::process::Command::new("notepad.exe").arg(path).spawn() {
            log(&format!("dosya açılamadı: {e}"));
        }
    }

    fn sync_keys(&self) {
        let config = self.bar.config();
        keys::configure(config.replace_start, config.replace_alt_tab, config.replace_clipboard, config.replace_volume);
        if config.replace_clipboard {
            self.clips.recall();
        } else {
            self.clips.forget();
        }
        self.watch_clipboard();
    }

    /// Pano yalnızca kopyalananları kullanan bir şey varken dinlenir.
    fn watch_clipboard(&self) {
        let config = self.bar.config();
        self.bar.watch_clipboard(config.replace_clipboard || config.show_captures || self.board.shows(Kind::Copied));
    }

    fn copied(&self) {
        self.tiles.clipboard_changed(self);
        let config = self.bar.config();
        if !config.replace_clipboard && !config.show_captures {
            return;
        }
        catalog::worker(|| {
            let Some((copied, owner, turn)) = clipboard::read() else { return };
            on_app(move |app| {
                let config = app.bar.config();
                // Büyük bir resim sıkışırken kopyalanan yazı ondan önce gelebilir.
                let late = turn < app.last_copy.get();
                app.last_copy.set(app.last_copy.get().max(turn));
                if let clipboard::Copied::Picture(shot) = &copied
                    && config.show_captures
                    && capture::is_screenshot(&owner, (shot.width, shot.height))
                {
                    app.capture.show(app, shot.clone());
                }
                if config.replace_clipboard {
                    app.clips.add(copied, late);
                }
            });
        });
    }

    /// Klavyeyi almış bir pencere açık mı?
    fn has_open_box(&self) -> bool {
        self.search.is_open() || self.quick.is_open() || self.menu.is_open() || self.switcher.is_sticky() || self.clips.is_open() || self.island.holds_keyboard()
    }

    /// Bardan açılmış ne varsa kapatır. Klavye önce kullanıcının penceresine
    /// döner ki sıradaki açılan, kapanınca onu nereye vereceğini bilsin.
    fn close_popups(&self) {
        self.hide_tooltip();
        self.island.close();
        self.close_boxes(true);
    }

    /// Başka bir pencere öne geçmek üzere: kutular kapanır ama klavye eski
    /// pencereye dönmez, yoksa yeni pencere arkada kalırdı.
    fn make_way(&self) {
        self.island.forget_keyboard();
        self.close_boxes(false);
    }

    fn pressed(&self) {
        self.armed.set(self.has_open_box());
    }

    /// Tıklama açık kutuya kendisi dokunmadıysa, barın başka bir yerine
    /// tıklamak onu kapatır.
    fn released(&self) {
        if self.armed.replace(false) {
            self.close_popups();
        }
    }

    fn close_boxes(&self, give_back: bool) {
        self.armed.set(false);
        self.lens.close(give_back);
        self.switcher.dismiss(give_back);
        // Menü hızlı ayarların içinden de açılır, önce o kapanmalı.
        self.menu.close(give_back);
        self.quick.close(give_back);
        self.search.close(give_back);
        self.clips.close(give_back);
    }

    /// Bir sonraki dakikaya kurulur, arada çalışmaz.
    fn update_clock(&self) {
        let clock = system::clock();
        let long_date = long_date();
        // Gece yarısı geçtiyse "bugün" de değişti.
        if Data::get(self.island.panel()).get_long_date() != long_date {
            self.island.update_todos();
        }
        self.each_data(|data| show_clock(data, &clock.time, &long_date));
        self.island.update_sky();
        self.tiles.minute(self);
        self.clock_timer.start(TimerMode::SingleShot, clock.next, || {
            with_app(|app| app.update_clock());
        });
    }

    fn update_battery(&self) {
        let battery = system::battery();
        self.each_data(|data| show_battery(data, &battery));
        let before = self.charging.replace(Some(battery.charging));
        if battery.present && before.is_some_and(|before| before != battery.charging) {
            self.notice.show(self, News {
                glyph: if battery.charging { "\u{EBB5}" } else { "\u{E83F}" },
                name: if battery.charging { tr("Şarj oluyor") } else { tr("Pille çalışıyor") }.into(),
                detail: tr("Pil").into(),
                hue: 145.0,
                share: Some(battery.percent as f32 / 100.0),
                ..Default::default()
            });
        }
    }

    /// Bütün ekranlardaki barlar.
    fn each_bar(&self, set: impl Fn(&Bar)) {
        set(&self.ui);
        self.twins.each(|twin| set(&twin.ui));
    }

    /// Kullanıcının başında olduğu barın arayüzü.
    fn here_ui(&self, set: impl FnOnce(&Bar)) {
        match self.twins.seat() {
            Some(twin) => set(&twin.ui),
            None => set(&self.ui),
        }
    }

    /// Penceresi verilen barın başına geçer. Pencere bir bar değilse yerinde kalır.
    fn sit_at(&self, hwnd: HWND) -> bool {
        let name = self.twins.name_of(hwnd);
        let found = name.is_some() || hwnd == self.bar.hwnd();
        if found {
            self.twins.sit(self, name.as_deref());
        }
        found
    }

    /// Kullanıcının başında olduğu bar.
    fn here(&self) -> &'static AppBar {
        self.twins.seat().map_or(self.bar, |twin| twin.bar)
    }

    /// Aynı veriyi gösteren her pencereye yazar.
    fn each_data(&self, set: impl Fn(&Data)) {
        self.each_bar(|ui| set(&Data::get(ui)));
        set(&Data::get(self.island.panel()));
        set(&self.quick.data());
    }

    fn appearance_changed(&self) {
        self.appearance_timer.start(TimerMode::SingleShot, APPEARANCE_DELAY, || {
            with_app(|app| {
                app.update_colors();
                app.dress_bars(true);
                // Duvar kağıdı eskisinden yenisine yumuşakça geçer; geçiş bitince bir daha.
                app.settle_timer.start(TimerMode::SingleShot, WALLPAPER_SETTLES, || _ = with_app(|app| app.dress_bars(true)));
                app.tiles.levels_changed(app);
            });
        });
    }

    fn update_colors(&self) {
        // Seçilen tema hemen görünsün, duvar kağıdının tonu arkadan gelir.
        self.apply_colors();
        if self.bar.config().theme.follows_wallpaper() {
            catalog::worker(move || {
                let tone = appearance::from_wallpaper();
                on_app(move |app| {
                    app.tone.set(tone.unwrap_or_default());
                    app.apply_colors();
                });
            });
        }
    }

    /// Camlı stillerde barların arkasını hazırlar. `anew`: duvar kağıdı değişmiş olabilir.
    fn dress_bars(&self, anew: bool) {
        self.dress_bar(&self.ui, self.bar, anew);
        self.twins.each(|twin| self.dress_bar(&twin.ui, twin.bar, anew));
    }

    fn dress_bar(&self, ui: &Bar, bar: &AppBar, anew: bool) {
        let config = self.bar.config();
        let theme = Theme::get(ui);
        if !config.style.is_pane() {
            bar.slab.set(None);
            return theme.set_behind(Default::default());
        }
        let Some(monitor) = bar.monitor() else { return };
        let slab = glass::Slab { bar: bar.rect(), screen: monitor.area, upright: config.edge.is_upright(), style: config.style, light: theme.get_light(), scale: monitor.scale() };
        if bar.slab.replace(Some(slab)) == Some(slab) && !anew {
            return;
        }
        catalog::worker(move || {
            let picture = slab.paint();
            on_app(move |app| {
                let picture = picture.map(slint::Image::from_rgb8).unwrap_or_default();
                // Bu arada bar taşındıysa ya da başka stile geçildiyse eskisi konmaz.
                let wear = |ui: &Bar, bar: &AppBar| {
                    if bar.slab.get() != Some(slab) {
                        return;
                    }
                    let theme = Theme::get(ui);
                    theme.set_behind_x(0.0);
                    theme.set_behind_y(0.0);
                    theme.set_behind_width((slab.bar.right - slab.bar.left) as f32 / slab.scale);
                    theme.set_behind_height((slab.bar.bottom - slab.bar.top) as f32 / slab.scale);
                    theme.set_behind(picture.clone());
                };
                wear(&app.ui, app.bar);
                app.twins.each(|twin| wear(&twin.ui, twin.bar));
            });
        });
    }

    fn apply_colors(&self) {
        let config = self.bar.config();
        let colors = config.accent.apply(config.theme.colors(self.tone.get(), !quick::is_dark()));
        for theme in [
            Theme::get(&self.ui),
            Theme::get(&self.tooltip),
            Theme::get(&self.preview.ui),
            Theme::get(&self.lens.ui),
            Theme::get(&self.clips.ui),
            Theme::get(&self.capture.ui),
            Theme::get(&self.studio.ui),
            Theme::get(self.island.panel()),
            Theme::get(self.search.ui()),
            Theme::get(self.switcher.ui()),
            Theme::get(&self.quick.ui),
            Theme::get(&self.menu.ui),
            Theme::get(&self.notice.ui),
        ] {
            paint(theme, &config, colors);
        }
        self.twins.each(|twin| paint(Theme::get(&twin.ui), &config, colors));
        if let Some(welcome) = self.welcome.borrow().as_ref() {
            paint(Theme::get(&welcome.ui), &config, colors);
        }
        self.each_bar(|ui| dress(Theme::get(ui), &config, colors));
        self.dress_bars(false);
        // Klasik barın simgeleri Windows'unkiler gibi tek renktir.
        self.each_bar(|ui| Theme::get(ui).set_plain(config.surface.is_classic()));
        glass::set(config.theme.is_glass().then_some(colors.light));
        self.studio.sync(self);
    }

    /// Windows'un görev çubuğunu, dolayısıyla asıl tepsiyi kısa süre gösterir.
    /// Kullanıcı başka yere geçince bar geri gelir.
    fn peek_taskbar(&self) {
        if !self.bar.config().hide_windows_taskbar || self.peek_timer.running() {
            return;
        }
        self.close_popups();
        self.bar.step_aside(true);
        taskbar::peek();
        self.peek_timer.start(TimerMode::Repeated, PEEK_CHECK, || {
            with_app(|app| {
                if !taskbar::in_use() {
                    app.peek_timer.stop();
                    app.sync_taskbar();
                    app.bar.step_aside(false);
                }
            });
        });
    }

    fn desktop_hovered(&self, on: bool) {
        self.hide_tooltip();
        if on {
            self.tooltip_timer.start(TimerMode::SingleShot, TOOLTIP_DELAY, || {
                with_app(|app| {
                    app.show_label(tr("Masaüstünü göster").into(), app.bar_length());
                });
            });
        }
    }

    fn tile_hovered(&self, kind: Option<Kind>, center: f32) {
        self.hide_tooltip();
        let Some(kind) = kind else { return };
        self.tiles.center.set(center);
        self.tooltip_timer.start(TimerMode::SingleShot, TOOLTIP_DELAY, move || {
            with_app(|app| app.show_label(kind.info().hint.into(), center));
        });
    }

    fn app_hovered(&self, row: Option<usize>, center: f32) {
        let bar = self.here();
        bar.hovered.set(row);
        if row.is_some() {
            bar.hover_center.set(center);
            bar.hover_row.set(row.unwrap_or_default());
        }
        self.tooltip_timer.stop();
        self.hide_label();
        let Some(row) = row else { return self.preview.leave() };
        // Bir önizleme açıkken yandaki simgeninki beklemeden gelir.
        if self.preview.is_open() {
            return self.show_tooltip(row, center);
        }
        self.tooltip_timer.start(TimerMode::SingleShot, TOOLTIP_DELAY, move || {
            with_app(|app| app.show_tooltip(row, center));
        });
    }

    fn show_tooltip(&self, row: usize, center: f32) {
        if self.apps.hwnd(row).is_some_and(|hwnd| self.preview.show(self, hwnd, center)) {
            return;
        }
        self.preview.close();
        if let Some(title) = self.apps.title(row) {
            self.show_label(title, center);
        }
    }

    fn show_label(&self, label: slint::SharedString, center: f32) {
        let (bar, edge, scale) = (self.here().rect(), self.here().config().edge, self.scale());
        let x = match edge {
            Edge::Left => bar.right,
            Edge::Right => bar.left,
            _ => bar.left + (center * scale) as i32,
        };
        self.show_label_at(label, x, self.beside_middle(center, (0.0, LABEL), 4.0).y);
    }

    /// `x` etiketin ortası, `top` üst kenarı; ikisi de ekranda fiziksel piksel.
    fn show_label_at(&self, label: slint::SharedString, x: i32, top: i32) {
        let (bar, edge, scale) = (self.here().rect(), self.here().config().edge, self.scale());
        let (left, width) = if edge.is_upright() {
            // Etiket barın üstüne taşmaz.
            let screen = self.here().monitor().map_or(bar, |m| m.area);
            let (from, to) = if edge == Edge::Left { (bar.right, screen.right) } else { (screen.left, bar.left) };
            let width = ((LABEL_ROOM * scale) as i32).min(to - from);
            ((x - width / 2).min(to - width).max(from), LABEL_ROOM.min((to - from) as f32 / scale))
        } else {
            (bar.left, self.bar_length())
        };
        // Pencere başlıklarında satır sonu olabilir.
        self.tooltip.set_label(matching::one_line(&label).into());
        self.tooltip.set_anchor((x - left) as f32 / scale);
        self.tooltip.set_board_width(width);
        popup::place(self.tooltip_hwnd, left, top);
        // Bazı bilgisayarlarda saydam pencerenin boş yeri de açık bir şerit gibi görünüyor.
        let scale = self.tooltip.window().scale_factor();
        let (x, width) = (self.tooltip.get_label_x() * scale, self.tooltip.get_label_width() * scale);
        popup::clip_round(self.tooltip_hwnd, x.floor() as i32 - 1, (4.0 * scale).floor() as i32 - 1, width.ceil() as i32 + 3, (28.0 * scale).ceil() as i32 + 3);
        popup::show_quietly(self.tooltip_hwnd);
        if let Err(e) = self.tooltip.show() {
            log(&format!("etiket gösterilemedi: {e}"));
        }
    }

    /// Tekerlekle değişen ses ya da parlaklık, farenin altındaki widget'ın yanında.
    fn show_level(&self, glyph: &str, level: f32) {
        self.show_level_at(glyph, level, self.tiles.center.get());
    }

    /// Bilgisayarın sesi adada görünür; ada yoksa barın yanında.
    fn show_volume(&self, glyph: &str, level: f32) {
        if !self.live.level(self, glyph, level) {
            let center = self.board.center_of(Kind::Island).unwrap_or(self.bar_length() / 2.0);
            self.show_level_at(glyph, level, center);
        }
    }

    /// Simgesinin üstünde tekerlek çevrilen uygulamanın sesi; `None` ise sesi yok.
    fn show_app_level(&self, level: Option<(&str, f32)>) {
        self.hide_tooltip();
        let center = self.here().hover_center.get();
        match level {
            Some((glyph, level)) => self.show_level_at(glyph, level, center),
            None => {
                self.show_label(tr("Bu uygulama ses çıkarmıyor").into(), center);
                self.tooltip_timer.start(TimerMode::SingleShot, LEVEL_SHOWN, || _ = with_app(App::hide_tooltip));
            }
        }
    }

    fn show_level_at(&self, glyph: &str, level: f32, center: f32) {
        self.tooltip.set_glyph(glyph.into());
        self.tooltip.set_level(level);
        self.show_label(trf!("%{}", format_args!("{:.0}", level * 100.0)).into(), center);
        self.tooltip_timer.start(TimerMode::SingleShot, LEVEL_SHOWN, || {
            with_app(App::hide_tooltip);
        });
    }

    fn hide_tooltip(&self) {
        self.tooltip_timer.stop();
        self.hide_label();
        self.preview.close();
    }

    fn hide_label(&self) {
        let _ = self.tooltip.hide();
        self.tooltip.set_level(-1.0);
    }

    fn scale(&self) -> f32 {
        self.twins.seat().map_or(self.ui.window().scale_factor(), |twin| twin.ui.window().scale_factor())
    }

    /// Barın boyu, mantıksal piksel: yatayken eni, dikken yüksekliği.
    fn bar_length(&self) -> f32 {
        self.here().length() as f32 / self.scale()
    }

    /// `size` boyundaki pencere, barın yanında kalan yerden büyükse küçülür.
    fn fit(&self, (width, height): (f32, f32), gap: f32) -> (f32, f32) {
        let (bar, scale) = (self.here(), self.scale());
        let Some(screen) = bar.monitor().map(|m| m.area) else { return (width, height) };
        let (wide, tall) = geometry::room(screen, bar.rect(), bar.config().edge, (gap * scale) as i32);
        (width.min((wide as f32 / scale).floor()), height.min((tall as f32 / scale).floor()))
    }

    /// Widget'ın yanında açılan `size` boyunda bir pencerenin yeri. Ölçüler
    /// mantıksal piksel, `center` bar boyunca.
    fn beside(&self, center: f32, size: (f32, f32), gap: f32) -> Spot {
        self.place_beside(center, size, gap, gap, Some(REACH))
    }

    /// Dik barda ortası widget'ın hizasında durur.
    fn beside_middle(&self, center: f32, size: (f32, f32), gap: f32) -> Spot {
        self.place_beside(center, size, gap, gap, None)
    }

    fn place_beside(&self, center: f32, (width, height): (f32, f32), gap: f32, margin: f32, reach: Option<f32>) -> Spot {
        let px = |v: f32| (v * self.scale()) as i32;
        let (bar, edge) = (self.here(), self.here().config().edge);
        let mut spot = geometry::beside(bar.rect(), edge, px(center), (px(width), px(height)), px(gap), px(margin), reach.map(px));
        if let Some(screen) = bar.monitor().filter(|_| edge.is_upright()).map(|m| m.area) {
            // Küçük ekranda sığmayan pencere dışarı taşmak yerine barın üstüne biner.
            spot.x = spot.x.min(screen.right - px(width)).max(screen.left);
        }
        spot
    }

    fn set_editing(&self, editing: bool) {
        if editing && self.bar.editing.get() {
            // Yalnızca sayfa değişti; geri alma adımları dursun.
            return self.close_popups();
        }
        // Düzenleme asıl barda yapılır.
        self.twins.sit(self, None);
        self.bar.editing.set(editing);
        self.ui.set_editing(editing);
        self.tiles.editing_changed(editing);
        self.close_popups();
        if !editing {
            return self.studio.closed();
        }
        self.studio.opened(self);
        if let Err(e) = self.studio.ui.show() {
            log(&format!("düzenleme ekranı açılamadı: {e}"));
        }
    }

    /// Bar, Slint'in haberi olarak gizlenir: yalnızca Windows'tan gizlenirse Slint
    /// görünmeyen pencereyi ekran hızında çizmeye uğraşır.
    fn show_bar(&self) -> Result<(), slint::PlatformError> {
        if self.bar.is_hidden() { self.ui.hide() } else { self.ui.show() }
    }

    /// Ekranlardan birini tam ekran bir oyun ya da film kaplıyor.
    fn is_covered(&self) -> bool {
        let mut covered = self.bar.is_fullscreen();
        self.twins.each(|twin| covered |= twin.bar.is_fullscreen());
        covered
    }

    /// Barların hiçbirini kimse göremiyor. Bir ekranda oyun açıkken ötekindeki
    /// bar yaşamaya devam eder.
    fn is_asleep(&self) -> bool {
        let mut seen = false;
        self.twins.each(|twin| seen |= !twin.bar.is_hidden());
        self.bar.is_away() || self.bar.is_asleep() && !seen
    }

    /// Kimse görmüyorken barda hiçbir şey kıpırdamasın.
    fn sync_sleep(&self) {
        let away = self.bar.is_away();
        Data::get(&self.ui).set_asleep(self.bar.is_asleep());
        self.twins.each(|twin| Data::get(&twin.ui).set_asleep(away || twin.bar.is_hidden()));
        let (asleep, panel, quick) = (self.is_asleep(), Data::get(self.island.panel()), self.quick.data());
        if panel.get_asleep() == asleep {
            return;
        }
        panel.set_asleep(asleep);
        quick.set_asleep(asleep);
        if !asleep {
            // Uykuda atlanan işler bir kez yapılır.
            self.tiles.minute(self);
            self.island.update_position();
        }
        self.facts.sync(self);
        self.tiles.second(self);
    }

    /// Barın görünürlüğü değişti; açık kutular yerinde kalır.
    fn shown_changed(&self) {
        if let Err(e) = self.show_bar() {
            log(&format!("bar gösterilemedi: {e}"));
        }
        self.twins.show();
        self.sync_sleep();
    }

    fn bar_moved(&self) {
        self.shown_changed();
        self.dress_bars(false);
        self.tuck.sync(self);
        self.close_popups();
        self.tiles.sync(self);
        if self.bar.editing.get() {
            if self.bar.is_fullscreen() {
                self.set_editing(false);
            } else {
                self.studio.place(self);
            }
        }
    }
}

/// Bir pencerenin renklerini ve barın biçimini ayarlar.
fn paint(theme: Theme<'_>, config: &Config, colors: palette::Colors) {
    let color = |[r, g, b]: [u8; 3]| slint::Color::from_rgb_u8(r, g, b);
    let [text, display, icons] = themes::fonts();
    theme.set_font(text.into());
    theme.set_display(display.into());
    theme.set_icons(icons.into());
    theme.set_light(colors.light);
    theme.set_board(color(colors.board));
    theme.set_panel(color(colors.panel));
    theme.set_accent(color(colors.accent));
    theme.set_on_accent(color(colors.on_accent));
    theme.on_logo(|glyph| logos::of(&glyph));
    let [second, twin] = colors.other.unwrap_or([colors.panel, colors.accent]);
    theme.set_duo(colors.other.is_some());
    theme.set_second(color(second));
    theme.set_twin(color(twin));
    theme.set_colorful(config.widget_colors);
    // Widget'lar bardan 4'er nokta içeride durur.
    theme.set_corner(config.shape.radius(config.thickness() as f32 - 8.0));
    theme.set_solid(config.solid as f32 / 100.0);
    theme.set_strip(matches!(config.surface, themes::Surface::Strip | themes::Surface::Classic));
    theme.set_glass(config.theme.is_glass());
    theme.set_veil(glass::veil(config.solid));
    theme.set_snow(config.snow);
    theme.set_still(config.is_still());
    theme.set_haze(glass::haze(config.solid));
    theme.set_bare(config.surface == themes::Surface::Bare);
}

/// Barın hazır görünüşü; yalnızca barlara uygulanır, açılan pencereler temada kalır.
fn dress(theme: Theme<'_>, config: &Config, colors: palette::Colors) {
    use themes::Style;
    let style = config.style;
    let clear = matches!(style, Style::Mirror | Style::Clear);
    theme.set_mirror(style == Style::Mirror);
    theme.set_floating(style == Style::Windows);
    if style == Style::Own {
        return;
    }
    theme.set_strip(matches!(style, Style::Flat | Style::Windows));
    theme.set_bare(clear);
    theme.set_glass(!matches!(style, Style::Windows));
    // Duvar kağıdı okunamazsa zemin biraz daha dolu olur; kristalde arkası hep nettir.
    theme.set_haze(if style == Style::Crystal { 0.16 } else { 0.55 });
    if style == Style::Windows {
        // Windows'un kendi çubuğunun rengi; açık mı koyu mu olduğunu da o söyler.
        let light = !quick::is_dark();
        let colors = if light == colors.light { colors } else { config.accent.apply(if light { themes::Theme::Cloud } else { themes::Theme::Graphite }.colors(Default::default(), light)) };
        let grey = if light { 238 } else { 30 };
        let color = |[r, g, b]: [u8; 3]| slint::Color::from_rgb_u8(r, g, b);
        theme.set_light(light);
        theme.set_duo(false);
        theme.set_panel(color([grey, grey, grey + 2]));
        theme.set_accent(color(colors.accent));
        theme.set_on_accent(color(colors.on_accent));
        theme.set_solid(1.0);
    }
}

/// Klavye kancasının yakaladıkları.
fn on_key(action: keys::Action) {
    with_app(|app| match action {
        keys::Action::Start => {
            app.twins.sit_by_pointer(app);
            tuck::reveal(app, app.here());
            app.search.toggle(app, true);
        }
        keys::Action::Clips => {
            app.twins.sit_by_pointer(app);
            tuck::reveal(app, app.here());
            app.clips.toggle(app);
        }
        keys::Action::Emoji => {
            app.twins.sit_by_pointer(app);
            tuck::reveal(app, app.here());
            app.clips.toggle_emoji(app);
        }
        keys::Action::Volume(0) => app.quick.mute_by_key(app),
        keys::Action::Volume(by) => app.quick.change_volume(app, audio::Device::Speaker, by as f32 * 0.02),
        keys::Action::App(row) => match app.apps.folder(row) {
            Some(folder) => {
                app.close_popups();
                app.twins.sit_by_pointer(app);
                folders::open(app, &folder);
            }
            None => {
                app.make_way();
                app.apps.click(row);
            }
        },
        _ => app.switcher.key(app, action),
    });
}

/// Dosya, klasör, program veya `ms-settings:` gibi bir adres açar.
fn launch(what: &str) {
    with_app(App::make_way);
    search::open(what, false);
}

fn lock() {
    if let Err(e) = unsafe { windows::Win32::System::Shutdown::LockWorkStation() } {
        log(&format!("bilgisayar kilitlenemedi: {e}"));
    }
}

fn restore_taskbar() {
    if let Err(e) = taskbar::restore() {
        log(&format!("görev çubuğu geri getirilemedi: {e}"));
    }
}

fn change_config(app: &App, change: impl FnOnce(&mut Config)) {
    let path = &app.config_path;
    // Dosya elle bozulduysa çalışan ayarlar yazılır, bozuk hali yanında durur.
    let mut config = Config::load(path).unwrap_or_else(|_| {
        config::set_aside(path);
        app.bar.config()
    });
    change(&mut config);
    if let Err(e) = config.save(path) {
        log(&format!("ayar kaydedilemedi: {e}"));
    }
    app.board.dress(&config);
    app.studio.config_changed(config, app.board.layout());
}

/// Bar penceresinden gelen olaylar. Menü yalnızca ayar dosyasını değiştirir;
/// barı dosya izleyicisi taşır. Böylece menü ve elle düzenleme aynı yoldan geçer.
fn on_event(event: Event) {
    if matches!(event, Event::SessionEnding) {
        restore_taskbar();
        screen::restore();
        _ = with_app(|app| app.usage.close(app));
        return;
    }
    with_app(|app| match event {
        Event::Menu => {
            app.twins.sit(app, None);
            menu::open_for_pointer(app);
        }
        Event::Appearance => app.appearance_changed(),
        Event::ShellRestarted => {
            app.sync_taskbar();
            // Bar Windows'un görev çubuğundan önce açıldıysa tepsi daha dinlenmiyordur.
            app.tiles.sync_tray(app);
        }
        Event::Copied => app.copied(),
        Event::Pressed => {
            app.twins.sit(app, None);
            app.pressed();
            app.board.press(app);
        }
        Event::Released => app.released(),
        Event::Pointer => {
            if app.bar.has_pointer() {
                app.twins.sit(app, None);
            }
            app.facts.pointer_moved(app);
        }
        Event::Screens => app.twins.sync(app),
        Event::TimeOrPower => {
            app.update_clock();
            app.update_battery();
            app.quick.refresh(app);
            if Theme::get(&app.ui).get_still() != app.bar.config().is_still() {
                app.apply_colors();
            }
            app.facts.sync(app);
            screen::refresh_warm();
        }
        Event::Moved => app.bar_moved(),
        Event::Sleep => app.sync_sleep(),
        Event::SessionEnding => {}
    });
}
