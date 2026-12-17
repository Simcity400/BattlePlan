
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
}

pub const MISSING_USER: &str = "This Paradox user folder doesn’t exist.";

pub const MISSING_GAME: &str = if cfg!(windows) {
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
            receipt.replace(path, |out| serde_json::to_writer_pretty(out, self).map_err(io::Error::from))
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
            return Err(invalid(MISSING_USER));
        }
        Ok(ResolveOptions {
            game_dir: self.game_dir.clone(),
            user_dir: self.user_dir.clone(),
            cache_dir: Self::content_cache_dir_in(folders)?,
        })
    }


    pub fn content_cache_dir_in(folders: &platform::Folders) -> io::Result<PathBuf> {
        Ok(folders.cache()?.join("viewer"))
    }

    pub fn recording_library() -> io::Result<PathBuf> {
        let store = replay_settings::shared_folders::Store::process()?;
        let shared = store.read()?;
        store.effective_recordings(&shared.folders).canonicalize()
    }
}

#[derive(Clone)]
pub struct ContentOptions {
    pub options: ResolveOptions,
    pub allow_unverified: bool,
}
