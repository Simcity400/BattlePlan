
use std::cell::RefCell;
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};

use content_reader_layers::ResolvedLayers;
use content_reader_gui::gui::native::{fonts::{self, GlyphSet}, resources};
use std::sync::Arc;
use viewer_gpu::textures::GuiSource;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlyphBox {
    pub width: f32,
    pub height: f32,
    pub xoffset: f32,
    pub yoffset: f32,
    pub xadvance: f32,
    pub uv: [f32; 4],
}

pub trait GlyphMetrics {
    fn advance(&self, ch: char) -> Option<f32>;

    fn line_height(&self) -> f32;

    fn base(&self) -> f32;

    fn glyph(&self, ch: char) -> Option<GlyphBox>;

    fn kerning(&self, a: char, b: char) -> f32 {
        let _ = (a, b);
        0.0
    }

    fn text_color(&self, code: char) -> Option<[f32; 4]> {
        let _ = code;
        None
    }
}

pub(crate) const MAP_FONT: &str = "tahoma_60";
const COLOR_CODE: char = '\u{11}';

type Page = (usize, [f32; 2]);

#[derive(Clone, Debug)]
pub struct Font {
    projection_id: u64,
    pub name: String,
    pub stem: String,
    glyphs: GlyphSet,
    pages: Vec<Option<Page>>,
    pub logged: Vec<String>,
    color: [f32; 4],
    text_colors: BTreeMap<u8, [f32; 4]>,
    global_colors: BTreeMap<u8, [f32; 4]>,
}

fn next_font_id() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl Font {
    pub fn projection_id(&self) -> u64 {
        self.projection_id
    }

    pub fn texture_indices(&self) -> impl Iterator<Item = usize> + '_ {
        self.pages.iter().filter_map(|page| page.map(|(index, _)| index))
    }

    fn empty(name: &str) -> Self {
        Self {
            projection_id: next_font_id(),
            name: name.to_owned(),
            stem: String::new(),
            glyphs: GlyphSet::default(),
            pages: Vec::new(),
            logged: Vec::new(),
            color: [0.0; 4],
            text_colors: BTreeMap::new(),
            global_colors: BTreeMap::new(),
        }
    }

    fn glyph_of(&self, ch: char) -> Option<(&fonts::Glyph, Option<Page>)> {
        let glyph = match self.glyphs.glyphs.get(&(ch as u32)) {
            Some(glyph) => glyph,
            None if matches!(ch, '\u{2014}' | '\u{2013}') => self.glyphs.glyphs.get(&('-' as u32))?,
            None => return None,
        };
        Some((
            glyph,
            self.pages.get(glyph.page as usize).copied().flatten(),
        ))
    }

    pub fn page_of(&self, ch: char) -> Option<usize> {
        self.glyph_of(ch)?.1.map(|(texture, _)| texture)
    }

    pub fn color(&self) -> [f32; 4] {
        self.color
    }

    pub fn text_color(&self, code: char) -> Option<[f32; 4]> {
        let byte = (u32::from(code) & 0xFF) as u8;
        self.text_colors
            .get(&byte)
            .or_else(|| self.global_colors.get(&byte))
            .copied()
    }

    pub fn line_height(&self) -> f32 {
        self.glyphs.line_height.unwrap_or_default() as f32
    }

    pub fn page_count(&self) -> usize {
        self.pages.iter().flatten().count()
    }

    pub fn glyph_count(&self) -> usize {
        self.glyphs.glyphs.len()
    }

    pub fn summary(&self) -> String {
        format!(
            "{} ({}): lineHeight {}, base {}, {} glyphs on {} page(s) in {} file(s)",
            self.name,
            self.stem,
            self.line_height(),
            GlyphMetrics::base(self),
            self.glyph_count(),
            self.page_count(),
            self.pages.len()
        )
    }
}

impl GlyphMetrics for Font {
    fn advance(&self, ch: char) -> Option<f32> {
        self.glyph_of(ch).map(|(glyph, _)| glyph.xadvance as f32)
    }

    fn line_height(&self) -> f32 {
        Font::line_height(self)
    }

    fn base(&self) -> f32 {
        self.glyphs.base.unwrap_or_default() as f32
    }

