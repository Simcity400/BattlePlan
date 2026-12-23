
use super::{Columns, Content, Global};
use crate::owned::{Delta as Changes, Table as Mirror, Tables as Mirrors, complete, opaque, owner_rows, u32s};
use crate::{
    layers::Dirty,
    playhead_host::mirror::Cell,
};
use replay_data::rows::{Recorded, ReservedCountryIntelSample, ReservedReverseVisibilityInputs, ReverseZeroVisibilityInputs, TableId, ZeroSubjectInputs};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

type FastMap<K, V> = HashMap<K, V, foldhash::fast::RandomState>;
type FastSet<K> = HashSet<K, foldhash::fast::RandomState>;
use viewer_foundation::perspective::{
    active_war,
    intel_fraction,
    map_cutoff,
    map_intel_subject,
    network_term,
    saturate,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct Order {
    foreign: bool,
    slot: u32,
    native: u32,
    phase: u8,
    a: u64,
    b: u64,
    sub: u32,
}

#[derive(Clone, Copy, Debug)]
enum Action {
    Set,
    Stamp { from: u32, base: i32 },
    Network { raw_country: u32, state: u32 },
    Radar { raw_country: u32 },
}

#[derive(Clone, Copy, Debug)]
struct Term {
    order: Order,
    action: Action,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Source {
    Controlled(u32),
    Areas,
    Hosts,
    Occupied(u32),
    Division(u64),
    Fleet(u64),
    Task(u64),
    Radar(u128),
    Stationed,
}

const BEFORE: u8 = 0;
const INPUTS: u8 = 1;
const WALK: u8 = 2;
const INVASION: u8 = 3;

type ErrorKey = (u8, Order);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Owner {
    Source(Source),
    Province(u32),
    Sea(u64),
    Tables,
}

mod group {
    pub const COUNTRIES: u8 = 0;
    pub const PROVINCES: u8 = 1;
    pub const DIVISIONS: u8 = 2;
    pub const TASK_FORCES: u8 = 3;
    pub const STATE_VISIBILITY: u8 = 4;
    pub(crate) const TOPOLOGY: u8 = 5;
    pub const CONTROLLED: u8 = 6;
    pub const STATES: u8 = 7;
    pub const OCCUPIED: u8 = 8;
    pub const ROSTERS: u8 = 9;
    pub(crate) const FLEETS_INPUT: u8 = 10;
    pub const FLEETS: u8 = 11;
    pub(crate) const THEATRES_INPUT: u8 = 12;
    pub(crate) const OWN_THEATRES: u8 = 13;
    pub(crate) const VOLUNTEERS_HERE: u8 = 14;
    pub(crate) const AREAS_INPUT: u8 = 15;
    pub(crate) const STATIONED_INPUT: u8 = 16;
    pub(crate) const HOSTS_INPUT: u8 = 17;
    pub const HOSTS: u8 = 18;
    pub(crate) const RADAR_INPUT: u8 = 19;
    pub const RADAR: u8 = 20;
    pub const VIEWER: u8 = 21;
}

const PHASE_CONTROLLED: u8 = 0;
const PHASE_AREAS: u8 = 1;
const PHASE_HOSTS: u8 = 2;
const PHASE_OCCUPIED: u8 = 3;
const PHASE_DIVISIONS: u8 = 4;
const PHASE_TASKS: u8 = 5;
const PHASE_RADAR: u8 = 6;
const PHASE_STATIONED: u8 = 7;

fn at(group: u8, key: u128) -> Order {
    Order { phase: group, a: (key >> 64) as u64, b: key as u64, ..Order::default() }
}

struct Reads<'a> {
    content: &'a Content,
    global: &'a Global,
    columns: &'a Columns,
    mirrors: &'a Mirrors,
    provinces: Option<&'a Mirror>,
    prov_present: Option<Vec<bool>>,
    prov_controller: Option<Vec<Option<u32>>>,
    prov_state: Option<Vec<u32>>,
    raw_to_slot: Vec<Option<u32>>,
    zero_rows: std::sync::OnceLock<Vec<(u32, i64)>>,
    factions: std::sync::OnceLock<Result<FastMap<u32, Result<u64, &'static str>>, &'static str>>,
    reverse_vis: std::sync::OnceLock<Result<ReservedReverseVisibilityInputs, &'static str>>,
}

impl Reads<'_> {
    #[inline]
    fn link_slot(&self, raw: u32) -> Option<u32> {
        let idx = raw as usize;
        if idx < self.raw_to_slot.len() {
            self.raw_to_slot[idx]
        } else {
            self.global.links.get(&raw).copied()
        }
    }

    #[inline]
    fn slot(&self, raw: u32) -> Result<u32, &'static str> {
        if raw == 0 { Ok(0) } else { self.link_slot(raw).ok_or("visibility country link") }
    }

    #[inline]
    fn equal(&self, a: u32, b: u32) -> Result<bool, &'static str> {
        Ok(a == b || (a != 0 && b != 0 && self.slot(a)? == self.slot(b)?))
    }

    #[inline]
    fn owned(&self, raw: u32) -> Result<Option<u32>, &'static str> {
        if raw == 0 { Ok(None) } else { self.link_slot(raw).map(Some).ok_or("visibility country link") }
    }

    fn controller(&self, province: u32) -> Option<u32> {
        if let Some(dense) = &self.prov_controller {
            return dense.get(province as usize).copied().flatten();
        }
        let rows = self.provinces?;
        rows.number(self.columns.controller, rows.slot(u128::from(province))?).value()
    }

    fn present(&self, province: u32) -> bool {
        if let Some(dense) = &self.prov_present {
            return dense.get(province as usize).copied().unwrap_or(false);
        }
        self.provinces.is_some_and(|rows| rows.slot(u128::from(province)).is_some())
    }

    fn province_row(&self, province: u32) -> Option<(u32, u32)> {
        if let (Some(present), Some(ctrl), Some(state)) = (&self.prov_present, &self.prov_controller, &self.prov_state) {
            let at = province as usize;
            if present.get(at).copied().unwrap_or(false) {
                return Some((ctrl[at].unwrap_or(0), state[at]));
            }
            return None;
        }
        let rows = self.provinces?;
        let slot = rows.slot(u128::from(province))?;
        Some((rows.number(self.columns.controller, slot).value().unwrap_or(0), rows.number(self.columns.province_state, slot).value().unwrap_or(0)))
    }

    fn reserved(&self) -> Result<(&Mirror, u32), &'static str> {
        let rows = complete(self.mirrors, TableId::ReservedCountryNaming).ok_or("ReservedCountryNaming")?;
        let mut held = rows.rows();
        match (held.next(), held.next()) {
            (Some(slot), None) => Ok((rows, slot)),
            _ => Err("ReservedCountryNaming singleton"),
        }
    }

    fn reserved_faction(&self) -> Result<u64, &'static str> {
        let (rows, slot) = self.reserved()?;
        match rows.number(self.columns.reserved_faction, slot) {
            Cell::Value(faction) => Ok(faction),
            Cell::Missing => Err("ReservedCountryNaming.faction capture refused"),
            Cell::Unrecorded => Err("ReservedCountryNaming.faction not recorded"),
        }
    }

    fn faction_of(&self, target: u32) -> Result<Option<u64>, &'static str> {
        let map = self.factions.get_or_init(|| {
            let rows = complete(self.mirrors, TableId::FactionMembers).ok_or("FactionMembers")?;
            let mut out: FastMap<u32, Result<u64, &'static str>> = FastMap::default();
            for slot in rows.rows() {
                let Some(key) = rows.key(slot) else { continue };
                let country = self.slot(key as u32)?;
                let held = rows.number(self.columns.faction, slot).value().unwrap_or(0);
                if held == 0 {
                    return Err("FactionMembers has null faction identity");
                }
                match out.get_mut(&country) {
                    Some(Ok(previous)) if *previous != held => *out.get_mut(&country).unwrap() = Err("FactionMembers has inconsistent faction identity"),
                    Some(_) => {}
                    None => {
                        out.insert(country, Ok(held));
                    }
                }
            }
            Ok(out)
        });
        match map {
            Ok(m) => match m.get(&target) {
                Some(&Ok(f)) => Ok(Some(f)),
                Some(&Err(e)) => Err(e),
                None => Ok(None),
            },
            Err(e) => Err(e),
        }
    }

    fn reverse_zero_shared(&self, target: u32, hour: i32) -> Result<bool, &'static str> {
        let packet = self
            .reverse_vis
            .get_or_init(|| {
                let (rows, slot) = self.reserved()?;
                match opaque::<Option<ReservedReverseVisibilityInputs>>(rows, self.columns.reverse_visibility, slot) {
                    Ok(Recorded::Value(Some(packet))) => Ok(packet),
                    Ok(Recorded::Value(None)) | Err(_) => Err("ReservedCountryNaming.reverse_visibility capture refused"),
                    Ok(Recorded::NotRecorded) => Err("ReservedCountryNaming.reverse_visibility not recorded"),
                }
            })
            .as_ref()
            .map_err(|&e| e)?;
        if !packet.sample_hour.fresh_at(hour) {
            return Err("ReservedCountryNaming.reverse_visibility sample hour mismatch");
        }
        let cell = packet.cells.get(target as usize).and_then(Option::as_ref).ok_or("ReservedCountryNaming.reverse_visibility cell capture refused")?;
        if active_war(cell.war.ok_or("ReservedCountryNaming.reverse_visibility war capture refused")?)? {
            return Ok(false);
        }
        let faction = self.reserved_faction()?;
        if faction != 0 && (target == 0 || self.faction_of(target)? == Some(faction)) {
            return Ok(true);
        }
        let cell_target = cell.target.ok_or("ReservedCountryNaming.reverse_visibility target capture refused");
        let subject = cell.subject.as_ref().ok_or("ReservedCountryNaming.reverse_visibility subject capture refused")?;
        map_intel_subject(subject, &self.global.links, cell_target)
    }

    fn forward_zero_shared(&self, owner: u32) -> Result<bool, &'static str> {
        let rows = complete(self.mirrors, TableId::CountryCounterInputs).ok_or("CountryCounterInputs")?;
        let mut matching = rows.rows().filter(|&slot| rows.key(slot).is_some_and(|key| self.global.links.get(&(key as u32)) == Some(&owner)));
        let slot = matching.next().ok_or("CountryCounterInputs visibility owner missing")?;
        if matching.next().is_some() {
            return Err("CountryCounterInputs visibility owner duplicated");
        }
        let forward = opaque::<Option<ReverseZeroVisibilityInputs>>(rows, self.columns.forward_visibility, slot).unwrap_or(Recorded::Value(None));
        if !matches!(forward, Recorded::NotRecorded) {
            let cell = match forward {
                Recorded::Value(Some(cell)) => cell,
                _ => return Err("CountryCounterInputs.forward_visibility capture refused"),
            };
            if active_war(cell.war.ok_or("CountryCounterInputs.forward_visibility war capture refused")?)? {
                return Ok(false);
            }
            let faction = (|| -> Result<bool, &'static str> {
                let Some(faction) = self.faction_of(owner)? else { return Ok(false) };
                Ok(self.reserved_faction()? == faction)
            })();
            if faction == Ok(true) {
                return Ok(true);
            }
            let subject = (|| -> Result<bool, &'static str> {
                let target = cell.target.ok_or("CountryCounterInputs.forward_visibility target capture refused");
                let subject = cell.subject.as_ref().ok_or("CountryCounterInputs.forward_visibility subject capture refused")?;
                map_intel_subject(subject, &self.global.links, target)
            })();
            if subject == Ok(true) {
                return Ok(true);
            }
            faction?;
            return subject;
        }
        let war = match opaque::<Option<[u8; 2]>>(rows, self.columns.zero_war, slot) {
            Ok(Recorded::NotRecorded) => return Err("CountryCounterInputs.zero_war not recorded"),
            Ok(Recorded::Value(Some(war))) => war,
            _ => return Err("CountryCounterInputs.zero_war capture refused"),
        };
        if active_war(war)? {
            return Ok(false);
        }
        if let Some(faction) = self.faction_of(owner)?
            && self.reserved_faction()? == faction
        {
            return Ok(true);
        }
        let subject = match opaque::<Option<ZeroSubjectInputs>>(rows, self.columns.zero_subject, slot) {
            Ok(Recorded::NotRecorded) => return Err("CountryCounterInputs.zero_subject not recorded"),
            Ok(Recorded::Value(Some(subject))) => subject,
            _ => return Err("CountryCounterInputs.zero_subject capture refused"),
        };
        map_intel_subject(&subject, &self.global.links, Ok(0))
    }

    fn army(&self, owner: u32, target: u32) -> Result<i64, &'static str> {
        let rows = complete(self.mirrors, TableId::CountryIntel).ok_or("CountryIntel")?;
        Ok(self
            .global
            .raws
            .get(&owner)
            .into_iter()
            .flatten()
            .find_map(|&raw| rows.slot(u128::from(raw) << 32 | u128::from(target)).and_then(|slot| rows.number(self.columns.army, slot).value()))
            .unwrap_or(0))
    }

    fn zero_rows(&self) -> &[(u32, i64)] {
        self.zero_rows.get_or_init(|| {
            complete(self.mirrors, TableId::CountryIntel)
                .map(|rows| {
                    owner_rows(rows, 0)
                        .into_iter()
                        .map(|(target, slot)| (target, rows.number(self.columns.army, slot).value().unwrap_or(0)))
                        .collect()
                })
                .unwrap_or_default()
        })
    }

    fn zero_army(&self, raw_target: u32, target: u32, hour: i32) -> Result<i64, &'static str> {
        if raw_target as i32 <= 0 {
            return Ok(0);
        }
        if target > i32::MAX as u32 {
            return Err("CountryIntel owner0 target outside native index range");
        }
        let (rows, slot) = self.reserved()?;
        let sample = match opaque::<Option<ReservedCountryIntelSample>>(rows, self.columns.intel_sample, slot) {
            Ok(Recorded::NotRecorded) => return Err("ReservedCountryNaming.country_intel_sample not recorded"),
            Ok(Recorded::Value(Some(sample))) => sample,
            _ => return Err("ReservedCountryNaming.country_intel_sample capture refused"),
        };
        if sample.sample_hour > hour {
            return Err("ReservedCountryNaming.country_intel_sample is later than frame");
        }
        if sample.vector_count > i32::MAX as u32 {
            return Err("ReservedCountryNaming.country_intel_sample count outside native range");
        }
        complete(self.mirrors, TableId::CountryIntel).ok_or("CountryIntel")?;
        let zero_rows = self.zero_rows();
        if zero_rows.iter().any(|&(at, _)| at >= sample.vector_count) {
            return Err("CountryIntel owner0 keys outside admitted vector or duplicated");
        }
        if sample.vector_count > 0 && zero_rows.last().map(|&(at, _)| at) != Some(sample.vector_count - 1) {
            return Err("CountryIntel owner0 final sentinel missing");
        }
        if target >= sample.vector_count {
            return Ok(0);
        }
        Ok(zero_rows.binary_search_by_key(&target, |&(at, _)| at).map_or(0, |index| zero_rows[index].1))
    }

    fn hour(&self) -> i32 {
        self.provinces.and_then(Mirror::head).unwrap_or(0)
    }

    fn cutoff(&self, raw_a: u32, raw_b: u32) -> Result<i32, &'static str> {
        let Ok(fog) = &self.content.fog else { return Err("fog content (topology or NIntel defines) failed to load") };
        let cutoffs = &fog.defines.map_cutoffs;
        if cutoffs.len() < 2 {
            return Ok(0);
        }
        let a = self.slot(raw_a)?;
        let b = self.slot(raw_b)?;
        let relations = self.global.fog_relations.as_ref().map_err(|reason| *reason)?;
        let shared = if a == 0 {
            raw_b == 0 || self.reverse_zero_shared(b, self.hour())?
        } else if b == 0 {
            self.forward_zero_shared(a)?
        } else {
            relations.shared(a, b)
        };
        let fraction = if shared {
            100_000
        } else {
            let army = if a == 0 { self.zero_army(raw_b, b, self.hour())? } else { self.army(a, b)? };
            intel_fraction(army, fog.defines.intel_maximums[1])?
        };
        Ok(map_cutoff(cutoffs, fraction))
    }
}


