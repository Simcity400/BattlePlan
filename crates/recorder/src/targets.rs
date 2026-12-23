use replay_settings::recorder_settings::{NextLoad, RecorderSettings, folder_in, same_path};
use std::path::{Path, PathBuf};

pub fn new_folder_name(root: &Path, campaign: &str) -> String {
    let mut number = 2_u64;
    loop {
        let name = format!("{campaign} ({number})");
        if !root.join(&name).exists() {
            return name;
        }
        number += 1;
    }
}

pub struct GoesOn {
    pub folder: PathBuf,
    pub new_file: bool,
}

pub fn goes_on_in(settings: &Path, root: &Path, refused_in: &Path, campaign: &str) -> Result<GoesOn, String> {
    RecorderSettings::update_at(settings, |settings| {
        let choice = settings.campaigns.entry(campaign.to_owned()).or_default();
        let current = folder_in(root, choice.folder.as_deref());
        if !same_path(&current, refused_in) {
            return GoesOn { folder: current, new_file: false };
        }
        let name = new_folder_name(root, campaign);
        let folder = root.join(&name);
        choice.folder = Some(name);
        choice.next = NextLoad::Continue;
        GoesOn { folder, new_file: true }
    })
    .map(|applied| applied.logged("The recording’s folder choice").result)
    .map_err(|error| format!("BattlePlan Recorder settings couldn’t be saved: {error}"))
}
