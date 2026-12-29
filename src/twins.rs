//! Öteki ekranlardaki barlar. Asıl bar birincil ekrandadır; kardeşleri onun
//! widget'larını ve verilerini kendi enlerine göre dizilmiş olarak gösterir.
//! Tek ekranlı bilgisayarda hiçbiri kurulmaz.

use std::cell::{Cell, RefCell};
use std::error::Error;
use std::rc::Rc;

use slint::{ComponentHandle, Global};

use crate::appbar::{AppBar, Event};
use crate::board::Face;
use crate::config::Config;
use crate::monitors::{self, Monitor};
use crate::{App, Bar, Data, menu, popup, with_app};

/// Denemede birincil ekranın öteki kenarı ikinci bir ekran sayılır; adının
/// sonundaki bu işaret gerçek bir ekran adında geçemez.
pub const PRETEND: char = '+';

pub struct Twin {
    name: String,
    pub ui: Bar,
    pub bar: &'static AppBar,
    pub face: Rc<Face>,
}

#[derive(Default)]
pub struct Twins {
    list: RefCell<Vec<Rc<Twin>>>,
    /// Kullanıcının başında olduğu bar; boşsa asıl bar.
    seat: RefCell<Option<Rc<Twin>>>,
    /// Kurulmakta olanlar; ekran haberleri art arda gelir.
    making: RefCell<Vec<String>>,
    /// Kurulum sürerken yeni haber geldi.
    again: Cell<bool>,
}

impl Drop for Twin {
    fn drop(&mut self) {
        self.bar.hiding.forget();
        self.bar.remove();
        let _ = self.ui.hide();
    }
}

/// Bar kurulması gereken ekranlar.
fn wanted(config: &Config, all: &[Monitor]) -> Vec<String> {
    if !config.every_screen {
        return Vec::new();
    }
    let primary = all.iter().find(|m| m.primary);
    let pretend = primary.filter(|_| crate::autostart::testing() && std::env::var_os("MWT_TWIN").is_some());
    // Görüntüyü yineleyen ekranlar Windows'ta zaten tek ekrandır.
    let others = all.iter().filter(|m| !m.primary).map(|m| m.name.clone());
    others.chain(pretend.map(|m| format!("{}{PRETEND}", m.name))).collect()
}

fn config_of(name: &str, config: Config) -> Config {
    if name.ends_with(PRETEND) { Config { edge: config.edge.opposite(), ..config } } else { config }
}

impl Twins {
    pub fn each(&self, mut action: impl FnMut(&Twin)) {
        // Kopya listeyle: iş sırasında bir ekran çıkarılabilir.
        let list = self.list.borrow().clone();
        list.iter().for_each(|twin| action(twin));
    }

    pub fn seat(&self) -> Option<Rc<Twin>> {
        self.seat.borrow().clone()
    }

    /// Kullanıcı başka bir barın başına geçti; öncekinden açılanlar kapanır.
    pub fn sit(&self, app: &App, name: Option<&str>) {
        let now = self.seat.borrow().as_ref().map(|t| t.name.clone());
        if now.as_deref() == name {
            return;
        }
        app.close_popups();
        let twin = self.list.borrow().iter().find(|t| Some(t.name.as_str()) == name).cloned();
        app.board.set_here(twin.as_ref().map(|t| t.face.clone()));
        self.seat.replace(twin);
    }

    /// Penceresi verilen barın ekranı; asıl barınki boştur.
    pub fn name_of(&self, hwnd: windows::Win32::Foundation::HWND) -> Option<String> {
        self.list.borrow().iter().find(|t| t.bar.hwnd() == hwnd).map(|t| t.name.clone())
    }

