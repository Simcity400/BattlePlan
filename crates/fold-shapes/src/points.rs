use crate::encode::{Encode, put_hour, put_len};

pub type Hour = i32;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Points<V> {
    hours: Vec<Hour>,
    values: Vec<V>,
}

impl<V> Default for Points<V> {
    fn default() -> Self {
        Self { hours: Vec::new(), values: Vec::new() }
    }
}

impl<V: PartialEq> Points<V> {
    pub fn push(&mut self, hour: Hour, value: V) -> bool {
        if let Some(&last) = self.hours.last() {
            assert!(hour > last, "change points arrive in hour order: {hour} after {last}");
            if self.values.last() == Some(&value) {
                return false;
            }
        }
        self.hours.push(hour);
        self.values.push(value);
        true
    }
}

impl<V> Points<V> {
    pub fn at(&self, hour: Hour) -> Option<&V> {
        let after = self.hours.partition_point(|&h| h <= hour);
        after.checked_sub(1).map(|at| &self.values[at])
    }

    pub fn len(&self) -> usize {
        self.hours.len()
    }

    pub fn is_empty(&self) -> bool {
        self.hours.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (Hour, &V)> {
        self.hours.iter().copied().zip(&self.values)
    }

    pub fn changes_after(&self, hour: Hour) -> usize {
        self.hours.len() - self.hours.partition_point(|&h| h <= hour)
    }
}

impl<V: Encode> Encode for Points<V> {
    fn encode(&self, out: &mut Vec<u8>) {
        put_len(out, self.hours.len());
        let mut last = 0;
        for (hour, value) in self.iter() {
            put_hour(out, hour - last);
            last = hour;
            value.encode(out);
        }
    }
}
