use crate::codec;
use crate::engaged::{self, Continuity, Engaged, HourSides};
use crate::icons::{self, IconFold, IconHour, Kept};
use crate::naval_icons::{self, naval_icon_hour};
use crate::read::{available, whole};
use crate::sides::{self, recorded_bytes};
use replay_data::{Hour, rows::{TableId, TableSchema, tables}};
use replay_derive::visibility::{Relations, ZeroVisibility};
use replay_frame::codec::Decoder;
use replay_frame::frame::{DecodedFrame, Tables};
use std::{collections::BTreeMap, io, mem, sync::Arc};

pub const LAND: usize = 0;
pub const NAVAL: usize = 1;
pub const KINDS: usize = 2;

pub const LAND_ICON: usize = 0;
pub const NAVAL_ICON: usize = 1;
pub const ICON_KINDS: usize = 2;

pub(crate) const SIDE_TABLES: [&[TableId]; KINDS] = [
    &[TableId::LandCombats, TableId::LandCombatSides],
    &[TableId::NavalCombats, TableId::NavalCombatDetails, TableId::NavalCombatParticipants, TableId::TaskForces],
];

pub(crate) const ICON_TABLES: [TableId; 5] = [
    TableId::LandCombats,
    TableId::LandCombatSides,
    TableId::NavalCombats,
    TableId::NavalCombatShips,
    TableId::NavalCombatDetails,
];

pub(crate) const VIEWER_TABLES: [TableId; 12] = [
    TableId::Campaign,
    TableId::CountryLinks,
    TableId::Countries,
    TableId::LocalPlayer,
    TableId::Players,
    TableId::HumanControllers,
    TableId::FactionMembers,
    TableId::WarRelations,
    TableId::Subjects,
    TableId::CountryCounterInputs,
    TableId::ReservedCountryNaming,
    TableId::CombatEngagementRefreshes,
];

pub fn tables() -> Vec<TableId> {
    let mut tables: Vec<TableId> = VIEWER_TABLES.to_vec();
    for kind in SIDE_TABLES {
        tables.extend_from_slice(kind);
    }
    tables.extend_from_slice(&ICON_TABLES);
    tables.sort_by_key(|table| table.index());
    tables.dedup();
    tables
}

pub fn fields_read(table: TableId) -> u64 {
    if table == TableId::NavalCombatShips { naval_icons::CENSUS_FIELDS } else { u64::MAX }
}

pub fn icon_source(kind: usize) -> usize {
    if kind == LAND_ICON { LAND } else { NAVAL }
}

pub fn icon_hour<F: Tables + ?Sized>(kind: usize, frame: &F, flag: &dyn Fn(u64) -> Engaged) -> io::Result<IconHour> {
    if kind == LAND_ICON {
        icons::land_hour(frame, flag)
    } else {
        naval_icon_hour(frame, flag)
    }
}

pub fn sides_of<F: Tables + ?Sized>(kind: usize, frame: &F) -> io::Result<HourSides> {
    if kind == NAVAL {
        sides::naval_sides(frame)
    } else {
        sides::land_sides(frame)
    }
}

pub enum Witness {
    Unavailable,
    Complete {
        land: BTreeMap<(u64, u8), engaged::SideWitness>,
        naval: BTreeMap<(u64, u8), engaged::SideWitness>,
        controller_targets: Vec<u32>,
        local_viewers: Vec<u32>,
        cache_written_viewers: Vec<u32>,
    },
}

pub fn whole_core<T: TableSchema, F: Tables + ?Sized>(frame: &F) -> io::Result<&[T::Row]> {
    whole::<T, F>(frame).ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidData, format!("hour {} {:?} is not whole; the core tables carry the political map itself, so this hour cannot be drawn", frame.at_hour(), T::ID))
    })
}

