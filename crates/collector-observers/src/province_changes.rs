use crate::territory_changes::Changes;
use engine_native::cprovince::{Capture, carry::Counts};
use engine_native_memory::walk::Outcome;
use std::{
    cell::Cell,
    sync::atomic::{AtomicU64, Ordering},
};

static HOURS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
static ROWS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

pub fn walk(
    capture: &mut Capture,
    memory: &impl engine_native_memory::Memory,
    base: usize,
    game_state: usize,
) -> Outcome {
    let take = take(&crate::territory_changes::Observer, capture);
    let outcome = capture.walk_carrying(memory, base, game_state, take);
    if let Outcome::Rows { len } = outcome {
        if let Some(store) = capture.province_store.as_ref() {
            record(store.counts());
        }
        if (capture.province_store.is_some() || capture.area_store.is_some())
            && let Some(last) = capture.rows[..len].last()
        {
            crate::territory_changes::walked_provinces(last.id as usize + 1);
        }
    }
    crate::area_changes::capture(capture, outcome, memory, base, take)
}

pub fn take(changes: &dyn Changes, capture: &mut Capture) -> Option<[u64; 2]> {
    let Capture {
        province_store,
        area_store,
        ..
    } = capture;
    if province_store.is_none() && area_store.is_none() {
        return None;
    }
    let (mut provinces, mut states) = match province_store.as_deref_mut() {
        Some(store) => {
            let (provinces, states) = store.marks_mut();
            (Some(provinces), Some(states))
        }
        None => (None, None),
    };
    let mut areas = area_store.as_deref_mut().map(|store| store.marks());
    for marks in [&mut provinces, &mut states, &mut areas]
        .into_iter()
        .flatten()
    {
        marks.clear();
    }
    let overflow = Cell::new(false);
    let take = changes.take_provinces(
        &mut |id| match u32::try_from(id) {
            Ok(id) => {
                push(&mut provinces, id, &overflow);
                push(&mut areas, id, &overflow);
            }
            Err(_) => overflow.set(true),
        },
        &mut |id| match u32::try_from(id) {
            Ok(id) => push(&mut states, id, &overflow),
            Err(_) => overflow.set(true),
        },
    );
    let building_overflow = Cell::new(false);
    let building_epoch = changes.take_building_provinces(&mut |id| match u32::try_from(id) {
        Ok(id) => push(&mut provinces, id, &building_overflow),
        Err(_) => building_overflow.set(true),
    });
    if let Some(store) = province_store.as_deref_mut() {
        store.set_building_take(building_epoch.filter(|_| !building_overflow.get()));
        let (marks, modifiers) = store.modifier_marks_mut();
        marks.clear();
        let refused = Cell::new(false);
        let mut marks = Some(marks);
        let epoch = changes.take_modifier_states(&mut |id| match u32::try_from(id) {
            Ok(id) => push(&mut marks, id, &refused),
            Err(_) => refused.set(true),
        });
        *modifiers = epoch.filter(|_| !refused.get());
    }
    if overflow.get() { None } else { take }
}

fn push(marks: &mut Option<&mut Vec<u32>>, id: u32, overflow: &Cell<bool>) {
    let Some(marks) = marks else {
        return;
    };
    if overflow.get() {
        return;
    }
    if engine_allocation::advisory(|| engine_allocation::reserve(marks, 1)).is_err() {
        overflow.set(true);
        return;
    }
    marks.push(id);
}

fn record(counts: Counts) {
    let hour = if counts.full {
        0
    } else if counts.quiet {
        1
    } else {
        2
    };
    HOURS[hour].fetch_add(1, Ordering::Relaxed);
    for (total, value) in ROWS
        .iter()
        .zip([counts.carried, counts.read, counts.refreshed])
    {
        total.fetch_add(value, Ordering::Relaxed);
    }
}
