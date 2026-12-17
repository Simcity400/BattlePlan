use engine_native_memory::{Memory, cpdx_array::Array, read};
use engine_research::{
    cresearch_slot, ctechnology, ctechnology_status, research_inputs, research_modifiers,
};
use std::{collections::HashMap, sync::Mutex};

static TECH_ZSTD: engine_allocation::zstd::Holder =
    engine_allocation::zstd::Holder::new("drift technologies");
const TECH_PACKED_STRIDE: usize = 49;

fn pack_technologies(
    compressor: &mut Option<engine_allocation::zstd::Compressor>,
    scratch: &mut Vec<u8>,
    rows: &[ctechnology::Row],
    pointers: &[usize],
) -> Option<Vec<u8>> {
    if rows.is_empty() {
        return Some(Vec::new());
    }
    let raw_len = rows.len().checked_mul(TECH_PACKED_STRIDE)?;
    scratch.clear();
    engine_allocation::reserve(scratch, raw_len).ok()?;
    for (row, &pointer) in rows.iter().zip(pointers) {
        scratch.extend_from_slice(&row.country.to_le_bytes());
        scratch.extend_from_slice(&row.technology_handle.to_le_bytes());
        scratch.extend_from_slice(&row.database_index.to_le_bytes());
        scratch.extend_from_slice(&row.applied_bonus_count.to_le_bytes());
        scratch.extend_from_slice(&row.classifier.to_le_bytes());
        scratch.extend_from_slice(&row.level.to_le_bytes());
        scratch.push(row.researched);
        scratch.extend_from_slice(&row.progress_raw.to_le_bytes());
        scratch.extend_from_slice(&row.ahead_reduction_years_raw.to_le_bytes());
        scratch.extend_from_slice(&(pointer as u64).to_le_bytes());
    }
    let ctx = match compressor {
        Some(ctx) => ctx,
        None => compressor.insert(engine_allocation::zstd::Compressor::new(&TECH_ZSTD, -1).ok()?),
    };
    let bound = scratch
        .len()
        .saturating_add(scratch.len() >> 7)
        .saturating_add(512);
    let mut compressed = engine_allocation::vec(bound).ok()?;
    ctx.compress_append(scratch, &mut compressed).ok()?;
    if compressed.capacity() > compressed.len().saturating_add(256)
        && let Ok(compact) = engine_allocation::copy_vec(&compressed)
    {
        compressed = compact;
    }
    Some(compressed)
}

fn unpack_technologies(
    decompressor: &Mutex<Option<(engine_allocation::zstd::Decompressor, Vec<u8>)>>,
    packed: &[u8],
    len: usize,
    rows: &mut [ctechnology::Row],
    pointers: &mut [usize],
) -> Result<(), &'static str> {
    if len == 0 {
        return Ok(());
    }
    let raw_len = len
        .checked_mul(TECH_PACKED_STRIDE)
        .ok_or("technology row count overflow")?;
    let mut guard = decompressor
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (ctx, raw) = match guard.as_mut() {
        Some(pair) => pair,
        None => {
            let ctx = engine_allocation::zstd::Decompressor::new(&TECH_ZSTD)
                .map_err(|_| "technology decompression allocation failed")?;
            guard.insert((ctx, Vec::new()))
        }
    };
    if raw.len() < raw_len {
        engine_allocation::reserve(raw, raw_len - raw.len())
            .map_err(|_| "technology decompression allocation failed")?;
        raw.resize(raw_len, 0);
    }
    let decoded = ctx
        .decompress(&mut raw[..raw_len], packed)
        .map_err(|_| "technology decompression failed")?;
    if decoded != raw_len {
        return Err("technology decompression size mismatch");
    }
    for (index, chunk) in raw[..raw_len].chunks_exact(TECH_PACKED_STRIDE).enumerate() {
        rows[index] = ctechnology::Row {
            country: u32::from_le_bytes(chunk[0..4].try_into().unwrap()),
            technology_handle: u32::from_le_bytes(chunk[4..8].try_into().unwrap()),
            database_index: i32::from_le_bytes(chunk[8..12].try_into().unwrap()),
            applied_bonus_count: i32::from_le_bytes(chunk[12..16].try_into().unwrap()),
            classifier: u32::from_le_bytes(chunk[16..20].try_into().unwrap()),
            level: i32::from_le_bytes(chunk[20..24].try_into().unwrap()),
            researched: chunk[24],
            progress_raw: i64::from_le_bytes(chunk[25..33].try_into().unwrap()),
            ahead_reduction_years_raw: i64::from_le_bytes(chunk[33..41].try_into().unwrap()),
        };
        pointers[index] = u64::from_le_bytes(chunk[41..49].try_into().unwrap()) as usize;
    }
    Ok(())
}

