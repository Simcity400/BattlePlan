
mod worker;

use crate::SceneAssets;
use viewer_layer_core::{layers::{Carried, Settling, Gpu, Inputs, Layer, Published, Retirement, RetirementFlag, Upstream, View}, vision::Vision};
use viewer_layer_core::playhead_host::{mirror::{Cell, Mirror, Mirrors}, views::{RowsFrom, Stepped, view}};
use content_reader_localisation::localisation::Localisation;
use playhead::{Step, changes::Changes};
use replay_columnar::{manifest::Status, state::Kind};
use replay_data::{
    BranchId, Hour,
    rows::{LexicalTokenRow, MapEventPayload, TableId, TableRows, tables},
};
use replay_frame::frame::{DecodedFrame, Metrics, SharedView, TableView, not_declared};
use std::{
    collections::VecDeque,
    io,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};
use viewer_foundation::{
    perspective::{Parts, VISION_TABLES, Vision as Seen},
    visibility::FogContent,
};
use viewer_runtime::presentation::Continuity;
use viewer_map_text::animated_map_text::events::{self, Prepared};
use viewer_models::strike_effects::Impacts;

pub const TABLES: [TableId; 12] = [
    TableId::MapEvents,
    TableId::CountryLinks,
    TableId::LocalPlayer,
    TableId::Countries,
    TableId::CountryVisibility,
    TableId::LexicalTokens,
    TableId::ReservedCountryNaming,
    TableId::FactionMembers,
    TableId::CountryCounterInputs,
    TableId::WarRelations,
    TableId::RelationLinks,
    TableId::Subjects,
];

fn worker_tables() -> Vec<TableId> {
    let mut tables: Vec<TableId> = TABLES[1..].iter().chain(VISION_TABLES).copied().collect();
    tables.sort_unstable();
    tables.dedup();
    tables
}

pub trait Source: Send + Sync {
    fn text(&self) -> &events::Content;
    fn localisation(&self) -> &Localisation;
    fn place(&self, province: u32) -> Option<([f32; 3], [f32; 4])>;
    fn fog(&self) -> &Result<FogContent, String>;
}


#[derive(Clone, Debug)]
pub enum Presented {
    Hour { at: (BranchId, Hour), seek: bool, prepared: Arc<Prepared> },
    Missing { at: (BranchId, Hour), seek: bool, reason: String },
}

impl Presented {
    pub fn at(&self) -> (BranchId, Hour) {
        match self {
            Self::Hour { at, .. } | Self::Missing { at, .. } => *at,
        }
    }


    pub fn shown(&self) -> Result<map_display_data::MapText, &str> {
        match self {
            Self::Hour { prepared, .. } => Ok(prepared.display()),
            Self::Missing { reason, .. } => Err(reason),
        }
    }
}

#[derive(Clone, Debug)]
struct Due {
    hour: Hour,
    seek: bool,
    interval: Option<SharedView>,
    epoch: u64,
}

#[derive(Debug)]
enum Slot {
    Ready(Presented),
    Pending { serial: u64 },
}

const WAIT: Duration = Duration::from_secs(120);

const GAP: &str = "map text presented hour is unavailable: the hour is a gap in the recording";

pub struct MapText {
    source: Arc<dyn Source>,
    retiring: RetirementFlag,
    branch: BranchId,
    kinds: Vec<Kind>,
    due: VecDeque<Due>,
    applied: Option<Hour>,
    epoch: u64,
    own: Mirrors,
    status: Option<Option<Status>>,
    last: Option<Presented>,
    queue: VecDeque<Slot>,
    presented: Option<Hour>,
    order: Vec<(u128, u32)>,
    frame: u64,
    rows: Mutex<Option<(RowsFrom, Option<Result<Stepped, String>>)>>,
    worker: Option<worker::Worker>,
    marked: [u64; 3],
}

impl MapText {
    pub fn new(source: Arc<dyn Source>, branch: BranchId) -> Self {
        Self {
            source,
            retiring: RetirementFlag::default(),
            branch,
            kinds: Vec::new(),
            due: VecDeque::new(),
            applied: None,
            epoch: 0,
            own: Mirrors::default(),
            status: None,
            last: None,
            queue: VecDeque::new(),
            presented: None,
            order: Vec::new(),
            frame: 0,
            rows: Mutex::new(None),
            worker: None,
            marked: [0; 3],
        }
    }

