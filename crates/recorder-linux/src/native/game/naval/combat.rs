use super::{Array, Block, Game, Result, Rva, TableRows};
use engine_native::{cgame_state, cnaval_unit_transfer as transfer, creference_registry, cunit};
use replay_data::rows::{NavalCombatTransferRow, NavalProvinceCombatRow, NavalTransferUnitRow};
use std::collections::BTreeSet;

const PROVINCE_COMBATS: usize = 0x190;
const COMBAT_TRANSFERS: usize = 0xd0;
pub(in crate::native::game) const TRANSFER: Rva = Rva(0x447d6a0);

impl Game {
    pub(in crate::native::game) fn province_combats<const N: usize>(
        &self,
        provinces: &[(u32, usize, Block<N>)],
        slots: usize,
    ) -> Result<TableRows> {
        if provinces.len() + 1 != slots {
            return Err("missing native province combat roster");
        }
        let mut rows = Vec::new();
        for (province, _, body) in provinces {
            let list = Array::from_header(body.field(PROVINCE_COMBATS)?, 8)
                .ok_or("invalid native province combat roster")?;
            if list.count == 0 {
                continue;
            }
            let mut combats = Vec::new();
            let mut kinds = Vec::new();
            for pointer in self.read_slots(list)? {
                let (entry, _) = self.battle(pointer)?;
                combats.push(entry.combat);
                kinds.push(entry.kind);
            }
            rows.push(NavalProvinceCombatRow {
                province: *province,
                combats,
                kinds,
            });
        }
        Ok(TableRows::NavalProvinceCombats(rows))
    }

    fn transfer_handles(&self, pointer: usize, offset: usize) -> Result<Vec<u64>> {
        let list = self.array(pointer, offset, 8)?;
        (0..list.count)
            .map(|index| {
                let at = list
                    .element(index, 8)
                    .ok_or("invalid native naval transfer slot")?;
                self.field(at, 0)
            })
            .collect()
    }

    pub(super) fn naval_transfers(&self, state: usize) -> Result<[TableRows; 2]> {
        let mut battles = Vec::new();
        let mut handles = BTreeSet::new();
        for pointer in self.pointers(state, cgame_state::COMBATS + 8)? {
            let (entry, _) = self.battle(pointer)?;
            if entry.kind != cunit::COMBAT_NAVAL {
                continue;
            }
            let transfers = self.transfer_handles(pointer, COMBAT_TRANSFERS)?;
            if !transfers.is_empty() {
                handles.extend(transfers.iter().copied().filter(|&handle| handle != 0));
                battles.push(NavalCombatTransferRow {
                    combat: entry.combat,
                    transfers,
                });
            }
        }
        battles.sort_unstable_by_key(|row| row.combat);
        let mut rows = Vec::new();
        for transfer in handles {
            let Some(pointer) = creference_registry::resolve_linux(self, &self.image, transfer)?
            else {
                continue;
            };
            self.check(pointer, TRANSFER, "native naval transfer type mismatch")?;
            if self.field::<u64>(pointer, transfer::HANDLE)? != transfer {
                return Err("native naval transfer identity mismatch");
            }
            let mut units = Vec::new();
            for handle in self.transfer_handles(pointer, transfer::UNITS)? {
                let Some(secondary) =
                    creference_registry::resolve_linux(self, &self.image, handle)?
                else {
                    continue;
                };
                if secondary != super::task::SECONDARY_BASE {
                    units.push(handle);
                }
            }
            rows.push(NavalTransferUnitRow { transfer, units });
        }
        Ok([
            TableRows::NavalCombatTransfers(battles),
            TableRows::NavalTransferUnits(rows),
        ])
    }
}
