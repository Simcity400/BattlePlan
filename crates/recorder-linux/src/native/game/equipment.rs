mod designs;
mod organisations;

use super::{Block, CaptureHour, Country, Game, ResearchHistory, Result, Snapshot, read_blocks};
use engine_native::{
    allocation_equipment_row as allocation, carmy, cequipment_type,
    cequipment_variant::pool::{self, DivisionSource, ITEMS},
    cproduction_status::{self as production, equipment_modules},
    cship, equipment_entry as entry, equipment_variant_identity,
};
use engine_native_memory::{Memory, cpdx_array::Array};
use engine_sites::Rva;
pub(super) use organisations::{ORGANISATION, POLICY};
use replay_data::rows::{
    AvailableEquipmentVariantRow, CountryEquipmentModuleRow, DesignObserverContextRow,
    DivisionEquipmentRow, StockpileArchetypeRow, StockpileRow, TableId, TableRows,
};
use std::collections::HashMap;

pub(super) use designs::DesignBaseline;
pub(super) use organisations::FLAG_MANAGER;

pub(super) const EQUIPMENT_POOL: Rva = Rva(0x43a4b78);
pub(super) const EQUIPMENT_VARIANT: Rva = Rva(0x43a4ec0);
pub(super) const EQUIPMENT_TYPE: Rva = Rva(0x43a3530);
pub(super) const FOG_OF_WAR: Rva = Rva(0x45a179a);
const MODULE: Rva = Rva(0x43a48b8);
const TOKEN: usize = 8;

const REGISTRY_ID: Rva = Rva(0x45be658);

#[derive(Clone, Copy)]
pub(super) struct DivisionMark {
    unit: u32,
    registry: u32,
}

impl DivisionMark {
    fn minted_after(self, handle: u64) -> bool {
        let id = (handle >> 32) as u32;
        if handle as u32 == cship::HANDLE_TYPE {
            id >= self.unit
        } else {
            id > self.registry
        }
    }
}

pub(super) fn entries<const N: usize, T>(
    game: &Game,
    array: Array,
    mut decode: impl FnMut(Block<N>) -> Result<T>,
) -> Result<Vec<T>> {
    let mut values = Vec::new();
    visit_entries(game, array, |_, item| {
        values.push(decode(item)?);
        Ok(())
    })?;
    Ok(values)
}

pub(super) fn visit_entries<const N: usize>(
    game: &Game,
    array: Array,
    mut visit: impl FnMut(u32, Block<N>) -> Result<()>,
) -> Result<()> {
    const { assert!(N > 0 && N <= 4096) }
    if array.count == 0 {
        return Ok(());
    }
    let mut buffer = [0; 4096];
    for first in (0..array.count).step_by(buffer.len() / N) {
        let count = ((array.count - first) as usize).min(buffer.len() / N);
        let address = array.element(first, N).ok_or("invalid native array")?;
        let page = &mut buffer[..count * N];
        if !game.copy(address, page) {
            return Err("native array unreadable");
        }
        for (index, &item) in page.as_chunks::<N>().0.iter().enumerate() {
            visit(first + index as u32, Block(item))?;
        }
    }
    Ok(())
}

fn tokens(game: &Game, array: Array) -> Result<Vec<u32>> {
    entries(game, array, |item: Block<4>| Ok(u32::from_le_bytes(item.0)))
}

impl Game {
    pub(super) fn equipment(
        &self,
        state: usize,
        sources: &[(u32, usize)],
        capture: CaptureHour<'_>,
        snapshot: &mut Snapshot,
    ) {
        let CaptureHour { hour, full, .. } = capture;
        snapshot.scheduled(TableId::DesignObserverContext, hour, full, || {
            let fog = self.field(self.site(FOG_OF_WAR)?, 0)?;
            if fog > 1 {
                return Err("invalid native fog of war switch");
            }
            Ok(TableRows::DesignObserverContext(vec![
                DesignObserverContextRow { fog },
            ]))
        });
        designs::capture(self, state, sources, capture, snapshot);
        organisations::capture(self, sources, hour, full, snapshot);
        snapshot.scheduled(TableId::AvailableEquipmentVariants, hour, full, || {
            self.available_variants(sources)
        });
        snapshot.scheduled(TableId::CountryEquipmentModules, hour, full, || {
            self.equipment_modules(sources)
        });
    }

    fn available_variants(&self, sources: &[(u32, usize)]) -> Result<TableRows> {
        let expected = self.site(EQUIPMENT_VARIANT)?;
        let mut rows = Vec::new();
        for &(country, status) in sources {
            for (roster_kind, offset) in [
                (0, production::AVAILABLE_EQUIPMENT),
                (1, production::FOREIGN_EQUIPMENT),
                (2, production::BEST_VARIANT_CANDIDATES),
            ] {
                let roster = self.pointers(status, offset)?;
                read_blocks(self.pid, &roster, |ordinal, _, body: Block<16>| {
                    rows.push(AvailableEquipmentVariantRow {
                        country,
                        roster_kind,
                        ordinal: ordinal as u32,
                        variant: equipment_variant_identity::identity_header(expected, body.0)?,
                    });
                    Ok(())
                })?;
            }
        }
        Ok(TableRows::AvailableEquipmentVariants(rows))
    }

