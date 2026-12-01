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
    off_frame();
    let bytes = std::fs::read(path).map_err(|error| format!("Couldn’t read {}: {error}", path.display()))?;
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

pub fn write(published: &Published, path: &Path, theme: &Theme, stopped: &std::sync::atomic::AtomicBool) -> Result<(), String> {
    off_frame();
    let file = File { name: Some(theme.name.clone()), inputs: Modes { dark: inputs(&theme.dark, Mode::Dark), light: inputs(&theme.light, Mode::Light) } };
    let text = serde_json::to_string_pretty(&file).map_err(|error| error.to_string())?;
    publish(published, path, None, stopped, |out| out.write_all(text.as_bytes())).map_err(|why| format!("Couldn’t write {}: {why}", path.display()))
}

pub fn starting(mode: Mode) -> BTreeMap<String, String> {
    let reference = ThemeInputs::reference(mode);
    [("canvas", reference.canvas), ("accent", reference.accent), ("glow", reference.glow)].into_iter().map(|(key, colour)| (key.to_owned(), hex(colour))).collect()
}

pub fn store_image(published: &Published, data: &Path, from: &Path, stopped: &std::sync::atomic::AtomicBool) -> Result<String, String> {
    off_frame();
    let bytes = std::fs::read(from).map_err(|error| format!("Couldn’t read {}: {error}", from.display()))?;
    png::Decoder::new(std::io::Cursor::new(&bytes)).read_info().map_err(|error| format!("{NOT_A_PNG} ({error})"))?;
    let name = format!("{}.png", digest(&bytes));
    let folder = data.join(IMAGES);
    let destination = folder.join(&name);
    std::fs::create_dir_all(&folder).map_err(|error| format!("Couldn’t store the image: {error}"))?;
    publish(published, &destination, None, stopped, |out| out.write_all(&bytes)).map_err(|why| format!("Couldn’t store the image: {why}"))?;
    Ok(name)
}

pub fn image_state(data: &Path, name: &str) -> Result<(), String> {
    off_frame();
    let path = data.join(IMAGES).join(name);
    let bytes = std::fs::read(&path).map_err(|_| format!("The backdrop image {name} is missing from BattlePlan’s images, so the backdrop is solid."))?;
    png::Decoder::new(std::io::Cursor::new(&bytes)).read_info().map_err(|_| format!("The backdrop image {name} can’t be read, so the backdrop is solid."))?;
    Ok(())
}
