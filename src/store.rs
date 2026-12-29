//! Küçük kayıt dosyaları: profiller, pencere düzenleri, raf, hazır metinler.
//! Hepsi `%USERPROFILE%\.mwt` içinde durur ve elle değiştirilebilir.

use std::cell::{Cell, Ref, RefCell};
use std::io;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::config;

pub struct Store<T> {
    file: PathBuf,
    what: &'static str,
    value: RefCell<T>,
    /// Dosya var ama okunamıyor: üstüne yazmadan önce kopyası alınır.
    broken: Cell<bool>,
}

impl<T: Serialize + DeserializeOwned + Default + PartialEq + Clone> Store<T> {
    pub fn new(dir: &Path, name: &str, what: &'static str) -> Self {
        let store = Self { file: dir.join(name), what, value: RefCell::default(), broken: Cell::default() };
        // Açılışta dosya başka bir programda takılı olabilir; biraz beklenir.
        if let Some(text) = config::read_at_start(&store.file).transpose() {
            store.take(text);
        }
        store
    }

    pub fn get(&self) -> Ref<'_, T> {
        self.value.borrow()
    }

    pub fn change<R>(&self, change: impl FnOnce(&mut T) -> R) -> R {
        let before = self.value.borrow().clone();
        let result = change(&mut self.value.borrow_mut());
        if *self.value.borrow() == before {
            return result;
        }
        if self.broken.take() {
            config::set_aside(&self.file);
        }
        config::save_toml(&self.file, &*self.value.borrow(), self.what);
        result
    }

    /// Dosya elle değiştirilmiş olabilir. İçerik değiştiyse doğru döner.
    pub fn reload(&self) -> bool {
        self.file.exists() && self.take(config::read(&self.file))
    }

    fn take(&self, text: io::Result<String>) -> bool {
        match text.map_err(|e| e.to_string()).and_then(|text| toml::from_str::<T>(&text).map_err(|e| e.to_string())) {
            Ok(value) => {
                self.broken.set(false);
                let changed = *self.value.borrow() != value;
                self.value.replace(value);
                changed
            }
            Err(e) => {
                // Günlük de bu klasörde, aynı hata her değişiklikte yazılmasın.
                if !self.broken.replace(true) {
                    crate::log(&format!("{} okunamadı: {e}", self.what));
                }
                false
            }
        }
    }
}

/// Satırın silme düğmesi; liste o arada kısalmış olabilir.
pub fn drop_row<T>(list: &mut Vec<T>, row: usize) {
    if row < list.len() {
        list.remove(row);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn a_broken_file_is_kept_beside_the_new_one() {
        let dir = std::env::temp_dir().join(format!("mwt-store-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store: Store<BTreeMap<String, i32>> = Store::new(&dir, "a.toml", "deneme");
        store.change(|map| map.insert("bir".into(), 1));
        assert!(!store.reload());
        std::fs::write(dir.join("a.toml"), "iki = 2\n").unwrap();
        assert!(store.reload());
        std::fs::write(dir.join("a.toml"), "bozuk = = 3\n").unwrap();
        assert!(!store.reload());
        assert_eq!(store.get().get("iki"), Some(&2));
        // Hiçbir şey değiştirmeyen istek bozuk dosyaya dokunmaz.
        store.change(|map| map.remove("yok"));
        assert_eq!(std::fs::read_to_string(dir.join("a.toml")).unwrap(), "bozuk = = 3\n");
        store.change(|map| map.insert("dört".into(), 4));
        assert_eq!(std::fs::read_to_string(dir.join("a.bozuk.toml")).unwrap(), "bozuk = = 3\n");
        assert!(!store.reload());
        for name in ["a.toml", "a.bozuk.toml"] {
            std::fs::remove_file(dir.join(name)).unwrap();
        }
        std::fs::remove_dir(&dir).unwrap();
    }
}
