//! Bir klasördeki değişiklikleri Windows'un bildirimleriyle izler.

use std::path::Path;
use std::thread;

use windows::Win32::Storage::FileSystem::*;
use windows::core::HSTRING;

/// Klasörde `cares` denen bir dosya değiştikçe `on_change` ayrı bir iş
/// parçacığında çağrılır.
pub fn directory(dir: &Path, cares: fn(&str) -> bool, on_change: impl Fn() + Send + 'static) {
    let dir = HSTRING::from(dir);
    thread::spawn(move || unsafe {
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
        let handle = match CreateFileW(&dir, FILE_LIST_DIRECTORY.0, share, None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, None) {
            Ok(handle) => handle,
            Err(e) => return crate::log(&format!("klasör izlenemiyor: {e}")),
        };
        // Windows sayıları dört bayta hizalı yazar.
        let mut buffer = [0u32; 1024];
        loop {
            let mut size = 0;
            let filter = FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_FILE_NAME;
            // Okumalar arasında olanlar Windows'ta birikir, kaçmaz.
            let read = ReadDirectoryChangesW(handle, buffer.as_mut_ptr().cast(), size_of_val(&buffer) as u32, false, filter, Some(&mut size), None, None);
            if let Err(e) = read {
                return crate::log(&format!("klasör izlemesi durdu: {e}"));
            }
            let bytes = std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), size as usize);
            // Boş cevap: değişiklikler sığmadı, hangileri olduğu bilinmiyor.
            if size == 0 || names(bytes).iter().any(|name| cares(name)) {
                on_change();
            }
        }
    });
}

/// `FILE_NOTIFY_INFORMATION` zincirindeki dosya adları.
fn names(bytes: &[u8]) -> Vec<String> {
    let number = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    let (mut list, mut at) = (Vec::new(), 0);
    while let (Some(next), Some(length)) = (number(at), number(at + 8)) {
        let Some(name) = bytes.get(at + 12..at + 12 + length) else { break };
        let wide: Vec<u16> = name.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
        list.push(String::from_utf16_lossy(&wide));
        if next == 0 {
            break;
        }
        at += next;
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    use std::time::Duration;

    #[test]
    fn only_the_files_that_matter_wake_us() {
        let dir = std::env::temp_dir().join(format!("mwt-izle-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (send, receive) = channel();
        directory(&dir, |name| name.ends_with(".toml"), move || _ = send.send(()));
        std::thread::sleep(Duration::from_millis(200));
        std::fs::write(dir.join("a.log"), "x").unwrap();
        assert!(receive.recv_timeout(Duration::from_millis(300)).is_err());
        std::fs::write(dir.join("b.toml"), "x").unwrap();
        assert!(receive.recv_timeout(Duration::from_secs(5)).is_ok());
        for name in ["a.log", "b.toml"] {
            std::fs::remove_file(dir.join(name)).unwrap();
        }
    }
}
