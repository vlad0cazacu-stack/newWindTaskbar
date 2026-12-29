//! Emoji, sembol ve yazı yüzleri. Emojileri Windows'un kendi yazı tipi çizer;
//! son kullanılanlar yalnızca bu bilgisayarda, `emoji.toml` içinde durur.

use std::path::Path;
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};
use slint::{Rgba8Pixel, SharedPixelBuffer};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::{Result, w};

use crate::matching::fold;
use crate::store::Store;

pub struct Emoji {
    pub text: &'static str,
    pub name: &'static str,
    /// Aranan yazı: Türkçe ve İngilizce adları, sadeleştirilmiş.
    words: String,
    group: usize,
}

/// Grupların simgeleri; ilki son kullanılanlar.
pub const GROUPS: [&str; 9] = ["\u{E81C}", "\u{E76E}", "\u{E77B}", "\u{EC0A}", "\u{ED56}", "\u{E7FC}", "\u{E804}", "\u{E82D}", "\u{EB52}"];
/// Bir aramada en çok bu kadar emoji çizilir.
const MOST: usize = 160;
const RECENT: usize = 40;

static ALL: LazyLock<Vec<Emoji>> = LazyLock::new(|| {
    let mut group = 0;
    let lines = include_str!("emoji.txt").lines();
    lines
        .filter_map(|line| {
            let mut parts = line.split('\t');
            let (text, turkish, english) = (parts.next()?, parts.next(), parts.next());
            let (Some(turkish), Some(english)) = (turkish, english) else {
                group = text.strip_prefix('#')?.parse().ok()?;
                return None;
            };
            let name = if crate::lang::code() == "tr" { turkish } else { english };
            Some(Emoji { text, name, words: format!(" {} {}", fold(turkish), fold(english)), group })
        })
        .collect()
});

pub const SYMBOLS: &str = "… • · – — « » “ ” ‘ ’ „ ‹ › ¡ ¿ ‽ § ¶ † ‡ ¦ ° ′ ″ № ª º ₺ € $ £ ¥ ₿ ¢ ₽ ₩ ₹ ₴ ₫ ₦ ± × ÷ ≠ ≈ ≡ ≤ ≥ ∞ √ ∛ ∑ ∏ ∫ ∂ ∆ ∇ π µ Ω ∈ ∉ ⊂ ∪ ∩ ∅ ∀ ∃ ¬ ∧ ∨ ½ ⅓ ¼ ¾ ⅛ ‰ ¹ ² ³ ⁴ ⁿ ₁ ₂ ₃ ← ↑ → ↓ ↔ ↕ ⇐ ⇑ ⇒ ⇓ ⇔ ↵ ↻ ↺ ★ ☆ ✓ ✗ ✦ ✧ ● ○ ◆ ◇ ■ □ ▲ △ ▼ ▽ ▶ ◀ ♠ ♥ ♦ ♣ ♪ ♫ ☼ ☾ © ® ™ ℃ ℉ Å α β γ δ ε θ λ σ φ ψ ω á à â ä ã å æ ç é è ê ë í î ï ñ ó ô ö õ ø œ ß ú û ü ý ğ ı ş ə";
pub const FACES: [&str; 42] = [
    "(^_^)", "(・∀・)", "(◕‿◕)", "ʘ‿ʘ", "(｡◕‿◕｡)", "(≧▽≦)", "\\(^o^)/", "ヽ(•‿•)ノ", "(づ｡◕‿‿◕｡)づ", "(っ◕‿◕)っ", "(♥_♥)", "(•‿•)♡", "(♡‿♡)", "(ʘ‿ʘ)╯", "( ͡° ͜ʖ ͡°)", "(¬‿¬)", "(⌐■_■)", "(•_•)",
    "¯\\_(ツ)_/¯", "(・_・ヾ", "(°o°)", "Σ(°△°)", "(⊙_⊙)", "(T_T)", "(ಥ﹏ಥ)", "(╥_╥)", "(｡•́︿•̀｡)", "ಠ_ಠ", "(ಠ益ಠ)", "(╯°□°)╯︵ ┻━┻", "┬─┬ ノ( ゜-゜ノ)", "(ง •̀_•́)ง", "ᕙ(⇀‸↼)ᕗ", "ᕕ( ᐛ )ᕗ", "ʕ•ᴥ•ʔ", "(=^･ω･^=)", "ฅ^•ﻌ•^ฅ", "(・ω・)", "(－_－) zzZ",
    "(＾▽＾)／", "m(_ _)m", "( •_•)>⌐■-■",
];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Used {
    recent: Vec<String>,
    /// 0: sarı, 1..=5: açıktan koyuya ten rengi.
    tone: usize,
}

