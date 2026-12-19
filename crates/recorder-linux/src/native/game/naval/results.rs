use super::{Array, Block, Game, Result, Rva, Snapshot, TableId, TableRows};
use crate::native::game::{DATE, PERSISTENT_DATE, cores::words};
use engine_native::cequipment_variant;
use engine_naval_history::{
    cnaval_combat_result_side as side, cnaval_combat_results as result,
    cnaval_combat_ship_entry as ship,
};
use replay_data::rows::{
    NavalCombatAirHit, NavalCombatHit, NavalCombatResultDetailsRow, NavalResultCountryRow,
    NavalResultMemberRow, NavalResultPlane, NavalResultRow, NavalResultShip,
    NavalResultSideDetails,
};
use std::collections::{HashMap, HashSet};

pub(super) const RESULTS: usize = 0x5b8;
const RESULTS_BY_PROVINCE: usize = 0x5d0;
const FIRST_NODE: usize = 0x10;
const NODE_COUNT: usize = 0x18;
const NODE_PROVINCE: usize = 0x8;
const NODE_ENTRIES: usize = 0x10;
pub(super) const RESULT: Rva = Rva(0x44225a8);
const SIDE: Rva = Rva(0x4422548);
const SHIP_ENTRY: Rva = Rva(0x44224e8);
const PLANE_ENTRY: Rva = Rva(0x4422488);
const NAVAL_HIT: Rva = Rva(0x4422e58);
const AIR_HIT: Rva = Rva(0x4422eb8);
const LEADER: usize = 0x50;
const HQ_LEADER: usize = 0x58;
const HQ_FIRST: usize = 0x60;
const HQ_END: usize = 0x68;
const PLANES: usize = 8;
const SUNK_BY: usize = 0xa0;
const SHIP_HITS: usize = 0xd8;
const PLANE_HITS: usize = 0x40;
pub(super) const HIT_LIST_STRIDE: usize = 0x18;

impl Game {
    pub(super) fn naval_results(&self, state: usize, snapshot: &mut Snapshot) {
        let results = self.pointers(state, RESULTS);
        let results = results.as_deref().map_err(|&reason| reason);
        snapshot.group(
            [
                TableId::NavalResults,
                TableId::NavalResultMembers,
                TableId::NavalResultCountries,
            ],
            results.and_then(|entries| self.result_tables(state, entries)),
        );
        snapshot.record(
            TableId::NavalCombatResultDetails,
            results.and_then(|entries| self.result_details(entries)),
        );
    }

    fn result_tables(&self, state: usize, results: &[usize]) -> Result<[TableRows; 3]> {
        let mut rows = Vec::with_capacity(results.len());
        let mut members = Vec::new();
        let mut countries = Vec::new();
        let mut positions = self.result_positions(state, results)?;
        for &pointer in results {
            let body = Block::<{ result::SIZE }>::read(self, pointer)?;
            let id = body.field::<u64>(result::HANDLE)?;
            if body.pointer(0)? != self.site(RESULT)? || id == 0 {
                return Err("invalid native naval result identity");
            }
            for hour in [result::RESULT_HOUR, result::RETIRE_HOUR] {
                if body.pointer(hour - 8)? != self.site(DATE)?
                    || body.pointer(hour + 8)? != self.site(PERSISTENT_DATE)?
                {
                    return Err("native naval result date type mismatch");
                }
            }
            let (province, province_ordinal) = positions
                .remove(&pointer)
                .ok_or("native naval result missing from its province")?;
            if body.field::<u32>(result::PROVINCE)? != province {
                return Err("native naval result filed under another province");
            }
            let side_index = |offset| match body.pointer(offset)? {
                0 => Ok(0),
                side if side == pointer + result::FIRST_SIDE => Ok(1),
                side if side == pointer + result::SECOND_SIDE => Ok(2),
                _ => Err("invalid native naval result side selector"),
            };
            rows.push(NavalResultRow {
                id,
                province,
                result_hour: body.field(result::RESULT_HOUR)?,
                retire_hour: body.field(result::RETIRE_HOUR)?,
                category: body.field(result::CATEGORY)?,
                flag_a: body.field(result::FLAG_A)?,
                flag_b: body.field(result::FLAG_B)?,
                subtype: body.field(result::SUBTYPE)?,
                readiness: body.field(result::READINESS)?,
                winning_side: side_index(result::WINNING_SIDE)?,
                losing_side: side_index(result::LOSING_SIDE)?,
                province_ordinal,
            });
            for (side, offset) in [(0, result::FIRST_SIDE), (1, result::SECOND_SIDE)] {
                if body.pointer(offset)? != self.site(SIDE)? {
                    return Err("native naval result side type mismatch");
                }
                let entries = self.pointers(pointer + offset, side::MEMBERS)?;
                for (ordinal, entry) in entries.into_iter().enumerate() {
                    let ship = Block::<{ ship::SIZE }>::read(self, entry)?;
                    let member = ship.field::<u64>(ship::HANDLE)?;
                    if ship.pointer(0)? != self.site(SHIP_ENTRY)? || member == 0 {
                        return Err("invalid native naval result member identity");
                    }
                    members.push(NavalResultMemberRow {
                        result: id,
                        member,
                        side,
                        ordinal: ordinal as u32,
                        presence_value: ship.text(self, entry, SUNK_BY)?.len() as u64,
                    });
                }
            }
            for (list, offset) in [
                (0, result::FIRST_SIDE + side::COUNTRIES),
                (1, result::SECOND_SIDE + side::COUNTRIES),
                (2, result::ADMITTED),
            ] {
                let roster = words(self, self.array(pointer, offset, 4)?)?;
                for (ordinal, country) in roster.into_iter().enumerate() {
                    if list == 2 && country == 0 {
                        return Err("native naval result admitted country is zero");
                    }
                    countries.push(NavalResultCountryRow {
                        result: id,
                        country,
                        list,
                        ordinal: ordinal as u32,
                    });
                }
            }
        }
        rows.sort_unstable_by_key(|row| row.id);
        members.sort_unstable_by_key(|row| (row.result, row.member));
        countries.sort_unstable_by_key(|row| (row.result, row.list, row.country));
        Ok([
            TableRows::NavalResults(rows),
            TableRows::NavalResultMembers(members),
            TableRows::NavalResultCountries(countries),
        ])
    }

