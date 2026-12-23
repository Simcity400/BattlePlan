use replay_data::rows::{TableId, tables};
use replay_frame::frame::{DecodedFrame, ViewIdentity, view_reads};
use std::{
    collections::BTreeMap,
    io,
    ops::Bound::{Excluded, Unbounded},
    sync::{Arc, Mutex, Weak},
};

#[derive(Clone, Copy)]
pub(crate) enum Clock {
    Stable,
    Hour,
    Relations,
}
struct Dependency {
    table: TableId,
    identity: ViewIdentity,
    fields: u64,
}
struct Entry<V> {
    source: ViewIdentity,
    branch: u64,
    from: i64,
    until: i64,
    dependencies: Vec<Dependency>,
    value: Weak<V>,
}
struct Roots<K, V> {
    by_key: BTreeMap<K, Entry<V>>,
    latest: Option<(K, Arc<V>)>,
    sweep: Option<K>,
}
pub(crate) struct DependencyIndex<K, V> {
    roots: Mutex<Roots<K, V>>,
}
impl<K, V> Default for DependencyIndex<K, V> {
    fn default() -> Self {
        Self {
            roots: Mutex::new(Roots {
                by_key: BTreeMap::new(),
                latest: None,
                sweep: None,
            }),
        }
    }
}
impl<K: Ord + Clone, V> DependencyIndex<K, V> {
    pub(crate) fn project_fields(
        &self,
        frame: &DecodedFrame,
        key: K,
        clock: Clock,
        fields: impl Fn(TableId) -> u64,
        build: impl FnOnce() -> io::Result<V>,
    ) -> io::Result<Arc<V>> {
        self.project_reusing(frame, key, clock, fields, build, |_, _| false)
    }

    pub(crate) fn project_equal_fields(
        &self,
        frame: &DecodedFrame,
        key: K,
        clock: Clock,
        fields: impl Fn(TableId) -> u64,
        build: impl FnOnce() -> io::Result<V>,
    ) -> io::Result<Arc<V>>
    where
        V: PartialEq,
    {
        self.project_reusing(frame, key, clock, fields, build, |a, b| a == b)
    }

    fn project_reusing(
        &self,
        frame: &DecodedFrame,
        key: K,
        clock: Clock,
        fields: impl Fn(TableId) -> u64,
        build: impl FnOnce() -> io::Result<V>,
        equivalent: impl FnOnce(&V, &V) -> bool,
    ) -> io::Result<Arc<V>> {
        let mut roots = self.roots.lock().unwrap_or_else(|error| error.into_inner());
        let next = roots
            .by_key
            .range((roots.sweep.as_ref().map_or(Unbounded, Excluded), Unbounded))
            .next()
            .or_else(|| roots.by_key.first_key_value())
            .map(|(key, entry)| (key.clone(), entry.value.strong_count() == 0));
        if let Some((key, expired)) = next {
            if expired {
                roots.by_key.remove(&key);
            }
            roots.sweep = Some(key);
        }
        let hour = i64::from(frame.hour);
        if let Some(entry) = roots.by_key.get_mut(&key).filter(|entry| {
            entry.source.is(&frame.tables[TableId::Campaign.index()])
                && entry.branch == frame.branch
                && entry.from <= hour
                && hour < entry.until
        }) {
            if entry.dependencies.iter().all(|dependency| {
                let view = &frame.tables[dependency.table.index()];
                dependency
                    .identity
                    .fields_unchanged(view, dependency.fields)
            }) {
                if let Some(value) = entry.value.upgrade() {
                    for dependency in &mut entry.dependencies {
                        let view = &frame.tables[dependency.table.index()];
                        dependency.identity = view.identity();
                        let _ = &**view;
                    }
                    return Ok(value);
                }
            }
        }
        let (value, reads) = view_reads::record(build);
        let value = value?;
        let previous = roots
            .by_key
            .get(&key)
            .filter(|entry| {
                entry.branch == frame.branch
                    && entry.source.is(&frame.tables[TableId::Campaign.index()])
            })
            .and_then(|entry| entry.value.upgrade());
        let value = match previous {
            Some(previous) if equivalent(&previous, &value) => previous,
            _ => Arc::new(value),
        };
        let mut dependencies = Vec::with_capacity(reads.len());
        dependencies.extend(TableId::ALL.iter().filter_map(|&table| {
            let view = &frame.tables[table.index()];
            reads
                .iter()
                .find(|read| read.is(view))
                .map(|identity| Dependency {
                    table,
                    identity: identity.clone(),
                    fields: fields(table),
                })
        }));
        drop(reads);
        let (from, until) = validity(frame, clock, &dependencies);
        if let Some((previous_key, previous)) = roots.latest.take() {
            drop(previous);
            if roots
                .by_key
                .get(&previous_key)
                .is_some_and(|entry| entry.value.strong_count() == 0)
            {
                roots.by_key.remove(&previous_key);
            }
        }
        roots.by_key.insert(
            key.clone(),
            Entry {
                source: frame.tables[TableId::Campaign.index()].identity(),
                branch: frame.branch,
                from,
                until,
                dependencies,
                value: Arc::downgrade(&value),
            },
        );
        roots.latest = Some((key, Arc::clone(&value)));
        Ok(value)
    }
}

fn validity(frame: &DecodedFrame, clock: Clock, reads: &[Dependency]) -> (i64, i64) {
    let (mut from, mut until) = (i64::from(i32::MIN), i64::from(i32::MAX) + 1);
    if matches!(clock, Clock::Hour) {
        return (i64::from(frame.hour), i64::from(frame.hour) + 1);
    }
    if matches!(clock, Clock::Stable) {
        return (from, until);
    }
    let mut cut = |boundary: i32| {
        if boundary <= frame.hour {
            from = from.max(i64::from(boundary));
        } else {
            until = until.min(i64::from(boundary));
        }
    };
    for dependency in reads {
        match dependency.table {
            TableId::Subjects => {
                if let Ok(rows) = viewer_foundation::tables::rows::<tables::Subjects>(frame) {
                    for row in rows
                        .rows()
                        .iter()
                        .filter(|row| row.cancel == 0 && row.end_hour > row.start_hour)
                    {
                        cut(row.end_hour);
                    }
                }
            }
            TableId::WarRelations => {
                if let Ok(rows) =
                    viewer_foundation::tables::rows::<tables::WarRelations>(frame)
                {
                    for row in rows.rows() {
                        cut(row.start_hour);
                        if row.end_hour > row.start_hour {
                            cut(row.end_hour);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    (from, until)
}
