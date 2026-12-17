use super::*;
use collector_observers::country_input_changes::{self as changes, Changes};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::{Arc, Mutex, MutexGuard, OnceLock},
};

const COMMON_COST_FACTOR: u32 = 0x1d7;
const AIR_COST_FACTOR: u32 = 0x1da;
const TANK_COST_FACTOR: u32 = 0x1d9;
const SHIP_COST_FACTOR: u32 = 0x1d8;
const ORGANISATION_CHANGE_FACTOR: u32 = 0x269;
const CONVERSION_SPEED_FACTOR: u32 = 0xdc;
const REFIT_IC_FACTOR: u32 = 0x1d6;
const AIR_EXPERIENCE_TRAINING_FACTOR: u32 = 0x73;
pub(super) type Snapshot = Option<Arc<rows::TableRows>>;
type Snapshots = (Snapshot, Snapshot);
struct Demand {
    country: u32,
    keys: Vec<u32>,
    generation: u64,
}

#[derive(Default)]
struct Owners {
    aliases: HashMap<u32, u32>,
    reverse: HashMap<u32, HashSet<u32>>,
    nested_bytes: usize,
}
impl Owners {
    fn remove(&mut self, raw: u32) {
        let Some(owner) = self.aliases.remove(&raw) else {
            return;
        };
        if let Some(group) = self.reverse.get_mut(&owner) {
            group.remove(&raw);
            if group.is_empty() {
                let group = self.reverse.remove(&owner).unwrap();
                self.nested_bytes -= group.capacity() * size_of::<u32>();
            }
        }
    }
    fn bind(&mut self, raw: u32, owner: u32) -> Result<(), &'static str> {
        if raw == owner {
            self.remove(raw);
            return Ok(());
        }
        if self.aliases.get(&raw) == Some(&owner) {
            return Ok(());
        }
        reserve(&mut self.aliases)?;
        reserve(&mut self.reverse)?;
        let group = self.reverse.entry(owner).or_default();
        let before = group.capacity();
        engine_allocation::reserve_set(group, 1)
            .map_err(|_| "design context alias allocation failed")?;
        self.nested_bytes += (group.capacity() - before) * size_of::<u32>();
        group.insert(raw);
        self.remove(raw);
        self.aliases.insert(raw, owner);
        Ok(())
    }
    fn mark<V>(
        &self,
        demanded: &HashMap<u32, V>,
        dirty: &mut HashMap<u32, bool>,
        owner: u32,
    ) -> Result<(), &'static str> {
        if demanded.contains_key(&owner) && !self.aliases.contains_key(&owner) {
            reserve(dirty)?;
            dirty.insert(owner, true);
        }
        if let Some(group) = self.reverse.get(&owner) {
            engine_allocation::reserve_map(dirty, group.len())
                .map_err(|_| "design context alias mark allocation failed")?;
            for raw in group {
                if demanded.contains_key(raw) {
                    dirty.insert(*raw, true);
                }
            }
        }
        Ok(())
    }
}
#[derive(Default)]
struct Division {
    keys: Vec<u32>,
    shared_keys: Arc<Vec<u32>>,
    countries: Vec<u32>,
    content: Option<(usize, Vec<u32>)>,
    censused: bool,
    arrivals: Vec<u32>,
}
impl Division {
    fn holds(&self, country: u32) -> bool {
        self.countries.binary_search(&country).is_ok()
    }
    fn covers(&self, country: u32, key: u32) -> bool {
        self.keys.binary_search(&key).is_ok() && self.holds(country)
    }
}
fn implied_zero(division: &Division, row: &rows::DesignCountryModifierRow) -> bool {
    row.failure == 0
        && row.value == Some(0)
        && row.modifier != rows::DesignCountryModifierRow::BRIGADE_HEIGHT
        && division.keys.binary_search(&row.modifier).is_ok()
        && division.countries.binary_search(&row.country).is_ok()
}
fn demand_keys_split(
    division: &Division,
    values: &BTreeMap<(u32, u32), rows::DesignCountryModifierRow>,
    country: u32,
    own: &HashMap<u32, usize>,
    all: bool,
    explicit: &mut Vec<u32>,
    skip_census: &mut Vec<u32>,
) -> Result<bool, &'static str> {
    let in_division = division.holds(country);
    let wanted = |key: u32| all || !values.contains_key(&(country, key));
    engine_allocation::reserve(explicit, own.len() + usize::from(in_division))
        .map_err(|_| "design context allocation failed")?;
    explicit.extend(own.keys().copied().filter(|&key| wanted(key)));
    if in_division {
        let brigade = rows::DesignCountryModifierRow::BRIGADE_HEIGHT;
        if division.keys.binary_search(&brigade).is_ok()
            && !own.contains_key(&brigade)
            && wanted(brigade)
        {
            explicit.push(brigade);
        }
        for (&(_, key), _) in values.range((country, 0)..=(country, u32::MAX)) {
            if division.keys.binary_search(&key).is_err() {
                continue;
            }
            if all {
                if key == brigade || own.contains_key(&key) {
                    continue;
                }
                engine_allocation::reserve(explicit, 1)
                    .map_err(|_| "design context allocation failed")?;
                explicit.push(key);
            } else {
                engine_allocation::reserve(skip_census, 1)
                    .map_err(|_| "design context allocation failed")?;
                skip_census.push(key);
            }
        }
    }
    explicit.sort_unstable();
    skip_census.sort_unstable();
    Ok(in_division && !division.keys.is_empty())
}
fn put_value(
    division: &Division,
    values: &mut BTreeMap<(u32, u32), rows::DesignCountryModifierRow>,
    changed: &mut bool,
    row: rows::DesignCountryModifierRow,
) {
    let key = (row.country, row.modifier);
    if implied_zero(division, &row) {
        *changed |= values.remove(&key).is_some();
    } else if values.get(&key) != Some(&row) {
        values.insert(key, row);
        *changed = true;
    }
}
fn subunit_cost_keys(memory: &impl Memory, base: usize) -> Result<Vec<u32>, &'static str> {
    use engine_native_parts::csub_unit_definition as definition;
    let vtable = engine_sites::at(base, definition::VTABLE_RVA)
        .ok_or("design sub-unit definition vtable address overflow")? as u64;
    let globals = definition::Database::read(memory, base)?.vector();
    let mut keys = engine_allocation::vec(globals.count as usize)
        .map_err(|_| "design context allocation failed")?;
    engine_native_memory::cpdx_array::pointers(
        memory,
        globals,
        "design sub-unit database entry unreadable",
        |index, pointer| {
            if index == 0 {
                return Ok(());
            }
            if pointer == 0 {
                return Err("design sub-unit database entry null");
            }
            let field = |offset: usize| {
                pointer
                    .checked_add(offset)
                    .ok_or("design sub-unit definition address overflow")
            };
            if engine_native_memory::read::<u64>(memory, pointer) != Some(vtable)
                || engine_native_memory::read::<u8>(memory, field(definition::IS_REAL)?) != Some(1)
            {
                return Err("design sub-unit definition identity mismatch");
            }
            let group = engine_native_memory::read::<u32>(
                memory,
                field(engine_sites::after_strength(definition::GROUP))?,
            )
            .ok_or("design sub-unit group unreadable")?;
            if group != 0 {
                keys.push(
                    engine_native_memory::read::<u32>(
                        memory,
                        field(engine_sites::after_strength(definition::DESIGN_COST_MODIFIER))?,
                    )
                    .ok_or("design sub-unit edit cost modifier unreadable")?,
                );
            }
            Ok(())
        },
    )?;
    keys.sort_unstable();
    keys.dedup();
    Ok(keys)
}
fn equipment_database(memory: &impl Memory, base: usize) -> Result<usize, &'static str> {
    use engine_native_parts::cequipment_database as database;
    let pointer = engine_sites::at(base, database::SINGLETON_RVA)
        .and_then(|at| engine_native_memory::read::<u64>(memory, at))
        .and_then(|at| usize::try_from(at).ok())
        .filter(|at| *at != 0)
        .ok_or("design equipment database pointer unreadable or null")?;
    let vtable = engine_sites::at(base, database::VTABLE_RVA)
        .ok_or("design equipment database vtable address overflow")? as u64;
    if engine_native_memory::read::<u64>(memory, pointer) != Some(vtable) {
        return Err("design equipment database identity mismatch");
    }
    Ok(pointer)
}
fn archetype_cost_keys(
    memory: &impl Memory,
    base: usize,
    pointer: usize,
    keys: &mut Vec<u32>,
) -> Result<(), &'static str> {
    use engine_native_parts::{cequipment_database as database, cequipment_type as equipment_type};
    let archetypes = pointer
        .checked_add(database::ARCHETYPES)
        .and_then(|at| engine_native_memory::cpdx_array::Array::read(memory, at, database::ARCHETYPE_STRIDE))
        .filter(|archetypes| archetypes.count > 0)
        .ok_or("design equipment archetype list invalid")?;
    let vtable = engine_sites::at(base, equipment_type::VTABLE_RVA)
        .ok_or("design equipment type vtable address overflow")? as u64;
    engine_allocation::reserve(keys, archetypes.count as usize)
        .map_err(|_| "design context allocation failed")?;
    engine_native_memory::cpdx_array::pointers(
        memory,
        archetypes,
        "design equipment archetype entry unreadable",
        |_, pointer| {
            if pointer == 0 {
                return Err("design equipment archetype entry null");
            }
            let field = |offset: usize| {
                pointer
                    .checked_add(engine_sites::after_strength(offset))
                    .ok_or("design equipment archetype address overflow")
            };
            if engine_native_memory::read::<u64>(memory, pointer) != Some(vtable)
                || engine_native_memory::read::<u8>(memory, field(equipment_type::IS_ARCHETYPE)?) != Some(1)
            {
                return Err("design equipment archetype identity mismatch");
            }
            let key = engine_native_memory::read::<u32>(memory, field(equipment_type::DESIGN_COST_MODIFIER)?)
                .ok_or("design equipment archetype cost modifier unreadable")?;
            if key != 0 {
                keys.push(key);
            }
            Ok(())
        },
    )
}
fn module_cost_keys(
    memory: &impl Memory,
    base: usize,
    pointer: usize,
    keys: &mut Vec<u32>,
) -> Result<(), &'static str> {
    use engine_native_parts::{cequipment_database as database, cequipment_module as module};
    let definitions = pointer
        .checked_add(database::MODULE_DEFINITIONS)
        .and_then(|at| engine_native_memory::cpdx_array::Array::read(memory, at, 8))
        .filter(|definitions| definitions.count > 0)
        .ok_or("design equipment module definitions invalid")?;
    let vtable = engine_sites::at(base, module::VTABLE_RVA)
        .ok_or("design equipment module vtable address overflow")? as u64;
    engine_allocation::reserve(keys, definitions.count as usize)
        .map_err(|_| "design context allocation failed")?;
    engine_native_memory::cpdx_array::pointers(
        memory,
        definitions,
        "design equipment module entry unreadable",
        |index, pointer| {
            if index == 0 {
                return Ok(());
            }
            if pointer == 0 {
                return Err("design equipment module entry null");
            }
            if engine_native_memory::read::<u64>(memory, pointer) != Some(vtable) {
                return Err("design equipment module identity mismatch");
            }
            keys.push(
                pointer
                    .checked_add(module::DESIGN_COST_MODIFIER)
                    .and_then(|at| engine_native_memory::read::<u32>(memory, at))
                    .ok_or("design equipment module cost modifier unreadable")?,
            );
            Ok(())
        },
    )
}
fn census_content(memory: &impl Memory, base: usize) -> Result<Vec<u32>, &'static str> {
    let mut keys = subunit_cost_keys(memory, base)?;
    let database = equipment_database(memory, base)?;
    module_cost_keys(memory, base, database, &mut keys)?;
    archetype_cost_keys(memory, base, database, &mut keys)?;
    keys.sort_unstable();
    keys.dedup();
    Ok(keys)
}
fn division_census(
    memory: &impl Memory,
    base: usize,
    division: &mut Division,
) -> Result<(Vec<u32>, Vec<u32>), &'static str> {
    if !matches!(&division.content, Some((content_base, _)) if *content_base == base) {
        division.content = Some((base, census_content(memory, base)?));
    }
    let content = &division.content.as_ref().expect("sub-unit cost keys read above").1;
    let mut keys = engine_allocation::vec(content.len() + 1)
        .map_err(|_| "design context allocation failed")?;
    keys.extend_from_slice(content);
    keys.push(rows::DesignCountryModifierRow::BRIGADE_HEIGHT);
    keys.sort_unstable();
    keys.dedup();
    let reader = country_reader(memory, base)?;
    let mut countries = engine_allocation::vec(reader.count() as usize)
        .map_err(|_| "design context allocation failed")?;
    for slot in 1..reader.count() {
        if let Some(country) = reader.at(slot)? {
            countries.push(country.id);
        }
    }
    countries.sort_unstable();
    countries.dedup();
    Ok((countries, keys))
}
#[derive(Default)]
struct Cache {
    division: Division,
    designs: HashMap<u64, Demand>,
    organisation_demands: HashMap<u64, u32>,
    template_demands: HashMap<u32, usize>,
    countries: HashMap<u32, HashMap<u32, usize>>,
    types: HashMap<u32, u32>,
    production_caps: HashMap<u32, u32>,
    modules: HashMap<u32, u32>,
    upgrade_currencies: HashMap<u32, u32>,
    owners: Owners,
    dirty: HashMap<u32, bool>,
    values: BTreeMap<(u32, u32), rows::DesignCountryModifierRow>,
    snapshot: Snapshot,
    template_values: BTreeMap<u32, rows::DesignCountryTemplatesRow>,
    template_dirty: HashMap<u32, bool>,
    template_snapshot: Snapshot,
    template_changed: bool,
    template_epoch: Option<u64>,
    template_admitted: bool,
    template_heap_bytes: usize,
    template_published_bytes: usize,
    epoch: Option<u64>,
    generation: u64,
    changed: bool,
    seeded: bool,
    failures: u64,
    failure: Option<&'static str>,
    last_refusal: Option<&'static str>,
    demand_bytes: usize,
    spare_keys: Vec<u32>,
    owner_key_bytes: usize,
    published_bytes: usize,
    definition_memo_base: usize,
    definition_memo: Arc<engine_native_parts::modifier_definition::DefinitionMemo>,
}
static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
static INVALIDATED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
fn worker_reset(cache: &mut Cache) {
    if INVALIDATED.swap(false, std::sync::atomic::Ordering::AcqRel) {
        *cache = Cache::default();
    }
}
fn cache() -> MutexGuard<'static, Cache> {
    CACHE
        .get_or_init(|| Mutex::new(Cache::default()))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn reserve<K: Eq + std::hash::Hash, V>(map: &mut HashMap<K, V>) -> Result<(), &'static str> {
    engine_allocation::reserve_map(map, 1).map_err(|_| "design context allocation failed")
}
impl Cache {
    fn seed_division(&mut self, countries: Vec<u32>, keys: Vec<u32>) -> Result<(), &'static str> {
        let old_keys = std::mem::take(&mut self.division.keys);
        let held = std::mem::take(&mut self.division.countries);
        let rekeyed = old_keys != keys;
        for &country in &held {
            let stays = countries.binary_search(&country).is_ok();
            if stays && !rekeyed {
                continue;
            }
            let own = self.countries.get(&country);
            for &key in &old_keys {
                if (stays && keys.binary_search(&key).is_ok())
                    || own.is_some_and(|own| own.contains_key(&key))
                {
                    continue;
                }
                self.changed |= self.values.remove(&(country, key)).is_some();
            }
            if !stays && own.is_some_and(|own| !own.is_empty()) {
                self.dirty(country)?;
            }
        }
        self.division.keys = keys;
        if rekeyed || self.division.shared_keys.as_slice() != self.division.keys.as_slice() {
            let mut copy = engine_allocation::vec(self.division.keys.len())
                .map_err(|_| "design context allocation failed")?;
            copy.extend_from_slice(&self.division.keys);
            self.division.shared_keys = Arc::new(copy);
        }
        self.division.countries = countries;
        for &country in &held {
            if !self.division.holds(country) {
                self.prune_country(country);
            }
        }
        for index in 0..self.division.countries.len() {
            let country = self.division.countries[index];
            if rekeyed || held.binary_search(&country).is_err() {
                self.enter_division(country)?;
            }
        }
        Ok(())
    }
    fn enter_division(&mut self, country: u32) -> Result<(), &'static str> {
        reserve(&mut self.countries)?;
        self.countries.entry(country).or_default();
        reserve(&mut self.dirty)?;
        self.dirty.entry(country).or_insert(false);
        Ok(())
    }
    fn admit_division(&mut self, country: u32) -> Result<(), &'static str> {
        let Err(at) = self.division.countries.binary_search(&country) else {
            return Ok(());
        };
        engine_allocation::reserve(&mut self.division.countries, 1)
            .map_err(|_| "design context allocation failed")?;
        self.division.countries.insert(at, country);
        self.enter_division(country)
    }
    fn census_division(&mut self, memory: &impl Memory, base: usize) -> Result<(), &'static str> {
        self.division.censused = true;
        self.division.arrivals.clear();
        match division_census(memory, base, &mut self.division) {
            Ok((countries, keys)) => self.seed_division(countries, keys),
            Err(reason) => {
                self.failures = self.failures.saturating_add(1);
                self.last_refusal = Some(reason);
                self.seed_division(Vec::new(), Vec::new())
            }
        }
    }
    fn dirty(&mut self, country: u32) -> Result<(), &'static str> {
        reserve(&mut self.dirty)?;
        self.dirty.insert(country, true);
        Ok(())
    }
    fn prune_country(&mut self, country: u32) {
        if self.countries.get(&country).is_some_and(HashMap::is_empty)
            && !self.division.holds(country)
        {
            if let Some(keys) = self.countries.remove(&country) {
                self.owner_key_bytes -= keys.capacity() * size_of::<(u32, usize)>();
            }
            self.dirty.remove(&country);
            self.owners.remove(country);
        }
    }
    fn remove_key(&mut self, country: u32, key: u32) -> Result<(), &'static str> {
        let counts = self
            .countries
            .get_mut(&country)
            .ok_or("design context owner missing")?;
        let count = counts
            .get_mut(&key)
            .ok_or("design context demand missing")?;
        *count -= 1;
        if *count == 0 {
            counts.remove(&key);
            if !self.division.covers(country, key) {
                self.values.remove(&(country, key));
            }
            self.changed = true;
        }
        self.prune_country(country);
        Ok(())
    }
    fn replace_organisation(&mut self, id: u64, owner: Option<u32>) -> Result<(), &'static str> {
        if self.organisation_demands.get(&id).copied() == owner {
            return Ok(());
        }
        if let Some(old) = self.organisation_demands.remove(&id) {
            self.remove_key(old, ORGANISATION_CHANGE_FACTOR)?;
        }
        if let Some(country) = owner {
            reserve(&mut self.organisation_demands)?;
            reserve(&mut self.countries)?;
            let keys = self.countries.entry(country).or_default();
            let before = keys.capacity();
            reserve(keys)?;
            self.owner_key_bytes += (keys.capacity() - before) * size_of::<(u32, usize)>();
            let count = keys.entry(ORGANISATION_CHANGE_FACTOR).or_default();
            let new_key = *count == 0;
            *count = count
                .checked_add(1)
                .ok_or("design context demand overflow")?;
            self.organisation_demands.insert(id, country);
            if new_key {
                reserve(&mut self.dirty)?;
                self.dirty.entry(country).or_insert(false);
            }
        }
        Ok(())
    }
    fn remove(&mut self, id: u64) -> Result<(), &'static str> {
        self.replace_organisation(id, None)?;
        let Some(old) = self.designs.remove(&id) else {
            return Ok(());
        };
        self.demand_bytes -= old.keys.capacity() * size_of::<u32>();
        for key in old.keys {
            self.remove_key(old.country, key)?;
        }
        let count = self
            .template_demands
            .get_mut(&old.country)
            .ok_or("design template demand missing")?;
        *count -= 1;
        if *count == 0 {
            self.template_demands.remove(&old.country);
            if let Some(row) = self.template_values.remove(&old.country) {
                self.template_heap_bytes -= rows::RowCodec::heap_bytes(&row);
                self.template_changed = true;
            }
            self.template_dirty.remove(&old.country);
        }
        Ok(())
    }
    fn replace(&mut self, id: u64, country: u32, keys: Vec<u32>) -> Result<(), &'static str> {
        if let Some(old) = self.designs.get_mut(&id) {
            if old.country == country && old.keys == keys {
                old.generation = self.generation;
                self.spare_keys = keys;
                return Ok(());
            }
            if old.country == country {
                let counts = self
                    .countries
                    .get_mut(&country)
                    .ok_or("design context owner missing")?;
                for key in old
                    .keys
                    .iter()
                    .filter(|key| keys.binary_search(key).is_err())
                {
                    let count = counts.get_mut(key).ok_or("design context demand missing")?;
                    *count -= 1;
                    if *count == 0 {
                        counts.remove(key);
                        if !self.division.covers(country, *key) {
                            self.values.remove(&(country, *key));
                        }
                        self.changed = true;
                    }
                }
                let mut added = false;
                for key in keys
                    .iter()
                    .filter(|key| old.keys.binary_search(key).is_err())
                {
                    let before = counts.capacity();
                    reserve(counts)?;
                    self.owner_key_bytes +=
                        (counts.capacity() - before) * size_of::<(u32, usize)>();
                    let count = counts.entry(*key).or_default();
                    added |= *count == 0;
                    *count = count
                        .checked_add(1)
                        .ok_or("design context demand overflow")?;
                }
                self.demand_bytes -= old.keys.capacity() * size_of::<u32>();
                self.demand_bytes += keys.capacity() * size_of::<u32>();
                self.spare_keys = std::mem::replace(&mut old.keys, keys);
                old.generation = self.generation;
                if added {
                    reserve(&mut self.dirty)?;
                    self.dirty.entry(country).or_insert(false);
                }
                return Ok(());
            }
        }
        self.remove(id)?;
        let new_owner = !self.template_demands.contains_key(&country);
        reserve(&mut self.countries)?;
        let counts = self.countries.entry(country).or_default();
        let mut newly_demanded = false;
        for key in &keys {
            let before = counts.capacity();
            reserve(counts)?;
            self.owner_key_bytes += (counts.capacity() - before) * size_of::<(u32, usize)>();
            let count = counts.entry(*key).or_default();
            newly_demanded |= *count == 0;
            *count = count
                .checked_add(1)
                .ok_or("design context demand overflow")?;
        }
        if newly_demanded {
            reserve(&mut self.dirty)?;
            self.dirty.entry(country).or_insert(false);
        }
        reserve(&mut self.template_demands)?;
        let template_count = self.template_demands.entry(country).or_default();
        *template_count = template_count
            .checked_add(1)
            .ok_or("design template demand overflow")?;
        if new_owner {
            reserve(&mut self.template_dirty)?;
            self.template_dirty.insert(country, true);
        }
        reserve(&mut self.designs)?;
        self.demand_bytes += keys.capacity() * size_of::<u32>();
        self.designs.insert(
            id,
            Demand {
                country,
                keys,
                generation: self.generation,
            },
        );
        Ok(())
    }
    fn track(
        &mut self,
        memory: &impl Memory,
        definition: &cequipment_variant::DefinitionRow<Arc<rows::VariantDesignState>>,
        modules: &[equipment_module_container::Row],
        first_upgrade: Option<&cequipment_upgrades_instance::Row>,
        organisation_owner: Option<u32>,
    ) -> Result<(), &'static str> {
        let country = definition.identity.creator_link;
        let mut keys = std::mem::take(&mut self.spare_keys);
        keys.clear();
        engine_allocation::reserve(&mut keys, 1).map_err(|_| "design context allocation failed")?;
        keys.push(COMMON_COST_FACTOR);
        let currency = first_upgrade
            .map(|upgrade| {
                immutable_key(
                    memory,
                    &mut self.upgrade_currencies,
                    upgrade.definition_token as u32,
                    upgrade.definition_pointer,
                    engine_native_parts::cequipment_upgrade::COST_CURRENCY,
                )
            })
            .transpose()?
            .unwrap_or(0);
        engine_allocation::reserve(&mut keys, 1).map_err(|_| "design context allocation failed")?;
        keys.push(match currency {
            1 => SHIP_COST_FACTOR,
            2 => AIR_COST_FACTOR,
            _ => TANK_COST_FACTOR,
        });
        let flags = definition.identity.classifier_flags;
        engine_allocation::reserve(&mut keys, 1).map_err(|_| "design context allocation failed")?;
        keys.push(if flags & engine_native_parts::cequipment_type::SHIP_MASK != 0 {
            REFIT_IC_FACTOR
        } else {
            CONVERSION_SPEED_FACTOR
        });
        let family = if flags & engine_native_parts::cequipment_type::SHIP_MASK != 0 {
            Some(SHIP_COST_FACTOR)
        } else if flags & engine_native_parts::cequipment_type::TANK_MASK != 0 {
            Some(TANK_COST_FACTOR)
        } else if flags & engine_native_parts::cequipment_type::PLANE_MASK != 0 {
            Some(AIR_COST_FACTOR)
        } else {
            None
        };
        if let Some(family) = family {
            engine_allocation::reserve(&mut keys, 2)
                .map_err(|_| "design context allocation failed")?;
            keys.push(family);
            if family == AIR_COST_FACTOR {
                keys.push(AIR_EXPERIENCE_TRAINING_FACTOR);
            }
        }
        let token = definition.identity.archetype_token;
        let key = immutable_key(
            memory,
            &mut self.types,
            token,
            definition.archetype_pointer,
            engine_sites::after_strength(engine_native_parts::cequipment_type::DESIGN_COST_MODIFIER),
        )?;
        let cap = immutable_key(
            memory,
            &mut self.production_caps,
            token,
            definition.archetype_pointer,
            engine_sites::after_strength(engine_native_parts::cequipment_type::PRODUCTION_COST_MAX_MODIFIER),
        )?;
        engine_allocation::reserve(&mut keys, modules.len() + 2)
            .map_err(|_| "design context allocation failed")?;
        keys.push(key);
        if cap != 0 {
            keys.push(cap);
        }
        for module in modules {
            keys.push(immutable_key(
                memory,
                &mut self.modules,
                module.definition_token,
                module.definition_pointer,
                engine_native_parts::cequipment_module::DESIGN_COST_MODIFIER,
            )?);
        }
        keys.sort_unstable();
        keys.dedup();
        self.replace(definition.identity.id, country, keys)?;
        self.replace_organisation(definition.identity.id, organisation_owner)
    }
    fn publish(&mut self) -> Result<Snapshot, &'static str> {
        if self.changed || self.snapshot.is_none() {
            let mut output = engine_allocation::vec(self.values.len())
                .map_err(|_| "design context publication allocation failed")?;
            for value in self.values.values() {
                output.push(value.clone());
            }
            self.published_bytes = output.capacity() * size_of::<rows::DesignCountryModifierRow>();
            self.snapshot = Some(Arc::new(rows::TableRows::DesignCountryModifiers(output)));
            self.changed = false;
        }
        Ok(self.snapshot.clone())
    }
    fn refresh(&mut self, memory: &impl Memory, base: usize) -> Result<Snapshot, &'static str> {
        if self.dirty.is_empty() && (!self.template_admitted || self.template_dirty.is_empty()) {
            return self.publish();
        }
        let reader = country_reader(memory, base);
        if self.definition_memo_base != base {
            self.definition_memo =
                Arc::new(engine_native_parts::modifier_definition::DefinitionMemo::default());
            self.definition_memo_base = base;
        }
        let memo = Arc::clone(&self.definition_memo);
        let mut accumulator_bytes = Vec::new();
        let mut explicit_keys = Vec::new();
        let mut skip_census_keys = Vec::new();
        for (country, all) in self.dirty.drain() {
            let Some(keys) = self.countries.get(&country) else {
                continue;
            };
            let owner = reader
                .as_ref()
                .map_err(|e| *e)
                .and_then(|r| r.resolve(country));
            if let Ok(owner) = &owner {
                self.owners.bind(country, owner.id)?;
                if self.template_demands.contains_key(&country) {
                    super::design_template_changes::observe_owner(owner.id);
                }
            }
            if self.template_admitted && self.template_dirty.remove(&country).is_some() {
                let row = template_row(memory, base, country, owner.as_ref().map_err(|e| *e));
                put_template(
                    &mut self.template_values,
                    &mut self.template_heap_bytes,
                    &mut self.template_changed,
                    &mut self.failures,
                    row,
                )?;
            }
            explicit_keys.clear();
            skip_census_keys.clear();
            let use_census = demand_keys_split(
                &self.division,
                &self.values,
                country,
                keys,
                all,
                &mut explicit_keys,
                &mut skip_census_keys,
            )?;
            if explicit_keys.is_empty() && !use_census {
                continue;
            }
            let census_keys = if use_census {
                self.division.keys.as_slice()
            } else {
                &[]
            };
            let address = owner.as_ref().map_err(|e| *e).and_then(|owner| {
                owner
                    .pointer
                    .checked_add(engine_native_memory::country_identity::MODIFIER_ACCUMULATOR)
                    .ok_or("design country accumulator address overflow")
            });
            let mut record_row = |key: u32, value: Result<i64, &'static str>| {
                let row = rows::DesignCountryModifierRow {
                    country,
                    modifier: key,
                    value: value.as_ref().ok().copied(),
                    failure: if value.is_ok() {
                        0
                    } else if owner.is_err() {
                        1
                    } else {
                        2
                    },
                };
                self.failures = self.failures.saturating_add(u64::from(value.is_err()));
                put_value(&self.division, &mut self.values, &mut self.changed, row);
            };
            match address {
                Ok(address) => {
                    engine_native_parts::modifier_accumulator::requested_effective_many_with_census_memo(
                        memory,
                        base,
                        address,
                        &explicit_keys,
                        census_keys,
                        &skip_census_keys,
                        &mut accumulator_bytes,
                        &memo,
                        record_row,
                    );
                }
                Err(reason) => {
                    for &key in &explicit_keys {
                        record_row(key, Err(reason));
                    }
                    for &key in census_keys {
                        if explicit_keys.binary_search(&key).is_err()
                            && skip_census_keys.binary_search(&key).is_err()
                        {
                            record_row(key, Err(reason));
                        }
                    }
                }
            }
        }
        if self.template_admitted {
            for (country, _) in self.template_dirty.drain() {
                if !self.template_demands.contains_key(&country) {
                    continue;
                }
                let _reads = read_accounting::table(TableId::DesignCountryTemplates);
                let owner = reader
                    .as_ref()
                    .map_err(|e| *e)
                    .and_then(|reader| reader.resolve(country));
                if let Ok(owner) = &owner {
                    self.owners.bind(country, owner.id)?;
                    super::design_template_changes::observe_owner(owner.id);
                }
                let row = template_row(memory, base, country, owner.as_ref().map_err(|e| *e));
                put_template(
                    &mut self.template_values,
                    &mut self.template_heap_bytes,
                    &mut self.template_changed,
                    &mut self.failures,
                    row,
                )?;
            }
        }
        super::design_template_changes::prepare();
        self.publish()
    }
    fn admit_templates(&mut self) -> Result<(), &'static str> {
        let mut allocation_failed = false;
        let epoch = super::design_template_changes::take(|id| {
            if let Ok(id) = u32::try_from(id)
                && self
                    .owners
                    .mark(&self.template_demands, &mut self.template_dirty, id)
                    .is_err()
            {
                allocation_failed = true;
            }
        });
        if allocation_failed {
            return Err("design template owner mark allocation failed");
        }
        if epoch.is_some() && self.template_epoch != epoch {
            engine_allocation::reserve_map(&mut self.template_dirty, self.template_demands.len())
                .map_err(|_| "design template owner mark allocation failed")?;
            for country in self.template_demands.keys() {
                self.template_dirty.insert(*country, true);
            }
        }
        self.template_epoch = epoch;
        self.template_admitted = epoch.is_some();
        if epoch.is_none() {
            self.template_snapshot = None;
        }
        Ok(())
    }
    fn publish_templates(&mut self) -> Result<Snapshot, &'static str> {
        if !self.template_admitted {
            return Ok(None);
        }
        if self.template_changed || self.template_snapshot.is_none() {
            let mut rows = engine_allocation::vec(self.template_values.len())
                .map_err(|_| "design template publication allocation failed")?;
            for row in self.template_values.values() {
                rows.push(
                    rows::RowCodec::try_clone(row)
                        .map_err(|_| "design template publication allocation failed")?,
                );
            }
            self.template_published_bytes = rows.capacity()
                * size_of::<rows::DesignCountryTemplatesRow>()
                + rows.iter().map(rows::RowCodec::heap_bytes).sum::<usize>();
            self.template_snapshot = Some(Arc::new(rows::TableRows::DesignCountryTemplates(rows)));
            self.template_changed = false;
        }
        Ok(self.template_snapshot.clone())
    }
}

