
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{BuildHasherDefault, Hasher};

#[derive(Default)]
struct FastIntHasher(u64);

impl Hasher for FastIntHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0.rotate_left(5) ^ u64::from(b)).wrapping_mul(0x517cc1b727220a95);
        }
    }
    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.0 = (self.0.rotate_left(5) ^ u64::from(i)).wrapping_mul(0x517cc1b727220a95);
    }
    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.0 = (self.0.rotate_left(5) ^ (i as u64)).wrapping_mul(0x517cc1b727220a95);
    }
}

type FastMap<K, V> = HashMap<K, V, BuildHasherDefault<FastIntHasher>>;

use std::sync::OnceLock;

use content_reader_key_names::buildings::BuildingType;
use content_reader_raids::{raids::BuildingSelector, raids::RaidType, raids::TargetType};
use replay_data::{rows::RaidScope, rows::RaidTargetStatusRow, rows::tables};

use super::{
    RaidAssets,
    launch::{Local, RaidPaths},
    paths::{AskedPairs, Held, HourPaths, PartPaths},
    script::{Eval, Scope, Scopes, World},
    target_country,
};
use viewer_runtime::parallel::Workers;

#[derive(Clone, Debug)]
pub struct Province {
    pub anchor: RaidScope,
    pub pairs: Vec<(usize, u32)>,
    pub targets: Vec<TooltipTarget>,
    pub launchable: Eval,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TooltipTarget {
    pub scope: RaidScope,
    pub types: Vec<usize>,
}

#[cfg(test)]
#[derive(Clone, Debug, Default)]
pub struct Offers {
    pub provinces: BTreeMap<u32, Province>,
    pub withheld: BTreeSet<u32>,
    pub unresolved: usize,
    pub wrapped: usize,
    pub reasons: Vec<String>,
}

pub type Evaluation = (Result<Vec<usize>, Vec<String>>, Eval);

pub type Evaluated = (Evaluation, Box<[Held]>);

struct Target<'a> {
    row: &'a RaidTargetStatusRow,
    country: Result<Option<u32>, String>,
}

pub struct Sweep<'s, 'f> {
    assets: &'s RaidAssets,
    world: &'s World<'f>,
    ours: u32,
    pub targets: &'f [RaidTargetStatusRow],
    pub withheld: Vec<String>,
    pub batch: usize,
    pub reasons: Vec<String>,
    pub workers: Workers,
    pub part_rows: usize,
    #[cfg(test)]
    pub again: std::sync::atomic::AtomicUsize,
    #[cfg(test)]
    pub prefetched: std::sync::atomic::AtomicUsize,
    paths: &'s (dyn RaidPaths + Sync),
    status: Option<Status<'s, 'f>>,
}

const PART_ROWS: usize = 8;

struct BuildingLevels<'f> {
    province: Result<&'f [replay_data::rows::BuildingRow], String>,
    state: Result<&'f [replay_data::rows::BuildingRow], String>,
}

impl<'f> BuildingLevels<'f> {
    fn read(world: &World<'f>) -> Self {
        let frame = world.frame();
        let province = frame
            .complete::<tables::ProvinceBuildings>()
            .map_err(|error| error.to_string());
        let state = frame
            .complete::<tables::StateBuildings>()
            .map_err(|error| error.to_string());
        Self { province, state }
    }

    fn level(&self, scope: &RaidScope) -> Result<i32, String> {
        let table = if scope.building_flags & 1 != 0 {
            &self.province
        } else {
            &self.state
        };
        match table {
            Ok(rows) => {
                let target = (scope.building_location, scope.building_type);
                let found = if rows.len() <= 256 {
                    rows.iter()
                        .rfind(|row| (row.location, row.building_type) == target)
                        .map(|row| row.level)
                } else {
                    rows.binary_search_by_key(&target, |row| (row.location, row.building_type))
                        .ok()
                        .map(|at| rows[at].level)
                };
                Ok(found.map_or(0, i32::from))
            }
            Err(reason) => Err(reason.clone()),
        }
    }
}

fn contains_ascii_ci(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window.eq_ignore_ascii_case(needle))
}

fn bytes_use_target_location(bytes: &[u8]) -> bool {
    contains_ascii_ci(bytes, b"target_state")
        || contains_ascii_ci(bytes, b"target_province")
        || contains_ascii_ci(bytes, b"target_leader")
}

fn items_use_target_location(
    items: &[content_reader_parser::parser::Item],
    scripted: &content_reader_script::scripted_trigger_grammar::ScriptedTriggers,
    visited: &mut std::collections::HashSet<Vec<u8>>,
) -> bool {
    use content_reader_parser::parser::Value;
    use content_reader_script::scripted_trigger_grammar::Lookup;
    for item in items {
        if let Some(key) = item.key.as_deref() {
            if bytes_use_target_location(key) || key.eq_ignore_ascii_case(b"meta_trigger") {
                return true;
            }
            if let Lookup::Template(template) = scripted.lookup(key) {
                let lowered = template.name.to_ascii_lowercase();
                if visited.insert(lowered.clone()) {
                    let uses = match &template.body {
                        Ok(body) => items_use_target_location(body, scripted, visited),
                        Err(_) => true,
                    };
                    visited.remove(&lowered);
                    if uses {
                        return true;
                    }
                }
            }
        }
        match &item.value {
            Value::Scalar(bytes) => {
                if bytes_use_target_location(bytes) {
                    return true;
                }
            }
            Value::Block(children) => {
                if items_use_target_location(children, scripted, visited) {
                    return true;
                }
            }
            Value::Tagged { tag, items: children } => {
                if bytes_use_target_location(tag)
                    || items_use_target_location(children, scripted, visited)
                {
                    return true;
                }
            }
        }
    }
    false
}

