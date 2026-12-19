mod grants;
mod modifiers;
mod sharing;

use super::{Block, Clock, Game, Result, Snapshot};
use engine_native_memory::{country_identity::Country, cpdx_array::Array};
use engine_research::{cresearch_slot as slot, ctechnology as tech, ctechnology_status as status};
use engine_sites::Rva;
use rayon::prelude::*;
use replay_data::cadence::{self, slice_active};
use replay_data::rows::{
    CountryRow, Recorded, ResearchAppliedBonusRow, ResearchInputRow, ResearchModifierRow,
    ResearchSlotRow, ResearchTechnologyRow, ReservedCountryIntelSample, SliceReadRow, TableId,
    TableRows, TechnologyDefinitionRow,
};
use std::collections::HashMap;
use std::sync::Arc;

const STATUS: Rva = Rva(0x43bb6c0);
const SLOT: Rva = Rva(0x43bb660);
const TECHNOLOGY: Rva = Rva(0x43bb5c0);
const TEMPLATE: Rva = Rva(0x43bbea0);
const BASE_COST_SCALE: (Rva, Rva) = (Rva(0x45a8940), Rva(0x44457a8));
const BASE_COST_DEBUG: Rva = Rva(0x45a17c1);
const APPLIED_SPEED_BONUS: usize = 0x1e8;
const COUNTRY_STATUS: usize = 0xf38;
const AHEAD_REDUCTION_YEARS: usize = 0x1e0;
const APPLIED_BONUS_IDS: usize = 0x1f0;
const TEMPLATE_ID: usize = 0x08;
const DATABASE_INDEX: usize = 0x30;
const HANDLE: usize = 0x34;
const YEAR: usize = 0x3c8;
const MAX_LEVEL: usize = 0x3cc;
const RESEARCH_COST: usize = 0x3d0;
const INSTANCE_SIZE: usize = APPLIED_BONUS_IDS + 16;

#[derive(Default)]
pub(in crate::native) struct ResearchHistory {
    pub(super) shared_counter: Option<u32>,
    pub(super) lexical_max: Option<u32>,
    research: Vec<Arc<Research>>,
    pub(super) projects: Vec<Arc<super::projects::Pool>>,
    pub(super) designs: Option<super::equipment::DesignBaseline>,
    pub(super) division_mark: Option<super::equipment::DivisionMark>,
    pub(super) intel_sample: Recorded<Option<ReservedCountryIntelSample>>,
    pub(super) intel: super::intel::History,
    pub(super) feed: super::feed::History,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Cost {
    scale: i64,
    debug: u8,
}

#[derive(PartialEq, Eq)]
struct ResearchStatus {
    cost: Result<Cost>,
    country: Country,
    owner: usize,
    level: i32,
    roster: Array,
    next_grant: i32,
    speed_grants: Result<Array>,
    cost_grants: Result<Array>,
    sharing_groups: Result<Vec<usize>>,
    researched: Vec<usize>,
    slots: Vec<[u8; slot::INDEX + 4]>,
}

struct ActiveSlot {
    index: u32,
    handle: u32,
    database_index: i32,
    pointer: usize,
    template: usize,
    bonus_count: u32,
}

struct Research {
    status: ResearchStatus,
    hour: i32,
    technologies: Vec<(usize, ResearchTechnologyRow)>,
    slots: Vec<ResearchSlotRow>,
    inputs: Result<Vec<ResearchInputRow>>,
    bonuses: Result<Vec<ResearchAppliedBonusRow>>,
    modifiers: Result<Vec<ResearchModifierRow>>,
}

fn record_slice<T: Clone>(
    snapshot: &mut Snapshot,
    results: &[Arc<Research>],
    table: TableId,
    values: impl Fn(&Research) -> &Result<Vec<T>>,
    rows: impl FnOnce(Vec<T>) -> TableRows,
) {
    let output = results.iter().try_fold(Vec::new(), |mut output, result| {
        output.extend_from_slice(values(result).as_ref().map_err(|&reason| reason)?);
        Ok(output)
    });
    if output.is_ok() {
        snapshot
            .reads
            .extend(results.iter().map(|result| SliceReadRow {
                table: table.index() as u32,
                owner: result.status.country.id,
                sample_hour: result.hour,
            }));
    }
    snapshot.record(table, output.map(rows));
}

impl Game {
    pub(super) fn research_define(&self, (value, registry): (Rva, Rva)) -> Result<i64> {
        let address = self.site(value)?;
        self.check(
            address + 8,
            registry,
            "native research define registration mismatch",
        )?;
        self.field(address, 0)
    }

