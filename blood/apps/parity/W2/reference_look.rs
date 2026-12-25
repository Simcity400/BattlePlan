use scene_marks::{ArtId, ArtSize, GlyphId, PlacedGlyph, ShapedText, TextMeasure};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens, TypeFamily, TypeStyle};
use std::sync::atomic::{AtomicU64, Ordering};
use widget_core::art::{ArtAtlas, ArtLook};

pub struct Ruled;
fn wide(c: char, style: &TypeStyle) -> f32 {
    let share = if c.is_ascii_digit() { 0.55 } else if matches!(c, 'i' | 'l' | '.' | ' ' | ',') { 0.25 } else { 0.6 };
    let family = if style.family == TypeFamily::Tables { 1.125 } else { 1.0 };
    share * style.size * family
}
impl TextMeasure for Ruled {
    fn shape(&self, text: &str, style: &TypeStyle, max_width: Option<f32>) -> ShapedText {
        let lay = |text: &str| {
            let mut out = ShapedText { ascent: style.size * 0.75, descent: style.size * 0.25, ..ShapedText::default() };
            for c in text.chars() {
                out.glyphs.push(PlacedGlyph { id: GlyphId(c as u32), x: out.width.round() as i32, y: 0 });
                out.width += wide(c, style);
            }
            out
        };
        let whole = lay(text);
        let Some(max) = max_width.filter(|&max| whole.width > max) else { return whole };
        let mut cut = text.to_owned();
        while cut.pop().is_some() {
            let short = lay(&format!("{cut}…"));
            if short.width <= max {
                return ShapedText { truncated: true, ..short };
            }
        }
        ShapedText { truncated: true, ..lay("") }
    }
    fn width(&self, text: &str, style: &TypeStyle) -> f32 {
        let mut sum = 0.0;
        for c in text.chars() {
            sum += wide(c, style);
        }
        sum
    }
}
pub fn looks() -> Vec<(Tokens, FamilyStyles)> {
    [(Mode::Dark, 1.0), (Mode::Light, 1.25)]
        .map(|(mode, scale)| {
            let t = Tokens::resolve(Theme::built_in(mode), Scale::new(scale).unwrap());
            let styles = t.styles();
            (t, styles)
        })
        .into()
}

pub struct Pictures;
pub static CAME: AtomicU64 = AtomicU64::new(0);
pub static CHANGED: AtomicU64 = AtomicU64::new(0);
const SIZES: [ArtSize; 4] = [[82, 52], [24, 24], [10, 40], [200, 30]];
const LIGHT: [f32; 5] = [0.0, 0.02, 0.2, 0.55, 0.98];
fn number(handle: &str) -> Option<u32> {
    handle.rsplit_once('p').and_then(|(_, n)| n.parse().ok()).or_else(|| handle.contains('/').then(|| handle.bytes().fold(10, |sum, byte| (sum * 31 + u32::from(byte)) % 1000) + 24))
}
impl ArtAtlas for Pictures {
    fn sprite(&self, handle: &str, _: ArtSize) -> Option<ArtId> {
        number(handle).filter(|&n| n != 9 || CAME.load(Ordering::Relaxed) % 2 == 1).map(ArtId)
    }
    fn revision(&self) -> u64 {
        CAME.load(Ordering::Relaxed)
    }
    fn invalidation_revision(&self) -> u64 {
        CHANGED.load(Ordering::Relaxed)
    }
    fn placeholder(&self, sprite: ArtId) -> bool {
        sprite.0 == 8
    }
    fn look(&self, sprite: ArtId) -> Option<ArtLook> {
        let n = sprite.0;
        let size = SIZES[n as usize % 4];
        (n != 7).then(|| ArtLook { size, luminance: LIGHT[n as usize % 5], opaque: n % 3 == 0, content: [n % 20, n % 20 / 2, size[0] - n % 10, size[1] - 1] })
    }
}
