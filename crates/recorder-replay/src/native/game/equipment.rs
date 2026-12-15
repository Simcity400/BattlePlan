use super::{Block, Game, Result};
use engine_native::{
    carmy,
    cequipment_variant::pool::{DivisionSource, ITEMS},
    cproduction_status::{self as production, equipment_line as line},
};
use engine_native_memory::Memory;
use engine_native_parts::{cproduction_line, equipment_entry as entry, equipment_variant_identity};
use engine_sites::Rva;
use replay_data::rows::{DivisionEquipmentRow, ProductionLineRow, StockpileRow, TableRows};

const MILITARY: Rva = Rva(0x449afd0);
const NAVAL: Rva = Rva(0x449b150);
const SHIP_REFIT: Rva = Rva(0x43b06f8);
const RAILWAY_GUN: Rva = Rva(0x449b2d0);
pub(super) const EQUIPMENT_POOL: Rva = Rva(0x43a4b78);
pub(super) const EQUIPMENT_VARIANT: Rva = Rva(0x43a4ec0);
pub(super) const EQUIPMENT_TYPE: Rva = Rva(0x43a3530);
const MAX_MILITARY: Rva = Rva(0x45a83f0);
const MAX_RAILWAY_GUN: Rva = Rva(0x45a8410);
const MAX_NAVAL: Rva = Rva(0x45a83b0);
const MAX_CONVOY: Rva = Rva(0x45a83c0);
const MAX_HARBOR: Rva = Rva(0x45a83d0);
const MAX_CAPITAL: Rva = Rva(0x45a83e0);

const ACTIVE_FACTORIES: usize = 0x14;
const DEFINITION: usize = 0x3f8;
const CLASSIFIER_FLAGS: usize = 0x410;
const ARCHETYPE: usize = 0x538;
const MILITARY_LIMIT: usize = 0x5f8;
const NAVAL_LIMIT: usize = 0x600;
type Line = Block<{ line::REQUESTED_FACTORIES + 4 }>;

impl Game {
    pub(super) fn variant(&self, pointer: usize) -> Result<u64> {
        equipment_variant_identity::identity_header(self.site(EQUIPMENT_VARIANT)?, self.field(pointer, 0)?)
    }

