//! Notlar: `%USERPROFILE%\.mwt\notes.toml`. Eski tek notluk `not.txt`
//! ilk açılışta içeri alınır ve yerinde bırakılır.

use std::cell::{Cell, RefCell};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::calendar::Date;
use crate::cards::line;
use crate::lang::tr;
use crate::matching::fold;
use crate::store::Store;
use crate::{CardState, Line};

const FILE: &str = "notes.toml";
/// Not renklerinin sayısı; renkler kartta durur.
pub const COLORS: usize = 6;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Note {
    pub text: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    #[serde(skip_serializing_if = "is_zero")]
    pub color: usize,
    /// Son değişiklik günü.
    pub day: String,
    /// Notun altındaki işaretlenen maddeler.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub item: Vec<Item>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Item {
    pub text: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub done: bool,
}

impl Note {
    fn is_blank(&self) -> bool {
        self.text.trim().is_empty() && self.item.is_empty()
    }

    /// Adı: ilk dolu satırı, yazısı yoksa ilk maddesi.
    pub fn title(&self) -> &str {
        match describe(&self.text).0 {
            "" => self.item.first().map_or("", |i| i.text.trim()),
            title => title,
        }
    }
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pages {
    /// Defterlerin adları; her renk bir defterdir.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    books: Vec<String>,
    note: Vec<Note>,
}

impl Pages {
    /// Görünme sırası: iğneliler üstte, sonra en yeni.
    fn order(&self, search: &str, book: Option<usize>) -> Vec<usize> {
        let search = fold(search.trim());
        let mut order: Vec<usize> = (0..self.note.len())
            .filter(|&i| {
                let note = &self.note[i];
                book.is_none_or(|b| note.color % COLORS == b) && (search.is_empty() || fold(&note.text).contains(&search) || note.item.iter().any(|t| fold(&t.text).contains(&search)))
            })
            .collect();
        order.sort_by_key(|&i| !self.note[i].pinned);
        order
    }

    /// Açılıp hiç yazılmadan bırakılan notları siler; açık olanın yeni sırasını verir.
    fn tidy(&mut self, current: usize) -> usize {
        let before = self.note.iter().take(current).filter(|n| n.is_blank()).count();
        let mut i = 0;
        self.note.retain(|n| {
            i += 1;
            i - 1 == current || !n.is_blank()
        });
        current - before
    }
}

/// İlk dolu satır ve ondan sonraki.
fn describe(text: &str) -> (&str, &str) {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    (lines.next().unwrap_or_default(), lines.next().unwrap_or_default())
}

pub struct Notes {
    store: Store<Pages>,
    /// Açık not.
    current: Cell<usize>,
    /// Başka bir not açılınca artar; yazı alanı bununla yenilenir.
    turn: Cell<u32>,
    search: RefCell<String>,
    /// Listede yalnızca bu defter; `None` hepsi.
    book: Cell<Option<usize>>,
    /// Son silinen, geri alınabilsin diye.
    removed: RefCell<Option<(usize, Note)>>,
}

impl Notes {
    pub fn new(dir: &Path) -> Self {
        let fresh = !dir.join(FILE).exists();
        let notes = Self { store: Store::new(dir, FILE, "notlar"), current: Cell::default(), turn: Cell::default(), search: RefCell::default(), book: Cell::default(), removed: RefCell::default() };
        if fresh && let Ok(text) = std::fs::read_to_string(dir.join("not.txt")) && !text.trim().is_empty() {
            notes.store.change(|p| p.note.push(Note { text: text.replace("\r\n", "\n"), day: Date::today().iso(), ..Default::default() }));
        }
        notes
    }

    pub fn reload(&self) -> bool {
        let changed = self.store.reload();
        self.current.set(self.current.get().min(self.store.get().note.len().saturating_sub(1)));
        changed
    }

