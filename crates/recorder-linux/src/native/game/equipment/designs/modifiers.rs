use super::{
    Block, DesignHistory, EQUIPMENT_TYPE, Game, MODULE, Owners, Result, Rva, TOKEN, TableRows,
    entries, read_blocks,
};
use crate::native::game::{
    air::SUBUNIT,
    modifiers::{COUNTRY_MODIFIERS, Modifiers},
};
use engine_native::{
    cequipment_variant::{ORGANISATION_CHANGE_FACTOR, design_cost_modifiers},
    csub_unit_definition, modifier_accumulator,
};
use engine_native_parts::modifier_entry;
use replay_data::rows::DesignCountryModifierRow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

const EQUIPMENT_DATABASE: Rva = Rva(0x454d3a0);
const EQUIPMENT_DATABASE_CLASS: Rva = Rva(0x43a1ff8);
const ARCHETYPES: usize = 0x78;
const IS_ARCHETYPE: usize = 0x5ad;
const PRODUCTION_COST_MAX: usize = 0x5b0;
const ARCHETYPE_COST: usize = 0x5b4;
const MODULES: usize = 0xd8;
const MODULE_COST: usize = 0x2bc;
const SUBUNIT_DATABASE: Rva = Rva(0x454db38);
const SUBUNIT_DATABASE_CLASS: Rva = Rva(0x448ab10);
const REAL_SUBUNIT: usize = 0xc;
const SUBUNIT_GROUP: usize = 0x594;
const SUBUNIT_COST: usize = 0x5e0;

#[derive(Default)]
struct Census {
    keys: HashSet<u32>,
    archetypes: HashMap<u32, (u32, u32)>,
    modules: HashMap<u32, u32>,
}

impl Census {
    fn read(game: &Game) -> Result<Self> {
        let mut census = Self::default();
        let database = game.pointer(game.site(EQUIPMENT_DATABASE)?, 0)?;
        game.check(
            database,
            EQUIPMENT_DATABASE_CLASS,
            "native equipment database mismatch",
        )?;
        let types = game.pointers(database, ARCHETYPES)?;
        if types.is_empty() {
            return Err("native equipment database has no archetypes");
        }
        read_blocks(
            game.pid,
            &types,
            |_, _, body: Block<{ ARCHETYPE_COST + 4 }>| {
                if body.pointer(0)? != game.site(EQUIPMENT_TYPE)? || body.0[IS_ARCHETYPE] != 1 {
                    return Err("native equipment archetype mismatch");
                }
                let key = body.field(ARCHETYPE_COST)?;
                let token = body.field(TOKEN)?;
                let cap = body.field(PRODUCTION_COST_MAX)?;
                if census.archetypes.insert(token, (key, cap)).is_some() {
                    return Err("duplicate native equipment archetype");
                }
                if key != 0 {
                    census.keys.insert(key);
                }
                Ok(())
            },
        )?;
        let modules = game.pointers(database, MODULES)?;
        let modules = modules
            .get(1..)
            .ok_or("native module database has no sentinel")?;
        read_blocks(
            game.pid,
            modules,
            |_, _, body: Block<{ MODULE_COST + 4 }>| {
                let key = body.field(MODULE_COST)?;
                if body.pointer(0)? != game.site(MODULE)?
                    || census.modules.insert(body.field(TOKEN)?, key).is_some()
                {
                    return Err("invalid native module definition in design costs");
                }
                census.keys.insert(key);
                Ok(())
            },
        )?;
        let database = game.pointer(game.site(SUBUNIT_DATABASE)?, 0)?;
        game.check(
            database,
            SUBUNIT_DATABASE_CLASS,
            "native subunit database mismatch",
        )?;
        let units = game.pointers(database, csub_unit_definition::DATABASE_VECTOR)?;
        let units = units
            .get(1..)
            .ok_or("native subunit database has no sentinel")?;
        read_blocks(
            game.pid,
            units,
            |_, _, body: Block<{ SUBUNIT_COST + 4 }>| {
                if body.pointer(0)? != game.site(SUBUNIT)? || body.0[REAL_SUBUNIT] != 1 {
                    return Err("invalid native subunit definition in design costs");
                }
                if body.field::<u32>(SUBUNIT_GROUP)? != 0 {
                    census.keys.insert(body.field(SUBUNIT_COST)?);
                }
                Ok(())
            },
        )?;
        Ok(census)
    }
}