    pub(super) fn research(
        &self,
        roster: &[Country],
        links: Array,
        countries: &mut [CountryRow],
        clock: &Clock,
        previous: Option<&ResearchHistory>,
        snapshot: &mut Snapshot,
    ) {
        let hour = clock.row.hour;
        let cost = self.research_cost();
        let sharing = sharing::Roster::read(self, roster, links);
        let sharing = sharing.as_ref().map_err(|&reason| reason);
        let groups = if cadence::should_walk(TableId::TechSharingGroups, hour, previous.is_none()) {
            sharing::tables(self, clock.state, sharing)
        } else {
            Err(cadence::SKIPPED_REASON)
        };
        snapshot.group(
            [TableId::TechSharingGroups, TableId::TechSharingMembers],
            groups,
        );
        let results: Result<Vec<_>> = roster
            .par_iter()
            .enumerate()
            .map(|(index, &country)| {
                let status = self.research_status(country, cost)?;
                if !slice_active(country.id, hour, false)
                    && let Some(last) = previous.and_then(|history| history.research.get(index))
                    && last.status == status
                    && last.inputs.is_ok()
                    && last.bonuses.is_ok()
                    && last.modifiers.is_ok()
                {
                    return Ok(Arc::clone(last));
                }
                self.country_research(status, hour, sharing).map(Arc::new)
            })
            .collect();
        let tables = results.and_then(|results| {
            let tables = self.research_tables(&results)?;
            for (country, result) in countries.iter_mut().zip(&results) {
                country.border_land_doctrine_level = Recorded::Value(Some(result.status.level));
                snapshot.reads.push(SliceReadRow {
                    table: TableId::ResearchTechnologies.index() as u32,
                    owner: country.id,
                    sample_hour: result.hour,
                });
            }
            record_slice(
                snapshot,
                &results,
                TableId::ResearchInputs,
                |r| &r.inputs,
                TableRows::ResearchInputs,
            );
            record_slice(
                snapshot,
                &results,
                TableId::ResearchAppliedBonuses,
                |r| &r.bonuses,
                TableRows::ResearchAppliedBonuses,
            );
            record_slice(
                snapshot,
                &results,
                TableId::ResearchModifiers,
                |r| &r.modifiers,
                TableRows::ResearchModifiers,
            );
            snapshot.research.research = results;
            Ok(tables)
        });
        if let Err(reason) = tables {
            for table in [
                TableId::ResearchInputs,
                TableId::ResearchAppliedBonuses,
                TableId::ResearchModifiers,
            ] {
                snapshot.record(table, Err(reason));
            }
        }
        snapshot.group(
            [
                TableId::ResearchTechnologies,
                TableId::ResearchSlots,
                TableId::TechnologyDefinitions,
            ],
            tables,
        );
    }

    fn research_cost(&self) -> Result<Cost> {
        let debug = self.field::<u8>(self.site(BASE_COST_DEBUG)?, 0)?;
        if debug > 1 {
            return Err("invalid native research cost debug flag");
        }
        Ok(Cost {
            debug,
            scale: self.research_define(BASE_COST_SCALE)?,
        })
    }

    fn technology_definition(
        &self,
        pointer: usize,
        database_index: i32,
    ) -> Result<TechnologyDefinitionRow> {
        let body = Block::<{ RESEARCH_COST + 8 }>::read(self, pointer)?;
        if body.pointer(0)? != self.site(TEMPLATE)?
            || body.field::<i32>(DATABASE_INDEX)? != database_index
        {
            return Err("native technology template type or index mismatch");
        }
        let id = body.text(self, pointer, TEMPLATE_ID)?;
        if id.is_empty() {
            return Err("empty native technology id");
        }
        Ok(TechnologyDefinitionRow {
            database_index,
            technology_handle: body.field(HANDLE)?,
            year: body.field(YEAR)?,
            max_level: body.field(MAX_LEVEL)?,
            research_cost_raw: body.field(RESEARCH_COST)?,
            id,
        })
    }

