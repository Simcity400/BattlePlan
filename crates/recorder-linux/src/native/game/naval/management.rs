use super::{
    Array, Block, Country, Game, HOLDER_MANAGER, NAVY_MANAGER, NavalRefitShipRow, Result,
    STRATEGIC_NAVY, STRATEGIC_NAVY_MANAGER, Snapshot, TableId, TableRows,
    management_inputs as management, task,
};
use crate::native::game::{COUNTRY_PRODUCTION, production::SHIP_REFIT};
use engine_native::{
    cgame_state, cproduction_status, creference_registry, cstrategic_navy, cstrategic_navy_manager,
};
use engine_native_memory::Memory;
use engine_native_naval::{naval_mine_inputs, naval_mission_inputs as missions};
use engine_native_parts::cproduction_line;
use engine_naval_history::cnaval_accident_report as report;
use engine_sites::Rva;
use replay_data::rows::{
    NavalAccidentReportRow, NavalMissionLedgerRow, NavalRefitProgressRow, NavalRegionAccessRow,
    NavalRegionalMineRow, NavalRepairChildRow, NavalRepairCountryRow, NavalRepairTaskForceRow,
    NavalTaskForceCompositionRow,
};

const NAVY_SECONDARY: Rva = Rva(0x44895f8);
const REQUIREMENTS: Rva = Rva(0x448b748);
const COMPOSITION: Rva = Rva(0x448b6d0);
const PRODUCTION_STATUS: Rva = Rva(0x43b1278);
const ACCIDENT: Rva = Rva(0x4422610);
const MINE_ACCIDENT: Rva = Rva(0x4422670);
const PRESENCE_ENTRIES: usize = 0x148;
const DOCKYARDS: usize = 0x198;
const USED_DOCKYARDS: usize = 0x19c;
pub(in crate::native::game) type StrategicNavy = Block<{ USED_DOCKYARDS + 4 }>;
type Task = Block<{ management::COMPOSITION_TOKEN + 4 }>;

impl Game {
    pub(super) fn strategic_navies(
        &self,
        state: usize,
        navies: Result<&[(Country, StrategicNavy)]>,
        hour: i32,
        full: bool,
        snapshot: &mut Snapshot,
    ) {
        let regions = self.array(state, cgame_state::STRATEGIC_REGIONS, 8);
        snapshot.record(
            TableId::NavalRepairCountries,
            navies.and_then(|rows| self.naval_repairs(rows)),
        );
        snapshot.record(
            TableId::NavalRegionalMines,
            navies.and_then(|rows| self.regional_mines(rows)),
        );
        snapshot.record(
            TableId::NavalAccidentReports,
            navies.and_then(|rows| self.accidents(rows, regions?)),
        );
        snapshot.scheduled(TableId::NavalRegionAccess, hour, full, || {
            self.region_access(navies?)
        });
        snapshot.scheduled(TableId::NavalSupremacy, hour, full, || {
            self.naval_supremacy(regions?)
        });
    }

    pub(super) fn mission_ledgers(
        &self,
        navies: &[(Country, StrategicNavy)],
        tasks: &[(u64, usize)],
    ) -> Result<Vec<NavalMissionLedgerRow>> {
        let handles = tasks
            .iter()
            .map(|&(id, task)| (task + task::NAVAL_MISSION, id))
            .collect::<std::collections::HashMap<_, _>>();
        let mut rows = Vec::new();
        for (country, navy) in navies {
            let outer = Array::from_header(
                navy.field(cstrategic_navy::REGION_MISSIONS)?,
                cstrategic_navy::REGION_MISSIONS_STRIDE,
            )
            .ok_or("invalid native navy mission ledgers")?;
            missions::ledger_regions_in(self, outer, |region, list| {
                let mut task_forces = Vec::new();
                for mission in self.read_slots(list)? {
                    task_forces.push(
                        *handles
                            .get(&mission)
                            .ok_or("native naval ledger mission outside fleet census")?,
                    );
                }
                let map = missions::PresenceMap::from_bytes(navy.field(PRESENCE_ENTRIES)?)?;
                let ring = map.presence(self, region)?;
                let counts = ring.unwrap_or_default();
                rows.push(NavalMissionLedgerRow {
                    owner: country.id,
                    region,
                    task_forces,
                    ring: ring.is_some(),
                    positive: counts.positive,
                    total: counts.total,
                });
                Ok(())
            })?;
        }
        rows.sort_unstable_by_key(|row| (row.owner, row.region));
        Ok(rows)
    }

