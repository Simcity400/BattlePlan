use std::time::Duration;

pub const WIDTH: f64 = 360.0;

pub fn width(type_factor: f32) -> f64 {
    WIDTH * f64::from(type_factor.max(1.0))
}
pub const OPENING_HEIGHT: f64 = 120.0;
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
pub struct Prompts {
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
pub struct AlertKey {
    title: String,
    scope: Option<String>,
}

fn alert_key(snapshot: &crate::snapshot::Snapshot) -> Option<AlertKey> {
    let problem = snapshot.problem.as_ref()?;
    if problem.tone != crate::fault::Tone::Error && !problem.is(crate::fault::Problem::HoursNotRecorded) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_prompt_is_shown_for_its_own_session_until_retired_and_a_newer_one_outlives_that() {
        let mut prompts = Prompts::default();
        let discard = prompts.ask(1, false);
        assert_eq!(prompts.pending(Some(1)), Some(discard));
        assert_eq!(prompts.pending(Some(2)), None, "a Discard asked about one session isn’t shown for another");
        assert_eq!(prompts.pending(None), None);
        prompts.retire(discard.id);
        assert_eq!(prompts.pending(Some(1)), None, "a reopened panel isn’t asked what the user already cancelled");

        let quit = prompts.ask(1, true);
        let discard = prompts.ask(1, false);
        assert_eq!(
            prompts.pending(Some(1)),
            Some(Prompt { id: discard.id, quitting: true, discarding: true, session_key: 1 }),
            "prompts asked together are shown together"
        );
        prompts.retire(quit.id);
        assert_eq!(prompts.pending(Some(1)), Some(discard), "a prompt asked after the one handled stays");
        prompts.retire(discard.id);
        prompts.retire(discard.id);
        assert_eq!(prompts.pending(Some(1)), None, "retiring an id again changes nothing");
    }

    #[test]
    fn a_new_session_drops_the_discard_asked_about_the_old_one_and_asks_the_quit_again() {
        let mut prompts = Prompts::default();
        let quit = prompts.ask(1, true);
        prompts.ask(1, false);
        let asked_again = prompts.follow(2).expect("the Quit is asked again");
        assert_ne!(asked_again, quit.id, "with a fresh id, so the panel’s report of showing it about the old session doesn’t count");
        assert_eq!(prompts.pending(Some(1)), None);
        assert_eq!(prompts.pending(Some(2)), Some(Prompt { id: asked_again, session_key: 2, ..quit }));
    }

    #[test]
    fn a_tray_click_just_after_the_panel_closed_opens_no_second_window() {
        assert_eq!(click(false, true), Click::Ignore, "the click that closed the panel by taking its focus doesn’t open it again");
        assert_eq!(click(true, false), Click::Close);
        assert_eq!(click(false, false), Click::Open);
        let mut state = State::default();
        let now = Duration::from_secs(60);
        state.retire(now);
        assert!(state.closed_recently(now + Duration::from_millis(100)));
        assert!(!state.closed_recently(now + REOPEN_GUARD));
    }

    #[test]
    fn a_panel_dismissed_while_its_save_is_out_hides_can_be_opened_again_and_survives_the_reply() {
        let mut state = State { requests: 1, ..State::default() };
        assert!(state.dismissing(), "a panel with a save out is hidden, not destroyed");
        assert_eq!(click(!state.closing, false), Click::Open, "so the tray opens it again instead of closing it twice");
        state.closing = false;
        assert!(!state.answered(), "the reply to a panel opened again destroys nothing");
        state.requests = 1;
        assert!(state.dismissing());
        assert!(state.answered(), "the reply to a dismissed panel closes it");
        assert!(!State::default().dismissing(), "a panel with nothing out closes at once");
        let mut state = State { requests: 2, moved: Some((5, 6)), instance: 3, ..State::default() };
        assert_eq!(state.opened(None, false), 4);
        assert_eq!((state.requests, state.moved), (2, Some((5, 6))), "a panel opened again while saves are out still waits for their replies, where the user put it");
    }

    #[test]
    fn the_panel_opens_when_the_user_starts_the_recorder_but_not_when_windows_or_battleplan_does() {
        use std::ffi::OsStr;
        assert_eq!(launch(None), Launch::Shown);
        assert_eq!(launch(Some(OsStr::new(STARTUP))), Launch::Quiet);
        assert_eq!(launch(Some(OsStr::new(replay_settings::recorder_settings::STARTED_WITH_REPLAY))), Launch::Quiet);
        assert_eq!(launch(Some(OsStr::new("--other"))), Launch::Shown);
    }

    #[test]
    fn an_error_that_affects_the_recording_opens_the_panel_once_and_a_new_one_opens_it_again() {
        use crate::{fault::Notice, snapshot::Snapshot, words};
        let at = |campaign: u64, problem: Option<Notice>| Snapshot { campaign: Some(format!("campaign-{campaign}")), problem, ..Snapshot::default() };
        let mut alerts = Alerts::default();
        assert!(alerts.raise(&at(1, None), false).is_none());
        assert!(alerts.raise(&at(1, Some(Notice::warning("Saved, Not Renamed"))), false).is_none(), "a warning never opens it");
        let stopped = words::trouble(recorder::controller::Trouble::Stopped, "collector detached");
        assert_eq!(alerts.raise(&at(1, Some(stopped.clone())), false), Some(Alert::Panel));
        assert!(alerts.raise(&at(1, Some(stopped.clone())), false).is_none(), "the same ongoing error opens it once, so closing the panel keeps it closed");
        assert!(alerts.raise(&at(1, Some(words::dropped_hours(2, 0, ""))), false).is_some(), "a different error opens it again");
        assert!(alerts.raise(&at(1, Some(words::dropped_hours(3, 1, ""))), false).is_none(), "more of the same loss is the same error");
        assert!(alerts.raise(&at(2, Some(words::dropped_hours(1, 0, ""))), false).is_some(), "the same loss in another campaign is new");
        let folder = |path: &str, problem: Notice| Snapshot { recording: Some(path.into()), problem: Some(problem), ..Snapshot::default() };
        let unwritable = Notice::failed("Recordings Folder Not Writable");
        assert!(alerts.raise(&folder(r"C:\First\a.battleplan", unwritable.clone()), false).is_some());
        assert!(alerts.raise(&folder(r"C:\First\b.battleplan", unwritable.clone()), false).is_none(), "with no campaign, the recordings folder scopes the error");
        assert!(alerts.raise(&folder(r"D:\Second\a.battleplan", unwritable), false).is_some(), "the same error in another folder is new");
        assert!(alerts.raise(&at(2, None), false).is_none());
        assert!(alerts.raise(&at(2, Some(stopped)), false).is_some(), "an error that cleared and came back opens it again");
    }

    #[test]
    fn an_error_popup_nobody_touched_closes_itself_when_its_error_resolves() {
        use crate::{fault::Notice, snapshot::Snapshot, words};
        let at = |problem: Option<Notice>| Snapshot { campaign: Some("c".into()), problem, ..Snapshot::default() };
        let stopped = words::trouble(recorder::controller::Trouble::Stopped, "collector detached");
        let mut alerts = Alerts::default();
        alerts.raise(&at(Some(stopped.clone())), false);
        alerts.opened_by_alert();
        assert!(!alerts.resolved(&at(Some(stopped))), "while the error stands the popup stays");
        assert!(!alerts.resolved(&at(Some(Notice::failed("Recording Stopped Early")))), "another error replaces it rather than closing it");
        assert!(alerts.resolved(&at(None)), "it closes once nothing alerting is left");
        assert!(!alerts.resolved(&at(None)), "once");
        alerts.raise(&at(Some(words::dropped_hours(1, 0, ""))), false);
        alerts.opened_by_alert();
        alerts.touched();
        assert!(!alerts.resolved(&at(None)), "a popup the user touched stays open for them");
    }

    #[test]
    fn over_an_exclusive_fullscreen_game_an_error_is_a_notification_and_the_panel_waits_for_the_game_to_leave_fullscreen() {
        use crate::{fault::Notice, snapshot::Snapshot, words};
        let at = |problem: Option<Notice>| Snapshot { session_key: Some(1), problem, ..Snapshot::default() };
        let stopped = words::trouble(recorder::controller::Trouble::Stopped, "collector detached");
        let mut alerts = Alerts::default();
        assert_eq!(alerts.raise(&at(Some(stopped.clone())), true), Some(Alert::Notification(stopped.clone())), "nothing can draw over the game, so Windows is told instead");
        assert!(alerts.waiting());
        assert!(!alerts.released(true), "the panel waits while the game stays in exclusive fullscreen");
        assert!(alerts.released(false), "and opens once it leaves");
        assert!(!alerts.released(false), "once");
        assert!(alerts.raise(&at(Some(stopped.clone())), false).is_none(), "the same error raises nothing more");
        let mut cleared = Alerts::default();
        cleared.raise(&at(Some(stopped)), true);
        assert!(cleared.raise(&at(None), true).is_none());
        assert!(!cleared.released(false), "an error that cleared while the game was fullscreen opens nothing afterwards");
        let saved = Snapshot { phase: crate::snapshot::Phase::Saved, recording: Some("Spain.battleplan".into()), ..Snapshot::default() };
        let mut reveal = Alerts::default();
        assert!(!reveal.saved(&saved, "Spain.battleplan".into(), true));
        assert!(reveal.waiting());
        reveal.raise(&saved, true);
        assert!(reveal.released(false), "the first saved replay waits for fullscreen to end");
        assert!(!reveal.released(false), "the same save never reopens the tray");
        assert!(!reveal.saved(&saved, "old.battleplan".into(), false));
        assert!(!reveal.saved(&saved, "Spain.battleplan".into(), true));
        reveal.raise(&at(None), true);
        assert!(!reveal.released(false), "a new session cancels a deferred reveal");
        assert!(!reveal.saved(&saved, "Spain.battleplan".into(), true));
        reveal.touched();
        assert!(!reveal.released(false), "opening the tray manually consumes the reveal");
    }

    #[test]
    fn opening_a_panel_whose_window_is_still_hidden_shows_it() {
        assert_eq!(reopen(true, false), Reopen::Show, "a second Quit shows the hidden window");
        assert_eq!(reopen(true, true), Reopen::Focus);
        assert_eq!(reopen(false, false), Reopen::Build);
    }

    #[test]
    fn focus_lost_before_the_panel_shows_or_while_its_folder_dialog_is_open_does_not_close_it() {
        assert!(!closes_on_focus_loss(false, true, false));
        assert!(closes_on_focus_loss(true, true, false));
        assert!(!closes_on_focus_loss(true, true, true));
        assert!(!closes_on_focus_loss(true, false, false));
    }

    #[test]
    fn a_click_away_dismisses_the_panel_so_its_prompt_waits_without_taking_focus_back() {
        let mut state = State { shown: true, focused: true, ..State::default() };
        assert!(state.focus_lost(), "a click away closes the panel");
        assert!(state.retire(Duration::from_secs(60)), "and counts as the user dismissing it, so its prompt doesn’t reopen another panel");
        assert!(!state.retire(Duration::from_secs(60)), "a dismissal is taken once");
        let mut state = State { shown: true, focused: false, ..State::default() };
        assert!(!state.focus_lost());
        assert!(!state.retire(Duration::from_secs(60)), "a panel that closed itself wasn’t dismissed");
    }

    #[test]
    fn a_panel_the_user_moved_reopens_there_but_a_prompt_opens_beside_the_tray() {
        let mut state = State { shown: true, placed: Some((10, 10)), ..State::default() };
        state.moved_to((10, 10));
        assert_eq!(state.moved, None, "the move made by placing the panel isn’t the user’s");
        state.moved_to((40, 50));
        assert_eq!(state.at(), Some((40, 50)));
        state.opened(None, true);
        assert_eq!(state.at(), None, "a prompt opens by the tray icon");
        state.moved_to((70, 80));
        state.opened(None, false);
        assert_eq!(state.at(), Some((40, 50)), "and moving the prompt doesn’t move the panel");
    }

    #[test]
    fn the_panel_opens_against_the_taskbar_beside_its_icon_on_that_icons_screen() {
        let screen = |x: i32, scale: f64| Screen {
            bounds: Area { x, y: 0, width: 1920, height: 1080 },
            work: Area { x, y: 0, width: 1920, height: 1040 },
            scale,
        };
        let screens = [screen(0, 1.0), screen(1920, 1.5)];
        let icon = Area { x: 1920 + 1800, y: 1048, width: 24, height: 24 };
        let placed = placement(&screens, Some(icon), None, (WIDTH, 300.0)).unwrap();
        assert_eq!((placed.width, placed.height), (540, 450), "sized at the icon’s screen’s scale");
        assert_eq!(placed.y, 1040 - 18 - 450, "above the taskbar by the margin");
        assert!(placed.x + placed.width as i32 <= 1920 * 2 - 18, "and inside that screen");
        let moved = placement(&screens, Some(icon), Some((100, 100)), (WIDTH, 300.0)).unwrap();
        assert_eq!((moved.x, moved.y, moved.width), (100, 100, 360), "where the user moved it, at that screen’s scale");
        let tall = placement(&screens, None, None, (WIDTH, 5000.0)).unwrap();
        assert_eq!(tall.height, 1040 - 24, "never taller than the work area");
    }
}