struct Status<'s, 'f> {
    allowed: Allowed,
    unlocked: BTreeMap<usize, Eval>,
    unlocked_types: Vec<usize>,
    buildings: FastMap<u32, Result<&'s BuildingType, String>>,
    levels: Option<BuildingLevels<'f>>,
    by_building: FastMap<u32, Vec<usize>>,
    by_province: FastMap<u32, Vec<usize>>,
    state_kinds: Vec<usize>,
    leader_kinds: Vec<usize>,
    country_only_show: Vec<bool>,
    country_show: FastMap<(usize, Option<u32>), Eval>,
    target_countries: Vec<Option<Result<Option<u32>, String>>>,
    launcher: super::launch::Launcher<'s, 'f>,
}

impl<'s, 'f> Sweep<'s, 'f> {
    pub fn new(
        assets: &'s RaidAssets,
        world: &'s World<'f>,
        ours: u32,
        paths: &'s (dyn RaidPaths + Sync),
    ) -> Self {
        let mut out = Self {
            assets,
            world,
            ours,
            targets: &[],
            withheld: Vec::new(),
            batch: 0,
            reasons: Vec::new(),
            workers: viewer_runtime::builder_pool::shared_workers(),
            part_rows: PART_ROWS,
            #[cfg(test)]
            again: Default::default(),
            #[cfg(test)]
            prefetched: Default::default(),
            paths,
            status: None,
        };
        match &assets.batch {
            Ok(batch) => out.batch = *batch,
            Err(reason) => {
                out.withheld
                    .push(format!("raid offers are withheld: {reason}"));
                return out;
            }
        }
        let frame = world.frame();
        let (targets, parents) = match (
            frame.complete::<tables::RaidTargetStatuses>(),
            frame.complete::<tables::RaidCountries>(),
        ) {
            (Ok(targets), Ok(parents)) => (targets, parents),
            (targets, parents) => {
                for error in [targets.err(), parents.err()].into_iter().flatten() {
                    out.withheld
                        .push(format!("raid offers are withheld: {error}"));
                }
                return out;
            }
        };
        if let Some((at, row)) = targets
            .iter()
            .enumerate()
            .find(|(at, row)| row.ordinal as usize != *at)
        {
            out.withheld.push(format!(
                "raid offers are withheld: target status {} stands at row {at}, so its player cache row is unknown",
                row.ordinal
            ));
            return out;
        }
        out.targets = targets;
        let Some(status) = parents.iter().find(|row| row.canonical_slot == ours) else {
            return out;
        };
        let mut used = BTreeSet::new();
        let mut used_refused = None;
        for &token in &status.used_types {
            match assets.raid_type(world, token) {
                Ok(super::TypeToken::Type(index)) => {
                    used.insert(index);
                }
                Ok(super::TypeToken::Refused(_)) => {}
                Err(reason) => used_refused = Some(reason),
            }
        }
        let prof_sw = std::env::var_os("BATTLEPLAN_PROFILE_LIVE").is_some();
        let t_sw0 = prof_sw.then(std::time::Instant::now);
        let allowed = allowed_types(assets, world, ours, &mut out.reasons);
        let t_sw1 = prof_sw.then(std::time::Instant::now);
        let country = Scopes::of(Scope::Country(ours));
        let allowed_keys: Vec<usize> = allowed.types.keys().copied().collect();
        let mut category_unlocks: HashMap<&str, Eval> = HashMap::new();
        for &index in &allowed_keys {
            if let Some(name) = assets.catalog.types[index].category.as_deref() {
                category_unlocks.entry(name).or_insert_with(|| {
                    category_admits_unlock(assets, world, ours, &assets.catalog.types[index])
                });
            }
        }
        let cat_eval = |index: usize| -> Eval {
            let kind = &assets.catalog.types[index];
            match kind.category.as_deref() {
                Some(name) => category_unlocks.get(name).cloned().unwrap_or(Eval::True),
                None => Eval::unknown(format!("raid type {} has no category", kind.name)),
            }
        };
        let unlocked: BTreeMap<usize, Eval> = if allowed_keys.len() >= 4 && out.workers.threads() > 1 {
            let parts = out.workers.threads().min(allowed_keys.len()).max(1);
            let discovery = replay_frame::frame::Discovery::current();
            let chunks: Vec<&[usize]> = allowed_keys.chunks(allowed_keys.len().div_ceil(parts)).collect();
            let built: Vec<OnceLock<(Vec<(usize, Eval)>, _)>> = chunks.iter().map(|_| OnceLock::new()).collect();
            out.workers.run(chunks.len(), &|part| {
                let (res, found) = discovery.run(|| {
                    chunks[part]
                        .iter()
                        .map(|&index| {
                            let kind = &assets.catalog.types[index];
                            let unlock = world
                                .evaluate(&kind.visible, country)
                                .and(|| cat_eval(index))
                                .and(|| match (kind.fire_only_once, used.contains(&index)) {
                                    (true, true) => Eval::False,
                                    (true, false) if used_refused.is_some() => Eval::unknown(format!(
                                        "a used raid type may be this one: {}",
                                        used_refused.as_deref().unwrap_or_default()
                                    )),
                                    _ => Eval::True,
                                });
                            (index, unlock)
                        })
                        .collect()
                });
                let _ = built[part].set((res, found));
            });
            let mut map = BTreeMap::new();
            for part in built {
                if let Some((items, found)) = part.into_inner() {
                    replay_frame::frame::Discovery::credit(found);
                    map.extend(items);
                }
            }
            map
        } else {
            allowed_keys
                .into_iter()
                .map(|index| {
                    let kind = &assets.catalog.types[index];
                    let unlock = world
                        .evaluate(&kind.visible, country)
                        .and(|| cat_eval(index))
                        .and(|| match (kind.fire_only_once, used.contains(&index)) {
                            (true, true) => Eval::False,
                            (true, false) if used_refused.is_some() => Eval::unknown(format!(
                                "a used raid type may be this one: {}",
                                used_refused.as_deref().unwrap_or_default()
                            )),
                            _ => Eval::True,
                        });
                    (index, unlock)
                })
                .collect()
        };
        let t_sw2 = prof_sw.then(std::time::Instant::now);
        let unlocked_types: Vec<usize> = unlocked
            .iter()
            .filter_map(|(&index, eval)| (*eval != Eval::False).then_some(index))
            .collect();
        let mut buildings = FastMap::default();
        for row in targets {
            let token = row.scope.building_type;
            if token != 0 {
                buildings
                    .entry(token)
                    .or_insert_with(|| assets.building(world, token));
            }
        }
        let mut by_building: FastMap<u32, Vec<usize>> =
            FastMap::with_capacity_and_hasher(buildings.len(), Default::default());
        let mut by_province: FastMap<u32, Vec<usize>> = FastMap::default();
        let mut state_kinds = Vec::new();
        let mut leader_kinds = Vec::new();
        for &index in &unlocked_types {
            let kind = &assets.catalog.types[index];
            let mut has_state = false;
            let mut has_leader = false;
            for selector in &kind.target_types {
                match selector {
                    TargetType::Building(_) => {}
                    TargetType::Provinces(ids) => {
                        for &id in ids {
                            let list = by_province.entry(id).or_default();
                            if list.last() != Some(&index) {
                                list.push(index);
                            }
                        }
                    }
                    TargetType::State { .. } => has_state = true,
                    TargetType::CapturedArmyLeader => has_leader = true,
                }
            }
            if has_state {
                state_kinds.push(index);
            }
            if has_leader {
                leader_kinds.push(index);
            }
        }
        for (&token, building) in &buildings {
            let mut matched = Vec::new();
            for &index in &unlocked_types {
                let kind = &assets.catalog.types[index];
                let may_match = kind.target_types.iter().any(|selector| match (selector, building) {
                    (TargetType::Building(_), Err(_)) => true,
                    (TargetType::Building(selector), Ok(building)) => {
                        let (named, tagged) = selected(selector, building);
                        named || tagged || (building.raid_refused.is_some() && !selector.tags.is_empty())
                    }
                    _ => false,
                });
                if may_match {
                    matched.push(index);
                }
            }
            by_building.insert(token, matched);
        }
        let needs_levels = unlocked_types.iter().any(|&index| {
            assets.catalog.types[index].target_types.iter().any(|selector| {
                matches!(
                    selector,
                    TargetType::Building(sel)
                        if sel.minimum_level.is_some() || sel.maximum_level.is_some()
                )
            })
        }) || allowed.uncertain.iter().any(|&at| {
            assets.catalog.uncertain[at]
                .declarations
                .iter()
                .any(|decl| {
                    decl.target_types.iter().any(|selector| {
                        matches!(
                            selector,
                            TargetType::Building(sel)
                                if sel.minimum_level.is_some() || sel.maximum_level.is_some()
                        )
                    })
                })
        });
        let levels = needs_levels.then(|| BuildingLevels::read(world));
        let scripted = &assets.trigger_content.triggers.scripted;
        let country_only_show = assets.country_only_show.get_or_init(|| {
            assets
                .catalog
                .types
                .iter()
                .map(|kind| {
                    let mut visited = std::collections::HashSet::new();
                    !items_use_target_location(&kind.show_target, scripted, &mut visited)
                })
                .collect()
        });
        let t_sw3 = prof_sw.then(std::time::Instant::now);
        let mut unique_countries: BTreeSet<Option<u32>> = BTreeSet::new();
        let target_countries: Vec<Option<Result<Option<u32>, String>>> = if targets.len() >= 128 {
            let parts = out.workers.threads().min(targets.len().div_ceil(64)).max(1);
            if parts > 1 {
                let discovery = replay_frame::frame::Discovery::current();
                let chunks: Vec<&[RaidTargetStatusRow]> = targets.chunks(targets.len().div_ceil(parts)).collect();
                let built: Vec<OnceLock<(Vec<Option<Result<Option<u32>, String>>>, _)>> =
                    chunks.iter().map(|_| OnceLock::new()).collect();
                out.workers.run(chunks.len(), &|part| {
                    let (res, found) = discovery.run(|| {
                        chunks[part]
                            .iter()
                            .map(|row| (row.valid != 0).then(|| target_country(world, &row.scope)))
                            .collect()
                    });
                    let _ = built[part].set((res, found));
                });
                let mut flat = Vec::with_capacity(targets.len());
                for part in built {
                    if let Some((items, found)) = part.into_inner() {
                        replay_frame::frame::Discovery::credit(found);
                        flat.extend(items);
                    }
                }
                flat
            } else {
                targets
                    .iter()
                    .map(|row| (row.valid != 0).then(|| target_country(world, &row.scope)))
                    .collect()
            }
        } else {
            targets
                .iter()
                .map(|row| (row.valid != 0).then(|| target_country(world, &row.scope)))
                .collect()
        };
        for entry in &target_countries {
            if let Some(Ok(country)) = entry
                && *country != Some(ours)
            {
                unique_countries.insert(*country);
            }
        }
        let t_sw4 = prof_sw.then(std::time::Instant::now);
        let pairs: Vec<(usize, Option<u32>)> = unlocked_types
            .iter()
            .copied()
            .filter(|&index| country_only_show.get(index).copied().unwrap_or(false))
            .flat_map(|index| unique_countries.iter().copied().map(move |c| (index, c)))
            .collect();
        let mut country_show = FastMap::with_capacity_and_hasher(pairs.len(), Default::default());
        if !pairs.is_empty() {
            let parts = out.workers.threads().min(pairs.len().div_ceil(8)).max(1);
            if parts > 1 {
                let discovery = replay_frame::frame::Discovery::current();
                let chunks: Vec<&[(usize, Option<u32>)]> = pairs.chunks(pairs.len().div_ceil(parts)).collect();
                let evals: Vec<OnceLock<(Vec<((usize, Option<u32>), Eval)>, _)>> = chunks.iter().map(|_| OnceLock::new()).collect();
                out.workers.run(chunks.len(), &|part| {
                    let (res, found) = discovery.run(|| {
                        chunks[part]
                            .iter()
                            .map(|&(index, from_country)| {
                                let kind = &assets.catalog.types[index];
                                let scopes = Scopes {
                                    from: from_country.map(Scope::Country),
                                    ..Scopes::of(Scope::Country(ours))
                                };
                                ((index, from_country), world.evaluate(&kind.show_target, scopes))
                            })
                            .collect()
                    });
                    let _ = evals[part].set((res, found));
                });
                for part in evals {
                    if let Some((items, found)) = part.into_inner() {
                        replay_frame::frame::Discovery::credit(found);
                        country_show.extend(items);
                    }
                }
            } else {
                for &(index, from_country) in &pairs {
                    let kind = &assets.catalog.types[index];
                    let scopes = Scopes {
                        from: from_country.map(Scope::Country),
                        ..Scopes::of(Scope::Country(ours))
                    };
                    country_show.insert((index, from_country), world.evaluate(&kind.show_target, scopes));
                }
            }
        }
        let t_sw5 = prof_sw.then(std::time::Instant::now);
        let launcher = super::launch::Launcher::new(assets, world, ours, paths);
        if let (Some(t0), Some(t1), Some(t2), Some(t3), Some(t4), Some(t5)) = (t_sw0, t_sw1, t_sw2, t_sw3, t_sw4, t_sw5) {
            let tot = t0.elapsed().as_secs_f64() * 1000.0;
            if tot >= 2.0 {
                eprintln!(
                    "[PROF raids-sweep] {:.1}ms (allow={:.1} unl={:.1} idx={:.1} tc={:.1} cs={:.1}[p={}] launch={:.1})",
                    tot,
                    t1.duration_since(t0).as_secs_f64() * 1000.0,
                    t2.duration_since(t1).as_secs_f64() * 1000.0,
                    t3.duration_since(t2).as_secs_f64() * 1000.0,
                    t4.duration_since(t3).as_secs_f64() * 1000.0,
                    t5.duration_since(t4).as_secs_f64() * 1000.0,
                    pairs.len(),
                    t5.elapsed().as_secs_f64() * 1000.0,
                );
            }
        }
        out.status = Some(Status {
            allowed,
            unlocked,
            unlocked_types,
            buildings,
            levels,
            by_building,
            by_province,
            state_kinds,
            leader_kinds,
            country_only_show: country_only_show.clone(),
            country_show,
            target_countries,
            launcher,
        });
        out
    }

