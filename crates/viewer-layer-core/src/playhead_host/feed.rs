use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use playhead::{Clock, Step};
use recording::Generation;
use replay_data::{BranchId, Hour};
use viewer_unit_reads::counter_move::MovedHours;

use super::at_hour::{HourTables, Moved, Unread};
use super::engaged_form::EngagedForm;
use super::mirror::{Mirrors, Notes};
use super::{Anchors, Clocks, MapClock, lock, step_rate};
use crate::layers::Layer;

pub struct ReaderClock {
    clock: Mutex<Clock>,
    epoch: AtomicU64,
    pace: Mutex<(f64, f64)>,
    first: Hour,
    last: Hour,
    anchors: Anchors,
}

impl ReaderClock {
    pub fn new(first: Hour, last: Hour, hour: Hour) -> Self {
        let speed = playhead::Settings::default().speed;
        let clock = Self { clock: Mutex::new(Clock::new(first, last, speed)), epoch: AtomicU64::new(0), pace: Mutex::new((speed, step_rate())), first, last, anchors: Anchors::default() };
        Clocks::seek(&clock, hour);
        clock
    }

    pub fn range(&self) -> (Hour, Hour) {
        (self.first, self.last)
    }

    pub fn anchored(&self) -> bool {
        self.anchors.anchored()
    }

    pub fn sought(&self) -> Option<Hour> {
        self.anchors.sought()
    }

    pub fn paused(&self) -> bool {
        self.anchors.paused()
    }

    pub fn exact(&self, hour: Hour, decided: u64) -> bool {
        self.anchors.exact(self, hour, decided)
    }

    pub fn resume_after_seek(&self, hour: Hour, fraction: f64, join_running: bool, speed: f64, now: Instant) -> (Hour, f64) {
        self.anchors.resume_after_seek(self, hour, fraction, join_running, speed, now)
    }

    fn state(&self, now: Instant) -> (u64, Option<Hour>) {
        let mut clock = lock(&self.clock);
        let held = clock.held().map(|_| clock.frame(now));
        (self.epoch.load(Ordering::Acquire), held)
    }

    fn taken(&self, decided: u64, held: Option<Hour>) -> u64 {
        let mut clock = lock(&self.clock);
        if self.epoch.load(Ordering::Acquire) != decided {
            return decided;
        }
        if held.is_some() {
            clock.shown(decided, Instant::now());
            return decided;
        }
        self.epoch.fetch_add(1, Ordering::AcqRel) + 1
    }
}

impl Clocks for ReaderClock {
    fn step_hours(&self) -> Hour {
        let (pace, rate) = *lock(&self.pace);
        ((pace / rate).round() as Hour).max(1)
    }

    fn holding(&self) -> Option<u64> {
        lock(&self.clock).held()
    }

    fn head(&self, now: Instant) -> Hour {
        lock(&self.clock).frame(now)
    }

    fn play(&self, speed: f64) {
        if speed > 0.0 {
            lock(&self.clock).play(speed, Instant::now());
            lock(&self.pace).0 = speed;
        }
    }

    fn pace(&self, speed: f64) {
        if speed > 0.0 {
            lock(&self.pace).0 = speed;
        }
    }

    fn pause(&self) {
        lock(&self.clock).pause(Instant::now());
    }

    fn seek(&self, hour: Hour) {
        let mut clock = lock(&self.clock);
        let epoch = self.epoch.fetch_add(1, Ordering::AcqRel) + 1;
        clock.seek(self.clamp(hour), epoch);
    }

    fn place(&self, hour: Hour) {
        let mut clock = lock(&self.clock);
        if clock.held().is_some() {
            let epoch = self.epoch.fetch_add(1, Ordering::AcqRel) + 1;
            clock.seek(self.clamp(hour), epoch);
            return;
        }
        clock.place(self.clamp(hour), Instant::now());
    }

    fn clamp(&self, hour: Hour) -> Hour {
        hour.clamp(self.first, self.last)
    }

    fn anchor(&self, position: f64, playing: bool, speed: f64, at: Instant, sought: bool) {
        let mut clock = lock(&self.clock);
        if sought {
            let epoch = self.epoch.fetch_add(1, Ordering::AcqRel) + 1;
            clock.seek(self.clamp(position.floor() as Hour), epoch);
        }
        clock.anchor(position, playing, speed, at);
    }

