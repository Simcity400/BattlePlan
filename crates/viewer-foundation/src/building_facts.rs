use dashboard_tables::table_access::TokenKeys;
use content_reader_key_names::buildings::{BuildingType, Buildings, Slot, SpawnPoint};
use content_reader_map::{map::{MapData, ProvinceKind}, positions::BuildingPosition};
use content_reader_mesh::mesh::Roster;
use content_reader_states::states::StateDefinition;
use std::collections::{BTreeMap, BTreeSet};

pub const AIR_BASE: usize = 0;
pub const ROCKET_SITE: usize = 1;
pub const GUN_EMPLACEMENT: usize = 2;
pub const RADAR: usize = 3;
pub const ICON_KINDS: usize = 4;

pub type Scope = (u32, u32, u32, u32);

pub fn detected(
    (building_type, location, status_flags, country): Scope,
    controller: impl FnOnce(bool, u32) -> Option<u32>,
    link: impl FnOnce(u32) -> Option<u32>,
    ours: u32,
    target: impl FnOnce(Scope) -> Option<Option<bool>>,
) -> Option<bool> {
    let owner = if (country as i32) > 0 {
        Some(country)
    } else {
        controller(status_flags & 1 != 0, location)
    };
    let owner = owner.and_then(link);
    if owner == Some(ours) {
        return Some(true);
    }
    let detected =
        target((building_type, location, status_flags, country))?.unwrap_or(false);
    if detected {
        Some(true)
    } else {
        owner.map(|_| false)
    }
}

struct SiteSlot {
    index: usize,
    state: u32,
    province: u32,
    position: [f32; 3],
    name: String,
    bucket: String,
    holds: [Option<bool>; ICON_KINDS],
    own_air_base: Option<bool>,
}

type Site = Result<[f32; 3], &'static str>;
pub type FirstProvinces = BTreeMap<(u32, usize), Result<u32, &'static str>>;

const UNDECIDED: &str =
    "a site slot of its state names a building declared more than once differently";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum IconAnchor {
    Record([f32; 3]),
    Province,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SiteIcon {
    pub state: u32,
    pub anchor: Result<IconAnchor, String>,
}

#[derive(Default)]
struct BucketSet {
    certain: BTreeSet<String>,
    possible: BTreeSet<String>,
}

impl BucketSet {
    fn holds(&self, bucket: &str) -> Option<bool> {
        if self.certain.contains(bucket) {
            Some(true)
        } else if self.possible.contains(bucket) {
            None
        } else {
            Some(false)
        }
    }
}

struct Queued {
    bucket: String,
    certain: bool,
    name: String,
}

type Reached<'a> = (&'a SiteSlot, bool);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SiteSlots {
    base: BTreeMap<(u32, usize), Site>,
    first: FirstProvinces,
    icons: [BTreeMap<u32, SiteIcon>; ICON_KINDS],
    refused: BTreeMap<String, usize>,
}