    /// Bardaki satır: en üstteki notun başı.
    pub fn first(&self) -> Option<String> {
        let pages = self.store.get();
        let top = *pages.order("", None).first()?;
        Some(pages.note[top].title().to_owned()).filter(|t| !t.is_empty())
    }

    pub fn write(&self, text: &str) {
        let current = self.current.get();
        self.store.change(|p| {
            if p.note.is_empty() && !text.is_empty() {
                p.note.push(Note { color: self.book.get().unwrap_or_default(), ..Default::default() });
            }
            if let Some(note) = p.note.get_mut(current) {
                note.text = text.into();
                note.day = Date::today().iso();
            }
        });
    }

    fn open(&self, index: usize) {
        self.current.set(self.store.change(|p| p.tidy(index)));
        self.turn.set(self.turn.get() + 1);
    }

    pub fn select(&self, row: usize) {
        let index = self.store.get().order(&self.search.borrow(), self.book.get()).get(row).copied();
        if let Some(index) = index {
            self.open(index);
        }
    }

    pub fn add(&self) {
        self.search.borrow_mut().clear();
        self.store.change(|p| p.note.insert(0, Note { day: Date::today().iso(), color: self.book.get().unwrap_or_default(), ..Default::default() }));
        self.open(0);
    }

    pub fn remove(&self) {
        let current = self.current.get();
        let Some(note) = self.store.get().note.get(current).cloned() else { return };
        self.store.change(|p| p.note.remove(current));
        if !note.is_blank() {
            self.removed.replace(Some((current, note)));
        }
        let left = self.store.get().note.len();
        self.open(current.min(left.saturating_sub(1)));
    }

    pub fn undo(&self) {
        if let Some((index, note)) = self.removed.take() {
            let index = index.min(self.store.get().note.len());
            self.store.change(|p| p.note.insert(index, note));
            self.open(index);
        }
    }

    pub fn change(&self, change: impl FnOnce(&mut Note)) {
        let current = self.current.get();
        self.store.change(|p| p.note.get_mut(current).map(change));
    }

    /// Defteri açar; açık olana bir daha tıklanınca hepsi görünür.
    pub fn choose_book(&self, book: Option<usize>) {
        self.book.set(book.filter(|b| self.book.get() != Some(*b)));
    }

    pub fn name_book(&self, name: &str) {
        let Some(book) = self.book.get() else { return };
        self.store.change(|p| {
            if p.books.len() <= book {
                p.books.resize(book + 1, String::new());
            }
            p.books[book] = name.trim().chars().take(30).collect();
        });
    }

    /// Defterlerin not sayıları, açık defter ve adı.
    pub fn books(&self) -> ([i32; COLORS], Option<usize>, String) {
        let pages = self.store.get();
        let mut counts = [0; COLORS];
        for note in pages.note.iter().filter(|n| !n.is_blank()) {
            counts[note.color % COLORS] += 1;
        }
        let book = self.book.get();
        (counts, book, book.and_then(|b| pages.books.get(b).cloned()).unwrap_or_default())
    }

    pub fn add_item(&self, text: &str) {
        if text.trim().is_empty() {
            return;
        }
        self.store.change(|p| {
            if p.note.is_empty() {
                p.note.push(Note { color: self.book.get().unwrap_or_default(), ..Default::default() });
            }
        });
        self.change(|n| {
            n.day = Date::today().iso();
            n.item.push(Item { text: text.trim().into(), done: false });
        });
    }

    /// Panoya giden hali: yazı ve altında maddeler.
    pub fn whole(&self) -> String {
        let note = self.now();
        let items = note.item.iter().map(|i| format!("{} {}", if i.done { "☑" } else { "☐" }, i.text));
        std::iter::once(note.text.clone()).filter(|t| !t.is_empty()).chain(items).collect::<Vec<_>>().join("\n")
    }

    pub fn search(&self, text: &str) {
        self.search.replace(text.into());
    }

    pub fn now(&self) -> Note {
        self.store.get().note.get(self.current.get()).cloned().unwrap_or_default()
    }

