use std::collections::{HashMap, HashSet};

use dataset::fold::{self, HOLDER_TABLES, Holders, Hour, In, Input};
use game_model::war_overview::{self, Blob, Pair, Relation, Score, World, pair};
use replay_data::rows::TableId;

pub const LINKS: usize = 2;
const RELATIONS: usize = 3;
const OWNED: usize = 4;
const FACTIONS: usize = 5;
const SCORES: usize = 6;
const RULES: usize = 7;
const LOCAL: usize = 8;
pub const FIRST_FREE: usize = 9;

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

pub const CELL_NOT_RECORDED: &str = "Not recorded: a war overview row holds a cell not recorded";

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

pub fn relation_key(a: (u32, u32), b: (u32, u32), start: i32) -> RelationKey {
    let (first, second) = if a < b { (a, b) } else { (b, a) };
    (first.0, first.1, second.0, second.1, start)
}

pub struct Read {
    pub world: World,
    pub view: u32,
    pub ids: HashMap<u32, u32>,
}

impl Read {
    pub fn key(&self, p: Pair) -> RelationKey {
        let relation = &self.world.relations[&p];
        relation_key((p.0, self.ids[&p.0]), (p.1, self.ids[&p.1]), relation.start_hour)
    }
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
        .ok_or_else(|| format!("Not recorded: canonical country link {raw}"))?;
    held.country(slot).ok_or_else(|| format!("Not recorded: the country in slot {slot} holds no tag at this hour"))?;
    Ok(slot)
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

    pub fn read(&self, at: &Hour<'_>) -> Result<Read, String> {
        let held = at.holders();
        if let Some(why) = held.holding().refused() {
            return Err(why.to_owned());
        }
        let f = self.fields;
        let input = |index: usize| at.input(index);
        for (index, table) in [(LINKS, TableId::CountryLinks), (RELATIONS, TableId::WarRelations), (OWNED, TableId::WarOwnedRelations), (FACTIONS, TableId::FactionMembers)] {
            let read = input(index);
            if !read.complete() {
                return Err(format!("Not recorded: {}", read.refusal(table)));
            }
        }
        let rules = input(RULES);
        if !rules.complete() {
            return Err("Not recorded: war overview viewpoint".to_owned());
        }
        let links = input(LINKS);
        let mut ids: HashMap<u32, u32> = HashMap::new();
        let mut add = |raw: u32| -> Result<u32, String> {
            let slot = resolve(&links, f.canonical, held, raw)?;
            ids.entry(slot).or_insert(raw);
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
        let owned_rows = input(OWNED);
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
        let relations = input(RELATIONS);
        for (row, key) in sorted(&relations) {
            let (a, b) = (add((key >> 32) as u32)?, add(key as u32)?);
            let start = number(&relations, f.start, row)? as i32;
            let instigator = number(&relations, f.instigator, row)? as u8;
            let p = pair(a, b);
            let relation = Relation { first_country: a, second_country: b, start_hour: start, first_was_instigator: instigator };
            if p.0 == p.1 || world.relations.insert(p, relation).is_some() {
                return Err("Not recorded: duplicate canonical active war pair".into());
            }
            world.adjacent.entry(p.0).or_default().push(p.1);
            world.adjacent.entry(p.1).or_default().push(p.0);
        }
        let factions = input(FACTIONS);
        for (row, key) in sorted(&factions) {
            let country = add(key as u32)?;
            let faction = number(&factions, f.faction, row)? as u64;
            if world.factions.insert(country, faction).is_some() {
                return Err("Not recorded: a country has multiple faction memberships".into());
            }
        }
        let mut listed = sorted(&rules).into_iter();
        let (Some((row, 0)), None) = (listed.next(), listed.next()) else {
            return Err("Not recorded: war overview viewpoint row absent or repeated".into());
        };
        let viewpoint = number(&rules, f.viewpoint, row)? as u32;
        if viewpoint == 0 || Some(add(viewpoint).map_err(|_| "Not recorded: war overview viewpoint cannot be resolved")?) != recorded_view {
            return Err("Not recorded: war overview viewpoint differs from local player".into());
        }
        let scores = input(SCORES);
        if scores.complete() {
            for (row, key) in sorted(&scores) {
                let slot = add(key as u32)?;
                let score = Score {
                    major: number(&scores, f.major, row)? as u8,
                    divisions: number(&scores, f.divisions, row)? as i32,
                    factories: number(&scores, f.factories, row)? as i32,
                    view_subject: number(&scores, f.view_subject, row)? as u8,
                    score_available: number(&scores, f.available, row)? as u8,
                };
                world.scores.insert(slot, score);
            }
        }
        Ok(Read { world, view, ids })
    }
}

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
    pub relations: Vec<RelationKey>,
}

impl war_overview::OpenWar for Open {
    type Key = RelationKey;
    fn id(&self) -> usize {
        self.index
    }
    fn relations(&self) -> impl Iterator<Item = &RelationKey> {
        self.relations.iter()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WarId {
    pub first_hour: i32,
    pub number: u32,
}

impl WarId {
    pub fn text(&self) -> String {
        format!("{}.{}", self.first_hour, self.number)
    }

    pub fn rank(&self) -> u64 {
        (u64::from(self.first_hour.cast_unsigned() ^ 0x8000_0000) << 32) | u64::from(self.number)
    }
}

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

pub struct Seen {
    pub read: Read,
    pub groups: Vec<Current>,
    pub wars: Vec<War>,
}

#[derive(Default)]
pub struct Follow {
    ids: Vec<WarId>,
    open: Vec<Open>,
    view: Option<(u32, u32)>,
}

impl Follow {
    pub fn reset(&mut self) {
        self.open.clear();
        self.view = None;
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
        let assigned = war_overview::assignment(self.ids.len(), &self.open, &groups);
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
            if index >= self.ids.len() {
                self.ids.push(WarId { first_hour: hour, number: born });
                born += 1;
            }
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
            open.push(Open { index, relations });
            wars.push(War { index, id: self.ids[index], viewpoint, opposing, shown, viewpoint_attacks, participants, groups: held.clone() });
        }
        self.open = open;
        Seen { read, groups, wars }
    }
}