fn template_row(
    memory: &impl Memory,
    base: usize,
    country: u32,
    owner: Result<&engine_native_memory::country_identity::Country, &'static str>,
) -> rows::DesignCountryTemplatesRow {
    let _reads = read_accounting::table(TableId::DesignCountryTemplates);
    let entries = owner.and_then(|owner| {
        let status = engine_native_memory::read::<u64>(
            memory,
            owner
                .pointer
                .checked_add(ccountry::PRODUCTION_STATUS)
                .ok_or("design template production owner address overflow")?,
        )
        .ok_or("design template production owner unreadable")? as usize;
        if engine_native_memory::read::<u64>(
            memory,
            status
                .checked_add(cproduction_status::COUNTRY)
                .ok_or("design template production owner address overflow")?,
        ) != Some(owner.pointer as u64)
        {
            return Err("design template country backlink mismatch");
        }
        cproduction_status::design_templates::read_templates(memory, base, status)
    });
    let mut row = rows::DesignCountryTemplatesRow {
        country,
        failure: if entries.is_ok() {
            0
        } else if owner.is_err() {
            1
        } else {
            2
        },
        ..Default::default()
    };
    let entries = entries.unwrap_or_default();
    if engine_allocation::reserve(&mut row.uses, entries.len()).is_err()
        || engine_allocation::reserve(&mut row.factors, entries.len()).is_err()
        || engine_allocation::reserve(&mut row.equipment, entries.len()).is_err()
    {
        row.failure = 2;
        return row;
    }
    for entry in entries {
        row.uses.push(entry.uses);
        row.factors.push(entry.factor);
        row.equipment.push(entry.equipment);
    }
    row
}
fn put_template(
    values: &mut BTreeMap<u32, rows::DesignCountryTemplatesRow>,
    heap: &mut usize,
    changed: &mut bool,
    failures: &mut u64,
    row: rows::DesignCountryTemplatesRow,
) -> Result<(), &'static str> {
    *failures = failures.saturating_add(u64::from(row.failure != 0));
    if values.get(&row.country) != Some(&row) {
        *heap += rows::RowCodec::heap_bytes(&row);
        if let Some(old) = values.insert(row.country, row) {
            *heap -= rows::RowCodec::heap_bytes(&old);
        }
        *changed = true;
    }
    Ok(())
}
fn organisation_owner(
    memory: &impl Memory,
    base: usize,
    definition: &cequipment_variant::DefinitionRow<Arc<rows::VariantDesignState>>,
) -> Result<Option<u32>, &'static str> {
    use engine_production::nindustrial_organisation_corganisation as organisation;
    let state = &definition.design;
    if state.design_team == 0 || !state.design_team_serialized {
        return Ok(None);
    }
    if state.design_team as u32 != organisation::REFERENCE_TYPE_ID {
        return Err("design organisation owner has wrong reference kind");
    }
    let pointer = definition
        .organisation_pointer
        .ok_or("design organisation owner resolution not held by this visit")?;
    organisation_owner_at(memory, base, state.design_team, pointer)
}
fn reseed_organisation_owner(
    memory: &impl Memory,
    base: usize,
    definition: &cequipment_variant::DefinitionRow<Arc<rows::VariantDesignState>>,
) -> Result<Option<u32>, &'static str> {
    let state = &definition.design;
    if definition.organisation_pointer.is_some() || state.design_team == 0 {
        return organisation_owner(memory, base, definition);
    }
    if state.design_team_serialized
        && state.design_team as u32
            != engine_production::nindustrial_organisation_corganisation::REFERENCE_TYPE_ID
    {
        return Err("design organisation owner has wrong reference kind");
    }
    let pointer = engine_native_parts::creference_registry::resolve(memory, base, state.design_team)?;
    pointer.map_or(Ok(None), |pointer| {
        organisation_owner_at(memory, base, state.design_team, pointer)
    })
}
fn organisation_owner_at(
    memory: &impl Memory,
    base: usize,
    handle: u64,
    pointer: usize,
) -> Result<Option<u32>, &'static str> {
    use engine_production::nindustrial_organisation_corganisation as organisation;
    if handle as u32 != organisation::REFERENCE_TYPE_ID {
        return Err("design organisation owner has wrong reference kind");
    }
    let vtable = engine_sites::at(base, organisation::VTABLE_RVA)
        .ok_or("design organisation owner identity mismatch")?;
    if engine_native_memory::read::<u64>(memory, pointer) != Some(vtable as u64)
        || engine_native_memory::read::<u64>(
            memory,
            pointer
                .checked_add(organisation::REFERENCE)
                .ok_or("design organisation owner address overflow")?,
        ) != Some(handle)
    {
        return Err("design organisation owner identity mismatch");
    }
    engine_native_memory::read::<u32>(
        memory,
        pointer
            .checked_add(organisation::OWNER)
            .ok_or("design organisation owner address overflow")?,
    )
    .map(Some)
    .ok_or("design organisation owner unreadable")
}