    pub fn attach(&self, from: impl Into<RowsFrom>) {
        let from = from.into();
        let stepped = from.stepped(&worker_tables()).map_err(|error| format!("map text context: its tables cannot be declared: {error}"));
        *self.rows.lock().unwrap_or_else(PoisonError::into_inner) = Some((from, Some(stepped)));
    }

    pub fn with_rows(self, from: impl Into<RowsFrom>) -> Self {
        self.attach(from);
        self
    }

    pub fn fresh(&self) -> Self {
        let fresh = Self { kinds: self.kinds.clone(), ..Self::new(Arc::clone(&self.source), self.branch) };
        if let Some((from, _)) = &*self.rows.lock().unwrap_or_else(PoisonError::into_inner) {
            fresh.attach(from.clone());
        }
        fresh
    }

    pub fn product(&self) -> Option<&Presented> {
        self.last.as_ref()
    }




    pub fn marked(&self) -> [u64; 3] {
        self.marked
    }

    fn view(&mut self, mirror: &Mirror) -> SharedView {
        let (made, _) = view::make(TableId::MapEvents, mirror, (&self.kinds, u64::MAX), false, &mut self.order);
        let sampled = if matches!(made, TableView::Complete(_)) { mirror.sampled() } else { None };
        SharedView::from(made).with_sampled_at(sampled)
    }

    fn mark(&mut self, hour: Hour, seek: bool, interval: Option<SharedView>) {
        self.marked[0] += 1;
        self.due.push_back(Due { hour, seek, interval, epoch: self.epoch });
    }

    fn worker(&mut self) -> io::Result<&mut worker::Worker> {
        if self.worker.is_none() {
            let stepped = self.rows.lock().unwrap_or_else(PoisonError::into_inner).as_mut().and_then(|(_, stepped)| stepped.take());
            let stepped = stepped.unwrap_or_else(|| Err("map text context: no rows at the head are attached to the layer".to_owned()));
            self.worker = Some(worker::Worker::start(Arc::clone(&self.source), self.branch, stepped)?);
        }
        Ok(self.worker.as_mut().expect("started"))
    }

    fn try_inline(
        &mut self,
        due: &Due,
        provinces: &[u32],
        building_tokens: &[u32],
        needs_viewer: bool,
        needs_relations: bool,
        mirrors: &Mirrors,
        vision: &Vision,
    ) -> Option<Presented> {
        if self.applied != Some(due.hour) {
            return None;
        }
        let seen = vision.seen_for_provinces(provinces).ok()?;
        let mut frame = DecodedFrame {
            branch: self.branch,
            hour: due.hour,
            tables: std::array::from_fn(|index| not_declared(TableId::ALL[index])),
            metrics: Metrics::default(),
        };
        frame.tables[TableId::MapEvents.index()] = due.interval.clone()?;
        for &table in &TABLES[1..] {
            if table == TableId::LexicalTokens && building_tokens.is_empty() {
                continue;
            }
            if !needs_viewer && matches!(table, TableId::CountryLinks | TableId::LocalPlayer) {
                continue;
            }
            if !needs_relations
                && !(needs_viewer && table == TableId::Countries)
                && matches!(
                    table,
                    TableId::Countries
                        | TableId::CountryVisibility
                        | TableId::ReservedCountryNaming
                        | TableId::FactionMembers
                        | TableId::CountryCounterInputs
                        | TableId::WarRelations
                        | TableId::RelationLinks
                        | TableId::Subjects
                )
            {
                continue;
            }
            let mirror = mirrors.get(table)?;
            if mirror.head() != Some(due.hour) {
                return None;
            }
            if table == TableId::LexicalTokens
                && !mirror.in_gap()
                && mirror.holds(0)
                && let Some(status @ (Status::Complete | Status::Truncated { .. })) = mirror.status()
            {
                let col = mirror.resolve(0);
                let mut rows = Vec::with_capacity(building_tokens.len());
                let mut ok = true;
                for &token in building_tokens {
                    if let Some(slot) = mirror.slot(u128::from(token)) {
                        match col.bits(slot) {
                            Cell::Value(id) => {
                                if let Some(bytes) = mirror.string(id as u32) {
                                    rows.push(LexicalTokenRow { token, literal: bytes.to_vec() });
                                } else {
                                    ok = false;
                                    break;
                                }
                            }
                            Cell::Missing | Cell::Unrecorded => {
                                ok = false;
                                break;
                            }
                        }
                    }
                }
                if ok {
                    let made = match status {
                        Status::Complete => TableView::Complete(TableRows::LexicalTokens(rows)),
                        Status::Truncated { missing } => TableView::Truncated { rows: TableRows::LexicalTokens(rows), missing },
                        _ => unreachable!(),
                    };
                    let sampled = if matches!(made, TableView::Complete(_)) { mirror.sampled() } else { None };
                    frame.tables[table.index()] = SharedView::from(made).with_sampled_at(sampled);
                    continue;
                }
            }
            let kinds = replay_journal::column_kind::columns(table.schema()).ok()?;
            let req = inline_required_columns(table);
            if matches!(mirror.status(), Some(Status::Complete | Status::Truncated { .. }))
                && !(0..kinds.len()).filter(|&c| c < 64 && req & (1 << c) != 0).all(|c| mirror.holds(c))
            {
                return None;
            }
            let mut held_mask = 0u64;
            for c in 0..kinds.len().min(64) {
                if mirror.holds(c) {
                    held_mask |= 1 << c;
                }
            }
            let read_mask = if matches!(table, TableId::WarRelations | TableId::Subjects) {
                held_mask
            } else {
                held_mask & req
            };
            let (made, _) = view::make(table, mirror, (&kinds, read_mask), mirror.in_gap(), &mut self.order);
            let sampled = if matches!(made, TableView::Complete(_)) && !mirror.in_gap() { mirror.sampled() } else { None };
            frame.tables[table.index()] = SharedView::from(made).with_sampled_at(sampled);
        }
        self.marked[1] += 1;
        let source = &*self.source;
        let prepared = Arc::new(Prepared::read(&frame, &seen, source.text(), source.localisation(), |province| source.place(province)));
        Some(Presented::Hour { at: (self.branch, due.hour), seek: due.seek, prepared })
    }