    fn glyph(&self, ch: char) -> Option<GlyphBox> {
        let (glyph, page) = self.glyph_of(ch)?;
        let Some((_, atlas)) = page else {
            return Some(GlyphBox {
                width: 0.0,
                height: 0.0,
                xoffset: glyph.xoffset as f32,
                yoffset: glyph.yoffset as f32,
                xadvance: glyph.xadvance as f32,
                uv: [0.0; 4],
            });
        };
        Some(GlyphBox {
            width: glyph.width as f32,
            height: glyph.height as f32,
            xoffset: glyph.xoffset as f32,
            yoffset: glyph.yoffset as f32,
            xadvance: glyph.xadvance as f32,
            uv: [
                glyph.x as f32 / atlas[0],
                glyph.y as f32 / atlas[1],
                (glyph.x + glyph.width) as f32 / atlas[0],
                (glyph.y + glyph.height) as f32 / atlas[1],
            ],
        })
    }

    fn kerning(&self, a: char, b: char) -> f32 {
        self.glyphs
            .glyphs
            .get(&(a as u32))
            .and_then(|glyph| glyph.kernings.get(&(b as u32)))
            .map_or(0.0, |amount| *amount as f32)
    }

    fn text_color(&self, code: char) -> Option<[f32; 4]> {
        Font::text_color(self, code)
    }
}

pub fn load(
    layers: &ResolvedLayers,
    interface: &super::sprites::Interface,
    name: &str,
    language: &str,
    images: &mut Vec<GuiSource>,
) -> io::Result<Font> {
    let font = interface
        .registry
        .fonts
        .get(name.as_bytes())
        .ok_or_else(|| invalid(format!("interface/*.gfx declares no bitmapfont {name:?}")))?;
    if !font.facts.refusals.is_empty() {
        return Err(invalid(format!(
            "bitmapfont {name:?} is refused: {}",
            font.facts
                .refusals
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("; ")
        )));
    }
    let family = font.family(format!("l_{language}").as_bytes());
    let failed = RefCell::new(None);
    let recorded = layers.without_overlays();
    let glyphs = fonts::load_glyphs(family, &|path| match layers.read_uncovered_path(path) {
        Ok(bytes) => Some(bytes),
        Err(error) => {
            if let Some(bytes) = recorded
                .as_ref()
                .and_then(|recorded| recorded.read_uncovered_path(path).ok())
            {
                layers.note_overlay_refusal(format!(
                    "font file {} ({error})",
                    String::from_utf8_lossy(path)
                ));
                return Some(bytes);
            }
            if error.kind() != io::ErrorKind::NotFound {
                failed.borrow_mut().get_or_insert(error);
            }
            None
        }
    });
    if let Some(error) = failed.into_inner() {
        return Err(error);
    }
    if glyphs.glyphs.is_empty() {
        return Err(invalid(format!("bitmapfont {name:?} loads no characters")));
    }
    if glyphs.line_height.is_none() || glyphs.base.is_none() {
        return Err(invalid(format!(
            "bitmapfont {name:?}: its first file gives no lineHeight or base"
        )));
    }
    let shared_layers = Arc::new(layers.clone());
    let shared_recorded = recorded.as_ref().cloned().map(Arc::new);
    let mut pages = Vec::with_capacity(glyphs.pages.len());
    let mut logged = Vec::new();
    for (file, texture) in family.files.iter().zip(&glyphs.pages) {
        let fnt = String::from_utf8_lossy(&[file.as_slice(), b".fnt"].concat()).into_owned();
        if glyphs.missing.contains(&fnt) {
            layers.note_refused(format!("font file {fnt}"));
            logged.push(format!(
                "bitmapfont {name:?}: missing font file {fnt}, whose glyphs it does not have"
            ));
            pages.push(None);
            continue;
        }
        match resources::stack_texture_or_recorded_transient(
            layers,
            recorded.as_ref(),
            texture,
            interface.decode,
        )? {
            Ok(page) => {
                pages.push(Some((
                    images.len(),
                    [page.width as f32, page.height as f32],
                )));
                images.push(GuiSource::deferred_stack(
                    Arc::clone(&shared_layers),
                    shared_recorded.clone(),
                    texture.to_vec(),
                    interface.decode,
                    &page.image,
                ));
            }
            Err(failure) if failure.native_failure() => {
                layers.note_refused(format!("font page {}", String::from_utf8_lossy(texture)));
                logged.push(format!(
                    "bitmapfont {name:?} page {failure}; its glyphs advance and draw nothing"
                ));
                pages.push(None);
            }
            Err(failure) => {
                return Err(invalid(format!("bitmapfont {name:?} page {failure}")));
            }
        }
    }
    let [blue, green, red, alpha] = font.facts.color.to_le_bytes();
    Ok(Font {
        projection_id: next_font_id(),
        name: name.to_owned(),
        stem: family
            .files
            .first()
            .map(|file| String::from_utf8_lossy(file).into_owned())
            .unwrap_or_default(),
        glyphs,
        pages,
        logged,
        color: [red, green, blue, alpha].map(|channel| f32::from(channel) / 255.0),
        text_colors: font.facts.text_colors.clone(),
        global_colors: interface.registry.text_colors.as_ref().clone(),
    })
}