    pub fn hour(&self) -> replay_data::Hour {
        self.world.frame().hour()
    }

    pub fn evaluate(&self, rows: &[usize]) -> Vec<Evaluated> {
        let Some(status) = &self.status else {
            return rows
                .iter()
                .map(|_| ((Ok(Vec::new()), Eval::False), Box::default()))
                .collect();
        };
        let parts = self
            .workers
            .threads()
            .min(rows.len().div_ceil(self.part_rows.max(1)))
            .max(1);
        match self.paths.hour() {
            Some(hour) if parts > 1 => self.split(status, hour, rows, parts),
            _ => {
                let local = status.launcher.local();
                let mut memo = FastMap::default();
                let shown: Vec<Shown> = rows
                    .iter()
                    .map(|&at| self.shown(status, at, &mut memo))
                    .collect();
                self.part(status, &local, rows, &shown)
            }
        }
    }

    fn shown(
        &self,
        status: &Status<'s, 'f>,
        at: usize,
        memo: &mut FastMap<(usize, Option<u32>), Eval>,
    ) -> Shown {
        let row = &self.targets[at];
        if row.valid == 0 {
            return Shown::Done((Ok(Vec::new()), Eval::False));
        }
        let country = match status.target_countries.get(at).and_then(Option::as_ref) {
            Some(cached) => cached.clone(),
            None => target_country(self.world, &row.scope),
        };
        let target = Target {
            row,
            country,
        };
        let candidates: &[usize] = if row.scope.building_type != 0 {
            status
                .by_building
                .get(&row.scope.building_type)
                .map_or(&status.unlocked_types, Vec::as_slice)
        } else if row.scope.province != 0 {
            status
                .by_province
                .get(&row.scope.province)
                .map_or(&[], Vec::as_slice)
        } else if row.scope.state != 0 {
            &status.state_kinds
        } else {
            &status.leader_kinds
        };
        shown_types(
            self.assets,
            self.world,
            self.ours,
            &status.allowed,
            &status.unlocked,
            candidates,
            &status.buildings,
            status.levels.as_ref(),
            &status.country_only_show,
            &status.country_show,
            memo,
            &target,
        )
    }

