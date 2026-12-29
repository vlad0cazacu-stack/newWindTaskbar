//! İlk açılış. mWT, Windows'un tuşlarını ve görev çubuğunu sormadan devralmaz.

use std::error::Error;
use std::rc::Rc;

use slint::{ComponentHandle, Model, VecModel};
use windows::Win32::Foundation::HWND;

use crate::config::Config;
use crate::studio::{SWITCHES, switch_card};
use crate::{App, SwitchCard, Welcome, change_config, popup};

const SIZE: (f32, f32) = (460.0, 494.0);
/// Sorulanların `SWITCHES` içindeki yerleri: görev çubuğu, Win, Alt+Tab, Win+V, açılış.
const ASKED: [usize; 5] = [0, 2, 3, 10, 8];

pub struct WelcomeBox {
    pub ui: Welcome,
    hwnd: HWND,
    cards: Rc<VecModel<SwitchCard>>,
}

/// Seçilenler ayara geçer; sorulmayanlar varsayılan hallerinde kalır.
fn settle(config: &mut Config, chosen: &[bool]) {
    config.trial = false;
    let Config { show_captures, replace_volume, show_news, .. } = Config::default();
    *config = Config { show_captures, replace_volume, show_news, ..*config };
    for (at, want) in ASKED.into_iter().zip(chosen) {
        let (.., on, flip) = SWITCHES[at];
        if on(config) != *want {
            flip(config);
        }
    }
}

impl WelcomeBox {
    pub async fn new() -> Result<Self, Box<dyn Error>> {
        let ui = Welcome::new()?;
        ui.global::<crate::Resize>().on_at(crate::icon::sized);
        let hwnd = popup::hwnd(ui.window()).await?;
        popup::prepare(hwnd, false);
        crate::glass::watch(hwnd, &ui);
        let cards = Rc::new(VecModel::from_iter(ASKED.map(|at| switch_card(&SWITCHES[at], &Config::default()))));
        ui.set_switches(cards.clone().into());
        let model = cards.clone();
        ui.on_flip(move |row| {
            if let Some(card) = model.row_data(row as usize) {
                model.set_row_data(row as usize, SwitchCard { on: !card.on, ..card });
            }
        });
        // Pencere kendi tıklamasının içindeyken bırakılmasın.
        ui.on_done(|| crate::on_app(finish));
        ui.on_try_out(|| crate::on_app(try_out));
        Ok(Self { ui, hwnd, cards })
    }

    pub fn show(&self, app: &App) {
        let scale = app.scale();
        let (width, height) = fit!(app, self.ui, SIZE, 10.0);
        if let Some(area) = app.bar.monitor().map(|m| m.area) {
            let middle = |from: i32, to: i32, size: f32| (from + to - (size * scale) as i32) / 2;
            popup::place(self.hwnd, middle(area.left, area.right, width), middle(area.top, area.bottom, height));
        }
        if let Err(e) = self.ui.show() {
            crate::log(&format!("karşılama açılamadı: {e}"));
        }
    }
}

fn finish(app: &App) {
    let Some(welcome) = app.welcome.take() else { return };
    let _ = welcome.ui.hide();
    let chosen: Vec<bool> = welcome.cards.iter().map(|card| card.on).collect();
    change_config(app, |config| settle(config, &chosen));
}

/// Windows'un hiçbir işi devralınmaz; bir sonraki açılışta yine sorulur.
fn hand_back(config: &mut Config) {
    // Önceki denemede açılmış olanlar da bırakılır; tema gibi seçimler kalır.
    let Config { hide_windows_taskbar, replace_start, replace_alt_tab, replace_clipboard, show_captures, replace_volume, show_news, start_with_windows, .. } = Config::untouched();
    *config = Config { trial: true, hide_windows_taskbar, replace_start, replace_alt_tab, replace_clipboard, show_captures, replace_volume, show_news, start_with_windows, ..*config };
}

fn try_out(app: &App) {
    let Some(welcome) = app.welcome.take() else { return };
    let _ = welcome.ui.hide();
    change_config(app, hand_back);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_taken_over_before_the_answer() {
        let config = Config::untouched();
        assert!(ASKED.iter().all(|at| !SWITCHES[*at].3(&config)));
        assert!(!config.show_captures);
    }

    #[test]
    fn answers_become_settings() {
        let mut all = Config::untouched();
        settle(&mut all, &[true; 5]);
        assert_eq!(all, Config::default());
        let mut again = Config { height: 60, ..Config::default() };
        hand_back(&mut again);
        assert_eq!(again, Config { height: 60, trial: true, ..Config::untouched() });
        settle(&mut again, &[true; 5]);
        assert_eq!(again, Config { height: 60, ..Config::default() });
        let mut some = Config::untouched();
        settle(&mut some, &[false, true, false, false, false]);
        assert_eq!(some, Config { hide_windows_taskbar: false, replace_alt_tab: false, replace_clipboard: false, start_with_windows: false, ..Config::default() });
    }
}