#[derive(Default)]
struct Technologies {
    country: usize,
    status: usize,
    roster: Array,
    len: usize,
    packed: Vec<u8>,
    assigned: Vec<usize>,
    assigned_pointers: Vec<usize>,
}

#[derive(Default)]
struct Research {
    country: usize,
    status: usize,
    slots: Array,
    slots_to_rows: Vec<(usize, usize)>,
    slot_pointers: Vec<usize>,
    assigned_pointers: Vec<usize>,
    slot_assigned: Vec<Option<usize>>,
    first_slot: Vec<(usize, usize)>,
    inputs: Vec<research_inputs::Row>,
    bonuses: Vec<research_inputs::BonusRow>,
    modifiers: Vec<research_modifiers::Row>,
}

pub struct ResearchMeta {
    status: usize,
    slots: Array,
    entries: Vec<(usize, u32)>,
}

pub fn read_research_meta(
    memory: &impl Memory,
    base: usize,
    country: usize,
    status_hint: Option<usize>,
) -> Option<ResearchMeta> {
    let status = match status_hint {
        Some(status) if status != 0 => status,
        _ => status(memory, base, country).ok()?,
    };
    let slots = slots(memory, status)?;
    let mut entries = Vec::new();
    engine_allocation::advisory(|| {
        engine_allocation::reserve(&mut entries, slots.count as usize).ok()?;
        for position in 0..slots.count {
            let slot = read::<u64>(memory, slots.element(position, 8)?)?;
            let slot = usize::try_from(slot).ok().filter(|&slot| slot != 0)?;
            let index = read::<u32>(memory, slot.checked_add(cresearch_slot::INDEX)?)?;
            entries.push((slot, index));
        }
        Some(())
    })?;
    Some(ResearchMeta {
        status,
        slots,
        entries,
    })
}

pub enum Carried<T> {
    Rows(T),
    Miss,
    Failed(&'static str),
}

#[derive(Default)]
pub struct Store {
    technologies: HashMap<u32, Technologies>,
    research: HashMap<u32, Research>,
    tech_compressor: Option<engine_allocation::zstd::Compressor>,
    tech_pack_scratch: Vec<u8>,
    tech_decompressor: Mutex<Option<(engine_allocation::zstd::Decompressor, Vec<u8>)>>,
}

impl Store {
    pub fn clear(&mut self) {
        self.technologies.clear();
        self.research.clear();
        self.tech_compressor = None;
        self.tech_pack_scratch = Vec::new();
        *self
            .tech_decompressor
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }

    pub fn retain(&mut self, seen: &[u32]) {
        self.technologies
            .retain(|owner, _| seen.binary_search(owner).is_ok());
        self.research
            .retain(|owner, _| seen.binary_search(owner).is_ok());
    }

    pub fn forget(&mut self, owner: u32) {
        self.technologies.remove(&owner);
        self.research.remove(&owner);
    }

    pub fn holds_technologies(&self, owner: u32) -> bool {
        self.technologies.contains_key(&owner)
    }

