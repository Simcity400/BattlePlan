mod files;
pub mod child;
pub mod meter;
pub mod wait;

pub use files::refuse_overwriting;

use std::{
    ffi::OsString,
    io,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Folder {
    Config,
    Data,
    Cache,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    Windows,
    Xdg,
}

impl Layout {
    pub const CURRENT: Self = if cfg!(windows) { Self::Windows } else { Self::Xdg };

    pub const fn app_folder(self) -> &'static str {
        match self {
            Self::Windows => "BattlePlan",
            Self::Xdg => "battleplan",
        }
    }

    pub fn locate(self, folder: Folder, env: impl Fn(&str) -> Option<OsString>) -> io::Result<PathBuf> {
        let absolute = |name: &str| env(name).map(PathBuf::from).filter(|path| path.is_absolute());
        let base = match (self, folder) {
            (Self::Windows, Folder::Config) => absolute("APPDATA").ok_or_else(|| unset("APPDATA"))?,
            (Self::Windows, Folder::Data | Folder::Cache) => {
                absolute("LOCALAPPDATA").ok_or_else(|| unset("LOCALAPPDATA"))?
            }
            (Self::Xdg, _) => {
                let (variable, fallback) = match folder {
                    Folder::Config => ("XDG_CONFIG_HOME", ".config"),
                    Folder::Data => ("XDG_DATA_HOME", ".local/share"),
                    Folder::Cache => ("XDG_CACHE_HOME", ".cache"),
                };
                match absolute(variable) {
                    Some(path) => path,
                    None => absolute("HOME").ok_or_else(|| unset("HOME"))?.join(fallback),
                }
            }
        };
        Ok(base.join(self.app_folder()))
    }

    pub fn redirect(self, config: &Path, local: &Path) -> Vec<(&'static str, PathBuf)> {
        match self {
            Self::Windows => vec![("APPDATA", config.to_owned()), ("LOCALAPPDATA", local.to_owned())],
            Self::Xdg => vec![
                ("XDG_CONFIG_HOME", config.to_owned()),
                ("XDG_DATA_HOME", local.to_owned()),
                ("XDG_CACHE_HOME", local.to_owned()),
            ],
        }
    }
}

fn unset(name: &str) -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, format!("{name} is not set to an absolute folder"))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folders {
    config: Result<PathBuf, String>,
    data: Result<PathBuf, String>,
    cache: Result<PathBuf, String>,
}

impl Folders {
    pub fn locate(layout: Layout, env: impl Fn(&str) -> Option<OsString>) -> Self {
        let at = |folder| layout.locate(folder, &env).map_err(|error| error.to_string());
        Self { config: at(Folder::Config), data: at(Folder::Data), cache: at(Folder::Cache) }
    }

    pub fn from_env() -> Self {
        Self::locate(Layout::CURRENT, |name| std::env::var_os(name))
    }

    pub fn under(config: &Path, local: &Path) -> Self {
        let app = Layout::CURRENT.app_folder();
        let at = |root: &Path| {
            if root.is_absolute() {
                Ok(root.join(app))
            } else {
                Err(format!("{} is not an absolute folder", root.display()))
            }
        };
        Self { config: at(config), data: at(local), cache: at(local) }
    }

    pub fn with_cache(mut self, cache: &Path) -> Self {
        self.cache = if cache.is_absolute() { Ok(cache.to_owned()) } else { Err(format!("{} is not an absolute folder", cache.display())) };
        self
    }

    pub fn get(&self, folder: Folder) -> io::Result<PathBuf> {
        let found = match folder {
            Folder::Config => &self.config,
            Folder::Data => &self.data,
            Folder::Cache => &self.cache,
        };
        found.clone().map_err(|error| io::Error::new(io::ErrorKind::NotFound, error))
    }

    pub fn config(&self) -> io::Result<PathBuf> {
        self.get(Folder::Config)
    }

    pub fn data(&self) -> io::Result<PathBuf> {
        self.get(Folder::Data)
    }

    pub fn cache(&self) -> io::Result<PathBuf> {
        self.get(Folder::Cache)
    }

    pub fn captures(&self) -> io::Result<PathBuf> {
        Ok(self.data()?.join("captures"))
    }
}

static PROCESS: std::sync::OnceLock<Folders> = std::sync::OnceLock::new();

pub fn enter(folders: Folders) -> io::Result<&'static Folders> {
    let held = PROCESS.get_or_init(|| folders.clone());
    if *held == folders {
        Ok(held)
    } else {
        Err(io::Error::other(format!("this process's folders were already chosen as {held:?}, not {folders:?}")))
    }
}

