
use engagement_fold::fold::{Track, Viewer, Witness, advance_icons, continuity, read_inputs, sides_of, whole_core, witness};
use replay_data::{BranchId, Hour, rows::TableId, rows::tables};
#[cfg(test)]
use replay_frame::branches::{BranchReason, BranchStart};
use replay_frame::frame::{DecodedFrame, Tables};
use std::{
    collections::BTreeMap,
    io,
    sync::{Arc, atomic::Ordering},
};
#[cfg(test)]
use viewer_engagements::engagement_history::Covered;
use viewer_engagements::engagement_history::{
    Folded,
    History,
    ICON_KINDS,
    NAVAL,
    SOURCES,
};
#[cfg(test)]
use viewer_engagements::engagement_history::{
    CombatFlags,
    LAND,
    NAVAL_ICON,
    Provenance,
    at,
    combats,
    kept_frames,
};
use viewer_engagements::{
    engaged::{self, Continuity},
    icon_frames::{IconFold, Kept},
    naval_check::{self, ByteCheck},
};
#[cfg(test)]
use viewer_engagements::engaged::Engaged;
#[cfg(test)]
use viewer_foundation::visibility::{Relations, ZeroVisibility};
use viewer_foundation::{
    perspective::Country,
    tables::core,
};

fn viewer_with<F: Tables + ?Sized>(frame: &F, country: &Country, inputs: &Arc<engaged::Snapshot>) -> io::Result<Viewer> {
    Ok(Viewer::slot(Some(viewer_slot(frame, country, &inputs.links)?), inputs))
}

fn viewer_slot<F: Tables + ?Sized>(frame: &F, country: &Country, links: &BTreeMap<u32, u32>) -> io::Result<u32> {
    let countries = whole_core::<tables::Countries, F>(frame)?;
    let mut tags = BTreeMap::new();
    if let Some(lowest) = countries.iter().min_by_key(|c| c.canonical_slot) {
        tags.insert(lowest.canonical_slot, String::new());
    }
    if let Country::Tag(tag) = country
        && let Some(found) = countries
            .iter()
            .filter(|c| c.tag.eq_ignore_ascii_case(tag.as_bytes()))
            .min_by_key(|c| c.canonical_slot)
    {
        tags.insert(
            found.canonical_slot,
            String::from_utf8_lossy(&found.tag).into_owned(),
        );
    }
    if let Country::Slot { slot, .. } = country
        && countries.iter().any(|c| c.canonical_slot == *slot)
    {
        tags.insert(*slot, String::new());
    }
    let (slot, _) = viewer_foundation::fold_tables::viewer(frame, links, &tags, country)?;
    Ok(slot)
}

#[cfg(test)]
fn read_viewer<F: Tables + ?Sized>(frame: &F, country: &Country) -> io::Result<Viewer> {
    viewer_with(frame, country, &Arc::new(read_inputs(frame)?))
}

pub struct EngagedIndex {
    pub shared: Arc<History>,
}

impl Drop for EngagedIndex {
    fn drop(&mut self) {
        self.shared.cancelled.store(true, Ordering::Release);
    }
}

impl EngagedIndex {
    #[cfg(any(test, feature = "test-support"))]
    pub fn folded(frames: &[DecodedFrame], country: Country, load: Option<Hour>) -> Self {
        let shared = Arc::new(History::default());
        let mut pass = Pass::new(Arc::clone(&shared), country);
        for frame in frames {
            pass.fold_hour(frame.branch, frame.hour, Some(frame), load, false);
        }
        Self { shared }
    }
}

fn record(track: &Track, fold: &mut Folded, hour: Hour) {
    for (kind, (changed, ended)) in track.changed.iter().zip(&track.ended).enumerate() {
        fold.record(kind, hour, changed, ended);
    }
}

#[derive(Default)]
struct Fold {
    perspective: Track,
    last: Option<(Hour, bool)>,
    recording: Track,
    recording_last: Option<(Hour, bool)>,
    client_view: Option<(Option<u32>, u32, Arc<engaged::Snapshot>)>,
    icons: Vec<IconFold>,
    icon_changed: Vec<Vec<(u64, Option<Kept>)>>,
    recording_icons: Vec<IconFold>,
    recording_icon_changed: Vec<Vec<(u64, Option<Kept>)>>,
}