    fn epoch(&self) -> u64 {
        self.epoch.load(Ordering::Acquire)
    }

    fn frame_rate(&self, rate: f64) {
        if rate.is_finite() && rate > 0.0 {
            lock(&self.pace).1 = rate;
        }
    }

    fn clock_position_at(&self, now: Instant) -> (f64, Option<f64>) {
        let clock = lock(&self.clock);
        let speed = (clock.playing() && clock.held().is_none()).then(|| clock.speed());
        (clock.position(now), speed)
    }
}

impl MapClock for ReaderClock {
    fn head(&self, now: Instant) -> Hour {
        Clocks::head(self, now)
    }

    fn head_from(&self, at: Hour, ahead: std::time::Duration) -> Option<Hour> {
        let clock = lock(&self.clock);
        if !clock.playing() || clock.held().is_some() || at >= self.last {
            return None;
        }
        Some(at.saturating_add((clock.speed() * ahead.as_secs_f64()) as Hour).min(self.last))
    }

    fn epoch(&self) -> u64 {
        Clocks::epoch(self)
    }

    fn playing(&self) -> bool {
        let clock = lock(&self.clock);
        clock.playing() && clock.held().is_none()
    }

    fn error(&self) -> Option<String> {
        None
    }

    fn anchor(&self, hour: Hour, playing: bool, speed: f64, sought: bool) {
        self.anchors.anchor(self, hour, playing, speed, sought);
    }

    fn follow(&self, position: f64, playing: bool, speed: f64, at: Instant, sought: bool) -> u64 {
        self.anchors.follow(self, position, playing, speed, at, sought)
    }

    fn follow_rate(&self) {
        self.frame_rate(step_rate());
    }
}

pub type Moving<'a> = (&'a [Box<dyn Layer>], &'a [Result<std::collections::BTreeSet<usize>, String>], &'a [bool]);

pub struct ReaderFeed {
    clock: Arc<ReaderClock>,
    tables: HourTables,
    branch: BranchId,
    generation: Generation,
    engaged: Option<EngagedForm>,
    engaged_at: Option<Hour>,
    blocking: bool,
    strict: bool,
    late: u64,
    late_run: u32,
}

pub enum Fed {
    Nothing,
    Late,
    Took { step: Arc<Step>, epoch: u64, reset: Option<Vec<usize>>, moved: MovedHours, behind: Vec<usize> },
}

impl ReaderFeed {
    pub fn new(clock: Arc<ReaderClock>, tables: HourTables, branch: BranchId, engaged: Option<EngagedForm>) -> Self {
        Self { clock, tables, branch, generation: Generation::new(0), engaged, engaged_at: None, blocking: false, strict: false, late: 0, late_run: 0 }
    }

    pub fn clock(&self) -> &Arc<ReaderClock> {
        &self.clock
    }

    pub fn tables(&self) -> &HourTables {
        &self.tables
    }

    pub fn branch(&self) -> BranchId {
        self.branch
    }

    pub fn late(&self) -> u64 {
        self.late
    }

    pub fn late_run(&self) -> u32 {
        self.late_run
    }

    pub fn set_blocking(&mut self, blocking: bool) -> bool {
        std::mem::replace(&mut self.blocking, blocking)
    }

    pub fn set_strict(&mut self, strict: bool) -> bool {
        std::mem::replace(&mut self.strict, strict)
    }

    pub fn strict(&self) -> bool {
        self.strict
    }

    pub fn place(&self, hour: Hour) -> recording::Place {
        self.tables.reader().place(self.tables.line(), hour)
    }

    pub fn motion(&self, (layers, reads, ready): Moving<'_>, from: Hour, to: Hour) -> Result<MovedHours, String> {
        super::at_hour::moves_between(layers, reads, ready, &self.tables, from, to, &self.generation, None).map_err(|unread| unreadable(to, &unread))
    }

    pub fn declare(&mut self, mirrors: &mut Arc<Mirrors>, declared: &BTreeMap<usize, crate::layers::Read>) {
        self.tables.lend(mirrors);
        self.tables.declare(declared);
        self.tables.declare_interest();
        self.tables.lend(mirrors);
    }

