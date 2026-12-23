
#[cfg(feature = "recording")]
use replay::campaign::{file as live, recorded::read_failed};
#[cfg(feature = "recording")]
use std::collections::BTreeMap;
use std::{
    fs::{self, File, OpenOptions},
    io,
    path::{Path, PathBuf},
};

pub use replay_settings::publication::open_to_rename;

pub const EXTENSION: &str = "battleplan";
const LOCK: &str = "recording-names.lock";
const MAX_COMPONENT: usize = 255;
pub const MAX_STEM: usize = MAX_COMPONENT - ".battleplan".len() - " (18446744073709551615)".len();

pub fn is_recording(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case(EXTENSION))
}

fn at(path: &Path, error: io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("{}: {error}", path.display()))
}

#[cfg(feature = "recording")]
pub fn campaign_of(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match live::newest(path) {
        Err(error) if read_failed(&error) => Err(at(path, error)),
        Err(_) => Ok(None),
        Ok(newest) => Ok(newest.campaign.filter(|campaign| replay_data::witness::is_campaign_uuid(campaign))),
    }
}

#[cfg(feature = "recording")]
pub type Found = BTreeMap<Vec<u8>, Vec<PathBuf>>;

#[cfg(feature = "recording")]
pub fn recordings(folder: &Path) -> io::Result<Found> {
    let mut found = BTreeMap::<_, Vec<_>>::new();
    let entries = match fs::read_dir(folder) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(found),
        entries => entries.map_err(|error| at(folder, error))?,
    };
    for entry in entries {
        let entry = entry.map_err(|error| at(folder, error))?;
        let path = entry.path();
        if entry
            .file_type()
            .map_err(|error| at(&path, error))?
            .is_file()
            && is_recording(&path)
            && let Some(campaign) = campaign_of(&path)?
        {
            found
                .entry(campaign.to_ascii_lowercase())
                .or_default()
                .push(path);
        }
    }
    found.values_mut().for_each(|paths| paths.sort());
    Ok(found)
}

pub fn listing(folder: &Path) -> io::Result<Vec<(PathBuf, u64, std::time::SystemTime)>> {
    let mut listed = Vec::new();
    let entries = match fs::read_dir(folder) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(listed),
        entries => entries.map_err(|error| at(folder, error))?,
    };
    for entry in entries {
        let entry = entry.map_err(|error| at(folder, error))?;
        let metadata = entry.metadata().map_err(|error| at(&entry.path(), error))?;
        if metadata.is_file() && is_recording(&entry.path()) {
            listed.push((entry.path(), metadata.len(), metadata.modified()?));
        }
    }
    listed.sort();
    Ok(listed)
}

#[cfg(feature = "recording")]
pub fn recordings_of(folder: &Path, campaign: &[u8]) -> io::Result<Vec<PathBuf>> {
    Ok(recordings(folder)?
        .remove(&campaign.to_ascii_lowercase())
        .unwrap_or_default())
}

#[cfg(feature = "recording")]
pub(crate) fn one_recording(
    folder: &Path,
    campaign: &[u8],
    found: Vec<PathBuf>,
) -> io::Result<Option<PathBuf>> {
    if found.len() > 1 {
        let names: Vec<_> = found
            .iter()
            .filter_map(|path| path.file_name())
            .map(|name| name.to_string_lossy())
            .collect();
        return Err(io::Error::other(format!(
            "{} holds {} recordings of campaign {} ({}); keep one there and move the others",
            folder.display(),
            found.len(),
            String::from_utf8_lossy(campaign),
            names.join(", ")
        )));
    }
    Ok(found.into_iter().next())
}

#[cfg(feature = "recording")]
pub fn recording_of(folder: &Path, campaign: &[u8]) -> io::Result<Option<PathBuf>> {
    one_recording(folder, campaign, recordings_of(folder, campaign)?)
}

#[cfg(feature = "recording")]
pub fn uncommitted(path: &Path) -> io::Result<bool> {
    if fs::metadata(path)?.len() == 0 {
        return Ok(true);
    }
    Ok(live::holds_no_revision(path))
}