#[cfg(test)]
fn native_load(start: &BranchStart) -> Option<Hour> {
    (start.reason == BranchReason::LoadSignal && start.loaded_hour == Some(start.first_hour))
        .then_some(start.first_hour)
}

struct Pass {
    shared: Arc<History>,
    country: Country,
    folds: BTreeMap<BranchId, Fold>,
    check: ByteCheck,
    inputs: Option<Arc<engaged::Snapshot>>,
    witness: Option<Witness>,
    viewer: Option<Viewer>,
}

fn pass_tables() -> Vec<TableId> {
    engagement_fold::fold::tables()
}

impl Pass {
    fn new(shared: Arc<History>, country: Country) -> Self {
        Self {
            shared,
            country,
            folds: BTreeMap::new(),
            check: ByteCheck::default(),
            inputs: None,
            witness: None,
            viewer: None,
        }
    }

    fn publish(&self) {
        self.shared
            .check
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone_from(&self.check.summary);
    }

    #[cfg(test)]
    fn failed_block(&mut self, branch: BranchId, last_hour: Hour) {
        let fold = self.folds.entry(branch).or_default();
        fold.last = Some((last_hour, false));
        fold.recording_last = Some((last_hour, false));
        self.check.summary.failed_blocks += 1;
        self.publish();
    }

    fn fold_hour(
        &mut self,
        branch: BranchId,
        hour: Hour,
        frame: Option<&DecodedFrame>,
        load: Option<Hour>,
        restart: bool,
    ) {
        self.fold_source(branch, hour, frame, load, restart, false, false);
    }