fn country_reader<'a, M: Memory>(
    memory: &'a M,
    base: usize,
) -> Result<ccountry::Reader<'a, M>, &'static str> {
    let state = engine_sites::at(base, cgame_state::SINGLETON_RVA)
        .and_then(|p| engine_native_memory::read::<u64>(memory, p))
        .ok_or("design context game state unreadable")? as usize;
    ccountry::Reader::new(memory, base, state)
}
fn immutable_key(
    memory: &impl Memory,
    cache: &mut HashMap<u32, u32>,
    token: u32,
    pointer: usize,
    offset: usize,
) -> Result<u32, &'static str> {
    if let Some(key) = cache.get(&token) {
        return Ok(*key);
    }
    let key = pointer
        .checked_add(offset)
        .and_then(|p| engine_native_memory::read(memory, p))
        .ok_or("design content modifier key unreadable")?;
    reserve(cache)?;
    cache.insert(token, key);
    Ok(key)
}
pub(super) fn seed_partitioned(
    memory: &impl Memory,
    base: usize,
    variants: &Variants,
    full: bool,
    lanes: usize,
    acquire: &mut impl FnMut(Vec<CountryPart>) -> Result<Vec<CountryPart>, &'static str>,
) -> Result<Snapshots, &'static str> {
    let _reads = read_accounting::table(TableId::DesignCountryModifiers);
    let mut cache = cache();
    worker_reset(&mut cache);
    let cold = cold_demands(&mut cache, memory, base, variants, lanes, acquire);
    seed_cached_with(
        &mut cache,
        memory,
        base,
        variants,
        full,
        super::design_changes::enabled(),
        Cache::admit_templates,
        cold,
        |cache| {
            let dirty_count = cache.dirty.len()
                + if cache.template_admitted { cache.template_dirty.len() } else { 0 };
            if lanes > 1 && dirty_count >= 4 {
                if cache.definition_memo_base != base {
                    cache.definition_memo =
                        Arc::new(engine_native_parts::modifier_definition::DefinitionMemo::default());
                    cache.definition_memo_base = base;
                }
                cache.refresh_partitioned(lanes, acquire)
            } else {
                cache.refresh(memory, base)
            }
        },
    )
}
fn seed_cached_with(
    cache: &mut Cache,
    memory: &impl Memory,
    base: usize,
    variants: &Variants,
    full: bool,
    designs_observed: bool,
    admit_templates: impl FnOnce(&mut Cache) -> Result<(), &'static str>,
    cold: Option<ColdSeed>,
    refresh: impl FnOnce(&mut Cache) -> Result<Snapshot, &'static str>,
) -> Result<Snapshots, &'static str> {
    let full = full || !cache.seeded || cache.failure.is_some();
    if cache.failure.is_some() {
        let failures = cache.failures;
        *cache = Cache::default();
        cache.failures = failures;
    }
    let result = seed_demands(
        cache,
        memory,
        base,
        variants,
        full,
        designs_observed,
        admit_templates,
        cold,
        refresh,
    );
    if let Err(reason) = result {
        cache.seeded = false;
        cache.failure = Some(reason);
        cache.last_refusal = Some(reason);
        cache.failures = cache.failures.saturating_add(1);
        cache.snapshot = None;
        cache.template_snapshot = None;
        cache.template_epoch = None;
    }
    result
}
fn seed_demands(
    cache: &mut Cache,
    memory: &impl Memory,
    base: usize,
    variants: &Variants,
    full: bool,
    designs_observed: bool,
    admit_templates: impl FnOnce(&mut Cache) -> Result<(), &'static str>,
    cold: Option<ColdSeed>,
    refresh: impl FnOnce(&mut Cache) -> Result<Snapshot, &'static str>,
) -> Result<Snapshots, &'static str> {
    admit_templates(cache)?;
    cache.generation = cache
        .generation
        .checked_add(1)
        .ok_or("design context census generation overflow")?;
    let generation = cache.generation;
    let modules = &variants.modules.rows[..variants.modules.outcome.len()];
    let upgrades = &variants.upgrades.rows[..variants.upgrades.outcome.len()];
    let mut module_index = 0;
    let mut upgrade_index = 0;
    let mut cold = cold.map(|cold| cold.install(cache)).transpose()?;
    for definition in &variants.definitions.rows[..variants.definitions.outcome.len()] {
        let first_module = module_index;
        while modules
            .get(module_index)
            .is_some_and(|module| module.variant == definition.identity.id)
        {
            module_index += 1;
        }
        let first_upgrade = upgrade_index;
        while upgrades
            .get(upgrade_index)
            .is_some_and(|upgrade| upgrade.variant == definition.identity.id)
        {
            upgrade_index += 1;
        }
        if designs_observed
            && definition.source_links.is_none()
            && let Some(demand) = cache.designs.get_mut(&definition.identity.id)
        {
            demand.generation = generation;
            continue;
        }
        if let Some(cold) = cold.as_mut() {
            let row = cold
                .next()
                .ok_or("design context seed census incomplete")??;
            if row.id != definition.identity.id {
                return Err("design context seed census order inconsistent");
            }
            cache.demand_bytes += row.keys.capacity() * size_of::<u32>();
            cache.designs.insert(
                row.id,
                Demand {
                    country: row.country,
                    keys: row.keys,
                    generation,
                },
            );
        } else {
            cache.track(
                memory,
                definition,
                &modules[first_module..module_index],
                upgrades[first_upgrade..upgrade_index].first(),
                reseed_organisation_owner(memory, base, definition)?,
            )?;
        }
    }
    if module_index != modules.len() || upgrade_index != upgrades.len() {
        return Err("design context module census order inconsistent");
    }
    let mut removed = engine_allocation::vec(0).map_err(|_| "design context allocation failed")?;
    for (id, demand) in &cache.designs {
        if demand.generation != generation {
            engine_allocation::reserve(&mut removed, 1)
                .map_err(|_| "design context allocation failed")?;
            removed.push(*id);
        }
    }
    for id in removed {
        cache.remove(id)?;
    }
    if full || !cache.division.censused {
        cache.census_division(memory, base)?;
    }
    if full {
        cache.epoch = changes::Observer.take(changes::Table::Designs, &mut |_| {});
        let owners = engine_allocation::collect_vec(cache.countries.keys().copied())
            .map_err(|_| "design context allocation failed")?;
        for country in owners {
            cache.dirty(country)?;
            if cache.template_demands.contains_key(&country) {
                reserve(&mut cache.template_dirty)?;
                cache.template_dirty.insert(country, true);
            }
        }
    }
    cache.seeded = true;
    let modifiers = refresh(cache)?;
    let templates = cache.publish_templates()?;
    Ok((modifiers, templates))
}
pub(super) fn remove(variant: u64) -> Result<(), &'static str> {
    cache().remove(variant)
}