pub fn read_inputs<F: Tables + ?Sized>(frame: &F) -> io::Result<engaged::Snapshot> {
    let links: BTreeMap<u32, u32> = whole_core::<tables::CountryLinks, F>(frame)?.iter().map(|link| (link.id, link.canonical_slot)).collect();
    let relations = Relations::read_tables(frame, &links);
    let zero_visibility = ZeroVisibility::read_tables(frame, &links);
    let controllers = controllers(frame, &links)?;
    Ok(engaged::Snapshot { links, relations, zero_visibility, controllers })
}

fn push_unique(list: &mut Vec<u32>, value: u32) {
    if !list.contains(&value) {
        list.push(value);
    }
}

pub fn witness<F: Tables + ?Sized>(frame: &F) -> io::Result<Witness> {
    use replay_data::rows::CombatEngagementRefreshRow;
    let read = available::<tables::CombatEngagementRefreshes, F>(frame)?;
    if !read.is_complete() {
        return Ok(Witness::Unavailable);
    }
    let mut land = BTreeMap::<(u64, u8), engaged::SideWitness>::new();
    let mut naval = BTreeMap::<(u64, u8), engaged::SideWitness>::new();
    let mut controller_targets = Vec::new();
    let mut local_viewers = Vec::new();
    let mut cache_written_viewers = Vec::new();
    for row in read.rows() {
        let recorded = (row.triggers & CombatEngagementRefreshRow::TRIGGER_RECORDED) != 0;
        let units = (row.triggers & CombatEngagementRefreshRow::TRIGGER_UNITS) != 0;
        match row.kind {
            CombatEngagementRefreshRow::LAND_SIDE | CombatEngagementRefreshRow::NAVAL_SIDE => {
                if row.target == 0 || row.side > 1 || row.viewer > i32::MAX as u32 || row.triggers == 0 || (row.triggers & !3) != 0 {
                    return Ok(Witness::Unavailable);
                }
                let sides = if row.kind == CombatEngagementRefreshRow::LAND_SIDE { &mut land } else { &mut naval };
                let entry = sides.entry((row.target, row.side)).or_default();
                entry.lists.recorded |= recorded;
                entry.lists.units |= units;
                if recorded {
                    push_unique(&mut entry.recorded_viewers, row.viewer);
                }
                if units {
                    push_unique(&mut entry.units_viewers, row.viewer);
                }
            }
            CombatEngagementRefreshRow::CONTROLLER_TARGET => {
                if row.side != 0 || row.viewer != 0 || row.target == 0 || row.target > i32::MAX as u64 || row.triggers != CombatEngagementRefreshRow::TRIGGER_RECORDED {
                    return Ok(Witness::Unavailable);
                }
                controller_targets.push(row.target as u32);
            }
            CombatEngagementRefreshRow::LOCAL_ALL_SIDES => {
                if row.side != 0
                    || row.viewer != 0
                    || row.target > i32::MAX as u64
                    || (row.triggers != CombatEngagementRefreshRow::TRIGGER_RECORDED
                        && row.triggers != (CombatEngagementRefreshRow::TRIGGER_RECORDED | CombatEngagementRefreshRow::TRIGGER_CACHE_WRITE))
                {
                    return Ok(Witness::Unavailable);
                }
                let viewer = row.target as u32;
                push_unique(&mut local_viewers, viewer);
                if (row.triggers & CombatEngagementRefreshRow::TRIGGER_CACHE_WRITE) != 0 {
                    push_unique(&mut cache_written_viewers, viewer);
                }
            }
            _ => return Ok(Witness::Unavailable),
        }
    }
    Ok(Witness::Complete { land, naval, controller_targets, local_viewers, cache_written_viewers })
}