#[cfg(feature = "recording")]
pub fn unsaved_recordings(folder: &Path) -> io::Result<BTreeMap<Vec<u8>, Result<PathBuf, String>>> {
    let unsaved = replay_settings::publication::unsaved_folder(folder);
    let entries = match fs::read_dir(&unsaved) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        entries => entries.map_err(|error| at(&unsaved, error))?,
    };
    let mut claimed = BTreeMap::<Vec<u8>, Vec<(PathBuf, bool)>>::new();
    for entry in entries {
        let entry = entry.map_err(|error| at(&unsaved, error))?;
        let path = entry.path();
        if !entry
            .file_type()
            .map_err(|error| at(&path, error))?
            .is_file()
            || !is_recording(&path)
        {
            continue;
        }
        let name = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .map(|stem| stem.as_bytes().to_ascii_lowercase())
            .filter(|stem| replay_data::witness::is_campaign_uuid(stem));
        let header = if uncommitted(&path).map_err(|error| at(&path, error))? {
            name.clone()
        } else {
            campaign_of(&path)?.map(|campaign| campaign.to_ascii_lowercase())
        };
        let own = header.is_some() && header == name;
        for campaign in [header, name.filter(|_| !own)].into_iter().flatten() {
            claimed
                .entry(campaign)
                .or_default()
                .push((path.clone(), own));
        }
    }
    Ok(claimed
        .into_iter()
        .map(|(campaign, files)| {
            let found = match files.as_slice() {
                [(path, true)] => Ok(path.clone()),
                files => {
                    let mut names: Vec<_> = files
                        .iter()
                        .filter_map(|(path, _)| path.file_name())
                        .map(|name| name.to_string_lossy())
                        .collect();
                    names.sort();
                    let campaign = String::from_utf8_lossy(&campaign);
                    Err(format!(
                        "{}: the unsaved recording of campaign {campaign} is ambiguous ({}); only {campaign}.{EXTENSION}, its header naming that campaign, may be there",
                        unsaved.display(),
                        names.join(", "),
                    ))
                }
            };
            (campaign, found)
        })
        .collect())
}

#[cfg(feature = "recording")]
pub fn unsaved_recording(folder: &Path, campaign: &[u8]) -> io::Result<Option<PathBuf>> {
    unsaved_recordings(folder)?
        .remove(&campaign.to_ascii_lowercase())
        .transpose()
        .map_err(io::Error::other)
}

fn units(character: char) -> usize {
    if cfg!(windows) { character.len_utf16() } else { character.len_utf8() }
}

pub fn name_units(text: &str) -> usize {
    text.chars().map(units).sum()
}

pub fn truncate(text: &str, limit: usize) -> &str {
    let mut used = 0;
    for (at, character) in text.char_indices() {
        used += units(character);
        if used > limit {
            return &text[..at];
        }
    }
    text
}

const DEVICES: [&str; 4] = ["CON", "PRN", "AUX", "NUL"];

fn device_name(base: &str) -> bool {
    let base = base.trim_end_matches(' ');
    if DEVICES
        .iter()
        .any(|device| base.eq_ignore_ascii_case(device))
    {
        return true;
    }
    let mut characters = base.chars();
    let prefix: String = characters.by_ref().take(3).collect();
    let rest: String = characters.collect();
    (prefix.eq_ignore_ascii_case("COM") || prefix.eq_ignore_ascii_case("LPT"))
        && matches!(
            rest.as_str(),
            "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
        )
}

pub fn file_stem(text: &str) -> Option<String> {
    let spaced: String = text
        .chars()
        .map(|character| {
            if character.is_control() || "<>:\"/\\|?*".contains(character) {
                ' '
            } else {
                character
            }
        })
        .collect();
    let joined = spaced.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut escaped = joined.trim_end_matches([' ', '.']).to_owned();
    let base = escaped.split('.').next().unwrap_or_default().len();
    if device_name(&escaped[..base]) {
        escaped.insert(base, '_');
    }
    let stem = truncate(&escaped, MAX_STEM).trim_end_matches([' ', '.']);
    (!stem.is_empty()).then(|| stem.to_owned())
}

fn numbered(folder: &Path, stem: &str, number: u64) -> PathBuf {
    folder.join(if number == 1 {
        format!("{stem}.{EXTENSION}")
    } else {
        format!("{stem} ({number}).{EXTENSION}")
    })
}