impl SiteSlots {
    pub fn build(
        positions: &[BuildingPosition],
        types: &Buildings,
        province_at: impl Fn(f32, f32) -> Option<u32>,
        admitted: impl Fn(&SpawnPoint, &BuildingPosition, Option<u32>) -> bool,
    ) -> Self {
        let mut slots = Vec::new();
        for position in positions {
            if is_floating_harbor_slot(&position.kind) {
                continue;
            }
            let Some(slot) = types.slot(&position.kind) else {
                continue;
            };
            let spawn = slot.spawn();
            let province = province_at(position.x, position.z);
            let (Some(province), true) = (province, admitted(spawn, position, province)) else {
                continue;
            };
            slots.push(SiteSlot {
                index: slots.len(),
                state: position.state,
                province,
                position: [position.x, position.y, position.z],
                name: position.kind.clone(),
                bucket: spawn.name.clone(),
                holds: bucket_holds(types, &spawn.name, matches!(slot, Slot::Ambiguous(_))),
                own_air_base: own_air_base(types, &position.kind),
            });
        }
        let mut by_province: BTreeMap<u32, Vec<&SiteSlot>> = BTreeMap::new();
        for slot in &slots {
            by_province.entry(slot.province).or_default().push(slot);
        }
        let sites = [
            BucketSet::default(),
            site_buckets(types, KIND_TESTS[ROCKET_SITE]),
            site_buckets(types, KIND_TESTS[GUN_EMPLACEMENT]),
        ];
        let mut out = Self::default();
        let mut refused = BTreeSet::new();
        let keys: BTreeSet<(u32, usize)> = slots
            .iter()
            .flat_map(|slot| {
                [AIR_BASE, ROCKET_SITE, GUN_EMPLACEMENT]
                    .into_iter()
                    .filter(|&kind| slot.holds[kind] != Some(false))
                    .map(|kind| (slot.state, kind))
            })
            .collect();
        for (state, kind) in keys {
            let mut possible = BTreeSet::new();
            let mut uncertain = Vec::new();
            let mut first = Err(UNDECIDED);
            for slot in slots.iter().filter(|slot| slot.state == state) {
                match slot.holds[kind] {
                    Some(false) => (),
                    None => {
                        possible.insert(slot.province);
                        uncertain.push(slot.index);
                    }
                    Some(true) => {
                        if possible.iter().all(|province| *province == slot.province) {
                            first = Ok(slot.province);
                        }
                        break;
                    }
                }
            }
            if first.is_err() {
                refused.extend(uncertain);
            }
            out.first.insert((state, kind), first);
            let matches = |record: &SiteSlot| {
                if kind == AIR_BASE {
                    record.own_air_base
                } else {
                    sites[kind].holds(&record.bucket)
                }
            };
            let reach = |province: u32| -> Option<Reached<'_>> {
                by_province[&province]
                    .iter()
                    .find(|record| matches(record) != Some(false))
                    .map(|record| (*record, matches(record) == Some(true)))
            };
            let mut walked = BTreeSet::new();
            let mut maybe = Vec::new();
            let mut answer = None;
            for slot in slots.iter().filter(|slot| slot.state == state) {
                let listed = slot.holds[kind];
                if listed == Some(false) || !walked.insert((slot.province, listed.is_some())) {
                    continue;
                }
                let Some(reached) = reach(slot.province) else {
                    continue;
                };
                if listed.is_some() {
                    answer = Some(reached);
                    break;
                }
                maybe.push((slot, reached));
            }
            let site = match answer {
                Some((record, true))
                    if maybe
                        .iter()
                        .all(|(_, (other, sure))| *sure && other.index == record.index) =>
                {
                    Some(Ok(record.position))
                }
                None if maybe.is_empty() => None,
                _ => {
                    for (slot, (record, sure)) in &maybe {
                        refused.insert(slot.index);
                        if !sure {
                            refused.insert(record.index);
                        }
                    }
                    if let Some((record, false)) = answer {
                        refused.insert(record.index);
                    }
                    Some(Err(UNDECIDED))
                }
            };
            if let Some(site) = site {
                out.base.insert((state, kind), site);
            }
        }
        for kind in [AIR_BASE, ROCKET_SITE, GUN_EMPLACEMENT, RADAR] {
            let queue = icon_queue(types, KIND_TESTS[kind]);
            for (&province, records) in &by_province {
                let listing = |test: fn(Option<bool>) -> bool| {
                    records
                        .iter()
                        .filter(move |record| test(record.holds[kind]))
                };
                let Some(state) = listing(|held| held == Some(true))
                    .chain(listing(|held| held.is_none()))
                    .map(|record| record.state)
                    .next()
                else {
                    continue;
                };
                let anchor = if listing(|held| held == Some(true)).next().is_some() {
                    icon_anchor(&queue, records, &mut refused)
                } else {
                    let undecided: BTreeSet<&str> = listing(|held| held.is_none())
                        .map(|record| {
                            refused.insert(record.index);
                            record.name.as_str()
                        })
                        .collect();
                    Err(format!(
                        "whether it is a listed {} province is undecided: {} reaches a bucket declared more than once differently",
                        KIND_NAMES[kind],
                        undecided.into_iter().collect::<Vec<_>>().join(", ")
                    ))
                };
                out.icons[kind].insert(province, SiteIcon { state, anchor });
            }
        }
        for slot in &slots {
            if refused.contains(&slot.index) {
                *out.refused.entry(slot.name.clone()).or_default() += 1;
            }
        }
        out
    }

    pub fn base(&self, state: u32, kind: usize) -> Option<Site> {
        self.base.get(&(state, kind)).copied()
    }

    pub fn bases(&self) -> impl Iterator<Item = ((u32, usize), Site)> + '_ {
        self.base.iter().map(|(key, site)| (*key, *site))
    }

    pub fn first_provinces(&self) -> &FirstProvinces {
        &self.first
    }

    pub fn site_icons(&self, kind: usize) -> &BTreeMap<u32, SiteIcon> {
        &self.icons[kind]
    }

    pub fn refused(&self) -> &BTreeMap<String, usize> {
        &self.refused
    }
}

