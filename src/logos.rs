//! mWT'nin kendi logoları: widget'ların renkli karoları içindeki çizimler.

use std::cell::RefCell;
use std::collections::HashMap;

use slint::Image;

/// Her satırda simge numarası ve 24'lük ızgarada beyaz çizimi.
const DRAWN: &str = include_str!("logos.txt");

/// `glyph` için çizilmiş logo; yoksa boş görüntü döner, yazı tipindeki simge kalır.
pub fn of(glyph: &str) -> Image {
    thread_local!(static MADE: RefCell<HashMap<char, Image>> = RefCell::default());
    let Some(sign) = glyph.chars().next() else { return Image::default() };
    MADE.with_borrow_mut(|made| made.entry(sign).or_insert_with(|| draw(sign).unwrap_or_default()).clone())
}

fn draw(sign: char) -> Option<Image> {
    let number = format!("{:04X}", sign as u32);
    let shapes = DRAWN.lines().find_map(|line| line.strip_prefix(&number)?.strip_prefix(' '))?;
    let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24">{shapes}</svg>"#);
    Image::load_from_svg_data(svg.as_bytes()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_logo_is_a_drawing() {
        for line in DRAWN.lines().filter(|line| !line.starts_with('#')) {
            let sign = u32::from_str_radix(&line[..4], 16).ok().and_then(char::from_u32).unwrap();
            assert_eq!(draw(sign).unwrap().size().width, 24, "{line}");
        }
        assert_eq!(of("").size().width, 0);
        assert_eq!(of("A").size().width, 0);
    }

    #[test]
    fn every_widget_has_a_logo() {
        for kind in crate::widgets::Kind::ALL {
            let glyph = kind.info().glyph;
            assert!(kind.info().style != crate::WidgetStyle::Tile || of(glyph).size().width > 0, "{kind:?} {:X}", glyph.chars().next().unwrap() as u32);
        }
    }
}
