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

pub fn profile_not_found(name: &str) -> String {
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

pub fn active_profile(user: &Path) -> Result<String, String> {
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

#[cfg(test)]
mod tests {
    use super::*;

    struct Folders {
        root: PathBuf,
    }

    impl Folders {
        fn new(name: &str) -> Folders {
            let root = std::env::temp_dir().join(format!("battleplan-keybinds-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(root.join("game/keybinds")).unwrap();
            std::fs::create_dir_all(root.join("game/keybind_profiles")).unwrap();
            std::fs::create_dir_all(root.join("user/keybind_profiles")).unwrap();
            std::fs::write(root.join("game/keybinds/00_keybinds.txt"), "camera_pan_up = {\n\tprimary = \"UP\"\n}\ncamera_pan_left = {\n\tprimary = \"LEFT\"\n}\nresearch_open = { primary = \"w\" }\n").unwrap();
            std::fs::write(root.join("game/keybind_profiles/wasd_camera.txt"), "camera_pan_up={ primary=\"w\" secondary=\"UP\" }\ncamera_pan_left={ primary=\"ctrl+g+a\" }\n").unwrap();
            Folders { root }
        }

        fn game(&self) -> PathBuf {
            self.root.join("game")
        }

        fn user(&self) -> PathBuf {
            self.root.join("user")
        }

        fn profile(&self, name: &str) {
            std::fs::write(self.user().join("settings.txt"), format!("language=\"l_english\"\nkeybind_profile=\"{name}\"\n")).unwrap();
        }
    }

    impl Drop for Folders {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn the_base_keybinds_are_read_and_the_active_profile_replaces_the_ones_it_names() {
        let folders = Folders::new("profile");
        folders.profile("");
        let base = read_keybinds(&folders.game(), &folders.user()).unwrap();
        assert_eq!(base.named["camera_pan_up"].keys, ["UP"]);
        assert!(base.notices.is_empty());
        folders.profile("wasd_camera");
        let read = read_keybinds(&folders.game(), &folders.user()).unwrap();
        assert_eq!(read.named["camera_pan_up"], Keybind { file: "wasd_camera.txt".into(), keys: vec!["w".into(), "UP".into()] });
        assert_eq!(read.named["camera_pan_left"].keys, ["ctrl+g+a"], "a chord BattlePlan can't hold is handed on as written, for the keymap to refuse by name");
        assert_eq!(read.named["research_open"].keys, ["w"], "a keybind the profile doesn't name keeps its base key");
        std::fs::write(folders.user().join("keybind_profiles/wasd_camera.txt"), "camera_pan_up={ primary=\"i\" }\n").unwrap();
        let user = read_keybinds(&folders.game(), &folders.user()).unwrap();
        assert_eq!(user.named["camera_pan_up"].keys, ["i"], "the user folder's profile comes before the game's");
    }

    #[test]
    fn a_missing_profile_keeps_the_base_keys_with_a_named_notice_and_a_missing_file_is_named() {
        let folders = Folders::new("missing");
        folders.profile("arrows_only");
        let read = read_keybinds(&folders.game(), &folders.user()).unwrap();
        assert_eq!(read.named["camera_pan_up"].keys, ["UP"]);
        assert_eq!(read.notices, ["Keybind Profile “arrows_only” Not Found"]);
        std::fs::remove_file(folders.user().join("settings.txt")).unwrap();
        assert_eq!(read_keybinds(&folders.game(), &folders.user()).unwrap().named["camera_pan_up"].keys, ["UP"], "with no settings the game uses its base keys");
        std::fs::remove_file(folders.game().join("keybinds/00_keybinds.txt")).unwrap();
        std::fs::create_dir(folders.game().join("keybinds/00_keybinds.txt")).unwrap();
        assert!(read_keybinds(&folders.game(), &folders.user()).unwrap_err().starts_with("00_keybinds.txt: "), "a file that can't be read is named");
    }

    #[test]
    fn the_campaign_s_mod_stack_replaces_the_game_s_keybinds_and_its_profiles() {
        let folders = Folders::new("layered");
        let game = folders.game();
        let modded = folders.root.join("mod");
        std::fs::create_dir_all(modded.join("keybinds")).unwrap();
        std::fs::create_dir_all(modded.join("keybind_profiles")).unwrap();
        std::fs::write(modded.join("keybinds/00_keybinds.txt"), "camera_pan_up = { primary = \"i\" }
").unwrap();
        std::fs::write(modded.join("keybind_profiles/arrows.txt"), "camera_pan_left = { primary = \"j\" }
").unwrap();
        let layers = content_reader_layers::ResolvedLayers::from_folders(&[(&game, &[][..]), (&modded, &[][..])]).unwrap();
        folders.profile("");
        let read = read_layered(&layers, &folders.user()).unwrap();
        assert_eq!(read.named["camera_pan_up"].keys, ["i"], "the mod's keybinds file replaces the game's");
        folders.profile("arrows");
        let read = read_layered(&layers, &folders.user()).unwrap();
        assert_eq!(read.named["camera_pan_left"], Keybind { file: "arrows.txt".into(), keys: vec!["j".into()] }, "a profile the mod ships is found through the stack");
        assert!(read.notices.is_empty());
    }
}