    pub fn fold_source<F: Tables + ?Sized>(
        &mut self,
        branch: BranchId,
        hour: Hour,
        frame: Option<&F>,
        load: Option<Hour>,
        restart: bool,
        inputs_kept: bool,
        witness_kept: bool,
    ) {
        let fold = self.folds.entry(branch).or_default();
        fold.icons.resize_with(ICON_KINDS, Default::default);
        fold.icon_changed.resize_with(ICON_KINDS, Vec::new);
        fold.recording_icons
            .resize_with(ICON_KINDS, Default::default);
        fold.recording_icon_changed
            .resize_with(ICON_KINDS, Vec::new);
        let perspective_continuity = continuity(fold.last, hour, load, restart);
        let recording_continuity = continuity(fold.recording_last, hour, load, restart);
        let summary = &mut self.check.summary;
        summary.hours += 1;
        let sides = frame.zip(frame.and_then(|frame| {
            (0..SOURCES.len())
                .map(|kind| sides_of(kind, frame))
                .collect::<io::Result<Vec<_>>>()
                .ok()
        }));
        let held = self
            .inputs
            .take()
            .filter(|inputs| inputs_kept && !inputs.zero_visibility.reverse_stale_at(hour));
        let inputs = sides
            .as_ref()
            .and_then(|(frame, _)| held.or_else(|| read_inputs(*frame).ok().map(Arc::new)));
        self.inputs.clone_from(&inputs);
        let held_witness = self.witness.take().filter(|_| witness_kept);
        let witness = sides
            .as_ref()
            .filter(|_| inputs.is_some())
            .and_then(|(frame, _)| held_witness.or_else(|| witness(*frame).ok()));
        let held_viewer = self.viewer.take().filter(|viewer| {
            inputs_kept && inputs.as_ref().is_some_and(|inputs| Arc::ptr_eq(&viewer.inputs, inputs))
        });
        let viewer = held_viewer.or_else(|| {
            sides
                .as_ref()
                .zip(inputs.as_ref())
                .and_then(|((frame, _), inputs)| viewer_with(*frame, &self.country, inputs).ok())
        });
        self.viewer = viewer.as_ref().map(|viewer| Viewer::slot(viewer.slot, &viewer.inputs));
        let player = sides
            .as_ref()
            .zip(inputs.as_ref())
            .map(|((frame, _), inputs)| Viewer::recording(*frame, inputs));
        let previous_view = fold
            .client_view
            .as_ref()
            .filter(|_| recording_continuity == Continuity::Next);
        let player = player.map(|(viewer, view)| (viewer.carried(view, previous_view, recording_continuity), view));
        let identified = witness.is_some()
            && player
                .as_ref()
                .is_some_and(|(_, view)| view.is_some_and(|(slot, _)| slot.is_some()));
        match &sides {
            None => summary.unreadable_hours += 1,
            Some((_, sides)) => {
                let naval = &sides[NAVAL];
                if !naval.complete {
                    summary.incomplete_hours += 1;
                }
                if !naval.sides.is_empty() {
                    summary.naval_hours += 1;
                    if !identified {
                        summary.unidentified_hours += 1;
                    }
                }
            }
        }
        match (&sides, &player, &witness) {
            (Some((frame, sides)), Some((viewer, view)), Some(witness)) => {
                fold.recording
                    .advance(viewer, true, witness, sides.clone(), recording_continuity);
                fold.recording_last = Some((hour, true));
                fold.client_view = view.map(|(slot, raw)| (slot, raw, Arc::clone(&viewer.inputs)));
                let bytes = naval_check::recorded_bytes(frame).ok();
                advance_icons(
                    &mut fold.recording_icons,
                    &mut fold.recording_icon_changed,
                    Some((frame, &fold.recording.histories)),
                    bytes.as_ref(),
                    recording_continuity,
                );
                if identified
                    && self
                        .check
                        .compare(
                            branch,
                            hour,
                            frame,
                            &sides[NAVAL].sides,
                            &fold.recording.histories[NAVAL],
                        )
                        .is_err()
                {
                    self.check.summary.unreadable_hours += 1;
                }
            }
            _ => {
                fold.recording.forget();
                fold.recording_last = Some((hour, false));
                fold.client_view = None;
                advance_icons(
                    &mut fold.recording_icons,
                    &mut fold.recording_icon_changed,
                    None::<(&F, &[engaged::History])>,
                    None,
                    recording_continuity,
                );
            }
        }
        let slot = witness.as_ref().and_then(|_| viewer.as_ref()?.slot);
        match (sides, viewer, &witness) {
            (Some((frame, sides)), Some(viewer), Some(witness)) => {
                fold.perspective
                    .advance(&viewer, false, witness, sides, perspective_continuity);
                fold.last = Some((hour, true));
                advance_icons(
                    &mut fold.icons,
                    &mut fold.icon_changed,
                    Some((frame, &fold.perspective.histories)),
                    None,
                    perspective_continuity,
                );
            }
            _ => {
                fold.perspective.forget();
                fold.last = Some((hour, false));
                advance_icons(
                    &mut fold.icons,
                    &mut fold.icon_changed,
                    None::<(&F, &[engaged::History])>,
                    None,
                    perspective_continuity,
                );
            }
        }
        let player_slot = witness
            .as_ref()
            .and_then(|_| player.as_ref()?.1)
            .and_then(|(slot, raw)| (raw != 0).then_some(slot).flatten());
        self.witness = witness;
        self.shared.record_hour(branch, hour, |covered| {
            if let Some(slot) = slot
                && covered.viewers.last().is_none_or(|(_, last)| *last != slot)
            {
                covered.viewers.push((hour, slot));
            }
            if covered
                .players
                .last()
                .is_none_or(|(_, last)| *last != player_slot)
            {
                covered.players.push((hour, player_slot));
            }
            record(&fold.perspective, covered.fold(false), hour);
            record(&fold.recording, covered.fold(true), hour);
            for (recording, changed) in [(false, &fold.icon_changed), (true, &fold.recording_icon_changed)] {
                let track = covered.fold(recording);
                for (kind, changed) in changed.iter().enumerate() {
                    track.record_icons(kind, hour, changed);
                }
            }
        });
        self.publish();
    }
}

pub mod reading;

#[cfg(test)]
mod tests;