    pub(in crate::native::game) fn navy_roster(
        &self,
        state: usize,
        roster: &[Country],
    ) -> Result<Vec<(Country, StrategicNavy)>> {
        let manager = self.pointer(state, STRATEGIC_NAVY_MANAGER)?;
        self.check(
            manager,
            NAVY_MANAGER,
            "native strategic navy manager mismatch",
        )?;
        let navies = self.slots(manager, cstrategic_navy_manager::NAVIES)?;
        let mut rows = Vec::with_capacity(roster.len());
        for &country in roster {
            let &pointer = navies
                .get(country.canonical_slot as usize)
                .ok_or("native naval country outside strategic navy roster")?;
            let body = StrategicNavy::read(self, pointer)?;
            if body.pointer(0)? != self.site(STRATEGIC_NAVY)?
                || body.pointer(cstrategic_navy::SECONDARY)? != self.site(NAVY_SECONDARY)?
                || body.pointer(HOLDER_MANAGER)? != manager
            {
                return Err("native strategic navy identity or manager mismatch");
            }
            rows.push((country, body));
        }
        Ok(rows)
    }

    fn naval_repairs(&self, navies: &[(Country, StrategicNavy)]) -> Result<TableRows> {
        let mut rows = Vec::with_capacity(navies.len());
        for (country, navy) in navies {
            let production = self.pointer(country.pointer, COUNTRY_PRODUCTION)?;
            self.check(
                production,
                PRODUCTION_STATUS,
                "native repair production type mismatch",
            )?;
            if self.pointer(production, cproduction_status::COUNTRY)? != country.pointer {
                return Err("native repair production country mismatch");
            }
            rows.push(NavalRepairCountryRow {
                country: country.id,
                max_factories_for_repair: management::max_factories_for_repair(self, production)?,
                max_allowed_dockyards_to_repair: navy.field(DOCKYARDS)?,
                num_used_dockyards: navy.field(USED_DOCKYARDS)?,
            });
        }
        Ok(TableRows::NavalRepairCountries(rows))
    }

    fn regional_mines(&self, navies: &[(Country, StrategicNavy)]) -> Result<TableRows> {
        let mut rows = Vec::with_capacity(navies.len());
        let mut buffer = [0; 4096];
        for (country, navy) in navies {
            let mines = Array::from_header(navy.field(naval_mine_inputs::REGIONAL_MINES)?, 8)
                .ok_or("invalid native naval mines")?;
            rows.push(NavalRegionalMineRow {
                country: country.id,
                kind: 0,
                region: mines.count,
                amount: 0,
            });
            for first in (0..mines.count).step_by(buffer.len() / 8) {
                let bytes = buffer.len().min((mines.count - first) as usize * 8);
                let data = mines
                    .element(first, 8)
                    .ok_or("native naval mines missing")?;
                if !self.copy(data, &mut buffer[..bytes]) {
                    return Err("unreadable native naval mines");
                }
                for (index, &raw) in buffer[..bytes].as_chunks::<8>().0.iter().enumerate() {
                    let amount = i64::from_le_bytes(raw);
                    if amount != 0 {
                        rows.push(NavalRegionalMineRow {
                            country: country.id,
                            kind: 1,
                            region: first + index as u32,
                            amount,
                        });
                    }
                }
            }
        }
        Ok(TableRows::NavalRegionalMines(rows))
    }

    fn accidents(&self, navies: &[(Country, StrategicNavy)], regions: Array) -> Result<TableRows> {
        let mut rows = Vec::new();
        for (country, navy) in navies {
            for (kind, offset, vtable) in [
                (0, report::REPORTS, ACCIDENT),
                (1, report::MINE_REPORTS, MINE_ACCIDENT),
            ] {
                let reports = Array::from_header(navy.field(offset)?, 8)
                    .ok_or("invalid native naval accident reports")?;
                for (ordinal, pointer) in self.read_slots(reports)?.into_iter().enumerate() {
                    let body = Block::<{ report::EXPIRE_HOUR + 4 }>::read(self, pointer)?;
                    if body.pointer(0)? != self.site(vtable)? {
                        return Err("native naval accident report type mismatch");
                    }
                    let region = self
                        .mission_region(body.pointer(report::REGION)?, regions)?
                        .ok_or("native naval accident report missing region")?;
                    rows.push(NavalAccidentReportRow {
                        country: country.id,
                        ordinal: ordinal as u32,
                        kind,
                        mine_owner: if kind == 1 {
                            self.field(pointer, report::MINE_OWNER)?
                        } else {
                            0
                        },
                        region,
                        equipment: body.field(report::EQUIPMENT)?,
                        damage: body.field(report::DAMAGE)?,
                        sunk: body.field(report::SUNK)?,
                        ship: body.field(report::SHIP)?,
                        owner: body.field(report::OWNER)?,
                        expire_hour: body.field(report::EXPIRE_HOUR)?,
                    });
                }
            }
        }
        Ok(TableRows::NavalAccidentReports(rows))
    }