    fn factory_limit(&self, variant: usize, kind: u8) -> Result<i32> {
        if kind == line::KIND_RAILWAY_GUN {
            return self.field(self.site(MAX_RAILWAY_GUN)?, 0);
        }
        let offset = if kind == line::KIND_MILITARY {
            MILITARY_LIMIT
        } else {
            NAVAL_LIMIT
        };
        let mut equipment = self.pointer(variant, DEFINITION)?;
        for archetype in [false, true] {
            self.check(equipment, EQUIPMENT_TYPE, "native production equipment type mismatch")?;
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
        self.field(self.site(define)?, 0)
    }

    pub(super) fn production_lines(&self, sources: &[(u32, usize)]) -> Result<TableRows> {
        let classes = [
            (self.site(MILITARY)?, line::KIND_MILITARY),
            (self.site(NAVAL)?, line::KIND_NAVAL),
            (self.site(SHIP_REFIT)?, line::KIND_SHIP_REFIT),
            (self.site(RAILWAY_GUN)?, line::KIND_RAILWAY_GUN),
        ];
        let mut rows = Vec::new();
        for &(country, status) in sources {
            for pointer in self.pointers(status, production::LINES)? {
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
                let (active_factories, efficiency_raw) = active_production(self, &body, max_factories)?;
                rows.push(ProductionLineRow {
                    handle,
                    country,
                    kind,
                    variant,
                    max_factories,
                    active_factories,
                    efficiency_raw,
                    requested_factories: body.field(line::REQUESTED_FACTORIES)?,
                    mio: body.field(line::INDUSTRIAL_ORGANISATION_CID)?,
                    cost_raw: body.field(cproduction_line::COST)?,
                    speed_raw: body.field(cproduction_line::SPEED)?,
                    priority: body.field(cproduction_line::PRIORITY)?,
                    amount: body.field(cproduction_line::AMOUNT)?,
                    produced_raw: Default::default(),
                });
            }
        }
        rows.sort_unstable_by_key(|row| row.handle);
        if rows.windows(2).any(|pair| pair[0].handle == pair[1].handle) {
            return Err("duplicate native production line handle");
        }
        Ok(TableRows::ProductionLines(rows))
    }

    pub(super) fn inventory(&self, pool: usize, mut add: impl FnMut(u32, u64, i64)) -> Result<()> {
        self.check(pool, EQUIPMENT_POOL, "native equipment pool type mismatch")?;
        let entries = self.array(pool, ITEMS, entry::STRIDE)?;
        for ordinal in 0..entries.count {
            let address = entries
                .element(ordinal, entry::STRIDE)
                .ok_or("invalid native equipment entry")?;
            let item = Block::<{ entry::STRIDE }>::read(self, address)?;
            add(
                ordinal,
                self.variant(item.pointer(entry::VARIANT)?)?,
                item.field(entry::AMOUNT)?,
            );
        }
        Ok(())
    }

    pub(super) fn stockpiles(&self, sources: &[(u32, usize)]) -> Result<TableRows> {
        let mut rows = Vec::new();
        for &(country, status) in sources {
            self.inventory(
                status + production::STOCKPILE_POOL,
                |ordinal, variant_handle, amount_raw| {
                    rows.push(StockpileRow {
                        country,
                        ordinal,
                        variant_handle,
                        amount_raw,
                    });
                },
            )?;
        }
        Ok(TableRows::Stockpiles(rows))
    }

    pub(super) fn division_equipment(&self, divisions: &[DivisionSource]) -> Result<TableRows> {
        let mut rows = Vec::new();
        for source in divisions {
            self.inventory(
                source.pointer + carmy::EQUIPMENT_POOL,
                |ordinal, variant_handle, amount_raw| {
                    rows.push(DivisionEquipmentRow {
                        division: source.division,
                        template: source.template,
                        country: source.country,
                        ordinal,
                        variant_handle,
                        amount_raw,
                    });
                },
            )?;
        }
        rows.sort_unstable_by_key(|row| (row.division, row.ordinal));
        Ok(TableRows::DivisionEquipment(rows))
    }
}

fn active_production(memory: &impl Memory, body: &Line, maximum: i32) -> Result<(i32, i64)> {
    let active: i32 = body.field(ACTIVE_FACTORIES)?;
    let count = active.min(maximum);
    let efficiencies = body.field(line::FACTORY_EFFICIENCIES)?;
    let sum = line::efficiency_sum(memory, efficiencies, count)?;
    Ok((active, line::efficiency_average(sum, count)))
}

#[test]
fn recorder_oracle_native_active_factories_exclude_damage() {
    use engine_native_memory::memory::SliceMemory;
    let mut body = Block([0; line::REQUESTED_FACTORIES + 4]);
    body.0[0x14..0x18].copy_from_slice(&2_i32.to_le_bytes());
    body.0[0x18..0x1c].copy_from_slice(&1_i32.to_le_bytes());
    body.0[0xc0..0xc8].copy_from_slice(&0x1000_u64.to_le_bytes());
    body.0[0xc8..0xcc].copy_from_slice(&2_i32.to_le_bytes());
    body.0[0xcc..0xd0].copy_from_slice(&2_i32.to_le_bytes());
    let values = [1_645_752_u64.to_le_bytes(), 1_638_400_u64.to_le_bytes()].concat();
    let memory = SliceMemory {
        base: 0x1000,
        bytes: &values,
    };
    assert_eq!(active_production(&memory, &body, 150), Ok((2, 1_642_076)));
    assert_eq!(active_production(&memory, &body, 1), Ok((2, 1_645_752)));
    body.0[0xcc..0xd0].copy_from_slice(&1_i32.to_le_bytes());
    assert!(active_production(&memory, &body, 150).is_err());
}
