use super::*;
use std::{
    collections::HashMap,
    sync::{Arc, MutexGuard},
};

type Entry = (usize, Arc<rows::VariantDesignState>);
static HELD: OnceLock<Mutex<HashMap<u64, Entry>>> = OnceLock::new();
fn cache() -> MutexGuard<'static, HashMap<u64, Entry>> {
    HELD.get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
pub(in super::super) struct Certified(MutexGuard<'static, HashMap<u64, Entry>>);
impl Certified {
    pub(in super::super) fn len(&self) -> usize {
        self.0.len()
    }
    pub(in super::super) fn get(
        &self,
        source: &native::RegistryRow,
    ) -> Option<Arc<rows::VariantDesignState>> {
        self.0
            .get(&source.id)
            .filter(|(pointer, _)| *pointer == source.pointer())
            .map(|(_, state)| Arc::clone(state))
    }
}
pub(in super::super) fn certified() -> Option<Certified> {
    (native::mutations::WRITER_AUDIT_REFUSAL.is_none()
        && SAVED_BASELINE.load(Ordering::Acquire)
        && SOURCE_BASELINE.load(Ordering::Acquire)
        && LIVENESS_BASELINE.load(Ordering::Acquire)
        && !RECOVER.load(Ordering::Acquire)
        && !pending()
        && active() == 0)
        .then(|| Certified(cache()))
}
pub(in super::super) struct Census {
    proof: CensusProof,
}
pub(in super::super) struct CensusProof {
    revision: u64,
    epoch: u64,
    dependencies: u64,
}
impl CensusProof {
    pub(in super::super) fn is_current(&self) -> bool {
        enabled()
            && active() == 0
            && self.epoch == EPOCH.load(Ordering::Acquire)
            && self.revision == DESIGN_GATE.revision()
            && self.dependencies == CENSUS_REVISION.load(Ordering::Acquire)
            && !repair::pending()
    }
}
impl Census {
    pub(in super::super) fn get(
        &self,
        source: &native::RegistryRow,
    ) -> Option<Arc<rows::VariantDesignState>> {
        {
            let store = STORE
                .get()?
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let watch = store.watched.get(&source.pointer())?;
            if store.epoch != self.proof.epoch
                || watch.id != source.id
                || watch.dirty
                || !sources::certified_bindings().unchanged(source.id, &store.interests)
            {
                return None;
            }
        }
        cache()
            .get(&source.id)
            .filter(|(pointer, _)| *pointer == source.pointer())
            .map(|(_, state)| Arc::clone(state))
    }
    pub(in super::super) fn is_current(&self) -> bool {
        self.proof.is_current()
    }
    pub(in super::super) fn release(self) -> CensusProof {
        self.proof
    }
}
pub(in super::super) fn census() -> Option<Census> {
    let store = STORE
        .get()?
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let revision = DESIGN_GATE.revision();
    let dependencies = CENSUS_REVISION.load(Ordering::Acquire);
    if native::mutations::WRITER_AUDIT_REFUSAL.is_some()
        || !enabled()
        || active() != 0
        || repair::pending()
        || store.epoch != EPOCH.load(Ordering::Acquire)
        || dependencies != CENSUS_BASELINE.load(Ordering::Acquire)
    {
        return None;
    }
    Some(Census {
        proof: CensusProof {
            revision,
            epoch: store.epoch,
            dependencies,
        },
    })
}
pub(super) fn seed(
    registry: &[native::RegistryRow],
    variants: &Variants,
    watches: &HashMap<usize, Watch>,
) -> Result<(), &'static str> {
    let mut held = cache();
    held.retain(|id, (pointer, _)| watches.get(pointer).is_some_and(|watch| watch.id == *id));
    let additional = registry.len().saturating_sub(held.len());
    engine_allocation::reserve_map(&mut held, additional)
        .map_err(|_| "variant held state allocation failed")?;
    for (source, row) in registry.iter().zip(&variants.definitions.rows) {
        if row.identity.id != source.id {
            return Err("variant held state identity mismatch");
        }
        if held.get(&source.id).is_some_and(|(pointer, state)| {
            *pointer == source.pointer() && Arc::ptr_eq(state, &row.design)
        }) {
            continue;
        }
        super::witness::remove(source.pointer());
        held.insert(source.id, (source.pointer(), Arc::clone(&row.design)));
    }
    Ok(())
}
pub(super) fn apply_shared(
    events: &[Event],
    rows: &[rows::VariantChangeRow],
    snapshots: &snapshots::Shared,
) -> Result<(), &'static str> {
    if events.is_empty() {
        return Ok(());
    }
    if events
        .iter()
        .filter(|event| matches!(event.kind, Kind::Design))
        .count()
        != rows
            .iter()
            .filter(|row| row.sources.is_none() && row.organisation.is_none())
            .count()
            + snapshots.len()
    {
        return Err("variant held state event count mismatch");
    }
    let mut held = cache();
    apply_to_shared(&mut held, events, rows, snapshots)
}
fn apply_to_shared(
    held: &mut HashMap<u64, Entry>,
    events: &[Event],
    rows: &[rows::VariantChangeRow],
    snapshots: &snapshots::Shared,
) -> Result<(), &'static str> {
    let mut events = events
        .iter()
        .filter(|event| matches!(event.kind, Kind::Design));
    for change in snapshots.iter(rows) {
        let row = match change? {
            snapshots::Change::Snapshot(snapshot) => {
                let event = events
                    .next()
                    .ok_or("variant held state event count mismatch")?;
                engine_allocation::reserve_map(held, 1)
                    .map_err(|_| "variant held state allocation failed")?;
                held.insert(
                    snapshot.variant,
                    (event.pointer, Arc::clone(&snapshot.value.definition.design)),
                );
                continue;
            }
            snapshots::Change::Row(row) => row,
        };
        if row.organisation.is_some() {
            continue;
        }
        if let Some(sources) = &row.sources {
            let (pointer, previous) = held
                .get(&row.variant)
                .ok_or("variant source change lacks preceding state")?;
            let mut state = rows::NativeValue::try_clone(previous.as_ref())
                .map_err(|_| "variant source change allocation failed")?;
            state.bonus_sources = engine_allocation::copy_vec(&sources.direct)
                .map_err(|_| "variant source change allocation failed")?;
            state.named_sources = engine_allocation::copy_vec(&sources.named)
                .map_err(|_| "variant source change allocation failed")?;
            let pointer = *pointer;
            super::witness::remove(pointer);
            held.insert(row.variant, (pointer, Arc::new(state)));
            continue;
        }
        let event = events
            .next()
            .ok_or("variant held state event count mismatch")?;
        if row.removed {
            held.remove(&row.variant);
            continue;
        }
        if let Some(scalar) = &row.scalar {
            let (pointer, previous) = held
                .get(&row.variant)
                .ok_or("variant scalar has no preceding state")?;
            if *pointer != event.pointer {
                return Err("variant scalar address mismatch");
            }
            if scalar.changes_design() {
                let mut state = rows::NativeValue::try_clone(previous.as_ref())
                    .map_err(|_| "variant scalar allocation failed")?;
                scalar
                    .apply_design(&mut state)
                    .map_err(|_| "variant scalar apply failed")?;
                let pointer = *pointer;
                held.insert(row.variant, (pointer, Arc::new(state)));
            }
            continue;
        }
        let state = if let Some(flags) = row.flags {
            let (pointer, previous) = held
                .get(&row.variant)
                .ok_or("variant held eligibility has no preceding state")?;
            if *pointer != event.pointer {
                return Err("variant held eligibility address mismatch");
            }
            let current = [
                previous.can_upgrade_type,
                previous.can_upgrade_variant,
                previous.can_upgrade_modules,
            ];
            if current == flags {
                continue;
            }
            let mut state = rows::NativeValue::try_clone(previous.as_ref())
                .map_err(|_| "variant held state allocation failed")?;
            state.can_upgrade_type = flags[0];
            state.can_upgrade_variant = flags[1];
            state.can_upgrade_modules = flags[2];
            state
        } else {
            let state = row
                .snapshot
                .as_ref()
                .ok_or("variant held event lacks its snapshot")?
                .definition
                .design
                .require("VariantChanges.design")
                .map_err(|_| "variant held event lacks its design state")?;
            rows::NativeValue::try_clone(state)
                .map_err(|_| "variant held state allocation failed")?
        };
        engine_allocation::reserve_map(held, 1)
            .map_err(|_| "variant held state allocation failed")?;
        held.insert(row.variant, (event.pointer, Arc::new(state)));
    }
    Ok(())
}
pub(super) fn check_lifetimes(events: &[Event]) -> Result<(), &'static str> {
    if !events.iter().any(|event| event.removed) {
        return Ok(());
    }
    let mut retired = std::collections::HashSet::new();
    engine_allocation::reserve_set(&mut retired, events.len())
        .map_err(|_| "variant lifetime dependency allocation failed")?;
    retired.extend(
        events
            .iter()
            .filter(|event| event.removed)
            .map(|event| event.variant),
    );
    if cache()
        .values()
        .any(|(_, state)| state.parent.is_some_and(|id| retired.contains(&id)))
    {
        unobserved!();
        return Err("variant parent identity has a consumed saved binding");
    }
    Ok(())
}
pub(super) fn release() {
    cache().clear();
}
