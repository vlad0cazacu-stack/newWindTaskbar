//! GIF arama: KLIPY'ye doğrudan sorulur, araya bizim bir sunucumuz girmez ve
//! kişiyi tanıtan hiçbir şey gönderilmez. KLIPY uygulamayı bir anahtarla tanır;
//! anahtar derlenirken eklenir, kullanıcıdan hiçbir şey istenmez.

use std::io::Cursor;
use std::path::PathBuf;
use std::time::Duration;

use image::AnimationDecoder;
use image::codecs::gif::GifDecoder;
use serde_json::Value;
use slint::{Rgba8Pixel, SharedPixelBuffer};

use crate::http::{Call, encode};
use crate::lang::{self, tr};
use crate::vault;

const HOST: &str = "api.klipy.com";
/// mWT'nin KLIPY'deki kaydı. Kodda durmaz, derleyen ortamdan gelir.
const KEY: Option<&str> = option_env!("MWT_GIF_KEY");
/// Oynatılan önizlemenin en çok bu kadar karesi açılır.
const FRAMES: usize = 60;

#[derive(Clone, Debug, PartialEq)]
pub struct Gif {
    /// Önizleme ve yapıştırılan dosyanın adresleri.
    pub small: String,
    pub full: String,
    /// Boyunun enine oranı.
    pub ratio: f32,
    pub name: String,
}

/// Anahtarsız derlenmiş mWT'de GIF bölümü görünmez. Eski sürümde kendi
/// anahtarını eklemiş olanınki çalışmaya devam eder.
pub fn key() -> Option<String> {
    KEY.map(str::trim).filter(|key| !key.is_empty()).map(str::to_owned).or_else(|| vault::read("gif"))
}

fn locale() -> String {
    let code = lang::code();
    let land = match code {
        "en" => "US".into(),
        "ar" => "SA".into(),
        "fa" => "IR".into(),
        "zh" => "CN".into(),
        "ko" => "KR".into(),
        code => code.to_uppercase(),
    };
    format!("{code}_{land}")
}

/// Aranan yoksa öne çıkanlar. Bekletir.
pub fn find(key: &str, query: &str) -> Result<Vec<Gif>, String> {
    let what = if query.is_empty() { "trending?".into() } else { format!("search?q={}&", encode(query)) };
    let path = format!("/api/v1/{}/gifs/{what}per_page=24&content_filter=medium&locale={}", encode(key), locale());
    let (status, body) = Call { host: HOST, path: &path, ..Default::default() }.send()?;
    match status {
        200 => Ok(parse(&body)),
        401 | 403 | 404 => Err(tr("GIF'lere şu an ulaşılamıyor").into()),
        429 => Err(tr("Şu an çok arama yapılıyor, biraz sonra yine dene").into()),
        _ => Err(trf!("{} {} döndürdü", HOST, status)),
    }
}

fn parse(body: &str) -> Vec<Gif> {
    let Ok(answer) = serde_json::from_str::<Value>(body) else { return Vec::new() };
    let items = answer["data"]["data"].as_array().or_else(|| answer["data"].as_array());
    items.into_iter().flatten().filter_map(gif).collect()
}

/// Dosyası olmayan satırlar, reklamlar gibi, atlanır.
fn gif(item: &Value) -> Option<Gif> {
    let files = [&item["file"], &item["files"]].into_iter().find(|f| f.is_object())?;
    let pick = |sizes: [&str; 4]| sizes.into_iter().map(|size| &files[size]["gif"]).find(|f| f["url"].as_str().is_some_and(|u| u.starts_with("https://")));
    let (small, full) = (pick(["sm", "xs", "md", "hd"])?, pick(["md", "hd", "sm", "xs"])?);
    let side = |name: &str| small[name].as_f64().filter(|v| *v > 0.0);
    let ratio = side("width").zip(side("height")).map_or(0.75, |(w, h)| (h / w) as f32);
    let url = |file: &Value| file["url"].as_str().unwrap_or_default().to_owned();
    Some(Gif { small: url(small), full: url(full), ratio: ratio.clamp(0.4, 1.8), name: item["title"].as_str().unwrap_or("GIF").into() })
}

