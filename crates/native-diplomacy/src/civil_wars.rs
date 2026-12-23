use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::fold::{self, Facts, HOLDER_TABLES, Holding, Hour, In, Input, Seed};
use dataset::stream::{Dark, Kind, Stream, StreamDataset};
use dataset::stream_out::HistoryOut;
use dataset::{Cadence, Descriptor, Instance, Shape, handover};
use game_model::civil_wars::is_at_war;
use replay_data::event_feed_rows::EventFeedSource;
use replay_data::rows::TableId;

pub(crate) static CIVIL_WARS: Descriptor = Descriptor {
    name: "diplomacy.civil-wars",
    version: 2,
    title: "Civil wars",
    shape: Shape::History,
    key: "Unordered held country slot pair (low_slot << 32 | high_slot) with lane low_slot and id 1 (annexations read) for each active civil-war pair listed in CountryCivilWars while at least one side owns a state in CountryCounterInputs; an annexation FeedEvents read at the hour between two slots that were sides of a listing at the hour or the hour before, keyed (1 << 63 | annexed_slot << 32 | annexer_slot) with lane annexer_slot, a run of that one hour",
    columns: &[],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "An hour the recording does not cover, or covers with CountryCivilWars or who holds each tag not complete, or with active civil-war listings while CountryCounterInputs is not complete, or holds an unreadable target or state count, ends every run unseen and is a gap in the history; so does an hour a listing ends while FeedEvents is not complete, since its annexations are not known; a listing whose endpoint no held slot holds at the hour has no run then",
};

const FEED_FIELDS: [&str; 4] = ["read_hour", "kind", "actor_slot", "target_slot"];

const INPUTS: [Input; 5] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    Input { table: TableId::CountryCivilWars, columns: &["target"], keyed: false },
    Input { table: TableId::CountryCounterInputs, columns: &["owned_state_count"], keyed: false },
    Input { table: TableId::FeedEvents, columns: &FEED_FIELDS, keyed: false },
];

pub static DATASET: StreamDataset = StreamDataset { descriptor: &CIVIL_WARS, inputs: &INPUTS, kind: Kind::History, seed: Seed::HourBefore, open, stored: dataset::Stored::Form(dataset::form::Form::new(dataset::form::Shape::Spans, dataset::form::Carry::Local, dataset::form::Served::Windows)) };

pub(crate) const UNREADABLE_WAR: &str = "The country a civil war targets was not recorded at this hour";
pub(crate) const UNREADABLE_STATES: &str = "A country's owned states were not recorded at this hour";

fn open(_: &Instance, _: &Facts) -> Box<dyn Stream> {
    Box::new(CivilWars::default())
}

pub(crate) const READS_ANNEXATIONS: i64 = 1;
const ANNEXATION: u64 = 1 << 63;

pub(crate) const fn annexation_key(annexer: u32, annexed: u32) -> u64 {
    ANNEXATION | ((annexed as u64) << 32) | annexer as u64
}

pub(crate) const fn annexation_of(key: u64) -> Option<(u32, u32)> {
    if key & ANNEXATION == 0 {
        return None;
    }
    Some((key as u32, ((key & !ANNEXATION) >> 32) as u32))
}

pub(crate) const fn civil_war_key(a: u32, b: u32) -> u64 {
    let (low, high) = if a <= b { (a, b) } else { (b, a) };
    ((low as u64) << 32) | (high as u64)
}

pub(crate) const fn civil_war_a(key: u64) -> u32 {
    (key >> 32) as u32
}

pub(crate) const fn civil_war_b(key: u64) -> u32 {
    (key & (u32::MAX as u64)) as u32
}

pub struct CivilWars {
    out: HistoryOut,
    cols: [usize; 2],
    feed: [usize; 4],
    holding: Holding,
    seen_holding: u64,
    wars: BTreeMap<u128, (u32, u32)>,
    wars_complete: bool,
    owned: BTreeMap<u32, i64>,
    owned_complete: bool,
    placed: BTreeSet<u64>,
    annexed: BTreeSet<u64>,
}