fn controllers<F: Tables + ?Sized>(frame: &F, links: &BTreeMap<u32, u32>) -> io::Result<Option<engaged::Controllers>> {
    let (players, counts) = (available::<tables::Players, F>(frame)?, available::<tables::HumanControllers, F>(frame)?);
    if !players.is_complete() || !counts.is_complete() {
        return Ok(None);
    }
    let mut out = engaged::Controllers {
        players: players.rows().iter().map(|player| (player.id, (player.country, links.get(&player.country).copied()))).collect(),
        counts: BTreeMap::new(),
    };
    for row in counts.rows() {
        match links.get(&row.country) {
            Some(&slot) => *out.counts.entry(slot).or_default() += i64::from(row.count),
            None => return Ok(None),
        }
    }
    Ok(Some(out))
}

pub type ClientView = (Option<u32>, u32, Arc<engaged::Snapshot>);

pub struct Viewer {
    pub slot: Option<u32>,
    pub raw: Option<u32>,
    pub alternate_slot: Option<u32>,
    pub alternate_raw: Option<u32>,
    pub inputs: Arc<engaged::Snapshot>,
}

impl Viewer {
    pub fn slot(slot: Option<u32>, inputs: &Arc<engaged::Snapshot>) -> Self {
        Self { slot, raw: None, alternate_slot: None, alternate_raw: None, inputs: Arc::clone(inputs) }
    }

    pub fn recording<F: Tables + ?Sized>(frame: &F, inputs: &Arc<engaged::Snapshot>) -> (Self, Option<(Option<u32>, u32)>) {
        let local = whole::<tables::LocalPlayer, F>(frame).and_then(|rows| match rows {
            [player] => {
                let raw = if (player.country as i32) > 0 {
                    player.country
                } else if (player.observer_country as i32) > 0 {
                    player.observer_country
                } else {
                    0
                };
                let slot = if raw == 0 { Some(0) } else { inputs.links.get(&raw).copied() };
                Some((slot, raw))
            }
            _ => None,
        });
        match local {
            Some((slot, raw)) => (Self { raw: Some(raw), ..Self::slot(slot, inputs) }, Some((slot, raw))),
            None => (Self::slot(None, inputs), None),
        }
    }

    pub fn carried(self, view: Option<(Option<u32>, u32)>, previous: Option<&ClientView>, continuity: Continuity) -> Self {
        let mut viewer = self;
        let Some((view_slot, view_raw)) = view.filter(|_| continuity == Continuity::Next) else {
            return viewer;
        };
        match previous {
            Some((prev_slot, prev_raw, prev_inputs)) => {
                let prev_slot_now = if *prev_raw == 0 { Some(0) } else { viewer.inputs.links.get(prev_raw).copied() };
                viewer.slot = prev_slot_now.or(*prev_slot);
                viewer.raw = Some(*prev_raw);
                let same_view = same_raw_in(&prev_inputs.links, *prev_raw, view_raw)
                    && (Arc::ptr_eq(prev_inputs, &viewer.inputs) || same_raw_in(&viewer.inputs.links, *prev_raw, view_raw));
                if !same_view {
                    viewer.alternate_slot = view_slot;
                    viewer.alternate_raw = Some(view_raw);
                }
            }
            None => {
                viewer.slot = None;
                viewer.raw = None;
                viewer.alternate_slot = view_slot;
                viewer.alternate_raw = Some(view_raw);
            }
        }
        viewer
    }

    pub fn sample<'a>(&'a self, kind: usize, recording: bool, witness: &'a Witness, sides: HourSides) -> engaged::Sample<'a> {
        let refreshes = match witness {
            Witness::Unavailable => engaged::RefreshWitness::Unavailable,
            Witness::Complete { land, naval, controller_targets, local_viewers, cache_written_viewers } => engaged::RefreshWitness::Complete {
                sides: if kind == NAVAL { naval } else { land },
                controller_targets: if recording { &[] } else { controller_targets },
                local_viewers: if recording { local_viewers } else { &[] },
                cache_written_viewers: if recording { cache_written_viewers } else { &[] },
            },
        };
        engaged::Sample {
            viewer: self.slot,
            viewer_raw: self.raw,
            alternate_viewer: self.alternate_slot,
            alternate_viewer_raw: self.alternate_raw,
            recording,
            snapshot: &self.inputs,
            refreshes,
            sides: sides.sides,
            complete: sides.complete,
            removal: sides.removal,
        }
    }
}

