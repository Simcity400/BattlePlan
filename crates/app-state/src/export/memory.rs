use playback_clock::Extent;
use serde::{Deserialize, Deserializer, Serialize};

use super::board::Board;
use super::{CameraMode, CameraSpec, ExportConfig, Job, Output, Target, default_loop_speed, default_speed};
use crate::machine::Refusal;
use crate::session::RecordingId;

pub const NAME_A_PRESET: &str = "Give the preset a name.";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Look {
    pub config: ExportConfig,
    pub board: Board,
    pub camera: CameraSpec,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Heard {
    recording: RecordingId,
    branch: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Kept {
    target: Target,
    heard: Heard,
    look: Look,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    pub name: String,
    pub look: Look,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Exports {
    last: Vec<Kept>,
    pub presets: Vec<Preset>,
}

pub fn lenient<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Exports, D::Error> {
    let held = serde_json::Value::deserialize(deserializer)?;
    Ok(Exports { last: readable(&held["last"]), presets: readable(&held["presets"]) })
}

fn readable<T: serde::de::DeserializeOwned>(entries: &serde_json::Value) -> Vec<T> {
    entries.as_array().into_iter().flatten().filter_map(|entry| T::deserialize(entry).ok()).collect()
}

fn within(config: ExportConfig, look: ExportConfig, extent: Extent, same: bool) -> ExportConfig {
    let mut next = ExportConfig { from: config.from, to: config.to, at: config.at, crop: config.crop, ..look };
    if same && look.from < look.to && look.from >= extent.first && look.to <= extent.last {
        (next.from, next.to) = (look.from, look.to);
    }
    if !next.speed_kept {
        next.hours_per_second = if matches!(next.output, Output::Loop(_)) { default_loop_speed(next.from, next.to) } else { default_speed(next.from, next.to) };
    }
    if next.check(extent).is_ok() { next } else { config }
}

impl Look {
    fn dressed(&self, job: &Job, same: bool) -> Job {
        let mut next = job.clone();
        next.config = within(job.config, self.config, job.extent, same);
        let chosen = self.board.shown.is_some() || self.board.map == job.framed.board.map;
        if chosen {
            next.framed.board = Box::new(self.board.over(&job.framed.board));
        }
        let opened = &job.framed.camera;
        let mut camera = CameraSpec { country: opened.country.clone(), country_slot: opened.country_slot, unit: None, ..self.camera.clone() };
        if same {
            camera = self.camera.clone();
        } else {
            camera.framings.clear();
            if camera.mode == CameraMode::Scripted {
                camera.mode = CameraMode::Fixed;
            }
        }
        next.framed.camera = Box::new(camera);
        next
    }
}

impl Exports {
    pub fn is_empty(&self) -> bool {
        self.last.is_empty() && self.presets.is_empty()
    }

    pub fn reopened(&self, job: &Job) -> Option<Job> {
        let kept = self.last.iter().find(|kept| kept.target == job.target)?;
        let same = kept.heard == Heard { recording: job.recording.clone(), branch: job.branch };
        Some(kept.look.dressed(job, same))
    }

    #[must_use]
    pub fn remembering(&self, job: &Job) -> Self {
        if job.framed.drill.is_some() {
            return self.clone();
        }
        let look = Look { config: job.config, board: job.framed.board.kept(job.size()), camera: (*job.framed.camera).clone() };
        let kept = Kept { target: job.target.clone(), heard: Heard { recording: job.recording.clone(), branch: job.branch }, look };
        let mut next = self.clone();
        next.last.retain(|held| held.target != kept.target);
        next.last.push(kept);
        next
    }

    pub fn named(&self, job: &Job, name: &str) -> Result<Self, Refusal> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Refusal::new(NAME_A_PRESET));
        }
        let look = Look { config: job.config, board: job.framed.board.kept(job.size()), camera: CameraSpec { framings: Vec::new(), ..(*job.framed.camera).clone() } };
        let preset = Preset { name: name.to_owned(), look };
        let mut next = self.clone();
        match next.presets.iter_mut().find(|held| held.name == preset.name) {
            Some(held) => *held = preset,
            None => next.presets.push(preset),
        }
        Ok(next)
    }

    #[must_use]
    pub fn forgetting(&self, name: &str) -> Self {
        Exports { presets: self.presets.iter().filter(|held| held.name != name).cloned().collect(), ..self.clone() }
    }

    pub fn wearing(&self, job: &Job, name: &str) -> Option<Job> {
        self.presets.iter().find(|held| held.name == name).map(|held| held.look.dressed(job, false))
    }
}