pub fn process() -> &'static Folders {
    PROCESS.get_or_init(Folders::from_env)
}

pub fn folder(folder: Folder) -> io::Result<PathBuf> {
    process().get(folder)
}

pub fn config_dir() -> io::Result<PathBuf> {
    folder(Folder::Config)
}

pub fn data_dir() -> io::Result<PathBuf> {
    folder(Folder::Data)
}

pub fn cache_dir() -> io::Result<PathBuf> {
    folder(Folder::Cache)
}

pub fn captures_dir() -> io::Result<PathBuf> {
    Ok(data_dir()?.join("captures"))
}

pub fn redirect(config: &Path, local: &Path) -> Vec<(&'static str, PathBuf)> {
    Layout::CURRENT.redirect(config, local)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> + use<> {
        let map: HashMap<String, OsString> = pairs.iter().map(|(k, v)| ((*k).to_owned(), OsString::from(v))).collect();
        move |name| map.get(name).cloned()
    }

    fn root(path: &str) -> PathBuf {
        if cfg!(windows) { PathBuf::from(format!("C:{path}")) } else { PathBuf::from(path) }
    }

    #[test]
    fn windows_keeps_roaming_config_and_local_data() {
        let (roaming, local) = (root("/profile/roaming"), root("/profile/local"));
        let (roaming_text, local_text) = (roaming.display().to_string(), local.display().to_string());
        let lookup = env(&[("APPDATA", &roaming_text), ("LOCALAPPDATA", &local_text)]);
        assert_eq!(Layout::Windows.locate(Folder::Config, &lookup).unwrap(), roaming.join("BattlePlan"));
        assert_eq!(Layout::Windows.locate(Folder::Data, &lookup).unwrap(), local.join("BattlePlan"));
        assert_eq!(Layout::Windows.locate(Folder::Cache, &lookup).unwrap(), local.join("BattlePlan"));
        assert!(Layout::Windows.locate(Folder::Config, env(&[])).is_err());
    }

    #[test]
    fn xdg_uses_base_directories_and_ignores_relative_values() {
        let (home, config) = (root("/home/user"), root("/elsewhere/config"));
        let (home_text, config_text) = (home.display().to_string(), config.display().to_string());
        let lookup = env(&[
            ("HOME", &home_text),
            ("XDG_CONFIG_HOME", &config_text),
            ("XDG_DATA_HOME", "relative/data"),
        ]);
        assert_eq!(Layout::Xdg.locate(Folder::Config, &lookup).unwrap(), config.join("battleplan"));
        assert_eq!(Layout::Xdg.locate(Folder::Data, &lookup).unwrap(), home.join(".local/share/battleplan"));
        assert_eq!(Layout::Xdg.locate(Folder::Cache, &lookup).unwrap(), home.join(".cache/battleplan"));
        assert!(Layout::Xdg.locate(Folder::Data, env(&[])).is_err());
    }

    #[test]
    fn a_layout_value_keeps_each_folder_and_each_refusal_of_its_own() {
        let (config, local) = (root("/scratch/roaming"), root("/scratch/local"));
        let app = Layout::CURRENT.app_folder();
        let under = Folders::under(&config, &local);
        assert_eq!((under.config().unwrap(), under.data().unwrap(), under.cache().unwrap()), (config.join(app), local.join(app), local.join(app)));
        assert_eq!(under.captures().unwrap(), local.join(app).join("captures"));
        assert!(Folders::under(Path::new("relative"), &local).config().is_err());
        let unplaced = Folders::locate(Layout::CURRENT, env(&[]));
        let refused = unplaced.data().unwrap_err().to_string();
        assert!(refused.contains(if cfg!(windows) { "LOCALAPPDATA" } else { "HOME" }), "{refused}");
    }

    #[test]
    fn redirect_points_every_folder_under_the_given_roots() {
        let config = root("/scratch/roaming");
        let local = root("/scratch/local");
        for layout in [Layout::Windows, Layout::Xdg] {
            let pairs = layout.redirect(&config, &local);
            let lookup = |name: &str| pairs.iter().find(|(k, _)| *k == name).map(|(_, v)| v.clone().into_os_string());
            assert_eq!(layout.locate(Folder::Config, lookup).unwrap(), config.join(layout.app_folder()));
            assert_eq!(layout.locate(Folder::Data, lookup).unwrap(), local.join(layout.app_folder()));
            assert_eq!(layout.locate(Folder::Cache, lookup).unwrap(), local.join(layout.app_folder()));
        }
    }
}