    fn equipment_modules(&self, sources: &[(u32, usize)]) -> Result<TableRows> {
        let expected = self.site(MODULE)?;
        let mut rows = Vec::with_capacity(sources.len());
        for &(country, status) in sources {
            let roster = self.pointers(status, equipment_modules::UNLOCKED)?;
            let mut modules = HashMap::with_capacity(roster.len());
            let mut unlocked = Vec::with_capacity(roster.len());
            read_blocks(self.pid, &roster, |_, pointer, body: Block<12>| {
                let token = body.field(TOKEN)?;
                if body.pointer(0)? != expected || modules.insert(pointer, token).is_some() {
                    return Err("native unlocked module identity mismatch or duplicate");
                }
                unlocked.push(token);
                Ok(())
            })?;
            let mut newest = Vec::new();
            for module in self.pointers(status, equipment_modules::NEWEST)? {
                newest.push(
                    *modules
                        .get(&module)
                        .ok_or("native newest equipment module is not unlocked")?,
                );
            }
            rows.push(CountryEquipmentModuleRow {
                country,
                unlocked,
                newest,
            });
        }
        Ok(TableRows::CountryEquipmentModules(rows))
    }

    pub(super) fn variant(&self, pointer: usize) -> Result<u64> {
        equipment_variant_identity::identity_header(
            self.site(EQUIPMENT_VARIANT)?,
            self.field(pointer, 0)?,
        )
    }

    pub(super) fn inventory(&self, pool: usize, mut add: impl FnMut(u32, u64, i64)) -> Result<()> {
        self.check(pool, EQUIPMENT_POOL, "native equipment pool type mismatch")?;
        let entries = self.array(pool, ITEMS, entry::STRIDE)?;
        visit_entries(self, entries, |ordinal, item: Block<{ entry::STRIDE }>| {
            add(
                ordinal,
                self.variant(item.pointer(entry::VARIANT)?)?,
                item.field(entry::AMOUNT)?,
            );
            Ok(())
        })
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

    pub(super) fn stockpile_archetypes(&self, countries: &[Country]) -> Result<TableRows> {
        let mut required = HashMap::<usize, (u32, i32)>::new();
        for raid in self.raid_types()? {
            for (equipment, amount) in self.raid_equipment_order(raid, true)? {
                let archetype = self.pointer(equipment, cequipment_type::ARCHETYPE)?;
                self.check(
                    archetype,
                    EQUIPMENT_TYPE,
                    "native raid archetype type mismatch",
                )?;
                let token = self.field(archetype, cequipment_type::TOKEN)?;
                required
                    .entry(archetype)
                    .and_modify(|(_, cap)| *cap = (*cap).max(amount))
                    .or_insert((token, amount));
            }
        }
        let mut rows = Vec::new();
        for country in countries {
            let status = self.pointer(country.pointer, super::COUNTRY_PRODUCTION)?;
            let pool = status + production::STOCKPILE_POOL;
            self.check(pool, EQUIPMENT_POOL, "native stockpile pool type mismatch")?;
            let allocations = self.array(pool, pool::ALLOCATIONS, allocation::STRIDE)?;
            visit_entries(
                self,
                allocations,
                |_, item: Block<{ allocation::STRIDE }>| {
                    let pointer = item.pointer(allocation::ARCHETYPE)?;
                    if let Some(&(archetype, cap)) = required.get(&pointer) {
                        let quantity = item.field::<i64>(allocation::AMOUNT)?;
                        rows.push(StockpileArchetypeRow {
                            canonical_slot: country.canonical_slot,
                            archetype,
                            units: ((quantity / 100_000) as i32).min(cap),
                        });
                    }
                    Ok(())
                },
            )?;
        }
        rows.sort_unstable_by_key(|row| (row.canonical_slot, row.archetype));
        Ok(TableRows::StockpileArchetypes(rows))
    }

    fn division_mark(&self) -> Result<DivisionMark> {
        let unit = self.field::<i32>(self.site(engine_sites::linux::NEXT_UNIT_ID)?, 0)?;
        Ok(DivisionMark {
            unit: u32::try_from(unit).map_err(|_| "invalid native unit counter")?,
            registry: self.field(self.site(REGISTRY_ID)?, 0)?,
        })
    }

    pub(super) fn division_equipment(
        &self,
        divisions: &[DivisionSource],
        hour: i32,
        previous: Option<&ResearchHistory>,
        snapshot: &mut Snapshot,
    ) {
        let full = previous.is_none();
        let mut mark = previous.and_then(|history| history.division_mark);
        snapshot.scheduled(TableId::DivisionEquipment, hour, full, || {
            mark = self.division_mark().ok().filter(|mark| {
                !divisions
                    .iter()
                    .any(|source| mark.minted_after(source.division))
            });
            self.division_inventory(divisions)
                .map(TableRows::DivisionEquipment)
        });
        snapshot.research.division_mark = mark;
        snapshot.scheduled(TableId::NewDivisionEquipment, hour, full, || {
            if replay_data::cadence::should_walk(TableId::DivisionEquipment, hour, full) {
                return Ok(TableRows::NewDivisionEquipment(Vec::new()));
            }
            let mark = mark.ok_or("native daily division equipment counters unavailable")?;
            let new = divisions
                .iter()
                .filter(|source| mark.minted_after(source.division));
            self.division_inventory(new)
                .map(TableRows::NewDivisionEquipment)
        });
    }

    fn division_inventory<'a>(
        &self,
        divisions: impl IntoIterator<Item = &'a DivisionSource>,
    ) -> Result<Vec<DivisionEquipmentRow>> {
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
        Ok(rows)
    }
}
