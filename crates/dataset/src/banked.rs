use std::fmt::Debug;

use widget_data::model::{CodecError, Reader, Writer};
use widget_data::{Bound, Fixed, Reason, Value};

use crate::fold::In;
use crate::handover::{Kept, StateKey};

const MISSED: u8 = 0;
const STALE: u8 = 1;
const UNREAD: u8 = 2;
const BEGUN: u8 = 3;

pub struct Banked<K, const N: usize> {
    held: Kept<K, [i64; N]>,
    banked: Kept<K, [i64; N]>,
    flags: Kept<u8, ()>,
    kept_held: bool,
}

impl<K: StateKey + Ord + Debug, const N: usize> Default for Banked<K, N> {
    fn default() -> Self {
        Self { held: Kept::new(), banked: Kept::new(), flags: Kept::new(), kept_held: false }
    }
}

fn put<const N: usize>(counts: &[i64; N], w: &mut Writer) {
    for &count in counts {
        w.i64(count);
    }
}

fn take<const N: usize>(r: &mut Reader<'_>) -> Result<[i64; N], CodecError> {
    let mut counts = [0; N];
    for count in &mut counts {
        *count = r.i64()?;
    }
    Ok(counts)
}

impl<K: StateKey + Ord + Debug, const N: usize> Banked<K, N> {
    pub fn hold(&mut self, key: K, counts: [i64; N]) {
        self.held.insert(key, counts);
    }

    pub fn release(&mut self, key: &K) {
        self.held.remove(key);
    }

    pub fn clear_held(&mut self) {
        self.held.clear();
    }

    pub fn hold_all(&mut self, held: impl IntoIterator<Item = (K, [i64; N])>) {
        let held: std::collections::BTreeMap<K, [i64; N]> = held.into_iter().collect();
        self.held.retain(|key, _| held.contains_key(key));
        for (key, counts) in held {
            if self.held.get(&key) != Some(&counts) {
                self.held.insert(key, counts);
            }
        }
    }

    pub fn read(&mut self, table: &In<'_>, key: impl Fn(u128) -> K, counts: impl Fn(u32) -> [i64; N]) {
        if !table.complete() {
            self.stale();
            return;
        }
        let stale = self.flags.contains_key(&STALE);
        self.fresh();
        if table.whole || table.moved || stale {
            return self.hold_all(table.rows().into_iter().map(|(slot, at)| (key(at), counts(slot))));
        }
        for &(_, at) in table.deleted() {
            self.held.remove(&key(at));
        }
        for (slot, at) in table.touched() {
            self.held.insert(key(at), counts(slot));
        }
    }

    pub fn stale(&mut self) {
        self.flags.insert(STALE, ());
    }

    pub fn fresh(&mut self) {
        self.flags.remove(&STALE);
        self.flags.remove(&UNREAD);
    }

    pub fn unread(&mut self) {
        self.flags.insert(UNREAD, ());
    }

    pub fn miss(&mut self) -> bool {
        if self.missed() {
            return false;
        }
        self.flags.insert(MISSED, ());
        true
    }

    pub fn begun(&self) -> bool {
        self.flags.contains_key(&BEGUN)
    }

    pub fn begin(&mut self, before: impl IntoIterator<Item = (K, [i64; N])>) {
        for (key, counts) in before {
            let held = self.banked.get(&key).copied().unwrap_or([0; N]);
            self.banked.insert(key, std::array::from_fn(|at| held[at].saturating_add(counts[at])));
        }
        self.flags.insert(BEGUN, ());
    }

    pub fn joined(&mut self, missed: bool) {
        let held: Vec<(K, [i64; N])> = self.held.iter().map(|(&key, &counts)| (key, counts)).collect();
        for (key, counts) in held {
            let before = self.banked.get(&key).copied().unwrap_or([0; N]);
            self.banked.insert(key, std::array::from_fn(|at| before[at].saturating_add(counts[at])));
        }
        self.held.clear();
        self.flags.remove(&UNREAD);
        if missed || self.flags.remove(&STALE).is_some() {
            self.flags.insert(MISSED, ());
        }
    }

