use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use replay_recording::cells::TableReader;
use replay_recording::columnar_frames::Recording;

use crate::fold::{self, HOLDER_TABLES, Holder, Holding, Hour};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tenure {
    pub slot: u32,
    pub tag: Arc<str>,
    pub first: i32,
    pub last: i32,
}

impl Tenure {
    pub fn covers(&self, hour: i32) -> bool {
        self.first <= hour && hour <= self.last
    }
}

const UNREAD: &str = "The recording's holder history was not read for this bake, so no value can be given to the country that held its slot";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tenures {
    list: Vec<Tenure>,
    unavailable: Option<Arc<str>>,
}

impl Default for Tenures {
    fn default() -> Self {
        Self::unavailable(UNREAD)
    }
}

type Open = BTreeMap<(u32, Arc<str>), i32>;

impl Tenures {
    pub fn unavailable(reason: impl Into<Arc<str>>) -> Self {
        Self { list: Vec::new(), unavailable: Some(reason.into()) }
    }

    pub fn new(mut list: Vec<Tenure>) -> Self {
        list.sort_by(|a, b| (a.first, a.slot, &a.tag, a.last).cmp(&(b.first, b.slot, &b.tag, b.last)));
        Self { list, unavailable: None }
    }

    pub fn read(recording: &Recording, stretches: &[(u32, i32, i32)]) -> Self {
        match read(recording, stretches) {
            Ok(list) => Self::new(list),
            Err(why) => Self::unavailable(format!("The recording's holder history could not be read: {why}")),
        }
    }

    pub fn list(&self) -> &[Tenure] {
        &self.list
    }

    pub fn why(&self) -> Option<&Arc<str>> {
        self.unavailable.as_ref()
    }

    pub fn digest(&self, hash: &mut blake3::Hasher) {
        let text = |hash: &mut blake3::Hasher, text: &str| {
            hash.update(&(text.len() as u64).to_le_bytes());
            hash.update(text.as_bytes());
        };
        text(hash, self.unavailable.as_deref().unwrap_or(""));
        for tenure in &self.list {
            hash.update(&tenure.slot.to_le_bytes());
            text(hash, &tenure.tag);
            hash.update(&tenure.first.to_le_bytes());
            hash.update(&tenure.last.to_le_bytes());
        }
    }
}

fn held(holding: &Holding, slot: u32) -> Vec<Arc<str>> {
    match holding.holder(slot) {
        None => Vec::new(),
        Some(Holder::One { tag, .. }) => vec![Arc::from(tag)],
        Some(Holder::Many(tags)) => tags.into_iter().map(Arc::from).collect(),
    }
}

fn close(open: &mut Open, out: &mut Vec<Tenure>, last: i32, keep: impl Fn(&(u32, Arc<str>)) -> bool) {
    let ended: Vec<(u32, Arc<str>)> = open.keys().filter(|key| !keep(key)).cloned().collect();
    for key in ended {
        if let Some(first) = open.remove(&key) {
            out.push(Tenure { slot: key.0, tag: key.1, first, last });
        }
    }
}

fn read(recording: &Recording, stretches: &[(u32, i32, i32)]) -> Result<Vec<Tenure>, String> {
    let mut out = Vec::new();
    let mut open: Open = BTreeMap::new();
    let mut joined: Option<i32> = None;
    let map = [0, 1];
    for &(run, first, last) in stretches {
        if joined.is_some_and(|end| end + 1 != first) {
            close(&mut open, &mut out, joined.unwrap_or(first), |_| false);
        }
        let start = recording.run(run).map_or(first, |r| r.first_hour);
        let ordinal = u32::try_from(i64::from(first) - i64::from(start)).map_err(|e| e.to_string())?;
        let mut readers = HOLDER_TABLES
            .iter()
            .map(|input| {
                let columns: Vec<usize> = input.columns.iter().map(|name| fold::column(input.table, name)).collect();
                let mut reader = TableReader::new(recording, run, input.table, Some(&columns)).map_err(|e| e.to_string())?;
                if input.keyed {
                    reader.index_keys();
                }
                reader.seek(recording, ordinal).map_err(|e| e.to_string())?;
                Ok(reader)
            })
            .collect::<Result<Vec<TableReader>, String>>()?;
        let mut holding = Holding::default();
        let mut before = [None, None];
        let mut refused = false;
        for hour in first..=last {
            if hour > first {
                for reader in &mut readers {
                    if !reader.step(recording).map_err(|e| e.to_string())? {
                        return Err(format!("{:?} ended before hour {hour}", reader.table()));
                    }
                }
            }
            let fresh = hour == first;
            let at = Hour::new(hour, fresh, &readers, &map, &before);
            let changed = holding.update(&at.input(0), &at.input(1));
            for (was, reader) in before.iter_mut().zip(&readers) {
                *was = Some(reader.status());
            }
            if holding.refused().is_some() {
                close(&mut open, &mut out, hour - 1, |_| false);
                refused = true;
                continue;
            }
            let slots: BTreeSet<u32> = if fresh || refused { open.keys().map(|(slot, _)| *slot).chain(holding.slots()).collect() } else { changed };
            refused = false;
            for slot in slots {
                let now = held(&holding, slot);
                close(&mut open, &mut out, hour - 1, |(s, tag)| *s != slot || now.contains(tag));
                for tag in now {
                    open.entry((slot, tag)).or_insert(hour);
                }
            }
        }
        joined = Some(last);
    }
    if let Some(last) = joined {
        close(&mut open, &mut out, last, |_| false);
    }
    Ok(out)
}
