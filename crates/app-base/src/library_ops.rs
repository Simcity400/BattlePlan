use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use app_state::library::{Finished, Flags, Job};
use app_state::session::RecordingId;
use replay_files::recording_files::{self, NamesLock};
use replay_settings::recorder_settings::RecorderSettings;

pub const FLAGS: &str = "Campaign Flags";
pub const NAME_REFUSED: &str = "Choose a name with a letter or number Windows allows in file names.";
pub const NOT_A_RECORDING: &str = "Choose a BattlePlan recording to rename.";
pub const RECORDER_SAVING: &str = "BattlePlan Recorder is saving into this folder. Try again in a moment.";
const LOCK_WAITS: Duration = Duration::from_secs(2);
pub const IN_USE: &str = "This campaign is being recorded, or another program is using its file. You can rename it afterwards.";
pub const MOVED: &str = "This recording has just been given another name. The list shows it, so rename it there.";
pub const OTHER_CAMPAIGN: &str = "This file now holds another campaign, so it wasn’t renamed.";
pub const NOT_A_CAMPAIGN: &str = "This recording names no campaign, so its flag can’t be kept.";

pub fn campaign_id(recording: &RecordingId) -> Option<String> {
    let hex = recording.0.as_bytes();
    if hex.is_empty() || hex.len() % 2 != 0 {
        return None;
    }
    let bytes: Option<Vec<u8>> = hex.chunks(2).map(|pair| std::str::from_utf8(pair).ok().and_then(|pair| u8::from_str_radix(pair, 16).ok())).collect();
    bytes.and_then(|bytes| String::from_utf8(bytes).ok())
}

pub fn recording_of(campaign: &str) -> RecordingId {
    RecordingId(campaign.bytes().map(|byte| format!("{byte:02x}")).collect())
}

pub type CampaignHeld = fn(&std::fs::File) -> std::io::Result<RecordingId>;

pub fn run(job: &Job, settings: &Path, roots: &[PathBuf], unchecked: Option<&Path>, campaign_held: CampaignHeld) -> Result<Finished, String> {
    match job {
        Job::Rename { recording, path, name } => unchecked.and_then(|folder| crate::folder_answers::holds_own_data(roots, folder)).map_or_else(|| rename(path, name, recording, settings, campaign_held), Err).map(|(path, warning)| Finished { warning, flags: None, renamed: Some(path) }),
        Job::Flag { recording, tag } => set_flag(recording, tag.as_deref(), settings).map(|(flags, warning)| Finished { warning, flags: Some(flags), renamed: None }),
    }
}

pub fn flags(settings: &Path) -> Result<Flags, String> {
    let settings = RecorderSettings::load_from(settings).map_err(|error| format!("The recorder’s settings couldn’t be read: {error}"))?;
    Ok(held_flags(&settings))
}

fn held_flags(settings: &RecorderSettings) -> Flags {
    settings.campaigns.iter().filter_map(|(campaign, choice)| choice.flag.clone().map(|flag| (recording_of(campaign), flag))).collect()
}

pub fn set_flag(recording: &RecordingId, tag: Option<&str>, settings: &Path) -> Result<(Flags, Option<String>), String> {
    let campaign = campaign_id(recording).ok_or(NOT_A_CAMPAIGN)?;
    let tag = tag.map(str::trim).filter(|tag| !tag.is_empty() && !tag.contains('\0')).map(str::to_owned);
    let applied = RecorderSettings::update_at(settings, |settings| settings.campaigns.entry(campaign).or_default().flag = tag).map_err(|error| format!("The campaign flag couldn’t be saved: {error}"))?;
    let warning = applied.warning.map(|warning| format!("The flag was changed, but Windows didn’t confirm it was saved: {warning}"));
    Ok((held_flags(&applied.value), warning))
}

fn names_lock(folder: &Path) -> std::io::Result<Option<NamesLock>> {
    let until = Instant::now() + LOCK_WAITS;
    loop {
        match NamesLock::try_now(folder)? {
            None if Instant::now() < until => std::thread::sleep(Duration::from_millis(100)),
            lock => return Ok(lock),
        }
    }
}

pub fn rename(path: &Path, name: &str, recording: &RecordingId, settings: &Path, campaign_held: CampaignHeld) -> Result<(PathBuf, Option<String>), String> {
    let failed = |error: std::io::Error| match error.raw_os_error() {
        Some(32) if cfg!(windows) => IN_USE.to_owned(),
        _ if error.kind() == std::io::ErrorKind::ResourceBusy => IN_USE.to_owned(),
        _ => format!("The recording couldn’t be renamed: {error}"),
    };
    let stem = recording_files::file_stem(name).ok_or(NAME_REFUSED)?;
    let is_file = || std::fs::symlink_metadata(path).is_ok_and(|found| found.is_file());
    if !is_file() || !recording_files::is_recording(path) {
        return Err(NOT_A_RECORDING.into());
    }
    let folder = std::fs::canonicalize(path.parent().ok_or(NOT_A_RECORDING)?).map_err(failed)?;
    let _lock = names_lock(&folder).map_err(failed)?.ok_or(RECORDER_SAVING)?;
    if !is_file() {
        return Err(MOVED.into());
    }
    let file = recording_files::open_to_rename(path).map_err(failed)?;
    if !recording.0.is_empty() && campaign_held(&file).map_err(failed)? != *recording {
        return Err(OTHER_CAMPAIGN.into());
    }
    let campaign = campaign_id(recording);
    let (renamed, warning) = RecorderSettings::hold_at(settings, |held| {
        let mut added = false;
        let mut warning = None;
        if let Some(campaign) = &campaign {
            warning = held
                .update(|settings| {
                    added = !settings.name_chosen(&folder, campaign.as_bytes());
                    settings.choose_name(&folder, campaign, true);
                })?
                .warning;
        }
        let renamed = recording_files::rename_held(&file, path, &stem);
        if renamed.is_err()
            && let (true, Some(campaign)) = (added, &campaign)
        {
            warning = held.update(|settings| settings.choose_name(&folder, campaign, false))?.warning.or(warning);
        }
        Ok((renamed, warning))
    })
    .map_err(failed)?;
    let warning = warning.map(|warning| format!("The recording was renamed, but BattlePlan Recorder may not keep the name: {warning}"));
    renamed.map(|renamed| (renamed, warning)).map_err(failed)
}
