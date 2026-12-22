pub mod meter;
pub mod network;
pub mod stamps;
pub mod wait;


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

    const fn below_home(self, folder: Folder) -> &'static str {
        match (self, folder) {
            (Self::Windows, Folder::Config) => "AppData/Roaming",
            (Self::Windows, Folder::Data | Folder::Cache) => "AppData/Local",
            (Self::Xdg, Folder::Config) => ".config",
            (Self::Xdg, Folder::Data) => ".local/share",
            (Self::Xdg, Folder::Cache) => ".cache",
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
                let variable = match folder {
                    Folder::Config => "XDG_CONFIG_HOME",
                    Folder::Data => "XDG_DATA_HOME",
                    Folder::Cache => "XDG_CACHE_HOME",
                };
                match absolute(variable) {
                    Some(path) => path,
                    None => absolute("HOME").ok_or_else(|| unset("HOME"))?.join(self.below_home(folder)),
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
        let folders = Self::locate(Layout::CURRENT, |name| std::env::var_os(name));
        if cfg!(debug_assertions) {
            folders.refuse_the_users_own();
        }
        folders
    }

    fn refuse_the_users_own(&self) {
        let Some(home) = std::env::home_dir() else { return };
        let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_owned());
        for folder in [Folder::Config, Folder::Data, Folder::Cache] {
            let own = home.join(Layout::CURRENT.below_home(folder));
            if let Ok(found) = self.get(folder)
                && found.parent().is_some_and(|base| real(base) == real(&own))
            {
                panic!("{} is the user's own folder, and this build is only for tests: start it with the folders of platform::redirect", found.display());
            }
        }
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

    pub fn content_cache(&self) -> io::Result<PathBuf> {
        Ok(self.cache()?.join("viewer"))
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
