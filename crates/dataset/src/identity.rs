use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use scene_style::ColourRole;
use widget_data::Codec as _;
use widget_data::model::{Cell, CodecError, Paint, Reader, Writer};
use widget_data::{Art, Bound, Reason, Text, TextValue};

use crate::later::Later;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    pub name: TextValue,
    pub paint: Paint,
    pub art: Option<Art>,
}

impl Identity {
    pub fn unknown(tag: &str, reason: &str) -> Self {
        let reason = Reason::new(reason).unwrap_or_else(|_| Reason::new("not recorded").expect("fixed reason"));
        let name = match Text::new(tag) {
            Ok(text) => TextValue::Partial { text, reason, bound: Bound::Partial },
            Err(_) => TextValue::NotRecorded(reason),
        };
        Self { name, paint: Paint::Role(ColourRole::Missing), art: None }
    }

    fn no_country() -> Self {
        let reason = Reason::new(VACANT).expect("fixed reason");
        Self { name: TextValue::NotRecorded(reason), paint: Paint::Role(ColourRole::Missing), art: None }
    }

    pub fn cells(&self) -> [Cell; 3] {
        [Cell::Text(self.name.clone()), Cell::Paint(self.paint), self.art.clone().map_or(Cell::Empty, Cell::Art)]
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Look {
    Country(Identity),
    Vacant,
    Ended,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Run {
    from: i32,
    look: Look,
}

const NOT_COVERED: &str = "The recording holds no country identities at this hour";
const NO_TAG: &str = "The recording holds no identity for this country";
const NOT_YET: &str = "The recording holds no identity for this country at this hour";
const VACANT: &str = "This country did not exist at this hour";
const AMBIGUOUS: &str = "Several countries held this tag at this hour";

type Histories = BTreeMap<Option<u32>, Vec<Run>>;

#[derive(Clone, Debug, Default)]
pub struct Identities {
    runs: HashMap<Arc<str>, Histories>,
    known: Vec<(i32, i32)>,
    edges: BTreeSet<i32>,
    unknown: Option<Arc<str>>,
    later: Option<Arc<Later<Identities>>>,
}

const NOT_MADE: &str = "Country identities could not be read from the recording";

impl Identities {
    pub fn unavailable(reason: impl Into<Arc<str>>) -> Self {
        Self { unknown: Some(reason.into()), ..Self::default() }
    }

    pub fn later(make: impl FnOnce() -> Identities + Send + 'static) -> Self {
        Self { later: Some(Arc::new(Later::new(make, || Identities::unavailable(NOT_MADE)))), ..Self::default() }
    }

    fn held(&self) -> &Identities {
        match &self.later {
            Some(later) => later.get().held(),
            None => self,
        }
    }

    pub fn known(&mut self, first: i32, last: i32) {
        if first > last {
            return;
        }
        let at = self.known.partition_point(|&(_, end)| i64::from(end) + 1 < i64::from(first));
        let mut merged = (first, last);
        while let Some(&(from, end)) = self.known.get(at).filter(|&&(from, _)| i64::from(from) <= i64::from(last) + 1) {
            merged = (merged.0.min(from), merged.1.max(end));
            self.known.remove(at);
        }
        self.known.insert(at, merged);
        self.edges.insert(first);
        if let Some(after) = last.checked_add(1) {
            self.edges.insert(after);
        }
    }

    fn covers(&self, hour: i32) -> bool {
        let at = self.known.partition_point(|&(_, end)| end < hour);
        self.known.get(at).is_some_and(|&(from, _)| from <= hour)
    }

    pub fn push(&mut self, tag: &str, from: i32, identity: Identity) {
        self.run(tag, None, from, Look::Country(identity));
    }

    pub fn push_slot(&mut self, tag: &str, slot: u32, from: i32, identity: Identity) {
        self.run(tag, Some(slot), from, Look::Country(identity));
    }

    pub fn vacant(&mut self, tag: &str, from: i32) {
        self.run(tag, None, from, Look::Vacant);
    }

    pub fn vacant_slot(&mut self, tag: &str, slot: u32, from: i32) {
        self.run(tag, Some(slot), from, Look::Vacant);
    }

    pub fn end_slot(&mut self, tag: &str, slot: u32, from: i32) {
        self.run(tag, Some(slot), from, Look::Ended);
    }

    fn run(&mut self, tag: &str, slot: Option<u32>, from: i32, look: Look) {
        let runs = self.runs.entry(Arc::from(tag)).or_default().entry(slot).or_default();
        let at = runs.partition_point(|run| run.from <= from);
        if runs[..at].last().is_some_and(|run| run.look == look) {
            return;
        }
        match runs.get_mut(at) {
            Some(next) if next.look == look => next.from = from,
            _ => runs.insert(at, Run { from, look }),
        }
        self.edges.insert(from);
    }

    pub fn at(&self, tag: &str, hour: i32) -> Identity {
        self.held().at_held(tag, None, hour)
    }

    pub fn at_slot(&self, tag: &str, slot: u32, hour: i32) -> Identity {
        self.held().at_held(tag, Some(slot), hour)
    }

    fn histories(&self, tag: &str, slot: Option<u32>) -> impl Iterator<Item = &[Run]> {
        self.runs.get(tag).into_iter().flat_map(move |histories| {
            let range = match slot {
                Some(_) if histories.contains_key(&slot) => slot..=slot,
                Some(_) => None..=None,
                None => None..=Some(u32::MAX),
            };
            histories.range(range).map(|(_, runs)| runs.as_slice())
        })
    }

    fn at_held(&self, tag: &str, slot: Option<u32>, hour: i32) -> Identity {
        if let Some(reason) = &self.unknown {
            return Identity::unknown(tag, reason);
        }
        if !self.covers(hour) {
            return Identity::unknown(tag, NOT_COVERED);
        }
        let mut found = None;
        let mut missing = NO_TAG;
        let mut vacant = false;
        for runs in self.histories(tag, slot) {
            let at = runs.partition_point(|run| run.from <= hour);
            match runs[..at].last().map(|run| &run.look) {
                Some(Look::Country(identity)) => {
                    if found.replace(identity).is_some() {
                        return Identity::unknown(tag, AMBIGUOUS);
                    }
                }
                Some(Look::Vacant) => vacant = true,
                Some(Look::Ended) | None => missing = NOT_YET,
            }
        }
        match found {
            Some(identity) => identity.clone(),
            None if vacant => Identity::no_country(),
            None => Identity::unknown(tag, missing),
        }
    }

    pub(crate) fn country_from(&self, tag: &str, first: i32, last: i32) -> Option<i32> {
        self.first_country(tag, None, first, last)
    }

    pub(crate) fn country_from_slot(&self, tag: &str, slot: u32, first: i32, last: i32) -> Option<i32> {
        self.first_country(tag, Some(slot), first, last)
    }

    fn first_country(&self, tag: &str, slot: Option<u32>, first: i32, last: i32) -> Option<i32> {
        let mut histories = self.held().histories(tag, slot).peekable();
        if histories.peek().is_none() {
            return Some(first);
        }
        histories.filter_map(|runs| {
            let Some(at) = runs.partition_point(|run| run.from <= first).checked_sub(1) else { return Some(first) };
            runs[at..].iter().take_while(|run| run.from <= last).find(|run| run.look != Look::Vacant).map(|run| run.from.max(first))
        }).min()
    }


    pub fn vacancy_after_slot(&self, tag: &str, slot: u32, hour: i32, through: i32) -> Option<i32> {
        let runs = self.held().histories(tag, Some(slot)).next()?;
        let at = runs.partition_point(|run| run.from <= hour);
        runs[at..].iter().take_while(|run| run.from <= through).find(|run| run.look == Look::Vacant).map(|run| run.from)
    }

    pub(crate) fn appearance_after_slot(&self, tag: &str, slot: u32, hour: i32, through: i32) -> Option<i32> {
        let held = self.held();
        let at = held.known.partition_point(|&(_, end)| end < hour);
        let &(first, last) = held.known.get(at)?;
        if hour < first {
            return (first <= through).then_some(first);
        }
        let next = held.histories(tag, Some(slot)).next().and_then(|runs| {
            runs.get(runs.partition_point(|run| run.from <= hour)).map(|run| run.from)
        });
        next.filter(|&from| from <= last).or_else(|| last.checked_add(1)).filter(|&from| from <= through)
    }

    pub fn holds_country(&self, tag: &str, hour: i32) -> bool {
        self.country_from(tag, hour, hour).is_some()
    }

    pub fn holds_country_at_slot(&self, tag: &str, slot: u32, hour: i32) -> bool {
        self.country_from_slot(tag, slot, hour, hour).is_some()
    }

    pub fn changes_in(&self, after: i32, through: i32) -> bool {
        self.next_change(after, through).is_some()
    }

    pub fn next_change(&self, after: i32, through: i32) -> Option<i32> {
        if after >= through {
            return None;
        }
        self.held().edges.range(after + 1..=through).next().copied()
    }

    pub fn valid_range(&self, hour: i32) -> (i32, i32) {
        let edges = &self.held().edges;
        let first = edges.range(..=hour).next_back().copied().unwrap_or(i32::MIN);
        let last = hour
            .checked_add(1)
            .and_then(|after| edges.range(after..).next().copied())
            .map_or(i32::MAX, |edge| edge.saturating_sub(1));
        (first, last)
    }

    pub fn digest(&self, hash: &mut blake3::Hasher) {
        let this = self.held();
        let text = |hash: &mut blake3::Hasher, text: &str| {
            hash.update(&(text.len() as u64).to_le_bytes());
            hash.update(text.as_bytes());
        };
        text(hash, this.unknown.as_deref().unwrap_or(""));
        for &(first, last) in &this.known {
            hash.update(&first.to_le_bytes());
            hash.update(&last.to_le_bytes());
        }
        let mut tags: Vec<&Arc<str>> = this.runs.keys().collect();
        tags.sort_unstable();
        for tag in tags {
            text(hash, tag);
            for (slot, runs) in &this.runs[tag] {
                if let Some(slot) = slot {
                    hash.update(&slot.to_le_bytes());
                    hash.update(&(runs.len() as u64).to_le_bytes());
                }
                for run in runs {
                    hash.update(&run.from.to_le_bytes());
                    match &run.look {
                        Look::Country(identity) => text(hash, &format!("{:?}|{:?}|{:?}", identity.name, identity.paint, identity.art)),
                        Look::Vacant => text(hash, VACANT),
                        Look::Ended => text(hash, NOT_YET),
                    }
                }
            }
        }
    }

    pub fn len(&self) -> usize {
        self.held().runs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.held().runs.is_empty()
    }

    pub fn made(&self) -> bool {
        self.later.as_ref().is_none_or(|later| later.made())
    }

    pub fn encode(&self, w: &mut Writer) {
        let this = self.held();
        w.opt(&this.unknown, |w, why| w.str(why));
        w.usize(this.known.len());
        for &(first, last) in &this.known {
            w.i64(i64::from(first));
            w.i64(i64::from(last));
        }
        w.usize(this.runs.len());
        for (tag, histories) in &this.runs {
            w.str(tag);
            w.usize(histories.len());
            for (slot, runs) in histories {
                w.opt(slot, |w, &slot| w.u64(u64::from(slot)));
                w.usize(runs.len());
                for run in runs {
                    w.i64(i64::from(run.from));
                    match &run.look {
                        Look::Country(identity) => {
                            w.u8(0);
                            identity.name.encode(w);
                            identity.paint.encode(w);
                            w.opt(&identity.art, |w, art| art.encode(w));
                        }
                        Look::Vacant => w.u8(1),
                        Look::Ended => w.u8(2),
                    }
                }
            }
        }
    }

    pub fn decode(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        let unknown = r.opt(|r| Ok(Arc::<str>::from(r.str()?)))?;
        let mut out = Self { unknown, ..Self::default() };
        let known_len = r.usize()?;
        for _ in 0..known_len {
            let first = i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)?;
            let last = i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)?;
            out.known(first, last);
        }
        let tags_len = r.usize()?;
        out.runs.reserve(tags_len);
        for _ in 0..tags_len {
            let tag = Arc::<str>::from(r.str()?);
            let hist_len = r.usize()?;
            let mut histories = BTreeMap::new();
            for _ in 0..hist_len {
                let slot = r.opt(|r| u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber))?;
                let runs_len = r.usize()?;
                let mut runs = Vec::with_capacity(runs_len);
                for _ in 0..runs_len {
                    let from = i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)?;
                    out.edges.insert(from);
                    let look = match r.u8()? {
                        0 => {
                            let name = TextValue::decode(r)?;
                            let paint = Paint::decode(r)?;
                            let art = r.opt(|r| Art::decode(r))?;
                            Look::Country(Identity { name, paint, art })
                        }
                        1 => Look::Vacant,
                        2 => Look::Ended,
                        tag => return Err(CodecError::BadTag(tag)),
                    };
                    runs.push(Run { from, look });
                }
                histories.insert(slot, runs);
            }
            out.runs.insert(tag, histories);
        }
        Ok(out)
    }
}