pub fn unique_path(folder: &Path, stem: &str, own: Option<&Path>) -> io::Result<PathBuf> {
    let own = own.map(fs::canonicalize).transpose()?;
    for number in 1_u64.. {
        let path = numbered(folder, stem, number);
        match fs::symlink_metadata(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(path),
            Err(error) => return Err(at(&path, error)),
            Ok(entry) if !entry.file_type().is_symlink() && own.is_some() && own == Some(fs::canonicalize(&path)?) => return Ok(path),
            Ok(_) => {}
        }
    }
    Err(io::Error::other("no free recording name"))
}

pub fn stem_is(stem: &str, wanted: &str) -> bool {
    stem == wanted
        || stem
            .strip_prefix(wanted)
            .and_then(|rest| rest.strip_prefix(" ("))
            .and_then(|rest| rest.strip_suffix(')'))
            .is_some_and(|number| {
                number.parse::<u64>().is_ok_and(|number| number >= 2) && !number.starts_with('0')
            })
}

pub fn rename(from: &Path, stem: &str) -> io::Result<PathBuf> {
    rename_by(from, stem, |to| replay_settings::publication::rename_new(from, to))
}

pub fn rename_held(held: &File, from: &Path, stem: &str) -> io::Result<PathBuf> {
    rename_by(from, stem, |to| replay_settings::publication::rename_held(held, from, to))
}

fn rename_by(from: &Path, stem: &str, place: impl Fn(&Path) -> io::Result<Option<io::Error>>) -> io::Result<PathBuf> {
    let folder = from
        .parent()
        .ok_or_else(|| io::Error::other("recording has no folder"))?;
    loop {
        let to = unique_path(folder, stem, Some(from))?;
        if to.file_name() == from.file_name() {
            return Ok(to);
        }
        match place(&to) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            result => return result.map(|unsynced| moved(to, unsynced)),
        }
    }
}

fn moved(to: PathBuf, unsynced: Option<io::Error>) -> PathBuf {
    if let Some(error) = unsynced {
        eprintln!("{}: moved, but the system didn’t confirm it reached the disk: {error}", to.display());
    }
    to
}

pub fn place_new(source: &Path, folder: &Path, stem: &str) -> io::Result<PathBuf> {
    for number in 1_u64.. {
        let target = numbered(folder, stem, number);
        match replay_settings::publication::rename_new(source, &target) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            result => return result.map(|unsynced| moved(target, unsynced)),
        }
    }
    Err(io::Error::other("no free recording name"))
}

pub fn publish_new(
    folder: &Path,
    stem: &str,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<PathBuf> {
    let temporary = folder.join(format!("{stem}.{EXTENSION}.{}.tmp", std::process::id()));
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&temporary)?;
    let placed = write(&mut file)
        .and_then(|()| file.sync_all())
        .and_then(|()| {
            drop(file);
            place_new(&temporary, folder, stem)
        });
    if placed.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    placed
}

pub struct NamesLock {
    _held: File,
}

impl NamesLock {
    fn open(folder: &Path) -> io::Result<File> {
        fs::create_dir_all(folder)?;
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.attributes(windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_HIDDEN);
        }
        options.open(folder.join(LOCK))
    }

    pub fn wait(folder: &Path) -> io::Result<Self> {
        let lock = Self::open(folder)?;
        lock.lock()?;
        Ok(Self { _held: lock })
    }

    pub fn while_free<T>(folder: &Path, work: impl FnOnce() -> T) -> io::Result<Option<T>> {
        let lock = match OpenOptions::new().read(true).write(true).open(folder.join(LOCK)) {
            Ok(lock) => lock,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Some(work())),
            Err(error) => return Err(error),
        };
        match lock.try_lock() {
            Ok(()) => Ok(Some(work())),
            Err(fs::TryLockError::WouldBlock) => Ok(None),
            Err(fs::TryLockError::Error(error)) => Err(error),
        }
    }

    pub fn try_now(folder: &Path) -> io::Result<Option<Self>> {
        let lock = Self::open(folder)?;
        match lock.try_lock() {
            Ok(()) => Ok(Some(Self { _held: lock })),
            Err(fs::TryLockError::WouldBlock) => Ok(None),
            Err(fs::TryLockError::Error(error)) => Err(error),
        }
    }
}