    fn part(
        &self,
        status: &Status<'s, 'f>,
        local: &Local<'_, 'f>,
        rows: &[usize],
        shown: &[Shown],
    ) -> Vec<Evaluated> {
        rows.iter()
            .zip(shown)
            .map(|(&at, shown)| {
                let evaluation = launch(
                    self.assets,
                    &status.launcher,
                    local,
                    &status.allowed,
                    &self.targets[at].scope,
                    shown,
                );
                (evaluation, local.take_held())
            })
            .collect()
    }

    fn split(
        &self,
        status: &Status<'s, 'f>,
        hour: &HourPaths<'_>,
        rows: &[usize],
        parts: usize,
    ) -> Vec<Evaluated> {
        let prof = std::env::var_os("BATTLEPLAN_PROFILE_LIVE").is_some();
        let t0 = prof.then(std::time::Instant::now);
        let discovery = replay_frame::frame::Discovery::current();
        let mut asked = hour.asked();
        let chunks: Vec<&[usize]> = rows.chunks(rows.len().div_ceil(parts * 4).max(32)).collect();
        let shown: Vec<OnceLock<(Vec<Shown>, _, [u64; 4])>> = chunks.iter().map(|_| OnceLock::new()).collect();
        self.workers.run(chunks.len(), &|part| {
            let mut counts = [0u64; 4]; // [bld, prov, state, leader]
            let (items, found) = discovery.run(|| {
                let mut memo = FastMap::default();
                chunks[part]
                    .iter()
                    .map(|&at| {
                        let s = &self.targets[at].scope;
                        if s.building_type != 0 {
                            counts[0] += 1;
                        } else if s.province != 0 {
                            counts[1] += 1;
                        } else if s.state != 0 {
                            counts[2] += 1;
                        } else {
                            counts[3] += 1;
                        }
                        self.shown(status, at, &mut memo)
                    })
                    .collect()
            });
            let _ = shown[part].set((items, found, counts));
        });
        let mut tot_counts = [0u64; 4];
        let shown: Vec<Vec<Shown>> = shown
            .into_iter()
            .map(|part| {
                let (items, found, counts) = part.into_inner().expect("every part ran");
                for i in 0..4 {
                    tot_counts[i] += counts[i];
                }
                replay_frame::frame::Discovery::credit(found);
                items
            })
            .collect();
        let t1 = prof.then(std::time::Instant::now);
        if let (Some(t0), Some(t1)) = (t0, t1) {
            let ms = t1.duration_since(t0).as_secs_f64() * 1000.0;
            if ms >= 2.0 {
                eprintln!("[PROF raids-shown] {:.1}ms counts(bld/prov/state/ldr)={:?}", ms, tot_counts);
            }
        }
        let kinds: BTreeSet<usize> = shown
            .iter()
            .flatten()
            .filter_map(|shown| match shown {
                Shown::Launch { shown, .. } => Some(shown),
                Shown::Done(_) => None,
            })
            .flatten()
            .copied()
            .collect();
        let kinds: Vec<&RaidType> = kinds
            .into_iter()
            .map(|index| &self.assets.catalog.types[index])
            .collect();
        let _tasks = status.launcher.prefetch(&kinds, hour, &self.workers);
        #[cfg(test)]
        self.prefetched
            .fetch_add(_tasks, std::sync::atomic::Ordering::Relaxed);
        let t2 = prof.then(std::time::Instant::now);
        let done: Vec<OnceLock<(Vec<Evaluated>, AskedPairs, _)>> =
            chunks.iter().map(|_| OnceLock::new()).collect();
        {
            let base = asked.pairs();
            self.workers.run(chunks.len(), &|part| {
                let ((evaluated, pairs), found) = discovery.run(|| {
                    let paths = PartPaths::new(hour, base);
                    let evaluated = self.part(status, &Local::new(&paths), chunks[part], &shown[part]);
                    (evaluated, paths.into_asked())
                });
                let _ = done[part].set((evaluated, pairs, found));
            });
        }
        let t3 = prof.then(std::time::Instant::now);
        let mut out = Vec::with_capacity(rows.len());
        let mut changed = AskedPairs::default();
        let mut rerun_parts = 0usize;
        for ((chunk, shown), done) in chunks.iter().zip(&shown).zip(done) {
            let (mut evaluated, mut pairs, found) = done.into_inner().expect("every part ran");
            replay_frame::frame::Discovery::credit(found);
            if pairs.share_a_pair(&changed) {
                rerun_parts += 1;
                #[cfg(test)]
                self.again
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let paths = PartPaths::new(hour, asked.pairs());
                evaluated = self.part(status, &Local::new(&paths), chunk, shown);
                pairs = paths.into_asked();
            }
            changed.absorb(pairs.clone());
            asked.absorb(pairs);
            out.extend(evaluated);
        }
        if let (Some(t0), Some(t1), Some(t2), Some(t3)) = (t0, t1, t2, t3) {
            let tot = t0.elapsed().as_secs_f64() * 1000.0;
            if tot >= 5.0 {
                let non_co: Vec<&str> = status
                    .unlocked_types
                    .iter()
                    .copied()
                    .filter(|&i| !status.country_only_show.get(i).copied().unwrap_or(false))
                    .map(|i| self.assets.catalog.types[i].name.as_str())
                    .collect();
                eprintln!(
                    "[PROF raids-split] {:.1}ms (shown={:.1} pref={:.1}[tasks={}] part={:.1} merge={:.1}[rerun={}]) rows={} parts={} kinds={} unlocked={} state_k={} non_co={:?}",
                    tot,
                    t1.duration_since(t0).as_secs_f64() * 1000.0,
                    t2.duration_since(t1).as_secs_f64() * 1000.0,
                    _tasks,
                    t3.duration_since(t2).as_secs_f64() * 1000.0,
                    t3.elapsed().as_secs_f64() * 1000.0,
                    rerun_parts,
                    rows.len(),
                    parts,
                    kinds.len(),
                    status.unlocked_types.len(),
                    status.state_kinds.len(),
                    non_co,
                );
            }
        }
        out
    }
}

