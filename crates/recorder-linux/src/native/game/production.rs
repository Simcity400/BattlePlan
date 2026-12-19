mod bonuses;
pub(in crate::native) mod deliveries;
mod deployment;
mod licenses;
mod subunits;
mod upgrades;

use super::{
    Block, Country, Game, Result, Snapshot,
    equipment::{EQUIPMENT_TYPE, entries},
    modifiers::COUNTRY_MODIFIERS,
};
use engine_executable::modifier_keys;
use engine_native::cproduction_status::{self as status, FactoryRow, equipment_line as line};
use engine_native_memory::cpdx_array::Array;
use engine_native_parts::cproduction_line;
use engine_production::production_modifiers::Context;
use engine_sites::Rva;
use replay_data::{
    cadence,
    rows::{
        CivilianFactorySinks, ProductionLineModifiersRow, ProductionLineRow, TableId, TableRows,
        printed_tree,
    },
};

pub(super) const MILITARY: Rva = Rva(0x449afd0);
pub(super) const NAVAL: Rva = Rva(0x449b150);
pub(super) const SHIP_REFIT: Rva = Rva(0x43b06f8);
pub(super) const RAILWAY_GUN: Rva = Rva(0x449b2d0);
const MAX_MILITARY: (Rva, Rva) = (Rva(0x45a83f0), Rva(0x4444510));
const MAX_RAILWAY_GUN: (Rva, Rva) = (Rva(0x45a8410), Rva(0x4444580));
const MAX_NAVAL: (Rva, Rva) = (Rva(0x45a83b0), Rva(0x4444430));
const MAX_CONVOY: (Rva, Rva) = (Rva(0x45a83c0), Rva(0x4444468));
const MAX_HARBOR: (Rva, Rva) = (Rva(0x45a83d0), Rva(0x44444a0));
const MAX_CAPITAL: (Rva, Rva) = (Rva(0x45a83e0), Rva(0x44444d8));

const ACTIVE_FACTORIES: usize = 0x14;
const DEFINITION: usize = 0x3f8;
const CLASSIFIER_FLAGS: usize = 0x410;
const ARCHETYPE: usize = 0x538;
const MILITARY_LIMIT: usize = 0x5f8;
const NAVAL_LIMIT: usize = 0x600;
type Line = Block<{ line::CONVERSION + 1 }>;

impl Game {
    pub(super) fn factory_sinks(
        &self,
        country: Country,
        manager: usize,
        row: &FactoryRow,
    ) -> CivilianFactorySinks {
        let mut sinks = CivilianFactorySinks::default();
        if row.special_projects > 0 {
            let sources = self
                .modifier_trees(
                    country.pointer + COUNTRY_MODIFIERS,
                    [modifier_keys::CIVILIAN_FACTORY_USE],
                )
                .and_then(|[nodes]| {
                    printed_tree(&nodes).map_err(|_| "invalid native national project tree")
                });
            match sources {
                Ok(nodes) => sinks.projects = nodes,
                Err(reason) => sinks.projects_failure = reason.as_bytes().to_vec(),
            }
        }
        if row.civilian.used > 0 {
            match self.construction_factory_use(manager) {
                Ok(lines) => sinks.construction = lines,
                Err(reason) => sinks.construction_failure = reason.as_bytes().to_vec(),
            }
        }
        sinks
    }

    pub(super) fn production(
        &self,
        sources: &[(u32, usize)],
        hour: i32,
        full: bool,
        snapshot: &mut Snapshot,
    ) {
        self.deployments(sources, hour, full, snapshot);
        self.subunits(sources, hour, full, snapshot);
        snapshot.scheduled(TableId::ProductionLicenses, hour, full, || {
            self.licenses(sources)
        });
        snapshot.scheduled(TableId::ProductionLicenseRecords, hour, full, || {
            self.license_records(sources)
        });
        let context = if cadence::should_walk(TableId::ProductionLineModifiers, hour, full) {
            self.production_context()
        } else {
            Err(cadence::SKIPPED_REASON)
        };
        snapshot.scheduled(TableId::CountryProductionModifiers, hour, full, || {
            self.production_countries(sources, &context?)
        });
        let mut modifiers = Vec::new();
        let lines = if cadence::should_walk(TableId::ProductionLines, hour, full) {
            self.production_lines(
                sources,
                context.as_ref().map_err(|&reason| reason),
                &mut modifiers,
            )
        } else {
            Err(cadence::SKIPPED_REASON)
        };
        let result = lines.as_ref().map(|_| ()).map_err(|&reason| reason);
        snapshot.record(TableId::ProductionLines, lines);
        snapshot.scheduled(TableId::ProductionLineModifiers, hour, full, || {
            result?;
            let mut rows = modifiers.into_iter().collect::<Result<Vec<_>>>()?;
            rows.sort_unstable_by_key(|row| row.line);
            Ok(TableRows::ProductionLineModifiers(rows))
        });
    }

