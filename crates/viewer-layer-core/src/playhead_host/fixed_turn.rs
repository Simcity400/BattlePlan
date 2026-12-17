use super::{MapSide, PlaybackProducts, };
use crate::layers::{Settling, };
use replay_data::{BranchId, Hour};
use std::{
    io,
    sync::{Arc},
};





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
        if let Err(error) = stepped {
            return failed(error);
        }
        let read = ExportWait::Read { hour: ask.hour };
        if self.composing || self.superseded || !self.ready.iter().zip(&self.reads).all(|(&ready, reads)| ready || reads.is_err()) {
            return Exported::Waiting(self.unready(ask.hour, read));
        }
        if self.applied != Some(ask.hour) {
            return Exported::Waiting(vec![read]);
        }
        let mut preasked_tables = std::mem::take(&mut self.export_overlay_preasked);
        if !preasked_tables
            && self.overlay.as_deref().is_some_and(|overlay| overlay.asked())
            && self.vision_refused().is_none()
        {
            preasked_tables = self.ask_overlay_step(true, false, self.export.moved().unwrap_or_default());
        }
        if !self.makers_home() || !self.exact_for_request(ask.hour) {
            match self.settle_makers() {
                Err(error) => return failed(error),
                Ok(false) => {
                    return Exported::Waiting(self.unready(ask.hour, read));
                }
                Ok(true) => {}
            }
        }
        if let Some(next) = ask.next
            && self.export.moved.is_none()
        {
            let super::Feed::Reader(feed) = &self.feed else { return Exported::Failed(vec![NO_EXPORT.to_owned()]) };
            match feed.motion((&self.layers[..], &self.reads[..], &self.ready[..]), ask.hour, next) {
                Ok(moved) => self.export.moved = Some(Arc::new(moved)),
                Err(why) => return Exported::Failed(vec![why]),
            }
        }
        if preasked_tables
            && self.overlay.as_deref().is_some_and(|overlay| overlay.offered_tables_stale(self.layer_parts(), self.branch))
        {
            preasked_tables = false;
        }
        match self.overlay_whole(ask.hour, preasked_tables) {
            Err(error) => return failed(error),
            Ok(false) => {
                return Exported::Waiting(vec![ExportWait::Overlay { hour: ask.hour }]);
            }
            Ok(true) => {}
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
