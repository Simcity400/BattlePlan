use super::*;
use engine_native::{corders_group, };
use std::cell::{Cell};

thread_local! {
    pub(super) static SERIAL: Cell<bool> = const { Cell::new(false) };
}

pub(super) fn copy_oob_root_serial(
    job: &mut NavalJob,
    memory: &impl engine_native_memory::Memory,
    base: usize,
    pointer: usize,
) -> bool {
    let log = &mut job.log;
    let own = copy_oob_root_spans(log, memory, pointer);
    copy_theatre_name(log, memory, pointer.checked_add(corders_group::NAME), 0);
    let is_army_group = own[0].map(|start| log.bytes[start]);
    for (index, offset) in [
        corders_group::THEATRE,
        corders_group::THEATER_GROUP,
        corders_group::PARENT,
        corders_group::LEADER,
        corders_group::HQ_PROVIDER,
    ]
    .into_iter()
    .enumerate()
    {
        let target = own[index + 2].and_then(|s| usize::try_from(npool_u64(log, s)).ok());
        if let Some(target) = target.filter(|&p| p != 0) {
            if offset != corders_group::HQ_PROVIDER {
                let identity = nspan(log, memory, Some(target), 16, OOB_MASK);
                if offset == corders_group::THEATRE
                    && identity.is_some_and(|start| {
                        engine_sites::at(base, ctheatre::VTABLE_RVA)
                            .is_some_and(|expected| npool_u64(log, start) == expected as u64)
                            && npool_u64(log, start + 8) as u32 == ctheatre::REFERENCE_TYPE
                    })
                {
                    job.oob_theatres_required = job.oob_theatres.len().saturating_add(1);
                    {
                        if reserve(&mut job.oob_theatres, 1).is_err() {
                            return false;
                        }
                        let required = job
                            .oob_theatres_required
                            .saturating_sub(job.oob_theatre_positions.len());
                        if reserve(&mut job.oob_theatre_positions, required).is_err() {
                            return false;
                        }
                    }
                    if job.oob_theatres.len() == job.oob_theatres.capacity()
                        || job.oob_theatres.len() == job.oob_theatre_positions.capacity()
                    {
                        log.overflowed = true;
                        return false;
                    }
                    job.oob_theatres.push(target);
                }
            }
            if offset == corders_group::PARENT {
                let _ = nspan(
                    log,
                    memory,
                    target.checked_add(corders_group::IS_ARMY_GROUP),
                    1,
                    OOB_MASK,
                );
            }
            if offset == corders_group::HQ_PROVIDER {
                if let Some(unit) =
                    target.checked_sub(engine_native::corders_group_member::HOST_OFFSET)
                {
                    let _ = nspan(log, memory, Some(unit), 32, OOB_MASK);
                }
                let _ = nspan(
                    log,
                    memory,
                    target.checked_add(engine_native::corders_group_member::GROUP),
                    8,
                    OOB_MASK,
                );
            }
        }
    }
    let Some(members_header) = own[7] else {
        return true;
    };
    let mut members_raw = [0u8; 16];
    members_raw.copy_from_slice(&log.bytes[members_header..members_header + 16]);
    let members = match Array::from_header(members_raw, 8) {
        Some(array) => array,
        None => return true,
    };
    for index in 0..members.count {
        let entry_addr = members.data.checked_add((index as usize).saturating_mul(8));
        let member = match nspan(log, memory, entry_addr, 8, OOB_MASK)
            .and_then(|s| usize::try_from(npool_u64(log, s)).ok().filter(|&p| p != 0))
        {
            Some(member) => member,
            None => continue,
        };
        let unit = match member.checked_sub(engine_native::corders_group_member::HOST_OFFSET) {
            Some(unit) => unit,
            None => continue,
        };
        let _ = nspan(log, memory, Some(unit), 32, OOB_MASK);
        let _ = nspan(
            log,
            memory,
            member.checked_add(engine_native::corders_group_member::GROUP),
            8,
            OOB_MASK,
        );
        if log.overflowed {
            return false;
        }
    }
    if is_army_group.is_some_and(|flag| flag != 0) {
        let children_header = match nspan(
            log,
            memory,
            pointer.checked_add(engine_native_parts::carmy_group::MEMBER_DATA),
            16,
            OOB_MASK,
        ) {
            Some(start) => start,
            None => return true,
        };
        let mut children_raw = [0u8; 16];
        children_raw.copy_from_slice(&log.bytes[children_header..children_header + 16]);
        if let Some(children) = Array::from_header(children_raw, 8) {
            for index in 0..children.count {
                let entry_addr = children
                    .data
                    .checked_add((index as usize).saturating_mul(8));
                let child = match nspan(log, memory, entry_addr, 8, OOB_MASK)
                    .and_then(|s| usize::try_from(npool_u64(log, s)).ok().filter(|&p| p != 0))
                {
                    Some(child) => child,
                    None => continue,
                };
                let _ = nspan(log, memory, Some(child), 16, OOB_MASK);
                if log.overflowed {
                    return false;
                }
            }
        }
    }
    if job.theatres_active {
        let _reads = read_accounting::table(TableId::LandTheatreMembers);
        let theater_group = nspan(
            log,
            memory,
            pointer.checked_add(corders_group::THEATER_GROUP),
            8,
            LAND_MEMBERS_MASK,
        )
        .and_then(|s| usize::try_from(npool_u64(log, s)).ok());
        if let Some(theater_group) = theater_group.filter(|&p| p != 0) {
            let _ = nspan(log, memory, Some(theater_group), 16, LAND_MEMBERS_MASK);
        }
    }
    if log.overflowed {
        return false;
    }
    true
}




























