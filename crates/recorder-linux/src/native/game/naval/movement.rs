mod eta;

use super::{
    Array, Block, Game, Navy, Recorded, Result, TableId, TableRows, TaskForceRow, cunit, task,
};
use crate::native::game::{air::SUBUNIT, cores::words, read_blocks};
use engine_native::{carmy, cgame_state, creference_registry, csub_unit_definition};
use engine_native_parts::cnaval_mission as mission;
use engine_sites::Rva;
use replay_data::rows::{
    FleetCounterInputRow, FreshTaskForceCounterEta, NavalEngagementTarget, NavalPortMissionInputs,
    NavalSearcher, PacketHour, TaskForceCounterInputRow, TaskForceMapMotionRow,
    TaskForceMissionRow,
};
use std::{ops::Range, sync::Arc};

pub(super) const MISSION: Rva = Rva(0x447d460);
const COLOR: Rva = Rva(0x44f0c88);
const FLEET_REGIONS: usize = 0x40;
const FLEET_COLOR: usize = 0x100;
const COLOR_COMPONENTS: usize = FLEET_COLOR + 0x10;
const RUNNING_AWAY: usize = 0x31;
const ENGAGEMENT_TARGET: usize = task::NAVAL_MISSION + 0xa0;
const SEARCHING: usize = 0x610;
pub(super) const HEADQUARTERS: usize = 0x738;
const AVOIDED_SHIP_TYPES: usize = 0x750;
pub(super) const BASE_SPEED: usize = 0x1a0;
pub(super) type Task = Block<{ AVOIDED_SHIP_TYPES + 16 }>;

pub(super) struct FleetRoster {
    pub id: u64,
    pub pointer: usize,
    pub entries: Range<usize>,
}

impl Navy {
    pub(super) fn movement(&mut self, game: &Game, state: usize, provinces: Array) {
        let regions = game.array(state, cgame_state::STRATEGIC_REGIONS, 8);
        self.extra.record(
            TableId::FleetCounterInputs,
            regions
                .and_then(|regions| game.fleet_inputs(&self.fleet_rosters, &self.forces, regions)),
        );

        let links = game.array(state, cgame_state::COUNTRY_LINKS, 4);
        let mut missions = Vec::new();
        let mut counters = Vec::with_capacity(self.tasks.len());
        let mut motion = Vec::with_capacity(self.tasks.len());
        let pointers: Vec<_> = self.tasks.iter().map(|&(_, pointer)| pointer).collect();
        let mut eta = eta::Reader::new(game, state, &self.ships);
        let mut motion_status = Ok(());
        let mut counter_status = Ok(());
        let mut mission_status = Ok(());
        let loaded = read_blocks(game.pid, &pointers, |index, pointer, body: Task| {
            let (id, _) = self.tasks[index];
            if body.field::<u64>(cunit::HANDLE)? != id {
                return Err("native task force identity changed");
            }
            motion_status = motion_status.and_then(|_| {
                motion.push(game.task_motion(id, pointer, &body, links?, provinces, &mut eta)?);
                Ok(())
            });
            let regions_list = game.task_regions(pointer, &body);
            mission_status = mission_status.and_then(|_| {
                let current = body.pointer(task::NAVAL_MISSION + task::MISSION_CURRENT_REGION)?;
                let list = regions_list?;
                if current != 0 || list.count != 0 {
                    missions.push(TaskForceMissionRow {
                        task_force: id,
                        owner: body.field(task::NAVAL_MISSION + task::MISSION_OWNER)?,
                        current_region: game.mission_region(current, regions?)?.unwrap_or_default(),
                        regions: game.naval_region_ids(list, regions?)?,
                    });
                }
                Ok(())
            });
            counter_status = counter_status.and_then(|_| {
                counters.push(game.task_counter(id, pointer, &body, regions_list?, regions?)?);
                Ok(())
            });
            Ok(())
        });
        self.extra.record(
            TableId::TaskForceMissions,
            loaded
                .and(mission_status)
                .map(|_| TableRows::TaskForceMissions(missions)),
        );
        self.extra.record(
            TableId::TaskForceCounterInputs,
            loaded
                .and(counter_status)
                .map(|_| TableRows::TaskForceCounterInputs(counters)),
        );
        self.extra.record(
            TableId::TaskForceMapMotion,
            loaded
                .and(motion_status)
                .map(|_| TableRows::TaskForceMapMotion(motion)),
        );
    }
}