/// `large`: yapıştırılacak dosya; önizlemeler küçük kalmalı.
pub fn fetch(url: &str, large: bool) -> Result<Vec<u8>, String> {
    let rest = url.strip_prefix("https://").ok_or("https değil")?;
    let (host, path) = rest.find('/').map_or((rest, "/"), |at| rest.split_at(at));
    let (status, body) = Call { host, path, large, ..Default::default() }.bytes()?;
    if status == 200 && body.starts_with(b"GIF8") { Ok(body) } else { Err(trf!("{} {} döndürdü", host, status)) }
}

/// Oynayan önizlemenin bellekte kaplayabileceği en çok yer.
const ROOM: usize = 48 << 20;

/// GIF'in kareleri ve ekranda kalma süreleri.
pub fn frames(bytes: &[u8], most: usize) -> Vec<(SharedPixelBuffer<Rgba8Pixel>, Duration)> {
    let Ok(decoder) = GifDecoder::new(Cursor::new(bytes)) else { return Vec::new() };
    let frames = decoder.into_frames().take(most.min(FRAMES)).map_while(Result::ok);
    let mut room = ROOM;
    frames
        .take_while(move |frame| {
            let size = frame.buffer().len();
            let fits = size <= room;
            room = room.saturating_sub(size);
            fits
        })
        .map(|frame| {
            // Süresi yazılmamış kareler tarayıcılardaki gibi onda bir saniye durur.
            let delay = Duration::from(frame.delay());
            let delay = if delay < Duration::from_millis(20) { Duration::from_millis(100) } else { delay };
            let picture = frame.into_buffer();
            (SharedPixelBuffer::clone_from_slice(picture.as_raw(), picture.width(), picture.height()), delay)
        })
        .collect()
}

/// Yapıştırılacak dosya. Uygulama onu okumadan silinmesin diye son birkaçı durur.
pub fn keep(bytes: &[u8]) -> std::io::Result<PathBuf> {
    let dir = std::env::temp_dir().join("mWT GIF");
    std::fs::create_dir_all(&dir)?;
    let mut old: Vec<_> = std::fs::read_dir(&dir)?.flatten().filter(|f| f.path().extension().is_some_and(|e| e == "gif")).collect();
    old.sort_by_key(|f| std::cmp::Reverse(f.metadata().and_then(|m| m.modified()).ok()));
    for file in old.iter().skip(9) {
        let _ = std::fs::remove_file(file.path());
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_millis());
    let path = dir.join(format!("mwt-{now}.gif"));
    std::fs::write(&path, bytes)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_read_and_ads_are_skipped() {
        let file = |n: &str| format!(r#"{{"gif":{{"url":"https://a.b/{n}.gif","width":200,"height":100}}}}"#);
        let body = format!(
            r#"{{"result":true,"data":{{"data":[{{"title":"kedi","file":{{"sm":{},"md":{}}}}},{{"type":"ad","content":"x"}},{{"files":{{"hd":{}}}}},{{"file":{{"sm":{{"gif":{{"url":"http://a.b/c.gif"}}}}}}}}]}}}}"#,
            file("k"), file("o"), file("b")
        );
        let found = parse(&body);
        assert_eq!(found.len(), 2);
        assert_eq!((found[0].small.as_str(), found[0].full.as_str(), found[0].ratio), ("https://a.b/k.gif", "https://a.b/o.gif", 0.5));
        assert_eq!(found[1].small, "https://a.b/b.gif");
        assert!(parse("<html>").is_empty() && parse("{}").is_empty());
    }

    #[test]
    fn broken_pictures_have_no_frames() {
        assert!(frames(b"GIF89a", 5).is_empty());
    }
}
