//! Kopyalama geçmişinde sabitlenenler: bilgisayar kapanıp açılınca da kalırlar.
//! Her biri `.mwt\sabitler` içinde ayrı bir dosyadır ve Windows'un hesaba bağlı
//! şifrelemesiyle yazılır; başka bir hesapta ya da bilgisayarda açılmaz.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::*;
use windows::core::{PCWSTR, Result};

use crate::clipboard::Copied;
use crate::shot::Shot;

const ENDING: &str = "sabit";

fn file(dir: &Path, id: u64) -> PathBuf {
    dir.join(format!("{id}.{ENDING}"))
}

/// Windows'un ayırdığı belleği kopyalar ve geri verir.
fn taken(blob: CRYPT_INTEGER_BLOB) -> Vec<u8> {
    if blob.pbData.is_null() {
        return Vec::new();
    }
    unsafe {
        let bytes = std::slice::from_raw_parts(blob.pbData, blob.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(blob.pbData.cast())));
        bytes
    }
}

fn blob(bytes: &[u8]) -> CRYPT_INTEGER_BLOB {
    CRYPT_INTEGER_BLOB { cbData: bytes.len() as u32, pbData: bytes.as_ptr().cast_mut() }
}

fn lock(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut out = CRYPT_INTEGER_BLOB::default();
    unsafe { CryptProtectData(&blob(bytes), PCWSTR::null(), None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)? };
    Ok(taken(out))
}

fn unlock(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut out = CRYPT_INTEGER_BLOB::default();
    unsafe { CryptUnprotectData(&blob(bytes), None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)? };
    Ok(taken(out))
}

/// İlk bayt türü söyler, gerisi içeriktir.
fn pack(item: &Copied) -> Vec<u8> {
    let (kind, body) = match item {
        Copied::Text(text) => (b't', text.as_bytes().to_vec()),
        Copied::Picture(shot) => (b'p', shot.png.clone()),
        Copied::Files(files) => (b'f', files.join("\n").into_bytes()),
    };
    [vec![kind], body].concat()
}

fn unpack(bytes: &[u8]) -> Option<Copied> {
    let (kind, body) = bytes.split_first()?;
    let text = || String::from_utf8(body.to_vec()).ok();
    match kind {
        b't' => text().map(Copied::Text),
        b'p' => Shot::open(body).map(|shot| Copied::Picture(Arc::new(shot))),
        b'f' => text().map(|names| Copied::Files(names.lines().map(str::to_owned).collect())),
        _ => None,
    }
}

pub fn save(dir: &Path, id: u64, item: &Copied) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    crate::config::write_bytes(&file(dir, id), &lock(&pack(item))?)
}

pub fn remove(dir: &Path, id: u64) -> io::Result<()> {
    match fs::remove_file(file(dir, id)) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Sabitlenenler, en son sabitlenen başta. Açılamayan dosyaya dokunulmaz.
pub fn load(dir: &Path) -> Vec<(u64, Copied)> {
    let Ok(files) = fs::read_dir(dir) else { return Vec::new() };
    let mut pins: Vec<(u64, Copied)> = files
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == ENDING))
        .filter_map(|path| {
            let id = path.file_stem()?.to_str()?.parse().ok()?;
            let item = fs::read(&path).ok().and_then(|bytes| unlock(&bytes).ok()).and_then(|bytes| unpack(&bytes));
            if item.is_none() {
                crate::log(&format!("sabitlenen kopya açılamadı: {id}"));
            }
            Some((id, item?))
        })
        .collect();
    pins.sort_by_key(|(id, _)| std::cmp::Reverse(*id));
    pins
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pins_come_back_but_cannot_be_read_from_the_file() {
        let dir = std::env::temp_dir().join(format!("mwt-sabit-{}", std::process::id()));
        let shot = Shot::of(&[7, 8, 9, 0].repeat(4), 2, 2).unwrap();
        let print = shot.print;
        save(&dir, 1, &Copied::Text("çok\r\nözel yazı ".into())).unwrap();
        save(&dir, 3, &Copied::Picture(Arc::new(shot))).unwrap();
        save(&dir, 2, &Copied::Files(vec!["C:\\ğ\\a b.txt".into(), "D:\\c".into()])).unwrap();
        fs::write(file(&dir, 9), b"bozuk").unwrap();
        assert!(!fs::read(file(&dir, 1)).unwrap().windows(5).any(|part| part == "yazı".as_bytes()));

        let pins = load(&dir);
        assert_eq!(pins.iter().map(|(id, _)| *id).collect::<Vec<_>>(), [3, 2, 1]);
        assert!(matches!(&pins[0].1, Copied::Picture(shot) if shot.print == print));
        assert!(matches!(&pins[1].1, Copied::Files(files) if files == &["C:\\ğ\\a b.txt", "D:\\c"]));
        assert!(matches!(&pins[2].1, Copied::Text(text) if text == "çok\r\nözel yazı "));

        remove(&dir, 3).unwrap();
        remove(&dir, 3).unwrap();
        assert_eq!(load(&dir).len(), 2);
        assert!(file(&dir, 9).exists());
        fs::remove_dir_all(&dir).unwrap();
        assert!(load(&dir).is_empty());
    }
}