fn same_raw_in(links: &BTreeMap<u32, u32>, a: u32, b: u32) -> bool {
    a == b || (a != 0 && b != 0 && links.get(&a).zip(links.get(&b)).is_some_and(|(sa, sb)| sa == sb))
}

#[derive(Default)]
pub struct Track {
    pub histories: Vec<engaged::History>,
    pub changed: Vec<Vec<((u64, u8), Engaged)>>,
    pub ended: Vec<Vec<(u64, u8)>>,
}

impl Track {
    fn sized(&mut self) {
        self.histories.resize_with(KINDS, Default::default);
        self.changed.resize_with(KINDS, Vec::new);
        self.ended.resize_with(KINDS, Vec::new);
    }

    pub fn advance(&mut self, viewer: &Viewer, recording: bool, witness: &Witness, sides: Vec<HourSides>, continuity: Continuity) {
        self.sized();
        for (kind, sides) in sides.into_iter().enumerate() {
            self.histories[kind].advance_reporting(viewer.sample(kind, recording, witness, sides), continuity, &mut self.changed[kind], &mut self.ended[kind]);
        }
    }

    pub fn forget(&mut self) {
        self.sized();
        for ((history, changed), ended) in self.histories.iter_mut().zip(&mut self.changed).zip(&mut self.ended) {
            let held = mem::take(history);
            changed.clear();
            ended.clear();
            changed.extend(held.sides().filter(|(_, value)| *value != Engaged::Unknown).map(|(key, _)| (key, Engaged::Unknown)));
        }
    }
}

pub fn advance_icons<F: Tables + ?Sized>(
    icons: &mut [IconFold],
    changed: &mut [Vec<(u64, Option<Kept>)>],
    folded: Option<(&F, &[engaged::History])>,
    bytes: Option<&BTreeMap<u64, [u8; 2]>>,
    continuity: Continuity,
) -> bool {
    let mut whole = true;
    for (kind, (icons, changed)) in icons.iter_mut().zip(changed).enumerate() {
        let Some((frame, histories)) = folded else {
            icons.lose(changed);
            whole = false;
            continue;
        };
        let history = &histories[icon_source(kind)];
        let bytes = bytes.filter(|_| kind == NAVAL_ICON);
        let flag = |combat: u64| {
            let flag = history.combat(combat);
            bytes.map_or(flag, |bytes| sides::settle(flag, bytes.get(&combat)))
        };
        match icon_hour(kind, frame, &flag) {
            Ok(hour) => {
                whole &= hour.complete;
                icons.advance(&hour, continuity, changed);
            }
            Err(_) => {
                icons.lose(changed);
                whole = false;
            }
        }
    }
    whole
}

pub fn continuity(last: Option<(Hour, bool)>, hour: Hour, load: Option<Hour>, restart: bool) -> Continuity {
    match last {
        _ if load == Some(hour) => Continuity::Load,
        _ if restart => Continuity::Gap,
        None => Continuity::Gap,
        Some((last, true)) if last.checked_add(1) == Some(hour) => Continuity::Next,
        Some(_) => Continuity::Gap,
    }
}

pub struct Read<'a> {
    pub sides: Option<(&'a DecodedFrame, Vec<HourSides>)>,
    pub inputs: Option<Arc<engaged::Snapshot>>,
    pub witness: Option<Witness>,
}