    pub(super) fn result_positions(
        &self,
        state: usize,
        results: &[usize],
    ) -> Result<HashMap<usize, (u32, u32)>> {
        let mut positions = HashMap::with_capacity(results.len());
        if results.is_empty() {
            return Ok(positions);
        }
        let index = state + RESULTS_BY_PROVINCE;
        let mut node = self.pointer(index, FIRST_NODE)?;
        let count = self.field::<u64>(index, NODE_COUNT)?;
        let mut visited = HashSet::new();
        for _ in 0..count {
            if node == 0 || !visited.insert(node) {
                return Err("invalid native naval result province list");
            }
            let province = self.field(node, NODE_PROVINCE)?;
            for (ordinal, entry) in self.slots(node, NODE_ENTRIES)?.into_iter().enumerate() {
                if entry != 0
                    && positions
                        .insert(entry, (province, ordinal as u32))
                        .is_some()
                {
                    return Err("native naval result duplicated in province list");
                }
            }
            node = self.pointer(node, 0)?;
        }
        if node != 0 {
            return Err("native naval result province list has inconsistent length");
        }
        Ok(positions)
    }

    fn result_details(&self, results: &[usize]) -> Result<TableRows> {
        let mut rows = Vec::with_capacity(results.len());
        for &pointer in results {
            self.check(pointer, RESULT, "native naval result type mismatch")?;
            let result = self.field(pointer, result::HANDLE)?;
            if result == 0 {
                return Err("null native naval result handle");
            }
            rows.push(NavalCombatResultDetailsRow {
                result,
                sides: [
                    self.result_side(pointer + result::FIRST_SIDE)?,
                    self.result_side(pointer + result::SECOND_SIDE)?,
                ],
            });
        }
        rows.sort_unstable_by_key(|row| row.result);
        Ok(TableRows::NavalCombatResultDetails(rows))
    }