fn declarations<'a>(types: &'a Buildings, name: &str) -> Vec<&'a BuildingType> {
    types
        .types
        .iter()
        .filter(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, kind)| kind)
        .chain(
            types
                .repeated_types
                .iter()
                .filter(|(key, _)| key.eq_ignore_ascii_case(name))
                .flat_map(|(_, all)| all),
        )
        .collect()
}

fn generated(types: &Buildings, kind: &BuildingType) -> Option<String> {
    types.slot(&kind.name).map(|slot| slot.spawn().name.clone())
}

fn redirect(types: &Buildings, kind: &BuildingType) -> Option<String> {
    let target = kind.spawn_point.as_deref()?;
    types
        .spawn_points
        .keys()
        .filter(|name| name.eq_ignore_ascii_case(target))
        .find(|name| {
            !types
                .types
                .keys()
                .any(|building| building.eq_ignore_ascii_case(name))
        })
        .cloned()
}

fn bucket_holds(types: &Buildings, bucket: &str, ambiguous: bool) -> [Option<bool>; ICON_KINDS] {
    let flags = |kind: &BuildingType| KIND_TESTS.map(|test| test(kind));
    let mut kept = [false; ICON_KINDS];
    for candidate in types.slot_candidates(bucket) {
        for (held, flag) in kept.iter_mut().zip(flags(candidate)) {
            *held |= flag;
        }
    }
    let mut possible = kept;
    if ambiguous {
        for kind in types.repeated_types.values().flatten() {
            let reaches = [generated(types, kind), redirect(types, kind)]
                .into_iter()
                .flatten()
                .any(|reached| reached == bucket);
            if reaches {
                for (held, flag) in possible.iter_mut().zip(flags(kind)) {
                    *held |= flag;
                }
            }
        }
    }
    std::array::from_fn(|kind| (kept[kind] == possible[kind]).then_some(kept[kind]))
}

fn own_air_base(types: &Buildings, name: &str) -> Option<bool> {
    match types.by_token(name) {
        Ok(kind) => Some(kind.is_some_and(|kind| kind.air_base)),
        Err(_) => {
            let all = declarations(types, name);
            let first = all.first().is_some_and(|kind| kind.air_base);
            all.iter()
                .all(|kind| kind.air_base == first)
                .then_some(first)
        }
    }
}

fn site_buckets(types: &Buildings, test: fn(&BuildingType) -> bool) -> BucketSet {
    let mut set = BucketSet::default();
    let mut seen = BTreeSet::new();
    for name in &types.declaration_order {
        if !seen.insert(name.to_ascii_lowercase()) {
            continue;
        }
        let all = declarations(types, name);
        let buckets: Vec<Option<String>> = all
            .iter()
            .map(|kind| test(kind).then(|| redirect(types, kind)).flatten())
            .collect();
        let agree = buckets.windows(2).all(|pair| pair[0] == pair[1])
            && all
                .iter()
                .map(|kind| test(kind))
                .collect::<BTreeSet<_>>()
                .len()
                == 1;
        for bucket in buckets.into_iter().flatten() {
            if agree {
                set.certain.insert(bucket.clone());
            }
            set.possible.insert(bucket);
        }
    }
    set
}

const KIND_TESTS: [fn(&BuildingType) -> bool; ICON_KINDS] = [
    |kind| kind.air_base,
    |kind| kind.rocket_launch_capacity > 0,
    |kind| kind.gun_emplacement,
    |kind| kind.radar,
];

const KIND_NAMES: [&str; ICON_KINDS] = ["air-base", "rocket-site", "gun-emplacement", "radar"];