    fn research_input(
        &self,
        slot: &ResearchSlotRow,
        cost: Cost,
        selected: usize,
        assigned: Option<&(usize, ResearchTechnologyRow)>,
    ) -> Result<ResearchInputRow> {
        let mut input = ResearchInputRow {
            country: slot.country,
            index: slot.index,
            technology_handle: slot.technology_handle,
            technology_present: slot.technology_present,
            database_index: slot.database_index,
            cost_scale_raw: cost.scale,
            cost_debug: cost.debug,
            research_speed_raw: slot.research_speed_raw,
            banked_days_raw: slot.banked_days_raw,
            applied_days_raw: slot.applied_days_raw,
            ..Default::default()
        };
        if let Some((template, technology)) = assigned {
            let definition = self.technology_definition(*template, technology.database_index)?;
            if definition.technology_handle != slot.technology_handle {
                return Err("native slot and technology template disagree");
            }
            input.token = definition.id;
            input.classifier = technology.classifier;
            input.level = technology.level;
            input.progress_raw = technology.progress_raw;
            input.cost_raw = definition.research_cost_raw;
            input.ahead_reduction_raw = technology.ahead_reduction_years_raw;
            input.speed_bonus_raw = self.field(selected, APPLIED_SPEED_BONUS)?;
            input.bonus_count = technology.applied_bonus_count as u32;
        }
        Ok(input)
    }

    fn research_status(&self, country: Country, cost: Result<Cost>) -> Result<ResearchStatus> {
        let owner = self.pointer(country.pointer, COUNTRY_STATUS)?;
        let body = Block::<{ status::LAND_DOCTRINE_LEVEL + 4 }>::read(self, owner)?;
        if body.pointer(0)? != self.site(STATUS)?
            || body.pointer(status::COUNTRY)? != country.pointer
        {
            return Err("native technology status owner mismatch");
        }
        let array = |offset| {
            Array::from_header(body.field(offset)?, 8).ok_or("invalid native research roster")
        };
        let mut slots = Vec::new();
        let mut needs_sharing = self.sharing_roster;
        for pointer in self.read_slots(array(status::RESEARCH_SLOTS_DATA)?)? {
            let slot = Block::<{ slot::INDEX + 4 }>::read(self, pointer)?;
            needs_sharing |= slot.pointer(slot::TECHNOLOGY)? != 0;
            slots.push(slot.0);
        }
        Ok(ResearchStatus {
            cost,
            country,
            owner,
            level: body.field(status::LAND_DOCTRINE_LEVEL)?,
            roster: array(status::TECHNOLOGIES_DATA)?,
            next_grant: body.field(status::NEXT_BONUS_ID)?,
            speed_grants: array(status::LIMITED_BONUSES),
            cost_grants: array(status::COST_REDUCTIONS),
            sharing_groups: if needs_sharing {
                array(sharing::ROSTER).and_then(|groups| self.read_slots(groups))
            } else {
                Ok(Vec::new())
            },
            researched: self.read_slots(array(status::RESEARCHED_DATA)?)?,
            slots,
        })
    }

