use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    Stable,
    Nightly,
}

impl Channel {
    pub fn name(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Nightly => "nightly",
        }
    }
}

#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Saved {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    channel: Option<Channel>,
}

pub fn path_in(data_dir: &Path) -> PathBuf {
    data_dir.join("updates.json")
}

pub(crate) fn path_from(folders: &platform::Folders) -> Result<PathBuf, String> {
    folders
        .data()
        .map(|data| path_in(&data))
        .map_err(|error| format!("The update channel has nowhere to be saved: {error}"))
}

fn path() -> Result<PathBuf, String> {
    path_from(platform::process())
}

pub fn load_in(data_dir: &Path) -> Result<Option<Channel>, String> {
    load_from_path(&path_in(data_dir))
}

pub fn load_from(folders: &platform::Folders) -> Result<Option<Channel>, String> {
    load_from_path(&path_from(folders)?)
}

pub fn load() -> Result<Option<Channel>, String> {
    load_from_path(&path()?)
}

fn load_from_path(path: &Path) -> Result<Option<Channel>, String> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice::<Saved>(&bytes)
            .map(|saved| saved.channel)
            .map_err(|error| format!("{} couldn’t be read: {error}", path.display())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("{} couldn’t be read: {error}", path.display())),
    }
}

pub fn save_in(
    data_dir: &Path,
    channel: Channel,
    write: impl FnOnce(&Path, &[u8]) -> io::Result<Option<String>>,
) -> Result<Option<String>, String> {
    save_to(&path_in(data_dir), channel, write)
}


pub fn save(
    channel: Channel,
    write: impl FnOnce(&Path, &[u8]) -> io::Result<Option<String>>,
) -> Result<Option<String>, String> {
    save_to(&path()?, channel, write)
}

fn save_to(
    path: &Path,
    channel: Channel,
    write: impl FnOnce(&Path, &[u8]) -> io::Result<Option<String>>,
) -> Result<Option<String>, String> {
    serde_json::to_vec_pretty(&Saved { channel: Some(channel) })
        .map_err(io::Error::from)
        .and_then(|bytes| write(path, &bytes))
        .map_err(|error| format!("{} couldn’t be saved: {error}", path.display()))
}
