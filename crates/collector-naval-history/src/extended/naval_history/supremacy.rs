use super::*;

const SUPREMACY_MASK: u32 = 0x01;

const SUPREMACY_MIRROR_BATCH: usize = 32;

#[derive(Debug, Default)]
pub struct SupremacyJob {
    pub log: RawLog<SUPREMACY_N>,
    pub game_state: usize,
    pub(super) active: bool,
}

impl SupremacyJob {
    pub fn new() -> Self {
        Self::default()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn fixture() -> Self {
        Self {
            log: RawLog::new(1 << 12, 1 << 20),
            game_state: 0,
            active: false,
        }
    }

    pub fn clear(&mut self) {
        self.log.clear();
        self.game_state = 0;
        self.active = false;
    }

    pub fn grow_for_next(&self) -> bool {
        self.log.grow_for_next()
    }

    pub fn grow(&mut self) {
        self.log.grow();
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct SupremacyCopyReport {
    pub raw_ok: bool,
    pub copy_ticks: [u64; SUPREMACY_N],
}

#[derive(Debug, Clone, Copy)]
pub struct SupremacyCopyContext {
    pub base: usize,
    pub game_state: usize,
    pub hour: i32,
    pub force_full: bool,
}

fn supremacy_pool_u64(log: &RawLog<SUPREMACY_N>, start: usize) -> u64 {
    u64::from_le_bytes(log.bytes[start..start + 8].try_into().unwrap())
}

fn sspan(
    log: &mut RawLog<SUPREMACY_N>,
    memory: &impl engine_native_memory::Memory,
    addr: Option<usize>,
    len: usize,
    mask: u32,
) -> Option<usize> {
    log.take(memory, addr?, len, mask)
}

fn copy_supremacy_pass(
    job: &mut SupremacyJob,
    memory: &impl engine_native_memory::Memory,
    base: usize,
    game_state: usize,
    ticks: &mut [u64; SUPREMACY_N],
) {
    copy_supremacy_pass_mode(job, memory, base, game_state, ticks);
}

fn copy_supremacy_pass_mode(
    job: &mut SupremacyJob,
    memory: &impl engine_native_memory::Memory,
    base: usize,
    game_state: usize,
    ticks: &mut [u64; SUPREMACY_N],
) {
    let _reads = read_accounting::table(TableId::NavalSupremacy);
    job.clear();
    job.active = true;
    job.game_state = game_state;
    job.log.has_bulk = true;
    let started = qpc();
    copy_supremacy_tables(job, memory, base, game_state);
    ticks[0] += elapsed(started);
}

fn copy_supremacy_tables(
    job: &mut SupremacyJob,
    memory: &impl engine_native_memory::Memory,
    base: usize,
    game_state: usize,
) {
    let log = &mut job.log;
    let regions_header = match sspan(
        log,
        memory,
        game_state.checked_add(cgame_state::STRATEGIC_REGIONS),
        16,
        SUPREMACY_MASK,
    ) {
        Some(start) => start,
        None => return,
    };
    let mut raw = [0u8; 16];
    raw.copy_from_slice(&log.bytes[regions_header..regions_header + 16]);
    let regions = match Array::from_header(raw, 8) {
        Some(array) => array,
        None => return,
    };
    if regions.count == 0 {
        return;
    }
    let region_vtable = match engine_sites::at(base, cstrategic_region::VTABLE_RVA) {
        Some(expected) => expected as u64,
        None => return,
    };
    let secondary_vtable = match engine_sites::at(base, cstrategic_region::SECONDARY_VTABLE_RVA) {
        Some(expected) => expected as u64,
        None => return,
    };
    let dominance_vtable = match engine_sites::at(base, cnaval_region_dominance::VTABLE_RVA) {
        Some(expected) => expected as u64,
        None => return,
    };
    let values_vtable = match engine_sites::at(base, cdominance_values::VTABLE_RVA) {
        Some(expected) => expected as u64,
        None => return,
    };
    if regions.count <= 1 {
        return;
    }
    const BATCH: usize = 64;
    const IDENTITY_LEN: usize = cstrategic_region::RUNTIME_SLOT - cstrategic_region::ID + 4;
    const REGION_STRIDE: usize = 16 + IDENTITY_LEN + 8;
    use engine_native_memory::memory::{postern_fields};
    use engine_native::postern_layout::PosternLayout;
    const REGION_FIELDS: [engine_native_memory::memory::RecordField; 3] = [
        engine_native_memory::memory::RecordField {
            source_offset: 0,
            destination_offset: 0,
            len: 16,
        },
        engine_native_memory::memory::RecordField {
            source_offset: cstrategic_region::ID,
            destination_offset: 16,
            len: IDENTITY_LEN,
        },
        engine_native_memory::memory::RecordField {
            source_offset: cstrategic_region::NAVAL_DOMINANCE,
            destination_offset: 16 + IDENTITY_LEN,
            len: 8,
        },
    ];
    const REGION_LAYOUT: PosternLayout = PosternLayout::new(
        &REGION_FIELDS,
        &postern_fields(REGION_FIELDS, cstrategic_region::POSTERN_INSERT),
        REGION_STRIDE,
    );
    const DOMINANCE_FIELDS: [engine_native_memory::memory::RecordField; 2] = [
        engine_native_memory::memory::RecordField {
            source_offset: 0,
            destination_offset: 0,
            len: 16,
        },
        engine_native_memory::memory::RecordField {
            source_offset: cnaval_region_dominance::ENTRIES,
            destination_offset: 16,
            len: 16,
        },
    ];
    const DOMINANCE_LAYOUT: engine_native_memory::memory::RecordLayout<'static> =
        match engine_native_memory::memory::RecordLayout::new(&DOMINANCE_FIELDS, 32) {
            Some(layout) => layout,
            None => unreachable!(),
        };
    let mut ordinal = 1_u32;
    let mut batch_ordinals = [0_u32; BATCH];
    let mut batch_ptrs = [0_usize; BATCH];
    let mut batch_dom_ptrs = [0_usize; BATCH];
    while ordinal < regions.count {
        let chunk = ((regions.count - ordinal) as usize).min(BATCH);
        let Some(ptr_addr) = (ordinal as usize)
            .checked_mul(8)
            .and_then(|offset| regions.data.checked_add(offset))
        else {
            return;
        };
        let Some((ptrs_start, ptrs_copied)) =
            log.take_array_entries(memory, ptr_addr, 8, chunk, SUPREMACY_MASK)
        else {
            return;
        };
        let mut valid = 0_usize;
        for i in 0..ptrs_copied {
            let word = supremacy_pool_u64(log, ptrs_start + i * 8);
            if let Ok(pointer) = usize::try_from(word)
                && pointer != 0
            {
                batch_ordinals[valid] = ordinal + i as u32;
                batch_ptrs[valid] = pointer;
                valid += 1;
            }
        }
        if valid > 0 {
            let Some((reg_start, completed)) = log.take_records(
                memory,
                engine_native_memory::memory::RecordSources::Pointers(&batch_ptrs[..valid]),
                REGION_LAYOUT.current(),
                SUPREMACY_MASK,
            ) else {
                return;
            };
            let reg_full = completed / 3;
            let mut region_stopped = reg_full < valid || log.overflowed;
            let mut dom_valid = 0_usize;
            for i in 0..reg_full {
                let row = reg_start + i * REGION_STRIDE;
                if supremacy_pool_u64(log, row) != region_vtable
                    || supremacy_pool_u64(log, row + 8) != secondary_vtable
                {
                    region_stopped = true;
                    break;
                }
                let region_slot = u32::from_le_bytes(
                    log.bytes[row + 16 + IDENTITY_LEN - 4..row + 16 + IDENTITY_LEN]
                        .try_into()
                        .unwrap(),
                );
                if region_slot != batch_ordinals[i] {
                    region_stopped = true;
                    break;
                }
                let dominance = match usize::try_from(supremacy_pool_u64(
                    log,
                    row + 16 + IDENTITY_LEN,
                ))
                .ok()
                .filter(|&address| address != 0)
                {
                    Some(dominance) => dominance,
                    None => {
                        region_stopped = true;
                        break;
                    }
                };
                batch_dom_ptrs[dom_valid] = dominance;
                dom_valid += 1;
            }
            if dom_valid > 0 {
                let Some((dom_start, dom_completed)) = log.take_records(
                    memory,
                    engine_native_memory::memory::RecordSources::Pointers(
                        &batch_dom_ptrs[..dom_valid],
                    ),
                    &DOMINANCE_LAYOUT,
                    SUPREMACY_MASK,
                ) else {
                    return;
                };
                let dom_full = dom_completed / 2;
                let dom_stopped = dom_full < dom_valid || log.overflowed;
                for i in 0..dom_full {
                    let pointer = batch_ptrs[i];
                    let drow = dom_start + i * 32;
                    if supremacy_pool_u64(log, drow) != dominance_vtable
                        || supremacy_pool_u64(log, drow + cnaval_region_dominance::REGION)
                            != pointer as u64
                    {
                        return;
                    }
                    raw.copy_from_slice(&log.bytes[drow + 16..drow + 32]);
                    let entries = match Array::from_header(raw, naval_dominance_entry::STRIDE) {
                        Some(array) => array,
                        None => return,
                    };
                    if entries.count != 0 {
                        let bulk_start = log.take_bulk(
                            memory,
                            entries.data,
                            entries.count as usize * naval_dominance_entry::STRIDE,
                            SUPREMACY_MASK,
                        );
                        let Some(bulk_start) = bulk_start else {
                            return;
                        };
                        for index in 0..entries.count as usize {
                            let at = bulk_start + index * naval_dominance_entry::STRIDE;
                            let bytes = match log.bytes.get(at..at + naval_dominance_entry::STRIDE)
                            {
                                Some(bytes) => bytes,
                                None => return,
                            };
                            let country = u32::from_le_bytes(
                                bytes[naval_dominance_entry::COUNTRY_KEY
                                    ..naval_dominance_entry::COUNTRY_KEY + 4]
                                    .try_into()
                                    .unwrap(),
                            );
                            let object = &bytes[naval_dominance_entry::VALUES..];
                            if u64::from_le_bytes(object[..8].try_into().unwrap()) != values_vtable
                                || u32::from_le_bytes(
                                    object[cdominance_values::COUNTRY
                                        ..cdominance_values::COUNTRY + 4]
                                        .try_into()
                                        .unwrap(),
                                ) != country
                                || u64::from_le_bytes(
                                    object[cdominance_values::REGION
                                        ..cdominance_values::REGION + 8]
                                        .try_into()
                                        .unwrap(),
                                ) != pointer as u64
                            {
                                return;
                            }
                        }
                    }
                    if log.overflowed {
                        return;
                    }
                }
                if dom_stopped {
                    return;
                }
            }
            if region_stopped {
                return;
            }
        }
        if ptrs_copied < chunk {
            return;
        }
        let _ = SUPREMACY_MIRROR_BATCH;
        ordinal += chunk as u32;
    }
}

pub fn copy_supremacy_refresh(
    memory: &impl Memory,
    ctx: SupremacyCopyContext,
    job: &mut SupremacyJob,
) -> SupremacyCopyReport {
    if !replay_data::cadence::should_walk(TableId::NavalSupremacy, ctx.hour, ctx.force_full) {
        job.clear();
        return SupremacyCopyReport::default();
    }
    let mut ticks = [0u64; SUPREMACY_N];
    copy_supremacy_pass(job, memory, ctx.base, ctx.game_state, &mut ticks);
    SupremacyCopyReport {
        raw_ok: !job.log.overflowed,
        copy_ticks: ticks,
    }
}

impl Captured {
    pub fn fail_supremacy_capture(&mut self, reason: &'static str) {
        self.supremacy.outcome = failed(self.active[0], reason);
        self.supremacy_raw_mode = false;
    }

    pub fn decode_supremacy_payload(
        &mut self,
        base: usize,
        job: &SupremacyJob,
        decode_ticks: &mut [u64; SUPREMACY_N],
    ) {
        self.active[0] = job.active;
        if !job.active {
            self.fail_supremacy_capture(replay_data::cadence::SKIPPED_REASON);
            return;
        }
        let recorded = match collector_raw::raw::Recorded::build(&job.log) {
            Ok(recorded) => recorded,
            Err(reason) => {
                self.fail_supremacy_capture(reason);
                return;
            }
        };
        let started = qpc();
        let walked = cnaval_region_dominance::walk(
            &recorded,
            base,
            job.game_state,
            &mut self.supremacy.rows,
        );
        self.supremacy.outcome = bounded(walked, self.supremacy.rows.len());
        decode_ticks[0] += elapsed(started);
        self.supremacy_raw_mode = false;
    }
}