pub struct Fonts {
    pub map: Font,
    pub counter: Option<Font>,
    arrow_own: Option<Font>,
    arrow_name: Option<String>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct DeclaredFonts<'a> {
    pub counter: Option<&'a str>,
    pub arrow: Option<&'a str>,
}

impl Fonts {
    pub fn load(
        layers: &ResolvedLayers,
        interface: &super::sprites::Interface,
        language: &str,
        declared: &DeclaredFonts<'_>,
        images: &mut Vec<GuiSource>,
        warnings: &mut Vec<String>,
    ) -> io::Result<Self> {
        let DeclaredFonts { counter, arrow } = *declared;
        let refuse = |what: &str, error: &io::Error| -> io::Result<()> {
            if layers.shows_visual_mods() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("{what} font: {error}"),
                ));
            }
            Ok(())
        };
        let undeclared = |what: &str| -> io::Result<()> {
            refuse(
                what,
                &io::Error::new(io::ErrorKind::NotFound, "no bitmapfont is declared"),
            )
        };
        let resolve = |name: Option<&str>| {
            interface
                .registry
                .fonts
                .get_or_fallback(name.unwrap_or_default().as_bytes())
                .map(|font| String::from_utf8_lossy(&font.facts.name).into_owned())
        };
        let counter = match resolve(counter)
            .map(|name| load(layers, interface, &name, language, images))
        {
            Some(Ok(font)) => Some(font),
            Some(Err(error)) => {
                refuse("unit counter", &error)?;
                warnings.push(format!("Unit counter counts are not drawn: {error}."));
                None
            }
            None => {
                undeclared("unit counter")?;
                warnings
                    .push("Unit counter counts are not drawn: no bitmapfont is declared.".into());
                None
            }
        };
        let map = match resolve(Some(MAP_FONT)) {
            Some(name) => {
                if name != MAP_FONT {
                    warnings.push(format!(
                        "1 map-name font fallback: {MAP_FONT} is absent; using {name}."
                    ));
                }
                let before = images.len();
                let loaded = counter
                    .as_ref()
                    .filter(|font| font.name == name)
                    .cloned()
                    .map(Ok)
                    .unwrap_or_else(|| load(layers, interface, &name, language, images));
                match loaded {
                    Ok(font) => font,
                    Err(error) if error.kind() == io::ErrorKind::InvalidData => {
                        refuse("map-name", &error)?;
                        images.truncate(before);
                        warnings.push(format!(
                            "1 map-name font refusal: {name}: {error}; country and state names are not drawn."
                        ));
                        Font::empty(&name)
                    }
                    Err(error) => return Err(error),
                }
            }
            None => {
                undeclared("map-name")?;
                warnings.push(format!(
                    "1 map-name font refusal: no bitmapfont is declared for {MAP_FONT}; country and state names are not drawn."
                ));
                Font::empty(MAP_FONT)
            }
        };
        let arrow_name = resolve(arrow);
        let loaded = [Some(&map), counter.as_ref()];
        let (arrow_own, arrow_name) = match arrow_name {
            Some(name) if name == map.name && map.glyph_count() == 0 => {
                warnings.push(format!(
                    "1 battle-plan font refusal: {name} also failed as the map-name font; battle-plan labels are not drawn."
                ));
                (None, None)
            }
            Some(name) if find(loaded, &name).is_some() => (None, Some(name)),
            Some(name) => match load(layers, interface, &name, language, images) {
                Ok(font) => (Some(font), Some(name)),
                Err(error) => {
                    refuse("battle-plan", &error)?;
                    warnings.push(format!("Battle-plan labels are not drawn: {error}."));
                    (None, None)
                }
            },
            None => {
                undeclared("battle-plan")?;
                warnings
                    .push("Battle-plan labels are not drawn: no bitmapfont is declared.".into());
                (None, None)
            }
        };
        let mut noted = BTreeSet::new();
        let mut uncovered = BTreeSet::new();
        for font in [Some(&map), counter.as_ref(), arrow_own.as_ref()]
            .into_iter()
            .flatten()
            .filter(|font| noted.insert(font.name.as_str()))
        {
            warnings.extend(
                font.logged
                    .iter()
                    .map(|note| format!("Map text: {note}, as in the game.")),
            );
            uncovered.extend(
                font.glyphs
                    .pages
                    .iter()
                    .filter(|page| !layers.covered_path(page))
                    .map(|page| {
                        String::from_utf8_lossy(page.strip_suffix(b".tga").unwrap_or(page))
                            .into_owned()
                    }),
            );
        }
        if !uncovered.is_empty() {
            warnings.push(format!(
                "Map text: {} font file(s) are outside the content coverage policy and are not hash-verified: {}.",
                uncovered.len(),
                uncovered.into_iter().collect::<Vec<_>>().join(", ")
            ));
        }
        Ok(Self {
            map,
            counter,
            arrow_own,
            arrow_name,
        })
    }

    pub fn arrow(&self) -> Option<&Font> {
        let name = self.arrow_name.as_deref()?;
        self.arrow_own
            .as_ref()
            .or_else(|| find([Some(&self.map), self.counter.as_ref()], name))
    }

    pub fn summary(&self) -> Vec<String> {
        [
            Some(&self.map),
            self.counter.as_ref(),
            self.arrow_own.as_ref(),
        ]
        .into_iter()
        .flatten()
        .map(Font::summary)
        .collect()
    }
}

