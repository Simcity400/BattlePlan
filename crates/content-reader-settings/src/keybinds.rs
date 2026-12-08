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

fn entries(path: &Path, document: &parser::Document, into: &mut BTreeMap<String, Keybind>) {
    for item in &document.items {
        let (Some(key), Some(fields)) = (item.key.as_deref(), item.value.items()) else { continue };
        let text = |name: &str| fields.iter().find(|field| field.key.as_deref() == Some(name.as_bytes())).and_then(|field| field.value.read_string()).map(|bytes| String::from_utf8_lossy(bytes).into_owned());
        let keys: Vec<String> = ["primary", "secondary"].into_iter().filter_map(text).filter(|text| !text.is_empty()).collect();
        into.insert(String::from_utf8_lossy(key).into_owned(), Keybind { file: file_name(path), keys });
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

pub fn read_keybinds(game: &Path, user: &Path) -> Result<Keybinds, String> {
    let folder = game.join("keybinds");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&folder).map_err(|error| format!("keybinds: {error}"))?.filter_map(Result::ok).map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|extension| extension == "txt")).collect();
    files.sort();
    let mut out = Keybinds::default();
    for path in &files {
        entries(path, &read(path)?, &mut out.named);
    }
    let profile = active_profile(user)?;
    if profile.is_empty() {
        return Ok(out);
    }
    let file = format!("{profile}.txt");
    let found = [user.join("keybind_profiles").join(&file), game.join("keybind_profiles").join(&file)].into_iter().find(|path| path.is_file());
    match found {
        Some(path) => entries(&path, &read(&path)?, &mut out.named),
        None => out.notices.push(profile_not_found(&profile)),
    }
    Ok(out)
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
}