pub struct Book {
    store: Store<Used>,
}

impl Book {
    pub fn new(dir: &Path) -> Self {
        Self { store: Store::new(dir, "emoji.toml", "son emojiler") }
    }

    pub fn used(&self, text: &str) {
        self.store.change(|used| {
            used.recent.retain(|t| t != text);
            used.recent.insert(0, text.into());
            used.recent.truncate(RECENT);
        });
    }

    pub fn tone(&self) -> usize {
        self.store.get().tone.min(5)
    }

    pub fn next_tone(&self) {
        self.store.change(|used| used.tone = (used.tone + 1) % 6);
    }

    /// Yazıya ya da gruba uyanlar: yazılacak hali ve adı.
    pub fn find(&self, query: &str, group: usize) -> Vec<(String, &'static str)> {
        let tone = self.tone();
        let name = |text: &str| ALL.iter().find(|e| plain(text) == plain(e.text)).map_or("", |e| e.name);
        if query.is_empty() && group == 0 {
            let recent = &self.store.get().recent;
            if !recent.is_empty() {
                return recent.iter().map(|text| (text.clone(), name(text))).collect();
            }
        }
        let words: Vec<&str> = query.split_whitespace().collect();
        // Kelimenin başından uyan, ortasından uyandan önce gelir.
        let score = |e: &Emoji| words.iter().map(|w| if e.words.contains(&format!(" {w}")) { Some(0) } else { e.words.contains(w).then_some(1) }).sum::<Option<u32>>();
        let mut found: Vec<(u32, &Emoji)> = ALL.iter().filter(|e| !query.is_empty() || e.group == group.max(1)).filter_map(|e| Some((score(e)?, e))).collect();
        found.sort_by_key(|(points, _)| *points);
        let most = if query.is_empty() { usize::MAX } else { MOST };
        found.into_iter().take(most).map(|(_, e)| (with_tone(e.text, tone), e.name)).collect()
    }
}

fn plain(text: &str) -> String {
    text.chars().filter(|c| !matches!(c, '\u{1F3FB}'..='\u{1F3FF}' | '\u{FE0F}')).collect()
}

/// Ten rengi alabilen işaretler.
fn has_tone(c: char) -> bool {
    matches!(c as u32,
        0x261D | 0x26F9 | 0x270A..=0x270D | 0x1F385 | 0x1F3C2..=0x1F3C4 | 0x1F3C7 | 0x1F3CA..=0x1F3CC | 0x1F442..=0x1F443 | 0x1F446..=0x1F450
        | 0x1F466..=0x1F469 | 0x1F46B..=0x1F46E | 0x1F470..=0x1F478 | 0x1F47C | 0x1F481..=0x1F483 | 0x1F485..=0x1F487 | 0x1F48F | 0x1F491 | 0x1F4AA
        | 0x1F574..=0x1F575 | 0x1F57A | 0x1F590 | 0x1F595..=0x1F596 | 0x1F645..=0x1F647 | 0x1F64B..=0x1F64F | 0x1F6A3 | 0x1F6B4..=0x1F6B6
        | 0x1F6C0 | 0x1F6CC | 0x1F90C | 0x1F90F | 0x1F918..=0x1F91F | 0x1F926 | 0x1F930..=0x1F939 | 0x1F93D..=0x1F93E | 0x1F977
        | 0x1F9B5..=0x1F9B6 | 0x1F9B8..=0x1F9B9 | 0x1F9BB | 0x1F9CD..=0x1F9CF | 0x1F9D1..=0x1F9DD | 0x1FAC3..=0x1FAC5 | 0x1FAF0..=0x1FAF8)
}

