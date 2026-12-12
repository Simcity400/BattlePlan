
use serde::{Deserialize, Serialize};
use std::{io, path::Path, time::UNIX_EPOCH};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ObservedCountry {
    pub slot: u32,
    pub tag: String,
    #[serde(default)]
    pub sequence: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FlyAircraftStatus {
    pub aircraft: Option<String>,
    pub state: FlyAircraftState,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum FlyAircraftState {
    Loading,
    Ready,
    Refused {
        reason: String,
    },
}

pub const MAP_UI_SCALE_RANGE: std::ops::RangeInclusive<f32> = 0.5..=3.0;

pub const MAP_FRAME_LIMIT_RANGE: std::ops::RangeInclusive<f64> = 1.0..=1000.0;

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum CameraMode {
    #[default]
    Map,
    Fly,
    Walk,
}

impl CameraMode {
    pub fn next(self) -> Self {
        match self {
            Self::Map => Self::Fly,
            Self::Fly => Self::Walk,
            Self::Walk => Self::Map,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MapOptions {
    pub country: Option<String>,
    #[serde(default)]
    pub country_slot: Option<u32>,
    #[serde(default)]
    pub country_pinned: bool,
    pub fog: bool,
    #[serde(default)]
    pub map_mode: Option<String>,
    #[serde(default)]
    pub map_mode_slots: Vec<String>,
    #[serde(default)]
    pub picker_hidden: bool,
    #[serde(default)]
    pub observed: Option<u64>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MapModeChoice {
    pub token: String,
    pub label: String,
    pub unavailable: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MapToggle {
    pub setting: MapSetting,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "camelCase")]
pub enum MapSetting {
    DayNight,
    AlliedPlans,
    Fog,
}

pub use crate::map_display::{
    AirMission, CampaignMapSettings, MapAudio, MapAudioOverrides, MapGraphics,
    MapGraphicsOverrides, MapTextKind, PlanKind, ResolvedMapSettings,
};

impl Default for MapOptions {
    fn default() -> Self {
        Self {
            country: None,
            country_slot: None,
            country_pinned: false,
            fog: crate::map_display::option_defaults::FOG,
            map_mode: None,
            map_mode_slots: Vec::new(),
            picker_hidden: false,
            observed: None,
        }
    }
}

pub fn replay_revision(path: impl AsRef<Path>) -> io::Result<String> {
    let metadata = path.as_ref().metadata()?;
    if !metadata.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Recording is not a file",
        ));
    }
    let modified = metadata.modified()?;
    let stamp = match modified.duration_since(UNIX_EPOCH) {
        Ok(duration) => format!("{}:{}", duration.as_secs(), duration.subsec_nanos()),
        Err(error) => {
            let duration = error.duration();
            format!("-{}:{}", duration.as_secs(), duration.subsec_nanos())
        }
    };
    Ok(format!("{}:{stamp}", metadata.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visual_mod_selections_refuse_only_empty_and_repeated_ids() {
        let choice = |id: &str| content_reader_layers::content::visual::Choice {
            id: id.into(),
            name: "Art".into(),
        };
        let many = (0..5_000).map(|index| choice(&format!("workshop/{index}")));
        for selected in [
            vec![choice("workshop/1")],
            vec![choice("mod/ugc_1.mod"), choice("workshop/1")],
            many.collect(),
        ] {
            let valid = super::CampaignMapSettings {
                visual_mods: Some(selected),
                ..Default::default()
            };
            assert!(valid.validate().is_ok());
        }
        for selected in [
            vec![choice("")],
            vec![choice("workshop/1"), choice("workshop/1")],
        ] {
            assert!(
                super::CampaignMapSettings {
                    visual_mods: Some(selected),
                    ..Default::default()
                }
                .validate()
                .is_err()
            );
        }
    }

    #[test]
    fn camera_modes_cycle() {
        let mut mode = CameraMode::default();
        let cycle: Vec<_> = (0..3)
            .map(|_| {
                mode = mode.next();
                mode
            })
            .collect();
        assert_eq!(cycle, [CameraMode::Fly, CameraMode::Walk, CameraMode::Map]);
    }
}
