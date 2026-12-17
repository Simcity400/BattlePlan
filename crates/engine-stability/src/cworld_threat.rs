
use engine_native_memory::{Memory, cpdx_array::Array, read, walk::{Buffer, Outcome}};
use engine_native::cgame_state;
use crate::cthreat_source::{self, Row as SourceRow};
use engine_sites::Rva;

pub const VTABLE_RVA: Rva = Rva(0x029f_3048);
pub const TOTAL: usize = 0x08;
pub const SOURCES: usize = 0x10;
pub const COUNTRY_AGGREGATES: usize = 0x28;
pub const AGGREGATE_STRIDE: usize = 0x08;
pub const SOURCE_STRIDE: usize = 0x08;
pub const UPDATE_TOTAL_RVA: Rva = Rva(0x00f8_3ad0);
pub const CLAMP_CEILING: i64 = 10_000_000;
pub const SCALAR_DIVISOR: i64 = 100;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ManagerRow {
    pub total_raw: i64,
    pub source_count: i32,
    pub country_aggregate_count: i32,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct AggregateRow {
    pub country_slot: u32,
    pub total_raw: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceOutcome {
    pub outcome: Outcome,
    pub bytes_len: usize,
    pub required_bytes: usize,
}

impl SourceOutcome {
    fn unavailable(reason: &'static str) -> Self {
        Self {
            outcome: Outcome::Unavailable { reason },
            bytes_len: 0,
            required_bytes: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reader {
    row: ManagerRow,
    sources: Array,
    aggregates: Array,
}

impl Reader {
    pub fn new(memory: &impl Memory, base: usize, game_state: usize) -> Result<Self, &'static str> {
        let pointer = game_state
            .checked_add(cgame_state::WORLD_THREAT)
            .and_then(|address| read::<u64>(memory, address))
            .and_then(|pointer| usize::try_from(pointer).ok())
            .filter(|pointer| *pointer != 0)
            .ok_or("world threat pointer unreadable or null")?;
        let expected =
            engine_sites::at(base, VTABLE_RVA).ok_or("world threat module address overflow")?;
        let head = read::<[u8; 0x40]>(memory, pointer).ok_or("world threat header unreadable")?;
        if u64::from_le_bytes(head[..8].try_into().unwrap()) != expected as u64 {
            return Err("world threat vtable mismatch");
        }
        let header = |offset: usize| -> [u8; 16] { head[offset..offset + 16].try_into().unwrap() };
        let sources = Array::from_header(header(SOURCES), SOURCE_STRIDE)
            .ok_or("world threat source array invalid")?;
        let aggregates = Array::from_header(header(COUNTRY_AGGREGATES), AGGREGATE_STRIDE)
            .ok_or("world threat aggregate array invalid")?;
        Ok(Self {
            row: ManagerRow {
                total_raw: i64::from_le_bytes(head[TOTAL..TOTAL + 8].try_into().unwrap()),
                source_count: sources.count as i32,
                country_aggregate_count: aggregates.count as i32,
            },
            sources,
            aggregates,
        })
    }

    pub fn manager(&self, output: &mut [ManagerRow]) -> Outcome {
        let Some(slot) = output.first_mut() else {
            return Outcome::Truncated {
                len: 0,
                unread_rows: 1,
            };
        };
        *slot = self.row;
        Outcome::Rows { len: 1 }
    }

    pub fn counts(&self) -> [usize; 2] {
        [self.sources.count as usize, self.aggregates.count as usize]
    }

    pub fn reason_demand(&self, memory: &impl Memory, base: usize) -> Result<usize, &'static str> {
        let mut bytes = 0_usize;
        for ordinal in 0..self.sources.count {
            let pointer = self
                .sources
                .element(ordinal, SOURCE_STRIDE)
                .and_then(|address| read::<u64>(memory, address))
                .and_then(|pointer| usize::try_from(pointer).ok())
                .filter(|pointer| *pointer != 0)
                .ok_or("threat source pointer unreadable or null")?;
            let (_, _, wanted) =
                cthreat_source::count_row(memory, base, ordinal, pointer)?;
            bytes = bytes
                .checked_add(wanted)
                .ok_or("threat source reason demand overflow")?;
        }
        Ok(bytes)
    }

    pub fn sources(
        &self,
        memory: &impl Memory,
        base: usize,
        output: &mut Vec<SourceRow>,
        reasons: &mut Vec<u8>,
    ) -> SourceOutcome {
        self.sources_buffer(
            memory,
            base,
            Buffer::Growing(output),
            Buffer::Growing(reasons),
        )
    }

    fn sources_buffer(
        &self,
        memory: &impl Memory,
        base: usize,
        mut output: Buffer<'_, SourceRow>,
        mut reasons: Buffer<'_, u8>,
    ) -> SourceOutcome {
        if let Err(reason) = output.ensure(self.sources.count as usize) {
            return SourceOutcome::unavailable(reason);
        }
        let mut len = 0;
        let mut used = 0;
        let mut required = 0_usize;
        let mut unread_rows = 0_u32;
        for ordinal in 0..self.sources.count {
            let pointer = self
                .sources
                .element(ordinal, SOURCE_STRIDE)
                .and_then(|address| read::<u64>(memory, address))
                .and_then(|pointer| usize::try_from(pointer).ok())
                .filter(|pointer| *pointer != 0);
            let Some(pointer) = pointer else {
                return SourceOutcome::unavailable("threat source pointer unreadable or null");
            };
            if len == output.len() {
                unread_rows += self.sources.count - ordinal;
                break;
            }
            match cthreat_source::read_row_buffer(
                memory,
                base,
                ordinal,
                pointer,
                &mut reasons,
                used,
            ) {
                Ok((row, next, wanted)) => {
                    required = required.saturating_add(wanted);
                    match row {
                        Some(row) => {
                            output[len] = row;
                            len += 1;
                            used = next;
                        }
                        None => unread_rows += 1,
                    }
                }
                Err(reason) => return SourceOutcome::unavailable(reason),
            }
        }
        SourceOutcome {
            outcome: if unread_rows == 0 {
                Outcome::Rows { len }
            } else {
                Outcome::Truncated { len, unread_rows }
            },
            bytes_len: used,
            required_bytes: required,
        }
    }

    pub fn aggregates(&self, memory: &impl Memory, output: &mut [AggregateRow]) -> Outcome {
        let len = output.len().min(self.aggregates.count as usize);
        for (slot, destination) in output[..len].iter_mut().enumerate() {
            let value = self
                .aggregates
                .element(slot as u32, AGGREGATE_STRIDE)
                .and_then(|address| read::<i64>(memory, address));
            let Some(total_raw) = value else {
                return Outcome::Unavailable {
                    reason: "threat country aggregate unreadable",
                };
            };
            *destination = AggregateRow {
                country_slot: slot as u32,
                total_raw,
            };
        }
        let unread_rows = self.aggregates.count - len as u32;
        if unread_rows == 0 {
            Outcome::Rows { len }
        } else {
            Outcome::Truncated { len, unread_rows }
        }
    }
}
