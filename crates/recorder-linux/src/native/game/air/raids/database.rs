use super::{Array, Block, Game, Result, Rva, TableRows, raid_database};
use crate::native::game::{equipment::EQUIPMENT_TYPE, ordered};
use replay_data::rows::RaidPlayerAllowedTypeRow;

const DATABASE: Rva = Rva(0x4551430);
const DATABASE_TYPE: Rva = Rva(0x43b18f8);
const DEFINITIONS: usize = 0xa0;
const PLAYER: usize = 0xd8;
const PLAYER_CACHE: Rva = Rva(0x449da20);
const COUNTRY: usize = 8;
const ALLOWED: usize = 0x10;
const ESSENTIAL: usize = 0xa60;
const ADDITIONAL: usize = 0xa28;

impl Game {
    pub(in crate::native::game) fn raid_types(&self) -> Result<Vec<usize>> {
        let database = self.pointer(self.site(DATABASE)?, 0)?;
        self.check(
            database,
            DATABASE_TYPE,
            "native raid database type mismatch",
        )?;
        let definitions = self.pointers(database, DEFINITIONS)?;
        for &pointer in &definitions {
            if self.raid_type(pointer)? == 0 {
                return Err("native raid type token missing");
            }
        }
        Ok(definitions)
    }

    pub(in crate::native::game) fn raid_equipment_order(
        &self,
        raid: usize,
        essential: bool,
    ) -> Result<Vec<(usize, i32)>> {
        let sentinel = raid + if essential { ESSENTIAL } else { ADDITIONAL };
        let header = Block::<40>::read(self, sentinel)?;
        let mut entries = Vec::new();
        ordered::walk::<{ raid_database::NODE_AMOUNT + 4 }, _>(
            self,
            sentinel,
            &header.0,
            |_, _, node| {
                let pointer = node.pointer(raid_database::NODE_EQUIPMENT)?;
                self.check(
                    pointer,
                    EQUIPMENT_TYPE,
                    "native raid equipment type mismatch",
                )?;
                if entries
                    .last()
                    .is_some_and(|&(previous, _)| previous >= pointer)
                {
                    return Err("native raid equipment order invalid");
                }
                entries.push((pointer, node.field(raid_database::NODE_AMOUNT)?));
                Ok(())
            },
        )?;
        Ok(entries)
    }

    pub(super) fn raid_player_types(&self, system: usize) -> Result<TableRows> {
        let body = Block::<{ ALLOWED + 16 }>::read(self, system + PLAYER)?;
        if body.pointer(0)? != self.site(PLAYER_CACHE)? {
            return Err("native player raid cache type mismatch");
        }
        let indices = Array::from_header(body.field(ALLOWED)?, 2)
            .ok_or("invalid native player raid types")?;
        let definitions = self.raid_types()?;
        let mut allowed = Vec::new();
        for ordinal in 0..indices.count {
            let pointer = indices
                .element(ordinal, 2)
                .ok_or("invalid native player raid index")?;
            let index = usize::from(self.field::<u16>(pointer, 0)?);
            let &definition = definitions
                .get(index)
                .ok_or("native player raid type index out of range")?;
            allowed.push(self.field(definition, raid_database::TYPE_TOKEN)?);
        }
        Ok(TableRows::RaidPlayerAllowedTypes(vec![
            RaidPlayerAllowedTypeRow {
                country: body.field(COUNTRY)?,
                allowed,
            },
        ]))
    }
}
