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

#[cfg(test)]
mod tests {
    use super::*;

    fn held() -> Held {
        Held {
            recording: Some(PathBuf::from("C:/captures/Spain.battleplan")),
            branch: Some(3),
            hour: Some(512_345),
            playing: true,
            location: Some(Location::Analytics),
            scroll: 240.0,
            menu: Some((PlacementId(7), Popover::Settings)),
            camera: Some(Place { x: 1.5, z: -2.0, height: 40.0 }),
        }
    }

    #[test]
    fn a_held_session_reads_back_as_written_and_launches_where_it_was() {
        let folder = std::env::temp_dir().join(format!("battleplan-dev-session-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("session.json");
        assert_eq!(read(&path), Ok(None), "no file yet is a fresh start");
        write(&path, &held()).unwrap();
        assert_eq!(read(&path), Ok(Some(held())));
        let launch = held().launch().unwrap();
        assert_eq!((launch.recording, launch.branch, launch.hour, launch.camera), (PathBuf::from("C:/captures/Spain.battleplan"), Some(3), Some(512_345), held().camera));
        assert_eq!(Held::default().launch(), None, "no recording, nothing to open");
        std::fs::write(&path, "{").unwrap();
        assert!(read(&path).is_err_and(|why| why.contains("session.json")));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn restoring_waits_for_the_recording_then_plays_opens_the_menu_and_scrolls_until_each_holds() {
        let mut restoring = Restoring::new(held());
        let widgets = [PlacementId(7)];
        let mut seen = Seen { now: 10.0, open: false, location: Location::Analytics, playing: false, scroll: 0.0, laid: true, widgets: &widgets, ready: &[], menu: None };
        assert_eq!(restoring.step(&seen), Progress::Waiting);
        seen.open = true;
        assert_eq!(restoring.step(&seen), Progress::Doing(vec![Step::Play]), "the menu waits for its widget to read its data, and the scroll for the menu, which a scroll could hide");
        seen.ready = &widgets;
        assert_eq!(restoring.step(&seen), Progress::Doing(vec![Step::Play, Step::Open(PlacementId(7), Popover::Settings)]));
        seen.menu = Some((PlacementId(7), Popover::Settings));
        assert_eq!(restoring.step(&seen), Progress::Doing(vec![Step::Play, Step::ScrollTo(240.0)]));
        seen.playing = true;
        seen.scroll = 240.8;
        assert_eq!(restoring.step(&seen), Progress::Done, "a scroll lands on whole device pixels");
    }

    #[test]
    fn a_menu_whose_widget_never_reads_opens_after_a_wait_and_the_scroll_follows() {
        let mut restoring = Restoring::new(Held { playing: false, ..held() });
        let widgets = [PlacementId(7)];
        let seen = |now| Seen { now, open: true, location: Location::Analytics, playing: false, scroll: 0.0, laid: true, widgets: &widgets, ready: &[], menu: None };
        assert_eq!(restoring.step(&seen(0.0)), Progress::Doing(vec![]));
        assert_eq!(restoring.step(&seen(MENU_WAIT_SECONDS)), Progress::Doing(vec![Step::Open(PlacementId(7), Popover::Settings), Step::ScrollTo(240.0)]));
    }

    #[test]
    fn restoring_gives_up_naming_what_never_held() {
        let mut restoring = Restoring::new(Held { playing: false, menu: None, ..held() });
        let seen = |now| Seen { now, open: true, location: Location::Analytics, playing: false, scroll: 100.0, laid: true, widgets: &[], ready: &[], menu: None };
        assert_eq!(restoring.step(&seen(0.0)), Progress::Doing(vec![Step::ScrollTo(240.0)]));
        assert_eq!(restoring.step(&seen(GIVE_UP_SECONDS + 1.0)), Progress::GaveUp(vec!["scroll"]), "a page shorter than the old scroll cannot reach it");
        let mut on_map = Restoring::new(Held { location: Some(Location::Map), playing: false, ..held() });
        assert_eq!(on_map.step(&Seen { location: Location::Map, ..seen(0.0) }), Progress::Done, "scroll and menu belong to the dashboard");
    }
}
