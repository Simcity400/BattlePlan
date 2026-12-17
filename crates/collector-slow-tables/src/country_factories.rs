use crate::{clock::qpc, table_capture::CaptureRows, table_conversion::table_iter};
use engine_native::{ccountry, cproduction_status as native};
use engine_native_memory::{Memory, walk::Outcome};
use engine_production::cbuilding_production_line as construction;
use replay_data::{
    cadence::SKIPPED_REASON,
    cadence::should_walk,
    rows::{CivilianFactorySinks, ConstructionFactoryUse, CountryFactoriesRow, TableId, tables},
    value::Value,
};
use replay_frame::frame::TableView;
use std::cell::Cell;

pub const N: usize = 1;
pub const TABLES: [TableId; N] = [TableId::CountryFactories];

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Capacities {
    rows: usize,
}

collector_primitives::capacity_max!(Capacities { rows });
impl Capacities {
    pub fn raise_for_countries(&mut self, slots: usize) {
        crate::country_scale::raise(&mut self.rows, crate::country_scale::rows(slots, 1));
    }
}

pub struct Captured {
    rows: CaptureRows<native::FactoryRow>,
    sinks: Vec<CivilianFactorySinks>,
    lines: Vec<construction::FactoryUse>,
}

impl Captured {
    pub fn fail_capture(&mut self, hour: i32, force_full: bool, reason: &'static str) {
        self.rows
            .fail(super::failed_capture(TABLES[0], hour, force_full, reason));
    }
    pub fn vacant() -> Self {
        Self::with_capacities(&Capacities { rows: 0 })
    }
    pub fn with_capacities(capacity: &Capacities) -> Self {
        let mut sinks = Vec::new();
        crate::table_capture::grow_vec(&mut sinks, capacity.rows);
        Self {
            rows: CaptureRows::new(capacity.rows),
            sinks,
            lines: Vec::new(),
        }
    }
    pub fn reset(&mut self) {
        self.rows.reset();
    }
    pub fn allocated_bytes(&self) -> usize {
        self.rows.allocated_bytes()
            + self.sinks.capacity() * size_of::<CivilianFactorySinks>()
            + self.lines.capacity() * size_of::<construction::FactoryUse>()
    }
    pub fn grow(&mut self, capacity: &mut Capacities) {
        self.rows.grow(&mut capacity.rows);
        crate::table_capture::grow_vec(&mut self.sinks, capacity.rows);
    }
    pub fn capture(
        &mut self,
        memory: &impl Memory,
        base: usize,
        game_state: usize,
        hour: i32,
        force_full: bool,
    ) -> [u64; N] {
        self.reset();
        if !should_walk(TABLES[0], hour, force_full) {
            self.rows.outcome = Outcome::Unavailable {
                reason: SKIPPED_REASON,
            };
            return [0];
        }
        let _reads = crate::read_accounting::table(TABLES[0]);
        let started = qpc();
        self.rows.outcome =
            native::walk_factories(memory, base, game_state, &mut self.rows.rows);
        if let Err(reason) = self.read_sinks(memory, base, game_state) {
            self.rows.fail(Outcome::Unavailable { reason });
        }
        [qpc().saturating_sub(started).max(0) as u64]
    }