    fn country_research(
        &self,
        status: ResearchStatus,
        hour: i32,
        sharing: Result<&sharing::Roster>,
    ) -> Result<Research> {
        let country = status.country;
        let owner = status.owner;
        let roster = self.read_slots(status.roster)?;
        let mut technologies = Vec::with_capacity(roster.len());
        let mut instances = HashMap::with_capacity(roster.len());
        let expected = self.site(TECHNOLOGY)?;
        super::read_blocks::<INSTANCE_SIZE>(self.pid, &roster, |index, pointer, body| {
            if body.pointer(0)? != expected || body.pointer(tech::STATUS)? != owner {
                return Err("native technology instance type or owner mismatch");
            }
            let bonuses = Array::from_header(body.field(APPLIED_BONUS_IDS)?, 4)
                .ok_or("invalid native research bonus roster")?;
            let row = ResearchTechnologyRow {
                country: country.id,
                database_index: i32::try_from(index + 1)
                    .map_err(|_| "native technology index overflow")?,
                technology_handle: body.field(tech::DEFINITION_INDEX)?,
                classifier: body.field(tech::CLASSIFIER)?,
                level: body.field(tech::LEVEL)?,
                researched: 0,
                progress_raw: body.field(tech::LIVE_PROGRESS)?,
                ahead_reduction_years_raw: body.field(AHEAD_REDUCTION_YEARS)?,
                applied_bonus_count: bonuses.count as i32,
            };
            if instances.insert(pointer, technologies.len()).is_some() {
                return Err("duplicate native technology instance");
            }
            technologies.push((body.pointer(tech::TEMPLATE)?, row));
            Ok(())
        })?;
        let mut previous = None;
        for pointer in &status.researched {
            let &index = instances
                .get(pointer)
                .ok_or("researched technology outside native roster")?;
            let row = &mut technologies[index].1;
            if previous.is_some_and(|last| last >= row.technology_handle as i32) {
                return Err("native researched technology roster is out of order");
            }
            previous = Some(row.technology_handle as i32);
            row.researched = 1;
        }
        let mut slots = Vec::new();
        let mut active = Vec::new();
        let mut inputs = status.cost.map(|_| Vec::with_capacity(status.slots.len()));
        for &bytes in &status.slots {
            let body = Block(bytes);
            if body.pointer(0)? != self.site(SLOT)? || body.pointer(slot::STATUS)? != owner {
                return Err("native research slot type or owner mismatch");
            }
            let selected = body.pointer(slot::TECHNOLOGY)?;
            let handle = body.field(slot::TECHNOLOGY_HANDLE)?;
            let assigned = if selected == 0 {
                if handle != engine_sites::proven(engine_sites::FixedToken::IdleResearch)? {
                    return Err("native empty research slot has an active handle");
                }
                None
            } else {
                let &index = instances
                    .get(&selected)
                    .ok_or("research slot points outside native roster")?;
                let row = &technologies[index].1;
                if handle != row.technology_handle {
                    return Err("native research slot handle mismatch");
                }
                active.push(ActiveSlot {
                    index: body.field(slot::INDEX)?,
                    handle,
                    database_index: row.database_index,
                    pointer: selected,
                    template: technologies[index].0,
                    bonus_count: row.applied_bonus_count as u32,
                });
                Some(&technologies[index])
            };
            let slot = ResearchSlotRow {
                country: country.id,
                index: body.field(slot::INDEX)?,
                technology_handle: handle,
                technology_present: u8::from(selected != 0),
                database_index: Recorded::Value(assigned.map_or(0, |(_, row)| row.database_index)),
                research_speed_raw: body.field(slot::RESEARCH_SPEED)?,
                banked_days_raw: body.field(slot::BANKED_DAYS)?,
                applied_days_raw: body.field(slot::APPLIED_DAYS)?,
            };
            inputs = inputs.and_then(|mut rows| {
                rows.push(self.research_input(&slot, status.cost?, selected, assigned)?);
                Ok(rows)
            });
            slots.push(slot);
        }
        if let Ok(rows) = &mut inputs {
            rows.sort_unstable_by_key(|row| row.index);
        }
        slots.sort_unstable_by_key(|row| row.index);
        if slots
            .iter()
            .enumerate()
            .any(|(index, row)| index != row.index as usize)
        {
            return Err("native research slot indices disagree with roster");
        }
        active.sort_unstable_by_key(|slot| slot.index);
        let inventory = grants::read(self, &status);
        let inventory = inventory.as_deref().map_err(|&reason| reason);
        let bonuses = grants::applied(self, country.id, &active, inventory);
        let modifiers = inventory
            .and_then(|grants| modifiers::capture(self, &status, &active, grants, sharing));
        Ok(Research {
            status,
            hour,
            technologies,
            slots,
            inputs,
            bonuses,
            modifiers,
        })
    }

    fn research_tables(&self, results: &[Arc<Research>]) -> Result<[TableRows; 3]> {
        let count = results
            .iter()
            .map(|r| r.status.roster.count)
            .max()
            .unwrap_or_default();
        let mut definitions = vec![None; count as usize];
        let mut slots = Vec::new();
        let mut technologies =
            Vec::with_capacity(results.iter().map(|r| r.technologies.len()).sum());
        for result in results {
            slots.extend_from_slice(&result.slots);
            for &(pointer, ref row) in &result.technologies {
                let entry = &mut definitions[row.database_index as usize - 1];
                let definition = match entry {
                    Some(existing) => existing,
                    None => entry.insert((
                        pointer,
                        self.technology_definition(pointer, row.database_index)?,
                    )),
                };
                if definition.0 != pointer
                    || definition.1.technology_handle != row.technology_handle
                {
                    return Err("native technology and definition disagree");
                }
                technologies.push(row.clone());
            }
        }
        Ok([
            TableRows::ResearchTechnologies(technologies),
            TableRows::ResearchSlots(slots),
            TableRows::TechnologyDefinitions(
                definitions
                    .into_iter()
                    .flatten()
                    .map(|(_, row)| row)
                    .collect(),
            ),
        ])
    }
}