    pub fn read(&mut self, head: Hour, applied: (Option<Hour>, u64), mirrors: &mut Arc<Mirrors>, notes: &mut dyn Notes, moving: Option<Moving<'_>>) -> Result<Fed, String> {
        let fed = self.fed(head, applied, mirrors, notes, moving)?;
        if matches!(&fed, Fed::Late) || matches!(&fed, Fed::Took { behind, .. } if !behind.is_empty()) {
            self.late += 1;
            self.late_run = self.late_run.saturating_add(1);
        } else {
            self.late_run = 0;
        }
        Ok(fed)
    }

    fn fed(&mut self, head: Hour, applied: (Option<Hour>, u64), mirrors: &mut Arc<Mirrors>, notes: &mut dyn Notes, moving: Option<Moving<'_>>) -> Result<Fed, String> {
        let (shown, epoch) = applied;
        let deadline = (!self.blocking && !self.strict && shown.is_some()).then(|| Instant::now() + viewer_runtime::simulation_rate::interval());
        let (decided, held) = self.clock.state(Instant::now());
        let head = match held {
            Some(sought) if sought > head => return Ok(Fed::Nothing),
            Some(sought) => sought,
            None => head,
        };
        if held.is_none() && decided == epoch && shown == Some(head) && self.tables.hour() == Some(head) {
            return Ok(Fed::Nothing);
        }
        if (held.is_some() || decided != epoch) && self.tables.read_hour() != Some(head) {
            self.tables.forget();
        }
        if let Some(engaged) = self.engaged.as_ref().filter(|_| self.engaged_at != Some(head)) {
            match engaged.fill(self.tables.reader(), self.tables.line(), self.branch, head, &self.generation, deadline) {
                Ok(()) => self.engaged_at = Some(head),
                Err(Unread::NotReady) => {
                    return Ok(Fed::Late);
                }
                Err(unread) => return Err(unreadable(head, &unread)),
            }
        }
        self.tables.lend(mirrors);
        let moved = self.tables.advance(head, &self.generation, deadline, notes);
        self.tables.lend(mirrors);
        let moved = match moved {
            Ok(moved) => moved,
            Err(Unread::NotReady) => {
                return Ok(Fed::Late);
            }
            Err(unread) => return Err(unreadable(head, &unread)),
        };
        Ok(match moved {
            Moved::Same if held.is_some() || decided != epoch => {
                let epoch = self.clock.taken(decided, held);
                Fed::Took { step: Arc::new(Step::made(epoch, head + 1, head, Vec::new(), Vec::new())), epoch, reset: Some(Vec::new()), moved: MovedHours::default(), behind: Vec::new() }
            }
            Moved::Same => Fed::Nothing,
            Moved::Whole { behind } => {
                let same = shown == Some(head) && decided == epoch && held.is_none();
                let epoch = if same || !behind.is_empty() { epoch } else { self.clock.taken(decided, held) };
                Fed::Took { step: Arc::new(Step::reset_at(epoch, head)), epoch, reset: None, moved: MovedHours::default(), behind: behind.into_iter().collect() }
            }
            Moved::Step { step, reset, behind, .. } => {
                let moved = match (moving, shown) {
                    (Some((layers, reads, ready)), Some(from)) => match super::at_hour::moves_between(layers, reads, ready, &self.tables, from, head, &self.generation, deadline) {
                        Ok(moved) => moved,
                        Err(unread) if self.strict => return Err(unreadable(head, &unread)),
                        Err(_) => MovedHours::default(),
                    },
                    _ => MovedHours::default(),
                };
                Fed::Took { step, epoch, reset: Some(reset.into_iter().collect()), moved, behind: behind.into_iter().collect() }
            }
        })
    }

    pub fn waiting(&self) -> String {
        format!("the reader stands at {:?}, {} late reads", self.tables.hour(), self.late)
    }

    pub fn bytes(&self) -> usize {
        self.tables.bytes()
    }
}

fn unreadable(head: Hour, unread: &Unread) -> String {
    match unread {
        Unread::NotReady => format!("hour {head} was not ready"),
        Unread::Outside { first, last } => format!("hour {head} is outside the recorded hours {first} to {last}"),
        Unread::Beyond { through } => format!("hour {head} is beyond the last recorded hour {through}"),
    }
}

#[cfg(test)]
mod tests;
