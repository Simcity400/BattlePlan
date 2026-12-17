
pub struct Recent<K, V, const N: usize> {
    entries: [Option<(K, V)>; N],
    next: usize,
}

impl<K, V, const N: usize> Default for Recent<K, V, N> {
    fn default() -> Self {
        Self {
            entries: std::array::from_fn(|_| None),
            next: 0,
        }
    }
}

impl<K: PartialEq, V: Copy, const N: usize> Recent<K, V, N> {
    pub fn get(&self, key: &K) -> Option<V> {
        self.entries
            .iter()
            .flatten()
            .find(|(k, _)| k == key)
            .map(|&(_, value)| value)
    }

    pub fn insert(&mut self, key: K, value: V) {
        self.entries[self.next] = Some((key, value));
        self.next = (self.next + 1) % N;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn is_empty(&self) -> bool {
        self.entries.iter().all(Option::is_none)
    }
}