#[derive(Default)]
pub(super) struct Accumulator {
    pub shown: u8,
    pub shown_wrapped: bool,
    pub anchor: Option<RaidScope>,
    pub pairs: Vec<(usize, u32)>,
    pub targets: Vec<TooltipTarget>,
    pub launchable: u32,
    pub open: u32,
    pub reasons: BTreeSet<dashboard_text::triggers::Failure>,
    pub unknown: bool,
}

impl Accumulator {
    pub(super) fn tint(&self) -> Eval {
        let (low, high) = (self.launchable, self.launchable + self.open);
        let zero = low == 0 || high / 256 > (low - 1) / 256;
        let nonzero = high > low || low % 256 != 0;
        match (zero, nonzero) {
            (false, _) => Eval::True,
            (true, false) => Eval::False,
            (true, true) => Eval::Unknown(self.reasons.clone()),
        }
    }
}

pub fn allowed_types(
    assets: &RaidAssets,
    world: &World<'_>,
    ours: u32,
    reasons: &mut Vec<String>,
) -> Allowed {
    let catalog = &assets.catalog;
    let offered = |index: usize| !catalog.types[index].any_province;
    let maybe = |at: usize, allowed: &dyn Fn(&RaidType) -> Eval| {
        let declarations = &catalog.uncertain[at].declarations;
        declarations.is_empty()
            || declarations
                .iter()
                .any(|kind| !kind.any_province && allowed(kind) != Eval::False)
    };
    let mut out = Allowed::default();
    let cache = world
        .frame()
        .complete::<tables::RaidPlayerAllowedTypes>()
        .map_err(|error| error.to_string());
    let recorded = match &cache {
        Ok(rows) => rows
            .iter()
            .find(|row| row.country != 0 && world.raw_country(ours) == Some(row.country)),
        Err(_) => None,
    };
    if let Some(row) = recorded {
        let mut unnamed = None;
        for &token in &row.allowed {
            match assets.raid_type(world, token) {
                Ok(super::TypeToken::Type(index)) => {
                    if offered(index) {
                        out.types.insert(index, Eval::True);
                    }
                }
                Ok(super::TypeToken::Refused(at)) => {
                    if maybe(at, &|_| Eval::True) {
                        out.uncertain.push(at);
                    }
                }
                Err(reason) => unnamed = Some(reason),
            }
        }
        if let Some(refusal) = unnamed {
            reasons.push(refusal);
            let reason = "a raid type in the player cache's list is refused, so it may be any type";
            for index in (0..catalog.types.len()).filter(|&index| offered(index)) {
                out.types
                    .entry(index)
                    .or_insert_with(|| Eval::unknown(reason));
            }
            for at in 0..catalog.uncertain.len() {
                if !out.uncertain.contains(&at) && maybe(at, &|_| Eval::True) {
                    out.uncertain.push(at);
                }
            }
        }
        return out;
    }
    let country = Scopes::of(Scope::Country(ours));
    let missing = cache.as_ref().err().map(|error| {
        format!("the player raid cache is not recorded this hour, so the viewing country's list may be the cache's: {error}")
    });
    for (index, kind) in catalog.types.iter().enumerate() {
        if !offered(index) {
            continue;
        }
        let mut allowed = world.evaluate(&kind.allowed, country);
        if let Some(reason) = &missing {
            allowed = match allowed {
                Eval::Unknown(mut why) => {
                    why.insert(reason.clone().into());
                    Eval::Unknown(why)
                }
                _ => Eval::unknown(reason.clone()),
            };
        }
        match allowed {
            Eval::False => {}
            Eval::True => {
                out.types.insert(index, Eval::True);
            }
            Eval::Unknown(why) => {
                out.types.insert(
                    index,
                    Eval::Unknown(
                        why.into_iter()
                            .map(|reason| {
                                reason.context(|reason| {
                                    format!("raid type {}'s allowed: {reason}", kind.name)
                                })
                            })
                            .collect(),
                    ),
                );
            }
        }
    }
    for at in 0..catalog.uncertain.len() {
        let allowed = |kind: &RaidType| {
            if missing.is_some() {
                Eval::unknown("no cache")
            } else {
                world.evaluate(&kind.allowed, country)
            }
        };
        if maybe(at, &allowed) {
            out.uncertain.push(at);
        }
    }
    out
}