impl Game {
    fn naval_region_ids(&self, list: Array, regions: Array) -> Result<Vec<u32>> {
        self.read_slots(list)?
            .into_iter()
            .map(|region| {
                self.mission_region(region, regions)?
                    .ok_or("missing native naval mission region")
            })
            .collect()
    }

    fn fleet_inputs(
        &self,
        fleets: &[FleetRoster],
        forces: &[TaskForceRow],
        regions: Array,
    ) -> Result<TableRows> {
        let mut rows = Vec::with_capacity(fleets.len());
        for roster in fleets {
            let fleet = Block::<{ COLOR_COMPONENTS + 16 }>::read(self, roster.pointer)?;
            if fleet.pointer(FLEET_COLOR)? != self.site(COLOR)? {
                return Err("native fleet color type mismatch");
            }
            let list = Array::from_header(fleet.field(FLEET_REGIONS)?, 8)
                .ok_or("invalid native fleet regions")?;
            let mut ids = self.naval_region_ids(list, regions)?;
            ids.sort_unstable();
            rows.push(FleetCounterInputRow {
                fleet: roster.id,
                red: fleet.field(COLOR_COMPONENTS)?,
                green: fleet.field(COLOR_COMPONENTS + 4)?,
                blue: fleet.field(COLOR_COMPONENTS + 8)?,
                alpha: fleet.field(COLOR_COMPONENTS + 12)?,
                mission_region_count: list.count as i32,
                mission_regions: Recorded::Value(Some(Arc::new(ids))),
                task_forces: forces[roster.entries.clone()]
                    .iter()
                    .map(|row| row.id)
                    .collect(),
            });
        }
        rows.sort_unstable_by_key(|row| row.fleet);
        Ok(TableRows::FleetCounterInputs(rows))
    }

    fn task_regions(&self, pointer: usize, body: &Task) -> Result<Array> {
        if body.pointer(task::NAVAL_MISSION)? != self.site(MISSION)?
            || body.pointer(super::MISSION_TASK_FORCE)? != pointer
        {
            return Err("native naval mission identity mismatch");
        }
        Array::from_header(
            body.field(task::NAVAL_MISSION + mission::ACCESSIBLE_REGIONS)?,
            8,
        )
        .ok_or("invalid native naval mission regions")
    }

    fn task_counter(
        &self,
        task_force: u64,
        pointer: usize,
        body: &Task,
        list: Array,
        regions: Array,
    ) -> Result<TaskForceCounterInputRow> {
        let region = body.pointer(task::NAVAL_MISSION + mission::BOMBARDMENT_REGION)?;
        let headquarters = Array::from_header(body.field(HEADQUARTERS)?, 8)
            .ok_or("invalid native task force headquarters")?;
        let mut row = TaskForceCounterInputRow {
            task_force,
            is_in_regions: body.field(task::NAVAL_MISSION + mission::IS_IN_REGIONS)?,
            running_away: body.field(task::NAVAL_MISSION + RUNNING_AWAY)?,
            engagement_rule: body.field(task::NAVAL_MISSION + mission::ENGAGEMENT_RULE)?,
            mission_region_count: list.count as i32,
            bombardment_region: self.mission_region(region, regions)?.unwrap_or_default(),
            repair_parent: body.field(task::REPAIR_PARENT)?,
            detached_activity: body.field(task::DETACHED_ACTIVITY)?,
            repair_last_mission: body.field(task::REPAIR_LAST_MISSION)?,
            received_supply_ratio: body.field(cunit::RECEIVED_SUPPLY_RATIO)?,
            attached_headquarters: headquarters.count as i32,
            name: Recorded::Value(body.text(self, pointer, super::TASK_FORCE_NAME).ok()),
            supply: Recorded::Value(self.unit_supply_inputs(pointer).ok()),
            port_mission: Recorded::NotRecorded,
        };
        row.port_mission = Recorded::Value(Some(self.port_mission(body, &row)?));
        Ok(row)
    }

    fn port_mission(
        &self,
        body: &Task,
        counter: &TaskForceCounterInputRow,
    ) -> Result<NavalPortMissionInputs> {
        let mut inputs = NavalPortMissionInputs {
            sample_hour: PacketHour::Host,
            searching: self.searchers(body).ok(),
            ..Default::default()
        };
        if body.field::<i32>(task::MISSION)? == 2
            && counter.detached_activity == 0
            && body.field::<i32>(cunit::COMBAT_REFERENCE_COUNT)? <= 0
        {
            let reference = body.field(ENGAGEMENT_TARGET)?;
            let resolves = creference_registry::resolve_linux(self, &self.image, reference)
                .ok()
                .map(|p| p.is_some());
            inputs.engagement_target = Some(NavalEngagementTarget {
                reference,
                resolves,
            });
            if counter.engagement_rule != 4 && resolves != Some(true) {
                inputs.avoided_ship_types = Array::from_header(body.field(AVOIDED_SHIP_TYPES)?, 32)
                    .map(|names| {
                        (0..names.count)
                            .map(|i| self.text(names.element(i, 32)?).ok())
                            .collect()
                    });
            }
        }
        Ok(inputs)
    }