    fn hand_on(&mut self, due: Due, mirrors: &Mirrors, vision: Option<&Vision>) -> io::Result<()> {
        let at = (self.branch, due.hour);
        let seek = due.seek;
        let missing = |reason: String| Slot::Ready(Presented::Missing { at, seek, reason });
        let slot = match (due.interval.clone(), vision) {
            (None, _) => missing(GAP.to_owned()),
            (_, None) => missing("map text presented hour failed: the vision layer is not drawn".to_owned()),
            (Some(interval), Some(vision)) => {
                let mut frame = DecodedFrame { branch: self.branch, hour: due.hour, tables: std::array::from_fn(|index| not_declared(TableId::ALL[index])), metrics: Metrics::default() };
                frame.tables[TableId::MapEvents.index()] = interval.clone();
                let inspected = read_provinces(&frame);
                match (inspected, vision.refused()) {
                    (Some((provinces, building_tokens, needs_viewer, needs_relations)), _) => {
                        if let Some(presented) = self.try_inline(&due, &provinces, &building_tokens, needs_viewer, needs_relations, mirrors, vision) {
                            Slot::Ready(presented)
                        } else {
                            Slot::Pending { serial: self.worker()?.send(worker::Job { at, seek, epoch: due.epoch, interval, choice: vision.choice().clone() }) }
                        }
                    }
                    (None, Some(refused)) => missing(format!("map text presented hour failed: {refused}")),
                    (None, None) => {
                        self.marked[1] += 1;
                        let seen = Seen::from_parts(Parts { ours: vision.ours().unwrap_or_default(), ..Parts::default() });
                        let source = &*self.source;
                        Slot::Ready(Presented::Hour { at, seek, prepared: Arc::new(Prepared::read(&frame, &seen, source.text(), source.localisation(), |province| source.place(province))) })
                    }
                }
            }
        };
        self.queue.push_back(slot);
        Ok(())
    }

    fn take(&mut self, wait: Option<Duration>) -> io::Result<()> {
        if let Some(worker) = &mut self.worker {
            loop {
                if self.retiring.requested() {
                    return Err(io::Error::from(io::ErrorKind::Interrupted));
                }
                for (serial, presented) in worker.take() {
                    self.marked[2] += 1;
                    if let Some(slot) = self.queue.iter_mut().find(|slot| matches!(slot, Slot::Pending { serial: held, .. } if *held == serial)) {
                        *slot = Slot::Ready(presented);
                    }
                }
                let pending = self.queue.iter().any(|slot| matches!(slot, Slot::Pending { .. }));
                let Some(limit) = wait.filter(|_| pending) else { break };
                let look = || !self.retiring.requested();
                if !worker.wait(limit, look) {
                    return Err(io::Error::other(format!("The map text layer's worker made no interval in {limit:?}")));
                }
            }
        }
        if let Some(Slot::Ready(presented)) = self.queue.iter().take_while(|slot| matches!(slot, Slot::Ready(_))).last() {
            self.last = Some(presented.clone());
        }
        Ok(())
    }
}