    /// Klavyeyle açılanlar farenin olduğu ekranda açılır.
    pub fn sit_by_pointer(&self, app: &App) {
        if self.list.borrow().is_empty() {
            return;
        }
        let mut at = Default::default();
        let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut at) };
        let name = monitors::at(at).name;
        let known = self.list.borrow().iter().any(|t| t.name == name);
        self.sit(app, known.then_some(name.as_str()));
    }

    /// Ekran takıldı, çıkarıldı ya da ayar değişti.
    pub fn sync(&self, app: &App) {
        let wanted = wanted(&app.bar.config(), &monitors::all());
        let gone = self.seat.borrow().as_ref().is_some_and(|t| !wanted.contains(&t.name));
        if gone {
            self.sit(app, None);
        }
        let (keep, leave): (Vec<_>, Vec<_>) = self.list.take().into_iter().partition(|t| wanted.contains(&t.name));
        self.list.replace(keep);
        if !leave.is_empty() {
            app.board.set_faces(self.faces());
        }
        drop(leave);
        for name in wanted {
            if self.list.borrow().iter().any(|t| t.name == name) {
                continue;
            }
            if self.making.borrow().contains(&name) {
                self.again.set(true);
                continue;
            }
            self.making.borrow_mut().push(name.clone());
            let asked = name.clone();
            let made = slint::spawn_local(async move {
                let twin = Twin::new(&name).await;
                with_app(|app| app.twins.arrived(app, &name, twin));
            });
            if let Err(e) = made {
                self.making.borrow_mut().retain(|n| *n != asked);
                crate::log(&format!("öteki ekrandaki bar açılamadı: {e}"));
            }
        }
    }

    fn faces(&self) -> Vec<Rc<Face>> {
        self.list.borrow().iter().map(|t| t.face.clone()).collect()
    }

    fn arrived(&self, app: &App, name: &str, twin: Result<Twin, Box<dyn Error>>) {
        self.making.borrow_mut().retain(|n| n != name);
        // Kurulurken ekran çıkarılmış ya da ayar kapatılmış olabilir.
        let still = wanted(&app.bar.config(), &monitors::all()).iter().any(|n| n == name);
        match twin {
            Ok(_) if !still => {}
            Ok(twin) => {
                copy(&Data::get(&app.ui), &Data::get(&twin.ui));
                self.list.borrow_mut().push(Rc::new(twin));
                app.board.set_faces(self.faces());
                app.apply_colors();
                self.show();
                app.sync_sleep();
                app.tuck.sync(app);
            }
            Err(e) => crate::log(&format!("öteki ekrandaki bar açılamadı: {e}")),
        }
        if self.again.take() {
            self.sync(app);
        }
    }

    /// Nokta barlardan birinin üstünde mi?
    pub fn covers(&self, x: i32, y: i32) -> bool {
        self.list.borrow().iter().any(|twin| twin.bar.rect().contains(x, y))
    }

    /// Ayar değişti.
    pub fn apply(&self, app: &App, config: Config) {
        self.sync(app);
        self.each(|twin| {
            let config = config_of(&twin.name, config);
            crate::show_edge(&twin.ui, config.edge);
            twin.bar.apply(config);
        });
    }

    /// Asıl bar gibi, yalnızca görünmesi gerekenler çizilir.
    pub fn show(&self) {
        self.each(|twin| {
            let done = if twin.bar.is_hidden() { twin.ui.hide() } else { twin.ui.show() };
            if let Err(e) = done {
                crate::log(&format!("öteki ekrandaki bar gösterilemedi: {e}"));
            }
        });
    }

    fn on_event(&self, app: &App, name: &str, event: Event) {
        match event {
            Event::Moved => {
                self.show();
                app.sync_sleep();
                app.tuck.sync(app);
                if self.seat.borrow().as_ref().is_some_and(|t| t.name == name) {
                    app.close_popups();
                }
                app.board.refresh();
            }
            Event::Pointer => {
                let over = self.list.borrow().iter().any(|t| t.name == name && t.bar.has_pointer());
                if over {
                    self.sit(app, Some(name));
                }
                app.facts.pointer_moved(app);
            }
            Event::Menu => {
                self.sit(app, Some(name));
                menu::open_for_pointer(app);
            }
            Event::Pressed => {
                self.sit(app, Some(name));
                app.pressed();
            }
            Event::Released => app.released(),
            // Bunları asıl bar da duyar.
            _ => {}
        }
    }
}

