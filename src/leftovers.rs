//! Kaldırılan bölümlerden kalanlar: bağlanmış hesapların Windows Kimlik Bilgisi
//! Yöneticisi'ndeki anahtarları, Claude Code'un ayar dosyasına kullanıcının
//! isteğiyle eklenmiş satır ve okunan oranlar.

use std::fs;
use std::path::Path;

use serde_json::Value;

use windows::Win32::Security::Credentials::{CRED_TYPE_GENERIC, CredDeleteW};
use windows::core::HSTRING;

use crate::{autostart, config};

/// Claude Code'un durum satırı olarak çalıştırdığı komutun bayrağı.
const FLAG: &str = "--claude-limits";

/// Ayarını henüz yeniden okumamış bir Claude Code çağırdıysa bar açılmasın.
pub fn is_status_line() -> bool {
    std::env::args().nth(1).as_deref() == Some(FLAG)
}

/// Geride bir şey yoksa hiçbir dosyaya dokunmaz.
pub fn clean() {
    // Deneme kopyası gerçek anahtarlara dokunmasın.
    let owner = if autostart::testing() { "mWT deneme" } else { "mWT" };
    for name in ["gmail", "takvim", "github", "linear", "stripe", "shopify", "youtube", "deepseek"] {
        let _ = unsafe { CredDeleteW(&HSTRING::from(format!("{owner}/{name}")), CRED_TYPE_GENERIC, None) };
    }
    if let Ok(dir) = config::dir() {
        let _ = fs::remove_file(dir.join("claude-limits.json"));
    }
    let Some(home) = std::env::var_os("USERPROFILE") else { return };
    let path = Path::new(&home).join(".claude\\settings.json");
    let Some(old) = fs::read_to_string(&path).ok().filter(|text| text.contains(FLAG)) else { return };
    // Elle değiştirilmiş satıra dokunulmaz.
    let Some(new) = without_line(&old) else { return };
    match config::write(&path, &new) {
        // Satır eklenirken alınan yedek.
        Ok(()) => _ = fs::remove_file(path.with_extension("json.mwt-yedek")),
        Err(e) => crate::log(&format!("Claude Code'un ayarındaki mWT satırı silinemedi: {e}")),
    }
}

/// `statusLine` bizim yazdığımız içerikteyse, dosya nasıl biçimlenmiş olursa olsun çıkarır.
fn without_line(old: &str) -> Option<String> {
    let parse = |text: &str| serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')).ok();
    let mut rest = parse(old)?;
    let line = rest.as_object_mut()?.remove("statusLine")?;
    let ours = line["type"] == "command" && line["command"].as_str().is_some_and(|c| c.ends_with(FLAG)) && line.as_object()?.len() == 2;
    if !ours {
        return None;
    }
    let (from, to) = member(old, "statusLine")?;
    let new = format!("{}{}", &old[..from], &old[to..]);
    (parse(&new)? == rest).then_some(new)
}

/// En dıştaki nesnede bu adlı üyenin, bir virgülüyle birlikte yeri.
fn member(text: &str, name: &str) -> Option<(usize, usize)> {
    let bytes = text.as_bytes();
    let blank = |mut at: usize| {
        while bytes.get(at).is_some_and(u8::is_ascii_whitespace) {
            at += 1;
        }
        at
    };
    let string = |mut at: usize| {
        at += 1;
        while *bytes.get(at)? != b'"' {
            at += if bytes[at] == b'\\' { 2 } else { 1 };
        }
        Some(at + 1)
    };
    // Önceki üyenin bittiği yer: `{` işaretinden sonrası ya da virgülün kendisi.
    let (mut before, mut at) = (text.find('{')? + 1, text.find('{')? + 1);
    loop {
        let key = blank(at);
        let key_end = string(key).filter(|_| bytes[key] == b'"')?;
        at = blank(key_end);
        let mut depth = 0;
        loop {
            match *bytes.get(at)? {
                b'"' => {
                    at = string(at)?;
                    continue;
                }
                b'{' | b'[' => depth += 1,
                b'}' | b']' if depth > 0 => depth -= 1,
                b'}' | b',' if depth == 0 => break,
                _ => {}
            }
            at += 1;
        }
        let last = bytes[at] == b'}';
        if text[key + 1..key_end - 1] == *name {
            let first = bytes[before] != b',';
            return Some(match (first, last) {
                // Sonraki üye kendi satır başıyla kalır.
                (true, false) => (before, at + 1),
                (true, true) => (before, at),
                (false, _) => (before, if last { text[..at].trim_end().len() } else { at }),
            });
        }
        if last {
            return None;
        }
        before = at;
        at += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_settings_survive_word_for_word() {
        // Claude Code dosyayı kendi biçimiyle yeniden yazmış.
        let ours = "\"statusLine\": {\n    \"type\": \"command\",\n    \"command\": \"\\\"C:/a b/mwt.exe\\\" --claude-limits\"\n  }";
        assert_eq!(without_line(&format!("{{\n  \"a\": \"}},\",\n  {ours},\n  \"b\": [1, 2]\n}}")).unwrap(), "{\n  \"a\": \"},\",\n  \"b\": [1, 2]\n}");
        assert_eq!(without_line(&format!("{{\n  \"a\": 1,\n  {ours}\n}}")).unwrap(), "{\n  \"a\": 1\n}");
        assert_eq!(without_line(&format!("{{\"a\": 1, {ours}, \"b\": 2}}")).unwrap(), "{\"a\": 1, \"b\": 2}");
        assert_eq!(without_line(&ours.replace("command\",", "command\", \"padding\": 1,")), None);
        assert_eq!(without_line("{\"statusLine\": {\"type\": \"command\", \"command\": \"baska\"}}"), None);
        assert_eq!(without_line("{}"), None);
    }
}
