use engine_native_memory::{Memory, cpdx_array::Array, read, walk::Outcome};
use crate::cfront_section;
use engine_native::corder_instance;
use engine_native_parts::creference_registry;
use engine_sites::Rva;

pub const VTABLE_RVA: Rva = Rva(0x029f_23b0);
pub const REFERENCE_TYPE: u32 = 66;
pub const HANDLE: usize = 8;
pub const SECTIONS: usize = 0x58;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Row {
    pub front: u64,
    pub section_start: usize,
    pub section_len: usize,
}
#[derive(Clone, Copy, Debug)]
pub struct Walk {
    pub outcome: Outcome,
    pub sections: usize,
    pub pairs: usize,
    pub required_sections: usize,
    pub required_pairs: usize,
    pub required_handles: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bound {
    pub result: Result<usize, &'static str>,
    pub plans: usize,
}

impl Bound {
    pub const fn refused(reason: &'static str) -> Self {
        Self {
            result: Err(reason),
            plans: 0,
        }
    }
}

pub fn bound(plans: &[corder_instance::PlanRow], source: Outcome, handles: &mut Vec<u64>) -> Bound {
    let Outcome::Rows { len } = source else {
        return Bound::refused("fronts require a complete army order plan census");
    };
    if len > plans.len() {
        return Bound::refused("front handle scratch capacity exhausted");
    }
    if let Err(reason) = grow_payload(handles, len, "front handle allocation failed") {
        return Bound {
            result: Err(reason),
            plans: len,
        };
    }
    let mut count = 0;
    for plan in &plans[..len] {
        if plan.front_valid != 0 {
            handles[count] = plan.front;
            count += 1;
        }
    }
    handles[..count].sort_unstable();
    Bound {
        result: Ok(count),
        plans: len,
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "the plans and source come from the caller, and each output arena is caller-owned"
)]
pub fn walk(
    memory: &impl Memory,
    base: usize,
    plans: &[corder_instance::PlanRow],
    source: Outcome,
    handles: &mut Vec<u64>,
    output: &mut Vec<Row>,
    sections: &mut Vec<cfront_section::Row>,
    pairs: &mut Vec<u32>,
) -> Walk {
    let bound = bound(plans, source, handles);
    walk_bound(memory, base, bound, handles, output, sections, pairs)
}

pub fn walk_bound(
    memory: &impl Memory,
    base: usize,
    bound: Bound,
    handles: &[u64],
    output: &mut Vec<Row>,
    sections: &mut Vec<cfront_section::Row>,
    pairs: &mut Vec<u32>,
) -> Walk {
    let mut report = Walk {
        outcome: Outcome::Rows { len: 0 },
        sections: 0,
        pairs: 0,
        required_sections: 0,
        required_pairs: 0,
        required_handles: bound.plans,
    };
    let result = (|| {
        let count = bound.result?;
        let handles = handles
            .get(..count)
            .ok_or("front handle scratch capacity exhausted")?;
        grow_payload(output, bound.plans, "front row allocation failed")?;
        let mut stored = 0;
        let mut previous = None;
        for &handle in handles {
            if previous == Some(handle) {
                continue;
            }
            previous = Some(handle);
            if handle as u32 != REFERENCE_TYPE {
                return Err("bound front reference type mismatch");
            }
            let Some(pointer) = creference_registry::resolve(memory, base, handle)? else {
                continue;
            };
            let expected = engine_sites::at(base, VTABLE_RVA).ok_or("front identity mismatch")?;
            if read::<u64>(memory, pointer) != Some(expected as u64)
                || corder_instance::plan_field::<u64>(memory, pointer, HANDLE)? != handle
            {
                return Err("front identity mismatch");
            }
            let at = pointer
                .checked_add(SECTIONS)
                .ok_or("front address overflow")?;
            let roster = Array::read(memory, at, 8).ok_or("front section roster invalid")?;
            let first_section = report.sections;
            report.required_sections = report
                .required_sections
                .checked_add(roster.count as usize)
                .ok_or("front section length overflow")?;
            for index in 0..roster.count {
                let cell = roster
                    .element(index, 8)
                    .ok_or("front section address overflow")?;
                let section = read::<u64>(memory, cell)
                    .filter(|v| *v != 0)
                    .ok_or("front section pointer unreadable")?
                    as usize;
                let (id, array) = cfront_section::header(memory, base, section, pointer)?;
                let words = array.count as usize * 2;
                report.required_pairs = report
                    .required_pairs
                    .checked_add(words)
                    .ok_or("front pair length overflow")?;
                cfront_section::copy_pairs(memory, base, array, pairs, report.pairs)?;
                grow_payload(
                    sections,
                    report.sections + 1,
                    "front section allocation failed",
                )?;
                sections[report.sections] = cfront_section::Row {
                    id,
                    pair_start: report.pairs,
                    pair_len: words,
                };
                report.sections += 1;
                report.pairs += words;
            }
            output[stored] = Row {
                front: handle,
                section_start: first_section,
                section_len: roster.count as usize,
            };
            stored += 1;
        }
        Ok(Outcome::Rows { len: stored })
    })();
    report.outcome = result.unwrap_or_else(|reason| Outcome::Unavailable { reason });
    if matches!(report.outcome, Outcome::Unavailable { .. }) {
        report.required_sections = report.sections;
        report.required_pairs = report.pairs;
    }
    report
}

fn grow_payload<T: Default>(
    output: &mut Vec<T>,
    required: usize,
    reason: &'static str,
) -> Result<(), &'static str> {
    if required > output.len() {
        crate::allocation::reserve(output, required - output.len()).map_err(|_| reason)?;
        output.resize_with(required, T::default);
    }
    Ok(())
}