impl<'a> Read<'a> {
    pub fn of(frame: Option<&'a DecodedFrame>) -> Self {
        let sides = frame.zip(frame.and_then(|frame| (0..KINDS).map(|kind| sides_of(kind, frame)).collect::<io::Result<Vec<_>>>().ok()));
        let inputs = sides.as_ref().and_then(|(frame, _)| read_inputs(*frame).ok().map(Arc::new));
        let witness = sides.as_ref().filter(|_| inputs.is_some()).and_then(|(frame, _)| witness(*frame).ok());
        Self { sides, inputs, witness }
    }
}

pub struct Recording {
    track: Track,
    icons: Vec<IconFold>,
    icon_changed: Vec<Vec<(u64, Option<Kept>)>>,
    last: Option<(Hour, bool)>,
    client_view: Option<ClientView>,
    before: Option<DecodedFrame>,
    keep_before: bool,
    player: Option<u32>,
    inherits: bool,
    borrowed: bool,
}

impl Recording {
    pub fn new(joined: bool) -> Self {
        let mut track = Track::default();
        track.sized();
        Self {
            track,
            icons: vec![IconFold::default(); ICON_KINDS],
            icon_changed: vec![Vec::new(); ICON_KINDS],
            last: None,
            client_view: None,
            before: None,
            keep_before: true,
            player: None,
            inherits: joined,
            borrowed: false,
        }
    }

    pub fn without_checkpoint_frame(mut self) -> Self {
        self.keep_before = false;
        self
    }

    pub fn advance_steady(&mut self, hour: Hour) {
        self.last = Some((hour, true));
    }

    pub fn hour(&mut self, hour: Hour, frame: Option<&DecodedFrame>, load: bool, restart: bool) {
        let read = Read::of(frame);
        self.step(hour, read, load.then_some(hour), restart);
    }

    pub fn step(&mut self, hour: Hour, read: Read<'_>, load: Option<Hour>, restart: bool) {
        let first = self.last.is_none();
        let continuity = continuity(self.last, hour, load, restart);
        let Read { sides, inputs, witness } = read;
        let player = sides.as_ref().zip(inputs.as_ref()).map(|((frame, _), inputs)| Viewer::recording(*frame, inputs));
        let previous_view = self.client_view.as_ref().filter(|_| continuity == Continuity::Next);
        let player = player.map(|(viewer, view)| (viewer.carried(view, previous_view, continuity), view));
        let whole_icons = match (&sides, &player, &witness) {
            (Some((frame, sides)), Some((viewer, view)), Some(witness)) => {
                self.track.advance(viewer, true, witness, sides.clone(), continuity);
                self.last = Some((hour, true));
                self.client_view = view.map(|(slot, raw)| (slot, raw, Arc::clone(&viewer.inputs)));
                self.before = self.keep_before.then(|| kept_inputs(frame));
                let bytes = recorded_bytes(*frame).ok();
                advance_icons(&mut self.icons, &mut self.icon_changed, Some((*frame, &self.track.histories[..])), bytes.as_ref(), continuity)
            }
            _ => {
                self.track.forget();
                self.last = Some((hour, false));
                self.client_view = None;
                self.before = None;
                advance_icons(&mut self.icons, &mut self.icon_changed, None::<(&DecodedFrame, &[engaged::History])>, None, continuity)
            }
        };
        self.player = witness.as_ref().and_then(|_| player.as_ref()?.1).and_then(|(slot, raw)| (raw != 0).then_some(slot).flatten());
        let started = self.inherits;
        let engaged_own = continuity == Continuity::Load || !self.track.histories.iter().any(engaged::History::carries_unavailable);
        self.borrowed = if first { started && !whole_icons } else { started };
        self.inherits = started && !(engaged_own && whole_icons);
    }