    pub fn card(&self) -> (CardState, Vec<Line>) {
        let pages = self.store.get();
        let current = self.current.get();
        let today = Date::today();
        let day = |note: &Note| Date::parse(&note.day).map(|d| crate::island::day_name(d, today)).unwrap_or_default();
        let lines = pages
            .order(&self.search.borrow(), self.book.get())
            .into_iter()
            .map(|i| {
                let note = &pages.note[i];
                let (title, more) = (note.title(), describe(&note.text).1);
                let done = note.item.iter().filter(|i| i.done).count();
                let title = if title.is_empty() { tr("Yeni not") } else { title };
                Line {
                    detail: if more.is_empty() { day(note) } else { more.chars().take(60).collect() }.into(),
                    value: if note.item.is_empty() { String::new() } else { format!("{done}/{}", note.item.len()) }.into(),
                    share: (note.color % COLORS) as f32,
                    warn: note.pinned,
                    on: i == current,
                    ..line("", title.chars().take(60).collect::<String>())
                }
            })
            .collect();
        let open = pages.note.get(current);
        let state = CardState {
            note: open.map(|n| n.text.clone()).unwrap_or_default().into(),
            sub: open.filter(|n| !n.text.is_empty()).map(|n| format!("{} · {}", day(n), trf!("{} harf", n.text.chars().count()))).unwrap_or_default().into(),
            value: self.turn.get() as f32,
            warn: self.removed.borrow().is_some(),
            ..Default::default()
        };
        (state, lines)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn books_and_items_are_kept() {
        let dir = std::env::temp_dir().join(format!("mwt-books-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let notes = Notes::new(&dir);
        notes.add_item(" süt ");
        notes.add_item("ekmek");
        notes.change(|n| n.item[0].done = true);
        assert_eq!((notes.first().as_deref(), notes.whole().as_str()), (Some("süt"), "☑ süt\n☐ ekmek"));
        assert_eq!(notes.card().1[0].value, "1/2");
        notes.choose_book(Some(3));
        notes.name_book("Okul");
        assert!(notes.card().1.is_empty());
        notes.add();
        notes.write("ödev");
        assert_eq!(notes.books(), ([1, 0, 0, 1, 0, 0], Some(3), "Okul".into()));
        notes.choose_book(Some(3));
        notes.search("EKMEK");
        assert_eq!(notes.card().1.len(), 1);
        assert_eq!(*Notes::new(&dir).store.get(), *notes.store.get());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn notes_open_close_and_come_back() {
        let dir = std::env::temp_dir().join(format!("mwt-notes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("not.txt"), "eski not\r\nikinci satır").unwrap();
        let notes = Notes::new(&dir);
        assert_eq!(notes.first().as_deref(), Some("eski not"));
        notes.add();
        notes.write("yeni \"not\"");
        notes.add();
        // Boş bırakılan üçüncü not, başkası açılınca gider.
        notes.select(2);
        assert_eq!((notes.now().text.as_str(), notes.store.get().note.len()), ("eski not\nikinci satır", 2));
        notes.change(|n| n.pinned = true);
        assert_eq!(notes.first().as_deref(), Some("eski not"));
        notes.remove();
        assert_eq!((notes.now().text.as_str(), notes.first().as_deref()), ("yeni \"not\"", Some("yeni \"not\"")));
        notes.undo();
        assert_eq!(notes.now().text, "eski not\nikinci satır");
        notes.search("YENI");
        notes.select(0);
        assert_eq!(notes.now().text, "yeni \"not\"");
        // Dosyadan aynen okunur, eski not ikinci kez alınmaz.
        let again = Notes::new(&dir);
        assert_eq!(*again.store.get(), *notes.store.get());
        for name in ["not.txt", FILE] {
            std::fs::remove_file(dir.join(name)).unwrap();
        }
        std::fs::remove_dir(&dir).unwrap();
    }
}