    fn result_side(&self, pointer: usize) -> Result<NavalResultSideDetails> {
        self.check(pointer, SIDE, "native naval result side type mismatch")?;
        let leader = self.field(pointer, LEADER)?;
        let hq_leader = self.field(pointer, HQ_LEADER)?;
        let commander_context = self.naval_commander(leader)?;
        let hq_commander_context = self.naval_commander(hq_leader)?;
        // The side borrows the headquarters list from a live leader.
        let (hq_leader, hq_influences) = if hq_commander_context.is_some() {
            let data = self.pointer(pointer, HQ_FIRST)?;
            let end = self.pointer(pointer, HQ_END)?;
            let bytes = end
                .checked_sub(data)
                .ok_or("native naval result headquarters range reversed")?;
            if bytes % 8 != 0 || (bytes != 0 && data == 0) {
                return Err("invalid native naval result headquarters span");
            }
            let count = u32::try_from(bytes / 8)
                .map_err(|_| "native naval result headquarters count overflow")?;
            (hq_leader, self.naval_headquarters(Array { data, count })?)
        } else {
            (0, Vec::new())
        };
        let hq_modifiers = self.naval_influence_sources(&hq_influences)?;
        let mut ships = Vec::new();
        for entry in self.pointers(pointer, side::MEMBERS)? {
            let body = Block::<{ ship::SIZE }>::read(self, entry)?;
            let member = body.field(ship::HANDLE)?;
            if member == 0 || body.pointer(0)? != self.site(SHIP_ENTRY)? {
                return Err("native naval result ship entry identity mismatch");
            }
            ships.push(NavalResultShip {
                member,
                owner: body.field(0x18)?,
                subunit_index: body.field(0x1c)?,
                formation_type: body.field(0x20)?,
                build_cost_ic: body.field(0x28)?,
                strength_ratio: body.field(0x30)?,
                pride: body.field(0x38)?,
                is_convoy: body.field(0x39)?,
                name: body.text(self, entry, 0x40)?,
                type_name: body.text(self, entry, 0x60)?,
                sprite: body.text(self, entry, 0x80)?,
                sunk_by: body.text(self, entry, SUNK_BY)?,
                variant: body.field(0xc0)?,
                convoy_client: body.field(0xc8)?,
                convoy_index: body.field(0xd0)?,
                naval_hits: self.naval_hits(entry, SHIP_HITS)?,
                air_hits: self.naval_air_hits(entry, SHIP_HITS + HIT_LIST_STRIDE)?,
            });
        }
        let mut planes = Vec::new();
        for entry in self.pointers(pointer, PLANES)? {
            self.check(
                entry,
                PLANE_ENTRY,
                "native naval result plane type mismatch",
            )?;
            let variant = self.pointer(entry, 8)?;
            planes.push(NavalResultPlane {
                variant: self.variant(variant)?,
                variant_summary_inputs: [
                    self.field(variant, cequipment_variant::STATS + 0x34 * 8)?,
                    self.field(variant, cequipment_variant::STATS + 0x35 * 8)?,
                ],
                initial_planes: self.field(entry, 0x10)?,
                current_planes: self.field(entry, 0x14)?,
                lost_planes: self.field(entry, 0x18)?,
                country: self.field(entry, 0x1c)?,
                name: self.text(entry + 0x20)?,
                naval_hits: self.naval_hits(entry, PLANE_HITS)?,
                air_hits: self.naval_air_hits(entry, PLANE_HITS + HIT_LIST_STRIDE)?,
            });
        }
        Ok(NavalResultSideDetails {
            leader,
            hq_leader,
            hq_influences,
            hq_modifiers,
            commander_context,
            hq_commander_context,
            ships,
            planes,
        })
    }

    pub(super) fn naval_hits(&self, entry: usize, offset: usize) -> Result<Vec<NavalCombatHit>> {
        let mut hits = Vec::new();
        for pointer in self.pointers(entry, offset)? {
            let body = Block::<0x49>::read(self, pointer)?;
            if body.pointer(0)? != self.site(NAVAL_HIT)? {
                return Err("native naval hit type mismatch");
            }
            hits.push(NavalCombatHit {
                target_slot: body.field(8)?,
                target_name: body.text(self, pointer, 0x10)?,
                convoy: body.field(0x30)?,
                damage: body.field(0x38)?,
                denominator: body.field(0x40)?,
                last_hit: body.field(0x48)?,
            });
        }
        Ok(hits)
    }

    pub(super) fn naval_air_hits(
        &self,
        entry: usize,
        offset: usize,
    ) -> Result<[Vec<NavalCombatAirHit>; 2]> {
        let mut hits = [Vec::new(), Vec::new()];
        for (index, list) in hits.iter_mut().enumerate() {
            for pointer in self.pointers(entry, offset + index * HIT_LIST_STRIDE)? {
                self.check(pointer, AIR_HIT, "native naval air hit type mismatch")?;
                list.push(NavalCombatAirHit {
                    variant: self.variant(self.pointer(pointer, 8)?)?,
                    count: self.field(pointer, 0x10)?,
                    country: self.field(pointer, 0x14)?,
                });
            }
        }
        Ok(hits)
    }
}
