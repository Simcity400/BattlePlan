use std::time::Duration;

pub const WIDTH: f64 = 360.0;

pub fn width(type_factor: f32) -> f64 {
    WIDTH * f64::from(type_factor.max(1.0))
}
pub(crate) const OPENING_HEIGHT: f64 = 120.0;
const MARGIN: f64 = 12.0;
const REOPEN_GUARD: Duration = Duration::from_millis(400);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prompt {
    pub id: u64,
    pub quitting: bool,
    pub discarding: bool,
    pub session_key: u64,
}

#[derive(Default)]
pub(crate) struct Prompts {
    asked: Vec<Prompt>,
    next: u64,
}

impl Prompts {
    pub fn ask(&mut self, session_key: u64, quitting: bool) -> Prompt {
        let prompt = Prompt { id: self.next, quitting, discarding: !quitting, session_key };
        self.next += 1;
        self.asked.push(prompt);
        prompt
    }

    pub fn pending(&self, session_key: Option<u64>) -> Option<Prompt> {
        self.asked.iter().copied().filter(|prompt| Some(prompt.session_key) == session_key).reduce(|mut joined, prompt| {
            joined.quitting |= prompt.quitting;
            joined.discarding |= prompt.discarding;
            joined.id = joined.id.max(prompt.id);
            joined
        })
    }

    pub fn retire(&mut self, through: u64) {
        self.asked.retain(|prompt| prompt.id > through);
    }

    pub fn clear(&mut self) {
        self.asked.clear();
    }

    pub fn issued(&self) -> u64 {
        self.next
    }

    pub fn follow(&mut self, session_key: u64) -> Option<u64> {
        let quitting = self.asked.iter().any(|prompt| prompt.quitting);
        self.asked.clear();
        quitting.then(|| self.ask(session_key, true).id)
    }
}

#[derive(Default)]
pub struct State {
    pub instance: u64,
    pub anchor: Option<Area>,
    pub closed_at: Option<Duration>,
    pub compact: bool,
    pub moved: Option<(i32, i32)>,
    pub placed: Option<(i32, i32)>,
    pub dialog: bool,
    pub focused: bool,
    pub shown: bool,
    pub dismissed: bool,
    pub requests: usize,
    pub closing: bool,
}

impl State {
    pub fn opened(&mut self, anchor: Option<Area>, compact: bool) -> u64 {
        *self = Self { anchor, compact, moved: self.moved, instance: self.instance + 1, requests: self.requests, ..Self::default() };
        self.instance
    }

    pub fn closed_recently(&self, now: Duration) -> bool {
        self.closed_at.is_some_and(|closed| now.saturating_sub(closed) < REOPEN_GUARD)
    }

    pub fn dismissing(&mut self) -> bool {
        self.closing |= self.requests > 0;
        self.closing
    }

    pub fn answered(&mut self) -> bool {
        self.requests = self.requests.saturating_sub(1);
        self.requests == 0 && std::mem::take(&mut self.closing)
    }

    pub fn focus_lost(&mut self) -> bool {
        let close = closes_on_focus_loss(self.shown, self.focused, self.dialog);
        self.focused = false;
        self.dismissed |= close;
        close
    }

    pub fn moved_to(&mut self, at: (i32, i32)) {
        if self.shown && !self.compact && self.placed != Some(at) {
            self.moved = Some(at);
        }
    }

    pub fn retire(&mut self, now: Duration) -> bool {
        self.closed_at = Some(now);
        self.focused = false;
        self.shown = false;
        self.closing = false;
        std::mem::take(&mut self.dismissed)
    }

    pub fn at(&self) -> Option<(i32, i32)> {
        self.moved.filter(|_| !self.compact)
    }
}

pub const STARTUP: &str = "--startup";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Launch {
    Shown,
    Quiet,
}

pub fn launch(first: Option<&std::ffi::OsStr>) -> Launch {
    match first {
        Some(arg) if arg == STARTUP || arg == replay_settings::recorder_settings::STARTED_WITH_REPLAY => Launch::Quiet,
        _ => Launch::Shown,
    }
}

