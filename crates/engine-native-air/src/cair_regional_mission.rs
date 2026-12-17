
use engine_native_memory::{
    Memory,
    cpdx_array::Array,
    memory::{RecordField, RecordLayout, RecordSources},
    read_slice,
    walk::{Buffer, Outcome},
};
use engine_native::ccountry;
use crate::cstrategic_air;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct WingIdentity {
    pub mission_pointer: usize,
    pub pool: usize,
    pub wing: u64,
    pub owner: u32,
    pub owner_pointer: usize,
    pub owner_slot: u32,
    pub region: Option<u32>,
    pub region_pointer: usize,
    pub mission_mask: u32,
    pub air_base: u64,
    pub base_override: u64,
    pub country_override: i32,
    pub ace: u64,
    pub planes: i32,
    pub eligibility_counter: i32,
    pub eligibility_limit: i32,
    pub fuel_inputs: Option<crate::cair_wing::fuel_inputs::Inputs>,
}

impl WingIdentity {
    pub fn new(
        pointer: usize,
        pool: usize,
        row: &crate::cair_wing::Row,
    ) -> Result<Self, &'static str> {
        Ok(Self {
            mission_pointer: pointer
                .checked_add(crate::cair_wing::MISSION)
                .ok_or("air mission address overflow")?,
            pool,
            wing: row.id,
            eligibility_counter: row.eligibility_counter,
            eligibility_limit: row.eligibility_limit,
            owner: row.owner,
            owner_pointer: row.owner_pointer,
            owner_slot: row.owner_slot,
            region: row.mission_region,
            region_pointer: row.region_pointer,
            mission_mask: row.mission_mask,
            air_base: row.air_base,
            base_override: row.base_override,
            country_override: row.country_override,
            ace: row.ace,
            planes: row.planes,
            fuel_inputs: row.fuel_inputs,
        })
    }

    pub fn effective_country(&self) -> u32 {
        if self.country_override > 0 {
            self.country_override as u32
        } else {
            self.owner
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub wing: u64,
    pub ordinal: u32,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct FailureContext {
    pub country_slot: Option<u32>,
    pub region: Option<u32>,
}

const BATCH: usize = 64;
pub const HEADERS: usize =
    cstrategic_air::ACTIVE_MISSION_REGIONS + 16 - cstrategic_air::REGIONAL_MISSIONS;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Root {
    pub address: usize,
    pub canonical_slot: u32,
    pub headers: [u8; HEADERS],
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Registration {
    pub region: u32,
    pub ordinal: u32,
    pub pointer: usize,
}

pub trait Carry {
    fn plan(&mut self, root: &Root) -> (usize, bool);
    fn held(&self, token: usize) -> &[Registration];
    fn carried(&mut self, token: usize);
    fn record(&mut self, token: usize, registration: Registration);
    fn read(&mut self, token: usize);
}

pub struct Fresh;
impl Carry for Fresh {
    fn plan(&mut self, _: &Root) -> (usize, bool) {
        (0, false)
    }
    fn held(&self, _: usize) -> &[Registration] {
        &[]
    }
    fn carried(&mut self, _: usize) {}
    fn record(&mut self, _: usize, _: Registration) {}
    fn read(&mut self, _: usize) {}
}

const HEADER_FIELDS: [RecordField; 1] = [RecordField {
    source_offset: cstrategic_air::REGIONAL_MISSIONS,
    destination_offset: 0,
    len: HEADERS,
}];
const HEADER_LAYOUT: RecordLayout<'static> =
    RecordLayout::new(&HEADER_FIELDS, HEADERS).expect("valid layout");

fn header(bytes: &[u8; HEADERS], offset: usize, stride: usize) -> Option<Array> {
    let at = offset - cstrategic_air::REGIONAL_MISSIONS;
    Array::from_header(bytes[at..at + 16].try_into().ok()?, stride)
}

pub fn walk(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    wings: &[WingIdentity],
    output: &mut Vec<Row>,
) -> Outcome {
    walk_with_diagnostic(
        memory,
        base,
        game_state,
        wings,
        output,
        &mut FailureContext::default(),
    )
}

pub struct MissionObservation<'a> {
    pub slot: u32,
    pub region: u32,
    pub ordinal: u32,
    pub pointer: usize,
    pub original: Result<&'a WingIdentity, &'static str>,
}

pub trait TransportObserver {
    fn slot(&mut self, _original: cstrategic_air::SlotObservation) {}
    fn root(&mut self, _slot: u32, _pointer: usize, _outer: Result<Array, &'static str>) {}
    fn region(&mut self, _slot: u32, _region: u32, _original: Result<Array, &'static str>) {}
    fn inactive_region(&mut self, slot: u32, region: u32, original: Result<Array, &'static str>) {
        self.region(slot, region, original);
    }
    fn mission<M: Memory>(
        &mut self,
        _memory: &M,
        _countries: &ccountry::Reader<'_, M>,
        _wings: &[WingIdentity],
        _mission: MissionObservation<'_>,
    ) {
    }
    fn complete_regions(&self, _slot: u32) -> bool {
        false
    }
    fn region_attempted(&self, _slot: u32, _region: u32) -> bool {
        false
    }
    fn retire(&mut self) {}
}

struct TransportRetirement<F: FnMut()>(F);
impl<F: FnMut()> Drop for TransportRetirement<F> {
    fn drop(&mut self) {
        (self.0)();
    }
}

struct NoTransport;
impl TransportObserver for NoTransport {}

pub fn walk_with_transport(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    wings: &[WingIdentity],
    output: &mut Vec<Row>,
    failure: &mut FailureContext,
    observer: &mut impl TransportObserver,
) -> Outcome {
    walk_buffer(
        memory,
        base,
        game_state,
        wings,
        Buffer::Growing(output),
        failure,
        observer,
        &mut Fresh,
    )
}

pub fn walk_with_diagnostic(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    wings: &[WingIdentity],
    output: &mut Vec<Row>,
    failure: &mut FailureContext,
) -> Outcome {
    walk_with_transport(
        memory,
        base,
        game_state,
        wings,
        output,
        failure,
        &mut NoTransport,
    )
}

pub fn walk_carried(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    wings: &[WingIdentity],
    output: Buffer<'_, Row>,
    failure: &mut FailureContext,
    carry: &mut impl Carry,
) -> Outcome {
    walk_buffer(
        memory,
        base,
        game_state,
        wings,
        output,
        failure,
        &mut NoTransport,
        carry,
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "the wings come from the caller, and the output, failure context, transport observer and carry are caller-owned"
)]
fn walk_buffer(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    wings: &[WingIdentity],
    mut output: Buffer<'_, Row>,
    failure: &mut FailureContext,
    observer: &mut impl TransportObserver,
    carry: &mut impl Carry,
) -> Outcome {
    let observer = std::cell::RefCell::new(observer);
    *failure = FailureContext::default();
    let result = (|| {
        let countries = ccountry::Reader::new(memory, base, game_state)?;
        let _retirement = TransportRetirement(|| observer.borrow_mut().retire());
        let mut len = 0;
        let mut unread_rows = 0_u32;
        let mut roots = [(0_usize, 0_u32); BATCH];
        let mut pending = 0;
        let mut flush = |roots: &[(usize, u32)]| -> Result<(), &'static str> {
            let mut pointers = [0_usize; BATCH];
            for (pointer, &(address, _)) in pointers.iter_mut().zip(roots) {
                *pointer = address;
            }
            let mut headers = [[0_u8; HEADERS]; BATCH];
            let copied = memory.copy_records(
                RecordSources::Pointers(&pointers[..roots.len()]),
                &HEADER_LAYOUT,
                headers
                    .as_flattened_mut()
                    .get_mut(..roots.len() * HEADERS)
                    .unwrap(),
            );
            for (index, &(_, slot)) in roots.iter().enumerate() {
                let outer = if index < copied {
                    header(
                        &headers[index],
                        cstrategic_air::REGIONAL_MISSIONS,
                        engine_native_memory::cpdx_array::STRIDE,
                    )
                    .ok_or("transport original air region domain invalid")
                } else {
                    Err("transport original air root headers unreadable")
                };
                observer.borrow_mut().root(slot, roots[index].0, outer);
            }
            if copied != roots.len() {
                failure.country_slot = roots.get(copied).map(|&(_, slot)| slot);
                return Err("regional mission headers unreadable");
            }
            for (bytes, &(address, canonical_slot)) in headers.iter().zip(roots) {
                let (token, carryable) = carry.plan(&Root {
                    address,
                    canonical_slot,
                    headers: *bytes,
                });
                if carryable
                    && carried_missions(
                        &countries,
                        canonical_slot,
                        carry.held(token),
                        wings,
                        &mut output,
                        &mut len,
                        &mut unread_rows,
                    )
                {
                    carry.carried(token);
                    continue;
                }
                root_missions(
                    memory,
                    &countries,
                    canonical_slot,
                    bytes,
                    wings,
                    &mut output,
                    &mut len,
                    &mut unread_rows,
                    failure,
                    &mut **observer.borrow_mut(),
                    &mut *carry,
                    token,
                )?;
                carry.read(token);
                let outer = header(
                    bytes,
                    cstrategic_air::REGIONAL_MISSIONS,
                    engine_native_memory::cpdx_array::STRIDE,
                )
                .expect("strict air root domain validated");
                if observer.borrow().complete_regions(canonical_slot) {
                    inactive_regions(memory, outer, canonical_slot, &mut **observer.borrow_mut());
                }
                *failure = FailureContext::default();
            }
            Ok(())
        };
        cstrategic_air::visit_with_slots(
            memory,
            base,
            game_state,
            |root| {
                roots[pending] = (root.address, root.canonical_slot);
                pending += 1;
                if pending == BATCH {
                    flush(&roots)?;
                    pending = 0;
                }
                Ok(())
            },
            |original| observer.borrow_mut().slot(original),
        )?;
        flush(&roots[..pending])?;
        Ok(if unread_rows == 0 {
            Outcome::Rows { len }
        } else {
            Outcome::Truncated { len, unread_rows }
        })
    })();
    result.unwrap_or_else(|reason| Outcome::Unavailable { reason })
}

const REGION_HEADER_FIELDS: [RecordField; 1] = [RecordField {
    source_offset: 0,
    destination_offset: 0,
    len: 16,
}];
const REGION_HEADER_LAYOUT: RecordLayout<'static> =
    RecordLayout::new(&REGION_HEADER_FIELDS, 16).expect("air region header layout");

fn inactive_regions(
    memory: &impl Memory,
    outer: Array,
    slot: u32,
    observer: &mut impl TransportObserver,
) {
    const INVALID: &str = "transport original inactive air region header invalid";
    let mut region = 0;
    while region < outer.count {
        if observer.region_attempted(slot, region) {
            region += 1;
            continue;
        }
        let mut end = region + 1;
        while end < outer.count
            && ((end - region) as usize) < BATCH
            && !observer.region_attempted(slot, end)
        {
            end += 1;
        }
        let count = (end - region) as usize;
        let mut headers = [[0_u8; 16]; BATCH];
        let copied = outer
            .element(region, engine_native_memory::cpdx_array::STRIDE)
            .map_or(0, |first| {
                memory.copy_records(
                    RecordSources::Strided {
                        base: first,
                        stride: engine_native_memory::cpdx_array::STRIDE,
                        count,
                    },
                    &REGION_HEADER_LAYOUT,
                    headers[..count].as_flattened_mut(),
                )
            });
        for (offset, header) in headers[..copied].iter().enumerate() {
            let original = Array::from_header(*header, 8).ok_or(INVALID);
            observer.inactive_region(slot, region + offset as u32, original);
        }
        region += copied as u32;
        if copied < count {
            observer.inactive_region(slot, region, Err(INVALID));
            region += 1;
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "one root's missions write the shared output, counts, failure context, observer and carry"
)]
fn root_missions<M: Memory>(
    memory: &M,
    countries: &ccountry::Reader<'_, M>,
    canonical_slot: u32,
    bytes: &[u8; HEADERS],
    wings: &[WingIdentity],
    output: &mut Buffer<'_, Row>,
    len: &mut usize,
    unread_rows: &mut u32,
    failure: &mut FailureContext,
    observer: &mut impl TransportObserver,
    carry: &mut impl Carry,
    token: usize,
) -> Result<(), &'static str> {
    failure.country_slot = Some(canonical_slot);
    let (Some(outer), Some(all), Some(regions)) = (
        header(
            bytes,
            cstrategic_air::REGIONAL_MISSIONS,
            engine_native_memory::cpdx_array::STRIDE,
        ),
        header(bytes, cstrategic_air::ALL_ACTIVE_MISSIONS, 8),
        header(bytes, cstrategic_air::ACTIVE_MISSION_REGIONS, 4),
    ) else {
        return Err("regional mission header invalid");
    };
    let mut registered = 0_u32;
    let mut ids = [0_u32; BATCH];
    let mut previous = None;
    for first in (0..regions.count).step_by(BATCH) {
        failure.region = None;
        let count = (regions.count - first).min(BATCH as u32);
        engine_native_memory::cpdx_array::copy_u32s(
            memory,
            regions.slice(first, count, 4)?,
            &mut ids[..count as usize],
            "active mission regions unreadable",
        )?;
        for &region in &ids[..count as usize] {
            failure.region = Some(region);
            if previous.is_some_and(|last| region <= last) {
                return Err("active mission regions out of order");
            }
            previous = Some(region);
            let missions = outer
                .element(region, engine_native_memory::cpdx_array::STRIDE)
                .and_then(|at| Array::read(memory, at, 8))
                .ok_or("active mission region vector missing or invalid");
            observer.region(canonical_slot, region, missions);
            let missions = missions?;
            output.ensure(
                len.checked_add(missions.count as usize)
                    .ok_or("regional mission row count overflow")?,
            )?;
            registered = registered
                .checked_add(missions.count)
                .ok_or("regional mission count overflow")?;
            let mut pointers = [0_u8; BATCH * 8];
            for batch in (0..missions.count).step_by(BATCH) {
                let n = (missions.count - batch).min(BATCH as u32) as usize;
                let at = missions
                    .element(batch, 8)
                    .ok_or("regional mission address overflow")?;
                if !read_slice(memory, at, &mut pointers[..n * 8]) {
                    return Err("regional mission vector unreadable");
                }
                for (index, bytes) in pointers[..n * 8].chunks_exact(8).enumerate() {
                    let pointer = usize::try_from(u64::from_le_bytes(bytes.try_into().unwrap()))
                        .map_err(|_| "regional mission pointer overflow")?;
                    let wing = wings
                        .binary_search_by_key(&pointer, |wing| wing.mission_pointer)
                        .map(|index| &wings[index])
                        .map_err(|_| "registered mission missing from AirWings");
                    observer.mission(
                        memory,
                        countries,
                        wings,
                        MissionObservation {
                            slot: canonical_slot,
                            region,
                            ordinal: batch + index as u32,
                            pointer,
                            original: wing,
                        },
                    );
                    let wing = wing?;
                    if wing.region != Some(region)
                        || countries.link(wing.owner)? != Some(canonical_slot)
                    {
                        return Err("registered mission owner or region differs from AirWings");
                    }
                    carry.record(
                        token,
                        Registration {
                            region,
                            ordinal: batch + index as u32,
                            pointer,
                        },
                    );
                    if let Some(destination) = output.get_mut(*len) {
                        *destination = Row {
                            wing: wing.wing,
                            ordinal: batch + index as u32,
                        };
                        *len += 1;
                    } else {
                        *unread_rows = unread_rows
                            .checked_add(1)
                            .ok_or("regional mission row count overflow")?;
                    }
                }
            }
        }
    }
    failure.region = None;
    if registered != all.count {
        return Err("regional and all-active mission counts differ");
    }
    Ok(())
}

fn carried_missions<M: Memory>(
    countries: &ccountry::Reader<'_, M>,
    canonical_slot: u32,
    held: &[Registration],
    wings: &[WingIdentity],
    output: &mut Buffer<'_, Row>,
    len: &mut usize,
    unread_rows: &mut u32,
) -> bool {
    let start = (*len, *unread_rows);
    let agreed = (|| {
        output.ensure(len.checked_add(held.len())?).ok()?;
        for registration in held {
            let wing = wings
                .binary_search_by_key(&registration.pointer, |wing| wing.mission_pointer)
                .ok()
                .map(|index| &wings[index])?;
            if wing.region != Some(registration.region)
                || countries.link(wing.owner).ok()? != Some(canonical_slot)
            {
                return None;
            }
            match output.get_mut(*len) {
                Some(destination) => {
                    *destination = Row {
                        wing: wing.wing,
                        ordinal: registration.ordinal,
                    };
                    *len += 1;
                }
                None => *unread_rows = unread_rows.checked_add(1)?,
            }
        }
        Some(())
    })();
    if agreed.is_none() {
        (*len, *unread_rows) = start;
    }
    agreed.is_some()
}
