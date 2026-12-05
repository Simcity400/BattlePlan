use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use replay_columnar::envelope::UNIT_ORDINALS;
use replay_columnar::manifest::Status;
use replay_data::rows::{TableId, TagHolderRow};
use replay_recording::cells::TableReader;
use replay_recording::columnar_frames::{Recording, TableCoverage};

use crate::fold;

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

pub type Held = Vec<(u32, Arc<str>)>;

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

pub fn unique(held: &[(u32, Arc<str>)], slot: u32) -> Option<&str> {
    let mut found: Option<&str> = None;
    for (_, tag) in held.iter().filter(|(held, _)| *held == slot) {
        match found {
            None => found = Some(tag),
            Some(prev) if prev == &**tag => {}
            Some(_) => return None,
        }
    }
    found
}

impl Tenures {
    pub fn unavailable(reason: impl Into<Arc<str>>) -> Self {
        Self { list: Vec::new(), unavailable: Some(reason.into()) }
    }

    pub fn new(mut list: Vec<Tenure>) -> Self {
        list.sort_by(|a, b| (a.first, a.slot, &a.tag, a.last).cmp(&(b.first, b.slot, &b.tag, b.last)));
        Self { list, unavailable: None }
    }

    pub fn held_at(&self, hour: i32) -> Result<Held, Arc<str>> {
        if let Some(why) = &self.unavailable {
            return Err(Arc::clone(why));
        }
        Ok(self.list.iter().filter(|tenure| tenure.covers(hour)).map(|tenure| (tenure.slot, Arc::clone(&tenure.tag))).collect())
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

type Lived = Vec<(u128, Vec<(i32, i32)>)>;

fn read(recording: &Recording, stretches: &[(u32, i32, i32)]) -> Result<Vec<Tenure>, String> {
    let mut lived: Vec<(u32, Lived)> = Vec::with_capacity(stretches.len());
    let mut ends: BTreeMap<u32, i32> = BTreeMap::new();
    let mut seen: BTreeMap<u32, BTreeMap<u32, (i32, u128)>> = BTreeMap::new();
    for &(run, first, last) in stretches {
        let held = holders(recording, run, first, last)?;
        let end = ends.entry(run).or_insert(last);
        *end = (*end).max(last);
        let numbers = seen.entry(run).or_default();
        for (key, spans) in &held {
            let number = (key >> 96) as u32;
            if let Some(&(at, _)) = spans.first() {
                let earliest = numbers.entry(number).or_insert((at, *key));
                if at < earliest.0 {
                    *earliest = (at, *key);
                }
            }
        }
        lived.push((run, held));
    }
    let mut names: HashMap<u32, HashMap<u32, Arc<str>>> = HashMap::with_capacity(ends.len());
    for (&run, &end) in &ends {
        names.insert(run, tag_names(recording, run, end, &seen[&run])?);
    }
    let mut pieces: Pieces = BTreeMap::new();
    for (run, held) in lived {
        let named = &names[&run];
        for (key, spans) in held {
            let (number, slot) = ((key >> 96) as u32, (key >> 32) as u32);
            let tag = named.get(&number).cloned().unwrap_or_else(|| unnamed(number));
            pieces.entry((slot, tag)).or_default().extend(spans);
        }
    }
    Ok(merged(pieces))
}

pub type Pieces = BTreeMap<(u32, Arc<str>), Vec<(i32, i32)>>;

pub fn holder(key: u128) -> Option<(u32, u32)> {
    let (number, slot) = ((key >> 96) as u32, (key >> 32) as u32);
    (number != TagHolderRow::UNKNOWN && slot != TagHolderRow::NONE).then_some((number, slot))
}

pub fn unnamed(number: u32) -> Arc<str> {
    Arc::from(format!("tag {number}"))
}

pub fn merged(pieces: Pieces) -> Vec<Tenure> {
    let mut out = Vec::new();
    for ((slot, tag), mut spans) in pieces {
        spans.sort_unstable();
        let mut open: Option<(i32, i32)> = None;
        for (first, last) in spans {
            match &mut open {
                Some((_, end)) if i64::from(first) <= i64::from(*end) + 1 => *end = (*end).max(last),
                _ => {
                    if let Some((first, last)) = open.replace((first, last)) {
                        out.push(Tenure { slot, tag: Arc::clone(&tag), first, last });
                    }
                }
            }
        }
        if let Some((first, last)) = open {
            out.push(Tenure { slot, tag, first, last });
        }
    }
    out
}

fn holders(recording: &Recording, run: u32, first: i32, last: i32) -> Result<Lived, String> {
    let Some(refused) = refused(recording, run, first, last)? else { return Ok(Vec::new()) };
    let lived = replay_lanes::lanes::presences(recording, run, TableId::TagHolders, (0, u128::MAX), i64::from(first), i64::from(last)).map_err(|e| e.to_string())?;
    let mut out = Vec::with_capacity(lived.len());
    for (key, spans) in lived {
        if holder(key).is_none() {
            continue;
        }
        let mut kept = Vec::with_capacity(spans.len());
        for (from, to) in spans {
            let (from, to) = (from.max(i64::from(first)), to.min(i64::from(last)));
            if from <= to {
                subtract((from as i32, to as i32), &refused, &mut kept);
            }
        }
        if !kept.is_empty() {
            out.push((key, kept));
        }
    }
    Ok(out)
}

fn subtract((mut from, to): (i32, i32), refused: &[(i32, i32)], out: &mut Vec<(i32, i32)>) {
    for &(gone, back) in refused {
        if back < from {
            continue;
        }
        if gone > to {
            break;
        }
        if gone > from {
            out.push((from, gone - 1));
        }
        if back >= to {
            return;
        }
        from = back + 1;
    }
    out.push((from, to));
}

fn refused(recording: &Recording, run: u32, first: i32, last: i32) -> Result<Option<Vec<(i32, i32)>>, String> {
    let table = TableId::TagHolders.index();
    let held = recording.run(run).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    match recording.table_coverage(table, run) {
        TableCoverage::Valid => {}
        TableCoverage::WithheldAll(_) => return Ok(None),
        TableCoverage::WithheldBefore { ordinal, .. } => out.push((first, held.first_hour.saturating_add(i32::try_from(ordinal).unwrap_or(i32::MAX)).saturating_sub(1).min(last))),
    }
    let (Some(from), Some(to)) = (held.ordinal(first), held.ordinal(last)) else {
        return Err(format!("the hours {first} to {last} lie outside the run {run} they are recorded in"));
    };
    for block in from / UNIT_ORDINALS..=to / UNIT_ORDINALS {
        let entry = recording.table_entry(run, block, table).map_err(|e| e.to_string())?;
        let hours = u16::try_from(held.block(block as usize).1).map_err(|e| e.to_string())?;
        replay_columnar::unit::reader::statuses(&entry.unit, hours, held.block_first_hour(block), &mut |gone, back, status| {
            if status != Status::Complete && gone <= last && back >= first {
                out.push((gone.max(first), back.min(last)));
            }
        })
        .map_err(|e| e.to_string())?;
    }
    out.retain(|(gone, back)| gone <= back);
    out.sort_unstable();
    Ok(Some(out))
}

fn tag_names(recording: &Recording, run: u32, end: i32, numbers: &BTreeMap<u32, (i32, u128)>) -> Result<HashMap<u32, Arc<str>>, String> {
    let start = recording.run(run).map_err(|e| e.to_string())?.first_hour;
    let ordinal = |hour: i32| u32::try_from(i64::from(hour) - i64::from(start)).map_err(|e| e.to_string());
    let mut out = HashMap::with_capacity(numbers.len());
    let mut unnamed: BTreeMap<i32, Vec<(u32, u128)>> = BTreeMap::new();
    let column = fold::column(TableId::TagNames, "tag");
    let mut names = TableReader::new(recording, run, TableId::TagNames, Some(&[column])).map_err(|e| e.to_string())?;
    names.index_keys();
    names.seek(recording, ordinal(end)?).map_err(|e| e.to_string())?;
    let view = names.view();
    for (&number, &(at, key)) in numbers {
        match names.slot(u128::from(number)).and_then(|slot| view.text(column, slot)).and_then(|id| view.string(id)) {
            Some(text) => {
                out.insert(number, Arc::from(String::from_utf8_lossy(text).as_ref()));
            }
            None => unnamed.entry(at).or_default().push((number, key)),
        }
    }
    if unnamed.is_empty() {
        return Ok(out);
    }
    let column = fold::column(TableId::TagHolders, "tag");
    let mut own = TableReader::new(recording, run, TableId::TagHolders, Some(&[column])).map_err(|e| e.to_string())?;
    own.index_keys();
    for (at, held) in unnamed {
        own.seek(recording, ordinal(at)?).map_err(|e| e.to_string())?;
        let view = own.view();
        for (number, key) in held {
            if let Some(text) = own.slot(key).and_then(|slot| view.text(column, slot)).and_then(|id| view.string(id)).filter(|text| !text.is_empty()) {
                out.insert(number, Arc::from(String::from_utf8_lossy(text).as_ref()));
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
pub(crate) mod stepped {
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::Arc;

    use replay_recording::cells::TableReader;
    use replay_recording::columnar_frames::Recording;

    use super::Tenure;
    use crate::fold::{self, HOLDER_TABLES, Holder, Holding, Hour};

    type Open = BTreeMap<(u32, Arc<str>), i32>;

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

    pub(crate) fn read(recording: &Recording, stretches: &[(u32, i32, i32)]) -> Result<Vec<Tenure>, String> {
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
}
