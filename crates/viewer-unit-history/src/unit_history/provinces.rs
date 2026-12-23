use super::{ModelInstance, MovementDelta, Province, ProvinceTargets, Slot, Targets, naval};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

#[derive(Default)]
pub(super) struct Record {
    pub id: u32,
    pub province: Province,
    pub targets: Option<Arc<ProvinceTargets>>,
    pub applied: Option<Arc<ProvinceTargets>>,
    pub has_candidates: bool,
}

impl Record {
    pub fn applied_hour(&self) -> bool {
        match (&self.targets, &self.applied) {
            (Some(hour), Some(applied)) => Arc::ptr_eq(hour, applied),
            (None, None) => true,
            _ => false,
        }
    }

    fn install(&mut self, next: Option<&Arc<ProvinceTargets>>) {
        let kept = match (&self.targets, next) {
            (Some(held), Some(next)) => Arc::ptr_eq(held, next) || **held == **next,
            (None, None) => return,
            _ => false,
        };
        if viewer_scene_base::actor_check::every().is_some() {
            let name = if kept {
                "hour_targets_kept"
            } else {
                "hour_targets_changed"
            };
            viewer_runtime::view_record::add("unit walk", name, 1);
        }
        if !kept {
            self.targets = next.cloned();
        }
    }
}

#[derive(Default)]
pub(super) struct Indices(Vec<u64>);

impl Indices {
    pub fn insert(&mut self, at: usize) {
        let word = at / 64;
        if word >= self.0.len() {
            self.0.resize(word + 1, 0);
        }
        self.0[word] |= 1 << (at % 64);
    }

    pub fn remove(&mut self, at: &usize) {
        if let Some(word) = self.0.get_mut(at / 64) {
            *word &= !(1 << (at % 64));
        }
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.0.iter().all(|&bits| bits == 0)
    }

    pub fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        self.0.iter().enumerate().flat_map(|(word, &bits)| {
            let mut bits = bits;
            std::iter::from_fn(move || {
                (bits != 0).then(|| {
                    let bit = bits.trailing_zeros() as usize;
                    bits &= bits - 1;
                    word * 64 + bit
                })
            })
        })
    }
}

#[derive(Default)]
pub(super) struct Provinces {
    pub records: Vec<Record>,
    pub indices: BTreeMap<u32, usize>,
    pub populated: Indices,
    joined: Option<(Targets, Vec<u32>)>,
}

impl Provinces {
    pub fn ensure(&mut self, ids: impl IntoIterator<Item = u32>) -> bool {
        let before = self.records.len();
        let mut added: Vec<_> = ids
            .into_iter()
            .filter(|id| !self.indices.contains_key(id))
            .collect();
        added.sort_unstable();
        added.dedup();
        if added.is_empty() {
            return false;
        }
        self.records.extend(added.into_iter().map(|id| Record {
            id,
            ..Default::default()
        }));
        self.records.sort_unstable_by_key(|record| record.id);
        self.indices.clear();
        self.populated.clear();
        for (index, record) in self.records.iter().enumerate() {
            self.indices.insert(record.id, index);
            if !record.province.entities.is_empty() {
                self.populated.insert(index);
            }
        }
        self.records.len() != before
    }

    pub(crate) fn install_targets(&mut self, from: &Targets, to: &Targets) -> bool {
        let changed = self.ensure_ascending(to.0.provinces.keys().copied());
        self.install_lands(from, to);
        changed
    }

    fn locate(&self, from: usize, id: u32) -> usize {
        from + self.records[from..].partition_point(|record| record.id < id)
    }

    pub(crate) fn ensure_ascending(&mut self, ids: impl IntoIterator<Item = u32>) -> bool {
        let (mut at, mut last) = (0, None);
        let missing: Vec<_> = ids
            .into_iter()
            .filter(|&id| {
                if last.is_some_and(|last| id < last) {
                    at = 0;
                }
                last = Some(id);
                at = self.locate(at, id);
                self.records.get(at).is_none_or(|record| record.id != id)
            })
            .collect();
        !missing.is_empty() && self.ensure(missing)
    }

