//! Arayüzün dili. Kaynaktaki yazılar Türkçedir; öteki diller, Slint'in de
//! kullandığı `lang/<kod>/LC_MESSAGES/mwt.po` dosyalarında durur.

use std::collections::HashMap;
use std::fmt::{Display, Write};
use std::sync::OnceLock;

use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::Globalization::{DATE_USE_ALT_CALENDAR, GetDateFormatEx, GetUserDefaultLocaleName};
use windows::core::{HSTRING, PCWSTR};

use crate::config::Language;

type Words = HashMap<&'static str, &'static str>;
/// Seçilen dilin sözlüğü. Türkçede hiç yüklenmez.
static WORDS: OnceLock<Option<Words>> = OnceLock::new();
static CURRENT: OnceLock<Language> = OnceLock::new();

/// Kaynak dilin dışındakiler: iki harfli kodu, Windows'taki adı ve sözlüğü.
macro_rules! tongues {
    ($($language:ident $code:literal $locale:literal;)*) => {
        const TONGUES: &[(Language, &str, &str, &str)] =
            &[$((Language::$language, $code, $locale, include_str!(concat!("../lang/", $code, "/LC_MESSAGES/mwt.po"))),)*];
    };
}

tongues! {
    English "en" "en-US";
    German "de" "de-DE";
    Spanish "es" "es-ES";
    French "fr" "fr-FR";
    Portuguese "pt" "pt-BR";
    Russian "ru" "ru-RU";
    // Suudi Arabistan'ın takvimi hicridir; Mısır'ınki miladi.
    Arabic "ar" "ar-EG";
    Persian "fa" "fa-IR";
    Chinese "zh" "zh-CN";
    Korean "ko" "ko-KR";
}

fn tongue(language: Language) -> Option<&'static (Language, &'static str, &'static str, &'static str)> {
    TONGUES.iter().find(|(l, ..)| *l == language)
}

/// İlk pencere kurulduktan sonra, yazılar konmadan önce bir kez çağrılır.
pub fn start(language: Language) {
    let language = settle(language, &windows_language());
    let _ = CURRENT.set(language);
    let tongue = tongue(language);
    let _ = WORDS.set(tongue.map(|(.., po)| read(po)));
    if let Some((_, code, ..)) = tongue
        && let Err(e) = slint::select_bundled_translation(code)
    {
        crate::log(&format!("arayüz dili seçilemedi: {e}"));
    }
}

/// "Otomatik" ise Windows'un diline karar verir.
fn settle(language: Language, windows: &str) -> Language {
    match language {
        Language::System if windows == "tr" => Language::Turkish,
        Language::System => TONGUES.iter().find(|(_, code, ..)| *code == windows).map_or(Language::English, |(l, ..)| *l),
        chosen => chosen,
    }
}

/// Ayar değişti ve başka bir dil gerekiyor.
pub fn differs(language: Language) -> bool {
    settle(language, &windows_language()) != current()
}

/// Ekrandaki dil; hiçbir zaman `System` değildir.
pub fn current() -> Language {
    CURRENT.get().copied().unwrap_or(Language::Turkish)
}

/// Dilin iki harfli kodu.
pub fn code() -> &'static str {
    tongue(current()).map_or("tr", |(_, code, ..)| code)
}

fn windows_language() -> String {
    let mut name = [0u16; 85];
    let len = unsafe { GetUserDefaultLocaleName(&mut name) }.max(1) as usize - 1;
    String::from_utf16_lossy(&name[..len]).split('-').next().unwrap_or_default().to_owned()
}

/// Tarih Windows'un bu dildeki adlarıyla yazılır. `pattern` Türkçe sıradadır.
pub fn date(time: &SYSTEMTIME, pattern: &str) -> String {
    let language = current();
    let (locale, flags) = match language {
        // Takvim sayfası miladi; ay adları da öyle olsun.
        Language::Persian => ("fa-IR", DATE_USE_ALT_CALENDAR),
        Language::Arabic => ("ar-EG", Default::default()),
        // Boş ad: kullanıcının Windows'taki bölge ayarı.
        _ if windows_language() == code() => ("", Default::default()),
        _ => (tongue(language).map_or("tr-TR", |(_, _, locale, _)| locale), Default::default()),
    };
    let locale = HSTRING::from(locale);
    let locale = if locale.is_empty() { PCWSTR::null() } else { PCWSTR(locale.as_ptr()) };
    let mut buffer = [0u16; 96];
    let pattern = HSTRING::from(arranged(language, pattern));
    let len = unsafe { GetDateFormatEx(locale, flags, Some(time), &pattern, Some(&mut buffer), PCWSTR::null()) };
    String::from_utf16_lossy(&buffer[..(len.max(1) - 1) as usize])
}

