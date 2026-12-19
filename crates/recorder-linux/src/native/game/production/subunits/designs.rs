use super::{
    Array, Block, COMBAT_WIDTH, DESIGN_COST, EQUIPMENT_TYPE, GRANTS, Game, LocalSubunitRequirement, REAL, Result, Rva,
    STATS, TableId, TableRows, Unit, Units, cequipment_type, cequipment_variant, definition, entries, vectors,
};
use replay_data::{
    cadence,
    rows::{
        ArchetypeWeight, Recorded, SubunitAdjuster, SubunitAdjusters, SubunitDesign, SubunitDesignRow, SubunitListing,
        SubunitModuleNeed,
    },
};
use std::collections::HashMap;

const ADJUSTER: Rva = Rva(0x43eb808);
const TRANSPORT: usize = 0x40;
const EQUIPMENT_FUEL_FACTOR: usize = 0x48;
const CATEGORIES: usize = 0x4f8;
const ESSENTIALS: usize = 0x510;
const MODULE_NEEDS: usize = 0x528;
const GROUP: usize = 0x594;
const TYPES: usize = 0x598;
const AFFECTS_SPEED: usize = 0x5ae;
const UNLOCKED: usize = 0x5af;

pub(super) struct Designs {
    status: Result<()>,
    rows: Vec<SubunitDesignRow>,
    equipment: HashMap<usize, (u32, i64)>,
    categories: HashMap<usize, u32>,
}

impl Designs {
    pub(super) fn new(hour: i32, full: bool) -> Self {
        let status = if !cadence::should_walk(TableId::SubunitDesigns, hour, full) {
            Err(cadence::SKIPPED_REASON)
        } else if engine_sites::stat_count() != cequipment_variant::MAX_STAT_COUNT {
            Err("native subunit design stat layout unavailable")
        } else {
            Ok(())
        };
        Self {
            status,
            rows: Vec::new(),
            equipment: HashMap::new(),
            categories: HashMap::new(),
        }
    }

    pub(super) fn capture(&mut self, game: &Game, scope: u32, units: &Units) {
        // A bad design field must not discard a valid hourly local requirement comparison.
        if self.status.is_ok() {
            self.status = self.read(game, scope, units);
        }
    }

    pub(super) fn publish(mut self) -> Result<TableRows> {
        self.status?;
        self.rows.sort_unstable_by_key(|row| (row.scope, row.token));
        if self
            .rows
            .windows(2)
            .any(|p| (p[0].scope, p[0].token) == (p[1].scope, p[1].token))
        {
            return Err("duplicate native subunit design");
        }
        Ok(TableRows::SubunitDesigns(self.rows))
    }

    fn equipment(&mut self, game: &Game, pointer: usize) -> Result<(u32, i64)> {
        if let Some(&known) = self.equipment.get(&pointer) {
            return Ok(known);
        }
        let body = Block::<{ cequipment_type::FILL_WEIGHT + 8 }>::read(game, pointer)?;
        let token = body.field(cequipment_type::TOKEN)?;
        if body.pointer(0)? != game.site(EQUIPMENT_TYPE)? || body.0[REAL] != 1 || token == 0 {
            return Err("native subunit design equipment type mismatch");
        }
        let entry = (token, body.field(cequipment_type::FILL_WEIGHT)?);
        self.equipment.insert(pointer, entry);
        Ok(entry)
    }

