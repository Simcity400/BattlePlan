use std::{
    collections::BTreeMap,
    sync::{Arc, OnceLock},
};

pub trait Key: Copy + Ord {
    fn bits(self) -> u64;
}
impl Key for u32 {
    fn bits(self) -> u64 {
        self as u64
    }
}
impl Key for u64 {
    fn bits(self) -> u64 {
        self
    }
}

const CHUNK_SHIFT: u32 = 6;

#[inline]
fn chunk_of<K: Key>(key: K) -> u64 {
    key.bits() >> CHUNK_SHIFT
}

type Chunk<K, V> = Arc<Vec<(K, V)>>;
type Map<K, V> = BTreeMap<u64, Chunk<K, V>>;

pub struct Values<K, V> {
    root: Option<Arc<Map<K, V>>>,
    flat: OnceLock<BTreeMap<K, V>>,
}
impl<K, V> Clone for Values<K, V> {
    fn clone(&self) -> Self {
        Self {
            root: self.root.clone(),
            flat: OnceLock::new(),
        }
    }
}
impl<K, V> Default for Values<K, V> {
    fn default() -> Self {
        Self {
            root: None,
            flat: OnceLock::new(),
        }
    }
}
impl<K: Key, V: Clone + Eq> Values<K, V> {
    pub fn same_root(&self, other: &Self) -> bool {
        match (&self.root, &other.root) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
    pub fn get(&self, key: &K) -> Option<&V> {
        let map = self.root.as_deref()?;
        let chunk = map.get(&chunk_of(*key))?;
        let idx = chunk.binary_search_by_key(key, |(k, _)| *k).ok()?;
        Some(&chunk[idx].1)
    }
    pub fn contains_key(&self, key: &K) -> bool {
        self.get(key).is_some()
    }
    pub fn insert(&mut self, key: K, value: V) {
        if self.get(&key) == Some(&value) {
            return;
        }
        let map = Arc::make_mut(self.root.get_or_insert_with(|| Arc::new(BTreeMap::new())));
        let chunk = Arc::make_mut(map.entry(chunk_of(key)).or_insert_with(|| Arc::new(Vec::new())));
        match chunk.binary_search_by_key(&key, |(k, _)| *k) {
            Ok(idx) => chunk[idx].1 = value,
            Err(idx) => chunk.insert(idx, (key, value)),
        }
        self.flat.take();
    }
    pub fn remove(&mut self, key: &K) {
        if !self.contains_key(key) {
            return;
        }
        let cid = chunk_of(*key);
        let Some(root_arc) = self.root.as_mut() else {
            return;
        };
        let map = Arc::make_mut(root_arc);
        let empty_chunk = if let Some(chunk_arc) = map.get_mut(&cid) {
            let chunk = Arc::make_mut(chunk_arc);
            if let Ok(idx) = chunk.binary_search_by_key(key, |(k, _)| *k) {
                chunk.remove(idx);
            }
            chunk.is_empty()
        } else {
            false
        };
        if empty_chunk {
            map.remove(&cid);
        }
        if map.is_empty() {
            self.root = None;
        }
        self.flat.take();
    }
    pub fn from_iter(values: impl IntoIterator<Item = (K, V)>) -> Self {
        let mut raw: BTreeMap<u64, Vec<(K, V)>> = BTreeMap::new();
        let mut active_id: Option<u64> = None;
        let mut active_vec: Vec<(K, V)> = Vec::new();
        for (k, v) in values {
            let cid = chunk_of(k);
            if active_id != Some(cid) {
                if let Some(prev) = active_id.replace(cid) {
                    raw.insert(prev, std::mem::take(&mut active_vec));
                }
                if let Some(existing) = raw.remove(&cid) {
                    active_vec = existing;
                }
            }
            active_vec.push((k, v));
        }
        if let Some(prev) = active_id {
            raw.insert(prev, active_vec);
        }
        if raw.is_empty() {
            return Self::default();
        }
        let mut map: Map<K, V> = BTreeMap::new();
        for (cid, mut chunk) in raw {
            if chunk.len() > 1 && !chunk.windows(2).all(|w| w[0].0 < w[1].0) {
                chunk.sort_by_key(|(k, _)| *k);
                // Keep the last value for duplicate keys (matching repeated insert semantics).
                let mut write = 0usize;
                for read in 0..chunk.len() {
                    if write > 0 && chunk[write - 1].0 == chunk[read].0 {
                        chunk.swap(write - 1, read);
                    } else {
                        if write != read {
                            chunk.swap(write, read);
                        }
                        write += 1;
                    }
                }
                chunk.truncate(write);
            }
            map.insert(cid, Arc::new(chunk));
        }
        Self {
            root: Some(Arc::new(map)),
            flat: OnceLock::new(),
        }
    }
    pub fn iter(&self) -> Iter<'_, K, V> {
        match self.root.as_deref() {
            Some(map) => Iter {
                outer: Some(map.values()),
                inner: [].iter(),
            },
            None => Iter {
                outer: None,
                inner: [].iter(),
            },
        }
    }
    pub fn keys(&self) -> impl Iterator<Item = &K> {
        self.iter().map(|(k, _)| k)
    }
    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.iter().map(|(_, v)| v)
    }
    pub fn flat(&self) -> &BTreeMap<K, V> {
        self.flat
            .get_or_init(|| self.iter().map(|(k, v)| (*k, v.clone())).collect())
    }
    pub fn changed(&self, previous: &Self, mut visit: impl FnMut(K)) {
        if self.same_root(previous) {
            return;
        }
        match (self.root.as_deref(), previous.root.as_deref()) {
            (None, None) => {}
            (Some(a), None) => {
                for chunk in a.values() {
                    for (k, _) in chunk.iter() {
                        visit(*k);
                    }
                }
            }
            (None, Some(b)) => {
                for chunk in b.values() {
                    for (k, _) in chunk.iter() {
                        visit(*k);
                    }
                }
            }
            (Some(a), Some(b)) => {
                let mut ia = a.iter().peekable();
                let mut ib = b.iter().peekable();
                while let (Some(&(&ca, chunk_a)), Some(&(&cb, chunk_b))) = (ia.peek(), ib.peek()) {
                    match ca.cmp(&cb) {
                        std::cmp::Ordering::Less => {
                            for (k, _) in chunk_a.iter() {
                                visit(*k);
                            }
                            ia.next();
                        }
                        std::cmp::Ordering::Greater => {
                            for (k, _) in chunk_b.iter() {
                                visit(*k);
                            }
                            ib.next();
                        }
                        std::cmp::Ordering::Equal => {
                            if !Arc::ptr_eq(chunk_a, chunk_b) {
                                diff_chunk(chunk_a, chunk_b, &mut visit);
                            }
                            ia.next();
                            ib.next();
                        }
                    }
                }
                for (_, chunk_a) in ia {
                    for (k, _) in chunk_a.iter() {
                        visit(*k);
                    }
                }
                for (_, chunk_b) in ib {
                    for (k, _) in chunk_b.iter() {
                        visit(*k);
                    }
                }
            }
        }
    }
}