    fn region_access(&self, navies: &[(Country, StrategicNavy)]) -> Result<TableRows> {
        let mut rows = Vec::new();
        let mut buffer = [0; 1024];
        for (country, navy) in navies {
            let modes = Array::from_header(navy.field(cstrategic_navy::ACCESS_MODES)?, 1)
                .ok_or("invalid native naval access modes")?;
            for start in (0..modes.count).step_by(buffer.len()) {
                let count = buffer.len().min((modes.count - start) as usize);
                let data = modes
                    .element(start, 1)
                    .ok_or("native access modes missing")?;
                if !self.copy(data, &mut buffer[..count]) {
                    return Err("unreadable native naval access modes");
                }
                for (index, &mode) in buffer[..count].iter().enumerate() {
                    if mode != 0 {
                        rows.push(NavalRegionAccessRow {
                            country: country.id,
                            region: start + index as u32,
                            mode,
                        });
                    }
                }
            }
        }
        Ok(TableRows::NavalRegionAccess(rows))
    }

    pub(super) fn naval_management(
        &self,
        tasks: &[(u64, usize)],
        provinces: Array,
        refits: &[NavalRefitShipRow],
        snapshot: &mut Snapshot,
    ) {
        snapshot.record(TableId::NavalRefitProgress, self.refit_progress(refits));
        snapshot.group(
            [
                TableId::NavalRepairTaskForces,
                TableId::NavalTaskForceComposition,
                TableId::NavalRepairChildren,
            ],
            self.repair_tasks(tasks, provinces),
        );
    }

    fn refit_progress(&self, refits: &[NavalRefitShipRow]) -> Result<TableRows> {
        let mut lines: Vec<_> = refits.iter().map(|row| row.line).collect();
        lines.sort_unstable();
        lines.dedup();
        let mut rows = Vec::with_capacity(lines.len());
        for line in lines {
            let Some(pointer) = creference_registry::resolve_linux(self, &self.image, line)? else {
                continue;
            };
            self.check(
                pointer,
                SHIP_REFIT,
                "native refit production line type mismatch",
            )?;
            if self.field::<u64>(pointer, cproduction_line::REFERENCE_TYPE)? != line {
                return Err("native refit production line identity mismatch");
            }
            rows.push(NavalRefitProgressRow {
                line,
                progress_raw: self.field(pointer, cproduction_line::PRODUCED)?,
            });
        }
        Ok(TableRows::NavalRefitProgress(rows))
    }

    fn repair_tasks(&self, tasks: &[(u64, usize)], provinces: Array) -> Result<[TableRows; 3]> {
        let mut rows = Vec::with_capacity(tasks.len());
        let mut composition = Vec::new();
        let mut children = Vec::new();
        let mut handles = Vec::new();
        for &(task_force, pointer) in tasks {
            let task = Task::read(self, pointer)?;
            let variant = |offset| match task.pointer(offset)? {
                0 => Ok(0),
                pointer => self.variant(pointer),
            };
            let repair_target = match task.pointer(task::REPAIR_TARGET)? {
                0 => 0,
                pointer => self.province_id(pointer, provinces)?,
            };
            rows.push(NavalRepairTaskForceRow {
                task_force,
                repair_mode: task.field(management::REPAIR_MODE)?,
                repair_split: task.field(management::REPAIR_SPLIT)?,
                repair_target,
                auto_reinforcement: task.field(management::AUTO_REINFORCEMENT)?,
                refit_variant: variant(management::REFIT_VARIANT)?,
                refit_after_repair: variant(management::REFIT_AFTER_REPAIR)?,
                composition_token: task.field(management::COMPOSITION_TOKEN)?,
                merge_after_repair: task.field(management::MERGE_AFTER_REPAIR)?,
            });
            management::repair_children(self, pointer + management::REPAIR_CHILDREN, &mut handles)?;
            children.extend(handles.iter().enumerate().map(|(ordinal, &child)| {
                NavalRepairChildRow {
                    task_force,
                    ordinal: ordinal as u32,
                    child,
                }
            }));
            if task.pointer(management::COMPOSITION)? != self.site(REQUIREMENTS)? {
                return Err("native task force requirements type mismatch");
            }
            for (kind, offset) in [(0, management::REQUIREMENTS), (1, management::FULFILLMENT)] {
                if task.pointer(offset)? != self.site(COMPOSITION)? {
                    return Err("native task force composition type mismatch");
                }
                let array = Array::from_header(
                    task.field(offset + management::COMPOSITION_ENTRIES)?,
                    management::COMPOSITION_ENTRY_BYTES,
                )
                .ok_or("invalid native task force composition")?;
                for ordinal in 0..array.count {
                    let entry = array
                        .element(ordinal, management::COMPOSITION_ENTRY_BYTES)
                        .ok_or("invalid native task force composition index")?;
                    let fields =
                        Block::<{ management::COMPOSITION_ENTRY_BYTES }>::read(self, entry)?;
                    composition.push(NavalTaskForceCompositionRow {
                        task_force,
                        kind,
                        ordinal,
                        sub_unit: fields.field(0)?,
                        role: fields.field(4)?,
                        definition: fields.field(8)?,
                        amount: fields.field(12)?,
                    });
                }
            }
        }
        Ok([
            TableRows::NavalRepairTaskForces(rows),
            TableRows::NavalTaskForceComposition(composition),
            TableRows::NavalRepairChildren(children),
        ])
    }
}
