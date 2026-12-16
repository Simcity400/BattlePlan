use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use playhead::{Clock, Step};
use recording::Generation;
use replay_data::{BranchId, Hour};
use viewer_unit_reads::counter_move::MovedHours;

use super::ahead::LookAhead;
use super::at_hour::{HourTables, Moved, Unread};
use super::engaged_form::EngagedForm;
use super::mirror::{Mirrors, Notes};
use super::{Anchors, Clocks, MapClock, lock, step_rate};
use crate::layers::{Layer, Read};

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

    pub fn stride(&self) -> Hour {
        let speed = lock(&self.pace).0;
        let rate = viewer_runtime::display_refresh::fastest().min(60.0);
        super::ahead::stride(speed, rate)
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

    fn live_playing(&self) -> bool {
        lock(&self.clock).playing()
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
        if speed > 0.0 {
            lock(&self.pace).0 = speed;
        }
        let mut clock = lock(&self.clock);
        let clamped = self.clamp(position.floor() as Hour);
        if sought || clock.held_hour().is_some_and(|held| held > clamped) {
            let epoch = self.epoch.fetch_add(1, Ordering::AcqRel) + 1;
            clock.seek(clamped, epoch);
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

pub type Moving<'a> = (&'a [Box<dyn Layer>], &'a [Result<BTreeSet<usize>, String>], &'a [bool]);

#[derive(Clone, Copy)]
pub struct Scope<'a> {
    pub essential: &'a BTreeSet<usize>,
    pub deferred: &'a BTreeSet<usize>,
}

const DEFERRED_COOLDOWN: u8 = 16;
const DEFERRED_MARGIN: Duration = Duration::from_millis(2);
const DEFERRED_BUDGET: Duration = Duration::from_millis(2);

fn moving_columns(moving: Option<Moving<'_>>) -> Vec<crate::layers::Moving> {
    let Some((layers, reads, ready)) = moving else { return Vec::new() };
    let mut out = Vec::new();
    for (at, layer) in layers.iter().enumerate() {
        if reads[at].is_ok()
            && ready[at]
            && let Some(held) = layer.moving()
            && !out.iter().any(|kept: &crate::layers::Moving| (kept.table, kept.province) == (held.table, held.province))
        {
            out.push(held);
        }
    }
    out
}

pub struct ReaderFeed {
    clock: Arc<ReaderClock>,
    tables: HourTables,
    branch: BranchId,
    generation: Generation,
    engaged: Option<EngagedForm>,
    engaged_at: Option<Hour>,
    declared: BTreeMap<usize, Read>,
    ahead: Option<LookAhead>,
    jump_target: Option<Hour>,
    deferred_cooldown: u8,
    blocking: bool,
    strict: bool,
    late: u64,
    late_run: u32,
    stride_boost: u8,
    on_time_run: u32,
    #[cfg(test)]
    sync_reads: u64,
    #[cfg(test)]
    ahead_hits: u64,
}

pub enum Fed {
    Nothing,
    Late,
    Took { steps: Vec<Arc<Step>>, epoch: u64, reset: Option<Vec<usize>>, widened: Vec<usize>, moved: MovedHours, behind: Vec<usize>, essential_behind: bool, sought: bool },
}

impl ReaderFeed {
    pub fn new(clock: Arc<ReaderClock>, tables: HourTables, branch: BranchId, engaged: Option<EngagedForm>) -> Self {
        Self {
            clock,
            tables,
            branch,
            generation: Generation::new(0),
            engaged,
            engaged_at: None,
            declared: BTreeMap::new(),
            ahead: None,
            jump_target: None,
            deferred_cooldown: 0,
            blocking: false,
            strict: false,
            late: 0,
            late_run: 0,
            stride_boost: 0,
            on_time_run: 0,
            #[cfg(test)]
            sync_reads: 0,
            #[cfg(test)]
            ahead_hits: 0,
        }
    }

    pub fn enable_ahead(&mut self) {
        if self.ahead.is_none() {
            let last = self.clock.range().1;
            self.ahead = Some(LookAhead::spawn(self.tables.reading(), last));
        }
    }

    #[cfg(test)]
    pub fn enable_manual_ahead(&mut self) {
        let last = self.clock.range().1;
        self.ahead = Some(LookAhead::manual(self.tables.reading(), last));
    }

    #[cfg(test)]
    pub fn pump_ahead(&mut self) -> bool {
        self.ahead.as_mut().is_some_and(LookAhead::pump)
    }

    #[cfg(test)]
    pub fn ahead_produced(&self) -> u64 {
        self.ahead.as_ref().map_or(0, LookAhead::produced)
    }

    #[cfg(test)]
    pub fn ahead_hits(&self) -> u64 {
        self.ahead_hits
    }

    #[cfg(test)]
    pub fn sync_reads(&self) -> u64 {
        self.sync_reads
    }

    pub fn composing_superseded(&self, composing_hour: Option<Hour>, epoch: u64) -> bool {
        let now = Instant::now();
        let (decided, held) = self.clock.state(now);
        if decided == epoch {
            return false;
        }
        match (held, composing_hour) {
            (Some(sought), Some(at)) => sought != at,
            (None, Some(at)) => Clocks::head(&*self.clock, now) != at,
            _ => false,
        }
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

    pub fn declare(&mut self, mirrors: &mut Arc<Mirrors>, declared: &BTreeMap<usize, Read>) {
        if let Some(ahead) = &self.ahead {
            ahead.pause();
        }
        self.declared = declared.clone();
        self.tables.lend(mirrors);
        self.tables.declare(declared);
        self.tables.declare_interest();
        self.tables.lend(mirrors);
    }

    pub fn effective_stride(&self) -> Hour {
        super::ahead::boosted_stride(self.clock.stride(), self.stride_boost)
    }

    pub fn read(&mut self, head: Hour, applied: (Option<Hour>, u64), mirrors: &mut Arc<Mirrors>, notes: &mut dyn Notes, moving: Option<Moving<'_>>, scope: Option<Scope<'_>>) -> Result<Fed, String> {
        if scope.is_none() && let Some(ahead) = &self.ahead {
            ahead.pause();
        }
        let still = scope.is_none() && !self.clock.playing();
        if !still || self.tables.hour() != Some(head) {
            self.tables.resume_following();
            if let Some(engaged) = &mut self.engaged {
                engaged.resume_following(&self.tables);
            }
        }
        let fed = self.fed(head, applied, mirrors, notes, moving, scope)?;
        if still && self.tables.hour() == Some(head) {
            self.tables.stop_following();
            if let Some(engaged) = &mut self.engaged {
                engaged.stop_following();
            }
        }
        let old_boost = self.stride_boost;
        let playing = self.clock.live_playing();
        if !playing {
            self.stride_boost = 0;
            self.on_time_run = 0;
        }
        if matches!(&fed, Fed::Late) || matches!(&fed, Fed::Took { essential_behind: true, .. }) {
            self.late += 1;
            self.late_run = self.late_run.saturating_add(1);
            self.on_time_run = 0;
            if playing && !self.blocking && !self.strict && self.clock.stride() >= 2 {
                self.stride_boost = (self.stride_boost + 1).min(4);
            }
        } else {
            self.late_run = 0;
            if matches!(&fed, Fed::Took { sought: true, .. }) {
                self.stride_boost = 0;
                self.on_time_run = 0;
            } else if playing && matches!(&fed, Fed::Took { essential_behind: false, .. }) {
                self.on_time_run = self.on_time_run.saturating_add(1);
                if self.on_time_run >= 30 && self.stride_boost > 0 {
                    self.stride_boost -= 1;
                    self.on_time_run = 0;
                }
            }
        }
        let partial_essential = matches!(&fed, Fed::Took { essential_behind: true, .. });
        if (self.stride_boost != old_boost || partial_essential)
            && playing
            && !self.blocking
            && !self.strict
            && let (Some(scope), Some(ahead)) = (scope.as_ref(), self.ahead.as_ref())
        {
            let uniform = self.tables.uniform_hour(scope.essential);
            if let Some(anchor) = uniform.or(applied.0) {
                let essential_decl = self.essential_declared(scope.essential);
                let moving_list = moving_columns(moving);
                ahead.follow(self.tables.reader().revision(), self.tables.line().id, anchor, self.effective_stride(), &essential_decl, &moving_list, uniform.is_none());
            }
        }
        Ok(fed)
    }

    fn essential_declared(&self, essential: &BTreeSet<usize>) -> BTreeMap<usize, Read> {
        self.declared.iter().filter(|&(table, _)| essential.contains(table)).map(|(&table, read)| (table, read.clone())).collect()
    }

    fn has_deferred_budget(&self, scope: &Scope<'_>, deadline: Option<Instant>) -> bool {
        !scope.deferred.is_empty() && self.deferred_cooldown == 0 && deadline.is_none_or(|until| Instant::now() + DEFERRED_MARGIN < until)
    }

    #[expect(clippy::too_many_arguments, reason = "deferred catch-up updates the same frame step lists under the caller's deadline")]
    fn catch_up_deferred(
        &mut self,
        head: Hour,
        deadline: Option<Instant>,
        mirrors: &mut Arc<Mirrors>,
        notes: &mut dyn Notes,
        scope: &Scope<'_>,
        steps: &mut Vec<Arc<Step>>,
        reset: &mut BTreeSet<usize>,
        widened: &mut BTreeSet<usize>,
        behind: &mut BTreeSet<usize>,
    ) {
        if !self.has_deferred_budget(scope, deadline) {
            if self.deferred_cooldown > 0 {
                self.deferred_cooldown -= 1;
            }
            return;
        }
        let stride = self.effective_stride();
        let cap = Instant::now() + DEFERRED_BUDGET;
        let deferred_deadline = Some(deadline.map_or(cap, |until| until.min(cap)));
        self.tables.lend(mirrors);
        let extra = self.tables.advance_with(head, &self.generation, deferred_deadline, notes, Some(scope.deferred), &[], false);
        self.tables.lend(mirrors);
        match extra {
            Ok(Moved::Step { step, reset: extra_reset, widened: extra_widened, behind: next_behind, .. }) => {
                steps.push(step);
                reset.extend(extra_reset);
                widened.extend(extra_widened);
                *behind = next_behind;
                if stride > 1 || scope.deferred.iter().any(|table| behind.contains(table)) {
                    self.deferred_cooldown = DEFERRED_COOLDOWN;
                }
            }
            Ok(Moved::Same) => {
                *behind = self.tables.behind();
                if stride > 1 {
                    self.deferred_cooldown = DEFERRED_COOLDOWN;
                }
            }
            Ok(Moved::Whole { behind: next_behind }) => {
                *behind = next_behind;
                self.deferred_cooldown = DEFERRED_COOLDOWN;
            }
            Err(_) => self.deferred_cooldown = DEFERRED_COOLDOWN,
        }
    }

    fn fed(&mut self, head: Hour, applied: (Option<Hour>, u64), mirrors: &mut Arc<Mirrors>, notes: &mut dyn Notes, moving: Option<Moving<'_>>, scope: Option<Scope<'_>>) -> Result<Fed, String> {
        let (shown, epoch) = applied;
        let (decided, held) = self.clock.state(Instant::now());
        let mut head = match held {
            Some(sought) if sought > head => return Ok(Fed::Nothing),
            Some(sought) => sought,
            None => head,
        };
        let sought = held.is_some() || decided != epoch;
        let playing = self.clock.live_playing();
        let scope = scope.filter(|_| (!sought || playing) && !self.blocking && !self.strict && shown.is_some());
        let stride = if sought {
            self.jump_target = Some(head);
            if let Some(ahead) = &self.ahead {
                ahead.pause();
            }
            self.clock.stride()
        } else {
            self.jump_target = None;
            let stride = self.effective_stride();
            if scope.is_some() && self.ahead.is_some() {
                let (first, last) = self.clock.range();
                if stride > 1 && head < last {
                    let slot = super::ahead::on_grid(head, stride).max(first);
                    if shown.is_none_or(|prev| slot >= prev) {
                        head = slot;
                    }
                }
            }
            stride
        };
        let deadline = (!self.blocking && !self.strict && shown.is_some_and(|shown| playing || shown != head))
            .then(|| Instant::now() + viewer_runtime::simulation_rate::interval());
        let moving_list = moving_columns(moving);
        if !sought && shown == Some(head) {
            if self.tables.hour() == Some(head) {
                if playing
                    && let (Some(scope), Some(ahead)) = (scope.as_ref(), self.ahead.as_ref())
                {
                    let essential_decl = self.essential_declared(scope.essential);
                    ahead.follow(self.tables.reader().revision(), self.tables.line().id, head, stride, &essential_decl, &moving_list, false);
                }
                return Ok(Fed::Nothing);
            }
            if let Some(scope) = scope.as_ref() {
                let behind_now = self.tables.behind();
                let essential_ready = self.tables.read_hour() == Some(head) && !scope.essential.iter().any(|table| behind_now.contains(table));
                let deferred_pending = scope.deferred.iter().any(|table| behind_now.contains(table));
                if essential_ready && (!deferred_pending || !self.has_deferred_budget(scope, deadline)) {
                    if self.deferred_cooldown > 0 {
                        self.deferred_cooldown -= 1;
                    }
                    if playing && let Some(ahead) = self.ahead.as_ref() {
                        let essential_decl = self.essential_declared(scope.essential);
                        ahead.follow(self.tables.reader().revision(), self.tables.line().id, head, stride, &essential_decl, &moving_list, false);
                    }
                    return Ok(Fed::Nothing);
                }
            }
        }
        let can_use_ahead = !sought
            && playing
            && scope.is_some()
            && shown.is_some_and(|from| from < head)
            && self.ahead.is_some();
        if can_use_ahead {
            if let Some(engaged) = self.engaged.as_ref().filter(|_| self.engaged_at != Some(head)) {
                match engaged.fill(self.tables.reader(), self.tables.line(), self.branch, head, &self.generation, deadline) {
                    Ok(()) => self.engaged_at = Some(head),
                    Err(Unread::NotReady) => {
                        return Ok(Fed::Late);
                    }
                    Err(unread) => return Err(unreadable(head, &unread)),
                }
            }
            if let (Some(scope), Some(from), Some(ahead)) = (scope.as_ref(), shown.filter(|&from| from < head), self.ahead.as_ref()) {
                let require_snapshot = self.tables.uniform_hour(scope.essential) != Some(from);
                let essential_decl = self.essential_declared(scope.essential);
                let (rev, line_id) = (self.tables.reader().revision(), self.tables.line().id);
                if let Some(prepared) = ahead.take(rev, line_id, from, head, stride, &essential_decl, &moving_list, require_snapshot, deadline) {
                    let mut steps = Vec::with_capacity(prepared.len() + 1);
                    let mut reset = BTreeSet::new();
                    let mut moved = MovedHours::default();
                    let mut missing_moved = false;
                    self.tables.lend(mirrors);
                    for item in prepared {
                        self.tables.apply_prepared(item.to, &item.step, item.resets, notes, &item.tables);
                        reset.extend(item.reset_indices);
                        match item.moved {
                            Some(part) => moved.extend(&part),
                            None => missing_moved = true,
                        }
                        steps.push(item.step);
                    }
                    let mut behind = self.tables.behind();
                    self.tables.lend(mirrors);
                    if missing_moved
                        && let Some((layers, reads, ready)) = moving
                        && let Ok(fallback) = super::at_hour::moves_between(layers, reads, ready, &self.tables, from, head, &self.generation, deadline)
                    {
                        moved = fallback;
                    }
                    #[cfg(test)]
                    {
                        self.ahead_hits += 1;
                    }
                    if let Some(ahead) = self.ahead.as_ref() {
                        ahead.follow(rev, line_id, head, stride, &essential_decl, &moving_list, false);
                    }
                    let mut widened = BTreeSet::new();
                    self.catch_up_deferred(head, deadline, mirrors, notes, scope, &mut steps, &mut reset, &mut widened, &mut behind);
                    return Ok(Fed::Took {
                        steps,
                        epoch,
                        reset: Some(reset.into_iter().collect()),
                        widened: widened.into_iter().collect(),
                        moved,
                        behind: behind.into_iter().collect(),
                        essential_behind: false,
                        sought: false,
                    });
                }
            }
        }
        let only = scope.as_ref().map(|scope| scope.essential);
        self.tables.lend(mirrors);
        let (engaged_res, moved) = if let Some(engaged) = self.engaged.as_ref().filter(|_| self.engaged_at != Some(head)) {
            let reader = self.tables.reader().clone();
            let line = self.tables.line().clone();
            let branch = self.branch;
            let generation = &self.generation;
            let tables = &mut self.tables;
            std::thread::scope(|s| {
                let handle = job_priority::spawn_in(s, move || {
                    engaged.fill(&reader, &line, branch, head, generation, deadline)
                });
                let moved = tables.advance_with(head, generation, deadline, notes, only, &moving_list, sought);
                let engaged_res = handle.join().expect("engaged fill thread");
                (Some(engaged_res), moved)
            })
        } else {
            (None, self.tables.advance_with(head, &self.generation, deadline, notes, only, &moving_list, sought))
        };
        self.tables.lend(mirrors);
        if let Some(engaged_res) = engaged_res {
            match engaged_res {
                Ok(()) => self.engaged_at = Some(head),
                Err(Unread::NotReady) => {
                    return Ok(Fed::Late);
                }
                Err(unread) => return Err(unreadable(head, &unread)),
            }
        }
        #[cfg(test)]
        {
            self.sync_reads += 1;
        }
        let moved = match moved {
            Ok(Moved::Same | Moved::Step { .. }) if shown.is_none() => {
                Moved::Whole { behind: self.tables.behind() }
            }
            Ok(moved) => moved,
            Err(Unread::NotReady) => {
                return Ok(Fed::Late);
            }
            Err(unread) => return Err(unreadable(head, &unread)),
        };
        Ok(match moved {
            Moved::Same if sought => {
                let behind = self.tables.behind();
                let essential_behind = scope.as_ref().map_or(!behind.is_empty(), |scope| behind.iter().any(|table| scope.essential.contains(table)));
                let next_epoch = if essential_behind { epoch } else { self.clock.taken(decided, held) };
                Fed::Took {
                    steps: vec![Arc::new(Step::made(next_epoch, head + 1, head, Vec::new(), Vec::new()))],
                    epoch: next_epoch,
                    reset: Some(Vec::new()),
                    widened: Vec::new(),
                    moved: MovedHours::default(),
                    behind: behind.into_iter().collect(),
                    essential_behind,
                    sought: !essential_behind,
                }
            }
            Moved::Same => {
                if let Some(scope) = scope.as_ref() {
                    if playing && let Some(ahead) = self.ahead.as_ref() {
                        let essential_decl = self.essential_declared(scope.essential);
                        ahead.follow(self.tables.reader().revision(), self.tables.line().id, head, stride, &essential_decl, &moving_list, false);
                    }
                    let mut steps = Vec::new();
                    let mut reset = BTreeSet::new();
                    let mut widened = BTreeSet::new();
                    let mut behind = self.tables.behind();
                    self.catch_up_deferred(head, deadline, mirrors, notes, scope, &mut steps, &mut reset, &mut widened, &mut behind);
                    if !steps.is_empty() {
                        return Ok(Fed::Took {
                            steps,
                            epoch,
                            reset: Some(reset.into_iter().collect()),
                            widened: widened.into_iter().collect(),
                            moved: MovedHours::default(),
                            behind: behind.into_iter().collect(),
                            essential_behind: false,
                            sought: false,
                        });
                    }
                }
                Fed::Nothing
            }
            Moved::Whole { behind } => {
                let essential_behind = scope.as_ref().map_or(!behind.is_empty(), |scope| behind.iter().any(|table| scope.essential.contains(table)));
                let same = shown == Some(head) && !sought;
                let next_epoch = if same || essential_behind { epoch } else { self.clock.taken(decided, held) };
                if !sought
                    && let (Some(scope), Some(ahead)) = (scope.as_ref().filter(|_| !essential_behind), self.ahead.as_ref())
                {
                    let essential_decl = self.essential_declared(scope.essential);
                    ahead.follow(self.tables.reader().revision(), self.tables.line().id, head, stride, &essential_decl, &moving_list, false);
                }
                Fed::Took {
                    steps: vec![Arc::new(Step::reset_at(next_epoch, head))],
                    epoch: next_epoch,
                    reset: None,
                    widened: Vec::new(),
                    moved: MovedHours::default(),
                    behind: behind.into_iter().collect(),
                    essential_behind,
                    sought: sought && !essential_behind,
                }
            }
            Moved::Step { step, mut reset, mut widened, mut behind, moved: derived, .. } => {
                let essential_behind = scope.as_ref().map_or(!behind.is_empty(), |scope| behind.iter().any(|table| scope.essential.contains(table)));
                let moved = if sought {
                    MovedHours::default()
                } else {
                    match derived {
                        Some(moved) => moved,
                        None => match (moving, shown) {
                            (Some((layers, reads, ready)), Some(from)) => match super::at_hour::moves_between(layers, reads, ready, &self.tables, from, head, &self.generation, deadline) {
                                Ok(moved) => moved,
                                Err(unread) if self.strict => return Err(unreadable(head, &unread)),
                                Err(_) => MovedHours::default(),
                            },
                            _ => MovedHours::default(),
                        },
                    }
                };
                let mut steps = vec![step];
                if !sought
                    && let Some(scope) = scope.as_ref().filter(|_| !essential_behind)
                {
                    if let Some(ahead) = self.ahead.as_ref() {
                        let essential_decl = self.essential_declared(scope.essential);
                        ahead.follow(self.tables.reader().revision(), self.tables.line().id, head, stride, &essential_decl, &moving_list, false);
                    }
                    self.catch_up_deferred(head, deadline, mirrors, notes, scope, &mut steps, &mut reset, &mut widened, &mut behind);
                }
                let next_epoch = if sought && !essential_behind { self.clock.taken(decided, held) } else { epoch };
                Fed::Took {
                    steps,
                    epoch: next_epoch,
                    reset: Some(reset.into_iter().collect()),
                    widened: widened.into_iter().collect(),
                    moved,
                    behind: behind.into_iter().collect(),
                    essential_behind,
                    sought: sought && !essential_behind,
                }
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
