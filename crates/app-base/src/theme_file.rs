use std::collections::BTreeMap;
use std::path::Path;

use app_state::settings::{Backdrop, Corner, CornerRole, Corners, Ground, Half, ImageLook, Panels, Pattern, SurfaceOpacity, Theme, ThemeFonts, ThemeHalf, ThemeStyle};
use serde::{Deserialize, Serialize};

use crate::pool::off_frame;
use crate::publish::{Published, publish};

pub const NOT_A_THEME: &str = "This isn’t a BattlePlan theme: a BattlePlan theme has a dark or a light variant, each with canvas, accent and glow as #rrggbb colours";
pub const NOT_A_PNG: &str = "This file isn’t a PNG image BattlePlan can read";
pub const IMAGES: &str = "images";
pub(crate) const THEME_BYTES: u64 = 512 << 10;
pub const TOO_LARGE: &str = "This theme is larger than 512 KiB, far more than a theme needs, so it wasn’t read";
pub const NOT_DRAWABLE: &str = "This image is larger than this computer’s graphics can draw";
pub const ALREADY_SAVED: &str = "This theme is already saved as";
pub const FORMAT: &str = "battleplan-theme";
pub const VERSION: u32 = 2;
const ROUND: &str = "round";

#[derive(Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct FileHalf {
    canvas: String,
    accent: String,
    glow: String,
    contrast: u8,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    colours: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    series: BTreeMap<String, String>,
}

#[derive(Debug, PartialEq, Deserialize, Serialize)]
#[serde(untagged)]
enum FileCorner {
    Points(u8),
    Round(String),
}

#[derive(Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct FileCorners {
    scale: u16,
    panel: FileCorner,
    overlay: FileCorner,
    control: FileCorner,
    chip: FileCorner,
    mark: FileCorner,
    round: FileCorner,
}

#[derive(Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct FileFonts {
    titles: String,
    text: String,
    figures: String,
}

#[derive(Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct FileGround {
    backdrop: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    image: Option<String>,
    #[serde(default = "dim_default")]
    dim: u8,
    #[serde(default)]
    blur: u8,
}

fn dim_default() -> u8 {
    app_state::look::DIM_DEFAULT
}

#[derive(Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct FileStyle {
    backdrop: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    image: Option<String>,
    #[serde(default = "dim_default")]
    dim: u8,
    #[serde(default)]
    blur: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    main: Option<FileGround>,
    pattern: String,
    panels: String,
    glass: u8,
    #[serde(default)]
    opacity: SurfaceOpacity,
    corners: FileCorners,
    fonts: FileFonts,
}

#[derive(Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct File {
    format: String,
    version: u32,
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    dark: Option<FileHalf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    light: Option<FileHalf>,
    style: FileStyle,
}

#[derive(Debug, Deserialize)]
struct OldInputs {
    canvas: String,
    accent: String,
    glow: String,
}

#[derive(Debug, Deserialize)]
struct OldModes {
    dark: OldInputs,
    light: OldInputs,
}

#[derive(Debug, Deserialize)]
struct OldFile {
    #[serde(default)]
    name: Option<String>,
    #[serde(rename = "themeInputs")]
    inputs: OldModes,
}

