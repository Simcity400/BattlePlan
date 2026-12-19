use super::super::{
    BUILDING, buildings::OWNER, cores::words, equipment::visit_entries, read_blocks,
};
use super::{Array, Block, Game, Result, TableRows};
use engine_native::cbuilding;
use engine_railways::{cprovince_railway_info as info, crailway_manager, rail_neighbor};
use engine_sites::Rva;
use replay_data::rows::{
    RailCooldownRow, RailEdgeRow, RailwayBuildingHealth, RailwayBuildingState,
    RailwaySelectionInputs, Recorded,
};

pub(in crate::native::game) const MANAGER: Rva = Rva(0x43ba338);
pub(in crate::native::game) const RAIL_INFO: Rva = Rva(0x43ba2d8);
pub(in crate::native::game) const RAIL_MANAGER: usize = 0x3d8;
pub(in crate::native::game) const DEFINITION: usize = 0xd8;
pub(in crate::native::game) const PROVINCE_BUILDINGS: usize = 0x1b0;

impl Game {
    pub(in super::super) fn railways<const N: usize>(
        &self,
        state: usize,
        hour: i32,
        provinces: &[usize],
        bodies: &[(u32, usize, Block<N>)],
        neighbours: &[u32],
    ) -> Result<[TableRows; 2]> {
        let manager = self.pointer(state, RAIL_MANAGER)?;
        self.check(manager, MANAGER, "native railway manager type mismatch")?;
        let rail = self.slots(manager, crailway_manager::PROVINCE_INFO_TABLE)?;
        if rail.len() != provinces.len() || rail.len() < 2 || rail[0] != 0 {
            return Err("native railway roster disagrees with provinces");
        }
        let expected = self.site(RAIL_INFO)?;
        let mut cooldowns = Vec::new();
        let mut buildings = Vec::new();
        let mut edges = Vec::new();
        let mut bodies = bodies.iter().peekable();
        read_blocks::<{ info::SIZE }>(self.pid, &rail, |slot, _, node| {
            let province = slot as u32;
            while bodies.peek().is_some_and(|body| body.0 < province) {
                bodies.next();
            }
            let &(id, pointer, ref body) =
                bodies.next().ok_or("missing province for native railway")?;
            let definition = body.pointer(DEFINITION)?;
            let status = pointer + PROVINCE_BUILDINGS;
            if id != province
                || node.pointer(0)? != expected
                || node.pointer(info::PROVINCE_RECORD)? != definition
                || node.pointer(info::BUILDING_STATUS)? != status
            {
                return Err("native railway province backlink mismatch");
            }
            let cooldown_ticks = node.field::<i32>(info::COOLDOWN_TICKS)?;
            let pairs =
                Array::from_header(node.field(info::NEIGHBOR_PAIRS)?, rail_neighbor::STRIDE)
                    .ok_or("invalid native railway neighbors")?;
            let levels = Array::from_header(node.field(info::LEVELS_BY_NEIGHBOR_INDEX)?, 4)
                .ok_or("invalid native railway levels")?;
            if neighbours.get(slot).copied() != Some(levels.count) {
                return Err("native railway levels disagree with province neighbors");
            }
            let levels: Vec<_> = words(self, levels)?
                .into_iter()
                .map(|value| value as i32)
                .collect();
            let mut last = 0;
            visit_entries::<{ rail_neighbor::STRIDE }>(self, pairs, |_, pair| {
                let to = pair.field::<u32>(rail_neighbor::PROVINCE_ID)?;
                if to <= last
                    || to == province
                    || provinces.get(to as usize).is_none_or(|&ptr| ptr == 0)
                {
                    return Err("native railway neighbor invalid, unsorted or duplicated");
                }
                edges.push(RailEdgeRow {
                    from: province,
                    to,
                    level: pair.field(rail_neighbor::LEVEL)?,
                });
                last = to;
                Ok(())
            })?;
            let instance = node.pointer(info::BUILDING)?;
            let for_eta = cooldown_ticks <= 0 && pairs.count > 0;
            let for_selection =
                cooldown_ticks == 0 && (pairs.count > 0 || levels.iter().any(|&level| level > 0));
            buildings.push(if for_eta || for_selection {
                instance
            } else {
                0
            });
            cooldowns.push(RailCooldownRow {
                province,
                cooldown_ticks,
                building: Recorded::Value(
                    for_eta.then_some(RailwayBuildingState { building: None }),
                ),
                selection: Recorded::Value(Some(RailwaySelectionInputs {
                    levels: Some(levels),
                    pair_count: Some(pairs.count as i32),
                    building_level: for_selection.then_some(None),
                })),
                selection_hour: Recorded::Value(Some(hour)),
                building_bound: Recorded::Value(Some(instance != 0)),
            });
            Ok(())
        })?;
        let class = self.site(BUILDING)?;
        read_blocks::<{ OWNER + 8 }>(self.pid, &buildings, |index, _, body| {
            let row = &mut cooldowns[index];
            let status = provinces[row.province as usize] + PROVINCE_BUILDINGS;
            if body.pointer(0)? != class || body.pointer(OWNER)? != status {
                return Err("native railway building type or province mismatch");
            }
            let level = body.field(cbuilding::LEVEL)?;
            if let Recorded::Value(Some(selection)) = &mut row.selection
                && selection.building_level.is_some()
            {
                selection.building_level = Some(Some(level));
            }
            if let Recorded::Value(Some(state)) = &mut row.building {
                let healthy = body.field(cbuilding::HEALTHY_LEVEL)?;
                let partial = (level != 0 && level != healthy)
                    .then(|| body.field(cbuilding::PARTIAL_HEALTH))
                    .transpose()?;
                state.building = Some(RailwayBuildingHealth {
                    level,
                    healthy,
                    partial,
                });
            }
            Ok(())
        })?;
        Ok([
            TableRows::RailCooldowns(cooldowns),
            TableRows::RailEdges(edges),
        ])
    }
}
