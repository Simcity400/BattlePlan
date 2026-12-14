use std::collections::BTreeMap;
use std::path::Path;

use app_state::settings::{Backdrop, Corner, CornerRole, Corners, Ground, Half, ImageLook, Panels, Pattern, SurfaceOpacity, Theme, ThemeFonts, ThemeHalf, ThemeStyle};
use serde::{Deserialize, Serialize};

use crate::pool::off_frame;
use crate::publish::{Published, publish};

pub const NOT_A_THEME: &str = "This isn’t a BattlePlan or VS Code theme: a BattlePlan theme has a dark or a light variant, each with canvas, accent and glow as #rrggbb colours";
pub const NOT_A_PNG: &str = "This file isn’t a PNG image BattlePlan can read";
pub const IMAGES: &str = "images";
pub const THEME_BYTES: u64 = 512 << 10;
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

pub fn jsonc(text: &str) -> String {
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

fn vs_colour(value: Option<&serde_json::Value>, under: Option<scene_style::Srgb8>) -> Option<scene_style::Srgb8> {
    let text = value?.as_str()?.trim().strip_prefix('#')?;
    let digits: Vec<u8> = text.chars().map(|c| c.to_digit(16).map(|d| d as u8)).collect::<Option<_>>()?;
    let (rgb, alpha) = match digits.len() {
        3 | 4 => (std::array::from_fn::<u8, 3, _>(|at| digits[at] * 17), digits.get(3).map_or(255, |a| a * 17)),
        6 | 8 => (std::array::from_fn::<u8, 3, _>(|at| digits[at * 2] * 16 + digits[at * 2 + 1]), if digits.len() == 8 { digits[6] * 16 + digits[7] } else { 255 }),
        _ => return None,
    };
    let colour = scene_style::Srgb8::new(rgb[0], rgb[1], rgb[2]);
    match (alpha, under) {
        (255, _) => Some(colour),
        (_, Some(under)) => Some(under.mixed(colour, f32::from(alpha) / 255.0)),
        (_, None) => None,
    }
}

fn from_vs_code(value: &serde_json::Value, stem: &str) -> Result<Theme, String> {
    let colours = value.get("colors").and_then(serde_json::Value::as_object).ok_or(NOT_A_THEME)?;
    let pick = |keys: &[&str], under| keys.iter().find_map(|key| vs_colour(colours.get(*key), under));
    let canvas = pick(&["editor.background", "sideBar.background", "panel.background"], None).ok_or("This VS Code theme sets no editor background, so it can’t be converted")?;
    let kind = value.get("type").and_then(serde_json::Value::as_str).unwrap_or_default().to_lowercase();
    let half = if kind.contains("light") {
        Half::Light
    } else if kind.contains("dark") || kind == "hc" {
        Half::Dark
    } else if scene_style::contrast_ratio(canvas, scene_style::Srgb8::new(0, 0, 0)) > scene_style::contrast_ratio(canvas, scene_style::Srgb8::new(u8::MAX, u8::MAX, u8::MAX)) {
        Half::Light
    } else {
        Half::Dark
    };
    let reference = app_state::look::built_in_theme(app_state::look::reference());
    let mut values = reference.half(half).cloned().ok_or(NOT_A_THEME)?;
    let accent = pick(&["button.background", "focusBorder", "activityBarBadge.background", "textLink.foreground", "progressBar.background"], Some(canvas));
    let glow = pick(&["textLink.foreground", "terminal.ansiCyan", "terminal.ansiMagenta"], Some(canvas)).or(accent);
    let hex = |colour: scene_style::Srgb8| app_state::look::colour_text(scene_style::Colour::opaque(colour));
    values.canvas = hex(canvas);
    values.colours.clear();
    values.series.clear();
    let name = value.get("name").and_then(serde_json::Value::as_str).map(str::trim).filter(|name| !name.is_empty()).unwrap_or(stem).to_owned();
    let empty = Theme { id: String::new(), name, dark: None, light: None, style: reference.style };
    let (kept_accent, kept_glow) = (values.accent.clone(), values.glow.clone());
    let tries = [(accent, glow), (accent, accent), (glow, glow), (None, None)];
    let mut refused = None;
    for (accent, glow) in tries {
        let mut tried = values.clone();
        tried.accent = accent.map_or_else(|| kept_accent.clone(), hex);
        tried.glow = glow.map_or_else(|| kept_glow.clone(), hex);
        let theme = empty.with_half(half, Some(tried));
        match checked(&theme) {
            Ok(()) => return Ok(theme),
            Err(why) => refused = refused.or(Some(why)),
        }
    }
    Err(refused.unwrap_or_else(|| NOT_A_THEME.to_owned()))
}

fn digest(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

pub fn parse(bytes: &[u8], stem: &str) -> Result<Theme, String> {
    read_text(bytes, stem)
}

/// Read a BattlePlan theme file, an older theme file or a VS Code colour theme, from a file, a drop or a paste.
pub fn read_text(bytes: &[u8], stem: &str) -> Result<Theme, String> {
    if bytes.len() as u64 > THEME_BYTES {
        return Err(TOO_LARGE.to_owned());
    }
    let text = std::str::from_utf8(bytes).map_err(|_| format!("{NOT_A_THEME} (it isn’t text)"))?;
    let value: serde_json::Value = serde_json::from_str(text).or_else(|_| serde_json::from_str(&jsonc(text))).map_err(|error| format!("{NOT_A_THEME} ({error})"))?;
    let vs_code = value.get("colors").and_then(serde_json::Value::as_object).is_some_and(|colours| colours.keys().any(|key| key.contains('.')));
    let mut theme = if vs_code {
        from_vs_code(&value, stem)?
    } else if value.get("format").is_some() {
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

/// A stored image read as straight RGBA for drawing as art, or why it can’t be.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_built_in_theme_round_trips_through_its_file_and_an_edited_one_keeps_every_override() {
        for built in app_state::look::built_ins() {
            let theme = app_state::look::built_in_theme(built);
            let text = text(&theme).unwrap();
            let read = parse(text.as_bytes(), "file").unwrap_or_else(|why| panic!("{}: {why}", built.id));
            assert_eq!(Theme { id: theme.id.clone(), ..read }, theme, "{} round-trips", built.id);
        }
        let mut theme = app_state::look::built_in_theme(app_state::look::built_in("prism").unwrap());
        theme.name = "Prism Copy".into();
        theme.dark.as_deref_mut().unwrap().colours.insert("negative".into(), "#ff6b78".into());
        theme.light.as_deref_mut().unwrap().series.insert(19, "#a4480a".into());
        theme.style.backdrop = Backdrop::Image("abc.png".into());
        theme.style.image = ImageLook { dim: 30, blur: 12 };
        theme.style.main = Some(Ground { backdrop: Backdrop::Solid, image: ImageLook::default() });
        theme.style.opacity = SurfaceOpacity { menus: 91, hovers: 75, popups: 82, dialogs: 100 };
        theme.style.corners = theme.style.corners.with(CornerRole::Mark, Corner::Points(0));
        theme.style.fonts.figures = "IBM Plex Mono".into();
        let text = text(&theme).unwrap();
        assert!(text.contains("\"format\": \"battleplan-theme\"") && text.contains("\"version\": 2") && text.contains("\"20\": \"#a4480a\""), "{text}");
        let read = parse(text.as_bytes(), "file").unwrap();
        assert_eq!(Theme { id: theme.id.clone(), ..read.clone() }, theme);
        let drawn = app_state::look::derive(&read, scene_style::Mode::Dark, app_state::settings::ChartMotion::Smooth).unwrap();
        assert_eq!(drawn.appearance().opacity, [91, 75, 82, 100]);
        assert_eq!(read.id, parse(text.as_bytes(), "other").unwrap().id, "the id comes from the bytes");
    }

    #[test]
    fn a_theme_file_is_refused_by_name_and_an_older_file_reads_with_the_reference_style() {
        let theme = app_state::look::built_in_theme(app_state::look::built_in("cobalt").unwrap());
        let good = text(&theme).unwrap();
        let edited = |from: &str, to: &str| parse(good.replacen(from, to, 1).as_bytes(), "file").unwrap_err();
        assert!(edited("\"version\": 2", "\"version\": 9").contains("version 9"));
        assert!(edited("\"pattern\": \"none\"", "\"pattern\": \"stripes\"").contains("its pattern is “stripes”"));
        assert!(edited("\"glass\": 78", "\"glass\": 12").contains("glass runs from 40 to 100"));
        assert!(edited("\"contrast\": 75", "\"contrast\": 30").contains("can’t be used"));
        let mut file: serde_json::Value = serde_json::from_str(&good).unwrap();
        file["style"].as_object_mut().unwrap().remove("opacity");
        assert_eq!(parse(file.to_string().as_bytes(), "file").unwrap().style.opacity, SurfaceOpacity::default());
        file["style"]["backdrop"] = "clear".into();
        assert!(parse(file.to_string().as_bytes(), "file").unwrap_err().contains(app_state::settings::CLEAR_NOT_AVAILABLE), "a clear backdrop is refused until one can be drawn");
        let grey = good.replacen("\"1\": \"", "\"1\": \"#808080\", \"2\": \"", 1);
        assert!(parse(grey.as_bytes(), "file").unwrap_err().contains("series slot 1"), "a chart colour the colour-blind gate refuses is named");
        let old = r##"{"name":"Dusk","themeInputs":{"dark":{"mode":"dark","canvas":"#101010","accent":"#ff8800","glow":"#ff8800"},"light":{"mode":"light","canvas":"#fafafa","accent":"#aa5500","glow":"#aa5500"}}}"##;
        let read = parse(old.as_bytes(), "dusk").unwrap();
        assert_eq!((read.name.as_str(), read.dark.as_deref().unwrap().accent.as_str(), *read.style.clone()), ("Dusk", "#ff8800", ThemeStyle::default()));
    }

    #[test]
    fn a_theme_may_carry_one_variant_from_version_2_and_a_version_1_file_still_needs_both() {
        let both = app_state::look::built_in_theme(app_state::look::built_in("cobalt").unwrap());
        let dark = both.with_half(Half::Light, None);
        let text = text(&dark).unwrap();
        assert!(!text.contains("\"light\""), "{text}");
        let read = parse(text.as_bytes(), "file").unwrap();
        assert_eq!(Theme { id: dark.id.clone(), ..read }, dark);
        let older = text.replacen("\"version\": 2", "\"version\": 1", 1);
        assert!(parse(older.as_bytes(), "file").unwrap_err().contains("a version 1 theme has both"), "a version 1 file is read as version 1 files always were");
        let whole = self::text(&both).unwrap().replacen("\"version\": 2", "\"version\": 1", 1);
        assert_eq!(Theme { id: both.id.clone(), ..parse(whole.as_bytes(), "file").unwrap() }, both, "a version 1 file with both variants still reads");
        let neither = serde_json::to_string(&serde_json::json!({ "format": FORMAT, "version": 2, "name": "Empty", "style": serde_json::to_value(to_file(&both).style).unwrap() })).unwrap();
        assert!(parse(neither.as_bytes(), "file").unwrap_err().contains("neither"));
    }

    #[test]
    fn a_vs_code_theme_with_comments_converts_to_one_variant_from_its_background_accent_and_link() {
        let vs_code = r##"{
            // A light theme, as VS Code writes them
            "name": "Morning",
            "type": "light",
            "colors": {
                "editor.background": "#fafafa",
                "button.background": "#2f6fdd80", /* half see-through, over the background */
                "textLink.foreground": "#bd4b00",
            },
            "tokenColors": [],
        }"##;
        let read = read_text(vs_code.as_bytes(), "morning").unwrap();
        assert_eq!((read.name.as_str(), read.dark.is_none()), ("Morning", true), "the theme's own type picks the one variant");
        let light = read.light.as_deref().unwrap();
        assert_eq!((light.canvas.as_str(), light.glow.as_str()), ("#fafafa", "#bd4b00"));
        assert_eq!(light.accent, "#bd4b00", "a translucent accent laid over the background reads too faintly for BattlePlan's marks, so the link colour stands in for it");
        let unreadable = r##"{"colors": {"editor.foreground": "#ffffff"}}"##;
        assert!(read_text(unreadable.as_bytes(), "x").unwrap_err().contains("no editor background"));
        assert_eq!(jsonc("{\"a\": \"//not a comment\", /* x */ \"b\": [1,],}").replace(' ', ""), "{\"a\":\"//notacomment\",\"b\":[1]}");
        assert_eq!(read_text(&vec![b' '; (THEME_BYTES + 1) as usize], "big").unwrap_err(), TOO_LARGE);
    }

    #[test]
    fn a_stored_backdrop_image_reads_as_rgba_whatever_its_colours_and_a_missing_one_is_named() {
        let data = std::env::temp_dir().join(format!("battleplan-backdrop-{}", std::process::id()));
        std::fs::create_dir_all(data.join(IMAGES)).unwrap();
        let write = |name: &str, colour: png::ColorType, pixels: &[u8], palette: Option<&[u8]>| {
            let mut out = Vec::new();
            let mut encoder = png::Encoder::new(&mut out, 2, 1);
            encoder.set_color(colour);
            encoder.set_depth(png::BitDepth::Eight);
            if let Some(palette) = palette {
                encoder.set_palette(palette);
            }
            encoder.write_header().unwrap().write_image_data(pixels).unwrap();
            std::fs::write(data.join(IMAGES).join(name), out).unwrap();
            backdrop_image(&data, name, 64).map(|pixels| (pixels.size, pixels.rgba.to_vec()))
        };
        assert_eq!(write("rgb.png", png::ColorType::Rgb, &[10, 20, 30, 40, 50, 60], None), Ok(([2, 1], vec![10, 20, 30, 255, 40, 50, 60, 255])));
        assert_eq!(write("grey.png", png::ColorType::Grayscale, &[7, 200], None), Ok(([2, 1], vec![7, 7, 7, 255, 200, 200, 200, 255])));
        assert_eq!(write("ga.png", png::ColorType::GrayscaleAlpha, &[9, 128, 90, 0], None), Ok(([2, 1], vec![5, 5, 5, 128, 0, 0, 0, 0])), "a backdrop is premultiplied, so blurring it keeps transparent edges clean");
        assert_eq!(write("indexed.png", png::ColorType::Indexed, &[1, 0], Some(&[1, 2, 3, 4, 5, 6])), Ok(([2, 1], vec![4, 5, 6, 255, 1, 2, 3, 255])));
        assert!(backdrop_image(&data, "gone.png", 64).unwrap_err().contains("missing"), "a missing image is named and the backdrop is solid");
        assert!(write("wide.png", png::ColorType::Rgb, &[0; 6], None).is_ok_and(|_| backdrop_image(&data, "wide.png", 1).is_err()), "an image wider than the GPU can hold is refused");
        let _ = std::fs::remove_dir_all(&data);
    }
}