fn find<'a, const N: usize>(fonts: [Option<&'a Font>; N], name: &str) -> Option<&'a Font> {
    fonts.into_iter().flatten().find(|font| font.name == name)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    Left,
    Centre,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StyledChar {
    pub ch: char,
    pub color: Option<[f32; 4]>,
    pub reset_kerning: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextGlyph {
    pub page: usize,
    pub rect: [f32; 4],
    pub uv: [f32; 4],
    pub color: [f32; 4],
}

pub fn color_runs(text: &str, lookup: impl Fn(char) -> Option<[f32; 4]>) -> Vec<StyledChar> {
    let mut out = Vec::with_capacity(text.len());
    let mut color: Option<[f32; 4]> = None;
    let mut stack: Vec<Option<[f32; 4]>> = Vec::new();
    let mut reset_kerning = false;
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        if ch == COLOR_CODE {
            reset_kerning = true;
            match chars.next() {
                Some('!') if stack.len() > 1 => {
                    color = stack[stack.len() - 2];
                    stack.pop();
                }
                Some('!') => {
                    color = None;
                    stack.push(None);
                }
                Some(code) => {
                    if let Some(found) = lookup(code) {
                        let packed = super::native_text::packed(found);
                        color = Some(packed);
                        stack.push(Some(packed));
                    }
                }
                None => {}
            }
            continue;
        }
        out.push(StyledChar {
            ch,
            color,
            reset_kerning,
        });
        reset_kerning = false;
    }
    out
}


pub fn strip_markup(text: &str) -> String {
    use content_reader_localisation::localisation::{Piece, pieces};
    let mut out = String::with_capacity(text.len());
    for piece in pieces(text) {
        if let Piece::Text(segment) = piece {
            out.push_str(segment);
        }
    }
    out.trim().to_owned()
}

pub fn unsupported_control(text: &str) -> Option<String> {
    use content_reader_localisation::{localisation::Piece, localisation::pieces};
    pieces(text)
        .into_iter()
        .find(|piece| !matches!(piece, Piece::Text(_) | Piece::Colour(_) | Piece::Control14))
        .map(|piece| piece.describe())
}

pub fn measure(font: &Font, text: &str) -> f32 {
    let mut width = 0.0f32;
    let mut previous: Option<char> = None;
    for item in color_runs(text, |_| None) {
        if item.reset_kerning {
            previous = None;
        }
        let Some(advance) = GlyphMetrics::advance(font, item.ch) else {
            continue;
        };
        if let Some(p) = previous {
            width += GlyphMetrics::kerning(font, p, item.ch);
        }
        width += advance;
        previous = Some(item.ch);
    }
    width
}

struct FontGlyphs<'a>(&'a Font);