#[derive(Clone, Debug, Default)]
pub struct Allowed {
    pub types: BTreeMap<usize, Eval>,
    pub uncertain: Vec<usize>,
}

pub(super) fn category_admits_unlock(
    assets: &RaidAssets,
    world: &World<'_>,
    ours: u32,
    kind: &RaidType,
) -> Eval {
    let Some(name) = kind.category.as_deref() else {
        return Eval::unknown(format!("raid type {} has no category", kind.name));
    };
    let Some(category) = assets.catalog.categories.get(name) else {
        return Eval::True;
    };
    let scopes = Scopes::of(Scope::Country(ours));
    world
        .evaluate(&category.visible, scopes)
        .and(|| world.evaluate(&category.available, scopes))
}

enum Shown {
    Done(Evaluation),
    Launch {
        scopes: Scopes,
        shown: Vec<usize>,
        unknown: Vec<String>,
    },
}

#[expect(clippy::too_many_arguments, reason = "target evaluation borrows pre-resolved raid sweep context")]
fn shown_types(
    assets: &RaidAssets,
    world: &World<'_>,
    ours: u32,
    allowed: &Allowed,
    unlocked: &BTreeMap<usize, Eval>,
    unlocked_types: &[usize],
    buildings: &FastMap<u32, Result<&BuildingType, String>>,
    levels: Option<&BuildingLevels<'_>>,
    country_only_show: &[bool],
    country_show: &FastMap<(usize, Option<u32>), Eval>,
    memo: &mut FastMap<(usize, Option<u32>), Eval>,
    target: &Target<'_>,
) -> Shown {
    let row = target.row;
    let scope = &row.scope;
    let building = (scope.building_type != 0).then(|| {
        buildings
            .get(&scope.building_type)
            .cloned()
            .unwrap_or_else(|| assets.building(world, scope.building_type))
    });
    let gate = Eval::from_bool(row.valid != 0)
        .and(|| match &target.country {
            Ok(country) => Eval::from_bool(*country != Some(ours)),
            Err(reason) => Eval::unknown(reason.clone()),
        })
        .and(|| match &building {
            None => Eval::True,
            Some(Err(reason)) => Eval::unknown(reason.clone()),
            Some(Ok(kind)) if !kind.need_detection => Eval::True,
            Some(Ok(_)) => Eval::from_bool(
                row.detected
                    .get((ours / 8) as usize)
                    .is_some_and(|byte| byte & (1 << (ours % 8)) != 0),
            ),
        });
    match gate {
        Eval::False => return Shown::Done((Ok(Vec::new()), Eval::False)),
        Eval::Unknown(reasons) => {
            return Shown::Done((
                Err(reasons.into_iter().map(|why| why.to_string()).collect()),
                Eval::False,
            ));
        }
        Eval::True => {}
    }
    if allowed.uncertain.is_empty() && unlocked_types.is_empty() {
        return Shown::Done((Ok(Vec::new()), Eval::False));
    }
    let from_country = match &target.country {
        Ok(country) => *country,
        Err(_) => None,
    };
    let mut scopes_cache: Option<Scopes> = None;
    let get_scopes = |cache: &mut Option<Scopes>| -> Scopes {
        *cache.get_or_insert_with(|| Scopes {
            cursor: None,
            root: Scope::Country(ours),
            this: Scope::Country(ours),
            prev: None,
            from: from_country.map(Scope::Country),
            target_state: target_state(world, scope),
            target_province: [
                scope.province,
                if scope.building_type != 0 && scope.building_flags & 1 != 0 {
                    scope.building_location
                } else {
                    0
                },
                scope.leader_province,
            ]
            .into_iter()
            .find(|&id| id != 0),
            target_leader: (scope.leader_reference != 0).then_some(scope.leader_reference),
            unknown: Default::default(),
            bare: false,
        })
    };
    let mut row_cache = RowMatchCache::default();
    let mut shown = Vec::new();
    let mut unknown = Vec::new();
    for &at in &allowed.uncertain {
        let kind = &assets.catalog.uncertain[at];
        let matched = if kind.declarations.is_empty() {
            Eval::unknown("")
        } else {
            kind.declarations
                .iter()
                .filter(|declaration| !declaration.any_province)
                .fold(Eval::False, |result, declaration| {
                    result.or(|| matches(world, declaration, scope, building.as_ref(), levels, &mut row_cache))
                })
        };
        if matched != Eval::False {
            unknown.push(format!(
                "raid type {} may be offered here, but {}",
                kind.name, kind.reason
            ));
        }
    }
    for &index in unlocked_types {
        let kind = &assets.catalog.types[index];
        let country_only = country_only_show.get(index).copied().unwrap_or(false);
        let pre_show = if country_only {
            if let Some(cached) = country_show.get(&(index, from_country)) {
                if *cached == Eval::False {
                    continue;
                }
                Some(cached.clone())
            } else if let Some(cached) = memo.get(&(index, from_country)) {
                if *cached == Eval::False {
                    continue;
                }
                Some(cached.clone())
            } else {
                let scopes = get_scopes(&mut scopes_cache);
                let v = world.evaluate(&kind.show_target, scopes);
                memo.insert((index, from_country), v.clone());
                if v == Eval::False {
                    continue;
                }
                Some(v)
            }
        } else {
            None
        };
        let result = matches(world, kind, scope, building.as_ref(), levels, &mut row_cache)
            .and(|| unlocked[&index].clone())
            .and(|| match pre_show {
                Some(show_val) => show_val,
                None => {
                    let scopes = get_scopes(&mut scopes_cache);
                    world.evaluate(&kind.show_target, scopes)
                }
            });
        match result {
            Eval::True => shown.push(index),
            Eval::False => {}
            Eval::Unknown(reasons) => {
                unknown.extend(reasons.into_iter().map(|why| why.to_string()))
            }
        }
    }
    if shown.is_empty() && unknown.is_empty() {
        return Shown::Done((Ok(Vec::new()), Eval::False));
    }
    Shown::Launch {
        scopes: get_scopes(&mut scopes_cache),
        shown,
        unknown,
    }
}