    fn read_sinks(
        &mut self,
        memory: &impl Memory,
        base: usize,
        game_state: usize,
    ) -> Result<(), &'static str> {
        let len = self.rows.outcome.len();
        if self.sinks.len() < len {
            return Err("civilian factory sink buffer is smaller than the factory rows");
        }
        for sinks in &mut self.sinks[..len] {
            sinks.projects.clear();
            sinks.projects_failure.clear();
            sinks.construction.clear();
            sinks.construction_failure.clear();
        }
        let needs = |row: &native::FactoryRow| row.special_projects > 0 || row.civilian.used > 0;
        if !self.rows.rows[..len].iter().any(needs) {
            return Ok(());
        }
        let countries = ccountry::Reader::new(memory, base, game_state)?;
        let mut next = 0;
        for slot in 1..countries.count() {
            if next == len {
                break;
            }
            let Some(country) = countries.at(slot)? else {
                continue;
            };
            let row = self.rows.rows[next];
            if row.country != country.id {
                continue;
            }
            let sinks = &mut self.sinks[next];
            next += 1;
            if row.special_projects > 0 {
                match project_sources(memory, base, country.pointer) {
                    Ok(nodes) => sinks.projects = nodes,
                    Err(reason) => failure(&mut sinks.projects_failure, reason)?,
                }
            }
            if row.civilian.used > 0 {
                let read = native::manager(memory, base, country).and_then(|manager| {
                    construction::factory_use(memory, base, manager, &mut self.lines)
                });
                match read {
                    Ok(()) => {
                        engine_allocation::reserve(&mut sinks.construction, self.lines.len())
                            .map_err(|_| "construction factory allocation failed")?;
                        sinks.construction.extend(self.lines.iter().map(|line| {
                            ConstructionFactoryUse {
                                kind: line.kind,
                                building_type: line.building_type,
                                repairing: line.repairing,
                                factories: line.factories,
                            }
                        }));
                    }
                    Err(reason) => failure(&mut sinks.construction_failure, reason)?,
                }
            }
        }
        if next < len {
            return Err("factory rows do not follow the country table's order");
        }
        Ok(())
    }
    pub fn outcomes(&self) -> [Outcome; N] {
        [self.rows.outcome]
    }
    pub fn tables(&self) -> [TableView; N] {
        let len = self.rows.outcome.len();
        let (Some(rows), Some(sinks)) = (self.rows.rows.get(..len), self.sinks.get(..len)) else {
            return [crate::table_conversion::unavailable(
                "walker row count exceeds allocated buffer",
            )];
        };
        let copy_failed = Cell::new(false);
        let view = table_iter::<tables::CountryFactories, _>(
            self.rows.outcome,
            rows.iter().zip(sinks),
            |(row, sinks)| CountryFactoriesRow {
                country: row.country,
                military_levels: row.military.levels,
                military_total_raw: row.military.total_raw,
                military_controlled_raw: row.military.controlled_raw,
                military_owned_raw: row.military.owned_raw,
                military_damaged_raw: row.military.damaged_raw,
                military_used: row.military.used,
                military_unavailable: row.military.unavailable,
                military_from_subjects: row.military.from_subjects,
                military_to_overlord: row.military.to_overlord,
                military_from_others: row.military.from_others,
                military_to_others: row.military.to_others,
                naval_levels: row.naval.levels,
                naval_total_raw: row.naval.total_raw,
                naval_controlled_raw: row.naval.controlled_raw,
                naval_owned_raw: row.naval.owned_raw,
                naval_damaged_raw: row.naval.damaged_raw,
                naval_used: row.naval.used,
                naval_unavailable: row.naval.unavailable,
                naval_from_subjects: row.naval.from_subjects,
                naval_to_overlord: row.naval.to_overlord,
                naval_from_others: row.naval.from_others,
                naval_to_others: row.naval.to_others,
                civilian_levels: row.civilian.levels,
                civilian_total_raw: row.civilian.total_raw,
                civilian_controlled_raw: row.civilian.controlled_raw,
                civilian_owned_raw: row.civilian.owned_raw,
                civilian_damaged_raw: row.civilian.damaged_raw,
                civilian_used: row.civilian.used,
                civilian_unavailable: row.civilian.unavailable,
                civilian_from_subjects: row.civilian.from_subjects,
                civilian_to_overlord: row.civilian.to_overlord,
                civilian_from_others: row.civilian.from_others,
                civilian_to_others: row.civilian.to_others,
                civilian_license_exports: row.civilian_license_exports,
                civilian_trade_exports: row.civilian_trade_exports,
                consumer_goods: row.consumer_goods,
                special_projects: row.special_projects,
                license_imports: row.license_imports,
                trade_imports: row.trade_imports,
                contract_payments: row.contract_payments,
                sinks: sinks.try_clone().unwrap_or_else(|_| {
                    copy_failed.set(true);
                    CivilianFactorySinks::default()
                }),
            },
        );
        if copy_failed.get() {
            return [crate::table_conversion::unavailable(
                "civilian factory sink copy allocation failed",
            )];
        }
        [view]
    }
}