fn diff_chunk<K: Key, V: Eq>(a: &[(K, V)], b: &[(K, V)], visit: &mut impl FnMut(K)) {
    let (mut i, mut j) = (0usize, 0usize);
    while i < a.len() && j < b.len() {
        match a[i].0.cmp(&b[j].0) {
            std::cmp::Ordering::Less => {
                visit(a[i].0);
                i += 1;
            }
            std::cmp::Ordering::Greater => {
                visit(b[j].0);
                j += 1;
            }
            std::cmp::Ordering::Equal => {
                if a[i].1 != b[j].1 {
                    visit(a[i].0);
                }
                i += 1;
                j += 1;
            }
        }
    }
    while i < a.len() {
        visit(a[i].0);
        i += 1;
    }
    while j < b.len() {
        visit(b[j].0);
        j += 1;
    }
}

pub struct Iter<'a, K, V> {
    outer: Option<std::collections::btree_map::Values<'a, u64, Chunk<K, V>>>,
    inner: std::slice::Iter<'a, (K, V)>,
}

impl<'a, K, V> Iterator for Iter<'a, K, V> {
    type Item = (&'a K, &'a V);
    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some((k, v)) = self.inner.next() {
                return Some((k, v));
            }
            self.inner = self.outer.as_mut()?.next()?.iter();
        }
    }
}
impl<K: Key + std::fmt::Debug, V: Clone + Eq + std::fmt::Debug> std::fmt::Debug for Values<K, V> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}
impl<K: Key, V: Clone + Eq> PartialEq for Values<K, V> {
    fn eq(&self, other: &Self) -> bool {
        self.same_root(other) || self.iter().eq(other.iter())
    }
}
impl<K: Key, V: Clone + Eq> Eq for Values<K, V> {}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn persistent_paths_patch_delete_and_diff_without_copying_quiet_values() {
        let mut values = Values::from_iter((0u32..5000).map(|key| (key, key as u8)));
        let before = values.clone();
        values.insert(17, 233);
        values.remove(&1023);
        values.insert(9000, 7);
        assert_eq!(before.get(&17), Some(&17));
        assert_eq!(values.get(&17), Some(&233));
        assert_eq!(values.get(&1023), None);
        let mut changed = Vec::new();
        values.changed(&before, |key| changed.push(key));
        changed.sort_unstable();
        assert_eq!(changed, [17, 1023, 9000]);
        let mut oracle = before.flat().clone();
        oracle.insert(17, 233);
        oracle.remove(&1023);
        oracle.insert(9000, 7);
        assert_eq!(values.flat(), &oracle);
    }
    #[test]
    fn full_width_radix_branches_preserve_order_and_changes() {
        for count in [3u64, 1500, 5000] {
            let mut expected: BTreeMap<_, _> = (0..count)
                .map(|key| (key.wrapping_mul(0x9e3779b97f4a7c15), key as u8))
                .chain([(u64::MAX, 4), (1 << 63, 5)])
                .collect();
            let before = Values::from_iter(expected.clone());
            let mut after = before.clone();
            let old = expected.clone();
            for key in [2, (1 << 32) - 1, 1 << 32, 1 << 63, u64::MAX] {
                after.insert(key, 91);
                expected.insert(key, 91);
            }
            after.remove(&0);
            expected.remove(&0);
            let mut changed = Vec::new();
            after.changed(&before, |key| changed.push(key));
            changed.sort_unstable();
            let expected_changes: Vec<_> = old
                .keys()
                .chain(expected.keys())
                .copied()
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .filter(|key| old.get(key) != expected.get(key))
                .collect();
            assert_eq!(changed, expected_changes);
            assert_eq!(before.flat(), &old);
            assert_eq!(after.flat(), &expected);
            for (&key, value) in &expected {
                assert_eq!(after.get(&key), Some(value));
            }
        }
    }
}
