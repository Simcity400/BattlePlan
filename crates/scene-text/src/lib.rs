mod atlas;
mod fonts;

pub use atlas::{AtlasEntry, AtlasStats, AtlasUpload, GlyphAtlas};
pub use fonts::{BundledFont, Catalogue, FontData, FontRole, InstalledFamily, SystemFace, ThemeFace, bundled_fonts, cjk_faces, cjk_faces_ready, tabular_primary_font, theme_faces};

use fonts::{Fonts, Source};
use harfrust::{BufferFlags, Direction, Feature, ShapeOptions, ShapePlan, ShaperInstance, UnicodeBuffer, Variation};
use icu_normalizer::ComposingNormalizerBorrowed;
use icu_properties::props::{BidiMirroringGlyph, Script};
use icu_properties::script::ScriptWithExtensions;
use icu_properties::{CodePointMapData, PropertyNamesShortBorrowed};
use unicode_bidi::{BidiInfo, Level};
use unicode_segmentation::UnicodeSegmentation;
use scene_marks::{GlyphId, PlacedGlyph, ShapedText, TextMeasure};
use scene_style::{TypeFamily, TypeStyle};
use skrifa::instance::Size;
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{MetadataProvider, Tag};
use std::borrow::Cow;
use std::cell::RefCell;
use foldhash::HashMap;
use std::hash::{BuildHasher, Hasher};
use std::sync::{Arc, RwLock};

thread_local! {
    static SHAPE_BUF: RefCell<UnicodeBuffer> = RefCell::new(UnicodeBuffer::new());
}

#[inline]
fn normalize_text(text: &str) -> Cow<'_, str> {
    if text.is_ascii() {
        Cow::Borrowed(text)
    } else {
        ComposingNormalizerBorrowed::new_nfc().normalize(text)
    }
}

#[inline]
fn is_printable_ascii(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| (0x20..0x7f).contains(&b))
}

#[inline]
fn ascii_script(text: &str) -> Option<Script> {
    text.bytes().any(|b| b.is_ascii_alphabetic()).then_some(Script::Latin)
}

