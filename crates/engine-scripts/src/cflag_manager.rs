
use engine_native_memory::{Memory, memory::RecordSources, read, walk::Outcome};
use crate::cscript_flag;
use engine_sites::Rva;

pub const VTABLE_RVA: Rva = Rva(0x029d_9d98);
pub const VTABLE: usize = 0x00;
pub const ROWS: usize = 0x08;
pub const SLOT_COUNT: usize = 0x10;
pub const ENTRY_COUNT: usize = 0x14;
pub const ALLOCATOR: usize = 0x18;

pub fn walk(
    memory: &impl Memory,
    base: usize,
    manager: usize,
    output: &mut Vec<cscript_flag::Row>,
) -> Outcome {
    walk_buffer(memory, base, manager, engine_native_memory::walk::Buffer::Growing(output))
}

pub const HEADER: usize = 24;
const ROW_BATCH: usize = 64;

pub fn daily_expiry_writes(memory: &impl Memory, manager: usize) -> bool {
    let (Some(rows), Some(count)) = (
        manager
            .checked_add(ROWS)
            .and_then(|address| read::<u64>(memory, address)),
        manager
            .checked_add(ENTRY_COUNT)
            .and_then(|address| read::<i32>(memory, address)),
    ) else {
        return true;
    };
    (0..count.max(0) as usize).any(|index| {
        index
            .checked_mul(cscript_flag::STRIDE)
            .and_then(|offset| offset.checked_add(cscript_flag::REMAINING_DAYS))
            .and_then(|offset| (rows as usize).checked_add(offset))
            .and_then(|address| read::<i16>(memory, address))
            .is_none_or(|days| days > 0)
    })
}

pub fn read_header(memory: &impl Memory, manager: usize) -> Option<[u8; HEADER]> {
    read::<[u8; HEADER]>(memory, manager)
}

pub fn walk_buffer(
    memory: &impl Memory,
    base: usize,
    manager: usize,
    output: engine_native_memory::walk::Buffer<'_, cscript_flag::Row>,
) -> Outcome {
    walk_header_buffer(memory, base, read_header(memory, manager), output)
}

pub fn walk_header_buffer(
    memory: &impl Memory,
    base: usize,
    head: Option<[u8; HEADER]>,
    mut output: engine_native_memory::walk::Buffer<'_, cscript_flag::Row>,
) -> Outcome {
    let result = (|| {
        let expected = engine_sites::at(base, VTABLE_RVA).ok_or("module address overflow")?;
        let head = head.ok_or("flag manager header unreadable")?;
        if u64::from_le_bytes(head[0..8].try_into().unwrap()) != expected as u64 {
            return Err("flag manager vtable mismatch");
        }
        let rows = usize::try_from(u64::from_le_bytes(head[8..16].try_into().unwrap()))
            .map_err(|_| "flag row pointer overflow")?;
        let capacity = i32::from_le_bytes(head[16..20].try_into().unwrap());
        let count = i32::from_le_bytes(head[20..24].try_into().unwrap());
        if capacity < 0 || count < 0 || count > capacity || (count != 0 && rows == 0) {
            return Err("flag manager header invalid");
        }
        let count = count as usize;
        output.ensure(count)?;
        let len = count.min(output.len());
        read_rows(memory, base, rows, &mut output[..len])?;
        output[..len].sort_unstable_by_key(|row| row.token);
        if output[..len]
            .windows(2)
            .any(|pair| pair[0].token == pair[1].token)
        {
            return Err("duplicate flag token");
        }
        Ok(if len == count {
            Outcome::Rows { len }
        } else {
            Outcome::Truncated {
                len,
                unread_rows: (count - len) as u32,
            }
        })
    })();
    result.unwrap_or_else(|reason| Outcome::Unavailable { reason })
}

fn read_rows(
    memory: &impl Memory,
    base: usize,
    rows: usize,
    output: &mut [cscript_flag::Row],
) -> Result<(), &'static str> {
    let end = output
        .len()
        .checked_mul(cscript_flag::STRIDE)
        .and_then(|span| rows.checked_add(span));
    if end.is_none() {
        for (index, target) in output.iter_mut().enumerate() {
            let address = index
                .checked_mul(cscript_flag::STRIDE)
                .and_then(|offset| rows.checked_add(offset))
                .ok_or("flag row address overflow")?;
            *target = cscript_flag::read_row(memory, base, address)?;
        }
        return Ok(());
    }
    let mut fields = [0_u8; ROW_BATCH * cscript_flag::FIELD_BYTES];
    for (batch, targets) in output.chunks_mut(ROW_BATCH).enumerate() {
        let gathered = &mut fields[..targets.len() * cscript_flag::FIELD_BYTES];
        let completed = memory.copy_records(
            RecordSources::Strided {
                base: rows + batch * ROW_BATCH * cscript_flag::STRIDE,
                stride: cscript_flag::STRIDE,
                count: targets.len(),
            },
            &cscript_flag::LAYOUT,
            gathered,
        );
        let copied = completed / cscript_flag::LAYOUT.field_count();
        for (target, row) in targets
            .iter_mut()
            .zip(gathered.chunks_exact(cscript_flag::FIELD_BYTES))
            .take(copied)
        {
            *target = cscript_flag::decode_fields(base, row)?;
        }
        if copied != targets.len() {
            return Err("script flag fields unreadable");
        }
    }
    Ok(())
}
