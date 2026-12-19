use super::{Array, Block, Game, Recorded, Result, Rva, TableRows, cship};
use crate::native::game::air::SUBUNIT;
use crate::native::game::equipment::{self, EQUIPMENT_POOL, EQUIPMENT_TYPE, EQUIPMENT_VARIANT};
use engine_native::{cequipment_type, cequipment_variant as variant, equipment_entry};
use engine_sites::after_strength;
use replay_data::rows::{HullVariantInputs, Retired, ShipModelRow};
use std::collections::HashMap;

const MODULE: Rva = Rva(0x43a48b8);
const EQUIPMENT_DATABASE: Rva = Rva(0x454d3a0);
const EQUIPMENT_DATABASE_TYPE: Rva = Rva(0x43a1ff8);
const EQUIPMENT_DEFINITIONS: usize = 0x60;
const NULL_DEFINITION: Rva = Rva(0x454f148);
const NULL_DEFINITION_TYPE: Rva = Rva(0x43a20c0);
const NULL_TOKEN: u32 = 0x165;
const DEFINITION_ACTIVE: usize = 0xc;
const EQUIPMENT_TOKEN: usize = 0x14;
const HULL_SPRITE: usize = 0x110;
const DOMINANCE_WEIGHT: usize = 0x450;
const HEAVY_ATTACK: usize = 0x1d8;
const SPEED: usize = 0x208;
const RANGE: usize = 0x210;
const CARRIER_SIZE: usize = 0x348;
const UPGRADE_LEVEL_SUM: usize = 0x41c;
const MODULE_PRIORITY_SUM: usize = 0x420;
const MODULE_AIR_CAPACITY: usize = 0x2c8;
const FALLBACK_SPRITE: usize = 0xe0;
pub(super) const SUBUNIT_INDEX: usize = 0x5fc;
pub(super) const FORMATION_FLAGS: usize = 0x618;
const AIR_CAPACITY: usize = 0x7e1;
const MODEL_NUMBER: usize = 0x7f0;
pub(super) const CRITICALS: usize = 0x8f8;
pub(super) type Ship = Block<{ CRITICALS + 16 }>;
type Variant = Block<0x4c0>;

fn carrier_kind(body: &Ship, special: impl FnOnce() -> Result<bool>) -> Result<u32> {
    if body.field::<u64>(FORMATION_FLAGS)? & 0x80 != 0 {
        return Ok(3);
    }
    let capacity = if body.field::<u8>(AIR_CAPACITY + 1)? != 0 {
        body.field::<u8>(AIR_CAPACITY)? != 0
    } else {
        special()?
    };
    Ok(1 + u32::from(capacity))
}

struct Hull {
    id: u64,
    flags: u64,
    sprite: Vec<u8>,
    variant: HullVariantInputs,
    power: Option<[i64; 5]>,
    special: Option<bool>,
}

#[derive(Default)]
pub(super) struct Models {
    rows: Vec<Result<ShipModelRow>>,
    hulls: HashMap<usize, Hull>,
    counters: super::details::Counters,
}

impl Models {
    pub(super) fn add(
        &mut self,
        game: &Game,
        ship: u64,
        pointer: usize,
        body: &Ship,
        ordinal: u32,
    ) {
        let row = self.model(game, ship, pointer, body, ordinal);
        self.rows.push(row);
    }

    pub(super) fn finish(self) -> Result<TableRows> {
        let mut rows = self.rows.into_iter().collect::<Result<Vec<_>>>()?;
        rows.sort_unstable_by_key(|row| row.ship);
        Ok(TableRows::ShipModels(rows))
    }