    fn read(&mut self, game: &Game, scope: u32, units: &Units) -> Result<()> {
        let essential_lists = vectors::<8>(game, &units.bodies, ESSENTIALS)?;
        let category_lists = vectors::<8>(game, &units.bodies, CATEGORIES)?;
        for (index, body) in units.bodies.iter().enumerate() {
            let mut fill_weights = Vec::new();
            let mut archetype = |pointer| -> Result<u32> {
                let (archetype_token, weight_raw) = self.equipment(game, pointer)?;
                fill_weights.push(ArchetypeWeight {
                    archetype_token,
                    weight_raw,
                });
                Ok(archetype_token)
            };
            let mut requirements = Vec::new();
            for &raw in &units.requirements[index] {
                let entry = Block(raw);
                requirements.push(LocalSubunitRequirement {
                    archetype_token: archetype(entry.pointer(0)?)?,
                    amount_raw: entry.field(8)?,
                });
            }
            let mut essentials = Vec::new();
            for &raw in &essential_lists[index] {
                essentials.push(archetype(Block(raw).pointer(0)?)?);
            }
            let mut categories = Vec::new();
            for &raw in &category_lists[index] {
                let pointer = Block(raw).pointer(0)?;
                let token = match self.categories.entry(pointer) {
                    std::collections::hash_map::Entry::Occupied(entry) => *entry.get(),
                    std::collections::hash_map::Entry::Vacant(entry) => *entry.insert(game.bonus_category(pointer)?),
                };
                categories.push(token);
            }
            let transport = match body.pointer(TRANSPORT)? {
                0 => 0,
                equipment => self.equipment(game, equipment)?.0,
            };
            let stats = (0..engine_sites::stat_count())
                .map(|selector| body.field(STATS + engine_sites::native_stat_index(selector) * 8))
                .collect::<Result<Vec<_>>>()?;
            let design = SubunitDesign {
                stats,
                transport,
                fuel_factor: body.field(EQUIPMENT_FUEL_FACTOR)?,
                combat_width: body.field(COMBAT_WIDTH)?,
                group: body.field(GROUP)?,
                types: body.field(TYPES)?,
                affects_speed: body.0[AFFECTS_SPEED],
                requirements,
                essentials,
                categories,
                battalion_mults: game.subunit_grants(body.field(GRANTS)?)?,
                fill_weights,
            };
            self.rows.push(SubunitDesignRow {
                scope,
                token: body.field(definition::TOKEN)?,
                design,
                listing: Recorded::Value(SubunitListing {
                    // The global database starts with the null unit. Country rosters start at zero.
                    ordinal: index as u32 + u32::from(scope == SubunitDesignRow::GLOBAL),
                    unlocked: body.0[UNLOCKED] != 0,
                    module_needs: module_needs(game, body)?,
                }),
                cost_modifier: Recorded::Value(body.field(DESIGN_COST)?),
                adjusters: adjusters(game, body).map_or(Recorded::NotRecorded, Recorded::Value),
            });
        }
        Ok(())
    }
}

fn module_needs(game: &Game, body: &Unit) -> Result<Vec<SubunitModuleNeed>> {
    use definition::{MODULE_NEED_GROUP_STRIDE as GROUP_STRIDE, MODULE_NEED_STRIDE as STRIDE};
    let groups =
        Array::from_header(body.field(MODULE_NEEDS)?, GROUP_STRIDE).ok_or("invalid native subunit module groups")?;
    let mut needs = Vec::new();
    for group in 0..groups.count {
        let pointer = groups
            .element(group, GROUP_STRIDE)
            .ok_or("native module group out of range")?;
        let list = game.array(pointer, 0, STRIDE)?;
        needs.extend(entries::<STRIDE, _>(game, list, |entry| {
            let token = entry.field(0)?;
            if token == 0 {
                return Err("native subunit module need missing token");
            }
            Ok(SubunitModuleNeed {
                group,
                token,
                amount: entry.field(4)?,
            })
        })?);
    }
    Ok(needs)
}

fn adjusters(game: &Game, body: &Unit) -> Result<SubunitAdjusters> {
    use definition::{DESIGNER_ADJUSTERS, MOVEMENT_TERRAIN_ADJUSTERS, UNIT_ADJUSTER_STRIDE as STRIDE};
    let expected = game.site(ADJUSTER)?;
    let decode = |entry: Block<STRIDE>| {
        if entry.pointer(0)? != expected {
            return Err("native subunit adjuster type mismatch");
        }
        Ok(SubunitAdjuster {
            attack: entry.field(definition::UNIT_ADJUSTER_ATTACK)?,
            defence: entry.field(definition::UNIT_ADJUSTER_DEFENCE)?,
            movement: entry.field(definition::UNIT_ADJUSTER_MOVEMENT)?,
        })
    };
    let fixed = DESIGNER_ADJUSTERS
        .into_iter()
        .map(|offset| decode(Block(body.field(offset)?)))
        .collect::<Result<_>>()?;
    let list = Array::from_header(body.field(MOVEMENT_TERRAIN_ADJUSTERS)?, STRIDE)
        .ok_or("invalid native subunit terrain adjusters")?;
    let terrain = entries(game, list, decode)?;
    Ok(SubunitAdjusters { fixed, terrain })
}
