mod files;
pub mod meter;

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

static REDIRECTED: std::sync::OnceLock<(PathBuf, PathBuf)> = std::sync::OnceLock::new();

pub fn folder(folder: Folder) -> io::Result<PathBuf> {
    if let Some((config, local)) = REDIRECTED.get() {
        let root = if folder == Folder::Config { config } else { local };
        return Ok(root.join(Layout::CURRENT.app_folder()));
    }
    Layout::CURRENT.locate(folder, |name| std::env::var_os(name))
}

pub fn redirect_process(config: &Path, local: &Path) -> io::Result<()> {
    if !config.is_absolute() || !local.is_absolute() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "a redirected folder must be absolute"));
    }
    let wanted = (config.to_owned(), local.to_owned());
    let held = REDIRECTED.get_or_init(|| wanted.clone());
    if *held == wanted {
        Ok(())
    } else {
        Err(io::Error::other(format!("this process's folders are already redirected to {} and {}", held.0.display(), held.1.display())))
    }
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
