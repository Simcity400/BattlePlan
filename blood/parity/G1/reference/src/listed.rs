use std::path::{Path, PathBuf};

use app_details::details::battle::Section;
use app_state::map_settings::{Sound, Switch};
use app_state::settings::{ExportBackend, Settings};
use app_state::widget_defaults::Key;
use game_model::battle_link::BattleKind;
use serde_json::{Value, json};

include!(concat!(env!("OUT_DIR"), "/change.rs"));

pub fn answer(folder: &Path, sheet: &mut crate::Sheet) {
    let mut all = vec![Settings::default()];
    for path in crate::documents::files(folder, "settings-") {
        if let app_state::notice::Restored::Read(mut settings) = crate::documents::restored::<Settings>(&std::fs::read(&path).unwrap()) {
            if all.len() % 3 == 0 {
                settings.folders.user = Some("C:/Users/x/Documents/Paradox Interactive".into());
                settings.folders.recordings = Some("D:\\campaigns".into());
            }
            all.push(settings);
        }
    }
    for (at, settings) in all.iter().enumerate() {
        for setting in listed(settings) {
            sheet.tell(&format!("listed {at} {}", setting.name), &setting.json().to_string());
        }
    }
}
