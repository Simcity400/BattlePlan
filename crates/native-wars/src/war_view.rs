use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use dataset::fold::{self, HOLDER_TABLES, Holders, Hour, In, Input};
use dataset::handover::{self, Kept, Scalars, StateKey};
use game_model::war_overview::{self, Blob, Pair, Relation, Score, World, pair};
use replay_data::rows::TableId;
use widget_data::model::{CodecError, Reader as WireReader, Writer};

use crate::casualty_totals::{number_of, one_record};

pub const LINKS: usize = 2;
const RELATIONS: usize = 3;
const OWNED: usize = 4;
const FACTIONS: usize = 5;
const SCORES: usize = 6;
const RULES: usize = 7;
const LOCAL: usize = 8;
pub const FIRST_FREE: usize = 9;
pub const WORLD: [usize; 4] = [LINKS, RELATIONS, OWNED, FACTIONS];

pub const INPUTS: [Input; 9] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: true },
    Input { table: TableId::WarRelations, columns: &["start_hour", "first_was_instigator"], keyed: false },
    Input { table: TableId::WarOwnedRelations, columns: &["first_country", "second_country", "retired"], keyed: false },
    Input { table: TableId::FactionMembers, columns: &["faction"], keyed: false },
    Input { table: TableId::WarOverviewCountries, columns: &["major", "divisions", "factories", "view_subject", "score_available"], keyed: false },
    Input { table: TableId::WarNameRules, columns: &["viewpoint"], keyed: false },
    Input { table: TableId::LocalPlayer, columns: &["country", "observer_country"], keyed: false },
];

pub(crate) const CELL_NOT_RECORDED: &str = "Not recorded because part of this war was not recorded";

#[derive(Clone, Copy)]
struct Fields {
    canonical: usize,
    start: usize,
    instigator: usize,
    owned_first: usize,
    owned_second: usize,
    faction: usize,
    major: usize,
    divisions: usize,
    factories: usize,
    view_subject: usize,
    available: usize,
    viewpoint: usize,
    country: usize,
    observer: usize,
}

impl Fields {
    fn new() -> Self {
        let c = fold::column;
        Self {
            canonical: c(TableId::CountryLinks, "canonical_slot"),
            start: c(TableId::WarRelations, "start_hour"),
            instigator: c(TableId::WarRelations, "first_was_instigator"),
            owned_first: c(TableId::WarOwnedRelations, "first_country"),
            owned_second: c(TableId::WarOwnedRelations, "second_country"),
            faction: c(TableId::FactionMembers, "faction"),
            major: c(TableId::WarOverviewCountries, "major"),
            divisions: c(TableId::WarOverviewCountries, "divisions"),
            factories: c(TableId::WarOverviewCountries, "factories"),
            view_subject: c(TableId::WarOverviewCountries, "view_subject"),
            available: c(TableId::WarOverviewCountries, "score_available"),
            viewpoint: c(TableId::WarNameRules, "viewpoint"),
            country: c(TableId::LocalPlayer, "country"),
            observer: c(TableId::LocalPlayer, "observer_country"),
        }
    }
}

pub type RelationKey = (u32, u32, u32, u32, i32);

pub(crate) fn relation_key(a: (u32, u32), b: (u32, u32), start: i32) -> RelationKey {
    let (first, second) = if a < b { (a, b) } else { (b, a) };
    (first.0, first.1, second.0, second.1, start)
}

#[derive(Clone)]
pub struct Read {
    pub world: World,
    pub view: u32,
    pub ids: HashMap<u32, u32>,
}

impl Read {
    pub fn key(&self, p: Pair) -> RelationKey {
        key_of(&self.world, &self.ids, p)
    }
}

pub fn key_of(world: &World, ids: &HashMap<u32, u32>, p: Pair) -> RelationKey {
    relation_key((p.0, ids[&p.0]), (p.1, ids[&p.1]), world.relations[&p].start_hour)
}

fn sorted(input: &In<'_>) -> Vec<(u32, u128)> {
    let mut rows = input.rows();
    rows.sort_unstable_by_key(|&(_, key)| key);
    rows
}

