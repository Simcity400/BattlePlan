use std::collections::BTreeMap;
use std::sync::Arc;

use replay_data::rows::TagHolderRow;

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

const UNREAD: &str = "Which country held this over time was not recorded, so no value can be given to a country";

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

    pub fn holds(&self, slot: u32, tag: &str, hour: i32) -> Option<bool> {
        if self.unavailable.is_some() {
            return None;
        }
        Some(self.list.iter().any(|tenure| tenure.slot == slot && &*tenure.tag == tag && tenure.covers(hour)))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn read(recording: &crate::testing::Recording, stretches: &[(u32, i32, i32)]) -> Self {
        use crate::fold::{HOLDER_TABLES, Holder, Holding};
        let mut pieces = Pieces::new();
        for &(run, first, last) in stretches {
            let mut cursor = recording.cursor(run, &HOLDER_TABLES);
            let mut holding = Holding::default();
            for hour in first..=last {
                let at = cursor.at(hour, hour == first);
                holding.update(&at.input(0), &at.input(1));
                if holding.refused().is_some() { continue; }
                for slot in holding.slots() {
                    let mut add = |tag: &str| {
                        let spans = pieces.entry((slot, Arc::from(tag))).or_default();
                        if let Some((_, end)) = spans.last_mut().filter(|(_, end)| end.checked_add(1) == Some(hour)) {
                            *end = hour;
                        } else {
                            spans.push((hour, hour));
                        }
                    };
                    match holding.holder(slot) {
                        Some(Holder::One { tag, .. }) => add(tag),
                        Some(Holder::Many(tags)) => tags.into_iter().for_each(add),
                        None => {}
                    }
                }
            }
        }
        Self::new(merged(pieces))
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