#[derive(Default)]
pub(super) struct Fold {
    terms: Vec<Vec<Term>>,
    bytes: Vec<u8>,
    present: Vec<u32>,
    held: Vec<bool>,
    sources: FastMap<Source, (u32, u32)>,
    source_arena: Vec<(u32, Order)>,
    source_dead: usize,
    source_dirty: Vec<Source>,
    source_marked: FastSet<Source>,
    province_dirty: Dirty,
    controller_of: Vec<Option<u32>>,
    state_of: Vec<u32>,
    controlled: FastMap<u32, Vec<u32>>,
    states: FastMap<u32, Vec<u32>>,
    fleet_tasks: FastMap<u64, FastSet<u64>>,
    task_fleet: FastMap<u64, u64>,
    host_slots: FastSet<u32>,
    stationed_units: FastSet<u64>,
    cutoffs: FastMap<(u32, u32), (Result<i32, &'static str>, FastSet<u32>)>,
    pairs: FastMap<u32, Vec<(u32, u32)>>,
    cutoffs_stale: bool,
    zero_stale: bool,
    spent: [u64; 4],
    intel_changed: Vec<(u32, u32)>,
    sea: BTreeMap<u64, Result<Option<u32>, &'static str>>,
    sea_dirty: BTreeSet<u64>,
    errors: BTreeMap<ErrorKey, &'static str>,
    owned: FastMap<Owner, Vec<ErrorKey>>,
    rebuild: bool,
    direct_mode: bool,
    direct_dirty: bool,
    since: Option<u64>,
    marked: u64,
    scratch_present: Vec<bool>,
    scratch_controller: Vec<Option<u32>>,
    scratch_state: Vec<u32>,
    scratch_raw_to_slot: Vec<Option<u32>>,
    scratch_ctrl_slot: Vec<Option<u32>>,
    scratch_has_additive: Vec<bool>,
    scratch_additive_idx: Vec<u32>,
    scratch_next_bytes: Vec<u8>,
    pub(super) changed: crate::layers::Changed,
}

impl Fold {
    pub(super) fn mark_all(&mut self, frame: u64) {
        self.rebuild = true;
        self.direct_dirty = true;
        self.since.get_or_insert(frame);
    }

    pub(super) fn global_changed(&mut self, frame: u64, relations: bool) {
        self.cutoffs_stale = true;
        self.direct_dirty = true;
        if relations {
            self.sea_dirty.extend(self.sea.keys().copied());
            self.mark_source(Source::Stationed);
        }
        self.since.get_or_insert(frame);
    }

    pub(super) fn marked(&self) -> u64 {
        self.marked
    }

    pub(super) fn carried(&self) -> usize {
        self.source_dirty.len() + self.province_dirty.len() + self.sea_dirty.len() + self.intel_changed.len() + usize::from(self.rebuild) + usize::from(self.cutoffs_stale) + usize::from(self.zero_stale)
    }


    pub(super) fn byte_of(&self, province: u32) -> u8 {
        self.bytes.get(province as usize).copied().unwrap_or(0)
    }

    pub(super) fn touch_all(&mut self) {
        self.changed.everything();
    }


    pub(super) fn gap(&self, content: &Content) -> Option<&'static str> {
        if content.fog.is_err() {
            return Some("fog content (topology or NIntel defines) failed to load");
        }
        self.errors.values().next().copied()
    }

    pub(super) fn province_bytes_vecs(&self) -> (Vec<u32>, Vec<u8>) {
        let mut ids = Vec::with_capacity(self.present.len());
        let mut vals = Vec::with_capacity(self.present.len());
        for &id in &self.present {
            ids.push(id);
            vals.push(self.bytes.get(id as usize).copied().unwrap_or(0));
        }
        (ids, vals)
    }

    pub(super) fn sight(&self) -> BTreeMap<u64, u32> {
        self.sea.iter().filter_map(|(&division, sight)| sight.ok().flatten().map(|province| (division, province))).collect()
    }

    fn mark_source(&mut self, source: Source) -> u64 {
        if self.source_marked.insert(source) {
            self.source_dirty.push(source);
            1
        } else {
            0
        }
    }

    fn mark_province(&mut self, province: u32, frame: u64) {
        if self.province_dirty.mark(province, frame) {
            self.marked += 1;
        }
    }

