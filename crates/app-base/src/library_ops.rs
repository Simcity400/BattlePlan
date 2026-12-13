use std::path::{Path, PathBuf};

use app_state::library::{Finished, Flags, Job};
use app_state::session::RecordingId;
use replay_files::recording_files::{self, NamesLock};
use replay_settings::recorder_settings::RecorderSettings;

pub const FLAGS: &str = "Campaign Flags";
pub const NAME_REFUSED: &str = "Choose a name with a letter or number Windows allows in file names.";
pub const NOT_A_RECORDING: &str = "Choose a BattlePlan recording to rename.";
pub const RECORDER_SAVING: &str = "BattlePlan Recorder is saving into this folder. Try again in a moment.";
pub const RECORDER_WRITING: &str = "BattlePlan Recorder is recording into this file. Rename it once the session is saved.";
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

pub fn run(job: &Job, settings: &Path) -> Result<Finished, String> {
    match job {
        Job::Rename { recording, path, name } => rename(path, name, recording, settings).map(|(path, warning)| Finished { warning, flags: None, renamed: Some(path) }),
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

pub fn rename(path: &Path, name: &str, recording: &RecordingId, settings: &Path) -> Result<(PathBuf, Option<String>), String> {
    let failed = |error: std::io::Error| format!("The recording couldn’t be renamed: {error}");
    let stem = recording_files::file_stem(name).ok_or(NAME_REFUSED)?;
    if !path.is_file() || !recording_files::is_recording(path) {
        return Err(NOT_A_RECORDING.into());
    }
    let folder = std::fs::canonicalize(path.parent().ok_or(NOT_A_RECORDING)?).map_err(failed)?;
    let _lock = NamesLock::try_now(&folder).map_err(failed)?.ok_or(RECORDER_SAVING)?;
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
        let renamed = recording_files::rename(path, &stem);
        if renamed.is_err()
            && let (true, Some(campaign)) = (added, &campaign)
        {
            warning = held.update(|settings| settings.choose_name(&folder, campaign, false))?.warning.or(warning);
        }
        Ok((renamed, warning))
    })
    .map_err(failed)?;
    let warning = warning.map(|warning| format!("The recording was renamed, but BattlePlan Recorder may not keep the name: {warning}"));
    renamed.map(|renamed| (renamed, warning)).map_err(|error| if error.raw_os_error() == Some(32) { RECORDER_WRITING.to_owned() } else { failed(error) })
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAMPAIGN: &str = "00000000-0000-4000-8000-000000000000";

    fn home(name: &str) -> PathBuf {
        let at = std::env::temp_dir().join("battleplan-library-controls").join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&at);
        std::fs::create_dir_all(&at).unwrap();
        at
    }

    #[test]
    fn a_rename_moves_the_file_and_marks_the_name_chosen() {
        let home = home("rename");
        let folder = home.join("recordings");
        std::fs::create_dir_all(&folder).unwrap();
        let settings = home.join("recorder").join("settings.json");
        let from = folder.join("Germany 1936.battleplan");
        std::fs::write(&from, b"a test's own bytes").unwrap();
        let recording = recording_of(CAMPAIGN);
        assert_eq!(campaign_id(&recording).as_deref(), Some(CAMPAIGN), "the app's recording id is the recorder's campaign key in hex");
        assert_eq!(rename(&from, "  ", &recording, &settings), Err(NAME_REFUSED.into()), "a name with nothing a file name allows is refused by name");
        let (to, warning) = rename(&from, "Plan: Z?", &recording, &settings).unwrap();
        assert_eq!(warning, None);
        assert_eq!(to, folder.join("Plan Z.battleplan"), "characters a file name refuses become spaces, collapsed");
        assert!(!from.exists() && std::fs::read(&to).unwrap() == b"a test's own bytes", "the file moved whole");
        let chosen = RecorderSettings::load_from(&settings).unwrap();
        assert!(chosen.name_chosen(&std::fs::canonicalize(&folder).unwrap(), CAMPAIGN.as_bytes()), "the recorder keeps the name the user chose");
        assert_eq!(rename(&from, "Again", &recording, &settings), Err(NOT_A_RECORDING.into()), "a file no longer there is not renamed");
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_flag_is_kept_in_the_recorders_settings_and_cleared_again() {
        let home = home("flag");
        let settings = home.join("recorder").join("settings.json");
        let recording = recording_of(CAMPAIGN);
        assert_eq!(flags(&settings).unwrap(), Flags::new(), "no settings file holds no flags");
        let (held, warning) = set_flag(&recording, Some("GER"), &settings).unwrap();
        assert_eq!((held.get(&recording).map(String::as_str), warning), (Some("GER"), None));
        assert_eq!(RecorderSettings::load_from(&settings).unwrap().campaigns[CAMPAIGN].flag.as_deref(), Some("GER"), "stored where the old app stored it");
        assert_eq!(flags(&settings).unwrap(), held, "and read back from there");
        let (held, _) = set_flag(&recording, None, &settings).unwrap();
        assert!(held.is_empty() && !RecorderSettings::load_from(&settings).unwrap().campaigns.contains_key(CAMPAIGN), "the shown country's flag again: nothing is kept");
        assert_eq!(set_flag(&RecordingId("zz".into()), Some("GER"), &settings), Err(NOT_A_CAMPAIGN.into()));
        std::fs::write(&settings, b"not json").unwrap();
        let failed = run(&Job::Flag { recording, tag: Some("ENG".into()) }, &settings).unwrap_err();
        assert!(failed.starts_with("The campaign flag couldn’t be saved:"), "a settings file that can't be read is a named failure: {failed}");
        let _ = std::fs::remove_dir_all(&home);
    }

}
