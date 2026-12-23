use replay::campaign::recorded::Recorded;
use replay_settings::recorder_settings::{NextLoad, RecorderSettings};
use replay_files::recording_files;
use replay_data::scope::CaptureMode;
use std::{
    path::{Component, Path, PathBuf},
    time::SystemTime,
};

fn plain_folder(name: &str) -> bool {
    let mut components = Path::new(name).components();
    matches!(components.next(), Some(Component::Normal(_))) && components.next().is_none()
}

pub(crate) fn campaign_folder(root: &Path, folder: Option<&str>) -> PathBuf {
    match folder {
        Some(name) if plain_folder(name) => root.join(name),
        _ => root.to_path_buf(),
    }
}

pub fn recording(folder: &Path, campaign: &str) -> Option<PathBuf> {
    recording_files::recording_of(folder, campaign.as_bytes())
        .ok()
        .flatten()
}

#[derive(Default)]
pub(crate) struct RecordingCache {
    key: Option<(PathBuf, String, Vec<(PathBuf, u64, SystemTime)>)>,
    found: Option<PathBuf>,
}

impl RecordingCache {
    pub fn get(&mut self, folder: &Path, campaign: &str) -> Option<PathBuf> {
        let listing = recording_files::listing(folder).unwrap_or_default();
        let key = (folder.to_path_buf(), campaign.to_owned(), listing);
        if self.key.as_ref() != Some(&key) {
            self.found = recording(folder, campaign);
            self.key = Some(key);
        }
        self.found.clone()
    }
}

fn waiting_sessions(root: &Path, folder: &Path, campaign: &str) -> Vec<PathBuf> {
    recorder::controller::session_folders(root)
        .into_iter()
        .filter(|session| {
            recorder::controller::waiting_campaigns(session)
                .iter()
                .any(|waiting| waiting.campaign == campaign && waiting.target == folder)
        })
        .collect()
}

fn holds_recording(root: &Path, folder: &Path, campaign: &str) -> bool {
    recording_files::recordings_of(folder, campaign.as_bytes())
        .map_or(true, |found| !found.is_empty())
        || replay_settings::publication::unsaved_path(folder, campaign).exists()
        || !waiting_sessions(root, folder, campaign).is_empty()
}

pub(crate) fn current_folder(settings: &RecorderSettings, root: &Path, campaign: &str) -> PathBuf {
    campaign_folder(
        root,
        settings
            .campaigns
            .get(campaign)
            .and_then(|choice| choice.folder.as_deref()),
    )
}

fn new_folder_name(root: &Path, campaign: &str) -> String {
    let mut number = 2_u64;
    loop {
        let name = format!("{campaign} ({number})");
        if !root.join(&name).exists() {
            return name;
        }
        number += 1;
    }
}

fn map_mode(folder: &Path, campaign: &str) -> bool {
    let other =
        |path: &Path| Recorded::open_newest(path).is_ok_and(|recorded| recorded.capture_mode != CaptureMode::Full);
    let unsaved = replay_settings::publication::unsaved_path(folder, campaign);
    let continued = if unsaved.exists() {
        other(&unsaved)
    } else {
        recording(folder, campaign).is_some_and(|path| other(&path))
    };
    continued
}

pub(crate) fn session_target_at(
    settings_path: &Path,
    root: &Path,
    campaign: &str,
    recorded: bool,
) -> Result<(PathBuf, bool), String> {
    let settings = RecorderSettings::load_from(settings_path)
        .map_err(|error| format!("BattlePlan Recorder settings couldn’t be read: {error}"))?;
    let current = current_folder(&settings, root, campaign);
    if settings.campaigns.get(campaign).map(|choice| choice.next) != Some(NextLoad::NewFile)
        && !map_mode(&current, campaign)
    {
        return Ok((current, false));
    }
    RecorderSettings::update_at(settings_path, |settings| {
        let choice = settings.campaigns.entry(campaign.to_owned()).or_default();
        let current = campaign_folder(root, choice.folder.as_deref());
        let new_file = choice.next == NextLoad::NewFile;
        let other = map_mode(&current, campaign);
        if !new_file && !other {
            return (current, false);
        }
        choice.next = NextLoad::Continue;
        if !other && !recorded && !holds_recording(root, &current, campaign) {
            return (current, true);
        }
        let name = new_folder_name(root, campaign);
        let folder = root.join(&name);
        choice.folder = Some(name);
        (folder, new_file)
    })
    .map(|applied| applied.logged("The recording’s folder choice").result)
    .map_err(|error| format!("BattlePlan Recorder settings couldn’t be saved: {error}"))
}

pub(crate) fn session_target(root: &Path, campaign: &str) -> Result<(PathBuf, bool), String> {
    session_target_at(&RecorderSettings::path(), root, campaign, false)
}