    pub fn holds_research(&self, owner: u32) -> bool {
        self.research.contains_key(&owner)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "one country's technologies are held from its rows, pointers and slots"
    )]
    pub fn hold_technologies(
        &mut self,
        memory: &impl Memory,
        base: usize,
        owner: u32,
        country: usize,
        rows: &[ctechnology::Row],
        pointers: &[usize],
        slots: Option<&[cresearch_slot::Row]>,
    ) {
        let mut held = self.technologies.remove(&owner).unwrap_or_default();
        let technologies = &mut self.technologies;
        let compressor = &mut self.tech_compressor;
        let pack_scratch = &mut self.tech_pack_scratch;
        let kept = engine_allocation::advisory(|| {
            let slots = slots?;
            let status = status(memory, base, country).ok()?;
            held.assigned.clear();
            engine_allocation::reserve(&mut held.assigned, slots.len()).ok()?;
            for slot in slots.iter().filter(|slot| slot.technology_present != 0) {
                held.assigned.push(
                    rows.iter()
                        .position(|row| row.database_index == slot.database_index)?,
                );
            }
            held.assigned.sort_unstable();
            held.assigned.dedup();
            held.assigned_pointers.clear();
            engine_allocation::reserve_exact(&mut held.assigned_pointers, held.assigned.len())
                .ok()?;
            held.assigned_pointers
                .extend(held.assigned.iter().map(|&row| pointers[row]));
            held.country = country;
            held.status = status;
            held.roster = roster(memory, status)?;
            if rows.len() != pointers.len() {
                return None;
            }
            held.len = rows.len();
            held.packed = pack_technologies(compressor, pack_scratch, rows, pointers)?;
            engine_allocation::reserve_map(technologies, 1).ok()
        });
        if kept.is_some() {
            self.technologies.insert(owner, held);
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "one country's technologies are carried into separate row and pointer outputs"
    )]
    pub fn carry_technologies(
        &self,
        memory: &impl Memory,
        base: usize,
        owner: u32,
        country: usize,
        rows: &mut Vec<ctechnology::Row>,
        pointers: &mut Vec<usize>,
        start: usize,
    ) -> Carried<usize> {
        self.carry_technologies_with_assigned(
            memory, base, owner, country, rows, pointers, start, None,
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "one country's technologies are carried into separate row, pointer and assigned outputs"
    )]
    pub fn carry_technologies_with_assigned(
        &self,
        memory: &impl Memory,
        base: usize,
        owner: u32,
        country: usize,
        rows: &mut Vec<ctechnology::Row>,
        pointers: &mut Vec<usize>,
        start: usize,
        mut assigned: Option<(&mut Vec<ctechnology::Row>, &mut bool)>,
    ) -> Carried<usize> {
        let Some(held) = self
            .technologies
            .get(&owner)
            .filter(|held| held.country == country)
        else {
            return Carried::Miss;
        };
        let identity = (|| -> Result<bool, &'static str> {
            let status = status(memory, base, country)?;
            if status != held.status {
                return Ok(false);
            }
            let roster = roster(memory, status).ok_or("technology roster header invalid")?;
            Ok(roster == held.roster)
        })();
        match identity {
            Err(reason) => return Carried::Failed(reason),
            Ok(false) => return Carried::Miss,
            Ok(true) => {}
        }
        let len = held.len;
        let Some(end) = start.checked_add(len) else {
            return Carried::Failed("technology row count overflow");
        };
        if end > rows.len() {
            if engine_allocation::reserve(rows, end - rows.len()).is_err()
                || engine_allocation::reserve(pointers, end - pointers.len()).is_err()
            {
                return Carried::Failed("technology row allocation failed");
            }
            rows.resize(end, ctechnology::Row::default());
            pointers.resize(end, 0);
        }
        if let Err(reason) = unpack_technologies(
            &self.tech_decompressor,
            &held.packed,
            len,
            &mut rows[start..end],
            &mut pointers[start..end],
        ) {
            return Carried::Failed(reason);
        }
        let progress = drift(memory, &held.assigned_pointers, ctechnology::LIVE_PROGRESS);
        if progress.is_partial() {
            engine_native_memory::batch_fallback::record(
                engine_native_memory::batch_fallback::Batch::GovernanceTechnologyDrift,
            );
        }
        let progress = progress.values();
        for (index, &row) in held.assigned.iter().enumerate() {
            let value = if let Some(&value) = progress.get(index) {
                value
            } else {
                let Some(value) = pointers[start + row]
                    .checked_add(ctechnology::LIVE_PROGRESS)
                    .and_then(|at| read::<i64>(memory, at))
                else {
                    return Carried::Failed("technology fields unreadable");
                };
                value
            };
            rows[start + row].progress_raw = value;
            if let Some((out, ok)) = assigned.as_mut()
                && **ok
            {
                if engine_allocation::advisory(|| engine_allocation::reserve(*out, 1)).is_ok() {
                    out.push(rows[start + row]);
                } else {
                    **ok = false;
                }
            }
        }
        Carried::Rows(len)
    }

    pub fn hold_research(
        &mut self,
        memory: &impl Memory,
        base: usize,
        owner: u32,
        country: usize,
        rows: (
            &[research_inputs::Row],
            &[research_inputs::BonusRow],
            &[research_modifiers::Row],
        ),
    ) {
        let meta = read_research_meta(memory, base, country, None);
        self.hold_research_precomputed(owner, country, meta.as_ref(), rows);
    }

    pub fn hold_research_precomputed(
        &mut self,
        owner: u32,
        country: usize,
        meta: Option<&ResearchMeta>,
        rows: (
            &[research_inputs::Row],
            &[research_inputs::BonusRow],
            &[research_modifiers::Row],
        ),
    ) {
        let (inputs, bonuses, modifiers) = rows;
        let mut held = self.research.remove(&owner).unwrap_or_default();
        let research = &mut self.research;
        let kept = engine_allocation::advisory(|| {
            let meta = meta?;
            if inputs.len() != meta.entries.len() {
                return None;
            }
            held.slots_to_rows.clear();
            engine_allocation::reserve(&mut held.slots_to_rows, inputs.len()).ok()?;
            for &(slot, index) in &meta.entries {
                let row = inputs.iter().position(|row| row.slot.index == index)?;
                held.slots_to_rows.push((slot, row));
            }
            let len = held.slots_to_rows.len();
            held.slot_pointers.clear();
            engine_allocation::reserve_exact(&mut held.slot_pointers, len).ok()?;
            held.slot_pointers
                .extend(held.slots_to_rows.iter().map(|&(slot, _)| slot));
            held.assigned_pointers.clear();
            engine_allocation::reserve_exact(&mut held.assigned_pointers, len).ok()?;
            held.slot_assigned.clear();
            engine_allocation::reserve_exact(&mut held.slot_assigned, len).ok()?;
            held.first_slot.clear();
            engine_allocation::reserve_exact(&mut held.first_slot, len).ok()?;
            for (slot_index, &(_, row)) in held.slots_to_rows.iter().enumerate() {
                let pointer = inputs[row].technology_pointer;
                let assigned = if pointer == 0 {
                    None
                } else if let Some(existing) =
                    held.assigned_pointers.iter().position(|&at| at == pointer)
                {
                    Some(existing)
                } else {
                    let index = held.assigned_pointers.len();
                    held.assigned_pointers.push(pointer);
                    held.first_slot.push((slot_index, row));
                    Some(index)
                };
                held.slot_assigned.push(assigned);
            }
            held.country = country;
            held.status = meta.status;
            held.slots = meta.slots;
            copy_into(&mut held.inputs, inputs)?;
            copy_into(&mut held.bonuses, bonuses)?;
            copy_into(&mut held.modifiers, modifiers)?;
            engine_allocation::reserve_map(research, 1).ok()
        });
        if kept.is_some() {
            self.research.insert(owner, held);
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "one country's research carries into three separate walk buffers"
    )]
    pub fn carry_research(
        &self,
        memory: &impl Memory,
        base: usize,
        owner: u32,
        country: usize,
        mut inputs: engine_native_memory::walk::Buffer<'_, research_inputs::Row>,
        mut bonuses: engine_native_memory::walk::Buffer<'_, research_inputs::BonusRow>,
        mut modifiers: engine_native_memory::walk::Buffer<'_, research_modifiers::Row>,
    ) -> Carried<[usize; 3]> {
        let Some(held) = self
            .research
            .get(&owner)
            .filter(|held| held.country == country)
        else {
            return Carried::Miss;
        };
        let identity = (|| -> Result<bool, &'static str> {
            let status = status(memory, base, country)?;
            if status != held.status {
                return Ok(false);
            }
            let slots = slots(memory, status).ok_or("research slots header invalid")?;
            Ok(slots == held.slots)
        })();
        match identity {
            Err(reason) => return Carried::Failed(reason),
            Ok(false) => return Carried::Miss,
            Ok(true) => {}
        }
        let grown = (|| {
            Ok::<bool, &'static str>(
                inputs.ensure(held.inputs.len())?
                    && bonuses.ensure(held.bonuses.len())?
                    && modifiers.ensure(held.modifiers.len())?,
            )
        })();
        match grown {
            Ok(true) => {}
            Ok(false) => return Carried::Miss,
            Err(reason) => return Carried::Failed(reason),
        }
        inputs[..held.inputs.len()].clone_from_slice(&held.inputs);
        let banked = drift(memory, &held.slot_pointers, cresearch_slot::BANKED_DAYS);
        let progress = if banked.is_partial() {
            Drift::Serial
        } else {
            drift(memory, &held.assigned_pointers, ctechnology::LIVE_PROGRESS)
        };
        if banked.is_partial() || progress.is_partial() {
            engine_native_memory::batch_fallback::record(
                engine_native_memory::batch_fallback::Batch::GovernanceResearchDrift,
            );
        }
        let banked = banked.values();
        let progress = progress.values();
        for (index, &(slot, row)) in held.slots_to_rows.iter().enumerate() {
            let banked = if let Some(&value) = banked.get(index) {
                value
            } else {
                let Some(value) = slot
                    .checked_add(cresearch_slot::BANKED_DAYS)
                    .and_then(|at| read::<i64>(memory, at))
                else {
                    return Carried::Failed("research slot fields unreadable");
                };
                value
            };
            inputs[row].slot.banked_days_raw = banked;
            if let Some(assigned) = held.slot_assigned[index] {
                let (first_index, first_row) = held.first_slot[assigned];
                let value = if let Some(&value) = progress.get(assigned) {
                    value
                } else if first_index < index {
                    inputs[first_row].progress_raw
                } else {
                    let technology = held.inputs[row].technology_pointer;
                    let Some(value) = technology
                        .checked_add(ctechnology::LIVE_PROGRESS)
                        .and_then(|at| read::<i64>(memory, at))
                    else {
                        return Carried::Failed("assigned technology unreadable");
                    };
                    value
                };
                inputs[row].progress_raw = value;
            }
        }
        bonuses[..held.bonuses.len()].clone_from_slice(&held.bonuses);
        modifiers[..held.modifiers.len()].clone_from_slice(&held.modifiers);
        Carried::Rows([held.inputs.len(), held.bonuses.len(), held.modifiers.len()])
    }
}