fn icon_queue(types: &Buildings, test: fn(&BuildingType) -> bool) -> Vec<Queued> {
    let mut generated_part = Vec::new();
    let mut redirected = Vec::new();
    let mut seen = BTreeSet::new();
    for name in &types.declaration_order {
        if !seen.insert(name.to_ascii_lowercase()) {
            continue;
        }
        let all = declarations(types, name);
        let air: Vec<&&BuildingType> = all.iter().filter(|kind| test(kind)).collect();
        if air.is_empty() {
            continue;
        }
        let member = air.len() == all.len();
        if let Some(bucket) = generated(types, air[0]) {
            generated_part.push(Queued {
                bucket,
                certain: member,
                name: name.clone(),
            });
        }
        let targets: BTreeSet<Option<String>> =
            air.iter().map(|kind| redirect(types, kind)).collect();
        let agree = member && targets.len() == 1;
        for bucket in targets.into_iter().flatten() {
            redirected.push(Queued {
                bucket,
                certain: agree,
                name: name.clone(),
            });
        }
    }
    let mut queue: Vec<Queued> = Vec::new();
    for entry in generated_part.into_iter().chain(redirected) {
        let placed = queue
            .iter()
            .any(|queued| queued.bucket == entry.bucket && (queued.certain || !entry.certain));
        if !placed {
            queue.push(entry);
        }
    }
    queue
}

fn icon_anchor(
    queue: &[Queued],
    records: &[&SiteSlot],
    refused: &mut BTreeSet<usize>,
) -> Result<IconAnchor, String> {
    let first = |bucket: &str| records.iter().find(|record| record.bucket == bucket);
    let answer_at = queue
        .iter()
        .position(|entry| entry.certain && first(&entry.bucket).is_some());
    let answer = answer_at.and_then(|at| first(&queue[at].bucket));
    for (at, entry) in queue.iter().enumerate() {
        if entry.certain || answer_at.is_some_and(|answer_at| at > answer_at) {
            continue;
        }
        if let Some(record) = first(&entry.bucket)
            && answer.is_none_or(|answer| answer.index != record.index)
        {
            refused.insert(record.index);
            return Err(format!(
                "air-base type {} is declared more than once differently, so which record the icon takes is unverified",
                entry.name
            ));
        }
    }
    Ok(answer.map_or(IconAnchor::Province, |record| {
        IconAnchor::Record(record.position)
    }))
}

pub struct BuildingFacts {
    pub ordered: Vec<BuildingType>,
    pub province_sites: BTreeMap<(u32, u32), [bool; 3]>,
    pub keys: TokenKeys,
    pub index: BTreeMap<String, usize>,
}
impl BuildingFacts {
    pub fn province_sites(&self, state: u32, province: u32) -> [bool; 3] {
        self.province_sites
            .get(&(state, province))
            .copied()
            .unwrap_or_default()
    }

    pub fn is_facility(&self, name: &str) -> Result<bool, String> {
        let key = self
            .keys
            .resolve(name)?
            .ok_or_else(|| format!("building {name} has no content template"))?;
        self.index
            .get(key)
            .map(|&index| &self.ordered[index])
            .map(|b| !b.specialization.is_empty())
            .ok_or_else(|| format!("building {name} has no content template"))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotAdmission {
    Admitted,
    Unregistered,
    Outside,
}

pub fn admit_slot(
    spawn: &SpawnPoint,
    position: &BuildingPosition,
    province: Option<u32>,
    map: &MapData,
    states: &BTreeMap<u32, StateDefinition>,
    roster: &Roster,
) -> SlotAdmission {
    if !bucket_registered(spawn, roster) {
        SlotAdmission::Unregistered
    } else if !admitted_position(position, province, map, states) {
        SlotAdmission::Outside
    } else {
        SlotAdmission::Admitted
    }
}

fn admitted_position(
    position: &BuildingPosition,
    province: Option<u32>,
    map: &MapData,
    states: &BTreeMap<u32, StateDefinition>,
) -> bool {
    province.is_some_and(|province| {
        map.definitions
            .get(&province)
            .is_some_and(|definition| definition.kind == ProvinceKind::Land)
            && states
                .get(&position.state)
                .is_some_and(|state| state.provinces.contains(&province))
    })
}

fn bucket_registered(spawn: &SpawnPoint, roster: &Roster) -> bool {
    if spawn.max <= 0 || spawn.meshes <= 0 {
        return false;
    }
    let base = format!("{}{}", content_reader_key_names::buildings::ENTITY_PREFIX, spawn.name);
    let names: Vec<String> = if spawn.meshes == 1 {
        vec![base]
    } else {
        (1..=spawn.meshes).map(|k| format!("{base}_{k}")).collect()
    };
    names
        .iter()
        .any(|name| roster.has_entity(name))
}

pub(crate) const FLOATING_HARBOR_SLOT: &str = "floating_harbor";
pub fn is_floating_harbor_slot(kind: &str) -> bool {
    kind == FLOATING_HARBOR_SLOT
}
