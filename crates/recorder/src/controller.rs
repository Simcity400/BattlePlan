use crate::{
    recording::{self, COLLECTOR_LOADED, CaptureOptions, GAME_CLAIMED},
    windows::{Process, ProcessMemory},
};
use replay_data::scope::CaptureMode;
use replay_recording::identity::IdentityCodec;
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub use recorder_platform::games::{
    Discovery, GameProcess, ProcessState, SeveralGames, choose_game,
};

pub use crate::recording::{
    CaptureOutcome, Control, NotContinued, Omission, Refusal, SetAside, Stage, Stop, Undiscarded,
    UnloadObservation, Waiting, WaitingCampaign, WaitingLock, WaitingName, WaitingNames,
    end_abandoned_sessions, lock_waiting, session_folders, waiting_campaigns, waiting_folder,
};

pub struct Recording<'a> {
    pub output: &'a Path,
    pub target: &'a Path,
    pub user: &'a Path,
    pub admit: &'a dyn Fn(&str, bool) -> Result<(), Refusal>,
    pub first_asked_for: bool,
    pub loaded: &'a dyn Fn() -> Option<(String, i64)>,
    pub opening: Option<(&'a str, i64)>,
    pub auto_save: &'a dyn Fn() -> bool,
    pub names_wanted: &'a dyn Fn() -> bool,
}

pub struct OpenedGame(Process);

pub fn open_game(game: &GameProcess) -> Result<Option<OpenedGame>, String> {
    Ok(Process::open_selected(game, true)?.map(OpenedGame))
}

pub fn record(
    game: OpenedGame,
    recording: &Recording<'_>,
    control: &Control,
    stage: &dyn Fn(Stage<'_>),
) -> Result<CaptureOutcome, String> {
    let options = CaptureOptions {
        output: recording.output,
        cache: &crate::directories::cache_directory(),
        content_cache: &crate::directories::content_cache_directory(),
        target: recording.target,
        user: recording.user,
        game_score: true,
        operation_outcomes: true,
        politics_capture: true,
        capture_mode: CaptureMode::Full,
        nothing_recorded_is_ok: true,
        live_status: true,
        admit: Some(recording.admit),
        first_asked_for: recording.first_asked_for,
        loaded: Some(recording.loaded),
        opening: recording.opening,
        auto_save: Some(recording.auto_save),
        names_wanted: Some(recording.names_wanted),
        alloc_fault: None,
    };
    recording::capture(game.0, &options, control, stage)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadedCampaign {
    pub campaign: String,
    pub hour: i32,
    pub load: i64,
}

pub struct Probe {
    process: Process,
    base: usize,
}

impl Probe {
    pub fn open(game: &GameProcess) -> Result<Self, String> {
        Self::read(
            Process::open_selected(game, false)?
                .ok_or("the selected game exited; its PID names another process")?,
        )
    }

    pub(crate) fn open_pid(pid: u32) -> Result<Self, String> {
        Self::read(Process::open(pid, false)?)
    }

    fn read(process: Process) -> Result<Self, String> {
        let base = process.image_base()?;
        crate::game_sites::locate(&process.path, base)?
            .layouts()
            .map_err(|withheld| format!("{PROBE_WITHHELD}: {withheld}"))?;
        engine_native::cgame_state::clock_sites(base)
            .map_err(|withheld| format!("{PROBE_WITHHELD}: {withheld}"))?;
        Ok(Self { process, base })
    }

    pub fn start_time(&self) -> u64 {
        self.process.start_time
    }

    pub fn game_dir(&self) -> Option<PathBuf> {
        self.process.path.parent().map(Path::to_path_buf)
    }

    pub(crate) fn presentation_sites(&self) -> Result<(), &'static str> {
        engine_native_air::command_inputs::idler_sites(self.base)
    }

    pub(crate) fn clock(&self, presentation: bool) -> Option<crate::clock::Sample> {
        if self.process.handle.signaled().unwrap_or(true) {
            return None;
        }
        crate::clock::sample(
            &ProcessMemory(&self.process.handle),
            self.base,
            presentation,
        )
    }

    pub fn state_transfer_done(&self) -> Result<bool, &'static str> {
        engine_native::cgame_state::state_transfer_done(&ProcessMemory(&self.process.handle), self.base)
    }

    pub fn loaded(&self) -> Option<LoadedCampaign> {
        if self.process.handle.signaled().unwrap_or(true) {
            return None;
        }
        let memory = ProcessMemory(&self.process.handle);
        let read = || {
            engine_allocation::advisory(|| {
                engine_native::cgame_state::read_clock(&memory, self.base)
            })
        };
        let first = read()?;
        let second = read()?;
        if first.play_session_started_at != second.play_session_started_at {
            return None;
        }
        agreed_campaign(first.campaign_id.as_bytes(), second.campaign_id.as_bytes()).map(
            |campaign| LoadedCampaign {
                campaign,
                hour: second.hour,
                load: second.play_session_started_at,
            },
        )
    }

    pub fn at_the_main_menu(&self) -> bool {
        matches!(engine_native_air::command_inputs::in_game_idler(&ProcessMemory(&self.process.handle), self.base), Ok(None))
    }

    pub fn country(&self) -> Result<Option<LocalCountry>, &'static str> {
        if self.process.handle.signaled().unwrap_or(true) {
            return Ok(None);
        }
        let memory = ProcessMemory(&self.process.handle);
        let state = engine_allocation::advisory(|| {
            engine_native::cgame_state::read_clock(&memory, self.base)
        })
        .ok_or("the game's clock is unreadable")?
        .game_state;
        let state = usize::try_from(state).map_err(|_| "the game state address is out of range")?;
        engine_allocation::advisory(|| engine_native::ccountry::local_country(&memory, self.base, state))
    }
}

