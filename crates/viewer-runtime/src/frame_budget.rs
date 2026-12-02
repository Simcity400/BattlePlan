
use std::{
    cell::RefCell,
    sync::atomic::{AtomicU64, Ordering::Relaxed},
    time::{Duration, Instant},
};

pub const BOUND: u32 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TurnAllowance {
    pub replay_advances: u32,
    pub compose_steps: u32,
    pub layer_builds: u32,
    pub layer_installs: u32,
    pub overlay_builds: u32,
    pub overlay_installs: u32,
    pub actor_candidate_visits: usize,
    pub layer_entity_limit: Option<usize>,
}

impl TurnAllowance {
    pub const DEFAULT_SHORT_FIXTURE: Self = Self {
        replay_advances: 1,
        compose_steps: 1,
        layer_builds: 1,
        layer_installs: 1,
        overlay_builds: 1,
        overlay_installs: 1,
        actor_candidate_visits: 32,
        layer_entity_limit: None,
    };
}

impl Default for TurnAllowance {
    fn default() -> Self {
        Self::DEFAULT_SHORT_FIXTURE
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActorsAdmission {
    Deadline(Instant),
    Fixed { limit: usize },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ActorTurnStats {
    pub allowance: usize,
    pub admitted: usize,
    pub completed: usize,
    pub carried: usize,
    pub exhausted: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mark {
    Actors,
}

impl Mark {
    const ALL: [Self; 1] = [Self::Actors];

    fn at(self) -> usize {
        self as usize
    }
}

struct Learned {
    rest: [f64; Mark::ALL.len()],
}

struct Frame {
    began: Instant,
    interval: Duration,
    keep: bool,
    reached: [Option<Duration>; Mark::ALL.len()],
}

struct FixedState {
    allowance: TurnAllowance,
    actors: Option<ActorTurnStats>,
}

thread_local! {
    static LEARNED: RefCell<Learned> = const { RefCell::new(Learned { rest: [0.0; Mark::ALL.len()] }) };
    static FRAME: RefCell<Option<Frame>> = const { RefCell::new(None) };
    static FIXED: RefCell<Option<FixedState>> = const { RefCell::new(None) };
}

const FOLLOW: f64 = 0.1;

#[must_use = "the budget stands while this is held"]
pub fn begin(keep: bool) -> Budgeted {
    begin_at(Instant::now(), keep);
    Budgeted
}

pub struct Budgeted;

impl Drop for Budgeted {
    fn drop(&mut self) {
        finish();
    }
}

#[must_use = "the fixed turn stands while this is held"]
pub struct FixedTurn {
    previous: Option<FixedState>,
    finished: bool,
}

pub fn begin_fixed(allowance: TurnAllowance) -> FixedTurn {
    let previous = FIXED.with_borrow_mut(|slot| {
        slot.replace(FixedState { allowance, actors: None })
    });
    FixedTurn { previous, finished: false }
}

impl FixedTurn {
    pub fn actor_stats(&self) -> Option<ActorTurnStats> {
        FIXED.with_borrow(|slot| slot.as_ref().and_then(|state| state.actors))
    }

    pub fn finish(mut self) -> Option<ActorTurnStats> {
        self.finished = true;
        FIXED.with_borrow_mut(|slot| {
            let ended = std::mem::replace(slot, self.previous.take());
            ended.and_then(|state| state.actors)
        })
    }
}

impl Drop for FixedTurn {
    fn drop(&mut self) {
        if !self.finished {
            FIXED.with_borrow_mut(|slot| {
                *slot = self.previous.take();
            });
        }
    }
}

pub fn fixed_allowance() -> Option<TurnAllowance> {
    FIXED.with_borrow(|slot| slot.as_ref().map(|state| state.allowance))
}

pub fn layer_entity_limit() -> Option<usize> {
    FIXED.with_borrow(|slot| slot.as_ref().and_then(|state| state.allowance.layer_entity_limit))
}

pub fn actors_admission() -> Option<ActorsAdmission> {
    if let Some(limit) = FIXED.with_borrow(|slot| slot.as_ref().map(|state| state.allowance.actor_candidate_visits)) {
        return Some(ActorsAdmission::Fixed { limit });
    }
    deadline(Mark::Actors).map(ActorsAdmission::Deadline)
}

pub fn record_actor_turn(stats: ActorTurnStats) {
    FIXED.with_borrow_mut(|slot| {
        if let Some(state) = slot.as_mut() {
            state.actors = Some(stats);
        }
    });
}

pub fn take_actor_turn() -> Option<ActorTurnStats> {
    FIXED.with_borrow_mut(|slot| slot.as_mut().and_then(|state| state.actors.take()))
}

fn begin_at(began: Instant, keep: bool) {
    let interval = Duration::from_secs_f64(1.0 / super::display_refresh::rate());
    FRAME.with_borrow_mut(|frame| {
        *frame = Some(Frame { began, interval, keep, reached: [None; Mark::ALL.len()] });
    });
}

fn finish() {
    finish_at(Instant::now());
}

fn finish_at(now: Instant) {
    let Some(frame) = FRAME.with_borrow_mut(Option::take) else {
        return;
    };
    let whole = now.saturating_duration_since(frame.began).as_micros() as f64;
    LEARNED.with_borrow_mut(|learned| {
        for mark in Mark::ALL {
            if let Some(at) = frame.reached[mark.at()] {
                let rest = (whole - at.as_micros() as f64).max(0.0);
                let held = &mut learned.rest[mark.at()];
                *held += FOLLOW * (rest - *held);
            }
        }
    });
}

pub fn room(mark: Mark) -> Option<Duration> {
    room_at(mark, Instant::now())
}

fn room_at(mark: Mark, now: Instant) -> Option<Duration> {
    if FIXED.with_borrow(Option::is_some) {
        return None;
    }
    FRAME.with_borrow_mut(|frame| {
        let frame = frame.as_mut()?;
        let spent = now.saturating_duration_since(frame.began);
        frame.reached[mark.at()].get_or_insert(spent);
        if !frame.keep {
            return None;
        }
        let rest = LEARNED.with_borrow(|learned| learned.rest[mark.at()]);
        let left = frame.interval.as_micros() as f64 - spent.as_micros() as f64 - rest;
        Some(Duration::from_micros(left.max(0.0) as u64))
    })
}

pub fn spent() -> Option<Duration> {
    FRAME.with_borrow(|frame| frame.as_ref().map(|frame| frame.began.elapsed()))
}

pub fn deadline(mark: Mark) -> Option<Instant> {
    room(mark).map(|room| Instant::now() + room)
}

pub mod check {
    use super::{BOUND, AtomicU64, Relaxed};

    static CHECKED: AtomicU64 = AtomicU64::new(0);
    static DIFFERING: AtomicU64 = AtomicU64::new(0);
    static CARRIED: AtomicU64 = AtomicU64::new(0);
    static LONGEST: AtomicU64 = AtomicU64::new(0);

    pub fn on() -> bool {
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ON.get_or_init(|| {
            std::env::var_os("BATTLEPLAN_VIEWER_CHECK_BUDGET").or_else(|| std::env::var_os("HOI4_VIEWER_CHECK_BUDGET")).is_some_and(|value| !value.is_empty() && value != "0")
        })
    }

    pub fn carrying(part: &'static str, pieces: usize, frames: u32) {
        if !on() {
            return;
        }
        CHECKED.fetch_add(1, Relaxed);
        if pieces > 0 {
            CARRIED.fetch_add(1, Relaxed);
            LONGEST.fetch_max(u64::from(frames), Relaxed);
        }
        if frames > BOUND {
            found(part, format!("{pieces} pieces held {frames} frames, past the bound of {BOUND}"));
        }
    }

    pub fn quiet(part: &'static str, pieces: usize) {
        if !on() {
            return;
        }
        CHECKED.fetch_add(1, Relaxed);
        if pieces > 0 {
            found(part, format!("{pieces} pieces still pending where the hours have stopped"));
        }
    }

    pub fn found(part: &str, why: impl std::fmt::Display) {
        DIFFERING.fetch_add(1, Relaxed);
        eprintln!("BATTLEPLAN_VIEWER_CHECK_BUDGET: {part}: {why}");
    }

    pub fn counted() -> (u64, u64, u64, u64) {
        (CHECKED.load(Relaxed), DIFFERING.load(Relaxed), CARRIED.load(Relaxed), LONGEST.load(Relaxed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn began(spent: u64) -> Instant {
        Instant::now() - Duration::from_micros(spent)
    }

    #[test]
    fn a_frame_that_must_be_whole_keeps_no_budget_and_a_budgeted_frames_room_falls_as_it_spends() {
        super::super::display_refresh::pace_at(120.0);
        begin_at(began(0), false);
        assert_eq!(room(Mark::Actors), None, "a frame that must be whole keeps no budget");
        assert_eq!(deadline(Mark::Actors), None);
        finish();
        assert_eq!(room(Mark::Actors), None, "no frame has begun");
        let start = began(0);
        begin_at(start, true);
        let early = room_at(Mark::Actors, start).expect("a budgeted frame has room");
        let late = room_at(Mark::Actors, start + Duration::from_micros(2_000)).expect("room");
        assert!(early <= Duration::from_micros(8_334), "the room is at most the display's interval");
        assert_eq!(early - late, Duration::from_micros(2_000), "the room falls by what the frame spent");
        finish();
    }

    #[test]
    fn a_mark_learns_what_the_frames_before_spent_past_it_and_closes_when_they_fill_the_interval() {
        super::super::display_refresh::pace_at(120.0);
        for _ in 0..20 {
            let start = began(0);
            begin_at(start, true);
            room_at(Mark::Actors, start);
            finish_at(start + Duration::from_micros(4_000));
        }
        let start = began(0);
        begin_at(start, true);
        let room = room_at(Mark::Actors, start).expect("room");
        assert!(
            room > Duration::from_micros(4_500) && room < Duration::from_micros(5_000),
            "a frame that reaches the mark at once keeps the interval less what follows: {room:?}"
        );
        assert_eq!(
            room_at(Mark::Actors, start + Duration::from_micros(5_000)),
            Some(Duration::ZERO),
            "and a frame already five milliseconds in has nothing left past that mark"
        );
        finish();
    }

    #[test]
    fn fixed_turn_overrides_wall_clock_deadline_and_restores_on_finish() {
        let _wall = begin(true);
        assert!(matches!(actors_admission(), Some(ActorsAdmission::Deadline(_))));
        let allowance = TurnAllowance {
            actor_candidate_visits: 32,
            layer_entity_limit: Some(16),
            ..TurnAllowance::DEFAULT_SHORT_FIXTURE
        };
        let turn = begin_fixed(allowance);
        assert_eq!(room(Mark::Actors), None);
        assert_eq!(deadline(Mark::Actors), None);
        assert_eq!(actors_admission(), Some(ActorsAdmission::Fixed { limit: 32 }));
        assert_eq!(layer_entity_limit(), Some(16));
        assert_eq!(fixed_allowance(), Some(allowance));
        let recorded = ActorTurnStats {
            allowance: 32,
            admitted: 32,
            completed: 32,
            carried: 12,
            exhausted: true,
        };
        record_actor_turn(recorded);
        assert_eq!(turn.actor_stats(), Some(recorded));
        assert_eq!(turn.finish(), Some(recorded));
        assert_eq!(fixed_allowance(), None);
        assert_eq!(layer_entity_limit(), None);
        assert!(matches!(actors_admission(), Some(ActorsAdmission::Deadline(_))));
    }
}