#[derive(Debug, Default)]
pub struct Alerts {
    raised: Option<AlertKey>,
    held: bool,
    saved: Option<String>,
    untouched: Option<AlertKey>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AlertKey {
    title: String,
    scope: Option<String>,
}

fn alert_key(snapshot: &crate::snapshot::Snapshot) -> Option<AlertKey> {
    let problem = snapshot.problem.as_ref()?;
    let told = [crate::fault::Problem::HoursNotRecorded, crate::fault::Problem::NotConnected, crate::fault::Problem::NewFile]
        .into_iter()
        .any(|told| problem.is(told));
    if problem.tone != crate::fault::Tone::Error && !told {
        return None;
    }
    let folder = || snapshot.recording.as_deref().and_then(|path| std::path::Path::new(path).parent()).map(|folder| folder.display().to_string());
    Some(AlertKey { title: problem.title.clone(), scope: snapshot.campaign.clone().or_else(folder) })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Alert {
    Panel,
    Notification(crate::fault::Notice),
}

impl Alerts {
    fn current_save(snapshot: &crate::snapshot::Snapshot, path: &str) -> bool {
        snapshot.phase == crate::snapshot::Phase::Saved && snapshot.problem.is_none() && snapshot.recording.as_deref() == Some(path)
    }

    pub fn saved(&mut self, snapshot: &crate::snapshot::Snapshot, path: String, exclusive_fullscreen: bool) -> bool {
        if !Self::current_save(snapshot, &path) {
            return false;
        }
        self.saved = exclusive_fullscreen.then_some(path);
        !exclusive_fullscreen
    }

    pub fn raise(&mut self, snapshot: &crate::snapshot::Snapshot, exclusive_fullscreen: bool) -> Option<Alert> {
        self.saved.take_if(|path| !Self::current_save(snapshot, path));
        let Some(problem) = snapshot.problem.as_ref() else {
            self.raised = None;
            self.held = false;
            return None;
        };
        let alert = alert_key(snapshot)?;
        if self.raised.as_ref() == Some(&alert) {
            return None;
        }
        self.raised = Some(alert);
        self.held = exclusive_fullscreen;
        Some(if exclusive_fullscreen { Alert::Notification(problem.clone()) } else { Alert::Panel })
    }

    pub fn opened_by_alert(&mut self) {
        self.untouched = self.raised.clone();
    }

    pub fn touched(&mut self) {
        self.saved = None;
        self.untouched = None;
    }

    pub fn resolved(&mut self, snapshot: &crate::snapshot::Snapshot) -> bool {
        if self.untouched.is_none() || alert_key(snapshot).is_some() {
            return false;
        }
        self.untouched = None;
        true
    }

    pub fn waiting(&self) -> bool {
        self.held || self.saved.is_some()
    }

    pub fn released(&mut self, exclusive_fullscreen: bool) -> bool {
        if exclusive_fullscreen || !self.waiting() {
            return false;
        }
        self.saved = None;
        self.held = false;
        true
    }
}

pub fn exclusive_fullscreen() -> bool {
    use windows_sys::Win32::UI::Shell::{QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState};
    let mut state = 0;
    // SAFETY: the shell writes one state value into the local.
    let read = unsafe { SHQueryUserNotificationState(&raw mut state) };
    read == 0 && state == QUNS_RUNNING_D3D_FULL_SCREEN
}

#[derive(Debug, PartialEq, Eq)]
pub enum Click {
    Close,
    Open,
    Ignore,
}

pub fn click(exists: bool, closed_recently: bool) -> Click {
    if exists {
        Click::Close
    } else if closed_recently {
        Click::Ignore
    } else {
        Click::Open
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Reopen {
    Focus,
    Show,
    Build,
}

pub fn reopen(exists: bool, visible: bool) -> Reopen {
    match (exists, visible) {
        (true, true) => Reopen::Focus,
        (true, false) => Reopen::Show,
        (false, _) => Reopen::Build,
    }
}

fn closes_on_focus_loss(shown: bool, focused: bool, dialog: bool) -> bool {
    shown && focused && !dialog
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Area {
    fn right(&self) -> i32 {
        self.x + self.width
    }

    fn bottom(&self) -> i32 {
        self.y + self.height
    }

    fn contains(&self, (x, y): (i32, i32)) -> bool {
        (self.x..self.right()).contains(&x) && (self.y..self.bottom()).contains(&y)
    }

    fn distance(&self, (x, y): (i32, i32)) -> i64 {
        let dx = i64::from((self.x - x).max(0).max(x - (self.right() - 1)));
        let dy = i64::from((self.y - y).max(0).max(y - (self.bottom() - 1)));
        dx * dx + dy * dy
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    pub bounds: Area,
    pub work: Area,
    pub scale: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placement {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Copy)]
enum Side {
    Bottom,
    Top,
    Left,
    Right,
}

pub fn placement(
    screens: &[Screen],
    anchor: Option<Area>,
    at: Option<(i32, i32)>,
    size: (f64, f64),
) -> Option<Placement> {
    let nearest = |point: (i32, i32)| {
        screens
            .iter()
            .find(|screen| screen.bounds.contains(point))
            .or_else(|| {
                screens
                    .iter()
                    .min_by_key(|screen| screen.bounds.distance(point))
            })
    };
    let point = at.or(anchor.map(|icon| (icon.x + icon.width / 2, icon.y + icon.height / 2)));
    let screen = match point {
        Some(point) => nearest(point)?,
        None => screens.first()?,
    };
    let work = screen.work;
    let margin = (MARGIN * screen.scale).round() as i32;
    let fit =
        |logical: f64, room: i32| ((logical * screen.scale).round() as i32).clamp(1, room.max(1));
    let width = fit(size.0, work.width - 2 * margin);
    let height = fit(size.1, work.height - 2 * margin);
    let clamp =
        |value: i32, low: i32, length: i32, high: i32| value.clamp(low, (high - length).max(low));
    let (x, y) = match (at, anchor) {
        (Some((x, y)), _) => (
            clamp(x, work.x, width, work.right()),
            clamp(y, work.y, height, work.bottom()),
        ),
        (None, Some(icon)) => {
            let (centre_x, centre_y) = (icon.x + icon.width / 2, icon.y + icon.height / 2);
            let bounds = screen.bounds;
            let side = if centre_y >= work.bottom() {
                Side::Bottom
            } else if centre_y < work.y {
                Side::Top
            } else if centre_x < work.x {
                Side::Left
            } else if centre_x >= work.right() {
                Side::Right
            } else {
                [
                    (bounds.bottom() - centre_y, Side::Bottom),
                    (centre_y - bounds.y, Side::Top),
                    (centre_x - bounds.x, Side::Left),
                    (bounds.right() - centre_x, Side::Right),
                ]
                .into_iter()
                .min_by_key(|(distance, _)| *distance)
                .map(|(_, side)| side)
                .unwrap()
            };
            let (low_x, high_x) = (work.x + margin, work.right() - margin);
            let (low_y, high_y) = (work.y + margin, work.bottom() - margin);
            let across_x = clamp(centre_x - width / 2, low_x, width, high_x);
            let across_y = clamp(centre_y - height / 2, low_y, height, high_y);
            match side {
                Side::Bottom => {
                    let y = icon.y.min(work.bottom()) - margin - height;
                    (across_x, clamp(y, low_y, height, high_y))
                }
                Side::Top => {
                    let y = icon.bottom().max(work.y) + margin;
                    (across_x, clamp(y, low_y, height, high_y))
                }
                Side::Left => {
                    let x = icon.right().max(work.x) + margin;
                    (clamp(x, low_x, width, high_x), across_y)
                }
                Side::Right => {
                    let x = icon.x.min(work.right()) - margin - width;
                    (clamp(x, low_x, width, high_x), across_y)
                }
            }
        }
        (None, None) => (
            work.right() - margin - width,
            work.bottom() - margin - height,
        ),
    };
    Some(Placement {
        x,
        y,
        width: width as u32,
        height: height as u32,
    })
}