pub(super) fn event(
    memory: &impl Memory,
    base: usize,
    definition: &cequipment_variant::DefinitionRow<Arc<rows::VariantDesignState>>,
    modules: &[equipment_module_container::Row],
    first_upgrade: Option<&cequipment_upgrades_instance::Row>,
) -> Result<(), &'static str> {
    let mut cache = cache();
    let result = organisation_owner(memory, base, definition).and_then(|owner| {
        cache.track(memory, definition, modules, first_upgrade, owner)
    });
    if let Err(reason) = result {
        cache.snapshot = None;
        cache.failure = Some(reason);
        cache.failures = cache.failures.saturating_add(1);
    }
    Ok(())
}
pub(super) fn author(
    memory: &impl Memory,
    base: usize,
    handle: u64,
    pointer: Option<usize>,
    designs: &[u64],
) -> Result<(), &'static str> {
    let mut cache = cache();
    if !cache.seeded || cache.failure.is_some() {
        return Ok(());
    }
    let result = (|| {
        let owner = pointer
            .map(|pointer| organisation_owner_at(memory, base, handle, pointer))
            .transpose()?
            .flatten();
        for id in designs {
            if cache.designs.contains_key(id) {
                cache.replace_organisation(*id, owner)?;
            }
        }
        Ok(())
    })();
    if let Err(reason) = result {
        cache.snapshot = None;
        cache.failure = Some(reason);
        cache.failures = cache.failures.saturating_add(1);
    }
    Ok(())
}