pub use engine_native::ccountry::LocalCountry;

pub fn session_identity(session: &Path) -> Result<replay_recording::identity::Identity, String> {
    let config: serde_json::Value = serde_json::from_slice(
        &std::fs::read(session.join("bin/collector.json")).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let bytes: Vec<u8> =
        serde_json::from_value(config["session_start"].clone()).map_err(|e| e.to_string())?;
    let mut decoder = replay_data::codec::Decoder::new(&bytes);
    let start =
        replay_recording::identity::SessionStart::decode(&mut decoder).map_err(|e| e.to_string())?;
    decoder.finish().map_err(|e| e.to_string())?;
    Ok(start.identity)
}

pub fn first_loaded_campaign(session: &Path) -> Option<String> {
    crate::replay_io::first_loaded_campaign(session)
}

pub fn unsaved_bytes(session: &Path, target: &Path, campaign: &str) -> Option<u64> {
    crate::replay_io::unsaved_bytes(session, target, campaign)
}

fn agreed_campaign(first: &[u8], second: &[u8]) -> Option<String> {
    (first == second && replay_data::witness::is_campaign_uuid(first))
        .then(|| String::from_utf8(first.to_vec()).ok())
        .flatten()
}

pub fn game_processes() -> Result<Vec<GameProcess>, String> {
    crate::windows::game_processes()
}

pub fn default_capture_directory() -> PathBuf {
    crate::directories::default_capture_directory()
}

pub fn resolve_user_directory() -> Result<PathBuf, String> {
    crate::directories::resolve_user_directory()
}

const PROBE_WITHHELD: &str = "the loaded campaign is withheld";

pub fn probe_withheld(error: &str) -> bool {
    error.starts_with(PROBE_WITHHELD)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    UnknownBuild,
    AnotherRecorder,
    Unfinished,
    UserFolder,
    Stopped,
    NotStarted,
}

pub fn game_left(error: &str) -> bool {
    [crate::recording::LEFT_WHILE_CHECKING, crate::recording::LEFT_BEFORE_A_CAMPAIGN].contains(&error)
}

pub fn tries_again(error: &str, started: bool) -> bool {
    !started && matches!(trouble(error, started), Trouble::NotStarted | Trouble::AnotherRecorder)
}

pub struct Backoff {
    longest: Duration,
    wait: Duration,
    at: Option<Instant>,
}

impl Backoff {
    const FIRST: Duration = Duration::from_secs(5);

    pub const fn up_to(longest: Duration) -> Self {
        Self {
            longest,
            wait: Duration::ZERO,
            at: None,
        }
    }

    pub const fn attaching() -> Self {
        Self::up_to(Duration::from_secs(30))
    }

    pub fn due(&self) -> bool {
        self.at.is_some_and(|at| Instant::now() >= at)
    }

    pub fn waiting(&self) -> bool {
        self.at.is_some()
    }

    pub fn again(&mut self) -> Duration {
        self.wait = (self.wait * 2).clamp(Self::FIRST, self.longest);
        self.at = Some(Instant::now() + self.wait);
        self.wait
    }

    pub fn rest(&mut self) {
        *self = Self::up_to(self.longest);
    }
}

pub fn trouble(error: &str, started: bool) -> Trouble {
    if error.contains("withheld: the game build is unrecognised") {
        Trouble::UnknownBuild
    } else if error == COLLECTOR_LOADED || error == GAME_CLAIMED {
        Trouble::AnotherRecorder
    } else if error.starts_with("recording completion is partial")
        || started && error.contains("spool retained")
    {
        Trouble::Unfinished
    } else if error.contains("Paradox user folder") || error.contains("Paradox user directory") {
        Trouble::UserFolder
    } else if started {
        Trouble::Stopped
    } else {
        Trouble::NotStarted
    }
}