fn words<T: Copy + PartialEq>(pairs: &[(T, &'static str)], value: T) -> String {
    pairs.iter().find(|(at, _)| *at == value).map_or("", |(_, word)| *word).to_owned()
}

fn word<T: Copy>(pairs: &[(T, &'static str)], text: &str, what: &str) -> Result<T, String> {
    pairs.iter().find(|(_, word)| *word == text).map(|(at, _)| *at).ok_or_else(|| format!("{NOT_A_THEME}: its {what} is “{text}”, and it is one of {}", pairs.iter().map(|(_, word)| *word).collect::<Vec<_>>().join(", ")))
}

const PATTERNS: [(Pattern, &str); 5] = [(Pattern::None, "none"), (Pattern::Grid, "grid"), (Pattern::Grain, "grain"), (Pattern::Contours, "contours"), (Pattern::Scanlines, "scanlines")];
const PANELS: [(Panels, &str); 3] = [(Panels::Glass, "glass"), (Panels::Flat, "flat"), (Panels::Outlined, "outlined")];

fn file_half(half: &ThemeHalf) -> FileHalf {
    FileHalf {
        canvas: half.canvas.clone(),
        accent: half.accent.clone(),
        glow: half.glow.clone(),
        contrast: half.contrast,
        colours: half.colours.clone(),
        series: half.series.iter().map(|(slot, colour)| ((slot + 1).to_string(), colour.clone())).collect(),
    }
}

fn file_corner(corner: Corner) -> FileCorner {
    match corner {
        Corner::Points(points) => FileCorner::Points(points),
        Corner::Round => FileCorner::Round(ROUND.to_owned()),
    }
}

fn file_backdrop(backdrop: &Backdrop) -> (String, Option<String>) {
    let (word, image) = match backdrop {
        Backdrop::Ambient => ("ambient", None),
        Backdrop::Solid => ("solid", None),
        Backdrop::Image(name) => ("image", Some(name.clone())),
        Backdrop::Clear => ("clear", None),
    };
    (word.to_owned(), image)
}

fn to_file(theme: &Theme) -> File {
    let s = &theme.style;
    let (backdrop, image) = file_backdrop(&s.backdrop);
    let c = s.corners;
    File {
        format: FORMAT.to_owned(),
        version: VERSION,
        name: theme.name.clone(),
        dark: theme.dark.as_deref().map(file_half),
        light: theme.light.as_deref().map(file_half),
        style: FileStyle {
            backdrop,
            image,
            dim: s.image.dim,
            blur: s.image.blur,
            main: s.main.as_ref().map(|main| {
                let (backdrop, image) = file_backdrop(&main.backdrop);
                FileGround { backdrop, image, dim: main.image.dim, blur: main.image.blur }
            }),
            pattern: words(&PATTERNS, s.pattern),
            panels: words(&PANELS, s.panels),
            glass: s.glass,
            opacity: s.opacity,
            corners: FileCorners { scale: c.scale, panel: file_corner(c.panel), overlay: file_corner(c.overlay), control: file_corner(c.control), chip: file_corner(c.chip), mark: file_corner(c.mark), round: file_corner(c.round) },
            fonts: FileFonts { titles: s.fonts.titles.clone(), text: s.fonts.text.clone(), figures: s.fonts.figures.clone() },
        },
    }
}

fn half_from(file: FileHalf, what: &str) -> Result<ThemeHalf, String> {
    let mut series = BTreeMap::new();
    for (slot, colour) in file.series {
        let at: usize = slot.parse().ok().filter(|at| (1..=scene_style::SERIES_SLOTS).contains(at)).ok_or_else(|| format!("{NOT_A_THEME}: its {what} chart colour “{slot}” isn’t a slot from 1 to {}", scene_style::SERIES_SLOTS))?;
        series.insert(at - 1, colour);
    }
    Ok(ThemeHalf { canvas: file.canvas, accent: file.accent, glow: file.glow, contrast: file.contrast, colours: file.colours, series })
}

fn corner_from(corner: FileCorner, role: CornerRole) -> Result<Corner, String> {
    match corner {
        FileCorner::Points(points) => Ok(Corner::Points(points)),
        FileCorner::Round(text) if text == ROUND => Ok(Corner::Round),
        FileCorner::Round(text) => Err(format!("{NOT_A_THEME}: its {} corners are “{text}”, and they are points or round", role.label())),
    }
}

fn backdrop_from(word: &str, image: Option<String>) -> Result<Backdrop, String> {
    match (word, image) {
        ("ambient", _) => Ok(Backdrop::Ambient),
        ("solid", _) => Ok(Backdrop::Solid),
        ("clear", _) => Err(format!("This theme can’t be used: {}", app_state::settings::CLEAR_NOT_AVAILABLE)),
        ("image", Some(name)) => Ok(Backdrop::Image(name)),
        (other, _) => Err(format!("{NOT_A_THEME}: its backdrop is “{other}”, and it is ambient, solid, or image with an image")),
    }
}

fn from_file(file: File) -> Result<Theme, String> {
    if file.format != FORMAT {
        return Err(format!("{NOT_A_THEME}: its format is “{}”", file.format));
    }
    if !(1..=VERSION).contains(&file.version) {
        return Err(format!("This theme file is version {}, and this BattlePlan reads up to version {VERSION}. Update BattlePlan to read it.", file.version));
    }
    if file.version == 1 && (file.dark.is_none() || file.light.is_none()) {
        return Err(format!("{NOT_A_THEME}: a version 1 theme has both dark and light"));
    }
    let s = file.style;
    let backdrop = backdrop_from(&s.backdrop, s.image)?;
    let main = match s.main {
        Some(main) => Some(Ground { backdrop: backdrop_from(&main.backdrop, main.image)?, image: ImageLook { dim: main.dim, blur: main.blur } }),
        None => None,
    };
    let c = s.corners;
    let corners = Corners {
        scale: c.scale,
        panel: corner_from(c.panel, CornerRole::Panel)?,
        overlay: corner_from(c.overlay, CornerRole::Overlay)?,
        control: corner_from(c.control, CornerRole::Control)?,
        chip: corner_from(c.chip, CornerRole::Chip)?,
        mark: corner_from(c.mark, CornerRole::Mark)?,
        round: corner_from(c.round, CornerRole::Round)?,
    };
    let style = ThemeStyle {
        backdrop,
        image: ImageLook { dim: s.dim, blur: s.blur },
        main,
        pattern: word(&PATTERNS, &s.pattern, "pattern")?,
        panels: word(&PANELS, &s.panels, "panels")?,
        glass: s.glass,
        opacity: s.opacity,
        corners,
        fonts: ThemeFonts { titles: s.fonts.titles, text: s.fonts.text, figures: s.fonts.figures },
    };
    let dark = file.dark.map(|half| half_from(half, "dark")).transpose()?.map(Box::new);
    let light = file.light.map(|half| half_from(half, "light")).transpose()?.map(Box::new);
    if dark.is_none() && light.is_none() {
        return Err(format!("{NOT_A_THEME}: it has neither"));
    }
    Ok(Theme { id: String::new(), name: file.name, dark, light, style: Box::new(style) })
}

fn from_old(file: OldFile, stem: String) -> Theme {
    let mut theme = app_state::look::built_in_theme(app_state::look::reference());
    theme.name = file.name.filter(|name| !name.trim().is_empty()).unwrap_or(stem);
    for (half, inputs) in [(Half::Dark, file.inputs.dark), (Half::Light, file.inputs.light)] {
        let Some(target) = theme.half_mut(half) else { continue };
        target.canvas = inputs.canvas;
        target.accent = inputs.accent;
        target.glow = inputs.glow;
    }
    theme
}

fn checked(theme: &Theme) -> Result<(), String> {
    app_state::look::check_style(&theme.style).map_err(|why| format!("This theme can’t be used: {why}"))?;
    for half in Half::ALL.into_iter().filter(|half| theme.has(*half)) {
        app_state::look::derive(theme, app_state::look::mode(half), app_state::settings::ChartMotion::Smooth).map_err(|why| format!("This theme’s {} colours can’t be used: {why}", half.word()))?;
    }
    Ok(())
}

pub(crate) fn jsonc(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let bytes = &chars;
    let mut out = String::with_capacity(text.len());
    let mut comma: Option<usize> = None;
    let mut at = 0;
    while at < bytes.len() {
        let c = bytes[at];
        let next = bytes.get(at + 1).copied();
        if c == '"' {
            out.push(c);
            at += 1;
            while at < bytes.len() && bytes[at] != '"' {
                if bytes[at] == '\\' && at + 1 < bytes.len() {
                    out.push(bytes[at]);
                    at += 1;
                }
                out.push(bytes[at]);
                at += 1;
            }
            if at < bytes.len() {
                out.push('"');
            }
            comma = None;
        } else if c == '/' && next == Some('/') {
            while at < bytes.len() && bytes[at] != '\n' {
                at += 1;
            }
            continue;
        } else if c == '/' && next == Some('*') {
            at += 2;
            while at < bytes.len() && !(bytes[at] == '*' && bytes.get(at + 1) == Some(&'/')) {
                at += 1;
            }
            at += 1;
        } else {
            if (c == '}' || c == ']')
                && let Some(held) = comma.take()
            {
                out.replace_range(held..=held, " ");
            }
            if c == ',' {
                comma = Some(out.len());
            } else if !c.is_whitespace() {
                comma = None;
            }
            out.push(c);
        }
        at += 1;
    }
    out
}

fn digest(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

pub fn parse(bytes: &[u8], stem: &str) -> Result<Theme, String> {
    read_text(bytes, stem)
}

pub fn read_text(bytes: &[u8], stem: &str) -> Result<Theme, String> {
    if bytes.len() as u64 > THEME_BYTES {
        return Err(TOO_LARGE.to_owned());
    }
    let text = std::str::from_utf8(bytes).map_err(|_| format!("{NOT_A_THEME} (it isn’t text)"))?;
    let value: serde_json::Value = serde_json::from_str(text).or_else(|_| serde_json::from_str(&jsonc(text))).map_err(|error| format!("{NOT_A_THEME} ({error})"))?;
    let mut theme = if value.get("format").is_some() {
        from_file(serde_json::from_value(value).map_err(|error| format!("{NOT_A_THEME} ({error})"))?)?
    } else {
        from_old(serde_json::from_value(value).map_err(|error| format!("{NOT_A_THEME} ({error})"))?, stem.to_owned())
    };
    if theme.name.trim().is_empty() {
        stem.clone_into(&mut theme.name);
    }
    checked(&theme)?;
    theme.id = format!("theme-{}", digest(bytes).get(..12).unwrap_or_default());
    Ok(theme)
}

pub fn text(theme: &Theme) -> Result<String, String> {
    serde_json::to_string_pretty(&to_file(theme)).map_err(|error| error.to_string())
}

pub fn read(path: &Path) -> Result<Theme, String> {
    use std::io::Read;
    off_frame();
    let file = std::fs::File::open(path).map_err(|error| format!("Couldn’t read {}: {error}", path.display()))?;
    let mut bytes = Vec::new();
    file.take(THEME_BYTES + 1).read_to_end(&mut bytes).map_err(|error| format!("Couldn’t read {}: {error}", path.display()))?;
    let stem = path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    parse(&bytes, &stem)
}

pub fn write(published: &Published, path: &Path, theme: &Theme, stopped: &std::sync::atomic::AtomicBool) -> Result<Option<String>, String> {
    off_frame();
    let text = text(theme)?;
    publish(published, path, None, stopped, |out| out.write_all(text.as_bytes())).map_err(|why| format!("Couldn’t write {}: {why}", path.display()))
}

fn opened(path: &Path) -> Result<std::io::BufReader<std::fs::File>, String> {
    std::fs::File::open(path).map(std::io::BufReader::new).map_err(|error| format!("Couldn’t read {}: {error}", path.display()))
}

fn decoded(path: &Path, largest: u32) -> Result<(), String> {
    let mut decoder = png::Decoder::new(opened(path)?);
    let side = u64::from(largest);
    decoder.set_limits(png::Limits { bytes: usize::try_from(side * side * 4).unwrap_or(usize::MAX) });
    let header = decoder.read_header_info().map_err(|error| format!("{NOT_A_PNG} ({error})"))?;
    let (width, height) = (header.width, header.height);
    if width > largest || height > largest {
        return Err(format!("{NOT_DRAWABLE}: it is {width} × {height}, and the largest is {largest} × {largest}."));
    }
    let mut reader = decoder.read_info().map_err(|error| format!("{NOT_A_PNG} ({error})"))?;
    while reader.next_row().map_err(|error| format!("{NOT_A_PNG} ({error})"))?.is_some() {}
    Ok(())
}

pub fn store_image(published: &Published, data: &Path, from: &Path, stopped: &std::sync::atomic::AtomicBool, largest: u32) -> Result<(String, Option<String>), String> {
    off_frame();
    decoded(from, largest)?;
    let mut hasher = blake3::Hasher::new();
    std::io::copy(&mut opened(from)?, &mut hasher).map_err(|error| format!("Couldn’t read {}: {error}", from.display()))?;
    let name = format!("{}.png", hasher.finalize().to_hex());
    let folder = data.join(IMAGES);
    let destination = folder.join(&name);
    std::fs::create_dir_all(&folder).map_err(|error| format!("Couldn’t store the image: {error}"))?;
    let mut source = opened(from)?;
    let warning = publish(published, &destination, None, stopped, |out| std::io::copy(&mut source, out).map(drop)).map_err(|why| format!("Couldn’t store the image: {why}"))?;
    Ok((name, warning))
}

#[derive(Clone, Debug)]
pub struct Pixels {
    pub name: String,
    pub size: [u32; 2],
    pub rgba: std::sync::Arc<[u8]>,
}

pub fn backdrop_image(data: &Path, name: &str, largest: u32) -> Result<Pixels, String> {
    off_frame();
    let path = data.join(IMAGES).join(name);
    if !path.is_file() {
        return Err(format!("The backdrop image {name} is missing from BattlePlan’s images, so the backdrop is solid."));
    }
    let (size, mut rgba) = rgba(&path, largest).map_err(|why| format!("The backdrop image {name} can’t be drawn ({why}), so the backdrop is solid."))?;
    for pixel in rgba.chunks_exact_mut(4) {
        let alpha = u16::from(pixel[3]);
        for channel in &mut pixel[..3] {
            *channel = u8::try_from((u16::from(*channel) * alpha + 127) / 255).unwrap_or(u8::MAX);
        }
    }
    Ok(Pixels { name: name.to_owned(), size, rgba: rgba.into() })
}

pub fn stored_rgba(data: &Path, name: &str, largest: u32) -> Result<([u32; 2], Vec<u8>), String> {
    off_frame();
    if !app_state::look::stored_name(name) {
        return Err(format!("“{name}” isn’t an image BattlePlan stored"));
    }
    let path = data.join(IMAGES).join(name);
    if !path.is_file() {
        return Err(format!("The image {name} is missing from BattlePlan’s images"));
    }
    rgba(&path, largest)
}

pub fn forget(data: &Path, name: &str) -> Result<(), String> {
    off_frame();
    if !app_state::look::stored_name(name) {
        return Ok(());
    }
    match std::fs::remove_file(data.join(IMAGES).join(name)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(format!("Couldn’t delete the image {name}: {error}")),
        _ => Ok(()),
    }
}

fn rgba(path: &Path, largest: u32) -> Result<([u32; 2], Vec<u8>), String> {
    let mut decoder = png::Decoder::new(opened(path)?);
    let side = u64::from(largest);
    decoder.set_limits(png::Limits { bytes: usize::try_from(side * side * 4).unwrap_or(usize::MAX) });
    decoder.set_transformations(png::Transformations::ALPHA | png::Transformations::STRIP_16);
    let header = decoder.read_header_info().map_err(|error| format!("{NOT_A_PNG} ({error})"))?;
    let (width, height) = (header.width, header.height);
    if width > largest || height > largest {
        return Err(format!("{NOT_DRAWABLE}: it is {width} × {height}, and the largest is {largest} × {largest}."));
    }
    let mut reader = decoder.read_info().map_err(|error| format!("{NOT_A_PNG} ({error})"))?;
    let mut buf = vec![0; reader.output_buffer_size().ok_or_else(|| format!("{NOT_DRAWABLE}: it is {width} × {height}."))?];
    let info = reader.next_frame(&mut buf).map_err(|error| format!("{NOT_A_PNG} ({error})"))?;
    buf.truncate(info.buffer_size());
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => buf.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], u8::MAX]).collect(),
        png::ColorType::GrayscaleAlpha => buf.chunks_exact(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        png::ColorType::Grayscale => buf.iter().flat_map(|&g| [g, g, g, u8::MAX]).collect(),
        png::ColorType::Indexed => return Err(format!("{NOT_A_PNG} (its palette did not expand)")),
    };
    Ok(([info.width, info.height], rgba))
}
