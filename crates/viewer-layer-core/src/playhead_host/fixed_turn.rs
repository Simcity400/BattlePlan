use super::{LayerParts, MapSide, OverlayStep, PlaybackProducts, hand_naval, reads_held};
use crate::layers::{Installs, Settling, Upstream, UploadReceipt};
use replay_data::{BranchId, Hour};
use std::{
    collections::{BTreeMap, VecDeque},
    io,
    sync::{Arc, atomic::Ordering},
};
use viewer_runtime::frame_budget::{TurnAllowance, begin_fixed};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LayerAllowanceOverride {
    pub builds: Option<u32>,
    pub installs: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForcedExtraUnit {
    pub lane: String,
    pub extra: u64,
}

#[derive(Clone, Debug)]
pub struct FixedTurnRequest {
    pub frame: u64,
    pub branch: BranchId,
    pub generation: u64,
    pub requested_hour: Hour,
    pub paused: bool,
    pub max_lag_hours: i32,
    pub allowance: TurnAllowance,
    pub layer_overrides: BTreeMap<String, LayerAllowanceOverride>,
    pub required_layers: Vec<String>,
    pub require_overlay: bool,
    pub forced_extra_units: Vec<ForcedExtraUnit>,
}

impl FixedTurnRequest {
    pub fn playing(frame: u64, branch: BranchId, generation: u64, requested_hour: Hour, required_layers: Vec<String>) -> Self {
        Self {
            frame,
            branch,
            generation,
            requested_hour,
            paused: false,
            max_lag_hours: 24,
            allowance: TurnAllowance::DEFAULT_SHORT_FIXTURE,
            layer_overrides: BTreeMap::new(),
            required_layers,
            require_overlay: true,
            forced_extra_units: Vec::new(),
        }
    }

    pub fn paused(frame: u64, branch: BranchId, generation: u64, requested_hour: Hour, required_layers: Vec<String>) -> Self {
        Self {
            paused: true,
            max_lag_hours: 0,
            ..Self::playing(frame, branch, generation, requested_hour, required_layers)
        }
    }

    fn layer_build_allowance(&self, name: &str) -> u32 {
        self.layer_overrides
            .get(name)
            .and_then(|override_allowance| override_allowance.builds)
            .unwrap_or(self.allowance.layer_builds)
    }

    fn layer_install_allowance(&self, name: &str) -> u32 {
        self.layer_overrides
            .get(name)
            .and_then(|override_allowance| override_allowance.installs)
            .unwrap_or(self.allowance.layer_installs)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OverlayTurnStamp {
    pub branch: Option<BranchId>,
    pub generation: Option<u64>,
    pub installed_hour: Option<Hour>,
    pub drawn_hour: Option<Hour>,
    pub valid_from: Option<Hour>,
    pub valid_through: Option<Hour>,
    pub withheld_reason: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OverlayTurnOutcome {
    pub supported: bool,
    pub builds_admitted: u64,
    pub builds_completed: u64,
    pub builds_carried: u64,
    pub installs_admitted: u64,
    pub installs_completed: u64,
    pub installs_carried: u64,
    pub draws: u64,
    pub instances: u64,
    pub uploads: u64,
    pub upload_bytes: u64,
    pub stamp: OverlayTurnStamp,
}

impl OverlayTurnOutcome {
    pub fn not_supported() -> Self {
        Self { supported: false, ..Self::default() }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LaneTrace {
    pub lane: String,
    pub allowance: u64,
    pub admitted: u64,
    pub completed: u64,
    pub carried: u64,
    pub superseded: u64,
    pub draws: u64,
    pub instances: u64,
    pub uploads: u64,
    pub upload_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublicationStamp {
    pub name: String,
    pub is_overlay: bool,
    pub branch: Option<BranchId>,
    pub generation: Option<u64>,
    pub requested_hour: Hour,
    pub installed_hour: Option<Hour>,
    pub drawn_hour: Option<Hour>,
    pub valid_from: Option<Hour>,
    pub valid_through: Option<Hour>,
    pub lag_hours: Option<i32>,
    pub withheld_reason: Option<String>,
    pub carried: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnFailureKind {
    MissingRequiredPicture,
    CrossBranch,
    StaleGeneration,
    FutureOnly,
    CarriedLayer,
    LayerLagExceeded,
    StaleOverlay,
    AllowanceExceeded,
}

impl TurnFailureKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MissingRequiredPicture => "missing_required_picture",
            Self::CrossBranch => "cross_branch",
            Self::StaleGeneration => "stale_generation",
            Self::FutureOnly => "future_only",
            Self::CarriedLayer => "carried_layer",
            Self::LayerLagExceeded => "layer_lag_exceeded",
            Self::StaleOverlay => "stale_overlay",
            Self::AllowanceExceeded => "allowance_exceeded",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnFailure {
    pub kind: TurnFailureKind,
    pub frame: u64,
    pub name: String,
    pub branch: Option<BranchId>,
    pub requested_hour: Hour,
    pub installed_hour: Option<Hour>,
    pub drawn_hour: Option<Hour>,
    pub lag_hours: Option<i32>,
    pub allowance: u64,
    pub admitted: u64,
    pub carried: u64,
    pub withheld_reason: Option<String>,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FixedTurnTrace {
    pub frame: u64,
    pub branch: BranchId,
    pub generation: u64,
    pub requested_hour: Hour,
    pub queue_head: Option<Hour>,
    pub last_step: Option<Hour>,
    pub replay: LaneTrace,
    pub compose: LaneTrace,
    pub layers: Vec<LaneTrace>,
    pub layer_installs: Vec<LaneTrace>,
    pub overlay: LaneTrace,
    pub overlay_install: LaneTrace,
    pub layer_stamps: Vec<PublicationStamp>,
    pub overlay_stamp: Option<PublicationStamp>,
    pub worst_layer_lag_hours: Option<i32>,
    pub worst_overlay_lag_hours: Option<i32>,
    pub worst_offending: Option<String>,
    pub total_draws: u64,
    pub total_instances: u64,
    pub total_uploads: u64,
    pub total_upload_bytes: u64,
    pub failures: Vec<TurnFailure>,
}

#[derive(Default)]
pub(super) struct FixedTurnState {
    compose_queue: VecDeque<usize>,
    compose_epoch: u64,
    settled_hour: Vec<Option<Hour>>,
    settled_valid_from: Vec<Option<Hour>>,
    installed_hour: Vec<Option<Hour>>,
    installed_valid_from: Vec<Option<Hour>>,
    generation: Vec<Option<u64>>,
    branch: Vec<Option<BranchId>>,
    overlay_outcome: Option<OverlayTurnOutcome>,
}

impl FixedTurnState {
    fn ensure_len(&mut self, len: usize) {
        if self.settled_hour.len() < len {
            self.settled_hour.resize(len, None);
            self.settled_valid_from.resize(len, None);
            self.installed_hour.resize(len, None);
            self.installed_valid_from.resize(len, None);
            self.generation.resize(len, None);
            self.branch.resize(len, None);
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct StampExpectation {
    pub frame: u64,
    pub branch: BranchId,
    pub generation: u64,
    pub requested_hour: Hour,
    pub max_lag_hours: i32,
    pub allowance: u64,
    pub admitted: u64,
}

pub fn evaluate_stamp(
    expected: StampExpectation,
    mut stamp: PublicationStamp,
    failures: &mut Vec<TurnFailure>,
) -> PublicationStamp {
    let StampExpectation {
        frame,
        branch: requested_branch,
        generation: requested_generation,
        requested_hour,
        max_lag_hours,
        allowance,
        admitted,
    } = expected;
    let Some(drawn_hour) = stamp.drawn_hour else {
        failures.push(TurnFailure {
            kind: TurnFailureKind::MissingRequiredPicture,
            frame,
            name: stamp.name.clone(),
            branch: stamp.branch,
            requested_hour,
            installed_hour: stamp.installed_hour,
            drawn_hour: None,
            lag_hours: None,
            allowance,
            admitted,
            carried: stamp.carried,
            withheld_reason: stamp.withheld_reason.clone(),
            detail: format!(
                "required {} stamp is absent at frame {frame} hour {requested_hour}",
                if stamp.is_overlay { "overlay" } else { "layer" }
            ),
        });
        return stamp;
    };

    if stamp.branch != Some(requested_branch) {
        failures.push(TurnFailure {
            kind: TurnFailureKind::CrossBranch,
            frame,
            name: stamp.name.clone(),
            branch: stamp.branch,
            requested_hour,
            installed_hour: stamp.installed_hour,
            drawn_hour: Some(drawn_hour),
            lag_hours: None,
            allowance,
            admitted,
            carried: stamp.carried,
            withheld_reason: stamp.withheld_reason.clone(),
            detail: format!(
                "{} published branch {:?} instead of requested branch {requested_branch}",
                stamp.name, stamp.branch
            ),
        });
    }

    if stamp.generation != Some(requested_generation) {
        failures.push(TurnFailure {
            kind: TurnFailureKind::StaleGeneration,
            frame,
            name: stamp.name.clone(),
            branch: stamp.branch,
            requested_hour,
            installed_hour: stamp.installed_hour,
            drawn_hour: Some(drawn_hour),
            lag_hours: None,
            allowance,
            admitted,
            carried: stamp.carried,
            withheld_reason: stamp.withheld_reason.clone(),
            detail: format!(
                "{} published generation {:?} instead of requested generation {requested_generation}",
                stamp.name, stamp.generation
            ),
        });
    }

    let valid_from = stamp.valid_from.unwrap_or(drawn_hour);
    let valid_through = stamp.valid_through.unwrap_or(drawn_hour);
    if valid_from > requested_hour {
        failures.push(TurnFailure {
            kind: TurnFailureKind::FutureOnly,
            frame,
            name: stamp.name.clone(),
            branch: stamp.branch,
            requested_hour,
            installed_hour: stamp.installed_hour,
            drawn_hour: Some(drawn_hour),
            lag_hours: None,
            allowance,
            admitted,
            carried: stamp.carried,
            withheld_reason: stamp.withheld_reason.clone(),
            detail: format!(
                "{} published future-only interval [{valid_from}, {valid_through}] for requested hour {requested_hour}",
                stamp.name
            ),
        });
        return stamp;
    }

    let proven_hour = if requested_hour >= valid_from && requested_hour <= valid_through {
        requested_hour
    } else {
        drawn_hour.min(requested_hour)
    };
    let lag = requested_hour.saturating_sub(proven_hour).max(0);
    stamp.lag_hours = Some(lag);

    if stamp.carried > 0 {
        let kind = if stamp.is_overlay {
            TurnFailureKind::StaleOverlay
        } else {
            TurnFailureKind::CarriedLayer
        };
        failures.push(TurnFailure {
            kind,
            frame,
            name: stamp.name.clone(),
            branch: stamp.branch,
            requested_hour,
            installed_hour: stamp.installed_hour,
            drawn_hour: Some(drawn_hour),
            lag_hours: Some(lag),
            allowance,
            admitted,
            carried: stamp.carried,
            withheld_reason: stamp.withheld_reason.clone(),
            detail: format!(
                "{} carried {} work units at frame {frame} hour {requested_hour} (drawn {drawn_hour}, lag {lag} h)",
                stamp.name, stamp.carried
            ),
        });
    }

    if lag > max_lag_hours {
        let kind = if stamp.is_overlay {
            TurnFailureKind::StaleOverlay
        } else {
            TurnFailureKind::LayerLagExceeded
        };
        failures.push(TurnFailure {
            kind,
            frame,
            name: stamp.name.clone(),
            branch: stamp.branch,
            requested_hour,
            installed_hour: stamp.installed_hour,
            drawn_hour: Some(drawn_hour),
            lag_hours: Some(lag),
            allowance,
            admitted,
            carried: stamp.carried,
            withheld_reason: stamp.withheld_reason.clone(),
            detail: format!(
                "{} lagged {lag} h behind requested hour {requested_hour} (ceiling {max_lag_hours} h, drawn {drawn_hour})",
                stamp.name
            ),
        });
    }

    stamp
}

impl<P: PlaybackProducts> MapSide<P> {
    pub fn warm_up_fixed_turn(
        &mut self,
        branch: BranchId,
        generation: u64,
        hour: Hour,
        installers: &mut [Box<dyn Installs>],
        required_layers: Vec<String>,
        require_overlay: bool,
    ) -> io::Result<FixedTurnTrace> {
        let Some(entry) = self.feed.entry() else { return Err(io::Error::new(io::ErrorKind::Unsupported, super::NO_FIXED_TURN)) };
        entry.playhead.pause();
        entry.playhead.seek(hour);
        self.set_branch(branch);
        let layer_count = self.layers.len().max(1) as u32;
        let allowance = TurnAllowance {
            replay_advances: 64,
            compose_steps: layer_count,
            layer_builds: 1,
            layer_installs: 1,
            overlay_builds: 1,
            overlay_installs: 1,
            actor_candidate_visits: usize::MAX,
            layer_entity_limit: None,
        };
        let mut request = FixedTurnRequest {
            frame: 0,
            branch,
            generation,
            requested_hour: hour,
            paused: true,
            max_lag_hours: 0,
            allowance,
            layer_overrides: BTreeMap::new(),
            required_layers,
            require_overlay,
            forced_extra_units: Vec::new(),
        };
        let mut last_trace = None;
        for _ in 0..8 {
            let trace = self.step_fixed_turn(&request, installers)?;
            if trace.failures.is_empty() && trace.compose.carried == 0 {
                return Ok(trace);
            }
            request.frame += 1;
            last_trace = Some(trace);
        }
        Ok(last_trace.expect("warm-up ran at least one turn"))
    }

    pub fn step_fixed_turn(
        &mut self,
        request: &FixedTurnRequest,
        installers: &mut [Box<dyn Installs>],
    ) -> io::Result<FixedTurnTrace> {
        if self.feed.entry().is_none() {
            return Err(io::Error::new(io::ErrorKind::Unsupported, super::NO_FIXED_TURN));
        }
        let _fixed_guard = begin_fixed(request.allowance);
        self.fixed_turn.ensure_len(self.layers.len());
        let was_blocking = self.feed.set_blocking(true);
        let result = self.run_fixed_turn(request, installers);
        self.feed.set_blocking(was_blocking);
        result
    }

    fn drain_consumer_up_to(&mut self, clamped: Hour, superseded: &mut u64) -> usize {
        let super::Feed::Playhead { entry, consumer, .. } = &mut self.feed else { return 0 };
        let taken = consumer.take(clamped, &mut self.taken);
        let epoch = entry.playhead.epoch();
        let before_retain = self.pending.len();
        self.pending.retain(|step| step.epoch() == epoch);
        *superseded += (before_retain - self.pending.len()) as u64;
        for step in self.taken.drain(..) {
            if step.epoch() == epoch {
                self.pending.push_back(step);
            } else {
                *superseded += 1;
            }
        }
        taken
    }

    fn wait_playhead_for_fixed_turn(&mut self, target_hour: Hour, superseded: &mut u64) -> io::Result<()> {
        let Some(entry) = self.feed.entry().map(Arc::clone) else { return Err(io::Error::new(io::ErrorKind::Unsupported, super::NO_FIXED_TURN)) };
        let clamped = entry.playhead.timeline().clamp(target_hour);
        let _ = self.whole_progress().try_recv();
        if let super::Feed::Playhead { consumer, .. } = &self.feed {
            consumer.advance(clamped);
        }
        loop {
            let _ = self.whole_progress().try_recv();
            if let Some(error) = entry.playhead.error() {
                return Err(io::Error::other(format!("The playhead stopped: {error}")));
            }
            let epoch = entry.playhead.epoch();
            let newest_reached = entry
                .playhead
                .newest()
                .is_some_and(|newest| newest >= clamped);
            let taken = self.drain_consumer_up_to(clamped, superseded);
            let has_pending = self
                .pending
                .iter()
                .any(|step| step.epoch() == epoch && step.last() >= clamped);
            let applied_reached = self.epoch == epoch && self.applied.is_some_and(|applied| applied >= clamped);
            if has_pending || newest_reached || applied_reached {
                return Ok(());
            }
            if taken > 0 {
                entry.playhead.wake_waiters();
                continue;
            }
            self.whole_progress()
                .recv()
                .map_err(|_| io::Error::other("The playhead progress channel closed"))?;
        }
    }

    fn run_fixed_turn(
        &mut self,
        request: &FixedTurnRequest,
        installers: &mut [Box<dyn Installs>],
    ) -> io::Result<FixedTurnTrace> {
        self.allow_lag = false;
        self.at_playing_end = false;
        self.frame += 1;
        let mut frame = super::Frame {
            made: self.frame,
            head: request.requested_hour,
            layers: vec![super::LayerFrame::default(); self.names.len()],
            ..super::Frame::default()
        };

        let mut replay = LaneTrace {
            lane: "replay".to_owned(),
            allowance: u64::from(request.allowance.replay_advances),
            ..LaneTrace::default()
        };

        let applied_before = self.applied;
        self.wait_playhead_for_fixed_turn(request.requested_hour, &mut replay.superseded)?;

        let mut compose_needed = vec![false; self.layers.len()];
        let mut admitted_steps = Vec::new();
        let mut remaining_steps = VecDeque::with_capacity(self.pending.len());
        let mut hit_reset = false;
        while let Some(step) = self.pending.pop_front() {
            if step.last() > request.requested_hour || hit_reset || admitted_steps.len() as u32 >= request.allowance.replay_advances {
                remaining_steps.push_back(step);
                continue;
            }
            let is_reset = step.reset();
            self.take_step(&step, &mut frame, &mut compose_needed);
            admitted_steps.push(step);
            replay.admitted += 1;
            replay.completed += 1;
            if is_reset {
                hit_reset = true;
            }
        }
        self.pending = remaining_steps;
        replay.carried = self
            .pending
            .iter()
            .filter(|step| step.last() <= request.requested_hour)
            .count() as u64;

        for (wanted, &again) in compose_needed.iter_mut().zip(&self.recompose) {
            *wanted |= again;
        }
        if self.applied.is_some() {
            for (at, wanted) in compose_needed.iter_mut().enumerate() {
                *wanted |= !self.ready[at] && self.reads[at].is_ok();
            }
        }
        for at in 0..compose_needed.len() {
            if self.reads[at].is_ok() && self.upstream[at].iter().any(|&before| compose_needed[before]) {
                compose_needed[at] = true;
            }
        }

        let mut compose = LaneTrace {
            lane: "compose".to_owned(),
            allowance: u64::from(request.allowance.compose_steps),
            ..LaneTrace::default()
        };
        if self.fixed_turn.compose_epoch != self.epoch {
            compose.superseded += self.fixed_turn.compose_queue.len() as u64;
            self.fixed_turn.compose_queue.clear();
            self.fixed_turn.compose_epoch = self.epoch;
        }
        for (at, &wanted) in compose_needed.iter().enumerate() {
            if wanted && self.reads[at].is_ok() && !self.fixed_turn.compose_queue.contains(&at) {
                self.fixed_turn.compose_queue.push_back(at);
            }
        }
        let mut composed_this_turn = vec![false; self.layers.len()];
        let mut deferred_compose = VecDeque::new();
        while let Some(at) = self.fixed_turn.compose_queue.pop_front() {
            if compose.admitted >= compose.allowance {
                deferred_compose.push_back(at);
                continue;
            }
            let upstream_ready = self.upstream[at].iter().all(|&upper| self.ready[upper]);
            let mirrors_ready = self.mirrors.as_deref().is_some_and(|mirrors| {
                self.declared_each[at]
                    .as_ref()
                    .is_some_and(|(tables, _)| reads_held(mirrors, tables))
            });
            if !upstream_ready || !mirrors_ready {
                deferred_compose.push_back(at);
                continue;
            }
            let mirrors = self.mirrors.as_deref().expect("mirrors are home in fixed turn");
            let (before, rest) = self.layers.split_at_mut(at);
            let result = rest[0].compose_with(mirrors, &Upstream::new(before));
            self.recompose[at] = false;
            self.fresh.resize(self.layers.len(), false);
            self.offered.resize(self.layers.len(), None);
            self.fresh[at] = false;
            self.offered[at] = None;
            compose.admitted += 1;
            match result {
                Ok(()) => {
                    self.ready[at] = true;
                    composed_this_turn[at] = true;
                    compose.completed += 1;
                    self.fixed_turn.settled_hour[at] = self.applied;
                    self.fixed_turn.settled_valid_from[at] = self.applied;
                    self.fixed_turn.branch[at] = self.branch;
                    self.fixed_turn.generation[at] = Some(request.generation);
                }
                Err(error) => {
                    self.reads[at] = Err(error.to_string());
                }
            }
        }
        self.fixed_turn.compose_queue = deferred_compose;
        compose.carried = self.fixed_turn.compose_queue.len() as u64;

        let mut layer_traces = Vec::with_capacity(self.layers.len());
        let mut dated = vec![false; self.layers.len()];
        let applied_now = self.applied;
        let composed_gen = self.composed.load(Ordering::Acquire);
        self.clear.resize(self.layers.len(), false);
        for (layer, clear) in self.layers.iter_mut().zip(&mut self.clear) {
            if std::mem::take(clear) {
                layer.clear_changed();
            }
        }
        let mut settled_flags = vec![false; self.layers.len()];
        self.offered.resize(self.layers.len(), None);
        self.resteps.resize(self.layers.len(), 0);
        let mut handed = Vec::new();
        for at in 0..self.layers.len() {
            let name = self.names[at];
            let build_allowance = request.layer_build_allowance(name);
            let mut trace = LaneTrace {
                lane: format!("layer:{name}"),
                allowance: u64::from(build_allowance),
                ..LaneTrace::default()
            };
            if self.reads[at].is_err() {
                layer_traces.push(trace);
                continue;
            }
            if !self.ready[at] {
                trace.carried = u64::from(self.fixed_turn.compose_queue.contains(&at));
                layer_traces.push(trace);
                continue;
            }
            let mirrors = self.mirrors.as_deref().expect("mirrors are home in fixed turn");
            let (before, rest) = self.layers.split_at_mut(at);
            let (layer, upstream) = (&mut rest[0], Upstream::new(before));
            let timed = layer.timed();
            if !composed_this_turn[at] {
                for step in &admitted_steps {
                    layer.apply_with(step, mirrors, &upstream);
                }
                if layer.wants_ahead() && applied_now.is_some() {
                    let restep = admitted_steps.iter().map(|step| step.restep()).max().unwrap_or(0);
                    if restep > self.resteps[at] {
                        if self.offered[at].is_some_and(|offered| applied_now.is_none_or(|applied| offered > applied)) {
                            layer.void_ahead(mirrors, applied_before);
                            self.offered[at] = applied_before;
                        }
                        self.resteps[at] = restep;
                    }
                    let reads = self.reads[at].as_ref().expect("a drawn layer reads its tables");
                    super::offer(&admitted_steps, &[], self.epoch, reads, &mut self.offered[at], &mut handed);
                    if !handed.is_empty() {
                        layer.ahead(&handed);
                        handed.clear();
                    }
                }
            }
            let had_work = composed_this_turn[at]
                || !admitted_steps.is_empty()
                || layer.carried().entities > 0
                || !layer.uploaded();
            if build_allowance > 0 {
                let joined = if timed {
                    layer.settle_with(mirrors, &upstream, Settling::Whole)?;
                    dated[at] = applied_now.is_some();
                    false
                } else {
                    let asks = layer.ask(mirrors, &upstream)?;
                    if asks {
                        layer.join(mirrors, &upstream, Settling::Whole)?;
                    } else {
                        layer.settle_with(mirrors, &upstream, Settling::Whole)?;
                    }
                    asks
                };
                let _ = joined;
                layer.stage()?;
                settled_flags[at] = true;
                trace.admitted = 1;
                let carried_entities = layer.carried().entities as u64;
                trace.carried = carried_entities;
                if carried_entities == 0 {
                    trace.completed = 1;
                    let prev_settled = self.fixed_turn.settled_hour[at];
                    self.fixed_turn.settled_hour[at] = applied_now.or(prev_settled);
                    if prev_settled.is_none() || had_work {
                        self.fixed_turn.settled_valid_from[at] = applied_now.or(self.fixed_turn.settled_valid_from[at]);
                    }
                    self.fixed_turn.branch[at] = self.branch;
                    self.fixed_turn.generation[at] = Some(request.generation);
                }
                if name == "vision" {
                    let shown = layer.any().downcast_ref::<crate::vision::Vision>();
                    drop(self.vision.shown(shown, applied_now, true, false));
                }
            } else {
                trace.carried = (layer.carried().entities.max(usize::from(had_work))) as u64;
            }
            layer_traces.push(trace);
        }

        if let Some(hour) = applied_now.filter(|_| dated.contains(&true)) {
            hand_naval(&self.names, &mut self.layers, &self.reads, &self.ready);
            for at in (0..self.layers.len()).filter(|&at| dated[at]) {
                self.layers[at].timed_at(hour, composed_gen)?;
            }
        }
        for upper in 0..self.layers.len() {
            let drawn = |at: usize| self.reads[at].is_ok() && self.ready[at];
            self.clear[upper] = (0..self.layers.len())
                .filter(|&at| drawn(at) && self.upstream[at].contains(&upper))
                .all(|at| settled_flags[at]);
        }

        let mut overlay_trace = LaneTrace {
            lane: "overlay:build".to_owned(),
            allowance: u64::from(request.allowance.overlay_builds),
            ..LaneTrace::default()
        };
        let mut overlay_install_trace = LaneTrace {
            lane: "overlay:install".to_owned(),
            allowance: u64::from(request.allowance.overlay_installs),
            ..LaneTrace::default()
        };
        if self.overlay.is_some() {
            let layers = LayerParts {
                names: &self.names,
                reads: &self.reads,
                ready: &self.ready,
                mirrors: self.mirrors.as_deref(),
                layers: &self.layers,
                composing: false,
                superseded: false,
            };
            let step = OverlayStep {
                layers,
                views: &self.views,
                applied: self.applied,
                branch: self.branch,
                seek: request.generation,
                playing: !request.paused,
                may_lag_target: self.orders_policy.may_lag(),
                perspective: &self.view.perspective,
                vision: &mut self.vision,
            };
            let outcome = self
                .overlay
                .as_deref_mut()
                .expect("overlay present")
                .fixed_turn_step(
                    step,
                    request.allowance.overlay_builds,
                    request.allowance.overlay_installs,
                );
            if outcome.supported {
                overlay_trace.admitted = outcome.builds_admitted;
                overlay_trace.completed = outcome.builds_completed;
                overlay_trace.carried = outcome.builds_carried;
                overlay_install_trace.admitted = outcome.installs_admitted;
                overlay_install_trace.completed = outcome.installs_completed;
                overlay_install_trace.carried = outcome.installs_carried;
                overlay_install_trace.draws = outcome.draws;
                overlay_install_trace.instances = outcome.instances;
                overlay_install_trace.uploads = outcome.uploads;
                overlay_install_trace.upload_bytes = outcome.upload_bytes;
                self.fixed_turn.overlay_outcome = Some(outcome);
            }
        }

        let mut install_traces = Vec::with_capacity(self.layers.len());
        for at in 0..self.layers.len() {
            let name = self.names[at];
            let install_allowance = request.layer_install_allowance(name);
            let mut trace = LaneTrace {
                lane: format!("install:{name}"),
                allowance: u64::from(install_allowance),
                ..LaneTrace::default()
            };
            if !(self.reads[at].is_ok() && self.ready[at]) {
                install_traces.push(trace);
                continue;
            }
            let installer_pos = installers.iter().position(|installer| installer.name() == name);
            if install_allowance > 0 {
                let receipt: UploadReceipt = match installer_pos {
                    Some(pos) => installers[pos].install_counted(Some(request.requested_hour), composed_gen)?,
                    None => self.layers[at].upload_counted()?,
                };
                trace.admitted = 1;
                trace.uploads = receipt.uploads;
                trace.upload_bytes = receipt.bytes;
                trace.draws = receipt.draws;
                trace.instances = receipt.instances;
                let still_carried = receipt.carried
                    || installer_pos.is_some_and(|pos| installers[pos].owes())
                    || (installer_pos.is_none() && !self.layers[at].uploaded());
                if still_carried {
                    trace.carried = 1;
                } else {
                    trace.completed = 1;
                    let installed = match installer_pos {
                        Some(pos) => installers[pos].shown(),
                        None => self.fixed_turn.settled_hour[at],
                    };
                    if installed.is_some() {
                        self.fixed_turn.installed_hour[at] = installed;
                        self.fixed_turn.installed_valid_from[at] = self.fixed_turn.settled_valid_from[at].or(installed);
                    }
                }
            } else {
                trace.carried = 1;
            }
            install_traces.push(trace);
        }

        self.update_shown();
        for at in 0..self.layers.len() {
            if let Some(installed) = self.fixed_turn.installed_hour[at] {
                if self.shown.len() <= at {
                    self.shown.resize(at + 1, None);
                }
                self.shown[at] = Some(installed);
            }
        }

        let mut failures = Vec::new();

        for forced in &request.forced_extra_units {
            let mut matched = false;
            for trace in std::iter::once(&mut replay)
                .chain(std::iter::once(&mut compose))
                .chain(layer_traces.iter_mut())
                .chain(install_traces.iter_mut())
                .chain(std::iter::once(&mut overlay_trace))
                .chain(std::iter::once(&mut overlay_install_trace))
            {
                if trace.lane == forced.lane {
                    trace.admitted = trace.admitted.saturating_add(forced.extra);
                    matched = true;
                }
            }
            if !matched {
                failures.push(TurnFailure {
                    kind: TurnFailureKind::AllowanceExceeded,
                    frame: request.frame,
                    name: forced.lane.clone(),
                    branch: Some(request.branch),
                    requested_hour: request.requested_hour,
                    installed_hour: None,
                    drawn_hour: None,
                    lag_hours: None,
                    allowance: 0,
                    admitted: forced.extra,
                    carried: 0,
                    withheld_reason: None,
                    detail: format!("forced extra {} unit(s) on unknown lane {}", forced.extra, forced.lane),
                });
            }
        }

        for trace in std::iter::once(&replay)
            .chain(std::iter::once(&compose))
            .chain(layer_traces.iter())
            .chain(install_traces.iter())
            .chain(std::iter::once(&overlay_trace))
            .chain(std::iter::once(&overlay_install_trace))
        {
            if trace.admitted > trace.allowance {
                failures.push(TurnFailure {
                    kind: TurnFailureKind::AllowanceExceeded,
                    frame: request.frame,
                    name: trace.lane.clone(),
                    branch: Some(request.branch),
                    requested_hour: request.requested_hour,
                    installed_hour: None,
                    drawn_hour: None,
                    lag_hours: None,
                    allowance: trace.allowance,
                    admitted: trace.admitted,
                    carried: trace.carried,
                    withheld_reason: None,
                    detail: format!(
                        "lane {} admitted {} work units, exceeding fixed turn allowance {}",
                        trace.lane, trace.admitted, trace.allowance
                    ),
                });
            }
        }

        let mut layer_stamps = Vec::with_capacity(request.required_layers.len());
        let mut worst_layer_lag_hours: Option<i32> = None;
        let mut worst_offending: Option<(i32, String)> = None;

        for required in &request.required_layers {
            let pos = self.names.iter().position(|&name| name == required.as_str());
            let (raw_stamp, allowance, admitted) = match pos {
                Some(at) => {
                    let withheld_reason = self.reads[at].as_ref().err().cloned();
                    let build_carried = layer_traces[at].carried;
                    let install_carried = install_traces[at].carried;
                    let total_carried = build_carried.saturating_add(install_carried);
                    let installed = self.fixed_turn.installed_hour[at];
                    let drawn = installed;
                    let stamp = PublicationStamp {
                        name: required.clone(),
                        is_overlay: false,
                        branch: self.fixed_turn.branch[at],
                        generation: self.fixed_turn.generation[at],
                        requested_hour: request.requested_hour,
                        installed_hour: installed,
                        drawn_hour: drawn,
                        valid_from: self.fixed_turn.installed_valid_from[at].or(drawn),
                        valid_through: drawn,
                        lag_hours: None,
                        withheld_reason,
                        carried: total_carried,
                    };
                    (stamp, layer_traces[at].allowance, layer_traces[at].admitted)
                }
                None => {
                    let stamp = PublicationStamp {
                        name: required.clone(),
                        is_overlay: false,
                        branch: None,
                        generation: None,
                        requested_hour: request.requested_hour,
                        installed_hour: None,
                        drawn_hour: None,
                        valid_from: None,
                        valid_through: None,
                        lag_hours: None,
                        withheld_reason: Some(format!("required layer {required} is not registered")),
                        carried: 0,
                    };
                    (stamp, 0, 0)
                }
            };
            let evaluated = evaluate_stamp(
                StampExpectation {
                    frame: request.frame,
                    branch: request.branch,
                    generation: request.generation,
                    requested_hour: request.requested_hour,
                    max_lag_hours: request.max_lag_hours,
                    allowance,
                    admitted,
                },
                raw_stamp,
                &mut failures,
            );
            if let Some(lag) = evaluated.lag_hours {
                worst_layer_lag_hours = Some(worst_layer_lag_hours.map_or(lag, |held| held.max(lag)));
                if worst_offending.as_ref().is_none_or(|(held, _)| lag > *held) {
                    worst_offending = Some((lag, evaluated.name.clone()));
                }
            }
            layer_stamps.push(evaluated);
        }

        let mut worst_overlay_lag_hours: Option<i32> = None;
        let overlay_stamp = if request.require_overlay {
            let carried = overlay_trace.carried.saturating_add(overlay_install_trace.carried);
            let raw = match &self.fixed_turn.overlay_outcome {
                Some(outcome) if outcome.supported => PublicationStamp {
                    name: "overlay".to_owned(),
                    is_overlay: true,
                    branch: outcome.stamp.branch,
                    generation: outcome.stamp.generation,
                    requested_hour: request.requested_hour,
                    installed_hour: outcome.stamp.installed_hour,
                    drawn_hour: outcome.stamp.drawn_hour,
                    valid_from: outcome.stamp.valid_from,
                    valid_through: outcome.stamp.valid_through,
                    lag_hours: None,
                    withheld_reason: outcome.stamp.withheld_reason.clone(),
                    carried,
                },
                _ => PublicationStamp {
                    name: "overlay".to_owned(),
                    is_overlay: true,
                    branch: None,
                    generation: None,
                    requested_hour: request.requested_hour,
                    installed_hour: None,
                    drawn_hour: None,
                    valid_from: None,
                    valid_through: None,
                    lag_hours: None,
                    withheld_reason: Some("overlay did not publish a fixed-turn stamp".to_owned()),
                    carried,
                },
            };
            let evaluated = evaluate_stamp(
                StampExpectation {
                    frame: request.frame,
                    branch: request.branch,
                    generation: request.generation,
                    requested_hour: request.requested_hour,
                    max_lag_hours: request.max_lag_hours,
                    allowance: overlay_trace.allowance,
                    admitted: overlay_trace.admitted,
                },
                raw,
                &mut failures,
            );
            if let Some(lag) = evaluated.lag_hours {
                worst_overlay_lag_hours = Some(lag);
                if worst_offending.as_ref().is_none_or(|(held, _)| lag > *held) {
                    worst_offending = Some((lag, evaluated.name.clone()));
                }
            }
            Some(evaluated)
        } else {
            None
        };

        let total_draws = install_traces.iter().map(|trace| trace.draws).sum::<u64>()
            + overlay_install_trace.draws;
        let total_instances = install_traces.iter().map(|trace| trace.instances).sum::<u64>()
            + overlay_install_trace.instances;
        let total_uploads = install_traces.iter().map(|trace| trace.uploads).sum::<u64>()
            + overlay_install_trace.uploads;
        let total_upload_bytes = install_traces.iter().map(|trace| trace.upload_bytes).sum::<u64>()
            + overlay_install_trace.upload_bytes;

        frame.drawn = self.drawn;
        frame.oldest = self.oldest;
        self.last = frame;

        Ok(FixedTurnTrace {
            frame: request.frame,
            branch: request.branch,
            generation: request.generation,
            requested_hour: request.requested_hour,
            queue_head: self.pending.front().map(|step| step.last()),
            last_step: self.applied,
            replay,
            compose,
            layers: layer_traces,
            layer_installs: install_traces,
            overlay: overlay_trace,
            overlay_install: overlay_install_trace,
            layer_stamps,
            overlay_stamp,
            worst_layer_lag_hours,
            worst_overlay_lag_hours,
            worst_offending: worst_offending.map(|(_, name)| name),
            total_draws,
            total_instances,
            total_uploads,
            total_upload_bytes,
            failures,
        })
    }
}

pub const NO_EXPORT: &str = "The map exports only a recording in the new format";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExportAsk {
    pub generation: u64,
    pub hour: Hour,
    pub next: Option<Hour>,
    pub reset: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExportWait {
    Read { hour: Hour },
    Layer { name: &'static str, hour: Hour },
    Overlay { hour: Hour },
    Painted { name: String, kind: TurnFailureKind },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportAbsence {
    Gap { first: Hour, last: Hour },
    Outside { first: Hour, last: Hour },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportStamp {
    pub generation: u64,
    pub epoch: u64,
    pub hour: Hour,
    pub next: Option<Hour>,
    pub moved_units: Option<usize>,
    pub stamps: Vec<PublicationStamp>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Exported {
    Ready(ExportStamp),
    Waiting(Vec<ExportWait>),
    Absent(ExportAbsence),
    Failed(Vec<String>),
    Cancelled,
}

#[derive(Default)]
pub(super) struct Exporting {
    asked: Option<ExportAsk>,
    generations: Vec<(u64, u64)>,
    moved: Option<Arc<viewer_unit_reads::counter_move::MovedHours>>,
}

impl Exporting {
    pub(super) fn moved(&self) -> Option<Arc<viewer_unit_reads::counter_move::MovedHours>> {
        self.moved.clone()
    }

    fn generation_of(&self, epoch: u64) -> Option<u64> {
        self.generations.iter().rev().find(|&&(first, _)| first <= epoch).map(|&(_, generation)| generation)
    }
}

fn absence(place: recording::Place, hour: Hour) -> Result<(), Exported> {
    match place {
        recording::Place::Recorded { .. } => Ok(()),
        recording::Place::Gap(gap) => Err(Exported::Absent(ExportAbsence::Gap { first: gap.first, last: gap.last })),
        recording::Place::Outside { first, last } => Err(Exported::Absent(ExportAbsence::Outside { first, last })),
        recording::Place::Beyond { through } => Err(Exported::Failed(vec![format!("hour {hour} is beyond the last recorded hour {through}")])),
    }
}

fn failed(error: io::Error) -> Exported {
    match error.kind() {
        io::ErrorKind::Interrupted => Exported::Cancelled,
        _ => Exported::Failed(vec![error.to_string()]),
    }
}

impl<P: PlaybackProducts> MapSide<P> {
    pub fn export(&mut self, ask: ExportAsk) -> Exported {
        let super::Feed::Reader(feed) = &self.feed else { return Exported::Failed(vec![NO_EXPORT.to_owned()]) };
        if let Err(absent) = absence(feed.place(ask.hour), ask.hour) {
            return absent;
        }
        if let Some(next) = ask.next
            && !matches!(feed.place(next), recording::Place::Recorded { .. })
        {
            return Exported::Failed(vec![format!("the next pose's hour {next} is not recorded on the line")]);
        }
        if self.export.asked != Some(ask) {
            let held = self.export.asked;
            let whole = ask.reset || self.applied.is_none() || held.is_none_or(|held| held.generation != ask.generation || ask.hour < held.hour);
            let before = self.clock.epoch();
            self.anchor(ask.hour, false, 0.0, whole);
            if whole {
                if self.clock.epoch() == before
                    && let super::Feed::Reader(feed) = &self.feed
                {
                    super::Clocks::seek(&**feed.clock(), ask.hour);
                }
                let epoch = self.clock.epoch();
                self.export.generations.retain(|&(_, generation)| generation != ask.generation);
                self.export.generations.push((epoch, ask.generation));
            }
            (self.export.asked, self.export.moved) = (Some(ask), None);
        }
        let prof_t0 = std::env::var_os("BATTLEPLAN_PROFILE_LIVE").map(|_| std::time::Instant::now());
        if let Err(error) = self.continuing() {
            return failed(error);
        }
        let (was, blocked) = (self.strict(true), self.feed.set_blocking(true));
        let mut stepped = self.frame_step(ask.hour, Settling::step(), false, true, false);
        if stepped.is_ok() && self.composing {
            stepped = self.frame_step(ask.hour, Settling::step(), false, true, false);
        }
        self.feed.set_blocking(blocked);
        self.strict(was);
        let prof_t1 = prof_t0.map(|_| std::time::Instant::now());
        if let Err(error) = stepped {
            return failed(error);
        }
        let read = ExportWait::Read { hour: ask.hour };
        if self.composing || self.superseded || !self.ready.iter().zip(&self.reads).all(|(&ready, reads)| ready || reads.is_err()) {
            if let Some(t0) = prof_t0 {
                let total = t0.elapsed().as_secs_f64() * 1000.0;
                if total >= 15.0 {
                    eprintln!("[PROF export-side] {:.1}ms early=composing h={}", total, ask.hour);
                }
            }
            return Exported::Waiting(self.unready(ask.hour, read));
        }
        if self.applied != Some(ask.hour) {
            return Exported::Waiting(vec![read]);
        }
        let mut preasked_tables = std::mem::take(&mut self.export_overlay_preasked);
        let prof_pre_a = prof_t0.map(|_| std::time::Instant::now());
        if !preasked_tables
            && self.overlay.as_deref().is_some_and(|overlay| overlay.asked())
            && self.vision_refused().is_none()
        {
            preasked_tables = self.ask_overlay_step(true, false, self.export.moved().unwrap_or_default());
        }
        let prof_pre_b = prof_t0.map(|_| std::time::Instant::now());
        match self.settle_makers() {
            Err(error) => return failed(error),
            Ok(false) => {
                if let Some(t0) = prof_t0 {
                    let total = t0.elapsed().as_secs_f64() * 1000.0;
                    if total >= 15.0 {
                        eprintln!("[PROF export-side] {:.1}ms early=makers step={:.1} h={}", total, prof_t1.map_or(0.0, |t1| t1.duration_since(t0).as_secs_f64() * 1000.0), ask.hour);
                    }
                }
                return Exported::Waiting(self.unready(ask.hour, read));
            }
            Ok(true) => {}
        }
        let prof_t2 = prof_t0.map(|_| std::time::Instant::now());
        if let Some(next) = ask.next
            && self.export.moved.is_none()
        {
            let super::Feed::Reader(feed) = &self.feed else { return Exported::Failed(vec![NO_EXPORT.to_owned()]) };
            match feed.motion((&self.layers[..], &self.reads[..], &self.ready[..]), ask.hour, next) {
                Ok(moved) => self.export.moved = Some(Arc::new(moved)),
                Err(why) => return Exported::Failed(vec![why]),
            }
        }
        let prof_t3 = prof_t0.map(|_| std::time::Instant::now());
        if preasked_tables
            && self.overlay.as_deref().is_some_and(|overlay| overlay.offered_stale(self.layer_parts(), self.branch))
        {
            preasked_tables = false;
        }
        match self.overlay_whole(ask.hour, preasked_tables) {
            Err(error) => return failed(error),
            Ok(false) => {
                if let (Some(t0), Some(t1), Some(t2), Some(t3)) = (prof_t0, prof_t1, prof_t2, prof_t3) {
                    let total = t0.elapsed().as_secs_f64() * 1000.0;
                    if total >= 15.0 {
                        eprintln!(
                            "[PROF export-side] {:.1}ms early=overlay (step={:.1} makers={:.1} motion={:.1} overlay={:.1}) h={}",
                            total,
                            t1.duration_since(t0).as_secs_f64() * 1000.0,
                            t2.duration_since(t1).as_secs_f64() * 1000.0,
                            t3.duration_since(t2).as_secs_f64() * 1000.0,
                            t3.elapsed().as_secs_f64() * 1000.0,
                            ask.hour,
                        );
                    }
                }
                return Exported::Waiting(vec![ExportWait::Overlay { hour: ask.hour }]);
            }
            Ok(true) => {}
        }
        if let (Some(t0), Some(t1), Some(t2), Some(t3), Some(pa), Some(pb)) = (prof_t0, prof_t1, prof_t2, prof_t3, prof_pre_a, prof_pre_b) {
            let total = t0.elapsed().as_secs_f64() * 1000.0;
            if total >= 15.0 {
                eprintln!(
                    "[PROF export-side] {:.1}ms (step={:.1} pre={:.1}[{}] makers={:.1} motion={:.1} overlay={:.1}) h={}",
                    total,
                    t1.duration_since(t0).as_secs_f64() * 1000.0,
                    pb.duration_since(pa).as_secs_f64() * 1000.0,
                    preasked_tables,
                    t2.duration_since(pb).as_secs_f64() * 1000.0,
                    t3.duration_since(t2).as_secs_f64() * 1000.0,
                    t3.elapsed().as_secs_f64() * 1000.0,
                    ask.hour,
                );
            }
        }
        if !self.exact_for_request(ask.hour) {
            return Exported::Waiting(self.unready(ask.hour, read));
        }
        if !self.overlay_answers_request() {
            return Exported::Waiting(vec![ExportWait::Overlay { hour: ask.hour }]);
        }
        self.update_shown();
        self.export_check(ask)
    }

    pub fn export_check_after_paint(&mut self, ask: ExportAsk) -> Exported {
        self.update_shown();
        self.export_check(ask)
    }

    pub fn export_check(&self, ask: ExportAsk) -> Exported {
        let super::Feed::Reader(feed) = &self.feed else { return Exported::Failed(vec![NO_EXPORT.to_owned()]) };
        let expected = StampExpectation { frame: self.frame, branch: feed.branch(), generation: ask.generation, requested_hour: ask.hour, max_lag_hours: 0, allowance: 0, admitted: 0 };
        let painted = self.export.generation_of(self.drawn_epoch);
        let settled = self.on_screen().is_some_and(|on| on.settled && !on.composing);
        let stamp = |name: &str, drawn: Option<Hour>, carried: usize| PublicationStamp {
            name: name.to_owned(),
            is_overlay: false,
            branch: self.branch,
            generation: painted,
            requested_hour: ask.hour,
            installed_hour: drawn,
            drawn_hour: drawn,
            valid_from: None,
            valid_through: None,
            lag_hours: None,
            withheld_reason: None,
            carried: carried as u64,
        };
        let mut failures = Vec::new();
        let mut stamps = vec![evaluate_stamp(expected, stamp("map", self.drawn.filter(|_| settled), 0), &mut failures)];
        for at in (0..self.layers.len()).filter(|&at| self.reads[at].is_ok() && self.ready[at]) {
            let layer = &self.layers[at];
            let shown = self.shown.get(at).copied().flatten().filter(|_| layer.uploaded() && layer.made_at(ask.hour));
            stamps.push(evaluate_stamp(expected, stamp(self.names[at], shown, layer.carried().entities), &mut failures));
        }
        if !failures.is_empty() {
            return Exported::Waiting(failures.into_iter().map(|failure| ExportWait::Painted { name: failure.name, kind: failure.kind }).collect());
        }
        let moved_units = ask.next.map(|_| self.export.moved.as_deref().map_or(0, |moved| moved.divisions.len() + moved.task_forces.len()));
        Exported::Ready(ExportStamp { generation: ask.generation, epoch: self.drawn_epoch, hour: ask.hour, next: ask.next, moved_units, stamps })
    }

    fn strict(&mut self, strict: bool) -> bool {
        match &mut self.feed {
            super::Feed::Reader(feed) => feed.set_strict(strict),
            super::Feed::Playhead { .. } => false,
        }
    }

    fn unready(&self, hour: Hour, otherwise: ExportWait) -> Vec<ExportWait> {
        let waits: Vec<ExportWait> = (0..self.layers.len())
            .filter(|&at| self.reads[at].is_ok() && (!self.ready[at] || !self.layers[at].made_at(hour)))
            .map(|at| ExportWait::Layer { name: self.names[at], hour })
            .collect();
        if waits.is_empty() { vec![otherwise] } else { waits }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layers::Dirty;

    fn base_stamp(name: &str, is_overlay: bool) -> PublicationStamp {
        PublicationStamp {
            name: name.to_owned(),
            is_overlay,
            branch: Some(1),
            generation: Some(1),
            requested_hour: 264,
            installed_hour: Some(264),
            drawn_hour: Some(264),
            valid_from: Some(240),
            valid_through: Some(264),
            lag_hours: None,
            withheld_reason: None,
            carried: 0,
        }
    }

    #[test]
    fn evaluate_stamp_accepts_valid_interval_and_rejects_future_only_branch_and_generation() {
        let mut failures = Vec::new();
        let expected = StampExpectation {
            frame: 1,
            branch: 1,
            generation: 1,
            requested_hour: 264,
            max_lag_hours: 24,
            allowance: 1,
            admitted: 1,
        };
        let valid_interval = PublicationStamp {
            drawn_hour: Some(240),
            valid_from: Some(240),
            valid_through: Some(288),
            ..base_stamp("weather", false)
        };
        let ok = evaluate_stamp(expected, valid_interval, &mut failures);
        assert_eq!(ok.lag_hours, Some(0));
        assert!(failures.is_empty());

        let future_only = PublicationStamp {
            drawn_hour: Some(300),
            valid_from: Some(288),
            valid_through: Some(300),
            ..base_stamp("weather", false)
        };
        let _ = evaluate_stamp(expected, future_only, &mut failures);
        assert!(failures.iter().any(|f| f.kind == TurnFailureKind::FutureOnly));

        failures.clear();
        let bad_branch = PublicationStamp { branch: Some(2), ..base_stamp("political", false) };
        let _ = evaluate_stamp(expected, bad_branch, &mut failures);
        assert!(failures.iter().any(|f| f.kind == TurnFailureKind::CrossBranch));

        failures.clear();
        let bad_gen = PublicationStamp { generation: Some(9), ..base_stamp("overlay", true) };
        let _ = evaluate_stamp(expected, bad_gen, &mut failures);
        assert!(failures.iter().any(|f| f.kind == TurnFailureKind::StaleGeneration));

        failures.clear();
        let missing = PublicationStamp {
            drawn_hour: None,
            installed_hour: None,
            withheld_reason: Some("table withheld".to_owned()),
            ..base_stamp("intel", false)
        };
        let _ = evaluate_stamp(expected, missing, &mut failures);
        assert_eq!(failures.len(), 1);
        assert_eq!(failures[0].kind, TurnFailureKind::MissingRequiredPicture);
        assert_eq!(failures[0].withheld_reason.as_deref(), Some("table withheld"));
    }

    #[test]
    fn dirty_settle_honors_fixed_turn_entity_limit_and_carries_remainder() {
        let mut dirty = Dirty::default();
        for entity in 1..=5u32 {
            assert!(dirty.mark(entity, 1));
        }
        let guard = begin_fixed(TurnAllowance {
            layer_entity_limit: Some(2),
            ..TurnAllowance::DEFAULT_SHORT_FIXTURE
        });
        let mut first = Vec::new();
        dirty
            .settle(|entity| {
                first.push(entity);
                Ok(())
            })
            .unwrap();
        assert_eq!(first, [1, 2]);
        assert_eq!(dirty.len(), 3);
        let mut second = Vec::new();
        dirty
            .settle(|entity| {
                second.push(entity);
                Ok(())
            })
            .unwrap();
        assert_eq!(second, [3, 4]);
        assert_eq!(dirty.len(), 1);
        drop(guard);

        let mut rest = Vec::new();
        dirty
            .settle(|entity| {
                rest.push(entity);
                Ok(())
            })
            .unwrap();
        assert_eq!(rest, [5]);
        assert_eq!(dirty.len(), 0);
    }
}
