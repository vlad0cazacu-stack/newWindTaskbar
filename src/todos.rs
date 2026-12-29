//! Yapılacaklar listesi: `%USERPROFILE%\.mwt\todos.toml`.

use std::path::{Path, PathBuf};
use std::io;

use serde::{Deserialize, Serialize};

use crate::calendar::Date;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Todo {
    pub text: String,
    #[serde(default)]
    pub done: bool,
    /// "2026-12-24" biçiminde gün, yoksa tarihsiz.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub day: Option<String>,
    /// "14:30" biçiminde saat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<String>,
    /// Çanı kapalı: saati gelince haber verilmez.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub quiet: bool,
}

/// Saat gece yarısından beri dakika olarak.
fn minutes(text: &str) -> Option<u32> {
    let (hour, minute) = text.split_once(':')?;
    if minute.len() != 2 || ![hour, minute].iter().all(|t| t.bytes().all(|b| b.is_ascii_digit())) {
        return None;
    }
    let (hour, minute): (u32, u32) = (hour.parse().ok()?, minute.parse().ok()?);
    (hour < 24 && minute < 60).then_some(hour * 60 + minute)
}

impl Todo {
    pub fn date(&self) -> Option<Date> {
        self.day.as_deref().and_then(Date::parse)
    }

    pub fn minute(&self) -> Option<u32> {
        self.time.as_deref().and_then(minutes)
    }
}

#[derive(Default, Serialize, Deserialize)]
struct File {
    #[serde(default)]
    todo: Vec<Todo>,
}

pub struct Todos {
    path: PathBuf,
    items: Vec<Todo>,
    /// Dosya açılamadı; okunana kadar üstüne yazılmaz.
    locked: bool,
}

impl Todos {
    pub fn load(path: PathBuf) -> Self {
        let text = crate::config::read_at_start(&path);
        let locked = text.as_ref().is_err_and(|e| {
            crate::log(&format!("yapılacaklar açılamadı, yeniden denenecek: {e}"));
            true
        });
        let items = parse(&text.ok().flatten().unwrap_or_default()).unwrap_or_else(|e| {
            crate::log(&format!("yapılacaklar okunamadı: {e}"));
            // Bozuk dosyanın üstüne yazıp içindekileri kaybetme.
            crate::config::set_aside(&path);
            Vec::new()
        });
        Self { path, items, locked }
    }

    /// Dosya dışarıdan değiştiyse `true`.
    pub fn reload(&mut self) -> bool {
        let Ok(items) = read(&self.path) else { return false };
        self.locked = false;
        let changed = items != self.items;
        self.items = items;
        changed
    }

    pub fn items(&self) -> &[Todo] {
        &self.items
    }

    /// Yazıdaki gün ve saat anlaşılır; gün yazılmamışsa `day`.
    pub fn add(&mut self, text: &str, day: Option<Date>) {
        let found = crate::when::read(text, Date::today(), crate::almanac::minute_of_day());
        if !found.text.is_empty() {
            let time = found.minute.map(|m| format!("{:02}:{:02}", m / 60, m % 60));
            // Saati olan işin günü de olur.
            let day = found.day.or(day).or(time.is_some().then(Date::today));
            self.items.push(Todo { text: found.text, done: false, day: day.map(Date::iso), time, quiet: false });
            self.save();
        }
    }

    /// Vakti gelince haber verilecek iş.
    pub fn remind(&mut self, text: &str, day: Date, minute: u32) {
        self.items.push(Todo { text: text.into(), done: false, day: Some(day.iso()), time: Some(format!("{:02}:{:02}", minute / 60, minute % 60)), quiet: false });
        self.save();
    }

    pub fn toggle(&mut self, index: usize) {
        if let Some(todo) = self.items.get_mut(index) {
            todo.done = !todo.done;
            self.save();
        }
    }

    pub fn toggle_bell(&mut self, index: usize) {
        if let Some(todo) = self.items.get_mut(index) {
            todo.quiet = !todo.quiet;
            self.save();
        }
    }

    pub fn remove(&mut self, index: usize) {
        if index < self.items.len() {
            self.items.remove(index);
            self.save();
        }
    }

    /// Görünme sırası: bitmemişler önce, tarihi yakın olan önce, tarihsizler sonra.
    pub fn order(&self) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.items.len()).collect();
        order.sort_by_key(|&i| {
            let todo = &self.items[i];
            (todo.done, todo.date().is_none(), todo.date(), todo.minute().is_none(), todo.minute())
        });
        order
    }

    /// O günün işleri. Bugünün listesine gecikenler ve tarihsizler de girer.
    pub fn of_day(&self, day: Date, today: Date) -> Vec<usize> {
        let mut order = self.order();
        order.retain(|&i| {
            let todo = &self.items[i];
            match todo.date() {
                Some(date) => date == day || day == today && date < today && !todo.done,
                None => day == today,
            }
        });
        order
    }

    fn save(&self) {
        if self.locked {
            return;
        }
        crate::config::save_toml(&self.path, &File { todo: self.items.clone() }, "yapılacaklar");
    }
}

fn parse(text: &str) -> Result<Vec<Todo>, toml::de::Error> {
    toml::from_str::<File>(text).map(|file| file.todo)
}

fn read(path: &Path) -> io::Result<Vec<Todo>> {
    match crate::config::read(path) {
        Ok(text) => parse(&text).map_err(io::Error::other),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("mwt-todos-{name}-{}.toml", std::process::id()));
        let _ = fs::remove_file(&path);
        path
    }

    #[test]
    fn items_survive_a_restart() {
        let path = temp("restart");
        let mut todos = Todos::load(path.clone());
        todos.add("  süt \"al\"  ", None);
        todos.add("   ", None);
        todos.add("rapor", Some(Date::new(2026, 12, 25)));
        todos.toggle(0);
        let again = Todos::load(path.clone());
        assert_eq!(again.items(), todos.items());
        assert_eq!(again.items().len(), 2);
        assert_eq!(again.items()[0].text, "süt \"al\"");
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_time_can_be_typed_first() {
        let path = temp("time");
        let today = Date::today();
        let mut todos = Todos::load(path.clone());
        todos.add("9:05 toplantı", None);
        todos.add("25:00 olmaz", None);
        todos.add("08:30 kahvaltı", Some(today));
        todos.add("yarınki", Some(today.add_days(1)));
        todos.add("geciken", Some(today.add_days(-1)));
        let items = todos.items();
        assert_eq!((items[0].text.as_str(), items[0].minute(), items[0].date()), ("toplantı", Some(545), Some(today)));
        assert_eq!((items[1].text.as_str(), items[1].minute()), ("25:00 olmaz", None));
        let names = |day| todos.of_day(day, today).iter().map(|&i| items[i].text.as_str()).collect::<Vec<_>>();
        assert_eq!(names(today), ["geciken", "kahvaltı", "toplantı", "25:00 olmaz"]);
        assert_eq!(names(today.add_days(1)), ["yarınki"]);
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn open_and_near_items_come_first() {
        let path = temp("order");
        let mut todos = Todos::load(path.clone());
        todos.add("tarihsiz", None);
        todos.add("biten", None);
        todos.add("sonra", Some(Date::new(2027, 1, 5)));
        todos.add("yakın", Some(Date::new(2026, 12, 25)));
        todos.toggle(1);
        let names: Vec<_> = todos.order().iter().map(|&i| todos.items()[i].text.clone()).collect();
        assert_eq!(names, ["yakın", "sonra", "tarihsiz", "biten"]);
        fs::remove_file(path).unwrap();
    }
}