impl super::native_text::Glyphs for FontGlyphs<'_> {
    fn own(&self, ch: char) -> Option<super::native_text::Glyph> {
        let (glyph, _) = self.0.glyph_of(ch)?;
        Some(super::native_text::Glyph {
            ch,
            advance: glyph.xadvance,
            width: glyph.width,
            height: glyph.height,
            xoffset: glyph.xoffset,
            yoffset: glyph.yoffset,
        })
    }

    fn kerning(&self, a: char, b: char) -> i32 {
        GlyphMetrics::kerning(self.0, a, b) as i32
    }

    fn line_height(&self) -> i32 {
        self.0.line_height() as i32
    }
}

pub fn layout(
    font: &Font,
    text: &str,
    origin: [f32; 2],
    align: Align,
    max_width: Option<f32>,
    color: [f32; 4],
) -> Vec<TextGlyph> {
    layout_truncated(font, text, origin, align, max_width, true, color)
}

struct Exact<'a>(FontGlyphs<'a>);

impl super::native_text::Glyphs for Exact<'_> {
    fn own(&self, ch: char) -> Option<super::native_text::Glyph> {
        self.0.own(ch)
    }

    fn glyph(&self, ch: char) -> Option<super::native_text::Glyph> {
        self.0.own(ch)
    }

    fn kerning(&self, a: char, b: char) -> i32 {
        self.0.kerning(a, b)
    }

    fn line_height(&self) -> i32 {
        self.0.line_height()
    }
}

pub fn layout_truncated(
    font: &Font,
    text: &str,
    origin: [f32; 2],
    align: Align,
    max_width: Option<f32>,
    truncate: bool,
    color: [f32; 4],
) -> Vec<TextGlyph> {
    use super::native_text::{Colors, Glyphs, Limits, Piece, Placement, draw, lay_out};
    let fallback = FontGlyphs(font);
    let exact = Exact(FontGlyphs(font));
    let glyphs: &dyn Glyphs = if max_width.is_some() { &fallback } else { &exact };
    let line = |width: i32, ellipsis: bool| Limits {
        width,
        height: i32::MAX,
        border: [0, 0],
        newlines: false,
        preserve_indent: false,
        ellipsis,
        multiline: false,
        special: true,
        icons_add_height: false,
    };
    let mut chars: Vec<char> = text.chars().collect();
    let width = max_width.map(|limit| limit as i32);
    if let Some(width) = width {
        if width <= 0 {
            return Vec::new();
        }
        let Ok(prepared) = lay_out(glyphs, &|_| None, &chars, line(width, truncate)) else {
            return Vec::new();
        };
        chars = prepared.text;
    }
    let Ok(laid) = lay_out(glyphs, &|_| None, &chars, line(i32::MAX, false)) else {
        return Vec::new();
    };
    let shown = laid.widths.first().copied().unwrap_or(0);
    let offset = match (width, align) {
        (None, _) | (Some(_), Align::Left) => 0,
        (Some(width), Align::Centre) => width / 2 - shown / 2,
        (Some(width), Align::Right) => width - shown,
    };
    let colors = Colors {
        own: color,
        font: &font.text_colors,
        global: &font.global_colors,
    };
    let Ok(pieces) = draw(glyphs, &|_| None, &laid, true, &Placement { top: 0, start: &|_, _| 0 }, &colors) else {
        return Vec::new();
    };
    let [x, y] = [origin[0] + offset as f32, origin[1]];
    let place = |at: [i32; 2], size: [f32; 2]| [x + at[0] as f32, y + at[1] as f32, size[0], size[1]];
    pieces
        .into_iter()
        .filter_map(|piece| match piece {
            Piece::Glyph { ch, at, color } => {
                let metrics = GlyphMetrics::glyph(font, ch)?;
                let page = font.page_of(ch)?;
                (metrics.width > 0.0 && metrics.height > 0.0).then(|| TextGlyph {
                    page,
                    rect: place(at, [metrics.width, metrics.height]),
                    uv: metrics.uv,
                    color,
                })
            }
            Piece::Plate { at, size, color } => Some(TextGlyph {
                page: super::sprites::SOLID_TEXTURE,
                rect: place(at, size.map(|value| value as f32)),
                uv: [0.0, 0.0, 1.0, 1.0],
                color,
            }),
            Piece::Icon { .. } | Piece::Flag { .. } | Piece::Undefined(_) => None,
        })
        .collect()
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}
