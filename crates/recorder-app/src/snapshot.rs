use crate::{
    fault::{Notice, Tone},
    flags::{FlagImage, flag_keys},
    words,
};
use serde_json::Value;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    NoGame,
    NotRecording,
    WaitingForCampaign,
    Connecting,
    Recording,
    Saving,
    Saved,
    Discarded,
    Unsaved,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OmissionReason {
    Off,
    Elsewhere,
    Settings,
    NotAdmitted,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OmittedLoads {
    pub loads: usize,
    pub hours: u64,
    pub reason: Option<OmissionReason>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub phase: Phase,
    pub game_running: bool,
    pub campaign: Option<String>,
    pub recording: Option<String>,
    pub name: Option<String>,
    pub continued: bool,
    pub hour: Option<i32>,
    pub first_hour: Option<i32>,
    pub saved_bytes: Option<u64>,
    pub spool_bytes: Option<u64>,
    pub size_bytes: Option<u64>,
    pub started_at: Option<u64>,
    pub stopping: bool,
    pub problem: Option<Notice>,
    pub trying: bool,
    pub automatic: bool,
    pub session: Option<String>,
    pub flag: Option<FlagImage>,
    pub omitted: Option<OmittedLoads>,
    pub build_warning: Option<String>,
    pub behind: Option<u64>,
    pub session_key: Option<u64>,
    pub prompt: Option<crate::panel::Prompt>,
    pub waiting: usize,
    pub waiting_name: Option<String>,
    pub folders_unread: Option<String>,
    pub revision: u64,
}

#[derive(Debug, Default, PartialEq)]
pub struct Live {
    pub campaign: Option<String>,
    pub first_hour: Option<i32>,
    pub hour: Option<i32>,
    pub hours: Option<u64>,
    pub spool_bytes: Option<u64>,
    pub problem: Option<Notice>,
    pub flag_keys: Option<Vec<String>>,
    pub build_warning: Option<String>,
    pub behind: Option<u64>,
}

fn behind(status: &Value) -> Option<u64> {
    let frames = &status["acquisition_work"]["frames"];
    let in_flight = frames["in_flight"].as_u64()?;
    (in_flight > frames["steady"].as_u64()?).then_some(in_flight)
}

pub(crate) fn read_live(status: &Value) -> Live {
    let hours = status["hours"].as_u64();
    let campaign = status["campaign"]
        .as_str()
        .filter(|id| replay_data::witness::is_campaign_uuid(id.as_bytes()))
        .map(str::to_owned);
    let hour_at = |field: &str| {
        let hour = status[field].as_i64().filter(|_| hours.is_some_and(|hours| hours > 0))?;
        i32::try_from(hour).ok()
    };
    let (first_hour, hour) = (hour_at("first_hour"), hour_at("last_hour"));
    let detail = ["error", "last_error", "warning"]
        .into_iter()
        .find_map(|key| status[key].as_str().filter(|text| !text.trim().is_empty()))
        .unwrap_or_default()
        .to_owned();
    let dropped = status["dropped_frames"].as_u64().unwrap_or(0);
    let stalled = status["dropped_spool_stalled"].as_u64().unwrap_or(0);
    let problem = if status["capture_failed"] == true {
        Some(words::stopped_early(&detail))
    } else if dropped > 0 {
        Some(words::dropped_hours(dropped, stalled, &detail))
    } else {
        None
    };
    Live {
        campaign,
        first_hour,
        hour,
        hours,
        spool_bytes: status["spool_bytes"].as_u64(),
        problem,
        flag_keys: flag_keys(&status["player"]),
        build_warning: status["build"]["warning"].as_str().map(str::to_owned),
        behind: behind(status),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Light {
    Idle,
    Recording,
    Saving,
    Attention,
    RecordingAttention,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Top {
    Error(Notice),
    Question(crate::panel::Prompt),
    Waiting,
    Behind(u64),
    UnknownBuild,
    Warning(Notice),
    Phase(Phase),
}

impl Snapshot {
    pub fn live(&self) -> bool {
        self.phase == Phase::Recording && !self.stopping
    }

    pub fn top(&self) -> Top {
        if let Some(problem) = self.problem.as_ref().filter(|problem| problem.failure()) {
            return Top::Error(problem.clone());
        }
        if let Some(prompt) = self.prompt {
            return Top::Question(prompt);
        }
        if self.waiting > 0 {
            return Top::Waiting;
        }
        if let Some(behind) = self.behind.filter(|_| self.live()) {
            return Top::Behind(behind);
        }
        if self.build_warning.is_some() {
            return Top::UnknownBuild;
        }
        if let Some(problem) = self.problem.as_ref().filter(|problem| problem.tone == Tone::Warning) {
            return Top::Warning(problem.clone());
        }
        Top::Phase(self.phase)
    }

    pub fn light(&self) -> Light {
        match self.top() {
            Top::Error(_) => Light::Error,
            Top::Question(_) | Top::Waiting | Top::Warning(_) => Light::Attention,
            Top::Behind(_) => Light::RecordingAttention,
            Top::UnknownBuild if self.live() => Light::RecordingAttention,
            Top::UnknownBuild => Light::Attention,
            Top::Phase(Phase::Recording) => Light::Recording,
            Top::Phase(Phase::Saving) => Light::Saving,
            Top::Phase(_) => Light::Idle,
        }
    }
}