/// Takvimin dar sütununa sığan gün adı. Farsça ve Arapçada kısaltma tek harftir.
pub fn weekday(day: crate::calendar::Date) -> String {
    const PERSIAN: [&str; 7] = ["د", "س", "چ", "پ", "ج", "ش", "ی"];
    const ARABIC: [&str; 7] = ["ن", "ث", "ر", "خ", "ج", "س", "ح"];
    match current() {
        Language::Persian => PERSIAN[day.weekday() as usize].into(),
        Language::Arabic => ARABIC[day.weekday() as usize].into(),
        _ => day.format("ddd"),
    }
}

/// Gün, ay ve gün adının o dildeki sırası.
fn arranged(language: Language, pattern: &str) -> &str {
    use Language::*;
    match (pattern, language) {
        (_, Turkish) => pattern,
        ("d MMMM dddd", French) => "dddd d MMMM",
        ("d MMMM dddd", German) => "dddd, d. MMMM",
        ("d MMMM dddd", Spanish | Portuguese) => "dddd, d 'de' MMMM",
        ("d MMMM dddd", Arabic | Persian) => "dddd، d MMMM",
        ("d MMMM dddd", Chinese) => "M月d日 dddd",
        ("d MMMM dddd", Korean) => "M월 d일 dddd",
        ("d MMMM dddd", _) => "dddd, d MMMM",
        ("d MMM ddd", French | Arabic | Persian) => "ddd d MMM",
        ("d MMM ddd", German) => "ddd, d. MMM",
        ("d MMM ddd", Chinese) => "M月d日 ddd",
        ("d MMM ddd", Korean) => "M월 d일 (ddd)",
        ("d MMM ddd", _) => "ddd, d MMM",
        ("d MMMM", German) => "d. MMMM",
        ("d MMMM", Spanish | Portuguese) => "d 'de' MMMM",
        ("d MMM", German) => "d. MMM",
        ("d MMMM" | "d MMM", Chinese) => "M月d日",
        ("d MMMM" | "d MMM", Korean) => "M월 d일",
        ("MMMM yyyy", Spanish | Portuguese) => "MMMM 'de' yyyy",
        ("MMMM yyyy", Chinese) => "yyyy年M月",
        ("MMMM yyyy", Korean) => "yyyy년 M월",
        _ => pattern,
    }
}

/// Binlik ve ondalık ayracı.
pub fn separators() -> (char, char) {
    match current() {
        Language::English | Language::Chinese | Language::Korean | Language::Arabic | Language::Persian => (',', '.'),
        // Satır sonunda bölünmeyen dar boşluk.
        Language::French | Language::Russian => ('\u{202f}', ','),
        _ => ('.', ','),
    }
}