pub(super) fn capture(memory: &impl Memory, base: usize) -> Result<Snapshots, &'static str> {
    capture_partitioned(memory, base, 1, &mut |mut parts| {
        for part in &mut parts {
            part.capture(memory, base);
        }
        Ok(parts)
    })
}
pub(super) fn capture_partitioned(
    memory: &impl Memory,
    base: usize,
    lanes: usize,
    acquire: &mut impl FnMut(Vec<CountryPart>) -> Result<Vec<CountryPart>, &'static str>,
) -> Result<Snapshots, &'static str> {
    let _reads = read_accounting::table(TableId::DesignCountryModifiers);
    let result = capture_inner(|cache| {
        let dirty_count = cache.dirty.len()
            + if cache.template_admitted { cache.template_dirty.len() } else { 0 };
        if lanes > 1 && dirty_count >= 4 {
            if cache.definition_memo_base != base {
                cache.definition_memo =
                    Arc::new(engine_native_parts::modifier_definition::DefinitionMemo::default());
                cache.definition_memo_base = base;
            }
            cache.refresh_partitioned(lanes, acquire)
        } else {
            cache.refresh(memory, base)
        }
    });
    let mut cache = cache();
    if let Err(reason) = result {
        cache.last_refusal = Some(reason);
        cache.failures = cache.failures.saturating_add(1);
        cache.snapshot = None;
        cache.epoch = None;
        cache.template_snapshot = None;
        cache.template_epoch = None;
        cache.template_admitted = false;
    } else {
        cache.last_refusal = None;
    }
    result
}
fn capture_inner(
    refresh: impl FnOnce(&mut Cache) -> Result<Snapshot, &'static str>,
) -> Result<Snapshots, &'static str> {
    let mut cache = cache();
    worker_reset(&mut cache);
    if let Some(reason) = cache.failure {
        return Err(reason);
    }
    let mut allocation_failed = false;
    let epoch = changes::Observer.take(changes::Table::Designs, &mut |id| {
        if let Ok(id) = u32::try_from(id) {
            let Cache {
                owners,
                countries,
                dirty,
                division,
                ..
            } = &mut *cache;
            if owners.mark(countries, dirty, id).is_err() {
                allocation_failed = true;
            }
            if !division.keys.is_empty() && division.countries.binary_search(&id).is_err() {
                if engine_allocation::reserve(&mut division.arrivals, 1).is_err() {
                    allocation_failed = true;
                } else {
                    division.arrivals.push(id);
                }
            }
        }
    });
    if allocation_failed {
        return Err("design context mark allocation failed");
    }
    let mut arrivals = std::mem::take(&mut cache.division.arrivals);
    for &country in &arrivals {
        cache.admit_division(country)?;
    }
    arrivals.clear();
    cache.division.arrivals = arrivals;
    let Some(epoch) = epoch else {
        cache.snapshot = None;
        return Err("design country modifier writer certificate unavailable");
    };
    if cache.epoch != Some(epoch) {
        cache.epoch = Some(epoch);
        let owners = engine_allocation::collect_vec(cache.countries.keys().copied())
            .map_err(|_| "design context allocation failed")?;
        for country in owners {
            cache.dirty(country)?;
        }
    }
    if !cache.seeded {
        return Err("design country context census not acquired");
    }
    cache.admit_templates()?;
    let modifiers = refresh(&mut cache)?;
    let templates = cache.publish_templates()?;
    Ok((modifiers, templates))
}
pub(super) fn invalidate() {
    INVALIDATED.store(true, std::sync::atomic::Ordering::Release);
    super::design_template_changes::invalidate();
}
pub(super) fn input(snapshot: &Snapshot) -> TableInput {
    snapshot.as_ref().map_or_else(
        || unavailable("design country context unavailable").into(),
        |rows| TableInput::SharedComplete(Arc::clone(rows)),
    )
}