fn with_tone(text: &str, tone: usize) -> String {
    let mut chars = text.chars();
    match (chars.next(), tone) {
        (Some(first), 1..=5) if has_tone(first) => {
            let tone = char::from_u32(0x1F3FA + tone as u32).unwrap_or_default();
            [first, tone].into_iter().chain(chars.as_str().strip_prefix('\u{FE0F}').unwrap_or(chars.as_str()).chars()).collect()
        }
        _ => text.into(),
    }
}

/// Yazıları `side` yüksekliğinde, `wide` genişliğinde resimlere çizer; renksiz
/// olanlar beyazdır, arayüz boyar. COM'u kurulu iş parçacığında çağrılır.
pub fn draw(texts: &[String], wide: u32, side: u32, share: f32) -> Result<Vec<SharedPixelBuffer<Rgba8Pixel>>> {
    unsafe {
        let imaging: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let bitmap = imaging.CreateBitmap(wide, side, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
        let drawing: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let target = drawing.CreateWicBitmapRenderTarget(
            &bitmap,
            &D2D1_RENDER_TARGET_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                ..Default::default()
            },
        )?;
        let writing: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        // Emoji yazı tipi √ ve ¯ gibi işaretleri yanlış yedekten çizdirir.
        let font = if share > 0.6 { w!("Segoe UI Emoji") } else { w!("Segoe UI") };
        let format = writing.CreateTextFormat(font, None, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, side as f32 * share, w!("en-us"))?;
        format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
        format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        let ink = target.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 1.0 }, None)?;
        let area = D2D_RECT_F { left: 0.0, top: 0.0, right: wide as f32, bottom: side as f32 };
        texts
            .iter()
            .map(|text| {
                let units: Vec<u16> = text.encode_utf16().collect();
                target.BeginDraw();
                target.Clear(None);
                target.DrawText(&units, &format, &area, &ink, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, DWRITE_MEASURING_MODE_NATURAL);
                target.EndDraw(None, None)?;
                let mut pixels = SharedPixelBuffer::<Rgba8Pixel>::new(wide, side);
                let bytes = pixels.make_mut_bytes();
                bitmap.CopyPixels(std::ptr::null(), wide * 4, bytes)?;
                bytes.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
                Ok(pixels)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emoji_are_found_in_two_languages() {
        let book = Book::new(&std::env::temp_dir().join("mwt-emoji-yok"));
        assert!(ALL.len() > 1200 && (1..=8).all(|g| ALL.iter().filter(|e| e.group == g).count() > 80));
        assert_eq!(book.find("kalp kirmizi", 0)[0].0, "❤️");
        assert!(book.find("rocket", 0).iter().any(|(e, _)| e == "🚀"));
        assert!(book.find("olmayan bir sey", 0).is_empty());
        // Hiç kullanılmamışsa ilk grup gelir.
        assert_eq!(book.find("", 0)[0].0, "😀");
    }

    #[test]
    fn tones_go_right_after_the_hand() {
        assert_eq!(with_tone("👍", 1), "👍🏻");
        assert_eq!(with_tone("✌️", 5), "✌🏿");
        assert_eq!(with_tone("🧑‍💻", 3), "🧑🏽‍💻");
        assert_eq!(with_tone("🚀", 3), "🚀");
        assert_eq!(plain("🧑🏽‍💻"), plain("🧑‍💻"));
    }

    #[test]
    fn emoji_have_colors() {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let drawn = draw(&["😀".into(), "❤️".into()], 48, 48, 0.74).unwrap();
        let red = drawn[1].as_slice().iter().filter(|p| p.a > 200 && p.r > 180 && p.g < 110).count();
        assert!(red > 200, "{red}");
        assert!(drawn[0].as_slice().iter().any(|p| p.a == 0) && drawn[0].as_slice().iter().any(|p| p.r > 200 && p.g > 150 && p.b < 120));
    }
}