    fn model(
        &mut self,
        game: &Game,
        ship: u64,
        pointer: usize,
        body: &Ship,
        ordinal: u32,
    ) -> Result<ShipModelRow> {
        if body.pointer(cship::EQUIPMENT_POOL)? != game.site(EQUIPMENT_POOL)? {
            return Err("native ship equipment pool type mismatch");
        }
        let array = Array::from_header(
            body.field(cship::EQUIPMENT_POOL + variant::pool::ITEMS)?,
            equipment_entry::STRIDE,
        )
        .ok_or("invalid native ship equipment entries")?;
        let items = equipment::entries::<{ equipment_entry::STRIDE }, _>(game, array, |entry| {
            Ok((
                entry.pointer(equipment_entry::VARIANT)?,
                entry.field::<i64>(equipment_entry::AMOUNT)?,
            ))
        })?;
        let mut selected = None;
        let mut special = Some(false);
        let mut flags = 0;
        for (design, amount) in items {
            if selected.is_none_or(|(_, largest)| amount > largest) {
                selected = Some((design, amount));
            }
            let hull = match self.hulls.entry(design) {
                std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::hash_map::Entry::Vacant(entry) => {
                    entry.insert(game.ship_hull(design)?)
                }
            };
            if amount > 0 {
                flags |= hull.flags;
            }
            special = special.zip(hull.special).map(|(a, b)| a || b);
        }
        let hull = selected.and_then(|(design, _)| self.hulls.get(&design));
        let formation_flags = body.field::<u64>(FORMATION_FLAGS)?;
        let air_capacity_kind = carrier_kind(body, || {
            special.ok_or("native carrier module capacity unavailable")
        })
        .ok();
        let criticals = Array::from_header(body.field(CRITICALS)?, 16);
        let subunit_index = if body.pointer(cship::SUBUNIT_DEFINITION)? == game.site(SUBUNIT)? {
            Some(body.field(SUBUNIT_INDEX)?)
        } else {
            None
        };
        Ok(ShipModelRow {
            ship,
            variant: hull.map_or(0, |h| h.id),
            hull_sprite: hull.map(|h| h.sprite.clone()).unwrap_or_default(),
            fallback_sprite: body.text(game, pointer, FALLBACK_SPRITE)?,
            model_number: body.field(MODEL_NUMBER)?,
            formation_flags,
            subunit_index: Recorded::Value(subunit_index),
            strike: Recorded::Value(Retired),
            hull_variant: Recorded::Value(hull.map(|h| h.variant)),
            has_criticals: Recorded::Value(criticals.map(|list| u32::from(list.count != 0))),
            air_capacity_kind: Recorded::Value(air_capacity_kind),
            naval_power: Recorded::Value(hull.and_then(|h| h.power)),
            counter: self.counters.read(game, pointer, body, ordinal, flags).ok(),
        })
    }
}

impl Game {
    pub(in crate::native::game) fn carrier_capacity_kind(&self, ship: usize) -> Result<u32> {
        let body = Ship::read(self, ship)?;
        if body.pointer(0)? != self.site(super::SHIP)? {
            return Err("native carrier ship type mismatch");
        }
        carrier_kind(&body, || {
            let pool = ship + cship::EQUIPMENT_POOL;
            self.check(
                pool,
                EQUIPMENT_POOL,
                "native carrier equipment pool type mismatch",
            )?;
            let list = self.array(pool, variant::pool::ITEMS, equipment_entry::STRIDE)?;
            for index in 0..list.count {
                let address = list
                    .element(index, equipment_entry::STRIDE)
                    .ok_or("native carrier equipment slot invalid")?;
                let pointer = self.pointer(address, equipment_entry::VARIANT)?;
                self.variant(pointer)?;
                if self.hull_air_capacity(&Variant::read(self, pointer)?)? {
                    return Ok(true);
                }
            }
            Ok(false)
        })
    }