pub fn resolve(links: &In<'_>, canonical: usize, held: &Holders, raw: u32) -> Result<u32, String> {
    let slot = links
        .find(u128::from(raw))
        .and_then(|row| links.number(canonical, row))
        .and_then(|slot| u32::try_from(slot).ok())
        .ok_or_else(|| "This country is not known".to_owned())?;
    held.country(slot).ok_or_else(|| "This country was not held at this hour".to_owned())?;
    Ok(slot)
}

fn identity(held: &Holders, slot: u32, raw: u32) -> u32 {
    let mut ids = held.holding().ids_of_slot(slot);
    match (ids.next(), ids.next()) {
        (Some(only), None) => only,
        _ => raw,
    }
}

pub struct Reader {
    fields: Fields,
}

impl Default for Reader {
    fn default() -> Self {
        Self { fields: Fields::new() }
    }
}

impl Reader {
    pub fn canonical(&self) -> usize {
        self.fields.canonical
    }

    fn tables(&self, at: &Hour<'_>) -> Result<(), widget_data::missing::Missing> {
        if let Some(why) = at.holders().holding().refused() {
            return Err(why.clone());
        }
        for index in [LINKS, RELATIONS, OWNED, FACTIONS] {
            let read = at.input(index);
            if !read.complete() {
                return Err(read.refusal());
            }
        }
        Ok(())
    }

    fn relations(&self, at: &Hour<'_>, add: &mut dyn FnMut(u32) -> Result<u32, String>) -> Result<World, String> {
        let f = self.fields;
        let number = |read: &In<'_>, column: usize, row: u32| read.number(column, row).ok_or(CELL_NOT_RECORDED);
        let owned_rows = at.input(OWNED);
        let mut owned: HashMap<u32, Vec<u32>> = HashMap::new();
        for (row, key) in sorted(&owned_rows) {
            let owner = add((key >> 32) as u32)?;
            let a = add(number(&owned_rows, f.owned_first, row)? as u32)?;
            let b = add(number(&owned_rows, f.owned_second, row)? as u32)?;
            if a == b || (owner != a && owner != b) {
                return Err("Not recorded: owned war endpoints disagree with owner".into());
            }
            owned.entry(owner).or_default().push(if owner == a { b } else { a });
        }
        let mut world = World { owned, ..World::default() };
        let relations = at.input(RELATIONS);
        for (row, key) in sorted(&relations) {
            let (a, b) = (add((key >> 32) as u32)?, add(key as u32)?);
            let start = number(&relations, f.start, row)? as i32;
            let instigator = number(&relations, f.instigator, row)? as u8;
            let p = pair(a, b);
            let relation = Relation { first_country: a, second_country: b, start_hour: start, first_was_instigator: instigator };
            if p.0 == p.1 || world.relations.insert(p, relation).is_some() {
                return Err("Not recorded because this war is listed twice".into());
            }
            world.adjacent.entry(p.0).or_default().push(p.1);
            world.adjacent.entry(p.1).or_default().push(p.0);
        }
        let factions = at.input(FACTIONS);
        for (row, key) in sorted(&factions) {
            let country = add(key as u32)?;
            let faction = number(&factions, f.faction, row)? as u64;
            if world.factions.insert(country, faction).is_some() {
                return Err("Not recorded: a country has multiple faction memberships".into());
            }
        }
        Ok(world)
    }

    pub fn world(&self, at: &Hour<'_>) -> Result<(World, HashMap<u32, u32>), String> {
        self.tables(at)?;
        let (held, links, canonical) = (at.holders(), at.input(LINKS), self.fields.canonical);
        let mut ids: HashMap<u32, u32> = HashMap::new();
        let world = self.relations(at, &mut |raw| {
            let slot = resolve(&links, canonical, held, raw)?;
            ids.entry(slot).or_insert_with(|| identity(held, slot, raw));
            Ok(slot)
        })?;
        Ok((world, ids))
    }