fn launch<'f>(
    assets: &RaidAssets,
    launcher: &super::launch::Launcher<'_, 'f>,
    local: &Local<'_, 'f>,
    allowed: &Allowed,
    scope: &RaidScope,
    shown: &Shown,
) -> Evaluation {
    let (scopes, shown, unknown) = match shown {
        Shown::Done(evaluation) => return evaluation.clone(),
        Shown::Launch {
            scopes,
            shown,
            unknown,
        } => (*scopes, shown, unknown),
    };
    let mut launchable = Eval::False;
    for &index in shown {
        let kind = &assets.catalog.types[index];
        let enabled = launcher.launchable_in(local, kind, scope, scopes);
        let enabled = match &allowed.types[&index] {
            Eval::Unknown(reasons) => {
                let mut reasons = reasons.clone();
                if let Eval::Unknown(more) = enabled {
                    reasons.extend(more);
                }
                Eval::Unknown(reasons)
            }
            _ => enabled,
        };
        launchable = launchable.or(|| enabled);
    }
    if unknown.is_empty() {
        (Ok(shown.clone()), launchable)
    } else {
        (Err(unknown.clone()), Eval::False)
    }
}

pub(super) fn target_state(world: &World<'_>, scope: &RaidScope) -> Option<u32> {
    if scope.state != 0 {
        return Some(scope.state);
    }
    let province = [scope.province, scope.leader_province]
        .into_iter()
        .find(|&id| id != 0);
    let state_of = |province: u32| {
        world
            .provinces()
            .get(&province)
            .map(|row| row.state)
            .filter(|&id| id != 0)
    };
    if let Some(province) = province {
        return state_of(province);
    }
    if scope.building_type == 0 {
        None
    } else if scope.building_flags & 2 != 0 {
        Some(scope.building_location)
    } else {
        state_of(scope.building_location)
    }
}

#[derive(Default)]
struct RowMatchCache<'a> {
    level: Option<Result<i32, String>>,
    coastal: Option<Result<bool, String>>,
    state_triggers: Vec<(&'a [content_reader_parser::parser::Item], Eval)>,
}

