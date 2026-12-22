use std::collections::BTreeMap;
use std::sync::Arc;

use replay_data::rows::TagHolderRow;
use widget_data::model::{CodecError, Reader, Writer};

use crate::later::Later;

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

#[derive(Clone, Debug)]
pub struct Tenures {
    list: Vec<Tenure>,
    unavailable: Option<Arc<str>>,
    later: Option<Arc<Later<Tenures>>>,
}

impl PartialEq for Tenures {
    fn eq(&self, other: &Self) -> bool {
        let (this, that) = (self.held(), other.held());
        this.list == that.list && this.unavailable == that.unavailable
    }
}

impl Eq for Tenures {}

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
        Self { list: Vec::new(), unavailable: Some(reason.into()), later: None }
    }

    pub fn new(mut list: Vec<Tenure>) -> Self {
        list.sort_by(|a, b| (a.first, a.slot, &a.tag, a.last).cmp(&(b.first, b.slot, &b.tag, b.last)));
        Self { list, unavailable: None, later: None }
    }

    pub fn later(make: impl FnOnce() -> Tenures + Send + 'static) -> Self {
        Self { list: Vec::new(), unavailable: None, later: Some(Arc::new(Later::new(make, || Tenures::unavailable(UNREAD)))) }
    }

    fn held(&self) -> &Tenures {
        match &self.later {
            Some(later) => later.get().held(),
            None => self,
        }
    }

    pub fn held_at(&self, hour: i32) -> Result<Held, Arc<str>> {
        let this = self.held();
        if let Some(why) = &this.unavailable {
            return Err(Arc::clone(why));
        }
        Ok(this.list.iter().filter(|tenure| tenure.covers(hour)).map(|tenure| (tenure.slot, Arc::clone(&tenure.tag))).collect())
    }

    pub fn holds(&self, slot: u32, tag: &str, hour: i32) -> Option<bool> {
        let this = self.held();
        if this.unavailable.is_some() {
            return None;
        }
        Some(this.list.iter().any(|tenure| tenure.slot == slot && &*tenure.tag == tag && tenure.covers(hour)))
    }

    pub fn list(&self) -> &[Tenure] {
        &self.held().list
    }

    pub fn why(&self) -> Option<&Arc<str>> {
        self.held().unavailable.as_ref()
    }

    pub fn encode(&self, w: &mut Writer) {
        let this = self.held();
        w.opt(&this.unavailable, |w, why| w.str(why));
        w.usize(this.list.len());
        for tenure in &this.list {
            w.u64(u64::from(tenure.slot));
            w.str(&tenure.tag);
            w.i64(i64::from(tenure.first));
            w.i64(i64::from(tenure.last));
        }
    }

    pub fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let unavailable = r.opt(|r| Ok(Arc::<str>::from(r.str()?)))?;
        let count = r.usize()?;
        let mut list = Vec::with_capacity(count);
        for _ in 0..count {
            let slot = u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)?;
            let tag = Arc::<str>::from(r.str()?);
            let first = i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)?;
            let last = i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)?;
            list.push(Tenure { slot, tag, first, last });
        }
        Ok(Self { list, unavailable, later: None })
    }

    pub fn digest(&self, hash: &mut blake3::Hasher) {
        let this = self.held();
        let text = |hash: &mut blake3::Hasher, text: &str| {
            hash.update(&(text.len() as u64).to_le_bytes());
            hash.update(text.as_bytes());
        };
        text(hash, this.unavailable.as_deref().unwrap_or(""));
        for tenure in &this.list {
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
