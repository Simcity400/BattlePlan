use std::path::{Path, PathBuf};
use std::time::Instant;

use app_state::app::{Launch, Location};
use app_state::frame::Popover;
use app_state::layout::PlacementId;
use app_state::map::Place;
use serde::{Deserialize, Serialize};

pub const NOTICE: &str = "dev session";
const GIVE_UP_SECONDS: f64 = 30.0;
const MENU_WAIT_SECONDS: f64 = 5.0;
const PLAYING_WRITE_SECONDS: f64 = 1.0;
const SCROLL_NEAR: f32 = 1.0;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Held {
    pub recording: Option<PathBuf>,
    pub branch: Option<u64>,
    pub hour: Option<i32>,
    pub playing: bool,
    pub location: Option<Location>,
    pub scroll: f32,
    pub menu: Option<(PlacementId, Popover)>,
    pub camera: Option<Place>,
}

impl Held {
    pub fn launch(&self) -> Option<Launch> {
        Some(Launch { recording: self.recording.clone()?, joins: Default::default(), branch: self.branch, hour: self.hour, camera: self.camera })
    }
}

pub fn read(path: &Path) -> Result<Option<Held>, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).map(Some).map_err(|error| format!("{}: {error}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

pub fn write(path: &Path, held: &Held) -> Result<(), String> {
    let text = serde_json::to_string_pretty(held).map_err(|error| error.to_string())?;
    let part = path.with_extension("part");
    std::fs::write(&part, text).and_then(|()| std::fs::rename(&part, path)).map_err(|error| format!("{}: {error}", path.display()))
}

pub struct Seen<'a> {
    pub now: f64,
    pub open: bool,
    pub location: Location,
    pub playing: bool,
    pub scroll: f32,
    pub laid: bool,
    pub widgets: &'a [PlacementId],
    pub ready: &'a [PlacementId],
    pub menu: Option<(PlacementId, Popover)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Play,
    ScrollTo(f32),
    Open(PlacementId, Popover),
}

#[derive(Debug)]
pub struct Restoring {
    wanted: Held,
    opened: Option<f64>,
}

#[derive(Debug, PartialEq)]
pub enum Progress {
    Waiting,
    Doing(Vec<Step>),
    Done,
    GaveUp(Vec<&'static str>),
}

impl Restoring {
    pub fn new(wanted: Held) -> Self {
        Self { wanted, opened: None }
    }

    pub fn step(&mut self, seen: &Seen<'_>) -> Progress {
        if !seen.open {
            return Progress::Waiting;
        }
        let waited = seen.now - *self.opened.get_or_insert(seen.now);
        let mut steps = Vec::new();
        let mut left = Vec::new();
        if self.wanted.playing && !seen.playing {
            steps.push(Step::Play);
            left.push("playing");
        }
        let dashboard = self.wanted.location == Some(Location::Analytics) && seen.location == Location::Analytics;
        let menu = self.wanted.menu.filter(|wanted| dashboard && seen.menu != Some(*wanted));
        if let Some((placement, popover)) = menu {
            if seen.ready.contains(&placement) || (seen.widgets.contains(&placement) && waited >= MENU_WAIT_SECONDS) {
                steps.push(Step::Open(placement, popover));
            }
            left.push("widget menu");
        }
        if dashboard && (seen.scroll - self.wanted.scroll).abs() > SCROLL_NEAR {
            if seen.laid && (menu.is_none() || waited >= MENU_WAIT_SECONDS) {
                steps.push(Step::ScrollTo(self.wanted.scroll));
            }
            left.push("scroll");
        }
        match (left.is_empty(), waited > GIVE_UP_SECONDS) {
            (true, _) => Progress::Done,
            (false, true) => Progress::GaveUp(left),
            (false, false) => Progress::Doing(steps),
        }
    }
}

pub struct DevSession {
    path: PathBuf,
    pub restoring: Option<Restoring>,
    written: Option<Held>,
    written_at: f64,
    started: Instant,
    shown: bool,
}

impl DevSession {
    pub fn new(path: PathBuf, restoring: Option<Restoring>) -> Self {
        Self { path, restoring, written: None, written_at: f64::NEG_INFINITY, started: Instant::now(), shown: false }
    }

    pub fn shown(&mut self) {
        if !std::mem::replace(&mut self.shown, true) {
            eprintln!("battleplan: {NOTICE}: window shown {} ms after start", self.started.elapsed().as_millis());
        }
    }

    pub fn restored(&mut self, held: &Held, gave_up: &[&str]) {
        self.restoring = None;
        let place = format!("{:?} at hour {}", held.location.unwrap_or(Location::Map), held.hour.map_or_else(|| "none".to_owned(), |hour| hour.to_string()));
        let missed = if gave_up.is_empty() { String::new() } else { format!(", without {}", gave_up.join(", ")) };
        eprintln!("battleplan: {NOTICE}: restored {place}{missed} {} ms after start", self.started.elapsed().as_millis());
    }

    pub fn keep(&mut self, held: Held, now: f64) {
        if self.restoring.is_some() || self.written.as_ref() == Some(&held) || (held.playing && now - self.written_at < PLAYING_WRITE_SECONDS) {
            return;
        }
        if let Err(why) = write(&self.path, &held) {
            eprintln!("battleplan: {NOTICE}: not saved: {why}");
        }
        self.written = Some(held);
        self.written_at = now;
    }
}