    fn ship_hull(&self, pointer: usize) -> Result<Hull> {
        let design = Variant::read(self, pointer)?;
        let id = engine_native::equipment_variant_identity::identity_header(
            self.site(EQUIPMENT_VARIANT)?,
            design.field(0)?,
        )?;
        let definition = design.pointer(after_strength(variant::DEFINITION))?;
        let header = Block::<13>::read(self, definition)?;
        let token = header.field::<u32>(cequipment_type::TOKEN)?;
        if token != design.field::<u32>(EQUIPMENT_TOKEN)? {
            return Err("native ship hull token mismatch");
        }
        let definition_index = if header.pointer(0)? == self.site(EQUIPMENT_TYPE)? {
            self.hull_definition_index(definition).ok()
        } else if header.pointer(0)? == self.site(NULL_DEFINITION_TYPE)?
            && id >> 32 != 0
            && token == NULL_TOKEN
            && header.0[DEFINITION_ACTIVE] == 0
            && self.pointer(self.site(NULL_DEFINITION)?, 0)? == definition
        {
            self.field(definition, cequipment_type::ARCHETYPE_ID)
                .ok()
                .filter(|&index| index == -1)
        } else {
            return Err("native ship hull definition mismatch");
        };
        Ok(Hull {
            id,
            flags: design.field(after_strength(variant::CLASSIFIER_FLAGS))?,
            sprite: self.text(definition + HULL_SPRITE)?,
            variant: HullVariantInputs {
                definition_index,
                module_count: design.field(variant::MODULES_COUNT).ok(),
                upgrade_level_sum: design.field(UPGRADE_LEVEL_SUM).ok(),
                module_priority_sum: design.field(MODULE_PRIORITY_SUM).ok(),
                version: design.field(after_strength(variant::VERSION)).ok(),
                organisation_marker: design
                    .field(after_strength(variant::ORGANISATION_TRAIT_COUNT))
                    .ok(),
            },
            power: self.hull_power(definition, &design).ok(),
            special: self.hull_air_capacity(&design).ok(),
        })
    }

    fn hull_definition_index(&self, definition: usize) -> Result<i32> {
        let index = self.field::<i32>(definition, cequipment_type::ARCHETYPE_ID)?;
        let database = self.pointer(self.site(EQUIPMENT_DATABASE)?, 0)?;
        self.check(
            database,
            EQUIPMENT_DATABASE_TYPE,
            "native equipment database mismatch",
        )?;
        let definitions = self.array(database, EQUIPMENT_DEFINITIONS, 8)?;
        let slot = definitions
            .element(index as u32, 8)
            .ok_or("native hull definition index out of range")?;
        if index <= 0 || self.pointer(slot, 0)? != definition {
            return Err("native hull definition index mismatch");
        }
        Ok(index)
    }

    fn hull_power(&self, definition: usize, design: &Variant) -> Result<[i64; 5]> {
        let (_, is_ship) = self.production_categories(definition, cequipment_type::SHIP_MASK)?;
        if !is_ship {
            return Ok([0; 5]);
        }
        let weight = self.field(definition, DOMINANCE_WEIGHT)?;
        if weight == 0 {
            return Ok([0; 5]);
        }
        let flags = design.field::<u64>(after_strength(variant::CLASSIFIER_FLAGS))?;
        Ok([
            weight,
            design.field(RANGE)?,
            design.field(SPEED)?,
            design.field(CARRIER_SIZE + usize::from(flags & 0x80 != 0) * 8)?,
            design.field(HEAVY_ATTACK)?,
        ])
    }

    fn hull_air_capacity(&self, design: &Variant) -> Result<bool> {
        let modules = Array::from_header(design.field(variant::MODULES + 8)?, 16)
            .ok_or("invalid native carrier modules")?;
        for index in 0..modules.count {
            let entry = modules
                .element(index, 16)
                .ok_or("invalid native carrier module slot")?;
            let module = self.pointer(entry, 8)?;
            self.check(module, MODULE, "native carrier module type mismatch")?;
            if self.field::<u8>(module, MODULE_AIR_CAPACITY)? != 0 {
                return Ok(true);
            }
        }
        Ok(false)
    }
}
