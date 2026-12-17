
pub(super) struct Keyed<'a, T> {
    rows: &'a [T],
    key: fn(&T) -> u64,
}

impl<T> Clone for Keyed<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Keyed<'_, T> {}

impl<'a, T> Keyed<'a, T> {
    pub(super) fn new(rows: &'a [T], key: fn(&T) -> u64) -> Option<Self> {
        rows.is_sorted_by(|a, b| key(a) < key(b))
            .then_some(Self { rows, key })
    }

    pub(super) fn get(&self, key: u64) -> Option<&'a T> {
        let index = self.rows.binary_search_by_key(&key, self.key).ok()?;
        Some(&self.rows[index])
    }
}