    fn set_errors(&mut self, owner: Owner, errors: Vec<(ErrorKey, &'static str)>) {
        for key in self.owned.remove(&owner).unwrap_or_default() {
            self.errors.remove(&key);
        }
        if !errors.is_empty() {
            let keys = errors.iter().map(|(key, _)| *key).collect();
            self.errors.extend(errors);
            self.owned.insert(owner, keys);
        }
    }

    pub(super) fn status_changed(&mut self, table: TableId, mirror: &Mirror, frame: u64) -> u64 {
        if self.direct_mode {
            self.direct_dirty = true;
            self.since.get_or_insert(frame);
            return 1;
        }
        if self.rebuild {
            return 0;
        }
        self.cutoffs_stale = true;
        self.since.get_or_insert(frame);
        let keys: Vec<u128> = mirror.rows().filter_map(|slot| mirror.key(slot)).collect();
        let mut marked = 0;
        match table {
            TableId::Provinces => {
                self.mark_all(frame);
                return 1;
            }
            TableId::States | TableId::StateVisibility => {
                let states: Vec<u32> = self.states.keys().copied().chain(keys.iter().map(|&key| key as u32)).collect();
                for state in states {
                    marked += self.mark_source(Source::Occupied(state));
                }
            }
            TableId::Divisions => {
                for &key in &keys {
                    marked += self.mark_source(Source::Division(key as u64));
                    self.sea_dirty.insert(key as u64);
                }
                let held: Vec<Source> = self.sources.keys().filter(|source| matches!(source, Source::Division(_))).copied().collect();
                for source in held {
                    marked += self.mark_source(source);
                }
                let sea: Vec<u64> = self.sea.keys().copied().collect();
                self.sea_dirty.extend(sea);
                marked += self.mark_source(Source::Stationed);
            }
            TableId::DivisionMovement => {
                let sea: Vec<u64> = self.sea.keys().copied().collect();
                self.sea_dirty.extend(sea);
            }
            TableId::TaskForces | TableId::Fleets => {
                let tasks: Vec<u64> = self.task_fleet.keys().copied().collect();
                for task in tasks {
                    marked += self.mark_source(Source::Task(task));
                }
                if table == TableId::TaskForces {
                    for &key in &keys {
                        marked += self.mark_source(Source::Task(key as u64));
                    }
                } else {
                    for &key in &keys {
                        marked += self.mark_source(Source::Fleet(key as u64));
                    }
                }
                marked += self.mark_source(Source::Stationed);
            }
            TableId::LandTheatres | TableId::TheatreAreas | TableId::StationedUnits => {
                marked += self.mark_source(Source::Areas) + self.mark_source(Source::Stationed);
            }
            TableId::VolunteerHosts => marked += self.mark_source(Source::Hosts),
            TableId::RadarCoverage => {
                let held: Vec<Source> = self.sources.keys().filter(|source| matches!(source, Source::Radar(_))).copied().collect();
                for source in held.into_iter().chain(keys.iter().map(|&key| Source::Radar(key))) {
                    marked += self.mark_source(source);
                }
            }
            _ => {}
        }
        marked
    }

    pub(super) fn apply(&mut self, table: TableId, changes: &Changes, mirror: &Mirror, columns: &Columns, frame: u64) -> u64 {
        self.apply_inner(table, changes, mirror, columns, frame)
    }

    pub(super) fn apply_changes(&mut self, table: TableId, changes: &playhead::changes::Changes, mirror: &Mirror, columns: &Columns, frame: u64) -> u64 {
        self.apply_inner(table, changes, mirror, columns, frame)
    }

    fn apply_inner<C: StepChanges>(&mut self, table: TableId, changes: &C, mirror: &Mirror, columns: &Columns, frame: u64) -> u64 {
        if self.direct_mode {
            if matches!(
                table,
                TableId::Provinces
                    | TableId::States
                    | TableId::StateVisibility
                    | TableId::Divisions
                    | TableId::DivisionMovement
                    | TableId::TaskForces
                    | TableId::Fleets
                    | TableId::LandTheatres
                    | TableId::TheatreAreas
                    | TableId::StationedUnits
                    | TableId::VolunteerHosts
                    | TableId::RadarCoverage
                    | TableId::CountryIntel
                    | TableId::ReservedCountryNaming
                    | TableId::CountryCounterInputs
                    | TableId::FactionMembers
            ) {
                self.direct_dirty = true;
                self.since.get_or_insert(frame);
                return 1;
            }
            return 0;
        }
        if self.rebuild {
            return 0;
        }
        let keys = |changes: &C, wanted: &[usize]| -> Vec<u128> {
            let mut keys: Vec<u128> = changes.deleted_keys().iter().chain(changes.inserted_keys().iter()).copied().collect();
            changes.for_each_written(|col, slots| {
                if wanted.contains(&col) {
                    keys.extend(slots.iter().filter_map(|&slot| mirror.key(slot)));
                }
            });
            keys
        };
        let mut marked = 0;
        match table {
            TableId::Provinces => {
                if !changes.deleted_slots().is_empty() || !changes.inserted_slots().is_empty() {
                    self.mark_all(frame);
                    return 1;
                }
                let mut controllers = false;
                changes.for_each_written(|col, slots| {
                    if col == columns.controller.column && !slots.is_empty() {
                        controllers = true;
                    }
                });
                for key in keys(changes, &[columns.controller.column, columns.province_state.column]) {
                    marked += self.mark_source(Source::Controlled(key as u32));
                }
                if controllers {
                    self.sea_dirty.extend(self.sea.keys().copied());
                }
            }
            TableId::States | TableId::StateVisibility => {
                let wanted = [columns.state_owner.column, columns.state_controller.column, columns.network_modifier.column];
                for key in keys(changes, &wanted) {
                    marked += self.mark_source(Source::Occupied(key as u32));
                }
            }
            TableId::Divisions => {
                let wanted = [columns.roster_owner.column, columns.division_owner.column, columns.division_province.column, columns.reveal_skip.column];
                for key in keys(changes, &wanted) {
                    let division = key as u64;
                    marked += self.mark_source(Source::Division(division));
                    if self.stationed_units.contains(&division) {
                        marked += self.mark_source(Source::Stationed);
                    }
                    self.sea_dirty.insert(division);
                }
            }
            TableId::DivisionMovement => {
                for &key in changes.deleted_keys().iter().chain(changes.inserted_keys().iter()) {
                    self.sea_dirty.insert(key as u64);
                }
                for key in keys(changes, &[columns.path.column]) {
                    if self.sea.contains_key(&(key as u64)) {
                        self.sea_dirty.insert(key as u64);
                    }
                }
            }
            TableId::TaskForces => {
                for key in keys(changes, &[columns.task_fleet.column, columns.task_province.column, columns.task_owner.column]) {
                    marked += self.mark_source(Source::Task(key as u64));
                    if self.stationed_units.contains(&(key as u64)) {
                        marked += self.mark_source(Source::Stationed);
                    }
                }
            }
            TableId::Fleets => {
                for key in keys(changes, &[columns.fleet_owner.column]) {
                    marked += self.mark_source(Source::Fleet(key as u64));
                }
            }
            TableId::LandTheatres | TableId::TheatreAreas => {
                marked += self.mark_source(Source::Areas) + self.mark_source(Source::Stationed);
            }
            TableId::StationedUnits => marked += self.mark_source(Source::Stationed),
            TableId::VolunteerHosts => marked += self.mark_source(Source::Hosts),
            TableId::RadarCoverage => {
                for key in keys(changes, &[columns.radar_provinces.column]) {
                    marked += self.mark_source(Source::Radar(key));
                }
            }
            TableId::CountryIntel => {
                if self.cutoffs_stale {
                    return marked;
                }
                if changes.deleted_slots().len() + changes.inserted_slots().len() > 2048 {
                    self.cutoffs_stale = true;
                    self.intel_changed.clear();
                    return marked;
                }
                for key in keys(changes, &[columns.army.column]) {
                    let (owner, target) = ((key >> 32) as u32, key as u32);
                    if owner == 0 {
                        self.zero_stale = true;
                    } else {
                        self.intel_changed.push((owner, target));
                    }
                    if self.intel_changed.len() > 4096 {
                        self.cutoffs_stale = true;
                        self.intel_changed.clear();
                        break;
                    }
                }
            }
            TableId::ReservedCountryNaming | TableId::CountryCounterInputs | TableId::FactionMembers => self.zero_stale = true,
            _ => {}
        }
        if marked > 0 {
            self.since.get_or_insert(frame);
        }
        marked
    }

    fn start_over(&mut self, reads: &Reads<'_>, _frame: u64) {
        self.bytes.fill(0);
        self.present.clear();
        self.held.fill(false);
        self.sources.clear();
        self.source_arena.clear();
        self.source_dead = 0;
        self.source_dirty.clear();
        self.source_marked.clear();
        self.province_dirty.clear();
        self.controller_of.fill(None);
        self.state_of.fill(0);
        for s in self.controlled.values_mut() {
            s.clear();
        }
        for s in self.states.values_mut() {
            s.clear();
        }
        for s in self.fleet_tasks.values_mut() {
            s.clear();
        }
        self.task_fleet.clear();
        self.host_slots.clear();
        self.stationed_units.clear();
        self.cutoffs.clear();
        self.pairs.clear();
        self.cutoffs_stale = false;
        self.zero_stale = false;
        self.intel_changed.clear();
        self.sea.clear();
        self.sea_dirty.clear();
        self.errors.clear();
        self.owned.clear();
        self.rebuild = false;
        self.since = None;
        self.touch_all();
        if !reads.global.fog || reads.global.failed.is_some() {
            for t in &mut self.terms {
                t.clear();
            }
            return;
        }
        let mirrors = reads.mirrors;
        if let Some(present_flags) = reads.prov_present.as_deref() {
            let cap = present_flags.len();
            self.present.reserve(cap);
            for (id, &flag) in present_flags.iter().enumerate() {
                if flag {
                    self.present.push(id as u32);
                }
            }
            let cap = self.present.last().map_or(0, |&id| id as usize + 1);
            if self.held.len() < cap {
                self.held.resize(cap, false);
            } else {
                self.held.truncate(cap);
            }
            self.held[..cap].copy_from_slice(&present_flags[..cap]);
            if self.terms.len() < cap {
                self.terms.resize_with(cap, Vec::new);
            } else {
                self.terms.truncate(cap);
            }
            if self.bytes.len() < cap {
                self.bytes.resize(cap, 0);
            } else {
                self.bytes.truncate(cap);
            }
            if self.controller_of.len() < cap {
                self.controller_of.resize(cap, None);
            } else {
                self.controller_of.truncate(cap);
            }
            if self.state_of.len() < cap {
                self.state_of.resize(cap, 0);
            } else {
                self.state_of.truncate(cap);
            }
        } else if let Some(rows) = reads.provinces {
            self.present.extend(rows.rows().filter_map(|slot| rows.key(slot)).map(|key| key as u32));
            self.present.sort_unstable();
            self.present.dedup();
            let cap = self.present.last().map_or(0, |&id| id as usize + 1);
            if self.held.len() < cap {
                self.held.resize(cap, false);
            } else {
                self.held.truncate(cap);
            }
            for &id in &self.present {
                self.held[id as usize] = true;
            }
            if self.terms.len() < cap {
                self.terms.resize_with(cap, Vec::new);
            } else {
                self.terms.truncate(cap);
            }
            if self.bytes.len() < cap {
                self.bytes.resize(cap, 0);
            } else {
                self.bytes.truncate(cap);
            }
            if self.controller_of.len() < cap {
                self.controller_of.resize(cap, None);
            } else {
                self.controller_of.truncate(cap);
            }
            if self.state_of.len() < cap {
                self.state_of.resize(cap, 0);
            } else {
                self.state_of.truncate(cap);
            }
        }
        let present_len = self.present.len();
        self.source_dirty.reserve(4096);
        self.sources.reserve(4096);
        let global = reads.global;
        let content = reads.content;
        let fog_relations = global.fog_relations.as_ref().ok();
        let mut allied_cache: FastMap<u32, bool> = FastMap::default();
        let mut is_allied = |s: u32| -> bool {
            *allied_cache.entry(s).or_insert_with(|| {
                fog_relations.is_some_and(|rel| {
                    (s == global.ours && global.viewer.is_some())
                        || (s != global.ours && rel.allied_for_fog(s, global.ours) && global.natives.get(&s).is_some_and(|n| !n.is_empty()))
                })
            })
        };
        for i in 0..present_len {
            let id = self.present[i];
            let row = reads.province_row(id);
            let (raw, state) = row.unwrap_or((0, 0));
            let owned = if row.is_some() { reads.owned(raw) } else { Ok(None) };
            let slot = owned.ok().flatten();
            let at_id = id as usize;
            self.controller_of[at_id] = slot;
            if let Some(new) = slot {
                self.controlled.entry(new).or_default().push(id);
            }
            let next_state = if row.is_some() { state } else { 0 };
            self.state_of[at_id] = next_state;
            if next_state != 0 {
                self.states.entry(next_state).or_default().push(id);
            }
            let allied = slot.is_some_and(&mut is_allied);
            if allied {
                self.source_dirty.push(Source::Controlled(id));
            } else {
                let bad_topo = row.is_some() && content.neighbors(id).is_none();
                if bad_topo || owned.is_err() {
                    let mut errors = Vec::with_capacity(2);
                    if bad_topo {
                        errors.push(((INPUTS, at(group::TOPOLOGY, u128::from(id))), "visibility province topology"));
                    }
                    if let Err(reason) = owned {
                        errors.push(((INPUTS, at(group::CONTROLLED, u128::from(id))), reason));
                    }
                    self.set_errors(Owner::Source(Source::Controlled(id)), errors);
                }
            }
        }
        if let Some(states_rows) = complete(mirrors, TableId::States) {
            let cols = reads.columns;
            for slot in states_rows.rows() {
                if let Some(key) = states_rows.key(slot) {
                    let owner = states_rows.number(cols.state_owner, slot).value().unwrap_or(0);
                    let controller = states_rows.number(cols.state_controller, slot).value().unwrap_or(0);
                    if owner != controller {
                        match reads.owned(owner) {
                            Ok(Some(c)) if !is_allied(c) => {}
                            Ok(None) => {}
                            _ => {
                                self.source_dirty.push(Source::Occupied(key as u32));
                            }
                        }
                    } else if reads.slot(owner).is_err() || reads.owned(owner).is_err() {
                        self.source_dirty.push(Source::Occupied(key as u32));
                    }
                }
            }
        }
        if let Some(divisions) = mirrors.get(TableId::Divisions) {
            let cols = reads.columns;
            let div_complete = complete(mirrors, TableId::Divisions).is_some();
            for slot in divisions.rows() {
                if let Some(key) = divisions.key(slot) {
                    let div = key as u64;
                    let prov = divisions.number(cols.division_province, slot).value().unwrap_or(0);
                    if reads.content.sea(prov) {
                        self.sea_dirty.insert(div);
                    }
                    if div_complete {
                        let roster = divisions.number(cols.roster_owner, slot).value().unwrap_or(0);
                        match reads.owned(roster) {
                            Ok(Some(c)) if is_allied(c) => {
                                let skip = divisions.number(cols.reveal_skip, slot).value().unwrap_or(0);
                                if skip == 0 && prov != 0 {
                                    self.source_dirty.push(Source::Division(div));
                                }
                            }
                            Ok(_) => {}
                            Err(_) => {
                                self.source_dirty.push(Source::Division(div));
                            }
                        }
                    }
                }
            }
        }
        let fleets_table = complete(mirrors, TableId::Fleets);
        if let Some(fleets) = fleets_table {
            let cols = reads.columns;
            for slot in fleets.rows() {
                if let Some(key) = fleets.key(slot)
                    && let Err(reason) = reads.owned(fleets.number(cols.fleet_owner, slot).value().unwrap_or(0))
                {
                    let fleet = key as u64;
                    self.set_errors(Owner::Source(Source::Fleet(fleet)), vec![((INPUTS, at(group::FLEETS, key)), reason)]);
                }
            }
        }
        if let Some(tasks) = complete(mirrors, TableId::TaskForces) {
            let cols = reads.columns;
            for slot in tasks.rows() {
                let Some(key) = tasks.key(slot) else { continue };
                let task = key as u64;
                let fleet = tasks.number(cols.task_fleet, slot).value().unwrap_or(0);
                let province = tasks.number(cols.task_province, slot).value().unwrap_or(0);
                self.task_fleet.insert(task, fleet);
                self.fleet_tasks.entry(fleet).or_default().insert(task);
                if province != 0
                    && let Some(fleets) = fleets_table
                    && let Some(fslot) = fleets.slot(u128::from(fleet))
                    && let Some(raw) = fleets.number(cols.fleet_owner, fslot).value()
                    && let Ok(Some(c)) = reads.owned(raw)
                    && is_allied(c)
                {
                    self.source_dirty.push(Source::Task(task));
                }
            }
        }
        if let Some(radars) = complete(mirrors, TableId::RadarCoverage) {
            for slot in radars.rows() {
                if let Some(key) = radars.key(slot) {
                    let raw = (key >> 32) as u32;
                    match reads.owned(raw) {
                        Ok(Some(c)) if is_allied(c) => {
                            self.source_dirty.push(Source::Radar(key));
                        }
                        Ok(_) => {}
                        Err(_) => {
                            self.source_dirty.push(Source::Radar(key));
                        }
                    }
                }
            }
        }
        for source in [Source::Areas, Source::Hosts, Source::Stationed] {
            self.source_dirty.push(source);
        }
        self.cutoffs_stale = true;
        self.tables_errors(reads);
    }

    fn tables_errors(&mut self, reads: &Reads<'_>) {
        let mut errors = Vec::new();
        for (group, table, name) in [
            (group::COUNTRIES, TableId::Countries, "Countries"),
            (group::PROVINCES, TableId::Provinces, "Provinces"),
            (group::DIVISIONS, TableId::Divisions, "Divisions"),
            (group::TASK_FORCES, TableId::TaskForces, "TaskForces"),
            (group::STATE_VISIBILITY, TableId::StateVisibility, "StateVisibility"),
            (group::STATES, TableId::States, "States"),
            (group::FLEETS_INPUT, TableId::Fleets, "Fleets"),
            (group::THEATRES_INPUT, TableId::LandTheatres, "LandTheatres"),
            (group::AREAS_INPUT, TableId::TheatreAreas, "TheatreAreas"),
            (group::STATIONED_INPUT, TableId::StationedUnits, "StationedUnits"),
            (group::HOSTS_INPUT, TableId::VolunteerHosts, "VolunteerHosts"),
            (group::RADAR_INPUT, TableId::RadarCoverage, "RadarCoverage"),
        ] {
            if complete(reads.mirrors, table).is_none() {
                errors.push(((INPUTS, at(group, 0)), name));
            }
        }
        if reads.global.viewer.is_none() {
            errors.push(((INPUTS, at(group::VIEWER, 0)), "visibility viewing country"));
        }
        let global = reads.global;
        if let Err(reason) = &global.relations {
            errors.push(((BEFORE, Order::default()), *reason));
        } else if let Err(reason) = &global.fog_relations {
            errors.push(((BEFORE, Order { sub: 1, ..Order::default() }), *reason));
        }
        if complete(reads.mirrors, TableId::Divisions).is_none() {
            errors.push(((INVASION, Order::default()), "Divisions"));
        } else if complete(reads.mirrors, TableId::DivisionMovement).is_none() {
            errors.push(((INVASION, Order { sub: 1, ..Order::default() }), "DivisionMovement"));
        }
        self.set_errors(Owner::Tables, errors);
    }

    fn for_each_walked(global: &Global, country: u32, mut f: impl FnMut(Order, u32)) {
        let Ok(relations) = &global.fog_relations else { return };
        if country == global.ours {
            if let Some(native) = global.viewer {
                f(Order { foreign: false, slot: country, native, ..Order::default() }, native);
            }
            return;
        }
        if !relations.allied_for_fog(country, global.ours) {
            return;
        }
        if let Some(natives) = global.natives.get(&country) {
            for &native in natives {
                f(Order { foreign: true, slot: country, native, ..Order::default() }, native);
            }
        }
    }

    fn reveal(content: &Content, province: u32, base: i32, order: Order, out: &mut Vec<(u32, Order, Action)>) {
        out.push((province, order, Action::Set));
        Self::neighbors(content, province, base, Order { sub: order.sub + 1, ..order }, out);
    }

    fn neighbors(content: &Content, province: u32, base: i32, order: Order, out: &mut Vec<(u32, Order, Action)>) {
        for (index, &next) in content.neighbors(province).into_iter().flatten().enumerate() {
            if content.land(next) {
                out.push((next, Order { sub: order.sub + index as u32, ..order }, Action::Stamp { from: province, base }));
            }
        }
    }

    fn generate_bulk_readonly(
        &self,
        source: Source,
        reads: &Reads<'_>,
        terms: &mut Vec<(u32, Order, Action)>,
        errors: &mut Vec<(ErrorKey, &'static str)>,
    ) {
        let (content, global, columns, mirrors) = (reads.content, reads.global, reads.columns, reads.mirrors);
        match source {
            Source::Controlled(id) => {
                let at_id = id as usize;
                let slot = self.controller_of.get(at_id).copied().flatten();
                if slot.is_some() && content.neighbors(id).is_none() {
                    errors.push(((INPUTS, at(group::TOPOLOGY, u128::from(id))), "visibility province topology"));
                }
                if let Some(slot) = slot {
                    Self::for_each_walked(global, slot, |order, _| {
                        Self::reveal(content, id, 150, Order { phase: PHASE_CONTROLLED, a: u64::from(id), ..order }, terms);
                    });
                }
            }
            Source::Occupied(state) => {
                if let Some(rows) = complete(mirrors, TableId::States)
                    && let Some(slot) = rows.slot(u128::from(state))
                {
                    let owner = rows.number(columns.state_owner, slot).value().unwrap_or(0);
                    let controller = rows.number(columns.state_controller, slot).value().unwrap_or(0);
                    let canonical = |raw| reads.slot(raw);
                    let decided = (|| -> Result<Option<u32>, &'static str> {
                        let differs = canonical(owner)? != canonical(controller)?;
                        let owned = reads.owned(owner)?;
                        Ok(owned.filter(|_| differs))
                    })();
                    match decided {
                        Err(reason) => errors.push(((INPUTS, at(group::OCCUPIED, u128::from(state))), reason)),
                        Ok(Some(country)) => {
                            let network = complete(mirrors, TableId::StateVisibility).and_then(|networks| networks.slot(u128::from(state)));
                            if network.is_some()
                                && let Some(provinces) = self.states.get(&state)
                            {
                                Self::for_each_walked(global, country, |order, native| {
                                    for &province in provinces {
                                        terms.push((province, Order { phase: PHASE_OCCUPIED, a: u64::from(state), b: u64::from(province), ..order }, Action::Network { raw_country: native, state }));
                                    }
                                });
                            }
                        }
                        Ok(None) => {}
                    }
                }
            }
            Source::Division(division) => {
                if let Some(rows) = complete(mirrors, TableId::Divisions)
                    && let Some(slot) = rows.slot(u128::from(division))
                {
                    let roster = rows.number(columns.roster_owner, slot).value().unwrap_or(0);
                    match reads.owned(roster) {
                        Err(reason) => errors.push(((INPUTS, at(group::ROSTERS, u128::from(division))), reason)),
                        Ok(Some(country)) => {
                            let skip = rows.number(columns.reveal_skip, slot).value().unwrap_or(0);
                            let province = rows.number(columns.division_province, slot).value().unwrap_or(0);
                            if skip == 0 && province != 0 {
                                Self::for_each_walked(global, country, |order, _| {
                                    Self::reveal(content, province, 250, Order { phase: PHASE_DIVISIONS, a: division, ..order }, terms);
                                });
                            }
                        }
                        Ok(None) => {}
                    }
                }
            }
            Source::Task(task) => {
                if let Some(rows) = complete(mirrors, TableId::TaskForces)
                    && let Some(slot) = rows.slot(u128::from(task))
                {
                    let fleet = rows.number(columns.task_fleet, slot).value().unwrap_or(0);
                    let province = rows.number(columns.task_province, slot).value().unwrap_or(0);
                    if province != 0 {
                        let owner = complete(mirrors, TableId::Fleets)
                            .and_then(|frows| frows.slot(u128::from(fleet)).and_then(|fslot| frows.number(columns.fleet_owner, fslot).value()));
                        if let Some(Ok(Some(country))) = owner.map(|raw| reads.owned(raw)) {
                            Self::for_each_walked(global, country, |order, _| {
                                let order = Order { phase: PHASE_TASKS, a: fleet, b: task, ..order };
                                if !reads.present(province) {
                                    errors.push(((WALK, order), "visibility source province"));
                                } else {
                                    Self::neighbors(content, province, 250, order, terms);
                                }
                            });
                        }
                    }
                }
            }
            Source::Radar(key) => {
                if let Some(rows) = complete(mirrors, TableId::RadarCoverage)
                    && let Some(slot) = rows.slot(key)
                {
                    let raw = (key >> 32) as u32;
                    match reads.owned(raw) {
                        Err(reason) => errors.push(((INPUTS, at(group::RADAR, key)), reason)),
                        Ok(Some(country)) => {
                            Self::for_each_walked(global, country, |order, native| {
                                for (index, province) in u32s(rows, columns.radar_provinces, slot).enumerate() {
                                    terms.push((province, Order { phase: PHASE_RADAR, a: u64::from(key as u32), b: key as u64 >> 32, sub: index as u32, ..order }, Action::Radar { raw_country: native }));
                                }
                            });
                        }
                        Ok(None) => {}
                    }
                }
            }
            _ => {}
        }
    }

    fn generate(
        &mut self,
        source: Source,
        reads: &Reads<'_>,
        frame: u64,
        bulk: bool,
        terms: &mut Vec<(u32, Order, Action)>,
        errors: &mut Vec<(ErrorKey, &'static str)>,
    ) {
        let (content, global, columns, mirrors) = (reads.content, reads.global, reads.columns, reads.mirrors);
        terms.clear();
        errors.clear();
        match source {
            Source::Controlled(id) => {
                if bulk {
                    let at_id = id as usize;
                    let slot = self.controller_of.get(at_id).copied().flatten();
                    if slot.is_some() && content.neighbors(id).is_none() {
                        errors.push(((INPUTS, at(group::TOPOLOGY, u128::from(id))), "visibility province topology"));
                    }
                    if let Some(slot) = slot {
                        Self::for_each_walked(global, slot, |order, _| {
                            Self::reveal(content, id, 150, Order { phase: PHASE_CONTROLLED, a: u64::from(id), ..order }, terms);
                        });
                    }
                } else {
                    let row = reads.province_row(id);
                    let (raw, state) = row.unwrap_or((0, 0));
                    if row.is_some() && content.neighbors(id).is_none() {
                        errors.push(((INPUTS, at(group::TOPOLOGY, u128::from(id))), "visibility province topology"));
                    }
                    let owned = if row.is_some() { reads.owned(raw) } else { Ok(None) };
                    if let Err(reason) = owned {
                        errors.push(((INPUTS, at(group::CONTROLLED, u128::from(id))), reason));
                    }
                    let slot = owned.ok().flatten();
                    let at_id = id as usize;
                    if at_id >= self.controller_of.len() {
                        self.controller_of.resize(at_id + 1, None);
                        self.state_of.resize(at_id + 1, 0);
                    }
                    let old = std::mem::replace(&mut self.controller_of[at_id], slot);
                    if old != slot {
                        if let Some(old) = old {
                            if let Some(list) = self.controlled.get_mut(&old)
                                && let Ok(pos) = list.binary_search(&id)
                            {
                                list.remove(pos);
                            }
                        }
                        if let Some(new) = slot {
                            let list = self.controlled.entry(new).or_default();
                            if let Err(pos) = list.binary_search(&id) {
                                list.insert(pos, id);
                            }
                        }
                        if old.is_some_and(|old| self.host_slots.contains(&old)) || slot.is_some_and(|new| self.host_slots.contains(&new)) {
                            self.mark_source(Source::Hosts);
                        }
                        self.mark_province(id, frame);
                        for &next in content.neighbors(id).into_iter().flatten() {
                            self.mark_province(next, frame);
                        }
                    }
                    let next_state = if row.is_some() { state } else { 0 };
                    let old_state = std::mem::replace(&mut self.state_of[at_id], next_state);
                    if old_state != next_state {
                        if old_state != 0 {
                            if let Some(list) = self.states.get_mut(&old_state)
                                && let Ok(pos) = list.binary_search(&id)
                            {
                                list.remove(pos);
                            }
                            self.mark_source(Source::Occupied(old_state));
                        }
                        if next_state != 0 {
                            let list = self.states.entry(next_state).or_default();
                            if let Err(pos) = list.binary_search(&id) {
                                list.insert(pos, id);
                            }
                            self.mark_source(Source::Occupied(next_state));
                        }
                    }
                    if let Some(slot) = slot {
                        Self::for_each_walked(global, slot, |order, _| {
                            Self::reveal(content, id, 150, Order { phase: PHASE_CONTROLLED, a: u64::from(id), ..order }, terms);
                        });
                    }
                }
            }
            Source::Occupied(state) => {
                if let Some(rows) = complete(mirrors, TableId::States)
                    && let Some(slot) = rows.slot(u128::from(state))
                {
                    let owner = rows.number(columns.state_owner, slot).value().unwrap_or(0);
                    let controller = rows.number(columns.state_controller, slot).value().unwrap_or(0);
                    let canonical = |raw| reads.slot(raw);
                    let decided = (|| -> Result<Option<u32>, &'static str> {
                        let differs = canonical(owner)? != canonical(controller)?;
                        let owned = reads.owned(owner)?;
                        Ok(owned.filter(|_| differs))
                    })();
                    match decided {
                        Err(reason) => errors.push(((INPUTS, at(group::OCCUPIED, u128::from(state))), reason)),
                        Ok(Some(country)) => {
                            let network = complete(mirrors, TableId::StateVisibility).and_then(|networks| networks.slot(u128::from(state)));
                            if network.is_some()
                                && let Some(provinces) = self.states.get(&state)
                            {
                                Self::for_each_walked(global, country, |order, native| {
                                    for &province in provinces {
                                        terms.push((province, Order { phase: PHASE_OCCUPIED, a: u64::from(state), b: u64::from(province), ..order }, Action::Network { raw_country: native, state }));
                                    }
                                });
                            }
                        }
                        Ok(None) => {}
                    }
                }
            }
            Source::Division(division) => {
                if let Some(rows) = complete(mirrors, TableId::Divisions)
                    && let Some(slot) = rows.slot(u128::from(division))
                {
                    let roster = rows.number(columns.roster_owner, slot).value().unwrap_or(0);
                    match reads.owned(roster) {
                        Err(reason) => errors.push(((INPUTS, at(group::ROSTERS, u128::from(division))), reason)),
                        Ok(Some(country)) => {
                            let skip = rows.number(columns.reveal_skip, slot).value().unwrap_or(0);
                            let province = rows.number(columns.division_province, slot).value().unwrap_or(0);
                            if skip == 0 && province != 0 {
                                Self::for_each_walked(global, country, |order, _| {
                                    Self::reveal(content, province, 250, Order { phase: PHASE_DIVISIONS, a: division, ..order }, terms);
                                });
                            }
                        }
                        Ok(None) => {}
                    }
                }
            }
            Source::Fleet(fleet) => {
                if let Some(rows) = complete(mirrors, TableId::Fleets)
                    && let Some(slot) = rows.slot(u128::from(fleet))
                    && let Err(reason) = reads.owned(rows.number(columns.fleet_owner, slot).value().unwrap_or(0))
                {
                    errors.push(((INPUTS, at(group::FLEETS, u128::from(fleet))), reason));
                }
                let tasks: Vec<u64> = self.fleet_tasks.get(&fleet).into_iter().flatten().copied().collect();
                tasks.into_iter().for_each(|task| {
                    self.mark_source(Source::Task(task));
                });
            }
            Source::Task(task) => {
                let row = complete(mirrors, TableId::TaskForces).and_then(|rows| rows.slot(u128::from(task)).map(|slot| (rows, slot)));
                let fleet = row.map(|(rows, slot)| (rows.number(columns.task_fleet, slot).value().unwrap_or(0), rows.number(columns.task_province, slot).value().unwrap_or(0)));
                let old = match fleet {
                    Some((fleet, _)) => self.task_fleet.insert(task, fleet),
                    None => self.task_fleet.remove(&task),
                };
                if old != fleet.map(|(fleet, _)| fleet) {
                    if let Some(old) = old {
                        self.fleet_tasks.entry(old).or_default().remove(&task);
                    }
                    if let Some((new, _)) = fleet {
                        self.fleet_tasks.entry(new).or_default().insert(task);
                    }
                }
                if let Some((fleet, province)) = fleet.filter(|&(_, province)| province != 0) {
                    let owner = complete(mirrors, TableId::Fleets).and_then(|rows| rows.slot(u128::from(fleet)).and_then(|slot| rows.number(columns.fleet_owner, slot).value()));
                    if let Some(Ok(Some(country))) = owner.map(|raw| reads.owned(raw)) {
                        Self::for_each_walked(global, country, |order, _| {
                            let order = Order { phase: PHASE_TASKS, a: fleet, b: task, ..order };
                            if !reads.present(province) {
                                errors.push(((WALK, order), "visibility source province"));
                            } else {
                                Self::neighbors(content, province, 250, order, terms);
                            }
                        });
                    }
                }
            }
            Source::Radar(key) => {
                if let Some(rows) = complete(mirrors, TableId::RadarCoverage)
                    && let Some(slot) = rows.slot(key)
                {
                    let raw = (key >> 32) as u32;
                    match reads.owned(raw) {
                        Err(reason) => errors.push(((INPUTS, at(group::RADAR, key)), reason)),
                        Ok(Some(country)) => {
                            Self::for_each_walked(global, country, |order, native| {
                                for (index, province) in u32s(rows, columns.radar_provinces, slot).enumerate() {
                                    terms.push((province, Order { phase: PHASE_RADAR, a: u64::from(key as u32), b: key as u64 >> 32, sub: index as u32, ..order }, Action::Radar { raw_country: native }));
                                }
                            });
                        }
                        Ok(None) => {}
                    }
                }
            }
            Source::Areas | Source::Stationed => self.theatres(source, reads, terms, errors),
            Source::Hosts => {
                self.host_slots.clear();
                if let Some(rows) = complete(mirrors, TableId::VolunteerHosts) {
                    let mut keys: Vec<(u128, u32)> = rows.rows().filter_map(|slot| rows.key(slot).map(|key| (key, slot))).collect();
                    keys.sort_unstable();
                    for (key, slot) in keys {
                        match reads.owned((key >> 32) as u32) {
                            Err(reason) => errors.push(((INPUTS, at(group::HOSTS, key)), reason)),
                            Ok(Some(country)) if country == global.ours => {
                                let order = Order { foreign: false, slot: global.ours, native: global.viewer.unwrap_or(0), phase: PHASE_HOSTS, a: (key >> 64) as u64, b: key as u64, ..Order::default() };
                                match reads.slot(rows.number(columns.host, slot).value().unwrap_or(0)) {
                                    Err(reason) => errors.push(((WALK, order), reason)),
                                    Ok(host) => {
                                        self.host_slots.insert(host);
                                        if global.viewer.is_some()
                                            && global.fog_relations.is_ok()
                                            && let Some(provinces) = self.controlled.get(&host)
                                        {
                                            for &province in provinces {
                                                Self::reveal(content, province, 150, Order { sub: province * 64, ..order }, terms);
                                            }
                                        }
                                    }
                                }
                            }
                            Ok(_) => {}
                        }
                    }
                }
            }
        }
    }

    fn theatres(&mut self, source: Source, reads: &Reads<'_>, terms: &mut Vec<(u32, Order, Action)>, errors: &mut Vec<(ErrorKey, &'static str)>) {
        let (content, global, columns, mirrors) = (reads.content, reads.global, reads.columns, reads.mirrors);
        let Some(theatres) = complete(mirrors, TableId::LandTheatres) else { return };
        let mut rows: Vec<(u64, u32, u32, u32, i32)> = theatres
            .rows()
            .filter_map(|slot| {
                let key = theatres.key(slot)? as u64;
                Some((key, slot, theatres.number(columns.theatre_owner, slot).value().unwrap_or(0), theatres.number(columns.theatre_ordinal, slot).value().unwrap_or(0), theatres.number(columns.volunteers, slot).value().unwrap_or(0)))
            })
            .collect();
        rows.sort_unstable();
        let mut owners = BTreeMap::new();
        for &(id, _, owner, _, volunteers) in &rows {
            match reads.owned(owner) {
                Err(reason) => {
                    errors.push(((INPUTS, at(group::OWN_THEATRES, u128::from(id))), reason));
                    continue;
                }
                Ok(slot) => {
                    owners.insert(id, slot);
                }
            }
            if volunteers > 0
                && let Err(reason) = reads.slot(volunteers as u32)
            {
                errors.push(((INPUTS, at(group::VOLUNTEERS_HERE, u128::from(id))), reason));
            }
        }
        if source == Source::Areas {
            let Some(viewer) = global.viewer.filter(|_| global.fog_relations.is_ok()) else { return };
            let Some(areas) = complete(mirrors, TableId::TheatreAreas) else { return };
            let matching: Vec<u64> = rows
                .iter()
                .filter_map(|&(id, _, _, _, volunteers)| {
                    (volunteers > 0 && owners.get(&id) == Some(&Some(global.ours))).then_some(id)
                })
                .collect();
            if matching.is_empty() {
                return;
            }
            let mut by_theatre: BTreeMap<u64, Vec<(u32, u32)>> = BTreeMap::new();
            for slot in areas.rows() {
                if let Some(key) = areas.key(slot) {
                    let tid = (key >> 32) as u64;
                    if matching.binary_search(&tid).is_ok() {
                        by_theatre.entry(tid).or_default().push((key as u32, slot));
                    }
                }
            }
            for id in matching {
                let mut held = by_theatre.remove(&id).unwrap_or_default();
                held.sort_unstable();
                for (ordinal, slot) in held {
                    let provinces: Vec<u32> = u32s(areas, columns.area_provinces, slot).collect();
                    if provinces.is_empty() {
                        break;
                    }
                    for (index, province) in provinces.into_iter().enumerate() {
                        let order = Order { foreign: false, slot: global.ours, native: viewer, phase: PHASE_AREAS, a: id, b: u64::from(ordinal), sub: index as u32 * 64 };
                        Self::reveal(content, province, 150, order, terms);
                    }
                }
            }
            return;
        }
        self.stationed_units.clear();
        let Ok(relations) = &global.fog_relations else { return };
        let Some(stationed) = complete(mirrors, TableId::StationedUnits) else { return };
        let mut chosen: BTreeMap<u32, (u32, u64)> = BTreeMap::new();
        for &(id, _, _, ordinal, volunteers) in &rows {
            let Some(Some(country)) = owners.get(&id) else { continue };
            if volunteers <= 0 || reads.slot(volunteers as u32) != Ok(global.ours) {
                continue;
            }
            let held = chosen.entry(*country).or_insert((ordinal, id));
            if ordinal < held.0 {
                *held = (ordinal, id);
            }
        }
        chosen.retain(|&country, _| country != global.ours && !relations.allied_for_fog(country, global.ours));
        if chosen.is_empty() {
            return;
        }
        let mut wanted_theatres: Vec<u64> = chosen.values().map(|&(_, t)| t).collect();
        wanted_theatres.sort_unstable();
        wanted_theatres.dedup();
        let mut by_theatre: BTreeMap<u64, Vec<(u32, u32)>> = BTreeMap::new();
        for slot in stationed.rows() {
            if let Some(key) = stationed.key(slot) {
                let tid = (key >> 32) as u64;
                if wanted_theatres.binary_search(&tid).is_ok() {
                    by_theatre.entry(tid).or_default().push((key as u32, slot));
                }
            }
        }
        for (country, (_, theatre)) in chosen {
            for &native in global.natives.get(&country).into_iter().flatten() {
                let place = Order { foreign: true, slot: country, native, phase: PHASE_STATIONED, ..Order::default() };
                let mut held = by_theatre.get(&theatre).cloned().unwrap_or_default();
                held.sort_unstable();
                for (ordinal, slot) in held {
                    let order = Order { a: u64::from(ordinal), ..place };
                    let unit = stationed.number(columns.stationed_unit, slot).value().unwrap_or(0);
                    self.stationed_units.insert(unit);
                    let found = complete(mirrors, TableId::Divisions)
                        .and_then(|rows| rows.slot(u128::from(unit)).map(|slot| (rows.number(columns.division_owner, slot).value().unwrap_or(0), rows.number(columns.division_province, slot).value().unwrap_or(0))))
                        .or_else(|| {
                            complete(mirrors, TableId::TaskForces).and_then(|rows| rows.slot(u128::from(unit)).map(|slot| (rows.number(columns.task_owner, slot).value().unwrap_or(0), rows.number(columns.task_province, slot).value().unwrap_or(0))))
                        });
                    let Some((owner, province)) = found else {
                        errors.push(((WALK, order), "StationedUnits unit"));
                        break;
                    };
                    match reads.slot(owner) {
                        Err(reason) => {
                            errors.push(((WALK, order), reason));
                            break;
                        }
                        Ok(slot) if slot == global.ours && province != 0 => Self::reveal(content, province, 250, Order { sub: 0, ..order }, terms),
                        Ok(_) => {}
                    }
                }
            }
        }
    }

