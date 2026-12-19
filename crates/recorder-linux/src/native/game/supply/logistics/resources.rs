use super::{
    BASE_MODIFIERS, Block, Country, Game, Modifiers, Nation, Result, State, TEMPORARY_RESOURCES,
    database,
};
use crate::native::game::modifiers::COUNTRY_MODIFIERS;
use engine_native::{
    cdynamic_modifier, cdynamic_modifier_container as container, cstate,
    dynamic_modifier_entry as entry, modifier_accumulator, modifier_definition::Operands,
};
use engine_native_memory::modifier_cache::Value;
use engine_resources::{
    ccountry_resources as country, cstrategic_resource as resource,
    cstrategic_resource_database as db, cstrategic_resource_pool as pool, resource_map,
};
use engine_sites::Rva;
use replay_data::rows::{
    CountryBuildingResourceRow, CountryOilFactorRow, StateDynamicModifierRow, StateResourceRow,
    StateTemporaryResourceRow, TableRows,
};

const DYNAMIC_MODIFIERS: usize = 0x738;
const CONTAINER: Rva = Rva(0x447a118);
const ENTRY: Rva = Rva(0x447a290);
const DEFINITION: Rva = Rva(0x447a0b8);
const STATE_ADDITIVE_KEY: usize = 0xd8;
const STATE_FACTOR_KEY: usize = 0xdc;
const TEMPORARY_KEY: usize = 0xe0;
const COST_KEY: usize = 0xe4;

pub(super) struct Descriptor {
    pub(super) address: usize,
    token: u32,
    keys: [u32; 4],
}

pub(super) fn definitions(game: &Game) -> Result<Vec<Descriptor>> {
    let definitions = game.resource_definitions()?;
    let database = game.pointer(game.site(database::DATABASE)?, 0)?;
    let items = game.pointers(database, db::ITEMS)?;
    let mut descriptors = Vec::with_capacity(definitions.len());
    for definition in definitions {
        let address = *items
            .get(definition.id as usize)
            .ok_or("native resource descriptor missing")?;
        let data = Block::<{ COST_KEY + 4 }>::read(game, address)?;
        if data.pointer(0)? != game.site(database::RESOURCE)?
            || data.field::<u32>(resource::TOKEN_ID)? != definition.token
        {
            return Err("native resource descriptor changed during capture");
        }
        descriptors.push(Descriptor {
            address,
            token: definition.token,
            keys: [
                data.field(STATE_ADDITIVE_KEY)?,
                data.field(STATE_FACTOR_KEY)?,
                data.field(COST_KEY)?,
                data.field(TEMPORARY_KEY)?,
            ],
        });
    }
    Ok(descriptors)
}

pub(super) fn dynamic_modifiers(game: &Game, states: &[State]) -> Result<TableRows> {
    let mut rows = Vec::new();
    for state in states {
        if state.data.pointer(DYNAMIC_MODIFIERS)? != game.site(CONTAINER)?
            || state.data.pointer(DYNAMIC_MODIFIERS + container::COUNTRY)? != 0
            || state
                .data
                .field::<u32>(DYNAMIC_MODIFIERS + container::STATE)?
                != state.id
        {
            return Err("native dynamic modifier state or container mismatch");
        }
        let entries = state.header(DYNAMIC_MODIFIERS + container::ENTRIES, entry::STRIDE)?;
        for ordinal in 0..entries.count {
            let pointer = entries
                .element(ordinal, entry::STRIDE)
                .ok_or("missing native state modifier")?;
            let item = Block::<{ entry::STRIDE }>::read(game, pointer)?;
            if item.pointer(0)? != game.site(ENTRY)? {
                return Err("native state modifier entry type mismatch");
            }
            let definition = item.pointer(entry::DEFINITION)?;
            game.check(
                definition,
                DEFINITION,
                "native state modifier definition type mismatch",
            )?;
            let token = game.text(definition + cdynamic_modifier::ID)?;
            if token.is_empty() {
                return Err("native state modifier name is empty");
            }
            rows.push(StateDynamicModifierRow {
                state: state.id,
                ordinal,
                token,
                scope_country: item.field(entry::SCOPE_COUNTRY)?,
                scope_state: item.field(entry::SCOPE_STATE)?,
            });
        }
    }
    Ok(TableRows::StateDynamicModifiers(rows))
}

pub(super) fn building_resources(
    game: &Game,
    nations: &[Nation],
    descriptors: &[Descriptor],
) -> Result<TableRows> {
    let mut rows = Vec::new();
    for nation in nations {
        let first = rows.len();
        let entries = game.array(
            nation.resources,
            country::BUILDING_RESOURCE_OVERRIDES,
            country::OVERRIDE_STRIDE,
        )?;
        for entry in 0..entries.count {
            let pointer = entries
                .element(entry, country::OVERRIDE_STRIDE)
                .ok_or("native building resource entry missing")?;
            let building = game.field(pointer, country::OVERRIDE_BUILDING)?;
            let amounts = game.array(
                pointer,
                country::OVERRIDE_RESOURCES,
                country::OVERRIDE_RESOURCE_STRIDE,
            )?;
            for index in 0..amounts.count.max(1) {
                let (resource, amount) = if amounts.count == 0 {
                    (0, 0)
                } else {
                    let pointer = amounts
                        .element(index, country::OVERRIDE_RESOURCE_STRIDE)
                        .ok_or("native building resource amount missing")?;
                    let item = Block::<{ country::OVERRIDE_RESOURCE_STRIDE }>::read(game, pointer)?;
                    let token = match item.field::<u32>(0)? {
                        0 => 0,
                        id => {
                            descriptors
                                .get(id as usize - 1)
                                .ok_or("native building resource outside database")?
                                .token
                        }
                    };
                    (token, item.field(8)?)
                };
                rows.push(CountryBuildingResourceRow {
                    country: nation.country.id,
                    ordinal: u32::try_from(rows.len() - first)
                        .map_err(|_| "native building resource count overflow")?,
                    entry,
                    building,
                    count: amounts.count,
                    resource,
                    amount,
                });
            }
        }
    }
    Ok(TableRows::CountryBuildingResources(rows))
}