    pub fn held(&self) -> impl Iterator<Item = (&K, &[i64; N])> + '_ {
        self.held.iter()
    }

    pub fn banked(&self, key: &K) -> Option<&[i64; N]> {
        self.banked.get(key)
    }

    pub fn banked_keys(&self) -> impl Iterator<Item = &K> + '_ {
        self.banked.keys()
    }

    pub fn banked_range<R: std::ops::RangeBounds<K>>(&self, range: R) -> impl Iterator<Item = (&K, &[i64; N])> + '_ {
        self.banked.range(range)
    }

    pub fn total(&self, key: &K, now: [i64; N]) -> [i64; N] {
        let before = self.banked.get(key).copied().unwrap_or([0; N]);
        std::array::from_fn(|at| before[at].saturating_add(now[at]))
    }

    pub fn is_stale(&self) -> bool {
        self.flags.contains_key(&STALE)
    }

    pub fn missed(&self) -> bool {
        self.flags.contains_key(&MISSED)
    }

    pub fn carried(&self) -> bool {
        !self.banked.is_empty() || self.missed()
    }

    pub fn value(&self, total: Fixed, why: &Reason) -> Value {
        if self.missed() { Value::partial(total, why.clone(), Bound::AtLeast) } else { Value::known(total) }
    }

    pub fn settle(&mut self) {
        self.held.settle();
        self.banked.settle();
        self.flags.settle();
    }

    pub fn export(&self, first: u8, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.held.export(first, out, put) && self.banked.export(first + 1, out, put) && self.flags.export(first + 2, out, |_, _| {})
    }

    pub fn import(&mut self, first: u8, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        self.held.import(first, records, take)?;
        self.banked.import(first + 1, records, take)?;
        self.flags.import(first + 2, records, |_| Ok(()))
    }

    pub fn changed(&mut self, first: u8, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let held = self.held.changed(first, out, put);
        let banked = self.banked.changed(first + 1, out, put);
        let flags = self.flags.changed(first + 2, out, |_, _| {});
        held && banked && flags
    }

    pub fn holds_unread(&self) -> bool {
        self.flags.contains_key(&STALE) || self.flags.contains_key(&UNREAD)
    }

    pub fn export_kept(&self, first: u8, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        let held = !self.holds_unread() || self.held.export_packed(first, out, put);
        held && self.banked.export_packed(first + 1, out, put) && self.flags.export_packed(first + 2, out, |_, _| {})
    }

    pub fn import_kept(&mut self, first: u8, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        self.held.import_packed(first, records, take)?;
        self.banked.import_packed(first + 1, records, take)?;
        self.flags.import_packed(first + 2, records, |_| Ok(()))?;
        self.kept_held = self.holds_unread();
        Ok(())
    }

    pub fn changed_kept(&mut self, first: u8, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let banked = self.banked.changed_packed(first + 1, out, put);
        let flags = self.flags.changed_packed(first + 2, out, |_, _| {});
        let held = self.holds_unread();
        let was = std::mem::replace(&mut self.kept_held, held);
        if !banked || !flags {
            return false;
        }
        if held {
            let mut blob = None;
            if !self.held.export_packed(first, &mut |_, bytes| blob = Some(bytes.to_vec()), put) {
                return false;
            }
            out(crate::handover::key(first, 0), blob.as_deref());
        } else if was {
            out(crate::handover::key(first, 0), None);
        }
        true
    }

    pub fn export_tally(&self, first: u8, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.held.export_by_key(first, out, put) && self.banked.export_packed(first + 1, out, put) && self.flags.export_packed(first + 2, out, |_, _| {})
    }

    pub fn import_tally(&mut self, first: u8, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        self.held.import_by_key(first, records, take)?;
        self.banked.import_packed(first + 1, records, take)?;
        self.flags.import_packed(first + 2, records, |_| Ok(()))
    }

    pub fn changed_tally(&mut self, first: u8, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let held = self.held.changed_by_key(first, out, put);
        let banked = self.banked.changed_packed(first + 1, out, put);
        let flags = self.flags.changed_packed(first + 2, out, |_, _| {});
        held && banked && flags
    }

    pub const PARTS: u8 = 3;
}