    fn searchers(&self, body: &Task) -> Result<Vec<NavalSearcher>> {
        let list =
            Array::from_header(body.field(SEARCHING)?, 8).ok_or("invalid native port searchers")?;
        let mut entries = Vec::new();
        for index in 0..list.count {
            let at = list
                .element(index, 8)
                .ok_or("invalid native port searcher")?;
            let mut entry = NavalSearcher::default();
            if let Ok(reference) = self.field(at, 0) {
                entry.reference = Some(reference);
                match creference_registry::resolve_linux(self, &self.image, reference) {
                    Ok(None) => entry.resolves = Some(false),
                    Ok(Some(secondary)) => {
                        if let Some(pointer) = secondary.checked_sub(task::SECONDARY_BASE)
                            && let Ok((handle, _)) = self.unit(pointer)
                            && handle == reference
                        {
                            entry.resolves = Some(true);
                            entry.roster_owner = self.field(pointer, cunit::ROSTER_OWNER).ok();
                        }
                    }
                    Err(_) => {}
                }
            }
            entries.push(entry);
        }
        Ok(entries)
    }

    fn task_motion(
        &self,
        task_force: u64,
        pointer: usize,
        body: &Task,
        links: Array,
        provinces: Array,
        reader: &mut eta::Reader<'_>,
    ) -> Result<TaskForceMapMotionRow> {
        let target = match body.pointer(cunit::MOVEMENT_TARGET)? {
            0 => 0,
            pointer => self.province_id(pointer, provinces)?,
        };
        let route = |offset| {
            let list = Array::from_header(body.field(offset)?, 4)
                .filter(|list| list.count <= provinces.count)
                .ok_or("invalid native naval route")?;
            words(self, list)
        };
        let combats = Array::from_header(body.field(cunit::COMBAT_REFERENCE_DATA)?, 8)
            .ok_or("invalid native naval combat links")?;
        let mut combat_role = 0;
        let mut combat_links = [0; 2];
        for (index, battle) in self.read_slots(combats)?.into_iter().enumerate() {
            let (entry, role, _) =
                self.unit_battle(battle, body.field(cunit::LOGICAL_OWNER)?, links, provinces)?;
            if index == 0 {
                combat_role = role;
                combat_links[0] = entry.combat;
            }
            if entry.kind == cunit::COMBAT_NAVAL {
                combat_links[1] = entry.combat;
                break;
            }
        }
        let stats = body.pointer(cunit::STAT_BLOCK)?;
        let verified = self.check(stats, SUBUNIT, "native task force stats type mismatch");
        let mut eta = FreshTaskForceCounterEta {
            sample_hour: PacketHour::Host,
            base_speed: verified.and_then(|_| self.field(stats, BASE_SPEED)).ok(),
            terrain_class: verified
                .and_then(|_| self.field(stats, csub_unit_definition::TOKEN))
                .ok(),
            exiled: body.field(cunit::EXILED).ok(),
            strategic_redeployment: body.field(cunit::STRATEGIC_REDEPLOYMENT).ok(),
            ..Default::default()
        };
        let _ = reader.update(pointer, body, &mut eta);
        Ok(TaskForceMapMotionRow {
            task_force,
            target,
            combat_role,
            path: route(cunit::ORDINARY_ROUTE_DATA)?,
            alternate_path: route(cunit::ALTERNATE_ROUTE_DATA)?,
            movement_numerator: Recorded::Value(Some(body.field(carmy::MOVEMENT_NUMERATOR)?)),
            retreat: Recorded::Value(Some(body.field(cunit::RETREAT)?)),
            withdrawal: Recorded::Value(Some(body.field(cunit::WITHDRAWAL)?)),
            naval_transfer: Recorded::Value(Some(u8::from(
                body.pointer(cunit::NAVAL_TRANSFER_MEMBERSHIP)? != 0,
            ))),
            combat_links: Recorded::Value(Some(combat_links)),
            fresh: Recorded::Value(Some(eta)),
        })
    }
}