    fn regenerate(
        &mut self,
        source: Source,
        reads: &Reads<'_>,
        frame: u64,
        bulk: bool,
        terms: &mut Vec<(u32, Order, Action)>,
        errors: &mut Vec<(ErrorKey, &'static str)>,
    ) {
        self.generate(source, reads, frame, bulk, terms, errors);
        if !bulk {
            if let Some((start, len)) = self.sources.remove(&source) {
                let range = start as usize..(start + len) as usize;
                for idx in range {
                    let (province, order) = self.source_arena[idx];
                    if let Some(held) = self.terms.get_mut(province as usize)
                        && let Ok(index) = held.binary_search_by(|term| term.order.cmp(&order))
                    {
                        held.remove(index);
                    }
                    self.mark_province(province, frame);
                }
                self.source_dead += len as usize;
            }
        }
        if !terms.is_empty() {
            let start = self.source_arena.len() as u32;
            self.source_arena.reserve(terms.len());
            for &(province, order, action) in terms.iter() {
                let at = province as usize;
                if at >= self.terms.len() {
                    self.terms.resize_with(at + 1, Vec::new);
                    self.bytes.resize(at + 1, 0);
                }
                let held = &mut self.terms[at];
                if bulk {
                    held.push(Term { order, action });
                    if held.len() == 1 {
                        self.mark_province(province, frame);
                    }
                } else {
                    let index = held.binary_search_by(|term| term.order.cmp(&order)).unwrap_or_else(|index| index);
                    held.insert(index, Term { order, action });
                    self.mark_province(province, frame);
                }
                self.source_arena.push((province, order));
            }
            self.sources.insert(source, (start, terms.len() as u32));
        }
        if !bulk || !errors.is_empty() {
            let owned = if errors.is_empty() { Vec::new() } else { errors.clone() };
            self.set_errors(Owner::Source(source), owned);
        }
    }

    fn refold(&mut self, province: u32, reads: &Reads<'_>, bulk: bool) {
        if !bulk {
            for pair in self.pairs.remove(&province).unwrap_or_default() {
                if let Some((_, readers)) = self.cutoffs.get_mut(&pair) {
                    readers.remove(&province);
                }
            }
        }
        let terms = std::mem::take(self.terms.get_mut(province as usize).unwrap_or(&mut Vec::new()));
        let present = reads.present(province);
        let land = reads.content.land(province);
        let mut byte = 0u8;
        let mut refusal = None;
        let mut read = Vec::new();
        for term in &terms {
            let evaluated = (|| -> Result<(), &'static str> {
                let mut cutoff = |raw_a: u32, raw_b: u32| -> Result<i32, &'static str> {
                    read.push((raw_a, raw_b));
                    self.cutoff(raw_a, raw_b, reads)
                };
                match term.action {
                    Action::Set => {
                        if !present {
                            return Err("visibility revealed province");
                        }
                        byte = 255;
                    }
                    Action::Stamp { from, base } => {
                        let source = reads.controller(from).ok_or("visibility source province")?;
                        let other = reads.controller(province).ok_or("visibility neighbour controller")?;
                        if reads.equal(other, source)? {
                            return Ok(());
                        }
                        let value = base.wrapping_add(cutoff(source, other)?).clamp(0, 255) as u8;
                        byte = byte.max(value);
                    }
                    Action::Network { raw_country, state } => {
                        let states = complete(reads.mirrors, TableId::States).ok_or("States")?;
                        let Some(slot) = states.slot(u128::from(state)) else { return Ok(()) };
                        let controller = states.number(reads.columns.state_controller, slot).value().unwrap_or(0);
                        let networks = complete(reads.mirrors, TableId::StateVisibility).ok_or("StateVisibility")?;
                        let Some(network) = networks.slot(u128::from(state)) else { return Ok(()) };
                        let modifier = networks.number(reads.columns.network_modifier, network).value().unwrap_or(0);
                        let term = network_term(cutoff(raw_country, controller)?, modifier);
                        if !present {
                            return Err("visibility additive province");
                        }
                        byte = if land { saturate(byte, term) } else { 0 };
                    }
                    Action::Radar { raw_country } => {
                        let controller = reads.controller(province).ok_or("RadarCoverage province")?;
                        if reads.equal(controller, raw_country)? {
                            return Ok(());
                        }
                        let Ok(fog) = &reads.content.fog else { return Err("fog content (topology or NIntel defines) failed to load") };
                        let term = fog.defines.radar_effect.wrapping_add(cutoff(raw_country, controller)?);
                        byte = if land { saturate(byte, term) } else { 0 };
                    }
                }
                Ok(())
            })();
            if let Err(reason) = evaluated {
                refusal = Some(((WALK, term.order), reason));
                break;
            }
        }
        let at = province as usize;
        if at < self.terms.len() {
            self.terms[at] = terms;
        } else if present {
            self.terms.resize_with(at + 1, Vec::new);
            self.bytes.resize(at + 1, 0);
        }
        if at < self.bytes.len() && self.bytes[at] != byte {
            self.bytes[at] = byte;
            self.changed.mark("province", u64::from(province));
        }
        if read.len() > 1 {
            read.sort_unstable();
            read.dedup();
        }
        for &pair in &read {
            if let Some((_, readers)) = self.cutoffs.get_mut(&pair) {
                readers.insert(province);
            }
        }
        if !read.is_empty() {
            self.pairs.insert(province, read);
        }
        if !bulk || refusal.is_some() {
            self.set_errors(Owner::Province(province), refusal.into_iter().collect());
        }
    }

    fn cutoff(&mut self, raw_a: u32, raw_b: u32, reads: &Reads<'_>) -> Result<i32, &'static str> {
        if let Some((value, _)) = self.cutoffs.get(&(raw_a, raw_b)) {
            return *value;
        }
        let value = reads.cutoff(raw_a, raw_b);
        self.cutoffs.insert((raw_a, raw_b), (value, FastSet::default()));
        value
    }

    fn reread_cutoffs(&mut self, reads: &Reads<'_>, frame: u64, which: impl Fn(u32, u32) -> bool) {
        let pairs: Vec<(u32, u32)> = self.cutoffs.keys().copied().filter(|&(a, b)| which(a, b)).collect();
        let mut stale = Vec::new();
        for pair in pairs {
            let value = reads.cutoff(pair.0, pair.1);
            let held = self.cutoffs.get_mut(&pair).expect("held");
            if held.0 != value {
                held.0 = value;
                stale.extend(held.1.drain());
            }
        }
        for province in stale {
            self.mark_province(province, frame);
        }
    }

    fn settle_sea(&mut self, division: u64, reads: &Reads<'_>) {
        let columns = reads.columns;
        let (Some(divisions), Some(moves)) = (complete(reads.mirrors, TableId::Divisions), complete(reads.mirrors, TableId::DivisionMovement)) else {
            self.sea.remove(&division);
            self.set_errors(Owner::Sea(division), Vec::new());
            return;
        };
        let Some(slot) = divisions.slot(u128::from(division)) else {
            self.sea.remove(&division);
            self.set_errors(Owner::Sea(division), Vec::new());
            return;
        };
        let province = divisions.number(columns.division_province, slot).value().unwrap_or(0);
        if !reads.content.sea(province) {
            self.sea.remove(&division);
            self.set_errors(Owner::Sea(division), Vec::new());
            return;
        }
        let sight = (|| -> Result<Option<u32>, &'static str> {
            let moving = moves.slot(u128::from(division)).ok_or("DivisionMovement division")?;
            let Some(next) = u32s(moves, columns.path, moving).next() else { return Ok(None) };
            if !reads.content.land(next) {
                return Ok(None);
            }
            let controller = complete(reads.mirrors, TableId::Provinces)
                .and_then(|rows| rows.slot(u128::from(next)).and_then(|slot| rows.number(columns.controller, slot).value()))
                .and_then(|raw| reads.global.links.get(&raw).copied())
                .ok_or("invasion target controller")?;
            let owner = *reads.global.links.get(&divisions.number(columns.division_owner, slot).value().unwrap_or(0)).ok_or("invasion division owner")?;
            let relations = reads.global.fog_relations.as_ref().map_err(|reason| *reason)?;
            Ok(relations.at_war(controller, owner).then_some(next))
        })();
        let errors = match sight {
            Err(reason) => vec![((INVASION, Order { a: division, sub: 2, ..Order::default() }), reason)],
            Ok(_) => Vec::new(),
        };
        self.sea.insert(division, sight);
        self.set_errors(Owner::Sea(division), errors);
    }

    fn try_eval_direct(&mut self, reads: &Reads<'_>, frame: u64) -> Result<(), ()> {
        let (content, global, columns, mirrors) = (reads.content, reads.global, reads.columns, reads.mirrors);
        let Ok(fog) = &content.fog else { return Err(()); };
        let Ok(relations) = &global.fog_relations else { return Err(()); };
        let Some(viewer) = global.viewer else { return Err(()); };
        if global.relations.is_err() {
            return Err(());
        }
        let Some(provinces) = complete(mirrors, TableId::Provinces) else { return Err(()); };
        let Some(states) = complete(mirrors, TableId::States) else { return Err(()); };
        let Some(state_vis) = complete(mirrors, TableId::StateVisibility) else { return Err(()); };
        let Some(divisions) = complete(mirrors, TableId::Divisions) else { return Err(()); };
        let Some(moves) = complete(mirrors, TableId::DivisionMovement) else { return Err(()); };
        let Some(tasks) = complete(mirrors, TableId::TaskForces) else { return Err(()); };
        let Some(fleets) = complete(mirrors, TableId::Fleets) else { return Err(()); };
        let Some(theatres) = complete(mirrors, TableId::LandTheatres) else { return Err(()); };
        let Some(areas) = complete(mirrors, TableId::TheatreAreas) else { return Err(()); };
        let Some(stationed) = complete(mirrors, TableId::StationedUnits) else { return Err(()); };
        let Some(hosts) = complete(mirrors, TableId::VolunteerHosts) else { return Err(()); };
        let Some(radars) = complete(mirrors, TableId::RadarCoverage) else { return Err(()); };
        if complete(mirrors, TableId::Countries).is_none() || complete(mirrors, TableId::CountryIntel).is_none() {
            return Err(());
        }
        let _ = provinces;
        let present_flags = reads.prov_present.as_deref().ok_or(())?;
        let prov_ctrl = reads.prov_controller.as_deref().ok_or(())?;
        let prov_state = reads.prov_state.as_deref().ok_or(())?;

        let mut next_present = Vec::with_capacity(present_flags.len());
        let mut ctrl_slot = std::mem::take(&mut self.scratch_ctrl_slot);
        ctrl_slot.clear();
        ctrl_slot.resize(present_flags.len(), None);
        let mut last_id = 0usize;
        for (id, &flag) in present_flags.iter().enumerate() {
            if flag {
                last_id = id;
                next_present.push(id as u32);
                if content.neighbors(id as u32).is_none() {
                    self.scratch_ctrl_slot = ctrl_slot;
                    return Err(());
                }
                let raw = prov_ctrl[id].unwrap_or(0);
                let Ok(slot) = reads.owned(raw) else {
                    self.scratch_ctrl_slot = ctrl_slot;
                    return Err(());
                };
                ctrl_slot[id] = slot;
            }
        }
        let cap = if next_present.is_empty() { 0 } else { last_id + 1 };
        ctrl_slot.truncate(cap);

        let max_slot = global
            .links
            .values()
            .copied()
            .chain(std::iter::once(global.ours))
            .filter(|&s| s < 4096)
            .max()
            .map_or(0, |m| m as usize + 1);
        let mut allied_dense = vec![false; max_slot];
        let mut allied_extra: FastSet<u32> = FastSet::default();
        if (global.ours as usize) < max_slot {
            allied_dense[global.ours as usize] = true;
        } else {
            allied_extra.insert(global.ours);
        }
        for (&slot, natives) in global.natives.iter() {
            if slot != global.ours && !natives.is_empty() && relations.allied_for_fog(slot, global.ours) {
                if (slot as usize) < max_slot {
                    allied_dense[slot as usize] = true;
                } else {
                    allied_extra.insert(slot);
                }
            }
        }
        let is_allied = |slot: u32| -> bool {
            let idx = slot as usize;
            if idx < allied_dense.len() { allied_dense[idx] } else { allied_extra.contains(&slot) }
        };

        let mut has_additive = std::mem::take(&mut self.scratch_has_additive);
        has_additive.clear();
        has_additive.resize(cap, false);
        let mut additive_idx = std::mem::take(&mut self.scratch_additive_idx);
        additive_idx.clear();
        additive_idx.resize(cap, u32::MAX);
        let mut additive_list: Vec<(u32, Vec<Term>)> = Vec::new();
        let mut any_additive = false;

        let mut occ_dense: Vec<Option<(u32, u32, i64)>> = Vec::new();
        let mut occ_extra: FastMap<u32, (u32, u32, i64)> = FastMap::default();
        let mut any_occ = false;
        {
            let owner_col = states.resolve_number(columns.state_owner);
            let ctrl_col = states.resolve_number(columns.state_controller);
            for slot in states.rows() {
                let Some(key) = states.key(slot) else { continue };
                let owner = owner_col.get(slot).value().unwrap_or(0);
                let controller = ctrl_col.get(slot).value().unwrap_or(0);
                let Ok(own_c) = reads.slot(owner) else {
                    self.scratch_ctrl_slot = ctrl_slot;
                    self.scratch_has_additive = has_additive;
                    self.scratch_additive_idx = additive_idx;
                    return Err(());
                };
                let Ok(ctrl_c) = reads.slot(controller) else {
                    self.scratch_ctrl_slot = ctrl_slot;
                    self.scratch_has_additive = has_additive;
                    self.scratch_additive_idx = additive_idx;
                    return Err(());
                };
                let Ok(owned) = reads.owned(owner) else {
                    self.scratch_ctrl_slot = ctrl_slot;
                    self.scratch_has_additive = has_additive;
                    self.scratch_additive_idx = additive_idx;
                    return Err(());
                };
                if own_c != ctrl_c
                    && let Some(country) = owned
                    && is_allied(country)
                    && let Some(net_slot) = state_vis.slot(key)
                {
                    let modifier = state_vis.number(columns.network_modifier, net_slot).value().unwrap_or(0);
                    let st = key as u32;
                    let si = st as usize;
                    if si < 4096 {
                        if si >= occ_dense.len() {
                            occ_dense.resize(si + 1, None);
                        }
                        occ_dense[si] = Some((country, controller, modifier));
                    } else {
                        occ_extra.insert(st, (country, controller, modifier));
                    }
                    any_occ = true;
                }
            }
        }
        let push_additive = |prov: u32, term: Term, additive_idx: &mut [u32], additive_list: &mut Vec<(u32, Vec<Term>)>| {
            let pi = prov as usize;
            let idx = additive_idx[pi];
            if idx == u32::MAX {
                let next = additive_list.len() as u32;
                additive_idx[pi] = next;
                let mut v = Vec::with_capacity(4);
                v.push(term);
                additive_list.push((prov, v));
            } else {
                additive_list[idx as usize].1.push(term);
            }
        };
        if any_occ {
            for &id in &next_present {
                let st = prov_state[id as usize];
                let si = st as usize;
                let info = if si < occ_dense.len() { occ_dense[si] } else { occ_extra.get(&st).copied() };
                if let Some((country, _, _)) = info {
                    has_additive[id as usize] = true;
                    any_additive = true;
                    Self::for_each_walked(global, country, |order, native| {
                        push_additive(
                            id,
                            Term {
                                order: Order { phase: PHASE_OCCUPIED, a: u64::from(st), b: u64::from(id), ..order },
                                action: Action::Network { raw_country: native, state: st },
                            },
                            &mut additive_idx,
                            &mut additive_list,
                        );
                    });
                }
            }
        }
        for slot in radars.rows() {
            let Some(key) = radars.key(slot) else { continue };
            let raw = (key >> 32) as u32;
            let Ok(owned) = reads.owned(raw) else {
                self.scratch_ctrl_slot = ctrl_slot;
                self.scratch_has_additive = has_additive;
                self.scratch_additive_idx = additive_idx;
                return Err(());
            };
            if let Some(country) = owned
                && is_allied(country)
            {
                for (index, province) in u32s(radars, columns.radar_provinces, slot).enumerate() {
                    let pi = province as usize;
                    if pi >= cap {
                        self.scratch_ctrl_slot = ctrl_slot;
                        self.scratch_has_additive = has_additive;
                        self.scratch_additive_idx = additive_idx;
                        return Err(());
                    }
                    has_additive[pi] = true;
                    any_additive = true;
                    Self::for_each_walked(global, country, |order, native| {
                        push_additive(
                            province,
                            Term {
                                order: Order { phase: PHASE_RADAR, a: u64::from(key as u32), b: key as u64 >> 32, sub: index as u32, ..order },
                                action: Action::Radar { raw_country: native },
                            },
                            &mut additive_idx,
                            &mut additive_list,
                        );
                    });
                }
            }
        }

        let mut near_additive_land: Vec<bool> = Vec::new();
        if any_additive && content.symmetric {
            near_additive_land.resize(cap, false);
            for &(prov, _) in &additive_list {
                if content.land(prov)
                    && let Some(ns) = content.neighbors(prov)
                {
                    for &n in ns {
                        let ni = n as usize;
                        if ni < cap {
                            near_additive_land[ni] = true;
                        }
                    }
                }
            }
        }
        let mut next_bytes = std::mem::take(&mut self.scratch_next_bytes);
        next_bytes.clear();
        next_bytes.resize(cap, 0);
        let mut cutoff_cache: FastMap<(u32, u32), i32> = FastMap::default();
        let mut last_cut: (u32, u32, i32) = (u32::MAX, u32::MAX, 0);
        let mut next_sea: BTreeMap<u64, Result<Option<u32>, &'static str>> = BTreeMap::new();

        let eval_res = (|| -> Result<(), ()> {
            let mut get_cutoff = |src: u32, dst: u32| -> Result<i32, ()> {
                if src == last_cut.0 && dst == last_cut.1 {
                    return Ok(last_cut.2);
                }
                if let Some(&val) = cutoff_cache.get(&(src, dst)) {
                    last_cut = (src, dst, val);
                    return Ok(val);
                }
                let val = reads.cutoff(src, dst).map_err(|_| ())?;
                cutoff_cache.insert((src, dst), val);
                last_cut = (src, dst, val);
                Ok(val)
            };

            let stamp_neighbors_fast = |from: u32,
                                        base: i32,
                                        next_bytes: &mut [u8],
                                        get_cutoff: &mut dyn FnMut(u32, u32) -> Result<i32, ()>|
             -> Result<(), ()> {
                let Some(neighbors) = content.neighbors(from) else { return Ok(()) };
                let fi = from as usize;
                let src_raw = prov_ctrl.get(fi).copied().flatten();
                let src_slot = ctrl_slot.get(fi).copied().flatten();
                for &next in neighbors {
                    if !content.land(next) {
                        continue;
                    }
                    let ni = next as usize;
                    if ni >= cap {
                        return Err(());
                    }
                    let src = src_raw.ok_or(())?;
                    let dst = prov_ctrl[ni].ok_or(())?;
                    if dst == src || (dst != 0 && src != 0 && ctrl_slot[ni] == src_slot) {
                        continue;
                    }
                    let c = get_cutoff(src, dst)?;
                    let val = base.wrapping_add(c).clamp(0, 255) as u8;
                    if val > next_bytes[ni] {
                        next_bytes[ni] = val;
                    }
                }
                Ok(())
            };

            let stamp_neighbors_mixed = |from: u32,
                                         base: i32,
                                         order: Order,
                                         next_bytes: &mut [u8],
                                         additive_idx: &mut [u32],
                                         additive_list: &mut Vec<(u32, Vec<Term>)>,
                                         get_cutoff: &mut dyn FnMut(u32, u32) -> Result<i32, ()>|
             -> Result<(), ()> {
                let Some(neighbors) = content.neighbors(from) else { return Ok(()) };
                let fi = from as usize;
                let src_raw = prov_ctrl.get(fi).copied().flatten();
                let src_slot = ctrl_slot.get(fi).copied().flatten();
                for (index, &next) in neighbors.iter().enumerate() {
                    if !content.land(next) {
                        continue;
                    }
                    let ni = next as usize;
                    if ni >= cap {
                        return Err(());
                    }
                    if has_additive[ni] {
                        push_additive(
                            next,
                            Term {
                                order: Order { sub: order.sub + index as u32, ..order },
                                action: Action::Stamp { from, base },
                            },
                            additive_idx,
                            additive_list,
                        );
                    } else {
                        let src = src_raw.ok_or(())?;
                        let dst = prov_ctrl[ni].ok_or(())?;
                        if dst == src || (dst != 0 && src != 0 && ctrl_slot[ni] == src_slot) {
                            continue;
                        }
                        let c = get_cutoff(src, dst)?;
                        let val = base.wrapping_add(c).clamp(0, 255) as u8;
                        if val > next_bytes[ni] {
                            next_bytes[ni] = val;
                        }
                    }
                }
                Ok(())
            };

            let touches_additive = |prov: u32, include_self: bool| -> bool {
                if !any_additive {
                    return false;
                }
                let pi = prov as usize;
                if pi >= cap {
                    return false;
                }
                if include_self && has_additive[pi] {
                    return true;
                }
                if content.symmetric {
                    near_additive_land[pi]
                } else {
                    content
                        .neighbors(prov)
                        .is_some_and(|ns| ns.iter().any(|&n| content.land(n) && (n as usize) < cap && has_additive[n as usize]))
                }
            };

            for &id in &next_present {
                let Some(slot) = ctrl_slot[id as usize] else { continue };
                if !is_allied(slot) {
                    continue;
                }
                if !touches_additive(id, true) {
                    next_bytes[id as usize] = 255;
                    stamp_neighbors_fast(id, 150, &mut next_bytes, &mut get_cutoff)?;
                } else {
                    let mut err = false;
                    Self::for_each_walked(global, slot, |order, _| {
                        if err {
                            return;
                        }
                        let ord = Order { phase: PHASE_CONTROLLED, a: u64::from(id), ..order };
                        if has_additive[id as usize] {
                            push_additive(id, Term { order: ord, action: Action::Set }, &mut additive_idx, &mut additive_list);
                        } else {
                            next_bytes[id as usize] = 255;
                        }
                        if stamp_neighbors_mixed(id, 150, Order { sub: ord.sub + 1, ..ord }, &mut next_bytes, &mut additive_idx, &mut additive_list, &mut get_cutoff).is_err() {
                            err = true;
                        }
                    });
                    if err {
                        return Err(());
                    }
                }
            }

            let mut host_orders: FastMap<u32, Vec<Order>> = FastMap::default();
            {
                let mut keys: Vec<(u128, u32)> = hosts.rows().filter_map(|slot| hosts.key(slot).map(|key| (key, slot))).collect();
                if !keys.is_empty() {
                    keys.sort_unstable();
                    for (key, slot) in keys {
                        let owned = reads.owned((key >> 32) as u32).map_err(|_| ())?;
                        if owned == Some(global.ours) {
                            let host = reads.slot(hosts.number(columns.host, slot).value().unwrap_or(0)).map_err(|_| ())?;
                            let order = Order {
                                foreign: false,
                                slot: global.ours,
                                native: viewer,
                                phase: PHASE_HOSTS,
                                a: (key >> 64) as u64,
                                b: key as u64,
                                ..Order::default()
                            };
                            host_orders.entry(host).or_default().push(order);
                        }
                    }
                }
            }
            if !host_orders.is_empty() {
                for &id in &next_present {
                    let Some(host) = ctrl_slot[id as usize] else { continue };
                    let Some(orders) = host_orders.get(&host) else { continue };
                    if !touches_additive(id, true) {
                        next_bytes[id as usize] = 255;
                        stamp_neighbors_fast(id, 150, &mut next_bytes, &mut get_cutoff)?;
                    } else {
                        for &order in orders {
                            let ord = Order { sub: id * 64, ..order };
                            if has_additive[id as usize] {
                                push_additive(id, Term { order: ord, action: Action::Set }, &mut additive_idx, &mut additive_list);
                            } else {
                                next_bytes[id as usize] = 255;
                            }
                            stamp_neighbors_mixed(id, 150, Order { sub: ord.sub + 1, ..ord }, &mut next_bytes, &mut additive_idx, &mut additive_list, &mut get_cutoff)?;
                        }
                    }
                }
            }

            {
                let mut theatre_rows: Vec<(u64, u32, u32, i32)> = theatres
                    .rows()
                    .filter_map(|slot| {
                        let key = theatres.key(slot)? as u64;
                        Some((
                            key,
                            theatres.number(columns.theatre_owner, slot).value().unwrap_or(0),
                            theatres.number(columns.theatre_ordinal, slot).value().unwrap_or(0),
                            theatres.number(columns.volunteers, slot).value().unwrap_or(0),
                        ))
                    })
                    .collect();
                theatre_rows.sort_unstable();
                let mut area_theatres: Vec<u64> = Vec::new();
                let mut stationed_chosen: BTreeMap<u32, (u32, u64)> = BTreeMap::new();
                for &(id, owner, ordinal, volunteers) in &theatre_rows {
                    let owned = reads.owned(owner).map_err(|_| ())?;
                    if volunteers > 0 {
                        let vol_slot = reads.slot(volunteers as u32).map_err(|_| ())?;
                        if owned == Some(global.ours) {
                            area_theatres.push(id);
                        }
                        if let Some(country) = owned
                            && vol_slot == global.ours
                            && country != global.ours
                            && !relations.allied_for_fog(country, global.ours)
                        {
                            let held = stationed_chosen.entry(country).or_insert((ordinal, id));
                            if ordinal < held.0 {
                                *held = (ordinal, id);
                            }
                        }
                    }
                }
                if !area_theatres.is_empty() {
                    let mut by_theatre: FastMap<u64, Vec<(u32, u32)>> = FastMap::default();
                    for slot in areas.rows() {
                        if let Some(key) = areas.key(slot) {
                            let tid = (key >> 32) as u64;
                            if area_theatres.binary_search(&tid).is_ok() {
                                by_theatre.entry(tid).or_default().push((key as u32, slot));
                            }
                        }
                    }
                    for id in area_theatres {
                        let mut held = by_theatre.remove(&id).unwrap_or_default();
                        held.sort_unstable();
                        for (ordinal, slot) in held {
                            let mut any = false;
                            for (index, province) in u32s(areas, columns.area_provinces, slot).enumerate() {
                                any = true;
                                let pi = province as usize;
                                if pi >= cap || !present_flags[pi] {
                                    return Err(());
                                }
                                if !touches_additive(province, true) {
                                    next_bytes[pi] = 255;
                                    stamp_neighbors_fast(province, 150, &mut next_bytes, &mut get_cutoff)?;
                                } else {
                                    let ord = Order {
                                        foreign: false,
                                        slot: global.ours,
                                        native: viewer,
                                        phase: PHASE_AREAS,
                                        a: id,
                                        b: u64::from(ordinal),
                                        sub: index as u32 * 64,
                                    };
                                    if has_additive[pi] {
                                        push_additive(province, Term { order: ord, action: Action::Set }, &mut additive_idx, &mut additive_list);
                                    } else {
                                        next_bytes[pi] = 255;
                                    }
                                    stamp_neighbors_mixed(province, 150, Order { sub: ord.sub + 1, ..ord }, &mut next_bytes, &mut additive_idx, &mut additive_list, &mut get_cutoff)?;
                                }
                            }
                            if !any {
                                break;
                            }
                        }
                    }
                }
                if !stationed_chosen.is_empty() {
                    let mut wanted: Vec<u64> = stationed_chosen.values().map(|&(_, t)| t).collect();
                    wanted.sort_unstable();
                    wanted.dedup();
                    let mut by_theatre: FastMap<u64, Vec<(u32, u32)>> = FastMap::default();
                    for slot in stationed.rows() {
                        if let Some(key) = stationed.key(slot) {
                            let tid = (key >> 32) as u64;
                            if wanted.binary_search(&tid).is_ok() {
                                by_theatre.entry(tid).or_default().push((key as u32, slot));
                            }
                        }
                    }
                    for (country, (_, theatre)) in stationed_chosen {
                        let Some(natives) = global.natives.get(&country) else { continue };
                        if natives.is_empty() {
                            continue;
                        }
                        let mut held = by_theatre.get(&theatre).cloned().unwrap_or_default();
                        held.sort_unstable();
                        for (ordinal, slot) in held {
                            let unit = stationed.number(columns.stationed_unit, slot).value().unwrap_or(0);
                            let found = divisions
                                .slot(u128::from(unit))
                                .map(|s| (divisions.number(columns.division_owner, s).value().unwrap_or(0), divisions.number(columns.division_province, s).value().unwrap_or(0)))
                                .or_else(|| {
                                    tasks.slot(u128::from(unit)).map(|s| (tasks.number(columns.task_owner, s).value().unwrap_or(0), tasks.number(columns.task_province, s).value().unwrap_or(0)))
                                });
                            let Some((owner, province)) = found else { return Err(()) };
                            let owner_slot = reads.slot(owner).map_err(|_| ())?;
                            if owner_slot == global.ours && province != 0 {
                                let pi = province as usize;
                                if pi >= cap || !present_flags[pi] {
                                    return Err(());
                                }
                                if !touches_additive(province, true) {
                                    next_bytes[pi] = 255;
                                    stamp_neighbors_fast(province, 250, &mut next_bytes, &mut get_cutoff)?;
                                } else {
                                    for &native in natives {
                                        let ord = Order { foreign: true, slot: country, native, phase: PHASE_STATIONED, a: u64::from(ordinal), b: 0, sub: 0 };
                                        if has_additive[pi] {
                                            push_additive(province, Term { order: ord, action: Action::Set }, &mut additive_idx, &mut additive_list);
                                        } else {
                                            next_bytes[pi] = 255;
                                        }
                                        stamp_neighbors_mixed(province, 250, Order { sub: 1, ..ord }, &mut next_bytes, &mut additive_idx, &mut additive_list, &mut get_cutoff)?;
                                    }
                                }
                            }
                        }
                    }
                }
            }

            {
                let roster_col = divisions.resolve_number(columns.roster_owner);
                let prov_col = divisions.resolve_number(columns.division_province);
                let skip_col = divisions.resolve_number(columns.reveal_skip);
                let owner_col = divisions.resolve_number(columns.division_owner);
                for slot in divisions.rows() {
                    let Some(key) = divisions.key(slot) else { continue };
                    let div = key as u64;
                    let roster = roster_col.get(slot).value().unwrap_or(0);
                    let owned = reads.owned(roster).map_err(|_| ())?;
                    let province = prov_col.get(slot).value().unwrap_or(0);
                    if content.sea(province) {
                        let moving = moves.slot(u128::from(div)).ok_or(())?;
                        let sight = if let Some(next) = u32s(moves, columns.path, moving).next()
                            && content.land(next)
                        {
                            let ni = next as usize;
                            if ni >= cap || !present_flags[ni] {
                                return Err(());
                            }
                            let controller = ctrl_slot[ni].ok_or(())?;
                            let div_owner = reads.link_slot(owner_col.get(slot).value().unwrap_or(0)).ok_or(())?;
                            relations.at_war(controller, div_owner).then_some(next)
                        } else {
                            None
                        };
                        next_sea.insert(div, Ok(sight));
                    }
                    if let Some(country) = owned
                        && is_allied(country)
                    {
                        let skip = skip_col.get(slot).value().unwrap_or(0);
                        if skip == 0 && province != 0 {
                            let pi = province as usize;
                            if pi >= cap || !present_flags[pi] {
                                return Err(());
                            }
                            if !touches_additive(province, true) {
                                next_bytes[pi] = 255;
                                stamp_neighbors_fast(province, 250, &mut next_bytes, &mut get_cutoff)?;
                            } else {
                                let mut err = false;
                                Self::for_each_walked(global, country, |order, _| {
                                    if err {
                                        return;
                                    }
                                    let ord = Order { phase: PHASE_DIVISIONS, a: div, ..order };
                                    if has_additive[pi] {
                                        push_additive(province, Term { order: ord, action: Action::Set }, &mut additive_idx, &mut additive_list);
                                    } else {
                                        next_bytes[pi] = 255;
                                    }
                                    if stamp_neighbors_mixed(province, 250, Order { sub: ord.sub + 1, ..ord }, &mut next_bytes, &mut additive_idx, &mut additive_list, &mut get_cutoff).is_err() {
                                        err = true;
                                    }
                                });
                                if err {
                                    return Err(());
                                }
                            }
                        }
                    }
                }
            }

            {
                let fleet_owner_col = fleets.resolve_number(columns.fleet_owner);
                let mut allied_fleets: FastMap<u64, u32> = FastMap::default();
                for slot in fleets.rows() {
                    let Some(key) = fleets.key(slot) else { continue };
                    let owner = fleet_owner_col.get(slot).value().unwrap_or(0);
                    let owned = reads.owned(owner).map_err(|_| ())?;
                    if let Some(country) = owned
                        && is_allied(country)
                    {
                        allied_fleets.insert(key as u64, country);
                    }
                }
                if !allied_fleets.is_empty() {
                    let tf_fleet_col = tasks.resolve_number(columns.task_fleet);
                    let tf_prov_col = tasks.resolve_number(columns.task_province);
                    for slot in tasks.rows() {
                        let Some(key) = tasks.key(slot) else { continue };
                        let fleet = tf_fleet_col.get(slot).value().unwrap_or(0);
                        let Some(&country) = allied_fleets.get(&fleet) else { continue };
                        let province = tf_prov_col.get(slot).value().unwrap_or(0);
                        if province == 0 {
                            continue;
                        }
                        let pi = province as usize;
                        if pi >= cap || !present_flags[pi] {
                            return Err(());
                        }
                        if !touches_additive(province, false) {
                            stamp_neighbors_fast(province, 250, &mut next_bytes, &mut get_cutoff)?;
                        } else {
                            let task = key as u64;
                            let mut err = false;
                            Self::for_each_walked(global, country, |order, _| {
                                if err {
                                    return;
                                }
                                let ord = Order { phase: PHASE_TASKS, a: fleet, b: task, ..order };
                                if stamp_neighbors_mixed(province, 250, ord, &mut next_bytes, &mut additive_idx, &mut additive_list, &mut get_cutoff).is_err() {
                                    err = true;
                                }
                            });
                            if err {
                                return Err(());
                            }
                        }
                    }
                }
            }

            if !additive_list.is_empty() {
                for (province, mut terms) in additive_list {
                    if terms.len() > 1 {
                        terms.sort_unstable_by_key(|term| term.order);
                    }
                    let pi = province as usize;
                    let present = pi < cap && present_flags[pi];
                    let land = content.land(province);
                    let mut byte = 0u8;
                    for term in &terms {
                        match term.action {
                            Action::Set => {
                                if !present {
                                    return Err(());
                                }
                                byte = 255;
                            }
                            Action::Stamp { from, base } => {
                                let source = reads.controller(from).ok_or(())?;
                                let other = reads.controller(province).ok_or(())?;
                                if reads.equal(other, source).map_err(|_| ())? {
                                    continue;
                                }
                                let value = base.wrapping_add(get_cutoff(source, other)?).clamp(0, 255) as u8;
                                byte = byte.max(value);
                            }
                            Action::Network { raw_country, state } => {
                                let si = state as usize;
                                let info = if si < occ_dense.len() { occ_dense[si] } else { occ_extra.get(&state).copied() };
                                let Some((_, controller, modifier)) = info else { continue };
                                let term = network_term(get_cutoff(raw_country, controller)?, modifier);
                                if !present {
                                    return Err(());
                                }
                                byte = if land { saturate(byte, term) } else { 0 };
                            }
                            Action::Radar { raw_country } => {
                                let controller = reads.controller(province).ok_or(())?;
                                if reads.equal(controller, raw_country).map_err(|_| ())? {
                                    continue;
                                }
                                let term = fog.defines.radar_effect.wrapping_add(get_cutoff(raw_country, controller)?);
                                byte = if land { saturate(byte, term) } else { 0 };
                            }
                        }
                    }
                    next_bytes[pi] = byte;
                }
            }
            Ok(())
        })();

        self.scratch_ctrl_slot = ctrl_slot;
        self.scratch_has_additive = has_additive;
        self.scratch_additive_idx = additive_idx;
        if eval_res.is_err() {
            self.scratch_next_bytes = next_bytes;
            return Err(());
        }

        if !self.direct_mode {
            self.terms = Vec::new();
            self.sources = FastMap::default();
            self.source_arena = Vec::new();
            self.source_dead = 0;
            self.controlled = FastMap::default();
            self.states = FastMap::default();
            self.fleet_tasks = FastMap::default();
            self.task_fleet = FastMap::default();
            self.host_slots = FastSet::default();
            self.stationed_units = FastSet::default();
            self.cutoffs = FastMap::default();
            self.pairs = FastMap::default();
            self.controller_of = Vec::new();
            self.state_of = Vec::new();
        }
        self.source_dirty.clear();
        self.source_marked.clear();
        self.province_dirty.clear();
        self.sea_dirty.clear();
        self.intel_changed.clear();
        self.errors.clear();
        self.owned.clear();
        self.cutoffs_stale = false;
        self.zero_stale = false;
        self.rebuild = false;
        self.direct_mode = true;
        self.direct_dirty = false;
        self.since = None;
        self.sea = next_sea;

        if self.present != next_present || self.bytes.len() != cap {
            self.present = next_present;
            self.held.resize(cap, false);
            self.held[..cap].copy_from_slice(&present_flags[..cap]);
            let old_bytes = std::mem::replace(&mut self.bytes, next_bytes);
            self.scratch_next_bytes = old_bytes;
            self.touch_all();
        } else {
            for p in 0..cap {
                if self.bytes[p] != next_bytes[p] {
                    self.bytes[p] = next_bytes[p];
                    self.changed.mark("province", p as u64);
                }
            }
            self.scratch_next_bytes = next_bytes;
        }
        let _ = frame;
        Ok(())
    }


    pub(super) fn settle(&mut self, content: &Content, global: &Global, columns: &Columns, mirrors: &Mirrors, frame: u64) {
        if !global.fog || global.failed.is_some() {
            return;
        }
        if self.direct_mode && !self.direct_dirty && !self.rebuild && self.source_dirty.is_empty() && self.province_dirty.len() == 0 && self.sea_dirty.is_empty() && !self.cutoffs_stale && !self.zero_stale && self.intel_changed.is_empty() {
            return;
        }
        let try_direct = self.rebuild || self.direct_mode || self.source_dirty.len() >= 256;
        let bulk = self.rebuild;
        let provinces_mirror = mirrors.get(TableId::Provinces);
        let (prov_present, prov_controller, prov_state) = if try_direct || bulk || self.source_dirty.len() + self.province_dirty.len() >= 256 {
            if let Some(rows) = provinces_mirror {
                let cap = rows.slots().max(16_384);
                let mut present = std::mem::take(&mut self.scratch_present);
                present.clear();
                present.resize(cap, false);
                let mut ctrl = std::mem::take(&mut self.scratch_controller);
                ctrl.clear();
                ctrl.resize(cap, None);
                let mut state = std::mem::take(&mut self.scratch_state);
                state.clear();
                state.resize(cap, 0);
                let ctrl_col = rows.resolve_number(columns.controller);
                let state_col = rows.resolve_number(columns.province_state);
                for slot in rows.rows() {
                    if let Some(key) = rows.key(slot) {
                        let id = key as usize;
                        if id >= present.len() {
                            let next = id + 1;
                            present.resize(next, false);
                            ctrl.resize(next, None);
                            state.resize(next, 0);
                        }
                        present[id] = true;
                        ctrl[id] = ctrl_col.get(slot).value();
                        state[id] = state_col.get(slot).value().unwrap_or(0);
                    }
                }
                (Some(present), Some(ctrl), Some(state))
            } else {
                (None, None, None)
            }
        } else {
            (None, None, None)
        };
        let max_raw = global
            .links
            .keys()
            .copied()
            .filter(|&k| k < 4096)
            .max()
            .map_or(0, |m| m as usize + 1);
        let mut raw_to_slot = std::mem::take(&mut self.scratch_raw_to_slot);
        raw_to_slot.clear();
        raw_to_slot.resize(max_raw, None);
        for (&raw, &slot) in global.links.iter() {
            if (raw as usize) < max_raw {
                raw_to_slot[raw as usize] = Some(slot);
            }
        }
        let reads = Reads {
            content,
            global,
            columns,
            mirrors,
            provinces: provinces_mirror,
            prov_present,
            prov_controller,
            prov_state,
            raw_to_slot,
            zero_rows: std::sync::OnceLock::new(),
            factions: std::sync::OnceLock::new(),
            reverse_vis: std::sync::OnceLock::new(),
        };
        if try_direct {
            let t0 = std::time::Instant::now();
            if self.try_eval_direct(&reads, frame).is_ok() {
                self.spent[1] += t0.elapsed().as_nanos() as u64;
                if let Some(v) = reads.prov_present {
                    self.scratch_present = v;
                }
                if let Some(v) = reads.prov_controller {
                    self.scratch_controller = v;
                }
                if let Some(v) = reads.prov_state {
                    self.scratch_state = v;
                }
                self.scratch_raw_to_slot = reads.raw_to_slot;
                return;
            }
            self.direct_mode = false;
            self.direct_dirty = false;
            self.rebuild = true;
        }
        let bulk = self.rebuild;
        if self.rebuild {
            self.start_over(&reads, frame);
        }
        let started = std::time::Instant::now();
        if self.cutoffs_stale {
            self.cutoffs_stale = false;
            self.zero_stale = true;
            self.intel_changed.clear();
            self.tables_errors(&reads);
            self.reread_cutoffs(&reads, frame, |_, _| true);
        }
        if self.zero_stale || !self.intel_changed.is_empty() {
            let zero = std::mem::take(&mut self.zero_stale);
            let mut changed: Vec<(u32, u32)> = std::mem::take(&mut self.intel_changed).into_iter().filter_map(|(owner, target)| Some((*global.links.get(&owner)?, target))).collect();
            changed.sort_unstable();
            changed.dedup();
            let links = &global.links;
            let slot = |raw: u32| if raw == 0 { Some(0) } else { links.get(&raw).copied() };
            self.reread_cutoffs(&reads, frame, |a, b| (zero && (a == 0 || b == 0)) || (slot(a).zip(slot(b)).is_some_and(|pair| changed.binary_search(&pair).is_ok())));
        }
        let cutoffs = std::time::Instant::now();
        self.spent[0] += (cutoffs - started).as_nanos() as u64;
        if bulk {
            self.sources.reserve(self.source_dirty.len());
            self.source_marked.clear();
        }
        let mut terms_buf = Vec::with_capacity(16);
        let mut errors_buf = Vec::new();
        let mut did_sharded_bulk = false;
        if bulk && self.source_dirty.len() >= 256 && !self.terms.is_empty() {
            did_sharded_bulk = true;
            let dirty = std::mem::take(&mut self.source_dirty);
            let mut par_sources = Vec::with_capacity(dirty.len());
            let mut seq_sources = Vec::new();
            for source in dirty {
                match source {
                    Source::Controlled(_) | Source::Occupied(_) | Source::Division(_) | Source::Task(_) | Source::Radar(_) => {
                        par_sources.push(source);
                    }
                    _ => seq_sources.push(source),
                }
            }
            const SHARDS: usize = 12;
            let cap = self.terms.len();
            let stride = cap.div_ceil(SHARDS).max(1);
            let shard_count = cap.div_ceil(stride);
            let chunk_len = par_sources.len().div_ceil(12).max(128);
            let chunks: Vec<&[Source]> = par_sources.chunks(chunk_len).collect();
            let this_ref = &*self;
            let reads_ref = &reads;
            let parts = viewer_runtime::parallel::map(&chunks, |slice| {
                let mut src_ranges: Vec<(Source, u32, u32)> = Vec::with_capacity(slice.len());
                let mut chunk_arena: Vec<(u32, Order)> = Vec::with_capacity(slice.len() * 6);
                let mut buckets: Vec<Vec<(u32, Order, Action)>> = (0..shard_count)
                    .map(|_| Vec::with_capacity((slice.len() * 6).div_ceil(shard_count)))
                    .collect();
                let mut overflow: Vec<(u32, Order, Action)> = Vec::new();
                let mut chunk_errors: Vec<(Source, Vec<(ErrorKey, &'static str)>)> = Vec::new();
                let mut local_terms: Vec<(u32, Order, Action)> = Vec::with_capacity(16);
                let mut local_errors: Vec<(ErrorKey, &'static str)> = Vec::new();
                for &source in *slice {
                    local_terms.clear();
                    local_errors.clear();
                    this_ref.generate_bulk_readonly(source, reads_ref, &mut local_terms, &mut local_errors);
                    if !local_terms.is_empty() {
                        let start = chunk_arena.len() as u32;
                        for &(province, order, action) in &local_terms {
                            chunk_arena.push((province, order));
                            let at = province as usize;
                            if at < cap {
                                buckets[at / stride].push((province, order, action));
                            } else {
                                overflow.push((province, order, action));
                            }
                        }
                        src_ranges.push((source, start, local_terms.len() as u32));
                    }
                    if !local_errors.is_empty() {
                        chunk_errors.push((source, std::mem::take(&mut local_errors)));
                    }
                }
                (src_ranges, chunk_arena, buckets, overflow, chunk_errors)
            });
            let mut seq_buckets: Vec<Vec<(u32, Order, Action)>> = (0..shard_count).map(|_| Vec::new()).collect();
            let mut seq_overflow: Vec<(u32, Order, Action)> = Vec::new();
            for source in seq_sources {
                self.generate(source, &reads, frame, true, &mut terms_buf, &mut errors_buf);
                if !terms_buf.is_empty() {
                    let start = self.source_arena.len() as u32;
                    self.source_arena.reserve(terms_buf.len());
                    for &(province, order, action) in &terms_buf {
                        self.source_arena.push((province, order));
                        let at = province as usize;
                        if at < cap {
                            seq_buckets[at / stride].push((province, order, action));
                        } else {
                            seq_overflow.push((province, order, action));
                        }
                    }
                    self.sources.insert(source, (start, terms_buf.len() as u32));
                }
                self.set_errors(Owner::Source(source), std::mem::take(&mut errors_buf));
            }
            let dirty_per_shard = viewer_runtime::parallel::map_slice_mut(
                &mut self.terms[..cap],
                stride,
                |start, terms_slice| {
                    let shard = start / stride;
                    for terms in terms_slice.iter_mut() {
                        terms.clear();
                    }
                    for (_, _, buckets, _, _) in &parts {
                        for &(province, order, action) in &buckets[shard] {
                            let local = province as usize - start;
                            terms_slice[local].push(Term { order, action });
                        }
                    }
                    for &(province, order, action) in &seq_buckets[shard] {
                        let local = province as usize - start;
                        terms_slice[local].push(Term { order, action });
                    }
                    let mut dirty_provs = Vec::new();
                    for (local, terms) in terms_slice.iter_mut().enumerate() {
                        if !terms.is_empty() {
                            if terms.len() > 1 {
                                terms.sort_unstable_by_key(|term| term.order);
                            }
                            dirty_provs.push((start + local) as u32);
                        }
                    }
                    dirty_provs
                },
            );
            let mut drop_buckets: Vec<Vec<Vec<(u32, Order, Action)>>> = Vec::with_capacity(parts.len() + 1);
            drop_buckets.push(seq_buckets);
            let mut meta = Vec::with_capacity(parts.len());
            for (src_ranges, chunk_arena, buckets, overflow, chunk_errors) in parts {
                drop_buckets.push(buckets);
                meta.push((src_ranges, chunk_arena, overflow, chunk_errors));
            }
            let total_arena: usize = meta.iter().map(|(_, a, ..)| a.len()).sum();
            let total_sources: usize = meta.iter().map(|(s, ..)| s.len()).sum();
            std::thread::scope(|scope| {
                let t_drop = scope.spawn(move || drop(drop_buckets));
                for dirty_provs in dirty_per_shard {
                    for province in dirty_provs {
                        self.mark_province(province, frame);
                    }
                }
                self.source_arena.reserve(total_arena);
                self.sources.reserve(total_sources);
                for (src_ranges, chunk_arena, overflow, chunk_errors) in meta {
                    let base_arena = self.source_arena.len() as u32;
                    self.source_arena.extend_from_slice(&chunk_arena);
                    for (source, start, len) in src_ranges {
                        self.sources.insert(source, (base_arena + start, len));
                    }
                    for (province, order, action) in overflow {
                        let at = province as usize;
                        if at >= self.terms.len() {
                            self.terms.resize_with(at + 1, Vec::new);
                            self.bytes.resize(at + 1, 0);
                        }
                        let held = &mut self.terms[at];
                        let pos = held.partition_point(|term| term.order < order);
                        held.insert(pos, Term { order, action });
                        self.mark_province(province, frame);
                    }
                    for (source, errs) in chunk_errors {
                        self.set_errors(Owner::Source(source), errs);
                    }
                }
                for (province, order, action) in seq_overflow {
                    let at = province as usize;
                    if at >= self.terms.len() {
                        self.terms.resize_with(at + 1, Vec::new);
                        self.bytes.resize(at + 1, 0);
                    }
                    let held = &mut self.terms[at];
                    let pos = held.partition_point(|term| term.order < order);
                    held.insert(pos, Term { order, action });
                    self.mark_province(province, frame);
                }
                let _ = t_drop.join();
            });
        } else {
            if bulk {
                for t in &mut self.terms {
                    t.clear();
                }
            }
            let mut done = 0;
            while done < self.source_dirty.len() {
                let source = self.source_dirty[done];
                if !bulk {
                    self.source_marked.remove(&source);
                }
                done += 1;
                self.regenerate(source, &reads, frame, bulk, &mut terms_buf, &mut errors_buf);
            }
            self.source_dirty.drain(..done);
        }
        if !bulk && self.source_dead > 4096 && self.source_dead * 2 > self.source_arena.len() {
            let mut next = Vec::with_capacity(self.source_arena.len() - self.source_dead);
            for range in self.sources.values_mut() {
                let (old_start, len) = *range;
                let new_start = next.len() as u32;
                next.extend_from_slice(&self.source_arena[old_start as usize..(old_start + len) as usize]);
                *range = (new_start, len);
            }
            self.source_arena = next;
            self.source_dead = 0;
        }
        if bulk && !did_sharded_bulk {
            let chunk_len = self.terms.len().div_ceil(12).max(1024);
            viewer_runtime::parallel::map_slice_mut(&mut self.terms, chunk_len, |_, slice| {
                for terms in slice {
                    if terms.len() > 1 {
                        terms.sort_unstable_by_key(|term| term.order);
                    }
                }
            });
        }
        let sources = std::time::Instant::now();
        self.spent[1] += (sources - cutoffs).as_nanos() as u64;
        let mut dirty = std::mem::take(&mut self.province_dirty);
        let _ = dirty.settle(|province| {
            self.refold(province, &reads, bulk);
            Ok(())
        });
        self.province_dirty = dirty;
        let provinces = std::time::Instant::now();
        self.spent[2] += (provinces - sources).as_nanos() as u64;
        while let Some(&division) = self.sea_dirty.first() {
            self.sea_dirty.remove(&division);
            self.settle_sea(division, &reads);
        }
        if let Some(v) = reads.prov_present {
            self.scratch_present = v;
        }
        if let Some(v) = reads.prov_controller {
            self.scratch_controller = v;
        }
        if let Some(v) = reads.prov_state {
            self.scratch_state = v;
        }
        self.scratch_raw_to_slot = reads.raw_to_slot;
        self.spent[3] += provinces.elapsed().as_nanos() as u64;
        if self.carried() == 0 {
            self.since = None;
        }
    }

    pub(super) fn spent(&self) -> [u64; 4] {
        self.spent
    }

    pub(super) fn held(&self) -> usize {
        self.terms.capacity() * 24
            + self.terms.iter().map(|terms| terms.capacity() * std::mem::size_of::<Term>()).sum::<usize>()
            + self.bytes.capacity()
            + self.present.len() * 8
            + self.sources.capacity() * 32
            + self.source_arena.capacity() * std::mem::size_of::<(u32, Order)>()
            + self.province_dirty.bytes()
            + (self.controller_of.capacity() + self.state_of.capacity()) * 16
            + self.controlled.values().chain(self.states.values()).map(|list| list.capacity() * 4).sum::<usize>()
            + self.cutoffs.capacity() * 64
            + self.cutoffs.values().map(|(_, readers)| readers.capacity() * 8).sum::<usize>()
            + self.pairs.values().map(|pairs| pairs.capacity() * 8 + 32).sum::<usize>()
            + self.sea.len() * 32
            + self.errors.len() * 64
    }
}

trait StepChanges {
    fn deleted_slots(&self) -> &[u32];
    fn deleted_keys(&self) -> &[u128];
    fn inserted_slots(&self) -> &[u32];
    fn inserted_keys(&self) -> &[u128];
    fn for_each_written(&self, f: impl FnMut(usize, &[u32]));
}

impl StepChanges for Changes {
    fn deleted_slots(&self) -> &[u32] {
        self.deleted().slots()
    }
    fn deleted_keys(&self) -> &[u128] {
        self.deleted().keys().unwrap_or_default()
    }
    fn inserted_slots(&self) -> &[u32] {
        self.inserted().slots()
    }
    fn inserted_keys(&self) -> &[u128] {
        self.inserted().keys().unwrap_or_default()
    }
    fn for_each_written(&self, mut f: impl FnMut(usize, &[u32])) {
        for written in self.columns() {
            f(written.column(), written.slots());
        }
    }
}

impl StepChanges for playhead::changes::Changes {
    fn deleted_slots(&self) -> &[u32] {
        self.deleted().slots()
    }
    fn deleted_keys(&self) -> &[u128] {
        self.deleted().keys().unwrap_or_default()
    }
    fn inserted_slots(&self) -> &[u32] {
        self.inserted().slots()
    }
    fn inserted_keys(&self) -> &[u128] {
        self.inserted().keys().unwrap_or_default()
    }
    fn for_each_written(&self, mut f: impl FnMut(usize, &[u32])) {
        for written in self.columns() {
            f(written.column(), written.slots());
        }
    }
}