pub type Families = [Option<String>; TypeFamily::COUNT];
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use vello_cpu::kurbo::{self, Shape};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct GlyphKey {
    face: u16,
    glyph: u32,
    size_q: u32,
    weight_q: u16,
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Style {
    size: f32,
    weight: f32,
    tabular: bool,
    tracking: f32,
    family: TypeFamily,
}

impl Style {
    fn of(t: &TypeStyle) -> Self {
        Style { size: t.size, weight: f32::from(t.weight), tabular: t.tabular, tracking: t.tracking, family: t.family }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Ink {
    Dark,
    Light,
}

impl Ink {
    pub fn of_tint(rgba: u32) -> Ink {
        let [r, g, b, _] = rgba.to_le_bytes().map(u32::from);
        if 2126 * r + 7152 * g + 722 * b > 1_275_000 { Ink::Light } else { Ink::Dark }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct InkedGlyph {
    pub id: GlyphId,
    pub ink: Ink,
}

impl InkedGlyph {
    pub fn index(self) -> u32 {
        self.id.0 * 2 + u32::from(self.ink == Ink::Light)
    }
}

#[derive(Clone, PartialEq, Eq)]
struct CacheKey {
    text: String,
    size: u32,
    weight: u32,
    tracking: u32,
    tabular: bool,
    max_width: u32,
    first: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GlyphBitmap {
    pub width: u32,
    pub height: u32,
    pub left: i32,
    pub top: i32,
    pub data: Vec<u8>,
}

pub const STEM_DARKENING: [f32; 2] = [0.0, 0.16];
pub const GLYPH_ID_LIMIT: u32 = 1 << 31;
static NEXT_GLYPH: AtomicU32 = AtomicU32::new(0);

pub struct GlyphIds<'a>(std::sync::RwLockReadGuard<'a, Inner>);

impl GlyphIds<'_> {
    pub fn contains(&self, id: GlyphId) -> bool {
        self.0.keys.contains_key(&id.0)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct MissingBox {
    pub left: i16,
    pub top: i16,
    pub width: u16,
    pub height: u16,
}
const SHAPE_CACHE_ENTRIES: usize = 16_384;

fn tabular_safe(c: char) -> bool {
    matches!(c, '0'..='9' | ',' | '.' | '%' | ' ' | '/' | 'k' | 'M' | 'B' | 'K' | '\u{2265}')
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct TextStats {
    pub calls: u64,
    pub composed: u64,
    pub cached: u64,
    pub shaped: u64,
}

struct Numerals {
    ascii: [Option<Option<(GlyphId, f32)>>; 128],
    other: Vec<(char, Option<(GlyphId, f32)>)>,
}

impl Numerals {
    fn width(&self, text: &str, size: f32) -> Option<f32> {
        let mut pen = 0.0f32;
        for c in text.chars() {
            let (_, adv) = self.held(c).filter(|_| tabular_safe(c))??;
            pen += adv * size;
        }
        Some(pen)
    }

    fn held(&self, c: char) -> Option<Option<(GlyphId, f32)>> {
        match c {
            c if c.is_ascii() => self.ascii[c as usize],
            c => self.other.iter().find(|(o, _)| *o == c).map(|(_, v)| *v),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct PlanKey {
    face: u16,
    weight_q: Option<u16>,
    script: Option<harfrust::Script>,
    direction: Direction,
    tabular: bool,
}

struct Inner {
    fonts: Fonts,
    plans: RwLock<HashMap<PlanKey, Arc<ShapePlan>>>,
    numerals: HashMap<(u32, u16), Box<Numerals>>,
    glyphs: HashMap<GlyphKey, GlyphId>,
    keys: HashMap<u32, GlyphKey>,
    instances: HashMap<(u16, u16), ShaperInstance>,
    cache: HashMap<u64, (CacheKey, ShapedText, AtomicU64)>,
    tabular: HashMap<(char, u16), Option<(u32, f32)>>,
    tick: AtomicU64,
    buffer: Option<UnicodeBuffer>,
}

struct AtomicStats {
    calls: AtomicU64,
    composed: AtomicU64,
    cached: AtomicU64,
    shaped: AtomicU64,
}

impl AtomicStats {
    fn new() -> Self {
        Self { calls: AtomicU64::new(0), composed: AtomicU64::new(0), cached: AtomicU64::new(0), shaped: AtomicU64::new(0) }
    }

    fn snapshot(&self) -> TextStats {
        TextStats {
            calls: self.calls.load(Ordering::Relaxed),
            composed: self.composed.load(Ordering::Relaxed),
            cached: self.cached.load(Ordering::Relaxed),
            shaped: self.shaped.load(Ordering::Relaxed),
        }
    }
}

pub struct TextSystem {
    inner: RwLock<Inner>,
    stats: AtomicStats,
    darkening: [f32; 2],
}

impl TextSystem {
    pub fn new() -> Self {
        Self::with_fallback(true)
    }

    pub fn bundled_only() -> Self {
        Self::with_fallback(false)
    }

    pub fn over(catalogue: Arc<Catalogue>) -> Self {
        Self::with_fonts(Fonts::from(Source::Given(catalogue)))
    }

    fn with_fallback(allow_system: bool) -> Self {
        Self::with_fonts(Fonts::new(allow_system))
    }

    fn with_fonts(fonts: Fonts) -> Self {
        TextSystem {
            inner: RwLock::new(Inner {
                fonts,
                plans: RwLock::new(HashMap::default()),
                numerals: HashMap::default(),
                glyphs: HashMap::default(),
                keys: HashMap::default(),
                instances: HashMap::default(),
                cache: HashMap::default(),
                tabular: HashMap::default(),
                tick: AtomicU64::new(0),
                buffer: Some(UnicodeBuffer::new()),
            }),
            stats: AtomicStats::new(),
            darkening: STEM_DARKENING,
        }
    }


    pub fn choose(&self, families: Families) -> bool {
        let mut inner = self.write();
        if !inner.fonts.choose(families) {
            return false;
        }
        inner.cache.clear();
        true
    }

    pub fn glyph_count(&self) -> usize {
        self.read().keys.len()
    }

    pub fn glyphs(&self) -> GlyphIds<'_> {
        GlyphIds(self.read())
    }

    pub fn missing_box(&self, id: GlyphId) -> Option<MissingBox> {
        let inner = self.read();
        let key = inner.keys.get(&id.0).copied()?;
        let face = &inner.fonts.faces[usize::from(key.face)];
        let size = key.size_q as f32 / 64.0;
        let location = face.location(f32::from(key.weight_q));
        let advance = face.font().glyph_metrics(Size::new(size), &location).advance_width(skrifa::GlyphId::new(key.glyph)).unwrap_or(size * 0.5);
        let ascent = (face.ascent * size / face.upem).round();
        let descent = (face.descent * size / face.upem).round();
        let width = (advance.round() - 2.0).max(1.0);
        Some(MissingBox { left: 1, top: -(ascent as i16), width: width as u16, height: (ascent + descent).max(1.0) as u16 })
    }

    pub fn stats(&self) -> TextStats {
        self.stats.snapshot()
    }


    fn read(&self) -> std::sync::RwLockReadGuard<'_, Inner> {
        self.inner.read().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn write(&self) -> std::sync::RwLockWriteGuard<'_, Inner> {
        self.inner.write().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn raster_with(
        inner: &Inner,
        darkening: [f32; 2],
        id: GlyphId,
        ink: Ink,
        path: &mut kurbo::BezPath,
        resources: &mut vello_cpu::Resources,
    ) -> GlyphBitmap {
        let Some(key) = inner.keys.get(&id.0).copied() else { return GlyphBitmap::default() };
        let face = &inner.fonts.faces[usize::from(key.face)];
        let font = face.font();
        let size = key.size_q as f32 / 64.0;
        let location = face.location(f32::from(key.weight_q));
        let Some(outline) = font.outline_glyphs().get(skrifa::GlyphId::new(key.glyph)) else { return GlyphBitmap::default() };
        path.truncate(0);
        let _ = outline.draw(DrawSettings::unhinted(Size::new(size), &location), &mut Pen(path));
        let darken = darkening[usize::from(ink == Ink::Light)] * (size / 12.0).powf(0.4) * ((40.0 - size) / 16.0).clamp(0.0, 1.0);
        let bounds = path.bounding_box().inflate(f64::from(darken), f64::from(darken));
        if path.is_empty() || bounds.width() <= 0.0 || bounds.height() <= 0.0 {
            return GlyphBitmap::default();
        }
        let left = bounds.x0.floor() as i32;
        let top = bounds.y0.floor() as i32;
        let width = (bounds.x1.ceil() as i32 - left).max(1) as u32;
        let height = (bounds.y1.ceil() as i32 - top).max(1) as u32;
        let (w16, h16) = (width.min(u32::from(u16::MAX)) as u16, height.min(u32::from(u16::MAX)) as u16);
        let mut ctx = vello_cpu::RenderContext::new(w16, h16);
        ctx.set_transform(kurbo::Affine::translate((-f64::from(left), -f64::from(top))));
        ctx.set_paint(vello_cpu::color::OpaqueColor::<vello_cpu::color::Srgb>::WHITE);
        ctx.fill_path(path);
        if darken > 0.0 {
            ctx.set_stroke(kurbo::Stroke::new(f64::from(darken)));
            ctx.stroke_path(path);
        }
        let mut dest = vello_cpu::Pixmap::new(w16, h16);
        ctx.render(&mut dest, resources);
        let data = dest.data_as_u8_slice().chunks_exact(4).map(|p| p[3]).collect();
        GlyphBitmap { width, height, left, top, data }
    }

    pub fn raster(&self, id: GlyphId, ink: Ink) -> GlyphBitmap {
        let inner = self.read();
        let mut path = kurbo::BezPath::new();
        let mut resources = vello_cpu::Resources::new();
        Self::raster_with(&inner, self.darkening, id, ink, &mut path, &mut resources)
    }

    pub(crate) fn raster_batch(&self, ids: &[InkedGlyph]) -> Vec<(InkedGlyph, GlyphBitmap)> {
        let inner = self.read();
        let mut path = kurbo::BezPath::new();
        let mut resources = vello_cpu::Resources::new();
        let mut out = Vec::with_capacity(ids.len());
        for &g in ids {
            let bmp = Self::raster_with(&inner, self.darkening, g.id, g.ink, &mut path, &mut resources);
            out.push((g, bmp));
        }
        out
    }

    fn shape_style(&self, text: &str, style: &Style, max_width: Option<f32>) -> ShapedText {
        let text = normalize_text(text);
        let text = &*text;
        self.stats.calls.fetch_add(1, Ordering::Relaxed);
        let parallel = {
            let inner = self.read();
            if let Some(first) = inner.fonts.first_cached(style.family, style.weight) {
                if first.is_none()
                    && let Some(composed) = inner.compose_cached(text, style, max_width, first)
                {
                    self.stats.composed.fetch_add(1, Ordering::Relaxed);
                    return composed;
                }
                if let Some(hit) = inner.lookup_cached(text, style, max_width, first, ShapedText::clone) {
                    self.stats.cached.fetch_add(1, Ordering::Relaxed);
                    return hit;
                }
                if !(first.is_none() && style.tabular && style.tracking == 0.0 && text.chars().all(tabular_safe)) {
                    inner.try_shape_parallel(text, style, max_width, first).map(|shaped| (first, shaped))
                } else {
                    None
                }
            } else {
                None
            }
        };
        if let Some((first, shaped)) = parallel {
            let mut inner = self.write();
            return inner.commit_parallel(text, style, max_width, first, shaped, &self.stats, ShapedText::clone);
        }
        let mut inner = self.write();
        let first = inner.fonts.first(style.family, style.weight);
        if first.is_none()
            && let Some(composed) = inner.compose(text, style, max_width)
        {
            self.stats.composed.fetch_add(1, Ordering::Relaxed);
            return composed;
        }
        inner.cached(text, style, max_width, first, &self.stats, ShapedText::clone)
    }

    fn width_style(&self, text: &str, style: &Style) -> f32 {
        let text = normalize_text(text);
        let text = &*text;
        self.stats.calls.fetch_add(1, Ordering::Relaxed);
        let parallel = {
            let inner = self.read();
            if let Some(first) = inner.fonts.first_cached(style.family, style.weight) {
                if first.is_none()
                    && let Some(w) = inner.numeral_width_cached(text, style, first)
                {
                    self.stats.composed.fetch_add(1, Ordering::Relaxed);
                    return w;
                }
                if let Some(hit) = inner.lookup_cached(text, style, None, first, |s| s.width) {
                    self.stats.cached.fetch_add(1, Ordering::Relaxed);
                    return hit;
                }
                if !(first.is_none() && style.tabular && style.tracking == 0.0 && text.chars().all(tabular_safe)) {
                    inner.try_shape_parallel(text, style, None, first).map(|shaped| (first, shaped))
                } else {
                    None
                }
            } else {
                None
            }
        };
        if let Some((first, shaped)) = parallel {
            let mut inner = self.write();
            return inner.commit_parallel(text, style, None, first, shaped, &self.stats, |s| s.width);
        }
        let mut inner = self.write();
        let first = inner.fonts.first(style.family, style.weight);
        if first.is_none()
            && let Some(w) = inner.numeral_width(text, style)
        {
            self.stats.composed.fetch_add(1, Ordering::Relaxed);
            return w;
        }
        inner.cached(text, style, None, first, &self.stats, |s| s.width)
    }

    fn widest_style<'t>(&self, texts: &mut dyn Iterator<Item = &'t str>, style: &Style) -> f32 {
        let mut widest = 0.0f32;
        let mut unmet: Vec<&str> = Vec::new();
        let (mut composed, mut cached) = (0, 0);
        {
            let inner = self.read();
            let first = inner.fonts.first_cached(style.family, style.weight);
            let numerals = first.and_then(|first| inner.numerals_for(style, first));
            for text in texts {
                let whole = normalize_text(text);
                let sum = numerals.and_then(|numerals| numerals.width(&whole, style.size)).inspect(|_| composed += 1);
                match sum.or_else(|| inner.lookup_cached(&whole, style, None, first?, |s| s.width).inspect(|_| cached += 1)) {
                    Some(width) => widest = widest.max(width),
                    None => unmet.push(text),
                }
            }
        }
        self.stats.calls.fetch_add(composed + cached, Ordering::Relaxed);
        self.stats.composed.fetch_add(composed, Ordering::Relaxed);
        self.stats.cached.fetch_add(cached, Ordering::Relaxed);
        unmet.into_iter().map(|text| self.width_style(text, style)).fold(widest, f32::max)
    }
}

impl Default for TextSystem {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy)]
struct FaceRun {
    face: u16,
    script: Option<Script>,
    start: usize,
    end: usize,
}

#[derive(Clone, Copy)]
pub(crate) struct Segment {
    pub rtl: bool,
    pub script: Option<Script>,
    measure_from: Option<usize>,
}

fn extend_run(runs: &mut Vec<FaceRun>, first: usize, run: FaceRun) {
    match runs[first..].last_mut() {
        Some(r) if r.face == run.face && r.script == run.script => r.end = run.end,
        _ => runs.push(run),
    }
}

fn shaper_script(script: Script) -> Option<harfrust::Script> {
    let name = PropertyNamesShortBorrowed::<Script>::new().get(script)?;
    let tag: [u8; 4] = name.as_bytes().try_into().ok()?;
    harfrust::Script::from_iso15924_tag(Tag::new(&tag))
}

struct Pen<'a>(&'a mut kurbo::BezPath);

impl OutlinePen for Pen<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to((f64::from(x), -f64::from(y)));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to((f64::from(x), -f64::from(y)));
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        self.0.quad_to((f64::from(a), -f64::from(b)), (f64::from(x), -f64::from(y)));
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        self.0.curve_to((f64::from(a), -f64::from(b)), (f64::from(c), -f64::from(d)), (f64::from(x), -f64::from(y)));
    }
    fn close(&mut self) {
        self.0.close_path();
    }
}

#[derive(Default)]
struct Laid {
    glyphs: Vec<PlacedGlyph>,
    pen: f32,
    advances: Vec<(usize, f32)>,
}

#[derive(Default)]
struct RawLaid {
    glyphs: Vec<(u16, u32, i32, i32, Option<GlyphId>)>,
    pen: f32,
    advances: Vec<(usize, f32)>,
}

impl RawLaid {
    fn last_cut(&mut self, max: f32, len: usize) -> usize {
        self.advances.sort_unstable_by_key(|&(byte, _)| byte);
        let mut pen = 0.0;
        let mut after_boundary_cluster = 0;
        for (i, &(_, advance)) in self.advances.iter().enumerate() {
            if pen <= max {
                after_boundary_cluster = i + 1;
            }
            pen += advance;
        }
        self.advances.get(after_boundary_cluster).map_or(len, |&(byte, _)| byte)
    }
}

struct ParallelShaped {
    laid: RawLaid,
    truncated: bool,
    ascent: f32,
    descent: f32,
}

impl Laid {
    fn last_cut(&mut self, max: f32, len: usize) -> usize {
        self.advances.sort_unstable_by_key(|&(byte, _)| byte);
        let mut pen = 0.0;
        let mut after_boundary_cluster = 0;
        for (i, &(_, advance)) in self.advances.iter().enumerate() {
            if pen <= max {
                after_boundary_cluster = i + 1;
            }
            pen += advance;
        }
        self.advances.get(after_boundary_cluster).map_or(len, |&(byte, _)| byte)
    }
}

impl Inner {
    fn plan(&self, shaper: &harfrust::Shaper<'_>, (face, weight_q): (u16, Option<u16>), buffer: &UnicodeBuffer, tabular: bool, features: &[Feature]) -> Arc<ShapePlan> {
        let script = Some(buffer.script()).filter(|script| *script != harfrust::script::UNKNOWN);
        let key = PlanKey { face, weight_q, script, direction: buffer.direction(), tabular };
        if let Some(plan) = self.plans.read().unwrap_or_else(std::sync::PoisonError::into_inner).get(&key) {
            return Arc::clone(plan);
        }
        let plan = Arc::new(ShapePlan::new(shaper, key.direction, script, None, features));
        Arc::clone(self.plans.write().unwrap_or_else(std::sync::PoisonError::into_inner).entry(key).or_insert(plan))
    }

    fn cache_hash(text: &str, style: &Style, max_width: Option<f32>, first: Option<u16>) -> (u64, [u32; 4], u32) {
        let first_bits = first.map_or(u32::MAX, u32::from);
        let bits = [style.size.to_bits(), style.weight.to_bits(), style.tracking.to_bits(), max_width.unwrap_or(f32::INFINITY).to_bits()];
        let mut hasher = foldhash::fast::FixedState::default().build_hasher();
        hasher.write(text.as_bytes());
        hasher.write_u64(u64::from(bits[0]) << 32 | u64::from(bits[1]));
        hasher.write_u64(u64::from(bits[2]) << 32 | u64::from(bits[3]));
        hasher.write_u64(u64::from(first_bits) << 1 | u64::from(style.tabular));
        (hasher.finish(), bits, first_bits)
    }

    fn lookup_cached<R>(&self, text: &str, style: &Style, max_width: Option<f32>, first: Option<u16>, read: impl FnOnce(&ShapedText) -> R) -> Option<R> {
        let (hash, bits, first_bits) = Self::cache_hash(text, style, max_width, first);
        let (key, shaped, used) = self.cache.get(&hash)?;
        if key.text == text && [key.size, key.weight, key.tracking, key.max_width] == bits && key.tabular == style.tabular && key.first == first_bits {
            let tick = self.tick.fetch_add(1, Ordering::Relaxed) + 1;
            used.store(tick, Ordering::Relaxed);
            return Some(read(shaped));
        }
        None
    }

    fn cached<R>(&mut self, text: &str, style: &Style, max_width: Option<f32>, first: Option<u16>, stats: &AtomicStats, read: impl FnOnce(&ShapedText) -> R) -> R {
        let (hash, bits, first_bits) = Self::cache_hash(text, style, max_width, first);
        let tick = self.tick.fetch_add(1, Ordering::Relaxed) + 1;
        if let Some((key, shaped, used)) = self.cache.get(&hash)
            && key.text == text
            && [key.size, key.weight, key.tracking, key.max_width] == bits
            && key.tabular == style.tabular
            && key.first == first_bits
        {
            used.store(tick, Ordering::Relaxed);
            stats.cached.fetch_add(1, Ordering::Relaxed);
            return read(shaped);
        }
        stats.shaped.fetch_add(1, Ordering::Relaxed);
        let shaped = self.shape(text, style, max_width, first);
        let out = read(&shaped);
        if self.cache.len() >= SHAPE_CACHE_ENTRIES {
            let mut ages: Vec<u64> = self.cache.values().map(|(_, _, t)| t.load(Ordering::Relaxed)).collect();
            ages.sort_unstable();
            let cut = ages[ages.len() / 2];
            self.cache.retain(|_, (_, _, t)| t.load(Ordering::Relaxed) > cut);
        }
        let key = CacheKey { text: text.to_owned(), size: bits[0], weight: bits[1], tracking: bits[2], tabular: style.tabular, max_width: bits[3], first: first_bits };
        self.cache.insert(hash, (key, shaped, AtomicU64::new(tick)));
        out
    }

    #[expect(clippy::too_many_arguments, reason = "commits parallel-shaped text into cache under brief write lock")]
    fn commit_parallel<R>(
        &mut self,
        text: &str,
        style: &Style,
        max_width: Option<f32>,
        first: Option<u16>,
        parallel: ParallelShaped,
        stats: &AtomicStats,
        read: impl FnOnce(&ShapedText) -> R,
    ) -> R {
        let (hash, bits, first_bits) = Self::cache_hash(text, style, max_width, first);
        let tick = self.tick.fetch_add(1, Ordering::Relaxed) + 1;
        if let Some((key, shaped, used)) = self.cache.get(&hash)
            && key.text == text
            && [key.size, key.weight, key.tracking, key.max_width] == bits
            && key.tabular == style.tabular
            && key.first == first_bits
        {
            used.store(tick, Ordering::Relaxed);
            stats.cached.fetch_add(1, Ordering::Relaxed);
            return read(shaped);
        }
        stats.shaped.fetch_add(1, Ordering::Relaxed);
        let mut glyphs = Vec::with_capacity(parallel.laid.glyphs.len());
        for (face, gid, x, y, existing) in parallel.laid.glyphs {
            let id = existing.unwrap_or_else(|| self.intern(face, gid, style.size, style.weight));
            glyphs.push(PlacedGlyph { id, x, y });
        }
        let shaped = ShapedText {
            glyphs,
            width: parallel.laid.pen,
            ascent: parallel.ascent,
            descent: parallel.descent,
            truncated: parallel.truncated,
            ..ShapedText::default()
        };
        let out = read(&shaped);
        if self.cache.len() >= SHAPE_CACHE_ENTRIES {
            let mut ages: Vec<u64> = self.cache.values().map(|(_, _, t)| t.load(Ordering::Relaxed)).collect();
            ages.sort_unstable();
            let cut = ages[ages.len() / 2];
            self.cache.retain(|_, (_, _, t)| t.load(Ordering::Relaxed) > cut);
        }
        let key = CacheKey { text: text.to_owned(), size: bits[0], weight: bits[1], tracking: bits[2], tabular: style.tabular, max_width: bits[3], first: first_bits };
        self.cache.insert(hash, (key, shaped, AtomicU64::new(tick)));
        out
    }

    fn shape_run_read(
        &self,
        face: u16,
        text: &str,
        flags: BufferFlags,
        segment: Segment,
        style: &Style,
        laid: &mut RawLaid,
    ) -> Option<()> {
        let size_dev = style.size;
        let f = &self.fonts.faces[usize::from(face)];
        let weight_q = style.weight.round() as u16;
        let instance = if f.has_weight_axis {
            Some(self.instances.get(&(face, weight_q))?)
        } else {
            None
        };
        let tnum = [Feature::new(Tag::new(b"tnum"), 1, ..)];
        let features: &[Feature] = if style.tabular { &tnum } else { &[] };
        let out = SHAPE_BUF.with(|cell| {
            let mut buffer = cell.take();
            buffer.set_flags(flags);
            buffer.push_str(text);
            buffer.guess_segment_properties();
            buffer.set_direction(if segment.rtl { Direction::RightToLeft } else { Direction::LeftToRight });
            if let Some(script) = segment.script.and_then(shaper_script) {
                buffer.set_script(script);
            }
            let font = f.shaping_font();
            let shaper = f.shaper.shaper(&font).instance(instance).build();
            let plan = self.plan(&shaper, (face, f.has_weight_axis.then_some(weight_q)), &buffer, style.tabular, features);
            shaper.shape(buffer, ShapeOptions::new().plan(Some(&plan)).features(features))
        });
        let px = size_dev / f.upem;
        let size_q = (size_dev * 64.0).round() as u32;
        let tracking = style.tracking;
        let mut last_cluster = None;
        for (info, pos) in out.glyph_infos().iter().zip(out.glyph_positions()) {
            let advance = pos.x_advance as f32 * px;
            if last_cluster != Some(info.cluster) {
                if last_cluster.is_some() || !laid.glyphs.is_empty() {
                    laid.pen += tracking;
                }
                last_cluster = Some(info.cluster);
                if let Some(start) = segment.measure_from {
                    laid.advances.push((start + info.cluster as usize, tracking));
                }
            }
            if let Some((_, width)) = laid.advances.last_mut() {
                *width += advance;
            }
            let key = GlyphKey { face, glyph: info.glyph_id, size_q, weight_q };
            let existing = self.glyphs.get(&key).copied();
            laid.glyphs.push((
                face,
                info.glyph_id,
                (laid.pen + pos.x_offset as f32 * px).round() as i32,
                (-(pos.y_offset as f32) * px).round() as i32,
                existing,
            ));
            laid.pen += advance;
        }
        SHAPE_BUF.with(|cell| {
            *cell.borrow_mut() = out.clear();
        });
        Some(())
    }

    fn face_runs_read(&self, text: &str, (offset, rtl, chosen): (usize, bool, Option<u16>), runs: &mut Vec<FaceRun>) -> Option<()> {
        let first = runs.len();
        let scripts = CodePointMapData::<Script>::new();
        let mirrors = CodePointMapData::<BidiMirroringGlyph>::new();
        let clusters: Vec<(usize, &str)> = text.grapheme_indices(true).collect();
        let extensions = ScriptWithExtensions::new();
        let own: Vec<Option<Script>> = clusters
            .iter()
            .map(|(_, g)| g.chars().map(|c| scripts.get(c)).find(|s| ![Script::Common, Script::Inherited, Script::Unknown].contains(s)))
            .collect();
        let mut following: Vec<Option<Script>> = vec![None; own.len()];
        for k in (0..own.len().saturating_sub(1)).rev() {
            following[k] = own[k + 1].or(following[k + 1]);
        }
        let mut resolved: Vec<Option<Script>> = Vec::with_capacity(own.len());
        for (k, (_, g)) in clusters.iter().enumerate() {
            let previous = resolved.last().copied().flatten();
            let allows = |s: Script| g.chars().next().is_some_and(|c| extensions.has_script(c, s));
            resolved.push(own[k].or(match (previous, following[k]) {
                (Some(p), _) if allows(p) => Some(p),
                (_, Some(n)) if allows(n) => Some(n),
                (p, n) => p.or(n),
            }));
        }
        let mut cluster: Vec<char> = Vec::new();
        for (&(a, g), script) in clusters.iter().zip(resolved) {
            let (a, b) = (offset + a, offset + a + g.len());
            cluster.clear();
            cluster.extend(g.chars());
            if rtl {
                cluster.extend(g.chars().filter_map(|c| mirrors.get(c).mirroring_glyph));
            }
            let current = runs[first..].last().map(|r| r.face);
            let matched = if cluster.len() > 1 {
                self.fonts.face_for_cluster_cached(&cluster, current, chosen)?
            } else {
                None
            };
            match matched {
                Some(face) => extend_run(runs, first, FaceRun { face, script, start: a, end: b }),
                None => {
                    let chars: Vec<char> = g.chars().collect();
                    let mut at = a;
                    let mut k = 0;
                    while k < chars.len() {
                        let unit = if chars.get(k + 1).is_some_and(|&c| fonts::variation_selector(c)) { &chars[k..k + 2] } else { &chars[k..k + 1] };
                        let current = runs[first..].last().map(|r| r.face);
                        let paired = if unit.len() == 2 {
                            self.fonts.face_for_cluster_cached(unit, current, chosen)?
                        } else {
                            None
                        };
                        let face = match paired {
                            Some(face) => face,
                            None => self.fonts.face_for_cached(unit[0], current, chosen)?.unwrap_or(0),
                        };
                        let len: usize = unit.iter().map(|c| c.len_utf8()).sum();
                        extend_run(runs, first, FaceRun { face, script, start: at, end: at + len });
                        at += len;
                        k += unit.len();
                    }
                }
            }
        }
        Some(())
    }

    fn lay_read(&self, text: &str, style: &Style, levels: Option<&[Level]>, first: Option<u16>, measure: bool) -> Option<RawLaid> {
        let mut laid = RawLaid::default();
        let face_idx = first.unwrap_or(0);
        if is_printable_ascii(text) && self.fonts.faces[usize::from(face_idx)].covers_ascii {
            let segment = Segment { rtl: false, script: ascii_script(text), measure_from: measure.then_some(0) };
            self.shape_run_read(face_idx, text, BufferFlags::BEGINNING_OF_TEXT | BufferFlags::END_OF_TEXT, segment, style, &mut laid)?;
            return Some(laid);
        }
        let levels_vec;
        let levels = match levels {
            Some(l) => l,
            None => {
                levels_vec = BidiInfo::new(text, None).paragraphs.iter().map(|p| p.level).collect::<Vec<_>>();
                &levels_vec
            }
        };
        let mut runs: Vec<(FaceRun, bool)> = Vec::new();
        let mut faces: Vec<FaceRun> = Vec::new();
        for (i, outer) in BidiInfo::new(text, None).paragraphs.iter().enumerate() {
            let start = outer.range.start;
            let part = &text[outer.range.clone()];
            let bidi = BidiInfo::new(part, Some(levels.get(i).copied().unwrap_or(outer.level)));
            for para in &bidi.paragraphs {
                let (line, visual) = bidi.visual_runs(para, para.range.clone());
                for r in visual {
                    let rtl = line[r.start].is_rtl();
                    faces.clear();
                    self.face_runs_read(&part[r.clone()], (start + r.start, rtl, first), &mut faces)?;
                    if rtl {
                        faces.reverse();
                    }
                    runs.extend(faces.iter().map(|&f| (f, rtl)));
                }
            }
        }
        for (run, rtl) in runs {
            let mut flags = BufferFlags::empty();
            if run.start == 0 {
                flags |= BufferFlags::BEGINNING_OF_TEXT;
            }
            if run.end == text.len() {
                flags |= BufferFlags::END_OF_TEXT;
            }
            let segment = Segment { rtl, script: run.script, measure_from: measure.then_some(run.start) };
            self.shape_run_read(run.face, &text[run.start..run.end], flags, segment, style, &mut laid)?;
        }
        Some(laid)
    }

    fn try_shape_parallel(&self, text: &str, style: &Style, max_width: Option<f32>, first: Option<u16>) -> Option<ParallelShaped> {
        let face_idx = first.unwrap_or(0);
        let ascii_fast = is_printable_ascii(text) && self.fonts.faces[usize::from(face_idx)].covers_ascii;
        let levels: Option<Vec<Level>> = if ascii_fast {
            None
        } else {
            Some(BidiInfo::new(text, None).paragraphs.iter().map(|p| p.level).collect())
        };
        let mut laid = self.lay_read(text, style, levels.as_deref(), first, max_width.is_some())?;
        let truncated = max_width.is_some_and(|max| laid.pen > max + 0.01);
        if let Some(max) = max_width.filter(|_| truncated) {
            let last = laid.last_cut(max, text.len());
            let mut kept = String::with_capacity(last + 3);
            let mut result = None;
            if ascii_fast && self.fonts.faces[usize::from(face_idx)].covers_ellipsis {
                for end in (0..=last).rev() {
                    kept.clear();
                    kept.push_str(&text[..end]);
                    kept.push('\u{2026}');
                    let mut candidate = RawLaid::default();
                    let segment = Segment { rtl: false, script: ascii_script(&kept), measure_from: None };
                    self.shape_run_read(
                        face_idx,
                        &kept,
                        BufferFlags::BEGINNING_OF_TEXT | BufferFlags::END_OF_TEXT,
                        segment,
                        style,
                        &mut candidate,
                    )?;
                    if candidate.pen <= max {
                        result = Some(candidate);
                        break;
                    }
                }
            } else {
                let ends: Vec<usize> = text.grapheme_indices(true).map(|(i, _)| i).take_while(|&i| i <= last).collect();
                for &end in ends.iter().rev() {
                    kept.clear();
                    kept.push_str(&text[..end]);
                    kept.push('\u{2026}');
                    let candidate = self.lay_read(&kept, style, levels.as_deref(), first, false)?;
                    if candidate.pen <= max {
                        result = Some(candidate);
                        break;
                    }
                }
            }
            laid = result.unwrap_or_default();
        }
        let primary = self.fonts.face(first);
        let ascent = primary.ascent * style.size / primary.upem;
        let descent = primary.descent * style.size / primary.upem;
        Some(ParallelShaped { laid, truncated, ascent, descent })
    }

    fn numerals_for(&self, style: &Style, first: Option<u16>) -> Option<&Numerals> {
        let safe = style.tabular && style.tracking == 0.0 && first.is_none();
        self.numerals.get(&(style.size.to_bits(), style.weight.round() as u16)).filter(|_| safe).map(|table| &**table)
    }

    fn numeral_width_cached(&self, text: &str, style: &Style, first: Option<u16>) -> Option<f32> {
        self.numerals_for(style, first)?.width(text, style.size)
    }

    fn compose_cached(&self, text: &str, style: &Style, max_width: Option<f32>, first: Option<u16>) -> Option<ShapedText> {
        let table = self.numerals_for(style, first)?;
        let width = table.width(text, style.size)?;
        if max_width.is_some_and(|m| width > m + 0.01) {
            return None;
        }
        let mut glyphs = Vec::with_capacity(text.len());
        let mut pen = 0.0f32;
        for c in text.chars() {
            let (id, adv) = table.held(c)??;
            glyphs.push(PlacedGlyph { id, x: pen.round() as i32, y: 0 });
            pen += adv * style.size;
        }
        let primary = self.fonts.primary();
        let ascent = primary.ascent * style.size / primary.upem;
        let descent = primary.descent * style.size / primary.upem;
        Some(ShapedText { glyphs, width: pen, ascent, descent, ..ShapedText::default() })
    }

    fn numeral(&mut self, c: char, style: &Style) -> Option<(GlyphId, f32)> {
        let key = (style.size.to_bits(), style.weight.round() as u16);
        if let Some(table) = self.numerals.get(&key) {
            let hit = match c {
                c if c.is_ascii() => table.ascii[c as usize],
                c => table.other.iter().find(|(o, _)| *o == c).map(|(_, v)| *v),
            };
            if let Some(hit) = hit {
                return hit;
            }
        }
        let found = self.tabular_glyph(c, style.weight).map(|(gid, adv)| (self.intern(0, gid, style.size, style.weight), adv));
        let table = self.numerals.entry(key).or_insert_with(|| Box::new(Numerals { ascii: [None; 128], other: Vec::new() }));
        if c.is_ascii() {
            table.ascii[c as usize] = Some(found);
        } else {
            table.other.push((c, found));
        }
        found
    }

    fn numeral_width(&mut self, text: &str, style: &Style) -> Option<f32> {
        if !(style.tabular && style.tracking == 0.0 && text.chars().all(tabular_safe)) || self.fonts.first(style.family, style.weight).is_some() {
            return None;
        }
        let mut pen = 0.0f32;
        for c in text.chars() {
            let (_, adv) = self.numeral(c, style)?;
            pen += adv * style.size;
        }
        Some(pen)
    }

    fn compose(&mut self, text: &str, style: &Style, max_width: Option<f32>) -> Option<ShapedText> {
        let width = self.numeral_width(text, style)?;
        if max_width.is_some_and(|m| width > m + 0.01) {
            return None;
        }
        let mut glyphs = Vec::with_capacity(text.len());
        let mut pen = 0.0f32;
        for c in text.chars() {
            let (id, adv) = self.numeral(c, style)?;
            glyphs.push(PlacedGlyph { id, x: pen.round() as i32, y: 0 });
            pen += adv * style.size;
        }
        let primary = self.fonts.primary();
        let ascent = primary.ascent * style.size / primary.upem;
        let descent = primary.descent * style.size / primary.upem;
        Some(ShapedText { glyphs, width: pen, ascent, descent, ..ShapedText::default() })
    }

    fn intern(&mut self, face: u16, glyph: u32, size_dev: f32, weight: f32) -> GlyphId {
        let key = GlyphKey { face, glyph, size_q: (size_dev * 64.0).round() as u32, weight_q: weight.round() as u16 };
        if let Some(&id) = self.glyphs.get(&key) {
            return id;
        }
        let id = GlyphId(NEXT_GLYPH.fetch_add(1, Ordering::Relaxed));
        assert!(id.0 < GLYPH_ID_LIMIT, "more than {GLYPH_ID_LIMIT} glyphs were interned in this process");
        self.keys.insert(id.0, key);
        self.glyphs.insert(key, id);
        id
    }

    fn ensure_instance(&mut self, face: u16, weight: f32) -> Option<(u16, u16)> {
        if !self.fonts.faces[usize::from(face)].has_weight_axis {
            return None;
        }
        let key = (face, weight.round() as u16);
        let fonts = &self.fonts;
        self.instances.entry(key).or_insert_with(|| {
            ShaperInstance::from_variations(&fonts.faces[usize::from(face)].shaping_font(), [Variation { tag: Tag::new(b"wght"), value: weight }])
        });
        Some(key)
    }

    fn shape_run(&mut self, face: u16, text: &str, flags: BufferFlags, segment: Segment, style: &Style, laid: &mut Laid) {
        let size_dev = style.size;
        let mut buffer = self.buffer.take().unwrap_or_default();
        buffer.set_flags(flags);
        buffer.push_str(text);
        buffer.guess_segment_properties();
        buffer.set_direction(if segment.rtl { Direction::RightToLeft } else { Direction::LeftToRight });
        if let Some(script) = segment.script.and_then(shaper_script) {
            buffer.set_script(script);
        }
        let tnum = [Feature::new(Tag::new(b"tnum"), 1, ..)];
        let features: &[Feature] = if style.tabular { &tnum } else { &[] };
        let instance_key = self.ensure_instance(face, style.weight);
        let out = {
            let instance = instance_key.and_then(|k| self.instances.get(&k));
            let f = &self.fonts.faces[usize::from(face)];
            let font = f.shaping_font();
            let shaper = f.shaper.shaper(&font).instance(instance).build();
            let plan = self.plan(&shaper, (face, instance_key.map(|(_, weight_q)| weight_q)), &buffer, style.tabular, features);
            shaper.shape(buffer, ShapeOptions::new().plan(Some(&plan)).features(features))
        };
        let px = size_dev / self.fonts.faces[usize::from(face)].upem;
        let tracking = style.tracking;
        let mut last_cluster = None;
        for (info, pos) in out.glyph_infos().iter().zip(out.glyph_positions()) {
            let advance = pos.x_advance as f32 * px;
            if last_cluster != Some(info.cluster) {
                if last_cluster.is_some() || !laid.glyphs.is_empty() {
                    laid.pen += tracking;
                }
                last_cluster = Some(info.cluster);
                if let Some(start) = segment.measure_from {
                    laid.advances.push((start + info.cluster as usize, tracking));
                }
            }
            if let Some((_, width)) = laid.advances.last_mut() {
                *width += advance;
            }
            let id = self.intern(face, info.glyph_id, size_dev, style.weight);
            laid.glyphs.push(PlacedGlyph {
                id,
                x: (laid.pen + pos.x_offset as f32 * px).round() as i32,
                y: (-(pos.y_offset as f32) * px).round() as i32,
            });
            laid.pen += advance;
        }
        self.buffer = Some(out.clear());
    }

    fn tabular_glyph(&mut self, c: char, weight: f32) -> Option<(u32, f32)> {
        let wq = weight.round() as u16;
        if let Some(&hit) = self.tabular.get(&(c, wq)) {
            return hit;
        }
        let mut probe = Laid::default();
        let mut s = [0u8; 4];
        let upem = self.fonts.primary().upem;
        let found = if self.fonts.faces[0].covers(c) {
            self.shape_run(0, c.encode_utf8(&mut s), BufferFlags::empty(), Segment { rtl: false, script: None, measure_from: None }, &Style { size: upem, weight, tabular: true, tracking: 0.0, family: TypeFamily::Interface }, &mut probe);
            (probe.glyphs.len() == 1).then(|| (self.keys[&probe.glyphs[0].id.0].glyph, probe.pen / upem))
        } else {
            None
        };
        self.tabular.insert((c, wq), found);
        found
    }

    fn shape(&mut self, text: &str, style: &Style, max_width: Option<f32>, first: Option<u16>) -> ShapedText {
        let levels: Vec<Level> = BidiInfo::new(text, None).paragraphs.iter().map(|p| p.level).collect();
        let mut laid = self.lay(text, style, &levels, first, max_width.is_some());
        let truncated = max_width.is_some_and(|max| laid.pen > max + 0.01);
        if let Some(max) = max_width.filter(|_| truncated) {
            let last = laid.last_cut(max, text.len());
            laid = self.truncate(text, style, max, &levels, first, last);
        }
        let primary = self.fonts.face(first);
        let ascent = primary.ascent * style.size / primary.upem;
        let descent = primary.descent * style.size / primary.upem;
        ShapedText { glyphs: laid.glyphs, width: laid.pen, ascent, descent, truncated, ..ShapedText::default() }
    }

    fn truncate(&mut self, text: &str, style: &Style, max: f32, levels: &[Level], first: Option<u16>, last: usize) -> Laid {
        let mut kept = String::with_capacity(last + 3);
        let ends: Vec<usize> = text.grapheme_indices(true).map(|(i, _)| i).take_while(|&i| i <= last).collect();
        for &end in ends.iter().rev() {
            kept.clear();
            kept.push_str(&text[..end]);
            kept.push('\u{2026}');
            let l = self.lay(&kept, style, levels, first, false);
            if l.pen <= max {
                return l;
            }
        }
        Laid::default()
    }

    fn face_runs(&mut self, text: &str, (offset, rtl, chosen): (usize, bool, Option<u16>), runs: &mut Vec<FaceRun>) {
        let first = runs.len();
        let scripts = CodePointMapData::<Script>::new();
        let mirrors = CodePointMapData::<BidiMirroringGlyph>::new();
        let clusters: Vec<(usize, &str)> = text.grapheme_indices(true).collect();
        let extensions = ScriptWithExtensions::new();
        let own: Vec<Option<Script>> = clusters
            .iter()
            .map(|(_, g)| g.chars().map(|c| scripts.get(c)).find(|s| ![Script::Common, Script::Inherited, Script::Unknown].contains(s)))
            .collect();
        let mut following: Vec<Option<Script>> = vec![None; own.len()];
        for k in (0..own.len().saturating_sub(1)).rev() {
            following[k] = own[k + 1].or(following[k + 1]);
        }
        let mut resolved: Vec<Option<Script>> = Vec::with_capacity(own.len());
        for (k, (_, g)) in clusters.iter().enumerate() {
            let previous = resolved.last().copied().flatten();
            let allows = |s: Script| g.chars().next().is_some_and(|c| extensions.has_script(c, s));
            resolved.push(own[k].or(match (previous, following[k]) {
                (Some(p), _) if allows(p) => Some(p),
                (_, Some(n)) if allows(n) => Some(n),
                (p, n) => p.or(n),
            }));
        }
        let mut cluster: Vec<char> = Vec::new();
        for (&(a, g), script) in clusters.iter().zip(resolved) {
            let (a, b) = (offset + a, offset + a + g.len());
            cluster.clear();
            cluster.extend(g.chars());
            if rtl {
                cluster.extend(g.chars().filter_map(|c| mirrors.get(c).mirroring_glyph));
            }
            let current = runs[first..].last().map(|r| r.face);
            match (cluster.len() > 1).then(|| self.fonts.face_for_cluster(&cluster, current, chosen)).flatten() {
                Some(face) => extend_run(runs, first, FaceRun { face, script, start: a, end: b }),
                None => {
                    let chars: Vec<char> = g.chars().collect();
                    let mut at = a;
                    let mut k = 0;
                    while k < chars.len() {
                        let unit = if chars.get(k + 1).is_some_and(|&c| fonts::variation_selector(c)) { &chars[k..k + 2] } else { &chars[k..k + 1] };
                        let current = runs[first..].last().map(|r| r.face);
                        let paired = (unit.len() == 2).then(|| self.fonts.face_for_cluster(unit, current, chosen)).flatten();
                        let face = paired.or_else(|| self.fonts.face_for(unit[0], current, chosen)).unwrap_or(0);
                        let len: usize = unit.iter().map(|c| c.len_utf8()).sum();
                        extend_run(runs, first, FaceRun { face, script, start: at, end: at + len });
                        at += len;
                        k += unit.len();
                    }
                }
            }
        }
    }

    fn lay(&mut self, text: &str, style: &Style, levels: &[Level], first: Option<u16>, measure: bool) -> Laid {
        let mut laid = Laid::default();
        let face_idx = first.unwrap_or(0);
        if is_printable_ascii(text) && self.fonts.faces[usize::from(face_idx)].covers_ascii {
            let segment = Segment { rtl: false, script: ascii_script(text), measure_from: measure.then_some(0) };
            self.shape_run(face_idx, text, BufferFlags::BEGINNING_OF_TEXT | BufferFlags::END_OF_TEXT, segment, style, &mut laid);
            return laid;
        }
        let mut runs: Vec<(FaceRun, bool)> = Vec::new();
        let mut faces: Vec<FaceRun> = Vec::new();
        for (i, outer) in BidiInfo::new(text, None).paragraphs.iter().enumerate() {
            let start = outer.range.start;
            let part = &text[outer.range.clone()];
            let bidi = BidiInfo::new(part, Some(levels.get(i).copied().unwrap_or(outer.level)));
            for para in &bidi.paragraphs {
                let (line, visual) = bidi.visual_runs(para, para.range.clone());
                for r in visual {
                    let rtl = line[r.start].is_rtl();
                    faces.clear();
                    self.face_runs(&part[r.clone()], (start + r.start, rtl, first), &mut faces);
                    if rtl {
                        faces.reverse();
                    }
                    runs.extend(faces.iter().map(|&f| (f, rtl)));
                }
            }
        }
        for (run, rtl) in runs {
            let mut flags = BufferFlags::empty();
            if run.start == 0 {
                flags |= BufferFlags::BEGINNING_OF_TEXT;
            }
            if run.end == text.len() {
                flags |= BufferFlags::END_OF_TEXT;
            }
            let segment = Segment { rtl, script: run.script, measure_from: measure.then_some(run.start) };
            self.shape_run(run.face, &text[run.start..run.end], flags, segment, style, &mut laid);
        }
        laid
    }
}

impl TextMeasure for TextSystem {
    fn shape(&self, text: &str, style: &TypeStyle, max_width: Option<f32>) -> ShapedText {
        self.shape_style(text, &Style::of(style), max_width)
    }

    fn width(&self, text: &str, style: &TypeStyle) -> f32 {
        self.width_style(text, &Style::of(style))
    }

    fn widest<'t>(&self, texts: &mut dyn Iterator<Item = &'t str>, style: &TypeStyle) -> f32 {
        self.widest_style(texts, &Style::of(style))
    }
}
