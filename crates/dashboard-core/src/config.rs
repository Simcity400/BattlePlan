
use crate::invalid;
use content_reader_layers::ResolveOptions;
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
pub struct Config {
    pub game_dir: PathBuf,
    pub user_dir: PathBuf,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub older_game_dirs: Vec<PathBuf>,
}

const MISSING_GAME: &str = if cfg!(windows) {
    "Choose the game folder that contains hoi4.exe."
} else {
    "Choose the game folder that contains hoi4.exe or hoi4."
};

impl Config {
    pub fn path() -> io::Result<PathBuf> {
        Self::path_in(platform::process())
    }

    pub fn path_in(folders: &platform::Folders) -> io::Result<PathBuf> {
        Ok(folders.config()?.join("content.json"))
    }

    pub fn load() -> io::Result<Self> {
        Self::load_in(platform::process())
    }

    pub fn load_in(folders: &platform::Folders) -> io::Result<Self> {
        let path = Self::path_in(folders)?;
        let config = Self::load_from(&path)?;
        for folder in [&config.game_dir, &config.user_dir] {
            if !folder.as_os_str().is_empty() && !folder.is_absolute() {
                let shape = if cfg!(windows) { "not a full Windows path" } else { "not a full path on this system" };
                return Err(invalid(format!("{}: the saved folder {} is {shape}; choose the folder again", path.display(), folder.display())));
            }
        }
        Ok(config)
    }

    fn load_from(path: &Path) -> io::Result<Self> {
        match fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|error| invalid(format!("{}: {error}", path.display()))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error),
        }
    }

    pub fn save(&self) -> io::Result<replay_settings::exit::Applied> {
        self.resolve_options()?;
        self.save_folders_at(&Self::path()?)
    }

    fn save_folders_at(&self, path: &Path) -> io::Result<replay_settings::exit::Applied> {
        replay_settings::exit::EXIT.under_lock(&path.with_extension("lock"), replay_settings::exit::What::Change, |receipt| {
            let mut config = Config::load_from(path)?;
            config.game_dir = self.game_dir.clone();
            config.user_dir = self.user_dir.clone();
            receipt.replace(path, |out| serde_json::to_writer_pretty(out, &config).map_err(io::Error::from))
        })
    }

    pub fn resolve_options(&self) -> io::Result<ResolveOptions> {
        self.resolve_options_in(platform::process())
    }

    pub fn resolve_options_in(&self, folders: &platform::Folders) -> io::Result<ResolveOptions> {
        if content_reader_layers::GameExecutable::find(&self.game_dir).is_none() {
            return Err(invalid(MISSING_GAME));
        }
        if !self.user_dir.is_dir() {
            return Err(invalid("This Paradox user folder doesn’t exist."));
        }
        Ok(ResolveOptions {
            game_dir: self.game_dir.clone(),
            user_dir: self.user_dir.clone(),
            cache_dir: Self::content_cache_dir_in(folders)?,
        })
    }

    pub fn content_cache_dir() -> io::Result<PathBuf> {
        Self::content_cache_dir_in(platform::process())
    }

    pub fn content_cache_dir_in(folders: &platform::Folders) -> io::Result<PathBuf> {
        Ok(folders.cache()?.join("viewer"))
    }

    pub fn recording_library() -> io::Result<PathBuf> {
        let library = match replay_settings::recorder_settings::RecorderSettings::load()?.save_folder {
            Some(folder) => folder,
            None => platform::captures_dir()?,
        };
        library.canonicalize()
    }
}

#[derive(Clone)]
pub struct ContentOptions {
    pub options: ResolveOptions,
    pub allow_unverified: bool,
    pub presentation: crate::presentation::Admitted,
}

pub struct LoadContext {
    pub content: Option<ContentOptions>,
}

impl LoadContext {
    pub fn content(&self) -> io::Result<&ContentOptions> {
        self.content
            .as_ref()
            .ok_or_else(|| crate::invalid("Choose the game and user folders in Settings first"))
    }
}

#[cfg(test)]
mod tests {
    use super::Config;
    use std::path::Path;

    fn folder() -> std::path::PathBuf {
        let folder =
            std::env::temp_dir().join(format!("hoi4-content-config-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&folder).unwrap();
        folder
    }

    #[test]
    fn a_saved_folder_of_the_other_systems_shape_is_refused_before_it_is_probed() {
        let root = folder();
        let folders = platform::Folders::under(&root, &root);
        let path = Config::path_in(&folders).unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let foreign = if cfg!(windows) { "/home/player/.local/share/Paradox Interactive" } else { "C:/Profiles/player" };
        std::fs::write(&path, serde_json::json!({ "game_dir": root, "user_dir": foreign }).to_string()).unwrap();
        let refused = Config::load_in(&folders).expect_err("a path of the other system is refused").to_string();
        assert!(refused.contains(foreign), "{refused}");
        assert!(Config::load_from(&path).is_ok(), "a later save can still merge over it");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_folder_save_keeps_the_other_preferences() {
        let folder = folder();
        let path = folder.join("BattlePlan").join("content.json");
        assert_eq!(Config::load_from(&path).unwrap(), Config::default());
        for round in 0..2 {
            let _ = Config {
                game_dir: format!("G{round}").into(),
                user_dir: format!("U{round}").into(),
                older_game_dirs: vec!["old".into()],
            }
            .save_folders_at(&path)
            .unwrap();
            let saved = Config::load_from(&path).unwrap();
            assert_eq!(saved.game_dir, Path::new(&format!("G{round}")));
            assert_eq!(saved.user_dir, Path::new(&format!("U{round}")));
        }
        std::fs::write(&path, b"not json").unwrap();
        let damaged = Config::load_from(&path).unwrap_err().to_string();
        assert!(damaged.contains(&path.display().to_string()), "{damaged}");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_folder_refusal_names_the_folder_that_is_wrong() {
        let folder = folder();
        let game = folder.join("game");
        std::fs::create_dir(&game).unwrap();
        let refusal = |game_dir: &Path, user_dir: &Path| {
            Config {
                game_dir: game_dir.into(),
                user_dir: user_dir.into(),
                older_game_dirs: Vec::new(),
            }
            .resolve_options()
            .unwrap_err()
            .to_string()
        };
        assert_eq!(
            refusal(&folder, &folder),
            super::MISSING_GAME
        );
        std::fs::write(game.join("hoi4.exe"), b"").unwrap();
        assert_eq!(
            refusal(&game, &folder.join("missing")),
            "This Paradox user folder doesn’t exist."
        );
        std::fs::remove_dir_all(&folder).unwrap();
    }

}
