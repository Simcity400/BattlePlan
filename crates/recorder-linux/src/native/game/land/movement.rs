pub(super) mod strategic;

use super::{
    Army, Array, Block, DivisionMovementRow, DivisionPanelStatsRow, Game, Recorded, Result, carmy,
    cunit,
};
use crate::native::game::{CURRENT_GAME, air::SUBUNIT, cores::words, equipment::entries};
use engine_native::csub_unit_definition as definition;
use engine_sites::Rva;
use replay_data::rows::{
    DivisionAttackStats, DivisionMovementStats, PacketHour, UnitCombatReferences,
};

const STATS: usize = 0x98;
const SUPPRESSION: usize = STATS + definition::SUPPRESSION_CACHE_FIELD.0 as usize * 8;
pub(super) const ADJUSTER: Rva = Rva(0x43eb808);
pub(super) const EXFILTRATE: usize = 0x5b0;
pub(super) type Stats = Block<{ EXFILTRATE + 1 }>;

pub(in crate::native::game) fn subunit_stat(index: usize) -> usize {
    STATS + engine_sites::native_stat_index(index) * size_of::<i64>()
}

#[derive(Default)]
pub(super) struct Motion {
    pub role: u8,
    pub location: u32,
    pub attacking: bool,
    pub references: UnitCombatReferences,
}

pub(super) fn panel(division: u64, body: &Stats) -> Result<DivisionPanelStatsRow> {
    let mut row = DivisionPanelStatsRow {
        division,
        suppression: Recorded::Value(Some(body.field(SUPPRESSION)?)),
        ..Default::default()
    };
    for (index, value) in row.panel_stats.iter_mut().enumerate() {
        let selector = definition::PANEL_CACHE_FIELDS[index + usize::from(index >= 11)].0 as usize;
        *value = Some(body.field(subunit_stat(selector))?);
    }
    Ok(row)
}

impl Game {
    pub(super) fn unit_combat_motion(
        &self,
        list: Array,
        owner: u32,
        links: Array,
        provinces: Array,
    ) -> Result<Motion> {
        let mut motion = Motion::default();
        motion.references.sample_hour = PacketHour::Host;
        for pointer in self.read_slots(list)? {
            let (entry, side, province) = self.unit_battle(pointer, owner, links, provinces)?;
            if motion.references.entries.is_empty() {
                motion.role = side;
                motion.location = province;
            }
            motion.attacking |= side == 1;
            motion.references.entries.push(entry);
        }
        Ok(motion)
    }

    pub(super) fn division_stats(&self, body: &Army) -> Result<Stats> {
        let stats = Stats::read(self, body.pointer(cunit::STAT_BLOCK)?)?;
        if stats.pointer(0)? != self.site(SUBUNIT)? {
            return Err("native division stat block type mismatch");
        }
        Ok(stats)
    }

    pub(super) fn division_adjusters(
        &self,
        stats: &Stats,
    ) -> Result<(DivisionAttackStats, DivisionMovementStats)> {
        use definition::{
            ADJUSTER_FORT, ADJUSTER_RIVER, ADJUSTER_SNOW, UNIT_ADJUSTER_ATTACK as ATTACK,
            UNIT_ADJUSTER_DEFENCE as DEFENCE, UNIT_ADJUSTER_MOVEMENT as MOVEMENT,
            UNIT_ADJUSTER_STRIDE as STRIDE,
        };
        let expected = self.site(ADJUSTER)?;
        for offset in definition::DESIGNER_ADJUSTERS {
            if stats.pointer(offset)? != expected {
                return Err("native division combat adjuster type mismatch");
            }
        }
        let list = Array::from_header(stats.field(definition::MOVEMENT_TERRAIN_ADJUSTERS)?, STRIDE)
            .ok_or("invalid native division terrain adjusters")?;
        let terrain = entries::<STRIDE, _>(self, list, |entry| {
            if entry.pointer(0)? != expected {
                return Err("native division terrain adjuster type mismatch");
            }
            Ok((entry.field::<i64>(ATTACK)?, entry.field::<i64>(MOVEMENT)?))
        })?;
        let (attack, movement) = terrain.into_iter().unzip();
        Ok((
            DivisionAttackStats {
                terrain: attack,
                river: [
                    stats.field(ADJUSTER_RIVER + ATTACK)?,
                    stats.field(ADJUSTER_RIVER + DEFENCE)?,
                ],
                fort: [
                    stats.field(ADJUSTER_FORT + ATTACK)?,
                    stats.field(ADJUSTER_FORT + DEFENCE)?,
                ],
                snow: stats.field(definition::ATTACK_SNOW)?,
                night: stats.field(definition::ATTACK_NIGHT)?,
            },
            DivisionMovementStats {
                terrain: movement,
                scalars: Some([
                    stats.field(ADJUSTER_FORT + MOVEMENT)?,
                    stats.field(ADJUSTER_RIVER + MOVEMENT)?,
                    stats.field(ADJUSTER_SNOW + MOVEMENT)?,
                ]),
                fuel_rate: stats.field(STATS + 0x10 * 8)?,
                air_defense: stats.field(STATS + 0x30 * 8)?,
            },
        ))
    }