fn project_sources(
    memory: &impl Memory,
    base: usize,
    country: usize,
) -> Result<Vec<replay_data::rows::ModifierBreakdownNode>, &'static str> {
    let root = country
        .checked_add(engine_native_memory::country_identity::MODIFIER_ACCUMULATOR)
        .ok_or("country modifier accumulator address overflow")?;
    let nodes = engine_native_politics::modifier_breakdown::printed_nodes(
        memory,
        base,
        root,
        engine_executable::modifier_keys::CIVILIAN_FACTORY_USE,
    )?;
    replay_data::rows::printed_tree(&nodes).map_err(|_| "national project sources do not form a tree")
}

fn failure(output: &mut Vec<u8>, reason: &'static str) -> Result<(), &'static str> {
    engine_allocation::reserve(output, reason.len())
        .map_err(|_| "civilian factory sink failure allocation failed")?;
    output.extend_from_slice(reason.as_bytes());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_native_memory::memory::SliceMemory;
    use replay_data::rows::TableRows;

    #[test]
    fn unreadable_census_is_unavailable_and_rows_keep_each_group_apart() {
        let memory = SliceMemory {
            base: 0,
            bytes: &[],
        };
        let mut capture = Captured::with_capacities(&Capacities { rows: 1 });
        capture.capture(&memory, 0, 0, 0, true);
        assert!(matches!(capture.tables()[0], TableView::Unavailable { .. }));
        capture.reset();
        let group = |base: i32| native::FactoryGroup {
            levels: base,
            total_raw: i64::from(base) * 100_000 + 1,
            controlled_raw: i64::MIN,
            owned_raw: i64::MAX,
            damaged_raw: -1,
            used: base + 1,
            unavailable: base + 2,
            from_subjects: base + 3,
            to_overlord: base + 4,
            from_others: base + 5,
            to_others: base + 6,
        };
        capture.rows.rows[0] = native::FactoryRow {
            country: 17,
            military: group(10),
            naval: group(20),
            civilian: group(30),
            civilian_license_exports: 41,
            civilian_trade_exports: 42,
            consumer_goods: 43,
            special_projects: 44,
            license_imports: 45,
            trade_imports: 46,
            contract_payments: i32::MIN,
        };
        capture.rows.outcome = Outcome::Rows { len: 1 };
        let sinks = CivilianFactorySinks {
            projects_failure: b"modifier breakdown null node or ancestor cycle".to_vec(),
            construction: vec![ConstructionFactoryUse { kind: 0, building_type: 7, repairing: true, factories: 15 }],
            ..Default::default()
        };
        capture.sinks[0] = sinks.clone();
        let [TableView::Complete(TableRows::CountryFactories(rows))] = capture.tables() else {
            panic!("complete");
        };
        let row = &rows[0];
        assert_eq!(row.country, 17);
        assert_eq!(
            [row.military_levels, row.naval_levels, row.civilian_levels],
            [10, 20, 30]
        );
        assert_eq!(row.naval_total_raw, 2_000_001);
        assert_eq!(row.civilian_controlled_raw, i64::MIN);
        assert_eq!(row.military_owned_raw, i64::MAX);
        assert_eq!(row.naval_to_others, 26);
        assert_eq!(row.civilian_used, 31);
        assert_eq!(
            [row.civilian_license_exports, row.civilian_trade_exports],
            [41, 42]
        );
        assert_eq!(
            [
                row.consumer_goods,
                row.special_projects,
                row.license_imports,
                row.trade_imports,
                row.contract_payments
            ],
            [43, 44, 45, 46, i32::MIN]
        );
        assert_eq!(row.sinks, sinks);
    }

    #[test]
    fn a_skipped_hour_reads_nothing_and_a_failed_job_keeps_its_reason() {
        let memory = SliceMemory {
            base: 0,
            bytes: &[],
        };
        let mut capture = Captured::with_capacities(&Capacities { rows: 1 });
        capture.fail_capture(5, false, "slow acquisition failed");
        assert_eq!(
            capture.outcomes()[0],
            Outcome::Unavailable {
                reason: "slow acquisition failed"
            }
        );
        capture.capture(&memory, 0, 0, 7, false);
        assert!(matches!(
            capture.outcomes()[0],
            Outcome::Unavailable { reason } if reason != SKIPPED_REASON
        ));
    }
}
