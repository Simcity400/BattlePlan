use super::{Army, Array, Block, DivisionMovementRow, DivisionPanelStatsRow, Game, Recorded, Result, carmy, cunit};
use crate::native::game::{air::SUBUNIT, cores::words};
use engine_executable::native_values::equipment_variant::MAX_STRENGTH_FACTOR_NATIVE;
use engine_native_parts::{creference_registry, csub_unit_definition as definition};
use replay_data::rows::{PacketHour, UnitCombatReferences};

const STATS: usize = 0x98;
const SUPPRESSION: usize = STATS + definition::SUPPRESSION_CACHE_FIELD.0 as usize * 8;
type Stats = Block<{ STATS + engine_executable::native_values::equipment_variant::MAX_STAT_COUNT * 8 }>;

fn panel(division: u64, body: &Stats) -> Result<DivisionPanelStatsRow> {
    let mut row = DivisionPanelStatsRow {
        division,
        suppression: Recorded::Value(Some(body.field(SUPPRESSION)?)),
        ..Default::default()
    };
    for (index, value) in row.panel_stats.iter_mut().enumerate() {
        // The panel omits the separate air defence operand used by attack details.
        let selector = definition::PANEL_CACHE_FIELDS[index + usize::from(index >= 11)].0 as usize;
        let native = selector + usize::from(selector >= MAX_STRENGTH_FACTOR_NATIVE);
        *value = Some(body.field(STATS + native * 8)?);
    }
    Ok(row)
}

impl Game {
    pub(super) fn panel_stats(&self, division: u64, body: &Army) -> Result<DivisionPanelStatsRow> {
        let stats = Stats::read(self, body.pointer(cunit::STAT_BLOCK)?)?;
        if stats.pointer(0)? != self.site(SUBUNIT)? {
            return Err("native division stat block type mismatch");
        }
        panel(division, &stats)
    }

    pub(super) fn division_movement(
        &self,
        division: u64,
        body: &Army,
        provinces: Array,
        links: Array,
    ) -> Result<DivisionMovementRow> {
        let route = |offset| {
            let array = Array::from_header(body.field(offset)?, 4).ok_or("invalid native division route")?;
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
        let strategic_action = if !path.is_empty() && target == 0 && retreat == 0 && strategic_redeployment != 0 {
            Recorded::NotRecorded
        } else {
            Recorded::Value(carmy::StrategicAction::Unreached)
        };
        let combats = Array::from_header(body.field(cunit::COMBAT_REFERENCE_DATA)?, 8)
            .ok_or("invalid native division combat list")?;
        let mut entries = Vec::new();
        let mut role = 0;
        let mut location = 0;
        for pointer in self.read_slots(combats)? {
            let (entry, side, province) =
                self.division_battle(pointer, body.field(cunit::LOGICAL_OWNER)?, links, provinces)?;
            if creference_registry::resolve_linux(self, &self.image, entry.combat)?
                != Some(pointer + engine_native::cland_combat::BODY)
            {
                return Err("native unit combat registry identity mismatch");
            }
            if entries.is_empty() {
                role = side;
                location = province;
            }
            entries.push(entry);
        }
        Ok(DivisionMovementRow {
            division,
            source: province(carmy::MOVEMENT_SOURCE)?,
            target,
            numerator: body.field(carmy::MOVEMENT_NUMERATOR)?,
            retreat,
            strategic_redeployment,
            strategic_action,
            naval_transfer: u8::from(body.pointer(carmy::NAVAL_TRANSFER_MEMBERSHIP)? != 0),
            combat_count: combats.count,
            combat_role: role,
            combat_province: location,
            combat_references: Recorded::Value(Some(UnitCombatReferences {
                sample_hour: PacketHour::Host,
                entries,
            })),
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

#[test]
fn recorder_oracle_native_division_panel_separates_strength_factor_speed_and_suppression() {
    let mut body = Block([0; size_of::<Stats>()]);
    for (offset, value) in [
        (0x278, 54_i64),
        (0x280, 89),
        (0x288, 13),
        (0x290, 77),
        (0xf8, 41),
        (0xa0, 25),
    ] {
        body.0[offset..][..8].copy_from_slice(&value.to_le_bytes());
    }
    let row = panel(17, &body).unwrap();
    assert_eq!(row.panel_stats[..2], [Some(89), Some(54)]);
    assert_eq!(row.panel_stats[11], Some(25));
    assert_eq!(row.panel_stats[21], Some(77));
    assert_eq!(row.suppression, Recorded::Value(Some(41)));
}