pub(super) fn template_input(snapshot: &Snapshot) -> TableInput {
    snapshot.as_ref().map_or_else(
        || unavailable("design production-template writer certificate unavailable").into(),
        |rows| TableInput::SharedComplete(Arc::clone(rows)),
    )
}

struct CountryDemand {
    country: u32,
    keys: Vec<u32>,
    use_census: bool,
    skip_census: Vec<u32>,
    template: bool,
    observe_template: bool,
}
struct SeedInput {
    definition: cequipment_variant::DefinitionRow<Arc<rows::VariantDesignState>>,
    modules: std::ops::Range<usize>,
    upgrade: Option<cequipment_upgrades_instance::Row>,
    owner: Result<Option<u32>, &'static str>,
}
struct SeedRow {
    id: u64,
    country: u32,
    keys: Vec<u32>,
}
struct SeedRows {
    rows: std::vec::IntoIter<SeedRow>,
    failure: Option<&'static str>,
}
impl Iterator for SeedRows {
    type Item = Result<SeedRow, &'static str>;
    fn next(&mut self) -> Option<Self::Item> {
        self.rows
            .next()
            .map(Ok)
            .or_else(|| self.failure.take().map(Err))
    }
}
struct ColdSeed {
    rows: Vec<SeedRow>,
    caches: Vec<Cache>,
    failure: Option<&'static str>,
}
impl ColdSeed {
    fn refused(reason: &'static str) -> Self {
        Self {
            rows: Vec::new(),
            caches: Vec::new(),
            failure: Some(reason),
        }
    }
    fn install(self, cache: &mut Cache) -> Result<SeedRows, &'static str> {
        engine_allocation::reserve_map(&mut cache.designs, self.rows.len())
            .map_err(|_| "design context seed join allocation failed")?;
        let country_count = self.caches.iter().map(|part| part.countries.len()).sum();
        let template_count = self
            .caches
            .iter()
            .map(|part| part.template_demands.len())
            .sum();
        let organisation_count = self
            .caches
            .iter()
            .map(|part| part.organisation_demands.len())
            .sum();
        engine_allocation::reserve_map(&mut cache.template_demands, template_count)
            .map_err(|_| "design context seed join allocation failed")?;
        engine_allocation::reserve_map(&mut cache.organisation_demands, organisation_count)
            .map_err(|_| "design context seed join allocation failed")?;
        engine_allocation::reserve_map(&mut cache.countries, country_count)
            .map_err(|_| "design context seed join allocation failed")?;
        engine_allocation::reserve_map(&mut cache.dirty, country_count)
            .map_err(|_| "design context seed join allocation failed")?;
        engine_allocation::reserve_map(&mut cache.template_dirty, template_count)
            .map_err(|_| "design context seed join allocation failed")?;
        for mut part in self.caches {
            for (country, keys) in part.countries.drain() {
                if let Some(target) = cache.countries.get_mut(&country) {
                    let before = target.capacity();
                    engine_allocation::reserve_map(target, keys.len())
                        .map_err(|_| "design context seed join allocation failed")?;
                    cache.owner_key_bytes +=
                        (target.capacity() - before) * size_of::<(u32, usize)>();
                    for (key, amount) in keys {
                        let count = target.entry(key).or_default();
                        *count = count
                            .checked_add(amount)
                            .ok_or("design context demand overflow")?;
                    }
                } else {
                    cache.owner_key_bytes += keys.capacity() * size_of::<(u32, usize)>();
                    cache.countries.insert(country, keys);
                }
            }
            for (country, amount) in part.template_demands.drain() {
                let count = cache.template_demands.entry(country).or_default();
                *count = count
                    .checked_add(amount)
                    .ok_or("design template demand overflow")?;
            }
            cache
                .organisation_demands
                .extend(part.organisation_demands.drain());
            for (country, all) in part.dirty.drain() {
                cache
                    .dirty
                    .entry(country)
                    .and_modify(|old| *old |= all)
                    .or_insert(all);
            }
            cache.template_dirty.extend(part.template_dirty.drain());
        }
        Ok(SeedRows {
            rows: self.rows.into_iter(),
            failure: self.failure,
        })
    }
}
fn seed_operand(
    memory: &impl Memory,
    held: &mut HashMap<u32, u32>,
    local: &mut HashMap<u32, u32>,
    token: u32,
    pointer: usize,
    offset: usize,
) -> Result<(), &'static str> {
    let key = immutable_key(memory, held, token, pointer, offset)?;
    if !local.contains_key(&token) {
        reserve(local)?;
        local.insert(token, key);
    }
    Ok(())
}
fn seed_operands(cache: &mut Cache, parts: &mut [CountryPart], memory: &impl Memory, base: usize) {
    let _reads = read_accounting::table(TableId::DesignCountryModifiers);
    let mut failure = None;
    for part in parts {
        let seed = part.seed.as_mut().unwrap();
        for input in &mut seed.inputs {
            input.owner = if let Some(reason) = failure {
                Err(reason)
            } else {
                (|| {
                    let owner = reseed_organisation_owner(memory, base, &input.definition)?;
                    if let Some(upgrade) = input.upgrade.as_ref() {
                        seed_operand(
                            memory,
                            &mut cache.upgrade_currencies,
                            &mut seed.cache.upgrade_currencies,
                            upgrade.definition_token as u32,
                            upgrade.definition_pointer,
                            engine_native_parts::cequipment_upgrade::COST_CURRENCY,
                        )?;
                    }
                    seed_operand(
                        memory,
                        &mut cache.types,
                        &mut seed.cache.types,
                        input.definition.identity.archetype_token,
                        input.definition.archetype_pointer,
                        engine_sites::after_strength(engine_native_parts::cequipment_type::DESIGN_COST_MODIFIER),
                    )?;
                    seed_operand(
                        memory,
                        &mut cache.production_caps,
                        &mut seed.cache.production_caps,
                        input.definition.identity.archetype_token,
                        input.definition.archetype_pointer,
                        engine_sites::after_strength(engine_native_parts::cequipment_type::PRODUCTION_COST_MAX_MODIFIER),
                    )?;
                    for module in &seed.modules[input.modules.clone()] {
                        seed_operand(
                            memory,
                            &mut cache.modules,
                            &mut seed.cache.modules,
                            module.definition_token,
                            module.definition_pointer,
                            engine_native_parts::cequipment_module::DESIGN_COST_MODIFIER,
                        )?;
                    }
                    Ok(owner)
                })()
            };
            failure = input.owner.err();
        }
    }
}
struct SeedPart {
    acquired: bool,
    inputs: Vec<SeedInput>,
    modules: Vec<equipment_module_container::Row>,
    cache: Cache,
    rows: Vec<SeedRow>,
}
impl SeedPart {
    fn read(&mut self, memory: &impl Memory, _base: usize) -> Result<(), &'static str> {
        let _reads = read_accounting::table(TableId::DesignCountryModifiers);
        self.acquired = true;
        self.rows.clear();
        engine_allocation::reserve(&mut self.rows, self.inputs.len())
            .map_err(|_| "design context seed allocation failed")?;
        for input in &self.inputs {
            let owner = input.owner?;
            self.cache.track(
                memory,
                &input.definition,
                &self.modules[input.modules.clone()],
                input.upgrade.as_ref(),
                owner,
            )?;
            let id = input.definition.identity.id;
            let demand = self
                .cache
                .designs
                .remove(&id)
                .ok_or("design context seed identity repeated")?;
            self.rows.push(SeedRow {
                id,
                country: demand.country,
                keys: demand.keys,
            });
        }
        Ok(())
    }
}
fn cold_demands(
    cache: &mut Cache,
    memory: &impl Memory,
    base: usize,
    variants: &Variants,
    lanes: usize,
    acquire: &mut impl FnMut(Vec<CountryPart>) -> Result<Vec<CountryPart>, &'static str>,
) -> Option<ColdSeed> {
    if lanes <= 1
        || cache.seeded
        || cache.failure.is_some()
        || cache.generation != 0
        || !cache.designs.is_empty()
    {
        return None;
    }
    let definitions = &variants.definitions.rows[..variants.definitions.outcome.len()];
    if definitions.len() < 64 {
        return None;
    }
    let mut parts = engine_allocation::advisory(|| {
        let width = definitions.len().div_ceil(lanes);
        let modules = &variants.modules.rows[..variants.modules.outcome.len()];
        let upgrades = &variants.upgrades.rows[..variants.upgrades.outcome.len()];
        let mut ids =
            engine_allocation::collect_vec(definitions.iter().map(|row| row.identity.id)).ok()?;
        ids.sort_unstable();
        if ids.windows(2).any(|pair| pair[0] == pair[1]) {
            return None;
        }
        let mut parts = engine_allocation::vec(definitions.len().div_ceil(width)).ok()?;
        let (mut module, mut upgrade) = (0, 0);
        for chunk in definitions.chunks(width) {
            let module_start = module;
            let mut inputs = engine_allocation::vec(chunk.len()).ok()?;
            for row in chunk {
                let first = module;
                while modules
                    .get(module)
                    .is_some_and(|m| m.variant == row.identity.id)
                {
                    module += 1;
                }
                let first_upgrade = upgrade;
                while upgrades
                    .get(upgrade)
                    .is_some_and(|u| u.variant == row.identity.id)
                {
                    upgrade += 1;
                }
                inputs.push(SeedInput {
                    definition: cequipment_variant::DefinitionRow {
                        identity: row.identity,
                        archetype_pointer: row.archetype_pointer,
                        organisation_pointer: row.organisation_pointer,
                        source_links: None,
                        display_name: row.display_name,
                        variant_name: row.variant_name,
                        explicit_entity: row.explicit_entity,
                        icon_active: row.icon_active,
                        icon_kind: row.icon_kind,
                        icon: row.icon,
                        version: row.version,
                        design: Arc::clone(&row.design),
                    },
                    owner: Err("design context seed operands not acquired"),
                    modules: first - module_start..module - module_start,
                    upgrade: upgrades
                        .get(first_upgrade)
                        .filter(|_| first_upgrade < upgrade)
                        .copied(),
                });
            }
            parts.push(CountryPart {
                ordinal: parts.len(),
                demands: Vec::new(),
                division_keys: Arc::default(),
                owners: Vec::new(),
                modifiers: Vec::new(),
                templates: Vec::new(),
                memo: None,
                failure: None,
                complete: false,
                seed: Some(SeedPart {
                    acquired: false,
                    inputs,
                    modules: copy_vec(&modules[module_start..module]).ok()?,
                    cache: Cache::default(),
                    rows: Vec::new(),
                }),
            });
        }
        if module != modules.len() || upgrade != upgrades.len() {
            return None;
        }
        Some(parts)
    })?;
    seed_operands(cache, &mut parts, memory, base);
    let count = parts.len();
    let mut parts = match acquire(parts) {
        Ok(parts) => parts,
        Err(reason) => return Some(ColdSeed::refused(reason)),
    };
    parts.sort_unstable_by_key(|part| part.ordinal);
    if parts.len() != count
        || parts.iter().enumerate().any(|(i, part)| {
            part.ordinal != i || !part.seed.as_ref().is_some_and(|seed| seed.acquired)
        })
    {
        return Some(ColdSeed::refused(
            "design context seed acquisition incomplete",
        ));
    }
    let joined = (|| {
        let mut rows = engine_allocation::vec(definitions.len())
            .map_err(|_| "design context seed join allocation failed")?;
        let mut caches = engine_allocation::vec(parts.len())
            .map_err(|_| "design context seed join allocation failed")?;
        let mut failure = None;
        for part in &mut parts {
            let seed = part.seed.as_mut().unwrap();
            rows.append(&mut seed.rows);
            caches.push(std::mem::take(&mut seed.cache));
            if part.failure.is_some() {
                failure = part.failure;
                break;
            }
        }
        Ok(ColdSeed {
            rows,
            caches,
            failure,
        })
    })();
    Some(joined.unwrap_or_else(ColdSeed::refused))
}