    pub fn sides(&self, kind: usize) -> impl Iterator<Item = ((u64, u8), Engaged)> + '_ {
        self.track.histories[kind].sides()
    }

    pub fn icons(&self, kind: usize) -> &BTreeMap<u64, Kept> {
        self.icons[kind].live()
    }

    pub fn player(&self) -> Option<u32> {
        self.player
    }

    pub fn borrowed(&self) -> bool {
        self.borrowed
    }

    pub fn put(&self, out: &mut Vec<u8>) -> io::Result<()> {
        let mut before = Vec::new();
        if let Some(frame) = &self.before {
            frame.encode_checkpoint(&mut before)?;
        }
        codec::put_bytes(out, &before);
        for history in &self.track.histories {
            history.put(out);
        }
        for icons in &self.icons {
            icons.put(out);
        }
        match self.last {
            None => codec::put_u8(out, 0),
            Some((hour, read)) => {
                codec::put_u8(out, 1 + u8::from(read));
                codec::put_u64(out, u64::from(hour as u32));
            }
        }
        match &self.client_view {
            None => codec::put_u8(out, 0),
            Some((slot, raw, _)) => {
                codec::put_u8(out, 1);
                match slot {
                    None => codec::put_u8(out, 0),
                    Some(slot) => {
                        codec::put_u8(out, 1);
                        codec::put_u64(out, u64::from(*slot));
                    }
                }
                codec::put_u64(out, u64::from(*raw));
            }
        }
        match self.player {
            None => codec::put_u8(out, 0),
            Some(slot) => {
                codec::put_u8(out, 1);
                codec::put_u64(out, u64::from(slot));
            }
        }
        codec::put_bool(out, self.inherits);
        codec::put_bool(out, self.borrowed);
        Ok(())
    }

    pub fn take(bytes: &[u8]) -> io::Result<Self> {
        let invalid = |what: &str| io::Error::new(io::ErrorKind::InvalidData, format!("the engagement history's handed-over state does not read: {what}"));
        let mut input = codec::Input::new(bytes);
        let before = match input.bytes()? {
            [] => None,
            bytes => {
                let mut decoder = Decoder::new(bytes);
                let frame = DecodedFrame::decode_checkpoint(&mut decoder)?;
                decoder.finish()?;
                Some(frame)
            }
        };
        let snapshot = before.as_ref().map(read_inputs).transpose()?.map(Arc::new);
        let mut track = Track::default();
        track.sized();
        for history in &mut track.histories {
            *history = engaged::History::take(&mut input, snapshot.as_ref())?;
        }
        let icons = (0..ICON_KINDS).map(|_| IconFold::take(&mut input)).collect::<io::Result<Vec<_>>>()?;
        let last = match input.u8()? {
            0 => None,
            tag @ (1 | 2) => Some((input.u64()? as u32 as Hour, tag == 2)),
            _ => return Err(invalid("the last hour is neither absent, unread nor read")),
        };
        let client_view = match input.u8()? {
            0 => None,
            1 => {
                let slot = match input.u8()? {
                    0 => None,
                    1 => Some(input.u32()?),
                    _ => return Err(invalid("the client's slot is neither absent nor held")),
                };
                let raw = input.u32()?;
                let inputs = Arc::clone(snapshot.as_ref().ok_or_else(|| invalid("the client's view is held but its countries were not handed over"))?);
                Some((slot, raw, inputs))
            }
            _ => return Err(invalid("the client's view is neither absent nor held")),
        };
        let player = match input.u8()? {
            0 => None,
            1 => Some(input.u32()?),
            _ => return Err(invalid("the player is neither absent nor held")),
        };
        let inherits = input.bool()?;
        let borrowed = input.bool()?;
        input.end()?;
        Ok(Self { track, icons, icon_changed: vec![Vec::new(); ICON_KINDS], last, client_view, before, keep_before: true, player, inherits, borrowed })
    }
}

fn kept_inputs(frame: &DecodedFrame) -> DecodedFrame {
    let mut kept = DecodedFrame { branch: frame.branch, hour: frame.hour, tables: std::array::from_fn(|_| replay_frame::frame::not_selected()), metrics: Default::default() };
    for table in VIEWER_TABLES {
        kept.tables[table.index()] = frame.tables[table.index()].clone();
    }
    kept
}
