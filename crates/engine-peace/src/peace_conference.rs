
use engine_native_memory::{Memory, cpdx_array::Array, read, walk::Outcome};
use engine_native::cgame_state;
use engine_sites::Rva;

pub const VTABLE_RVA: Rva = Rva(0x029c_da28);
pub const REFERENCE: usize = 0x08;
pub const CURRENT_TURN: usize = 0xd8;
pub const FINALIZED: usize = 0xdd;

pub const WINNERS: usize = 0x60;
pub const LOSERS: usize = 0x78;
pub const WINNER_PARTICIPANTS: usize = 0xf8;
pub const LIBERATED_PARTICIPANTS: usize = 0x128;
pub const SUBJECT_PARTICIPANTS: usize = 0x140;
pub const GOVERNMENT_PARTICIPANTS: usize = 0x158;
pub const HISTORY: usize = 0x1f8;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub id: u64,
    pub ordinal: u32,
    pub current_turn: i32,
    pub finalized: u8,
}

pub fn walk(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    output: &mut Vec<Row>,
) -> Outcome {
    walk_buffer(
        memory,
        base,
        game_state,
        engine_native_memory::walk::Buffer::Growing(output),
    )
}

pub fn walk_buffer(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    mut output: engine_native_memory::walk::Buffer<'_, Row>,
) -> Outcome {
    let result = (|| {
        if base == 0 || game_state == 0 {
            return Err("peace conference module or game state is null");
        }
        let expected_vtable =
            engine_sites::at(base, VTABLE_RVA).ok_or("peace conference module address overflow")?;
        let header = game_state
            .checked_add(cgame_state::PEACE_CONFERENCES_DATA)
            .ok_or("peace conference roster address overflow")?;
        let roster = Array::read(memory, header, 8)
            .ok_or("peace conference roster unreadable or invalid")?;
        output.ensure(roster.count as usize)?;
        let len = output.len().min(roster.count as usize);
        for (index, slot) in output[..len].iter_mut().enumerate() {
            let address = roster
                .element(index as u32, 8)
                .ok_or("peace conference roster address overflow")?;
            let pointer = read::<u64>(memory, address)
                .and_then(|value| usize::try_from(value).ok())
                .filter(|&value| value != 0)
                .ok_or("peace conference pointer unreadable or null")?;
            let at = |offset| {
                pointer
                    .checked_add(offset)
                    .ok_or("peace conference object address overflow")
            };
            let identity =
                read::<[u8; 16]>(memory, pointer).ok_or("peace conference identity unreadable")?;
            if u64::from_le_bytes(identity[..8].try_into().unwrap()) != expected_vtable as u64 {
                return Err("peace conference vtable mismatch");
            }
            let id = u64::from_le_bytes(identity[REFERENCE..].try_into().unwrap());
            if id == 0 {
                return Err("non-null peace conference has null handle");
            }
            let mut turn = [0; 4];
            let mut finalized = [0; 1];
            if memory.copy_scattered(
                [at(CURRENT_TURN)?, at(FINALIZED)?],
                &mut [&mut turn, &mut finalized],
            ) != 2
            {
                return Err("peace conference turn or finalized byte unreadable");
            }
            *slot = Row {
                id,
                ordinal: index as u32,
                current_turn: i32::from_le_bytes(turn),
                finalized: finalized[0],
            };
        }
        output[..len].sort_unstable_by_key(|row| row.id);
        if output[..len]
            .windows(2)
            .any(|pair| pair[0].id == pair[1].id)
        {
            return Err("duplicate peace conference handle");
        }
        Ok(if len == roster.count as usize {
            Outcome::Rows { len }
        } else {
            Outcome::Truncated {
                len,
                unread_rows: roster.count - len as u32,
            }
        })
    })();
    result.unwrap_or_else(|reason| Outcome::Unavailable { reason })
}
