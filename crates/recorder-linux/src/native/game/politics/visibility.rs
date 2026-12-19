use super::{Game, Result};
use engine_sites::Rva;
use replay_data::rows::{ScientistTemplateOrigin, UnitLeaderRow};

const AND_TRIGGER: Rva = Rva(0x43d0df0);
const CHILDREN: usize = 0x08;
const SOURCE_FILE: usize = 0x28;
const SOURCE_LINE: usize = 0x2c;
const HAS_SOURCE: usize = 0x30;
const SOURCE_FILES: Rva = Rva(0x4817ed0);
const BLOCK_LIST: usize = 0x08;
const BLOCK_DATA: usize = 0x10;
const STRINGS: usize = 0x08;
const STRING_STRIDE: usize = 32;

impl Game {
    pub(in crate::native::game) fn visible_origin(
        &self,
        trigger: usize,
    ) -> Result<(u8, Option<ScientistTemplateOrigin>)> {
        self.check(trigger, AND_TRIGGER, "native visibility conjunction type mismatch")?;
        if self.array(trigger, CHILDREN, 8)?.count == 0 {
            return Ok((UnitLeaderRow::EMPTY_VISIBLE, None));
        }
        if self.field::<u8>(trigger, HAS_SOURCE)? != 1 {
            return Ok((UnitLeaderRow::VISIBLE, None));
        }
        let index = self.field::<u32>(trigger, SOURCE_FILE)?;
        let origin = ScientistTemplateOrigin {
            file: self.trigger_source_file(index)?,
            line: self.field(trigger, SOURCE_LINE)?,
        };
        Ok((UnitLeaderRow::VISIBLE, Some(origin)))
    }

    fn trigger_source_file(&self, index: u32) -> Result<Vec<u8>> {
        let pool = self.pointer(self.site(SOURCE_FILES)?, 0)?;
        let size = self.field::<i32>(pool, 0)?;
        if size < 0 || index >= size as u32 {
            return Err("native visibility filename index out of range");
        }
        // libstdc++ embeds the list sentinel in the pool. Each block records
        // the cumulative capacity, while the string index is local to a block.
        let sentinel = pool + BLOCK_LIST;
        let first = self.pointer(sentinel, 0)?;
        let first_capacity = self.field::<i32>(self.pointer(first, BLOCK_DATA)?, 0)?;
        if first_capacity <= 0 {
            return Err("invalid native filename block capacity");
        }
        let mut node = self.pointer(sentinel, 8)?;
        let blocks = self.field::<u64>(sentinel, 16)?;
        for _ in 0..blocks {
            if node == sentinel || node == 0 {
                break;
            }
            let data = self.pointer(node, BLOCK_DATA)?;
            let capacity = self.field::<i32>(data, 0)?;
            let count = self.field::<i32>(data, 4)?;
            if capacity < first_capacity || count < 0 || count > capacity {
                return Err("invalid native visibility filename block");
            }
            let start = (capacity - first_capacity) as u32;
            if let Some(local) = index.checked_sub(start) {
                if local >= count as u32 {
                    return Err("native filename index beyond populated block");
                }
                return self.text(data + STRINGS + local as usize * STRING_STRIDE);
            }
            node = self.pointer(node, 8)?;
        }
        Err("native visibility filename missing from source pool")
    }
}
