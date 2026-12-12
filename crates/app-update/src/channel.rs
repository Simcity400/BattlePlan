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

pub fn path_from(folders: &platform::Folders) -> Result<PathBuf, String> {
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

pub fn save_to_folders(
    folders: &platform::Folders,
    channel: Channel,
    write: impl FnOnce(&Path, &[u8]) -> io::Result<Option<String>>,
) -> Result<Option<String>, String> {
    save_to(&path_from(folders)?, channel, write)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_channel_is_saved_only_through_the_hosts_admitted_write() {
        let path = Path::new("updates.json");
        let refused = save_to(path, Channel::Nightly, |_, _| {
            Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "BattlePlan is closing, so nothing more is written.",
            ))
        });
        assert_eq!(
            refused,
            Err("updates.json couldn’t be saved: BattlePlan is closing, so nothing more is written.".to_owned()),
            "a channel chosen once BattlePlan closes is refused by name"
        );
        let mut written = None;
        let warning = save_to(path, Channel::Nightly, |to, bytes| {
            written = Some((to.to_path_buf(), bytes.to_vec()));
            Ok(None)
        })
        .unwrap();
        assert_eq!(warning, None);
        let (to, bytes) = written.unwrap();
        assert_eq!(to, path);
        assert_eq!(serde_json::from_slice::<Saved>(&bytes).unwrap().channel, Some(Channel::Nightly));
    }

    #[test]
    fn the_channel_uses_the_selected_platform_profile_and_names_an_unset_folder() {
        let root = std::env::temp_dir().join(format!("battleplan-channel-profile-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let config = root.join("roaming");
        let local = root.join("local");
        fs::create_dir_all(&config).unwrap();
        fs::create_dir_all(&local).unwrap();
        let folders = platform::Folders::under(&config, &local);
        assert_eq!(load_from(&folders).unwrap(), None);
        let expected = folders.data().unwrap().join("updates.json");
        save_to_folders(&folders, Channel::Nightly, |to, bytes| {
            assert_eq!(to, expected);
            if let Some(parent) = to.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(to, bytes)?;
            Ok(None)
        })
        .unwrap();
        assert_eq!(load_from(&folders).unwrap(), Some(Channel::Nightly));
        assert_eq!(load_in(&folders.data().unwrap()).unwrap(), Some(Channel::Nightly));
        let missing = platform::Folders::locate(platform::Layout::Windows, |_| None);
        let refused = load_from(&missing).unwrap_err();
        assert!(refused.contains("LOCALAPPDATA"), "{refused}");
        let _ = fs::remove_dir_all(&root);
    }
}