    pub(crate) fn install_lands(&mut self, from: &Targets, to: &Targets) {
        let mut old = from.0.provinces.keys().copied().peekable();
        let mut new = to.0.provinces.iter().peekable();
        let mut at = 0;
        loop {
            let id = match (old.peek(), new.peek()) {
                (None, None) => break,
                (Some(&id), None) | (None, Some(&(&id, _))) => id,
                (Some(&a), Some(&(&b, _))) => a.min(b),
            };
            let was = old.next_if_eq(&id).is_some();
            let next = new.next_if(|&(&key, _)| key == id).map(|(_, prepared)| prepared);
            let lands = next.map(|prepared| Arc::clone(&prepared.lands));
            at = self.locate(at, id);
            let index = if self.records.get(at).is_some_and(|record| record.id == id) {
                at
            } else {
                self.indices[&id]
            };
            let province = &mut self.records[index].province;
            match lands {
                Some(lands) => province.lands = lands,
                None if was => province.lands = Arc::default(),
                None => {}
            }
        }
    }

    pub(crate) fn prepare_inputs(&mut self, targets: &Targets, naval: &naval::History) {
        let _join_span = viewer_gpu::profiling::span("units_prepare_inputs");
        self.join_sparse(targets, naval);
    }

    fn join_by_merge(&mut self, targets: &Targets, naval: &naval::History) {
        let mut prepared = targets.0.provinces.iter().peekable();
        let mut candidates = naval.candidate_provinces().peekable();
        for record in &mut self.records {
            let id = record.id;
            while prepared.next_if(|&(&key, _)| key < id).is_some() {}
            record.install(prepared.next_if(|&(&key, _)| key == id).map(|(_, joined)| joined));
            while candidates.next_if(|&key| key < id).is_some() {}
            record.has_candidates = candidates.next_if_eq(&id).is_some();
        }
    }

    fn join_sparse(&mut self, targets: &Targets, naval: &naval::History) {
        let candidates: Vec<u32> = naval.candidate_provinces().collect();
        let Some((joined, joined_candidates)) = self.joined.take() else {
            self.join_by_merge(targets, naval);
            self.joined = Some((targets.clone(), candidates));
            return;
        };
        let mut ids: Vec<u32> = joined
            .0
            .provinces
            .keys()
            .copied()
            .chain(joined_candidates)
            .chain(targets.0.provinces.keys().copied())
            .chain(candidates.iter().copied())
            .collect();
        ids.sort_unstable();
        ids.dedup();
        let mut prepared = targets.0.provinces.iter().peekable();
        let mut current = candidates.iter().copied().peekable();
        let (mut at, mut complete) = (0, true);
        for id in ids {
            at = self.locate(at, id);
            let Some(record) = self.records.get_mut(at).filter(|record| record.id == id) else {
                complete = false;
                break;
            };
            while prepared.next_if(|&(&key, _)| key < id).is_some() {}
            record.install(prepared.next_if(|&(&key, _)| key == id).map(|(_, joined)| joined));
            while current.next_if(|&key| key < id).is_some() {}
            record.has_candidates = current.next_if_eq(&id).is_some();
        }
        if !complete {
            self.join_by_merge(targets, naval);
        }
        self.joined = Some((targets.clone(), candidates));
    }

    pub fn get(&self, id: &u32) -> Option<&Province> {
        self.indices.get(id).map(|&at| &self.records[at].province)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&u32, &Province)> {
        self.records
            .iter()
            .map(|record| (&record.id, &record.province))
    }

    pub fn keys(&self) -> impl Iterator<Item = &u32> {
        self.iter().map(|(id, _)| id)
    }

    pub fn reset(&mut self, selected: Option<&BTreeSet<u32>>) {
        for (at, record) in self.records.iter_mut().enumerate() {
            if selected.is_none_or(|ids| ids.contains(&record.id)) {
                record.province = Province {
                    land_cursor: record.province.land_cursor,
                    lands: std::mem::take(&mut record.province.lands),
                    ..Default::default()
                };
                record.applied = None;
                self.populated.remove(&at);
            }
        }
    }

    pub(super) fn standing(
        &self,
        into: &mut Vec<(usize, ModelInstance)>,
        moving: &mut Vec<(usize, MovementDelta)>,
        movement: &[(Slot, MovementDelta)],
    ) {
        for at in self.populated.iter() {
            for (slot, entity) in &self.records[at].province.entities {
                let delta = movement
                    .binary_search_by_key(slot, |entry| entry.0)
                    .ok()
                    .map(|index| movement[index].1);
                for part in entity.placed() {
                    if let Some(delta) = delta {
                        moving.push((into.len(), delta));
                    }
                    into.push(part);
                }
            }
        }
    }
}

impl std::ops::Index<&u32> for Provinces {
    type Output = Province;
    fn index(&self, id: &u32) -> &Self::Output {
        self.get(id).unwrap()
    }
}
