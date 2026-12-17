use super::*;
use std::{
    collections::HashMap,
    sync::{Arc, OnceLock, RwLock},
};

pub(super) type Snapshot = Option<Arc<rows::TableRows>>;
#[derive(Default)]
struct Cache {
    entries: Vec<rows::VariantBonusSnapshotRow>,
    indices: HashMap<u64, usize>,
    published: Snapshot,
    dirty: bool,
    payload_bytes: usize,
    published_bytes: usize,
}
static CACHE: OnceLock<RwLock<Cache>> = OnceLock::new();

fn cache_lock() -> &'static RwLock<Cache> {
    CACHE.get_or_init(|| RwLock::new(Cache::default()))
}

fn cache_read() -> std::sync::RwLockReadGuard<'static, Cache> {
    cache_lock()
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn cache() -> std::sync::RwLockWriteGuard<'static, Cache> {
    cache_lock()
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn validate_and_hash(source: &rows::VariantBonusSource) -> Result<u64, &'static str> {
    if source
        .stats
        .iter()
        .any(|entry| entry.index >= engine_sites::stat_count() as u32)
    {
        return Err("applied design bonus stat index outside native metadata");
    }
    Ok(rows::variant_bonus_snapshot_id(source))
}

impl Cache {
    fn lookup(&self, id: u64, source: &rows::VariantBonusSource) -> Option<Result<u64, &'static str>> {
        let index = *self.indices.get(&id)?;
        Some(if self.entries[index].holds(source) {
            Ok(id)
        } else {
            Err("applied design bonus snapshot identity collision")
        })
    }

    fn intern_hashed(
        &mut self,
        id: u64,
        source: &rows::VariantBonusSource,
    ) -> Result<u64, &'static str> {
        if let Some(hit) = self.lookup(id, source) {
            return hit;
        }
        engine_allocation::reserve_map(&mut self.indices, 1)
            .map_err(|_| "design bonus dictionary allocation failed")?;
        engine_allocation::reserve(&mut self.entries, 1)
            .map_err(|_| "design bonus dictionary allocation failed")?;
        let source = rows::NativeValue::try_clone(source)
            .map_err(|_| "design bonus dictionary allocation failed")?;
        self.payload_bytes = self
            .payload_bytes
            .saturating_add(rows::NativeValue::heap_bytes(&source));
        self.indices.insert(id, self.entries.len());
        self.entries
            .push(rows::VariantBonusSnapshotRow::new(id, source));
        self.dirty = true;
        Ok(id)
    }

    #[cfg(test)]
    fn intern(&mut self, source: &rows::VariantBonusSource) -> Result<u64, &'static str> {
        let id = validate_and_hash(source)?;
        self.intern_hashed(id, source)
    }

    fn snapshot(&mut self) -> Result<Snapshot, &'static str> {
        if self.dirty || self.published.is_none() {
            let mut rows = engine_allocation::vec(self.entries.len())
                .map_err(|_| "design bonus dictionary allocation failed")?;
            let mut bytes = rows.capacity() * std::mem::size_of::<rows::VariantBonusSnapshotRow>();
            for row in &self.entries {
                let row = rows::RowCodec::try_clone(row)
                    .map_err(|_| "design bonus dictionary allocation failed")?;
                bytes = bytes.saturating_add(rows::RowCodec::heap_bytes(&row));
                rows.push(row);
            }
            rows.sort_unstable_by_key(|row| row.id);
            self.published = Some(Arc::new(rows::TableRows::VariantBonusSnapshots(rows)));
            self.dirty = false;
            self.published_bytes = bytes;
        }
        Ok(self.published.clone())
    }
}

pub(super) fn intern_source(source: &rows::VariantBonusSource) -> Result<u64, &'static str> {
    let id = validate_and_hash(source)?;
    if let Some(hit) = cache_read().lookup(id, source) {
        return hit;
    }
    cache().intern_hashed(id, source)
}

pub(super) fn intern(
    state: cequipment_variant::VariantDesignState,
) -> Result<rows::VariantDesignState, &'static str> {
    if state.bonus_sources.is_empty() && state.named_sources.is_empty() {
        return Ok(state.with_sources(Vec::new(), Vec::new()));
    }
    let mut ids = engine_allocation::vec(state.bonus_sources.len())
        .map_err(|_| "design bonus reference allocation failed")?;
    for source in &state.bonus_sources {
        ids.push(validate_and_hash(source)?);
    }
    let mut named = engine_allocation::vec(state.named_sources.len())
        .map_err(|_| "design bonus reference allocation failed")?;
    for source in &state.named_sources {
        named.push(validate_and_hash(source)?);
    }
    let all_present = {
        let guard = cache_read();
        let mut ok = true;
        for (&id, source) in ids.iter().zip(&state.bonus_sources) {
            match guard.lookup(id, source) {
                Some(Ok(_)) => {}
                Some(Err(reason)) => return Err(reason),
                None => {
                    ok = false;
                    break;
                }
            }
        }
        if ok {
            for (&id, source) in named.iter().zip(&state.named_sources) {
                match guard.lookup(id, source) {
                    Some(Ok(_)) => {}
                    Some(Err(reason)) => return Err(reason),
                    None => {
                        ok = false;
                        break;
                    }
                }
            }
        }
        ok
    };
    if !all_present {
        let mut guard = cache();
        for (&id, source) in ids.iter().zip(&state.bonus_sources) {
            guard.intern_hashed(id, source)?;
        }
        for (&id, source) in named.iter().zip(&state.named_sources) {
            guard.intern_hashed(id, source)?;
        }
    }
    Ok(state.with_sources(ids, named))
}