    pub fn read(&self, at: &Hour<'_>) -> Result<Read, String> {
        self.tables(at)?;
        let held = at.holders();
        let f = self.fields;
        let input = |index: usize| at.input(index);
        let rules = input(RULES);
        if !rules.complete() {
            return Err("Not recorded: war overview viewpoint".to_owned());
        }
        let links = input(LINKS);
        let mut ids: HashMap<u32, u32> = HashMap::new();
        let mut add = |raw: u32| -> Result<u32, String> {
            let slot = resolve(&links, f.canonical, held, raw)?;
            ids.entry(slot).or_insert_with(|| identity(held, slot, raw));
            Ok(slot)
        };
        let number = |read: &In<'_>, column: usize, row: u32| read.number(column, row).ok_or(CELL_NOT_RECORDED);
        let local = input(LOCAL);
        let recorded_view = if local.complete() {
            match local.rows().first() {
                Some(&(row, _)) => {
                    let country = number(&local, f.country, row)? as u32;
                    let observer = number(&local, f.observer, row)? as u32;
                    add(if country as i32 > 0 { country } else { observer }).ok()
                }
                None => None,
            }
        } else {
            None
        };
        let view = recorded_view.ok_or("Not recorded: local playing/observer country")?;
        let mut world = self.relations(at, &mut add)?;
        let mut listed = sorted(&rules).into_iter();
        let (Some((row, 0)), None) = (listed.next(), listed.next()) else {
            return Err("Not recorded because whose view of the war to show is not known".into());
        };
        let viewpoint = number(&rules, f.viewpoint, row)? as u32;
        if viewpoint == 0 || Some(add(viewpoint).map_err(|_| "Not recorded because whose view of the war to show is not known")?) != recorded_view {
            return Err("Not recorded: war overview viewpoint differs from local player".into());
        }
        let scores = input(SCORES);
        if scores.complete() {
            for (row, key) in sorted(&scores) {
                let slot = add(key as u32)?;
                world.scores.insert(slot, self.score(&scores, row)?);
            }
        }
        Ok(Read { world, view, ids })
    }