/// Yazının seçili dildeki hali.
pub fn tr(text: &'static str) -> &'static str {
    match WORDS.get() {
        Some(Some(words)) => words.get(text).copied().unwrap_or(text),
        _ => text,
    }
}

/// `format!` gibi, ama kalıbı önce çevirir. Kalıpta yalnızca `{}` ve `{0}` olur.
macro_rules! trf {
    ($text:literal, $($value:expr),+ $(,)?) => { $crate::lang::fill($crate::lang::tr($text), &[$(&$value),+]) };
}

pub fn fill(text: &str, values: &[&dyn Display]) -> String {
    let (mut out, mut rest, mut next) = (String::with_capacity(text.len() + 16), text, 0);
    while let Some((before, after)) = rest.split_once('{') {
        out.push_str(before);
        let Some((place, after)) = after.split_once('}') else { break };
        let at = place.parse().unwrap_or(next);
        next += place.is_empty() as usize;
        // İngilizcede "1 day" ama "2 days": `day{s}` kendinden önceki sayıya bakar.
        if place == "s" {
            // Fransızcada sıfır da tekildir.
            let before = next.checked_sub(1).and_then(|at| values.get(at)).map(|v| v.to_string()).unwrap_or_default();
            if before != "1" && !(before == "0" && current() == Language::French) {
                out.push('s');
            }
        } else if let Some(value) = values.get(at) {
            let _ = write!(out, "{value}");
        }
        rest = after;
    }
    out + rest
}

/// Noktayla yazılmış ondalık sayının seçili dildeki hali.
pub fn decimal(text: String) -> String {
    text.replace('.', separators().1.encode_utf8(&mut [0; 4]))
}

fn read(po: &'static str) -> Words {
    let quoted = |line: &'static str, name| line.strip_prefix(name)?.trim().strip_prefix('"')?.strip_suffix('"');
    let mut words = Words::new();
    let mut from = "";
    for line in po.lines() {
        if let Some(text) = quoted(line, "msgid ") {
            from = text;
        } else if let Some(text) = quoted(line, "msgstr ").filter(|text| !from.is_empty() && !text.is_empty()) {
            words.insert(plain(from), plain(text));
        }
    }
    words
}

/// Kaçışlı yazılar azdır ve program boyunca gerekir.
fn plain(text: &'static str) -> &'static str {
    if !text.contains('\\') {
        return text;
    }
    text.replace("\\n", "\n").replace("\\\"", "\"").leak()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Kaynaktaki `tr("…")`, `trf!("…"` ve `@tr("…")` yazıları.
    fn in_source() -> Vec<String> {
        let mut found = Vec::new();
        for (folder, starts) in [("src", &["tr(\"", "trf!(\""][..]), ("ui", &["@tr(\""])] {
            for file in std::fs::read_dir(folder).unwrap().flatten() {
                let Ok(text) = std::fs::read_to_string(file.path()) else { continue };
                let text = text.split("#[cfg(test)]").next().unwrap();
                for start in starts.iter().copied() {
                    for (at, _) in text.match_indices(start) {
                        let mut escaped = false;
                        let literal = text[at + start.len()..].chars().take_while(|c| {
                            let end = *c == '"' && !escaped;
                            escaped = *c == '\\' && !escaped;
                            !end
                        });
                        found.push(literal.collect::<String>().replace("\\n", "\n").replace("\\\"", "\""));
                    }
                }
            }
        }
        found
    }

    #[test]
    fn everything_on_screen_has_a_text_in_every_language() {
        let mut wanted = in_source();
        assert!(wanted.len() > 500);
        for kind in crate::widgets::Kind::ALL {
            wanted.extend([kind.info().title.to_owned(), kind.info().hint.to_owned()]);
        }
        wanted.extend(crate::widgets::Card::ALL.iter().map(|c| c.info().title.to_owned()));
        wanted.extend(crate::widgets::GROUPS.iter().map(|g| (*g).to_owned()));
        wanted.extend(crate::studio::SWITCHES.iter().flat_map(|s| [s.1.to_owned(), s.2.to_owned()]));
        wanted.extend(["hafta", "nem", "bardak", "kurulu"].map(str::to_owned));
        for (language, .., po) in TONGUES {
            let words = read(po);
            // Adı her dilde aynı olanlar listede durmaz.
            let missing: Vec<&String> =
                wanted.iter().filter(|w| !words.contains_key(w.as_str()) && w.chars().any(|c| "çğıöşüÇĞİÖŞÜ ".contains(c))).collect();
            assert!(missing.is_empty(), "{language:?}: {missing:#?}");
        }
    }

    #[test]
    fn translations_keep_every_value() {
        for (from, to) in TONGUES.iter().flat_map(|(.., po)| read(po)) {
            let places = |text: &str| {
                let mut places: Vec<&str> = text.split('{').skip(1).filter_map(|p| p.split_once('}')).map(|(p, _)| p).filter(|p| *p != "s").collect();
                places.sort_unstable();
                places.len()
            };
            assert_eq!(places(from), places(to), "{from}");
        }
    }

    #[test]
    fn windows_language_is_followed_when_it_is_known() {
        assert_eq!(settle(Language::System, "tr"), Language::Turkish);
        assert_eq!(settle(Language::System, "fa"), Language::Persian);
        assert_eq!(settle(Language::System, "ja"), Language::English);
        assert_eq!(settle(Language::German, "tr"), Language::German);
        for language in &Language::ALL[2..] {
            assert!(tongue(*language).is_some(), "{language:?}");
        }
    }

    #[test]
    fn values_land_in_their_places() {
        assert_eq!(fill("{} dk", &[&5]), "5 dk");
        assert_eq!(fill("{1} for {0}{0}", &[&'a', &"b"]), "b for aa");
        assert_eq!(fill("düz", &[]), "düz");
        assert_eq!((fill("{} day{s} left", &[&1]), fill("{} day{s} left", &[&12])), ("1 day left".into(), "12 days left".into()));
    }
}