fn inline_required_columns(table: TableId) -> u64 {
    use replay_data::rows::{
        CountryCounterInputRow, CountryLinkRow, CountryRow, CountryVisibilityRow, FactionMemberRow,
        LexicalTokenRow, LocalPlayerRow, RelationLinkRow, ReservedCountryNamingRow, mask,
    };
    match table {
        TableId::CountryLinks => mask::<CountryLinkRow>(&["canonical_slot"]),
        TableId::LocalPlayer => mask::<LocalPlayerRow>(&["country", "observer_country"]),
        TableId::Countries => mask::<CountryRow>(&["canonical_slot", "tag"]),
        TableId::CountryVisibility => mask::<CountryVisibilityRow>(&["unit_modifier"]),
        TableId::LexicalTokens => mask::<LexicalTokenRow>(&["literal"]),
        TableId::ReservedCountryNaming => mask::<ReservedCountryNamingRow>(&["faction", "reverse_visibility"]),
        TableId::FactionMembers => mask::<FactionMemberRow>(&["faction"]),
        TableId::CountryCounterInputs => mask::<CountryCounterInputRow>(&["zero_war", "zero_subject", "forward_visibility"]),
        TableId::RelationLinks => mask::<RelationLinkRow>(&["links"]),
        TableId::WarRelations | TableId::Subjects => 0,
        _ => u64::MAX,
    }
}

fn read_provinces(frame: &DecodedFrame) -> Option<(Vec<u32>, Vec<u32>, bool, bool)> {
    let rows = dashboard_text::table_access::rows::<tables::MapEvents>(frame).ok()?;
    let events: Vec<_> = rows.rows().iter().flat_map(|row| &row.events).collect();
    if events.is_empty() {
        return None;
    }
    let needs_relations = events.iter().any(|event| {
        matches!(
            event.payload,
            MapEventPayload::FakeDivisionRevealed(_)
                | MapEventPayload::RailwayGunOverrun(_)
                | MapEventPayload::ParadropLanding(_)
        )
    });
    let needs_viewer = needs_relations
        || events.iter().any(|event| {
            matches!(
                event.payload,
                MapEventPayload::GeneralCaptured(_)
                    | MapEventPayload::ResistanceActivity(_)
                    | MapEventPayload::BuildingDamage(_)
            )
        });
    let mut building_tokens: Vec<u32> = events
        .iter()
        .filter_map(|event| match &event.payload {
            MapEventPayload::BuildingDamage(building) => Some(building.building_type),
            _ => None,
        })
        .collect();
    building_tokens.sort_unstable();
    building_tokens.dedup();
    let provinces = events
        .into_iter()
        .filter_map(|event| match &event.payload {
            MapEventPayload::FakeDivisionRevealed(unit) | MapEventPayload::RailwayGunOverrun(unit) => Some(unit.visibility_province),
            MapEventPayload::ParadropLanding(paradrop) => Some(paradrop.province),
            _ => None,
        })
        .collect();
    Some((provinces, building_tokens, needs_viewer, needs_relations))
}

fn touched(changes: &Changes) -> bool {
    changes.reset() || changes.renumber().is_some() || !changes.deleted().is_empty() || !changes.inserted().is_empty() || changes.columns().iter().any(|written| !written.is_empty())
}

impl<S: viewer_layer_core::layers::Stage<Scene = viewer_world::scene::Scene>> viewer_layer_core::layers::Draw<S> for MapText
where
    S::Content: SceneAssets,
{
    fn upload(&mut self, gpu: &mut Gpu<'_, S>) -> io::Result<()> {
        self.take(None)?;
        let content = gpu.content;
        let none = Impacts::default();
        while matches!(self.queue.front(), Some(Slot::Ready(_))) {
            let Some(Slot::Ready(presented)) = self.queue.pop_front() else { break };
            self.presented = Some(presented.at().1);
            match presented {
                Presented::Hour { at, seek, prepared } => gpu.scene.present_hours(at, seek, [(&none, &*prepared)], Continuity::Continue, |province| content.anchor(province, 0), content.heights(), gpu.counter_gui),
                Presented::Missing { at, seek, reason } => gpu.scene.missing_map_text_events(at, seek, reason),
            }
        }
        Ok(())
    }
}