pub(super) fn snapshot() -> Result<Snapshot, &'static str> {
    {
        let guard = cache_read();
        if !guard.dirty && let Some(published) = guard.published.as_ref() {
            return Ok(Some(Arc::clone(published)));
        }
    }
    cache().snapshot()
}
pub(super) fn input(snapshot: &Snapshot) -> TableInput {
    match snapshot {
        Some(rows) => TableInput::SharedComplete(Arc::clone(rows)),
        None => unavailable("design bonus snapshots not acquired").into(),
    }
}

pub(super) fn latest(a: &Snapshot, b: &Snapshot) -> Snapshot {
    match (a, b) {
        (Some(a), Some(b)) => Some(Arc::clone(if a.len() >= b.len() { a } else { b })),
        (a, b) => a.clone().or_else(|| b.clone()),
    }
}

pub(super) fn release() {
    if let Some(cache) = CACHE.get() {
        *cache
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Cache::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variant_bonus_snapshots_share_exact_values_and_keep_older_applied_versions() {
        let mut cache = Cache::default();
        let mut source = rows::VariantBonusSource {
            idea: Some(b"synthetic_company".to_vec()),
            idea_token: Some(9),
            stats: vec![rows::VariantStatEntry {
                index: 0,
                value: 20_000,
            }],
            ..Default::default()
        };
        let id = cache.intern(&source).unwrap();
        assert_eq!(cache.intern(&source).unwrap(), id);
        let first = cache.snapshot().unwrap().unwrap();
        assert_eq!(first.len(), 1);
        let quiet = collector_test_support::with_allocations_denied(|| cache.snapshot())
            .unwrap()
            .unwrap();
        assert!(Arc::ptr_eq(&first, &quiet));
        source.stats[0].value = 30_000;
        assert_ne!(cache.intern(&source).unwrap(), id);
        let second = cache.snapshot().unwrap().unwrap();
        assert_eq!(first.len(), 1);
        assert_eq!(second.len(), 2);
        assert_eq!(
            first.rows::<tables::VariantBonusSnapshots>().unwrap()[0]
                .source
                .stats[0]
                .value,
            20_000
        );
        source.stats[0].index = 78;
        assert!(cache.intern(&source).is_err());
        engine_sites::with_postern_1_20_2(|| {
            assert!(cache.intern(&source).is_ok());
            source.stats[0].index = 79;
            assert!(cache.intern(&source).is_err());
        });
    }

    #[test]
    fn a_trait_bonus_keeps_its_own_name_in_its_snapshot() {
        let mut cache = Cache::default();
        let named = |name: &[u8]| rows::VariantBonusSource {
            trait_name: Some(name.to_vec()),
            stats: vec![rows::VariantStatEntry {
                index: 0,
                value: 20_000,
            }],
            ..Default::default()
        };
        let first = cache.intern(&named(b"Tank Enthusiast")).unwrap();
        let second = cache.intern(&named(b"Air Enthusiast")).unwrap();
        assert_ne!(first, second, "two traits with the same stats are two sources, each with its own name");
        assert_eq!(cache.intern(&named(b"Tank Enthusiast")).unwrap(), first);
        let table = cache.snapshot().unwrap().unwrap();
        let held = table.rows::<tables::VariantBonusSnapshots>().unwrap();
        let row = held.iter().find(|row| row.id == first).unwrap();
        assert_eq!(row.trait_name, rows::Recorded::Value(Some(b"Tank Enthusiast".to_vec())));
        assert_eq!(row.source.trait_name, None, "the name is stored in its own column, never in the source's");
        let plain = rows::VariantBonusSource { trait_name: None, ..named(b"") };
        let id = cache.intern(&plain).unwrap();
        let table = cache.snapshot().unwrap().unwrap();
        let row = table.rows::<tables::VariantBonusSnapshots>().unwrap().iter().find(|row| row.id == id).unwrap().clone();
        assert_eq!(row.trait_name, rows::Recorded::Value(None), "a bonus with no trait name records that it has none");
    }
}