    fn factory_limit(&self, variant: usize, kind: u8) -> Result<i32> {
        let limit = |(value, registry)| {
            self.scalar_define(value, registry)
                .ok_or("native factory limit registration mismatch")
        };
        if kind == line::KIND_RAILWAY_GUN {
            return limit(MAX_RAILWAY_GUN);
        }
        let offset = if kind == line::KIND_MILITARY {
            MILITARY_LIMIT
        } else {
            NAVAL_LIMIT
        };
        let mut equipment = self.pointer(variant, DEFINITION)?;
        for archetype in [false, true] {
            self.check(
                equipment,
                EQUIPMENT_TYPE,
                "native production equipment type mismatch",
            )?;
            let limit = Block::<8>(self.field(equipment, offset)?);
            if limit.0[4] != 0 {
                return limit.field(0);
            }
            if !archetype {
                equipment = self.pointer(equipment, ARCHETYPE)?;
            }
        }
        let define = if kind == line::KIND_MILITARY {
            MAX_MILITARY
        } else {
            let flags = self.field(variant, CLASSIFIER_FLAGS)?;
            line::naval_limit(flags, MAX_CONVOY, MAX_HARBOR, MAX_NAVAL, MAX_CAPITAL)
        };
        limit(define)
    }

    fn production_lines(
        &self,
        sources: &[(u32, usize)],
        context: Result<&Context>,
        modifiers: &mut Vec<Result<ProductionLineModifiersRow>>,
    ) -> Result<TableRows> {
        let classes = [
            (self.site(MILITARY)?, line::KIND_MILITARY),
            (self.site(NAVAL)?, line::KIND_NAVAL),
            (self.site(SHIP_REFIT)?, line::KIND_SHIP_REFIT),
            (self.site(RAILWAY_GUN)?, line::KIND_RAILWAY_GUN),
        ];
        let mut rows = Vec::new();
        for &(country, status) in sources {
            for pointer in self.pointers(status, status::LINES)? {
                let body = Line::read(self, pointer)?;
                let class = body.pointer(0)?;
                let &(_, kind) = classes
                    .iter()
                    .find(|&&(expected, _)| class == expected)
                    .ok_or("unsupported native equipment production line type")?;
                let handle = body.field(cproduction_line::REFERENCE_TYPE)?;
                if handle == 0 || body.pointer(cproduction_line::PRODUCTION_STATUS)? != status {
                    return Err("native production line identity or owner mismatch");
                }
                let design = body.pointer(line::EQUIPMENT_VARIANT)?;
                let variant = self.variant(design)?;
                let max_factories = self.factory_limit(design, kind)?;
                let active_factories = body.field::<i32>(ACTIVE_FACTORIES)?;
                let header = body.field(line::FACTORY_EFFICIENCIES)?;
                let count = active_factories.min(max_factories);
                let sum = line::efficiency_sum(self, header, count)?;
                let row = ProductionLineRow {
                    handle,
                    country,
                    kind,
                    variant,
                    max_factories,
                    active_factories,
                    efficiency_raw: line::efficiency_average(sum, count),
                    requested_factories: body.field(line::REQUESTED_FACTORIES)?,
                    mio: body.field(line::INDUSTRIAL_ORGANISATION_CID)?,
                    cost_raw: body.field(cproduction_line::COST)?,
                    speed_raw: body.field(cproduction_line::SPEED)?,
                    priority: body.field(cproduction_line::PRIORITY)?,
                    amount: body.field(cproduction_line::AMOUNT)?,
                    produced_raw: Default::default(),
                };
                modifiers.push(context.and_then(|context| {
                    let factory_array = Array::from_header(header, 8)
                        .ok_or("invalid native factory efficiencies")?;
                    let efficiencies =
                        entries::<8, _>(self, factory_array, |value| value.field::<i64>(0))?;
                    self.line_modifiers(context, &row, &body, design, efficiencies)
                }));
                rows.push(row);
            }
        }
        rows.sort_unstable_by_key(|row| row.handle);
        if rows.windows(2).any(|pair| pair[0].handle == pair[1].handle) {
            return Err("duplicate native production line handle");
        }
        Ok(TableRows::ProductionLines(rows))
    }
}
