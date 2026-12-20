use super::{Block, Game, Result, Snapshot};
use engine_native_memory::{country_identity::Country, cpdx_array::Array};
use engine_native_parts::cstate_template;
use engine_resources::{
    ccountry_resources as country, cstrategic_resource as resource,
    cstrategic_resource_database as database, cstrategic_resource_pool as pool,
    state_resource_entry as entry,
};
use engine_sites::Rva;
use replay_data::rows::{
    CountryResourceRow, ResourceDefinitionRow, StateBaseResourceRow, TableId, TableRows,
};

pub(super) const DATABASE: Rva = Rva(0x454d390);
const DATABASE_TYPE: Rva = Rva(0x448a638);
pub(super) const RESOURCE: Rva = Rva(0x448a518);
pub(super) const POOL: Rva = Rva(0x448a578);
pub(super) const COUNTRY_RESOURCES: Rva = Rva(0x43bcd88);
const STATE_TEMPLATE: Rva = Rva(0x43a6d88);
pub(super) const RESOURCES: usize = 0x11c0;
const ACTIVE: usize = 0x0c;
const INDEX: usize = 0xc0;
const FACTORY_COST: usize = 0xc8;
const TEMPLATE: usize = 0x20;
const BASE_RESOURCES: usize = 0xf0;
const POOL_SIZE: usize = country::ADJUSTMENT_POOL - country::PRODUCED_POOL;
type Resources = Block<{ country::EXPORTED_POOL + POOL_SIZE }>;

impl Game {
    pub(super) fn resources(&self, countries: &[Country], links: Array, snapshot: &mut Snapshot) {
        match self.resource_definitions() {
            Ok(definitions) => {
                snapshot.record(
                    TableId::CountryResources,
                    self.country_resources(&definitions, countries, links),
                );
                snapshot
                    .tables
                    .push(TableRows::ResourceDefinitions(definitions));
            }
            Err(reason) => snapshot.unavailable.extend([
                (TableId::ResourceDefinitions, reason),
                (TableId::CountryResources, reason),
            ]),
        }
    }

    pub(super) fn resource_definitions(&self) -> Result<Vec<ResourceDefinitionRow>> {
        let db = self.pointer(self.site(DATABASE)?, 0)?;
        self.check(db, DATABASE_TYPE, "native resource database type mismatch")?;
        let items = self.pointers(db, database::ITEMS)?;
        let keys = self.array(db, database::KEYS, database::KEY_STRIDE)?;
        if items.len() != keys.count as usize + 1 {
            return Err("native resource descriptors disagree with database keys");
        }
        let mut rows = Vec::new();
        for (ordinal, &pointer) in items.iter().skip(1).enumerate() {
            let id = ordinal as u32 + 1;
            let key = keys
                .element(ordinal as u32, database::KEY_STRIDE)
                .ok_or("missing native resource key")?;
            let token = self.field(key, 0)?;
            let body = Block::<{ FACTORY_COST + 8 }>::read(self, pointer)?;
            let active = body.field::<u8>(ACTIVE)?;
            if body.pointer(0)? != self.site(RESOURCE)?
                || body.field::<u32>(INDEX)? != id
                || body.field::<u32>(resource::TOKEN_ID)? != token
                || active > 1
            {
                return Err("native resource descriptor disagrees with database");
            }
            rows.push(ResourceDefinitionRow {
                id,
                token,
                active,
                factory_cost: body.field(FACTORY_COST)?,
            });
        }
        Ok(rows)
    }

    fn country_resources(
        &self,
        definitions: &[ResourceDefinitionRow],
        countries: &[Country],
        links: Array,
    ) -> Result<TableRows> {
        let mut rows = Vec::new();
        for country in countries {
            let pointer = self.pointer(country.pointer, RESOURCES)?;
            let body = Resources::read(self, pointer)?;
            let owner = body.field::<u32>(country::OWNER)?;
            let link = links
                .element(owner, 4)
                .ok_or("native resource owner outside country links")?;
            if body.pointer(0)? != self.site(COUNTRY_RESOURCES)?
                || self.field::<u32>(link, 0)? != country.canonical_slot
            {
                return Err("native resources disagree with country");
            }
            let mut pools = [Array::default(); country::POOLS.len()];
            for (array, offset) in pools.iter_mut().zip(country::POOLS) {
                *array = Array::from_header(body.field(offset + pool::VALUES)?, pool::VALUE_STRIDE)
                    .ok_or("invalid native resource pool")?;
                if body.pointer(offset)? != self.site(POOL)?
                    || array.count as usize != definitions.len() + 1
                {
                    return Err("native resource pool disagrees with database");
                }
            }
            for definition in definitions {
                let mut amounts = [0; country::POOLS.len()];
                for (amount, array) in amounts.iter_mut().zip(&pools) {
                    let address = array
                        .element(definition.id, pool::VALUE_STRIDE)
                        .ok_or("missing native resource amount")?;
                    let bytes = match address.checked_sub(pointer) {
                        Some(offset) if offset <= body.0.len() - 12 => body.field(offset)?,
                        _ => self.field(address, 0)?,
                    };
                    *amount = pool::from_record(bytes, definition.token)?;
                }
                let [
                    produced,
                    adjustment,
                    imported,
                    used,
                    special_total,
                    production_demand,
                    to_export,
                    base_export,
                    exported,
                ] = amounts;
                rows.push(CountryResourceRow {
                    country: country.id,
                    resource: definition.id,
                    produced,
                    adjustment,
                    imported,
                    used,
                    special_total,
                    production_demand,
                    to_export,
                    base_export,
                    exported,
                });
            }
        }
        Ok(TableRows::CountryResources(rows))
    }

    pub(super) fn base_resources(&self, states: &[usize]) -> Result<TableRows> {
        let mut rows = Vec::new();
        for (slot, &pointer) in states.iter().enumerate().skip(1) {
            if pointer == 0 {
                continue;
            }
            let state = slot as u32;
            let template = self.pointer(pointer, TEMPLATE)?;
            let body = Block::<{ BASE_RESOURCES + 16 }>::read(self, template)?;
            if body.pointer(0)? != self.site(STATE_TEMPLATE)?
                || body.field::<u32>(cstate_template::ID)? != state
            {
                return Err("native state resource template identity mismatch");
            }
            let entries = Array::from_header(body.field(BASE_RESOURCES)?, entry::STRIDE)
                .ok_or("invalid native state resource list")?;
            let start = rows.len();
            for ordinal in 0..entries.count {
                let address = entries
                    .element(ordinal, entry::STRIDE)
                    .ok_or("missing native state resource")?;
                let amount = Block::<12>::read(self, address)?;
                rows.push(StateBaseResourceRow {
                    state,
                    resource: amount.field(8)?,
                    ordinal,
                    amount: amount.field(entry::AMOUNT)?,
                });
            }
            let state_rows = &mut rows[start..];
            state_rows.sort_unstable_by_key(|row| row.resource);
            if state_rows
                .windows(2)
                .any(|pair| pair[0].resource == pair[1].resource)
            {
                return Err("duplicate resource in native state template");
            }
        }
        Ok(TableRows::StateBaseResources(rows))
    }
}