pub struct CountryPart {
    seed: Option<SeedPart>,
    ordinal: usize,
    demands: Vec<CountryDemand>,
    division_keys: Arc<Vec<u32>>,
    owners: Vec<(u32, u32)>,
    modifiers: Vec<rows::DesignCountryModifierRow>,
    templates: Vec<rows::DesignCountryTemplatesRow>,
    memo: Option<(usize, Arc<engine_native_parts::modifier_definition::DefinitionMemo>)>,
    failure: Option<&'static str>,
    complete: bool,
}
impl CountryPart {
    pub fn seed_work(&self) -> bool {
        self.seed.is_some()
    }
    pub fn capture(&mut self, memory: &impl Memory, base: usize) {
        if let Some(seed) = self.seed.as_mut() {
            self.failure = seed.read(memory, base).err();
            self.complete = self.failure.is_none();
            return;
        }
        self.owners.clear();
        self.modifiers.clear();
        self.templates.clear();
        self.complete = false;
        self.failure = self.read(memory, base).err();
        self.complete = self.failure.is_none();
    }
    fn read(&mut self, memory: &impl Memory, base: usize) -> Result<(), &'static str> {
        let _reads = read_accounting::table(TableId::DesignCountryModifiers);
        engine_allocation::reserve(&mut self.owners, self.demands.len())
            .map_err(|_| "design context partition allocation failed")?;
        engine_allocation::reserve(&mut self.templates, self.demands.len())
            .map_err(|_| "design context partition allocation failed")?;
        engine_allocation::reserve(
            &mut self.modifiers,
            self.demands.iter().map(|demand| demand.keys.len()).sum(),
        )
        .map_err(|_| "design context partition allocation failed")?;
        let reader = country_reader(memory, base);
        let fallback_memo;
        let memo = match &self.memo {
            Some((memo_base, shared)) if *memo_base == base => &**shared,
            _ => {
                fallback_memo = engine_native_parts::modifier_definition::DefinitionMemo::default();
                &fallback_memo
            }
        };
        let mut accumulator_bytes = Vec::new();
        let mut allocation_failed = false;
        for demand in &self.demands {
            let owner = reader
                .as_ref()
                .map_err(|e| *e)
                .and_then(|reader| reader.resolve(demand.country));
            if let Ok(owner) = &owner {
                self.owners.push((demand.country, owner.id));
                if demand.observe_template {
                    super::design_template_changes::observe_owner(owner.id);
                }
            }
            if demand.template {
                self.templates.push(template_row(
                    memory,
                    base,
                    demand.country,
                    owner.as_ref().map_err(|e| *e),
                ));
            }
            if demand.keys.is_empty() && !demand.use_census {
                continue;
            }
            let census_keys = if demand.use_census {
                self.division_keys.as_slice()
            } else {
                &[]
            };
            let address = owner.as_ref().map_err(|e| *e).and_then(|owner| {
                owner
                    .pointer
                    .checked_add(engine_native_memory::country_identity::MODIFIER_ACCUMULATOR)
                    .ok_or("design country accumulator address overflow")
            });
            let mut push_row = |key: u32, value: Result<i64, &'static str>| {
                if self.modifiers.len() == self.modifiers.capacity()
                    && engine_allocation::reserve(&mut self.modifiers, 1).is_err()
                {
                    allocation_failed = true;
                    return;
                }
                self.modifiers.push(rows::DesignCountryModifierRow {
                    country: demand.country,
                    modifier: key,
                    value: value.as_ref().ok().copied(),
                    failure: if value.is_ok() {
                        0
                    } else if owner.is_err() {
                        1
                    } else {
                        2
                    },
                });
            };
            match address {
                Ok(address) => {
                    engine_native_parts::modifier_accumulator::requested_effective_many_with_census_memo(
                        memory,
                        base,
                        address,
                        &demand.keys,
                        census_keys,
                        &demand.skip_census,
                        &mut accumulator_bytes,
                        &memo,
                        push_row,
                    );
                }
                Err(reason) => {
                    for &key in &demand.keys {
                        push_row(key, Err(reason));
                    }
                    for &key in census_keys {
                        if demand.keys.binary_search(&key).is_err()
                            && demand.skip_census.binary_search(&key).is_err()
                        {
                            push_row(key, Err(reason));
                        }
                    }
                }
            }
            if allocation_failed {
                return Err("design context partition allocation failed");
            }
        }
        Ok(())
    }
}
impl Cache {
    fn refresh_partitioned(
        &mut self,
        lanes: usize,
        acquire: &mut impl FnMut(Vec<CountryPart>) -> Result<Vec<CountryPart>, &'static str>,
    ) -> Result<Snapshot, &'static str> {
        if self.dirty.is_empty() && (!self.template_admitted || self.template_dirty.is_empty()) {
            return self.publish();
        }
        let mut demands = engine_allocation::vec(self.dirty.len() + self.template_dirty.len())
            .map_err(|_| "design context partition allocation failed")?;
        for (country, all) in self.dirty.drain() {
            let Some(keys) = self.countries.get(&country) else {
                continue;
            };
            let mut demanded = Vec::new();
            let mut skip_census = Vec::new();
            let use_census = demand_keys_split(
                &self.division,
                &self.values,
                country,
                keys,
                all,
                &mut demanded,
                &mut skip_census,
            )
            .map_err(|_| "design context partition allocation failed")?;
            demands.push(CountryDemand {
                country,
                keys: demanded,
                use_census,
                skip_census,
                template: self.template_admitted && self.template_dirty.remove(&country).is_some(),
                observe_template: self.template_demands.contains_key(&country),
            });
        }
        if self.template_admitted {
            for (country, _) in self.template_dirty.drain() {
                if self.template_demands.contains_key(&country) {
                    demands.push(CountryDemand {
                        country,
                        keys: Vec::new(),
                        use_census: false,
                        skip_census: Vec::new(),
                        template: true,
                        observe_template: true,
                    });
                }
            }
        }
        let width = demands.len().div_ceil(lanes.max(1)).max(8);
        let part_count = demands.len().div_ceil(width);
        let mut parts = engine_allocation::vec(part_count)
            .map_err(|_| "design context partition allocation failed")?;
        for (index, demand) in demands.into_iter().enumerate() {
            if index % width == 0 {
                parts.push(CountryPart {
                    seed: None,
                    ordinal: parts.len(),
                    demands: engine_allocation::vec(width)
                        .map_err(|_| "design context partition allocation failed")?,
                    division_keys: Arc::clone(&self.division.shared_keys),
                    owners: Vec::new(),
                    modifiers: Vec::new(),
                    templates: Vec::new(),
                    memo: Some((self.definition_memo_base, Arc::clone(&self.definition_memo))),
                    failure: None,
                    complete: false,
                });
            }
            parts.last_mut().unwrap().demands.push(demand);
        }
        let count = parts.len();
        let mut parts = acquire(parts)?;
        parts.sort_unstable_by_key(|part| part.ordinal);
        if parts.len() != count
            || parts
                .iter()
                .enumerate()
                .any(|(index, part)| part.ordinal != index || !part.complete)
        {
            return Err(parts
                .iter()
                .find_map(|part| part.failure)
                .unwrap_or("design context partition acquisition incomplete"));
        }
        for part in parts {
            for (country, owner) in part.owners {
                self.owners.bind(country, owner)?;
            }
            for row in part.modifiers {
                self.failures = self.failures.saturating_add(u64::from(row.failure != 0));
                put_value(&self.division, &mut self.values, &mut self.changed, row);
            }
            for row in part.templates {
                put_template(
                    &mut self.template_values,
                    &mut self.template_heap_bytes,
                    &mut self.template_changed,
                    &mut self.failures,
                    row,
                )?;
            }
        }
        super::design_template_changes::prepare();
        self.publish()
    }
}