fn accumulator(game: &Game, owner: usize) -> Result<Vec<[u8; modifier_entry::STRIDE]>> {
    let array = game.array(owner, COUNTRY_MODIFIERS, modifier_entry::STRIDE)?;
    let values = entries::<{ modifier_entry::STRIDE }, _>(game, array, |entry| Ok(entry.0))?;
    modifier_accumulator::validate_snapshot(values.as_flattened())?;
    Ok(values)
}

impl DesignHistory {
    fn demands(&self, census: &Census) -> Result<BTreeMap<u32, BTreeSet<u32>>> {
        let mut demands = BTreeMap::<u32, BTreeSet<u32>>::new();
        for design in self.designs() {
            let definition = design.definition;
            let keys = demands.entry(definition.creator_link).or_default();
            let currency = self
                .first_currency
                .get(&definition.id)
                .copied()
                .unwrap_or_default();
            let costs = design_cost_modifiers(currency, definition.classifier_flags);
            keys.extend(costs.into_iter().flatten());
            let &(key, cap) = census
                .archetypes
                .get(&definition.archetype_token)
                .ok_or("native design archetype missing from cost database")?;
            keys.insert(key);
            if cap != 0 {
                keys.insert(cap);
            }
            for module in design.modules {
                keys.insert(
                    *census
                        .modules
                        .get(&module.definition_token)
                        .ok_or("native design module missing from cost database")?,
                );
            }
        }
        for &owner in self.team_owners.values() {
            demands
                .entry(owner)
                .or_default()
                .insert(ORGANISATION_CHANGE_FACTOR);
        }
        Ok(demands)
    }

    pub(super) fn modifiers(
        &self,
        game: &Game,
        owners: &Owners,
        sources: &[(u32, usize)],
    ) -> Result<TableRows> {
        let census = Census::read(game)?;
        let mut demands = self.demands(&census)?;
        let height = DesignCountryModifierRow::BRIGADE_HEIGHT;
        for &(country, _) in sources {
            demands.entry(country).or_default().insert(height);
        }
        let definitions = Modifiers::read(game)?;
        let mut operands = HashMap::new();
        let mut rows = Vec::new();
        for (country, mut keys) in demands {
            let owner = owners.resolve(game, country);
            let values = owner.and_then(|pointer| accumulator(game, pointer));
            let covered = keys.contains(&height);
            if covered {
                match &values {
                    Ok(values) => {
                        for entry in values {
                            let key = Block(*entry).field(modifier_entry::KEY)?;
                            if census.keys.contains(&key) {
                                keys.insert(key);
                            }
                        }
                    }
                    Err(_) => keys.extend(&census.keys),
                }
            }
            for modifier in keys {
                let value = values
                    .as_ref()
                    .map_err(|&reason| reason)
                    .and_then(|values| {
                        let raw =
                            modifier_accumulator::lookup_snapshot(values.as_flattened(), modifier)?;
                        if !raw.present {
                            return Ok(0);
                        }
                        let operand = *operands
                            .entry(modifier)
                            .or_insert_with(|| definitions.registered_operands(game, modifier));
                        Ok(operand?.effective(raw.raw))
                    });
                if covered
                    && modifier != height
                    && census.keys.contains(&modifier)
                    && value == Ok(0)
                {
                    continue;
                }
                rows.push(DesignCountryModifierRow {
                    country,
                    modifier,
                    value: value.ok(),
                    failure: if value.is_ok() {
                        0
                    } else if owner.is_err() {
                        1
                    } else {
                        2
                    },
                });
            }
        }
        Ok(TableRows::DesignCountryModifiers(rows))
    }
}