fn status(memory: &impl Memory, base: usize, country: usize) -> Result<usize, &'static str> {
    let raw = ctechnology_status::copy_status(memory, country)?;
    ctechnology_status::decode_status(base, country, &raw)
}

fn roster(memory: &impl Memory, status: usize) -> Option<Array> {
    Array::read(
        memory,
        status.checked_add(ctechnology_status::TECHNOLOGIES_DATA)?,
        8,
    )
}

fn slots(memory: &impl Memory, status: usize) -> Option<Array> {
    Array::read(
        memory,
        status.checked_add(ctechnology_status::RESEARCH_SLOTS_DATA)?,
        8,
    )
}

fn copy_into<T: Clone + PartialEq>(held: &mut Vec<T>, rows: &[T]) -> Option<()> {
    held.clear();
    if held.capacity() > rows.len().saturating_mul(2).max(16) {
        *held = Vec::new();
    }
    engine_allocation::reserve_exact(held, rows.len()).ok()?;
    held.extend(rows.iter().cloned());
    (held.as_slice() == rows).then_some(())
}

const INLINE_DRIFT: usize = 16;

enum Drift {
    Inline {
        values: [i64; INLINE_DRIFT],
        len: usize,
        partial: bool,
    },
    Complete(Vec<i64>),
    Partial(Vec<i64>),
    Serial,
}
impl Drift {
    fn is_partial(&self) -> bool {
        match self {
            Self::Inline { partial, .. } => *partial,
            Self::Partial(_) => true,
            Self::Complete(_) | Self::Serial => false,
        }
    }
    fn values(&self) -> &[i64] {
        match self {
            Self::Inline { values, len, .. } => &values[..*len],
            Self::Complete(values) | Self::Partial(values) => values,
            Self::Serial => &[],
        }
    }
}
fn drift(memory: &impl Memory, pointers: &[usize], offset: usize) -> Drift {
    if pointers.is_empty() {
        return Drift::Inline {
            values: [0; INLINE_DRIFT],
            len: 0,
            partial: false,
        };
    }
    let fields = [engine_native_memory::memory::RecordField {
        source_offset: offset,
        destination_offset: 0,
        len: 8,
    }];
    let layout = engine_native_memory::memory::RecordLayout::new(&fields, 8).unwrap();
    if pointers.len() <= INLINE_DRIFT {
        let mut bytes = [0_u8; INLINE_DRIFT * 8];
        let done = memory
            .copy_records(
                engine_native_memory::memory::RecordSources::Pointers(pointers),
                &layout,
                &mut bytes[..pointers.len() * 8],
            )
            .min(pointers.len());
        let mut values = [0_i64; INLINE_DRIFT];
        for (dst, chunk) in values.iter_mut().zip(bytes[..done * 8].chunks_exact(8)) {
            *dst = i64::from_le_bytes(chunk.try_into().unwrap());
        }
        return Drift::Inline {
            values,
            len: done,
            partial: done != pointers.len(),
        };
    }
    let storage = engine_allocation::advisory(|| {
        let len = pointers.len().checked_mul(8)?;
        let mut bytes = Vec::new();
        engine_allocation::reserve_exact(&mut bytes, len).ok()?;
        bytes.resize(len, 0);
        let mut values = Vec::new();
        engine_allocation::reserve_exact(&mut values, pointers.len()).ok()?;
        Some((bytes, values))
    });
    let Some((mut bytes, mut values)) = storage else {
        return Drift::Serial;
    };
    let done = memory
        .copy_records(
            engine_native_memory::memory::RecordSources::Pointers(pointers),
            &layout,
            &mut bytes,
        )
        .min(pointers.len());
    values.extend(
        bytes[..done * 8]
            .chunks_exact(8)
            .map(|bytes| i64::from_le_bytes(bytes.try_into().unwrap())),
    );
    if done == pointers.len() {
        Drift::Complete(values)
    } else {
        Drift::Partial(values)
    }
}
