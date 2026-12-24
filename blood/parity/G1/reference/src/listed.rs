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
        let modes = [scene_style::Mode::Dark, scene_style::Mode::Light];
        let shown = modes.map(|mode| format!("{:?}", app_state::look::shown_mode(settings, mode)));
        let image = "0123456789abcdef0123456789abcdef.png";
        let rest = [settings.uses_image(image).to_string(), settings.without_backdrop(image).backdrops.len().to_string(), settings.map.choices.overrides().to_string(), crate::tell::j(&settings.appearance.saturation()), shown.join(" "), crate::tell::j(&app_state::look::dim_share(at as u8))];
        sheet.tell(&format!("listed {at} rest"), &rest.join(" "));
        for mode in modes {
            let told = |theme: &scene_style::Theme| scene_style::ColourRole::ALL.iter().map(|role| app_state::look::colour_text(theme.colour().get(*role))).collect::<Vec<_>>().join(" ");
            sheet.tell(&format!("listed {at} drawn {mode:?}"), &app_state::look::resolve(settings, mode).map_or_else(|why| why, |theme| told(&theme)));
        }
        for setting in listed(settings) {
            sheet.tell(&format!("listed {at} {}", setting.name), &setting.json().to_string());
        }
    }
}