impl Default for CivilWars {
    fn default() -> Self {
        Self {
            out: HistoryOut::new(),
            cols: [
                fold::column(TableId::CountryCivilWars, "target"),
                fold::column(TableId::CountryCounterInputs, "owned_state_count"),
            ],
            feed: FEED_FIELDS.map(|field| fold::column(TableId::FeedEvents, field)),
            holding: Holding::default(),
            seen_holding: u64::MAX,
            wars: BTreeMap::new(),
            wars_complete: false,
            owned: BTreeMap::new(),
            owned_complete: false,
            placed: BTreeSet::new(),
            annexed: BTreeSet::new(),
        }
    }
}

impl CivilWars {
    fn dark(&mut self, dark: Dark) {
        self.wars.clear();
        self.wars_complete = false;
        self.owned.clear();
        self.owned_complete = false;
        self.placed.clear();
        self.annexed.clear();
        self.out.dark(dark);
    }

    fn sides(&self) -> BTreeSet<u32> {
        self.placed.iter().flat_map(|&key| [civil_war_a(key), civil_war_b(key)]).collect()
    }

    fn annexations(&mut self, events: &In<'_>, hour: i32, sides: &BTreeSet<u32>) {
        let [read, kind, actor, target] = self.feed;
        let source = if events.whole && !events.resumed { events.rows() } else { events.touched() };
        for (slot, _) in source {
            if events.number(kind, slot) != Some(i64::from(EventFeedSource::Annex as u8)) || events.number(read, slot) != Some(i64::from(hour)) {
                continue;
            }
            let side = |column: usize| events.number(column, slot).and_then(|v| u32::try_from(v).ok()).filter(|slot| sides.contains(slot));
            let (Some(annexer), Some(annexed)) = (side(actor), side(target)) else { continue };
            if annexer != annexed && annexed < 1 << 31 {
                let key = annexation_key(annexer, annexed);
                self.out.present(key, u64::from(annexer), 0, true);
                self.annexed.insert(key);
            }
        }
    }