impl Twin {
    async fn new(name: &str) -> Result<Self, Box<dyn Error>> {
        let config = with_app(|app| app.bar.config()).unwrap_or_default();
        let config = config_of(name, config);
        let ui = Bar::new()?;
        ui.global::<crate::Resize>().on_at(crate::icon::sized);
        crate::show_edge(&ui, config.edge);
        let hwnd = popup::hwnd(ui.window()).await?;
        // winit her pencerede bunu yeniden ister.
        crate::keys::stop_raw_input();
        let from = name.to_owned();
        let bar = AppBar::attach_beside(hwnd, config, name, Box::new(move |event| _ = with_app(|app| app.twins.on_event(app, &from, event))));
        crate::shelf::accept(hwnd);
        let data = Data::get(&ui);
        crate::connect(&data);
        with_app(|app| {
            app.tiles.connect(&data);
            crate::island::connect_media(&data);
            crate::island::connect_hover(&data);
            ui.set_desktop_width(app.ui.get_desktop_width());
        });
        let face = Face::new(&ui, || _ = with_app(|app| app.board.refresh()));
        Ok(Self { name: name.to_owned(), ui, bar, face })
    }
}

/// Verilerin o anki hali; sonraki değişiklikler her bara ayrı ayrı yazılır.
/// `apps-max-width` barın boyuna, `upright` yerine, `files-at`
/// farenin hangi barda olduğuna bağlıdır; onlar ayrıca verilir.
macro_rules! copied {
    ($($get:ident $set:ident),* $(,)?) => {
        fn copy(from: &Data, to: &Data) {
            $(to.$set(from.$get());)*
        }
        #[cfg(test)]
        const COPIED: &[&str] = &[$(stringify!($get)),*];
    };
}

copied! {
    get_flash set_flash,
    get_apps set_apps,
    get_side_apps set_side_apps,
    get_files_over set_files_over,
    get_asleep set_asleep,
    get_tiles set_tiles,
    get_widget_names set_widget_names,
    get_cpu_history set_cpu_history,
    get_hours set_hours,
    get_time set_time,
    get_long_date set_long_date,
    get_hour set_hour,
    get_minute set_minute,
    get_second set_second,
    get_sun set_sun,
    get_night set_night,
    get_greeting set_greeting,
    get_day_note set_day_note,
    get_network_glyph set_network_glyph,
    get_volume_glyph set_volume_glyph,
    get_battery_present set_battery_present,
    get_battery_charging set_battery_charging,
    get_battery_percent set_battery_percent,
    get_media_active set_media_active,
    get_media_playing set_media_playing,
    get_media_can_next set_media_can_next,
    get_media_can_previous set_media_can_previous,
    get_media_title set_media_title,
    get_media_artist set_media_artist,
    get_media_cover set_media_cover,
    get_media_record set_media_record,
    get_media_hue set_media_hue,
    get_media_progress set_media_progress,
    get_media_position set_media_position,
    get_media_length set_media_length,
    get_media_has_volume set_media_has_volume,
    get_media_volume set_media_volume,
    get_media_muted set_media_muted,
    get_media_volume_glyph set_media_volume_glyph,
    get_timer_kind set_timer_kind,
    get_alarm_text set_alarm_text,
    get_timer_active set_timer_active,
    get_timer_running set_timer_running,
    get_timer_over set_timer_over,
    get_timer_text set_timer_text,
    get_timer_progress set_timer_progress,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_bar_starts_with_everything_the_first_one_shows() {
        let source = include_str!("../ui/data.slint");
        let global = &source[source.find("export global Data").unwrap()..source.find("export component Equalizer").unwrap()];
        for line in global.lines().filter(|l| l.trim_start().starts_with("in property")) {
            let name = line.split('>').next_back().unwrap().split([';', ':']).next().unwrap().trim().replace('-', "_");
            assert!(["apps_max_width", "upright", "files_at"].contains(&name.as_str()) || COPIED.contains(&format!("get_{name}").as_str()), "{name}");
        }
    }

    #[test]
    fn only_the_other_screens_get_a_bar() {
        let screen = |name: &str, primary| Monitor { name: name.into(), primary, ..Default::default() };
        let all = [screen("A", false), screen("B", true), screen("C", false)];
        assert_eq!(wanted(&Config::default(), &all), ["A", "C"]);
        assert!(wanted(&Config::default(), &all[1..2]).is_empty());
        assert!(wanted(&Config { every_screen: false, ..Config::default() }, &all).is_empty());
    }
}
