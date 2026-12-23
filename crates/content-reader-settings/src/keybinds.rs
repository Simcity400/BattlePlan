use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::parser;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Keybind {
    pub file: String,
    pub keys: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Keybinds {
    pub named: BTreeMap<String, Keybind>,
    pub notices: Vec<String>,
}

pub(crate) fn profile_not_found(name: &str) -> String {
    format!("Keybind Profile “{name}” Not Found")
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned())
}

fn read(path: &Path) -> Result<parser::Document, String> {
    let bytes = std::fs::read(path).map_err(|error| format!("{}: {error}", file_name(path)))?;
    parser::parse(&bytes).map_err(|error| format!("{}: {error}", file_name(path)))
}

fn parsed(name: &str, bytes: &[u8]) -> Result<parser::Document, String> {
    parser::parse(bytes).map_err(|error| format!("{name}: {error}"))
}

fn entries(file: &str, document: &parser::Document, into: &mut BTreeMap<String, Keybind>) {
    for item in &document.items {
        let (Some(key), Some(fields)) = (item.key.as_deref(), item.value.items()) else { continue };
        let text = |name: &str| fields.iter().find(|field| field.key.as_deref() == Some(name.as_bytes())).and_then(|field| field.value.read_string()).map(|bytes| String::from_utf8_lossy(bytes).into_owned());
        let keys: Vec<String> = ["primary", "secondary"].into_iter().filter_map(text).filter(|text| !text.is_empty()).collect();
        into.insert(String::from_utf8_lossy(key).into_owned(), Keybind { file: file.to_owned(), keys });
    }
}

pub(crate) fn active_profile(user: &Path) -> Result<String, String> {
    let path = user.join("settings.txt");
    if !path.exists() {
        return Ok(String::new());
    }
    let document = read(&path)?;
    Ok(document.get("keybind_profile").and_then(parser::Value::read_string).map(|bytes| String::from_utf8_lossy(bytes).into_owned()).unwrap_or_default())
}

pub type Profile = Option<Result<(String, Vec<u8>), String>>;

pub fn read_from(files: Vec<(String, Result<Vec<u8>, String>)>, user: &Path, game_profile: impl Fn(&str) -> Profile) -> Result<Keybinds, String> {
    let mut out = Keybinds::default();
    for (name, bytes) in files {
        entries(&name, &parsed(&name, &bytes?)?, &mut out.named);
    }
    let profile = active_profile(user)?;
    if profile.is_empty() {
        return Ok(out);
    }
    let file = format!("{profile}.txt");
    let own = user.join("keybind_profiles").join(&file);
    let found = if own.is_file() { Some(std::fs::read(&own).map(|bytes| (file.clone(), bytes)).map_err(|error| format!("{file}: {error}"))) } else { game_profile(&file) };
    match found {
        Some(read) => {
            let (name, bytes) = read?;
            entries(&name, &parsed(&name, &bytes)?, &mut out.named);
        }
        None => out.notices.push(profile_not_found(&profile)),
    }
    Ok(out)
}

pub fn read_keybinds(game: &Path, user: &Path) -> Result<Keybinds, String> {
    let folder = game.join("keybinds");
    let mut paths: Vec<PathBuf> = std::fs::read_dir(&folder).map_err(|error| format!("keybinds: {error}"))?.filter_map(Result::ok).map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|extension| extension == "txt")).collect();
    paths.sort();
    let files = paths.iter().map(|path| (file_name(path), std::fs::read(path).map_err(|error| format!("{}: {error}", file_name(path))))).collect();
    read_from(files, user, |file| {
        let path = game.join("keybind_profiles").join(file);
        path.is_file().then(|| std::fs::read(&path).map(|bytes| (file.to_owned(), bytes)).map_err(|error| format!("{file}: {error}")))
    })
}

pub fn read_layered(layers: &content_reader_layers::ResolvedLayers, user: &Path) -> Result<Keybinds, String> {
    let paths = layers.directory_files("keybinds", ".txt").map_err(|error| format!("keybinds: {error}"))?;
    let files = paths
        .iter()
        .map(|path| {
            let name = path.text().rsplit('/').next().unwrap_or_default().to_owned();
            let bytes = path.read_uncovered(layers).map(|bytes| bytes.to_vec()).map_err(|error| format!("{name}: {error}"));
            (name, bytes)
        })
        .collect();
    read_from(files, user, |file| match layers.read_uncovered(&format!("keybind_profiles/{file}")) {
        Ok(bytes) => Some(Ok((file.to_owned(), bytes.to_vec()))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => Some(Err(format!("{file}: {error}"))),
    })
}