    fn score(&self, scores: &In<'_>, row: u32) -> Result<Score, String> {
        let f = self.fields;
        let number = |column: usize| scores.number(column, row).ok_or(CELL_NOT_RECORDED);
        Ok(Score {
            major: number(f.major)? as u8,
            divisions: number(f.divisions)? as i32,
            factories: number(f.factories)? as i32,
            view_subject: number(f.view_subject)? as u8,
            score_available: number(f.available)? as u8,
        })
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Current {
    pub blob: Blob,
    pub pairs: Vec<Pair>,
    pub relations: Vec<RelationKey>,
    pub representative: Option<(Pair, RelationKey)>,
}

impl war_overview::SeenGroup for Current {
    type Key = RelationKey;
    fn relations(&self) -> impl Iterator<Item = &RelationKey> {
        self.relations.iter()
    }
    fn representative(&self) -> Option<&RelationKey> {
        self.representative.as_ref().map(|(_, key)| key)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Open {
    pub index: usize,
    pub id: WarId,
    pub relations: Vec<RelationKey>,
}

impl war_overview::OpenWar for &Open {
    type Key = RelationKey;
    fn id(&self) -> usize {
        self.index
    }
    fn relations(&self) -> impl Iterator<Item = &RelationKey> {
        self.relations.iter()
    }
}

fn put_open(war: &Open, w: &mut Writer) {
    w.usize(war.index);
    war.id.put(w);
    w.list(&war.relations, |w, &relation| relation.put(w));
}

fn open_of(r: &mut WireReader<'_>) -> Result<Open, CodecError> {
    Ok(Open { index: r.usize()?, id: WarId::take(r)?, relations: r.list(|r| <RelationKey as StateKey>::take(r))? })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WarId {
    pub first_hour: i32,
    pub number: u32,
}

impl StateKey for WarId {
    fn put(self, w: &mut Writer) {
        self.first_hour.put(w);
        self.number.put(w);
    }

    fn take(r: &mut WireReader<'_>) -> Result<Self, CodecError> {
        Ok(WarId { first_hour: <i32 as StateKey>::take(r)?, number: <u32 as StateKey>::take(r)? })
    }
}

impl WarId {
    pub fn text(&self) -> String {
        format!("{}.{}", self.first_hour, self.number)
    }

    pub fn rank(&self) -> u64 {
        (u64::from(self.first_hour.cast_unsigned() ^ 0x8000_0000) << 32) | u64::from(self.number)
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct War {
    pub index: usize,
    pub id: WarId,
    pub viewpoint: Vec<u32>,
    pub opposing: Vec<u32>,
    pub shown: Option<usize>,
    pub viewpoint_attacks: Option<bool>,
    pub participants: usize,
    pub groups: Vec<usize>,
}

#[derive(Clone)]
pub struct Seen {
    pub read: Read,
    pub groups: Vec<Current>,
    pub wars: Vec<War>,
}

impl Seen {
    fn same(&self, other: &Seen) -> bool {
        let (a, b) = (&self.read, &other.read);
        a.view == b.view
            && a.ids == b.ids
            && self.groups == other.groups
            && self.wars == other.wars
            && a.world.relations == b.world.relations
            && a.world.owned == b.world.owned
            && a.world.adjacent == b.world.adjacent
            && a.world.factions == b.world.factions
            && a.world.scores == b.world.scores
    }
}

fn naming(score: Score) -> Score {
    Score { major: 0, divisions: 0, factories: 0, ..score }
}

struct Held {
    hour: i32,
    version: u64,
    seen: Arc<Seen>,
    world: World,
    settled: bool,
}

fn rescored(reader: &Reader, at: &Hour<'_>, kept: &mut Held) -> bool {
    let scores = at.input(SCORES);
    if scores.moved || scores.whole {
        return false;
    }
    if scores.quiet() {
        return true;
    }
    if !kept.settled || !scores.deleted().is_empty() || scores.len() != kept.world.scores.len() {
        return false;
    }
    let (holders, links, canonical) = (at.holders(), at.input(LINKS), reader.canonical());
    let mut moved = HashSet::new();
    for (row, key) in scores.touched() {
        let Ok(slot) = resolve(&links, canonical, holders, key as u32) else { return false };
        let (Ok(score), Some(was)) = (reader.score(&scores, row), kept.world.scores.get_mut(&slot)) else { return false };
        if naming(*was) != naming(score) {
            return false;
        }
        if *was != score {
            *was = score;
            moved.insert(slot);
        }
    }
    let (world, seen) = (&kept.world, &kept.seen);
    seen.groups.iter().filter(|group| group.blob.first.iter().chain(&group.blob.second).any(|slot| moved.contains(slot))).all(|group| {
        let representative = world.representative(&group.blob, &group.pairs, &mut Vec::new()).ok().map(|p| (p, seen.read.key(p)));
        representative == group.representative
    })
}

#[derive(Default)]
pub struct Follow {
    wars: usize,
    open: Kept<u64, Open>,
    view: Option<(u32, u32)>,
    told: Scalars,
    held: Option<Held>,
}

impl Follow {
    pub fn parts(first: u8) -> [u8; 2] {
        [first, first + 1]
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| {
            w.usize(self.wars);
            w.opt(&self.view, |w, &(slot, id)| {
                w.u64(u64::from(slot));
                w.u64(u64::from(id));
            });
        })
    }

    pub fn settle(&mut self) {
        self.open.settle();
    }

    pub fn export(&self, first: u8, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        let [fields, open] = Self::parts(first);
        out(handover::key(fields, 0), self.scalars().as_slice());
        self.open.export(open, out, put_open)
    }

    pub fn import(&mut self, first: u8, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        let [fields, open] = Self::parts(first);
        let (wars, view) = one_record(records, fields, "war follow's fields", |r| Ok((r.usize()?, r.opt(|r| Ok((number_of(r)?, number_of(r)?)))?)))?;
        self.wars = wars;
        self.view = view;
        self.held = None;
        self.told.import();
        self.open.import(open, records, open_of)
    }

    pub fn step(&mut self, reader: &Reader, at: &Hour<'_>) -> Result<Arc<Seen>, String> {
        let held = at.holders();
        let version = held.holding().version();
        let all_complete = held.holding().refused().is_none()
            && [LINKS, RELATIONS, OWNED, FACTIONS, SCORES, RULES, LOCAL].iter().all(|&i| at.input(i).complete());
        let still = all_complete
            && !at.fresh
            && !held.whole()
            && !held.renamed()
            && [LINKS, RELATIONS, OWNED, FACTIONS, RULES, LOCAL].iter().all(|&i| {
                let input = at.input(i);
                !input.moved && input.quiet()
            });
        let mut previous = self.held.take().filter(|kept| kept.hour.checked_add(1) == Some(at.hour) && kept.version == version);
        if still
            && let Some(kept) = &mut previous
            && rescored(reader, at, kept)
        {
            kept.hour = at.hour;
            let seen = Arc::clone(&kept.seen);
            self.held = previous;
            return Ok(seen);
        }
        let read = reader.read(at)?;
        let world = read.world.clone();
        let mut seen = self.see(read, at.hour);
        for score in seen.read.world.scores.values_mut() {
            *score = naming(*score);
        }
        let repeats = previous.filter(|kept| kept.seen.same(&seen));
        let settled = repeats.is_some();
        let seen = repeats.map_or_else(|| Arc::new(seen), |kept| kept.seen);
        if all_complete {
            self.held = Some(Held { hour: at.hour, version, seen: Arc::clone(&seen), world, settled });
        }
        Ok(seen)
    }

    pub fn changed(&mut self, first: u8, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let [fields, open] = Self::parts(first);
        let scalars = self.told.changed(handover::key(fields, 0), self.scalars(), out);
        let open = self.open.changed(open, out, put_open);
        scalars && open
    }

    pub fn see(&mut self, read: Read, hour: i32) -> Seen {
        let viewer = (read.view, read.ids[&read.view]);
        if self.view != Some(viewer) {
            self.open.clear();
        }
        self.view = Some(viewer);
        let grouping = read.world.grouping(read.view);
        let groups: Vec<Current> = grouping
            .blobs
            .into_iter()
            .map(|(blob, pairs)| {
                let representative = read.world.representative(&blob, &pairs, &mut Vec::new()).ok().map(|p| (p, read.key(p)));
                let relations = pairs.iter().map(|&p| read.key(p)).collect();
                Current { blob, pairs, relations, representative }
            })
            .collect();
        let assigned = {
            let open: Vec<&Open> = self.open.iter().map(|(_, war)| war).collect();
            war_overview::assignment(self.wars, &open, &groups)
        };
        let mut order: Vec<usize> = Vec::new();
        let mut members: HashMap<usize, Vec<usize>> = HashMap::new();
        for (group, &index) in assigned.iter().enumerate() {
            if !members.contains_key(&index) {
                order.push(index);
            }
            members.entry(index).or_default().push(group);
        }
        let mut born = 0;
        let mut wars = Vec::with_capacity(order.len());
        let mut open = Vec::with_capacity(order.len());
        for index in order {
            let id = match self.open.get(&(index as u64)) {
                Some(war) if index < self.wars => war.id,
                _ => {
                    self.wars += 1;
                    born += 1;
                    WarId { first_hour: hour, number: born - 1 }
                }
            };
            let held = &members[&index];
            let sides: Vec<(&[u32], &[u32])> = held.iter().map(|&g| (groups[g].blob.first.as_slice(), groups[g].blob.second.as_slice())).collect();
            let (viewpoint, opposing) = war_overview::merge_sides(&sides);
            let shown = if held.len() == 1 {
                Some(held[0])
            } else {
                let native = groups.iter().map(|g| (g.blob.first.as_slice(), g.blob.second.as_slice()));
                war_overview::contribution_group((viewpoint.as_slice(), opposing.as_slice()), native)
                    .or_else(|| groups.iter().position(|g| g.blob.first == viewpoint && g.blob.second == opposing))
            };
            let first = &groups[held[0]];
            let viewpoint_attacks = first.representative.map(|(p, _)| first.blob.first.contains(&read.world.relations[&p].instigator()));
            let mut seen = HashSet::new();
            let relations: Vec<RelationKey> = held.iter().flat_map(|&g| groups[g].relations.iter().copied()).filter(|key| seen.insert(*key)).collect();
            let participants = viewpoint.iter().chain(&opposing).collect::<HashSet<_>>().len();
            open.push(Open { index, id, relations });
            wars.push(War { index, id, viewpoint, opposing, shown, viewpoint_attacks, participants, groups: held.clone() });
        }
        let still: HashSet<u64> = open.iter().map(|war| war.index as u64).collect();
        self.open.retain(|index, _| still.contains(index));
        for war in open {
            let index = war.index as u64;
            if self.open.get(&index) != Some(&war) {
                self.open.insert(index, war);
            }
        }
        Seen { read, groups, wars }
    }
}