fn matches<'a>(
    world: &World<'_>,
    kind: &'a RaidType,
    scope: &RaidScope,
    building: Option<&Result<&BuildingType, String>>,
    levels: Option<&BuildingLevels<'_>>,
    cache: &mut RowMatchCache<'a>,
) -> Eval {
    let mut result = Eval::False;
    for selector in &kind.target_types {
        let value = match (selector, building) {
            (TargetType::Building(selector), Some(building)) if scope.building_type != 0 => {
                building_matches(world, selector, scope, building, levels, cache)
            }
            (TargetType::Provinces(ids), _) if scope.building_type == 0 && scope.province != 0 => {
                Eval::from_bool(ids.contains(&scope.province))
            }
            (TargetType::State { ids, triggers }, _)
                if scope.building_type == 0 && scope.province == 0 && scope.state != 0 =>
            {
                if ids.contains(&scope.state) {
                    Eval::True
                } else if let Some((_, cached)) = cache
                    .state_triggers
                    .iter()
                    .find(|(held, _)| *held == triggers.as_slice())
                {
                    cached.clone()
                } else {
                    let evaluated = match world.has_children(triggers) {
                        Err(reason) => Eval::unknown(reason),
                        Ok(false) => Eval::False,
                        Ok(true) => world.evaluate(
                            triggers,
                            Scopes {
                                from: Some(Scope::State(scope.state)),
                                prev: Some(Scope::State(scope.state)),
                                ..Scopes::of(Scope::State(scope.state))
                            },
                        ),
                    };
                    cache.state_triggers.push((triggers.as_slice(), evaluated.clone()));
                    evaluated
                }
            }
            (TargetType::CapturedArmyLeader, _)
                if scope.building_type == 0 && scope.province == 0 && scope.state == 0 =>
            {
                Eval::from_bool(scope.leader_country.is_some())
            }
            _ => Eval::False,
        };
        result = result.or(|| value);
        if result == Eval::True {
            break;
        }
    }
    result
}

pub(super) fn selected(selector: &BuildingSelector, building: &BuildingType) -> (bool, bool) {
    let named = selector
        .types
        .iter()
        .any(|kind| kind.eq_ignore_ascii_case(&building.name));
    let tagged = selector.tags.iter().any(|tag| {
        building
            .tags
            .iter()
            .any(|held| held.eq_ignore_ascii_case(tag))
    });
    (named, tagged)
}

fn building_matches(
    world: &World<'_>,
    selector: &BuildingSelector,
    scope: &RaidScope,
    building: &Result<&BuildingType, String>,
    levels: Option<&BuildingLevels<'_>>,
    cache: &mut RowMatchCache<'_>,
) -> Eval {
    let building = match building {
        Ok(building) => building,
        Err(reason) => return Eval::unknown(reason.clone()),
    };
    let (named, tagged) = selected(selector, building);
    if let Some(reason) = &building.raid_refused
        && !selector.tags.is_empty()
        && !named
    {
        return Eval::unknown(format!(
            "building {}'s raid tags are refused: {reason}",
            building.name
        ));
    }
    if !(named || tagged) {
        return Eval::False;
    }
    let mut result = Eval::True;
    if selector.minimum_level.is_some() || selector.maximum_level.is_some() {
        let level = cache.level.get_or_insert_with(|| match levels {
            Some(levels) => levels.level(scope),
            None => building_level(world, scope),
        });
        result = match level {
            Ok(level) => Eval::from_bool(
                selector.minimum_level.is_none_or(|min| *level >= min)
                    && selector.maximum_level.is_none_or(|max| *level <= max),
            ),
            Err(reason) => Eval::unknown(reason.clone()),
        };
    }
    if selector.is_coastal {
        let is_coastal = cache.coastal.get_or_insert_with(|| {
            let provinces: &[u32] = if scope.building_flags & 1 != 0 {
                std::slice::from_ref(&scope.building_location)
            } else {
                world
                    .state_provinces()
                    .get(&scope.building_location)
                    .map_or(&[], Vec::as_slice)
            };
            provinces.iter().try_fold(false, |coastal, &province| {
                Ok::<_, String>(coastal || world.coastal(province).map_err(|why| why.to_string())?)
            })
        });
        result = result.and(|| match is_coastal {
            Ok(value) => Eval::from_bool(*value),
            Err(reason) => Eval::unknown(reason.clone()),
        });
    }
    result
}

fn building_level(world: &World<'_>, scope: &RaidScope) -> Result<i32, String> {
    Ok(world
        .building_level(
            scope.building_flags & 1 != 0,
            scope.building_location,
            scope.building_type,
        )
        .map_err(|why| why.to_string())?
        .map_or(0, i32::from))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_launchable_byte_reads_zero_at_every_256_targets() {
        let count = |launchable, open| Accumulator {
            launchable,
            open,
            reasons: BTreeSet::from(["path".into()]),
            ..Accumulator::default()
        };
        assert_eq!(count(0, 0).tint(), Eval::False);
        assert_eq!(count(1, 0).tint(), Eval::True);
        assert_eq!(count(256, 0).tint(), Eval::False);
        assert_eq!(count(257, 0).tint(), Eval::True);
        assert_eq!(
            count(1, 3).tint(),
            Eval::True,
            "no multiple of 256 in 1..=4"
        );
        assert!(matches!(count(0, 1).tint(), Eval::Unknown(_)));
        assert!(matches!(count(255, 1).tint(), Eval::Unknown(_)));
    }

    #[test]
    fn items_use_target_location_detects_nested_and_scripted_references() {
        let parse = |source: &[u8]| content_reader_parser::parser::parse(source).unwrap().items;
        let empty = content_reader_script::scripted_trigger_grammar::ScriptedTriggers::default();
        let mut visited = std::collections::HashSet::new();
        assert!(!items_use_target_location(
            &parse(b"has_war_with = FROM NOT = { is_in_faction_with = FROM }"),
            &empty,
            &mut visited,
        ));
        assert!(items_use_target_location(
            &parse(b"OR = { target_state = { is_coastal = yes } }"),
            &empty,
            &mut visited,
        ));
        assert!(items_use_target_location(
            &parse(b"FROM = { controls_province = target_province }"),
            &empty,
            &mut visited,
        ));
        assert!(items_use_target_location(
            &parse(b"meta_trigger = { text = { always = yes } }"),
            &empty,
            &mut visited,
        ));
    }
}