impl Layer for MapText {
    fn retirement(&self) -> Option<Retirement> {
        Some(self.retiring.handle())
    }

    fn name(&self) -> &'static str {
        "map_text"
    }

    fn placed(&mut self, _view: &viewer_layer_core::layers::View) -> Option<u64> {
        Some(0)
    }

    fn inputs(&mut self, _view: &View, inputs: &mut Inputs<'_>) -> io::Result<()> {
        inputs.after("vision");
        let table = TableId::MapEvents;
        inputs.table(table, true)?;
        let kinds = replay_journal::column_kind::columns(table.schema())?;
        for column in 0..kinds.len() {
            inputs.index(table, column)?;
        }
        self.kinds = kinds;
        Ok(())
    }

    fn compose_with(&mut self, mirrors: &Mirrors, upstream: &Upstream<'_>) -> io::Result<()> {
        self.queue.clear();
        self.due.clear();
        if let Some(worker) = &mut self.worker {
            worker.reset();
        }
        self.own = Mirrors::default();
        self.epoch = mirrors.epoch();
        let Some(mirror_arc) = mirrors.get_arc(TableId::MapEvents) else { return Ok(()) };
        self.own.insert_arc(Arc::clone(&mirror_arc));
        let mirror = &*mirror_arc;
        let Some(hour) = mirror.head() else { return Ok(()) };
        self.applied = Some(hour);
        self.status = Some(mirror.status());
        let interval = mirror.status().is_some().then(|| self.view(mirror));
        let stepped = self.marked[0];
        self.mark(hour, true, interval);
        self.marked[0] = stepped;
        self.settle_with(mirrors, upstream, Settling::Whole)
    }

    fn apply_with(&mut self, step: &Step, mirrors: &Mirrors, _upstream: &Upstream<'_>) {
        if self.kinds.is_empty() {
            return;
        }
        self.applied = Some(step.last());
        self.epoch = step.epoch();
        self.own.apply(step);
        if step.gap() {
            self.mark(step.last(), false, None);
            return;
        }
        let own = std::mem::take(&mut self.own);
        let mirror = own.get(TableId::MapEvents).or_else(|| mirrors.get(TableId::MapEvents));
        let Some(mirror) = mirror else {
            self.own = own;
            return;
        };
        let status = Some(mirror.status());
        let after_gap = match self.due.back() {
            Some(due) => due.interval.is_none(),
            None => matches!(&self.last, Some(Presented::Missing { reason, .. }) if reason == GAP),
        };
        let changed = step.table(TableId::MapEvents.index()).is_some_and(touched) || status != self.status;
        if changed || after_gap {
            self.status = status;
            let interval = self.view(mirror);
            self.mark(step.last(), false, Some(interval));
        }
        self.own = own;
    }

    fn settle_with(&mut self, mirrors: &Mirrors, upstream: &Upstream<'_>, settling: Settling) -> io::Result<()> {
        self.frame += 1;
        let vision = upstream.get::<Vision>();
        while !self.due.is_empty() {
            let due = self.due.pop_front().expect("not empty");
            self.hand_on(due, mirrors, vision)?;
        }
        let through = self.due.front().map_or(self.applied.map(|hour| (hour, self.epoch)), |due| Some((due.hour - 1, due.epoch)));
        if let Some((hour, epoch)) = through
            && self.worker.is_some()
        {
            self.worker()?.through(hour, epoch);
        }
        match self.take(Some(settling.waiting(WAIT))) {
            Err(error) if settling.strict() || error.kind() == io::ErrorKind::Interrupted => Err(error),
            _ => Ok(()),
        }
    }

    fn carried(&self) -> Carried {
        Carried { entities: self.due.len() }
    }

    fn published(&self) -> Published {
        let Some(first) = self.queue.iter().position(|slot| matches!(slot, Slot::Pending { .. })) else { return Published::Current };
        let before = self
            .queue
            .iter()
            .take(first)
            .filter_map(|slot| match slot {
                Slot::Ready(presented) => Some(presented.at().1),
                Slot::Pending { .. } => None,
            })
            .next_back();
        before.or(self.presented).map_or(Published::Nothing, Published::At)
    }

    fn held(&self) -> usize {
        self.kinds.capacity() + self.order.capacity() * size_of::<(u128, u32)>() + self.queue.capacity() * size_of::<Slot>() + self.due.capacity() * size_of::<Due>() + self.own.iter().map(Mirror::bytes).sum::<usize>()
    }
}