    fn update_wars(&mut self, wars_in: &In<'_>, listing: bool) -> Result<bool, &'static str> {
        let whole = listing || !self.wars_complete || wars_in.whole;
        let source = if whole { wars_in.rows() } else { wars_in.touched() };
        let mut read = Vec::with_capacity(source.len());
        for (slot, key) in source {
            let Some(target) = wars_in.number(self.cols[0], slot).and_then(|v| u32::try_from(v).ok()) else {
                return Err(UNREADABLE_WAR);
            };
            read.push((key, ((key >> 32) as u32, target)));
        }
        self.wars_complete = true;
        if whole {
            let next: BTreeMap<u128, (u32, u32)> = read.into_iter().collect();
            if next != self.wars {
                self.wars = next;
                return Ok(true);
            }
            return Ok(false);
        }
        if wars_in.quiet() {
            return Ok(false);
        }
        let mut changed = false;
        for &(_, key) in wars_in.deleted() {
            changed |= self.wars.remove(&key).is_some();
        }
        for (key, pair) in read {
            changed |= self.wars.insert(key, pair) != Some(pair);
        }
        Ok(changed)
    }

    fn update_owned(&mut self, owned_in: &In<'_>, listing: bool) -> Result<bool, &'static str> {
        let whole = listing || !self.owned_complete || owned_in.whole;
        let source = if whole { owned_in.rows() } else { owned_in.touched() };
        let mut read = Vec::with_capacity(source.len());
        for (slot, key) in source {
            let Some(count) = owned_in.number(self.cols[1], slot) else {
                return Err(UNREADABLE_STATES);
            };
            read.push((key as u32, count));
        }
        self.owned_complete = true;
        if whole {
            let next: BTreeMap<u32, i64> = read.into_iter().collect();
            if next != self.owned {
                self.owned = next;
                return Ok(true);
            }
            return Ok(false);
        }
        if owned_in.quiet() {
            return Ok(false);
        }
        let mut changed = false;
        for &(_, key) in owned_in.deleted() {
            changed |= self.owned.remove(&(key as u32)).is_some();
        }
        for (country, count) in read {
            changed |= self.owned.insert(country, count) != Some(count);
        }
        Ok(changed)
    }

    fn slots(&self, id: u32) -> impl Iterator<Item = u32> + '_ {
        self.holding.slots_of_id(id).filter(|&slot| self.holding.held(slot))
    }

    fn place(&mut self, was_dark: bool) {
        let mut next: BTreeSet<u64> = BTreeSet::new();
        for &(country, target) in self.wars.values() {
            if !is_at_war(self.owned.get(&country).copied(), self.owned.get(&target).copied()) {
                continue;
            }
            for a in self.slots(country) {
                for b in self.slots(target) {
                    if a != b {
                        next.insert(civil_war_key(a, b));
                    }
                }
            }
        }
        for &gone in self.placed.difference(&next) {
            self.out.absent(gone);
        }
        for &key in &next {
            let lane = u64::from(civil_war_a(key));
            let began = !was_dark && !self.placed.contains(&key);
            self.out.present(key, lane, READS_ANNEXATIONS, began);
        }
        self.placed = next;
    }
}

impl Stream for CivilWars {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        self.holding.update(&at.input(0), &at.input(1));
        let wars_in = at.input(2);
        let owned_in = at.input(3);
        if !wars_in.complete() {
            self.dark(Dark::Blind(Arc::from(wars_in.refusal())));
            return;
        }
        if let Some(why) = self.holding.refused() {
            let why: Arc<str> = Arc::from(why);
            self.dark(Dark::Blind(why));
            return;
        }
        let was_dark = self.out.lit();
        for key in std::mem::take(&mut self.annexed) {
            self.out.absent(key);
        }
        let before = self.sides();
        let placed_before = self.placed.clone();
        let holders_changed = self.holding.version() != self.seen_holding;
        self.seen_holding = self.holding.version();
        let wars_changed = match self.update_wars(&wars_in, was_dark) {
            Ok(changed) => changed,
            Err(why) => {
                self.dark(Dark::Blind(Arc::from(why)));
                return;
            }
        };
        if self.wars.is_empty() {
            self.owned.clear();
            self.owned_complete = false;
            for &gone in &self.placed {
                self.out.absent(gone);
            }
            self.placed.clear();
        } else {
            if !owned_in.complete() {
                self.dark(Dark::Blind(Arc::from(owned_in.refusal())));
                return;
            }
            let owned_changed = match self.update_owned(&owned_in, was_dark) {
                Ok(changed) => changed,
                Err(why) => {
                    self.dark(Dark::Blind(Arc::from(why)));
                    return;
                }
            };
            if was_dark || holders_changed || wars_changed || owned_changed {
                self.place(was_dark);
            }
        }
        let mut sides = before;
        sides.extend(self.sides());
        if sides.is_empty() {
            return;
        }
        let events = at.input(4);
        if events.complete() {
            self.annexations(&events, at.hour, &sides);
        } else if !placed_before.is_subset(&self.placed) {
            self.dark(Dark::Blind(Arc::from(events.refused("The annexations that ended this civil war are"))));
        }
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.out.begin(hour);
        self.holding = Holding::default();
        self.seen_holding = u64::MAX;
        self.dark(Dark::Gap(Arc::from(reason)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.out.export(handover::HISTORY, out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[handover::HISTORY])?;
        self.out.import(handover::HISTORY, records)?;
        (self.annexed, self.placed) = self.out.open().map(|(key, _)| key).partition(|&key| annexation_of(key).is_some());
        Ok(())
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        self.out.changed(handover::HISTORY, out)
    }
}