    pub(super) fn division_movement(
        &self,
        division: u64,
        body: &Army,
        provinces: Array,
        links: Array,
    ) -> Result<DivisionMovementRow> {
        let route = |offset| {
            let array = Array::from_header(body.field(offset)?, 4)
                .ok_or("invalid native division route")?;
            words(self, array)
        };
        let path = route(cunit::ORDINARY_ROUTE_DATA)?;
        if path.first() == Some(&0) {
            return Err("native division route has no next province");
        }
        let alternate_path = route(cunit::ALTERNATE_ROUTE_DATA)?;
        let province = |offset| match body.pointer(offset)? {
            0 => Ok(0),
            pointer => self.province_id(pointer, provinces),
        };
        let target = province(carmy::MOVEMENT_TARGET)?;
        let retreat = body.field(carmy::RETREAT)?;
        let strategic_redeployment = body.field(carmy::STRATEGIC_REDEPLOYMENT)?;
        let strategic_action =
            if !path.is_empty() && target == 0 && retreat == 0 && strategic_redeployment != 0 {
                let state = self.pointer(self.site(CURRENT_GAME)?, 0)?;
                match self.strategic_redeployment(state, links, body) {
                    Ok(inputs) => carmy::StrategicAction::Available(inputs),
                    Err(reason) => carmy::StrategicAction::Withheld(reason),
                }
            } else {
                carmy::StrategicAction::Unreached
            };
        let combats = Array::from_header(body.field(cunit::COMBAT_REFERENCE_DATA)?, 8)
            .ok_or("invalid native division combat list")?;
        let motion =
            self.unit_combat_motion(combats, body.field(cunit::LOGICAL_OWNER)?, links, provinces)?;
        Ok(DivisionMovementRow {
            division,
            source: province(carmy::MOVEMENT_SOURCE)?,
            target,
            numerator: body.field(carmy::MOVEMENT_NUMERATOR)?,
            retreat,
            strategic_redeployment,
            strategic_action: Recorded::Value(strategic_action),
            naval_transfer: u8::from(body.pointer(carmy::NAVAL_TRANSFER_MEMBERSHIP)? != 0),
            combat_count: combats.count,
            combat_role: motion.role,
            combat_province: motion.location,
            combat_references: Recorded::Value(Some(motion.references)),
            path_total: path.len() as u32,
            path,
            alternate_total: alternate_path.len() as u32,
            alternate_path,
            map_entity: u8::from(body.pointer(cunit::MAP_ENTITY)? != 0),
            withdrawal: Recorded::Value(Some(body.field(cunit::WITHDRAWAL)?)),
            movement_priority: Recorded::Value(Some(body.field(cunit::MOVEMENT_PRIORITY)?)),
            fuel: Recorded::Value(Some(body.field(carmy::FUEL_CANDIDATE)?)),
            queued_actions: Recorded::Value(Some(body.field(cunit::QUEUED_ACTION_COUNT)?)),
            order_transport: Recorded::Value(None),
            transport_speed: Recorded::Value(None),
            own_base_speed: None,
        })
    }
}
