use super::super::equipment::visit_entries;
use super::{Block, Game, Result, Rva};
use engine_native::{cvariables, variable_hash_node as node};
use engine_native_memory::cpdx_array::Array;
use replay_data::rows::{ProjectVariable, ProjectVariableStore};

const VARIABLES: Rva = Rva(0x448f5d8);
const EMPTY_STORAGE: Rva = Rva(0x454c960);
const STORAGE: usize = 0x10;
const ENTRY_COUNT: usize = 0x18;
const BUCKET_MASK: usize = 0x1c;
const PROBE_TAIL: usize = 0x20;

impl Game {
    pub(in crate::native::game) fn variables(
        &self,
        pointer: usize,
    ) -> Result<ProjectVariableStore> {
        let header = Block::<{ PROBE_TAIL + 1 }>::read(self, pointer)?;
        self.variable_store(&header)
    }

    pub(in crate::native::game) fn variable_store<const N: usize>(
        &self,
        header: &Block<N>,
    ) -> Result<ProjectVariableStore> {
        if header.pointer(0)? != self.site(VARIABLES)? {
            return Err("native variables type mismatch");
        }
        let seed = header.field(cvariables::SEED)?;
        let storage = header.pointer(STORAGE)?;
        let count = header.field::<u32>(ENTRY_COUNT)?;
        let mask = header.field::<u32>(BUCKET_MASK)?;
        let tail = header.field::<u8>(PROBE_TAIL)?;
        let mut entries = Vec::new();
        if storage == self.site(EMPTY_STORAGE)? {
            if count != 0 || mask != 0 || tail != 0 {
                return Err("native variable empty sentinel mismatch");
            }
            return Ok(ProjectVariableStore { seed, entries });
        }
        let buckets = mask.checked_add(1).ok_or("native variable mask overflow")?;
        if storage == 0
            || !buckets.is_power_of_two()
            || !(2..=1 << 30).contains(&buckets)
            || count > mask
            || u32::from(tail) != buckets.trailing_zeros() + 2
        {
            return Err("invalid native variable roster");
        }
        let slots = buckets as usize + usize::from(tail);
        if self.field::<u8>(storage, slots * node::STRIDE + node::DISTANCE)? != u8::MAX {
            return Err("native variable end sentinel mismatch");
        }
        let buckets = Array {
            data: storage,
            count: slots as u32,
        };
        visit_entries::<{ node::STRIDE }>(self, buckets, |index, entry| {
            let index = index as usize;
            let distance = entry.field::<u8>(node::DISTANCE)?;
            if distance == 0 {
                return Ok(());
            }
            let home = (entry.field::<u32>(0)? & mask) as usize;
            if distance > tail
                || home + usize::from(distance) - 1 != index
                || entries.len() == count as usize
            {
                return Err("invalid native variable probe");
            }
            let pointer = storage + index * node::STRIDE;
            entries.push(ProjectVariable {
                name: entry.text(self, pointer, node::KEY)?,
                value_raw: entry.field(node::VALUE)?,
            });
            Ok(())
        })?;
        if entries.len() != count as usize {
            return Err("incomplete native variable roster");
        }
        Ok(ProjectVariableStore { seed, entries })
    }
}
