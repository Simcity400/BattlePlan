use std::collections::BTreeMap;
use std::path::Path;

use app_state::settings::Theme;
use scene_style::{Mode, Srgb8, ThemeInputs};
use serde::{Deserialize, Serialize};

use crate::publish::{Published, publish};
use crate::pool::off_frame;

pub const NOT_A_THEME: &str = "This file isn’t a BattlePlan theme: it needs themeInputs with dark and light, each with canvas, accent and glow as #rrggbb colours";
pub const NOT_A_PNG: &str = "This file isn’t a PNG image BattlePlan can read";
pub const IMAGES: &str = "images";
pub const THEME_BYTES: u64 = 64 << 10;
pub const TOO_LARGE: &str = "This file is larger than 64 KiB, far more than a theme needs, so it wasn’t read";
pub const NOT_DRAWABLE: &str = "This image is larger than this computer’s graphics can draw";
pub const ALREADY_SAVED: &str = "This theme is already saved as";
pub const KEYS: [&str; 3] = ["canvas", "accent", "glow"];

#[derive(Debug, Deserialize, Serialize)]
struct Inputs {
    mode: String,
    canvas: String,
    accent: String,
    glow: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    contrast: Option<f32>,
}

#[derive(Debug, Deserialize, Serialize)]
struct Modes {
    dark: Inputs,
    light: Inputs,
}

#[derive(Debug, Deserialize, Serialize)]
struct File {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(rename = "themeInputs")]
    inputs: Modes,
}

fn hex(colour: Srgb8) -> String {
    format!("#{:02x}{:02x}{:02x}", colour.r, colour.g, colour.b)
}

fn digest(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

fn checked(inputs: &Inputs, mode: Mode) -> Result<BTreeMap<String, String>, String> {
    let reference = ThemeInputs::reference(mode);
    let colour = |key: &str, text: &str| Srgb8::from_hex(text).map_err(|_| format!("{NOT_A_THEME}: {key} is “{text}”"));
    let built = ThemeInputs { mode, canvas: colour("canvas", &inputs.canvas)?, accent: colour("accent", &inputs.accent)?, glow: colour("glow", &inputs.glow)?, contrast: reference.contrast };
    scene_style::Theme::custom(built).map_err(|error| format!("This theme’s {} colours can’t be used: {error}", if mode == Mode::Dark { "dark" } else { "light" }))?;
    Ok([("canvas", &inputs.canvas), ("accent", &inputs.accent), ("glow", &inputs.glow)].into_iter().map(|(key, value)| (key.to_owned(), value.to_lowercase())).collect())
}

pub fn read(path: &Path) -> Result<Theme, String> {
    use std::io::Read;
    off_frame();
    let file = std::fs::File::open(path).map_err(|error| format!("Couldn’t read {}: {error}", path.display()))?;
    let mut bytes = Vec::new();
    file.take(THEME_BYTES + 1).read_to_end(&mut bytes).map_err(|error| format!("Couldn’t read {}: {error}", path.display()))?;
    if bytes.len() as u64 > THEME_BYTES {
        return Err(TOO_LARGE.to_owned());
    }
    let file: File = serde_json::from_slice(&bytes).map_err(|error| format!("{NOT_A_THEME} ({error})"))?;
    let dark = checked(&file.inputs.dark, Mode::Dark)?;
    let light = checked(&file.inputs.light, Mode::Light)?;
    let stem = path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    let id = format!("theme-{}", digest(&bytes).get(..12).unwrap_or_default());
    Ok(Theme { id, name: file.name.filter(|name| !name.trim().is_empty()).unwrap_or(stem), dark, light })
}

fn inputs(values: &BTreeMap<String, String>, mode: Mode) -> Inputs {
    let reference = ThemeInputs::reference(mode);
    let value = |key: &str, fallback: Srgb8| values.get(key).cloned().unwrap_or_else(|| hex(fallback));
    Inputs { mode: if mode == Mode::Dark { "dark" } else { "light" }.into(), canvas: value("canvas", reference.canvas), accent: value("accent", reference.accent), glow: value("glow", reference.glow), contrast: None }
}

pub fn write(published: &Published, path: &Path, theme: &Theme, stopped: &std::sync::atomic::AtomicBool) -> Result<Option<String>, String> {
    off_frame();
    let file = File { name: Some(theme.name.clone()), inputs: Modes { dark: inputs(&theme.dark, Mode::Dark), light: inputs(&theme.light, Mode::Light) } };
    let text = serde_json::to_string_pretty(&file).map_err(|error| error.to_string())?;
    publish(published, path, None, stopped, |out| out.write_all(text.as_bytes())).map_err(|why| format!("Couldn’t write {}: {why}", path.display()))
}

pub fn starting(mode: Mode) -> BTreeMap<String, String> {
    let reference = ThemeInputs::reference(mode);
    [("canvas", reference.canvas), ("accent", reference.accent), ("glow", reference.glow)].into_iter().map(|(key, colour)| (key.to_owned(), hex(colour))).collect()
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

pub fn image_state(data: &Path, name: &str, largest: u32) -> Result<(), String> {
    off_frame();
    let path = data.join(IMAGES).join(name);
    if !path.is_file() {
        return Err(format!("The backdrop image {name} is missing from BattlePlan’s images, so the backdrop is solid."));
    }
    decoded(&path, largest).map_err(|why| format!("The backdrop image {name} can’t be drawn ({why}), so the backdrop is solid."))
}
