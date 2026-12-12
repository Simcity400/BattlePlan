use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use scene_style::ColourRole;
use widget_data::model::{Cell, Paint};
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
struct Run {
    from: i32,
    identity: Option<Identity>,
}

const NOT_COVERED: &str = "The recording holds no country identities at this hour";
const NO_TAG: &str = "The recording holds no identity for this country";
const NOT_YET: &str = "The recording holds no identity for this country at this hour";
const VACANT: &str = "This country did not exist at this hour";

#[derive(Clone, Debug, Default)]
pub struct Identities {
    runs: HashMap<Arc<str>, Vec<Run>>,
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
        self.run(tag, from, Some(identity));
    }

    pub fn vacant(&mut self, tag: &str, from: i32) {
        self.run(tag, from, None);
    }

    fn run(&mut self, tag: &str, from: i32, identity: Option<Identity>) {
        let runs = self.runs.entry(Arc::from(tag)).or_default();
        let at = runs.partition_point(|run| run.from <= from);
        if at.checked_sub(1).and_then(|before| runs.get(before)).is_some_and(|run| run.identity == identity) {
            return;
        }
        match runs.get_mut(at) {
            Some(next) if next.identity == identity => next.from = from,
            _ => runs.insert(at, Run { from, identity }),
        }
        self.edges.insert(from);
    }

    pub fn at(&self, tag: &str, hour: i32) -> Identity {
        let this = self.held();
        this.at_held(tag, hour)
    }

    fn at_held(&self, tag: &str, hour: i32) -> Identity {
        if let Some(reason) = &self.unknown {
            return Identity::unknown(tag, reason);
        }
        if !self.covers(hour) {
            return Identity::unknown(tag, NOT_COVERED);
        }
        let Some(runs) = self.runs.get(tag) else { return Identity::unknown(tag, NO_TAG) };
        let at = runs.partition_point(|run| run.from <= hour);
        match at.checked_sub(1).and_then(|at| runs.get(at)) {
            Some(Run { identity: Some(identity), .. }) => identity.clone(),
            Some(Run { identity: None, .. }) => Identity::no_country(),
            None => Identity::unknown(tag, NOT_YET),
        }
    }

    pub fn country_from(&self, tag: &str, first: i32, last: i32) -> Option<i32> {
        let this = self.held();
        let Some(runs) = this.runs.get(tag) else { return Some(first) };
        let Some(at) = runs.partition_point(|run| run.from <= first).checked_sub(1) else { return Some(first) };
        runs[at..].iter().take_while(|run| run.from <= last).find(|run| run.identity.is_some()).map(|run| run.from.max(first))
    }

    pub(crate) fn vacancy_after(&self, tag: &str, hour: i32, through: i32) -> Option<i32> {
        let runs = self.held().runs.get(tag)?;
        let at = runs.partition_point(|run| run.from <= hour);
        runs[at..].iter().take_while(|run| run.from <= through).find(|run| run.identity.is_none()).map(|run| run.from)
    }

    pub fn holds_country(&self, tag: &str, hour: i32) -> bool {
        let this = self.held();
        let Some(runs) = this.runs.get(tag) else { return true };
        let at = runs.partition_point(|run| run.from <= hour);
        at.checked_sub(1).and_then(|at| runs.get(at)).is_none_or(|run| run.identity.is_some())
    }

    pub fn changes_in(&self, after: i32, through: i32) -> bool {
        after < through && self.held().edges.range(after + 1..=through).next().is_some()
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
            for run in &this.runs[tag] {
                hash.update(&run.from.to_le_bytes());
                match &run.identity {
                    Some(identity) => text(hash, &format!("{:?}|{:?}|{:?}", identity.name, identity.paint, identity.art)),
                    None => text(hash, VACANT),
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
}