pub(super) fn oil_factors(
    game: &Game,
    countries: &[Country],
    registry: Modifiers,
) -> Result<TableRows> {
    let mut rows = Vec::with_capacity(countries.len());
    let key = resource_map::PRODUCTION_OIL_FACTOR;
    let operands = registry.operands(game, key, b"MODIFIER_PRODUCTION_OIL_FACTOR")?;
    for country in countries {
        let value =
            modifier_accumulator::lookup_at(game, country.pointer + COUNTRY_MODIFIERS, key)?;
        let factor = operands.effective(value.raw);
        if factor != 0 {
            rows.push(CountryOilFactorRow {
                country: country.id,
                factor,
            });
        }
    }
    Ok(TableRows::CountryOilFactors(rows))
}

pub(super) struct Values {
    keys: Vec<u32>,
    operands: Vec<Operands>,
    values: Vec<Value>,
}

impl Values {
    pub(super) fn new(game: &Game, registry: Modifiers, mut keys: Vec<u32>) -> Result<Self> {
        keys.retain(|&key| key != 0);
        keys.sort_unstable();
        keys.dedup();
        let operands = keys
            .iter()
            .map(|&key| registry.registered_operands(game, key))
            .collect::<Result<_>>()?;
        Ok(Self {
            values: vec![Value::default(); keys.len()],
            keys,
            operands,
        })
    }

    pub(super) fn read(&mut self, game: &Game, accumulator: usize) -> Result<()> {
        modifier_accumulator::lookup_many_at(game, accumulator, &self.keys, &mut self.values)
    }

    pub(super) fn get(&self, key: u32) -> Result<i64> {
        if key == 0 {
            return Ok(0);
        }
        let index = self
            .keys
            .binary_search(&key)
            .map_err(|_| "native modifier missing from requested keys")?;
        let value = self.values[index];
        Ok(if value.present {
            self.operands[index].effective(value.raw)
        } else {
            0
        })
    }
}

pub(super) fn amounts(
    game: &Game,
    states: &[State],
    descriptors: &[Descriptor],
    registry: Modifiers,
) -> Result<[TableRows; 2]> {
    let mut rows = Vec::new();
    let mut temporary = Vec::new();
    let keys = descriptors
        .iter()
        .flat_map(|descriptor| descriptor.keys)
        .collect();
    let mut values = Values::new(game, registry, keys)?;
    for state in states {
        let amounts = state.header(cstate::RESOURCE_POOL + pool::VALUES, pool::VALUE_STRIDE)?;
        if state.data.pointer(cstate::RESOURCE_POOL)? != game.site(database::POOL)?
            || amounts.count as usize != descriptors.len() + 1
        {
            return Err("native state resources disagree with database");
        }
        let temporary_enabled = state.data.field::<u8>(resource_map::STATE_TEMPORARY_FLAG)? != 0
            || state.header(TEMPORARY_RESOURCES, 0x20)?.count != 0;
        values.read(game, state.pointer + BASE_MODIFIERS)?;
        for (index, descriptor) in descriptors.iter().enumerate() {
            let resource = descriptor.token;
            let address = amounts
                .element(index as u32 + 1, pool::VALUE_STRIDE)
                .ok_or("native state resource missing")?;
            let bytes = match address.checked_sub(state.pointer) {
                Some(offset) if offset <= state.data.0.len() - 12 => state.data.field(offset)?,
                _ => game.field(address, 0)?,
            };
            let [additive, factor, cost, extra] = descriptor.keys;
            let row = StateResourceRow {
                state: state.id,
                resource,
                pool: pool::from_record(bytes, resource)?,
                additive: values.get(additive)?,
                factor: values.get(factor)?,
                cost: values.get(cost)?,
            };
            if row.pool != 0 || row.additive != 0 || row.factor != 0 || row.cost != 0 {
                rows.push(row);
            }
            let amount = values.get(extra)?;
            if temporary_enabled && amount != 0 {
                temporary.push(StateTemporaryResourceRow {
                    state: state.id,
                    resource,
                    amount,
                });
            }
        }
    }
    rows.sort_unstable_by_key(|row| (row.state, row.resource));
    temporary.sort_unstable_by_key(|row| (row.state, row.resource));
    Ok([
        TableRows::StateResources(rows),
        TableRows::StateTemporaryResources(temporary),
    ])
}
