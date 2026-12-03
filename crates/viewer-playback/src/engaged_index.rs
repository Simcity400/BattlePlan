
use engagement_fold::fold::{Track, Viewer, Witness, advance_icons, continuity, read_inputs, sides_of, whole_core, witness};
use playhead::Timeline;
use replay::campaign::Replay;
use replay_data::{BranchId, Hour, rows::TableId, rows::tables};
use replay_frame::{branches::BranchReason, branches::BranchStart, frame::DecodedFrame, frame::Tables};
use std::{
    collections::BTreeMap,
    io, mem,
    sync::{Arc, atomic::Ordering},
    time::Instant,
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
    naval_check::{self, ByteCheck, Summary},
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

pub fn check_recorded_bytes(replay: &Replay) -> Summary {
    let mut pass = Pass::new(Arc::new(History::default()), Country::Recorded);
    pass.fold(replay, &pass_tables());
    pass.check.summary.complete = true;
    mem::take(&mut pass.check.summary)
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

    fn cancelled(&self) -> bool {
        self.shared.cancelled.load(Ordering::Acquire)
    }

    fn publish(&self) {
        self.shared
            .check
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone_from(&self.check.summary);
    }

    fn fold(&mut self, replay: &Replay, tables: &[TableId]) -> usize {
        let _cost = replay_frame::cpu::scope("viewer", Some("engagement/strikes/text"));
        let mut blocks: Vec<_> = replay.index.iter().collect();
        blocks.sort_by_key(|block| (block.branch, block.first_hour));
        let mut starts: BTreeMap<(BranchId, Hour), bool> = BTreeMap::new();
        for history in &replay.branches {
            for (at, piece) in replay.pieces(history.id).iter().enumerate() {
                let load = replay
                    .segments_recorded()
                    .iter()
                    .find(|start| start.id == piece.segment)
                    .and_then(native_load)
                    .filter(|hour| (piece.first_hour..=piece.last_hour).contains(hour));
                match load {
                    Some(hour) => starts.insert((history.id, hour), true),
                    None if at > 0 => starts.insert((history.id, piece.first_hour), false),
                    None => None,
                };
            }
        }
        let mut hours = 0;
        for block in blocks {
            if self.cancelled() {
                return hours;
            }
            let folded = self
                .folds
                .get(&block.branch)
                .and_then(|fold| fold.last.map(|(hour, _)| hour));
            if folded.is_some_and(|last| block.last_hour <= last) {
                continue;
            }
            let mut stopped = false;
            let read = replay.read_block_alone(
                block,
                tables,
                |_, decoded| {
                    if stopped || self.cancelled() {
                        stopped = true;
                        return Ok(());
                    }
                    if folded.is_some_and(|last| decoded.hour <= last) {
                        return Ok(());
                    }
                    let campaign = core::<tables::Campaign>(decoded)
                        .is_ok_and(|rows| rows.len() == 1 && rows[0].id == replay.campaign_id);
                    let start = starts.get(&(block.branch, decoded.hour)).copied();
                    let load = (start == Some(true)).then_some(decoded.hour);
                    self.fold_hour(
                        block.branch,
                        decoded.hour,
                        campaign.then_some(decoded),
                        load,
                        start == Some(false),
                    );
                    hours += 1;
                    Ok(())
                },
                || Ok(()),
            );
            if stopped {
                return hours;
            }
            if read.is_err() {
                self.failed_block(block.branch, block.last_hour);
            }
        }
        hours
    }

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

fn piece_blocks(index: &[replay::campaign::BlockIndex], run: usize, from: Hour, to: Hour) -> Vec<&replay::campaign::BlockIndex> {
    let mut blocks: Vec<&replay::campaign::BlockIndex> = index.iter().filter(|block| block.run as usize == run && block.last_hour >= from && block.first_hour <= to).collect();
    blocks.sort_by_key(|block| (block.first_hour, block.page));
    blocks.dedup_by_key(|block| block.page);
    blocks
}

pub fn fold_range(replay: &Replay, country: Country, timeline: &Timeline, branch: BranchId, first: Hour, last: Hour) -> (Arc<History>, u64, u64, u64) {
    let shared = Arc::new(History::default());
    let mut pass = Pass::new(Arc::clone(&shared), country);
    let tables = pass_tables();
    let (mut total_ns, mut fold_ns, mut failed) = (0u64, 0u64, 0u64);
    for piece in timeline.pieces() {
        let (from, to) = (first.max(piece.first), last.min(piece.last));
        if from > to {
            continue;
        }
        for block in piece_blocks(&replay.index, piece.run, from, to) {
            let began = Instant::now();
            let read = replay.read_block_alone(
                block,
                &tables,
                |_, decoded| {
                    if !(from..=to).contains(&decoded.hour) {
                        return Ok(());
                    }
                    let folding = Instant::now();
                    let campaign = core::<tables::Campaign>(decoded).is_ok_and(|rows| rows.len() == 1 && rows[0].id == replay.campaign_id);
                    pass.fold_hour(branch, decoded.hour, campaign.then_some(decoded), None, false);
                    fold_ns += folding.elapsed().as_nanos() as u64;
                    Ok(())
                },
                || Ok(()),
            );
            if read.is_err() {
                failed += 1;
                pass.failed_block(branch, block.last_hour);
            }
            total_ns += began.elapsed().as_nanos() as u64;
        }
    }
    (shared, total_ns.saturating_sub(fold_ns), fold_ns, failed)
}

pub mod cursor;
pub mod lanes;
pub mod reading;

#[cfg(test)]
mod tests;
