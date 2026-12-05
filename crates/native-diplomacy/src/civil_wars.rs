use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::fold::{self, Facts, HOLDER_TABLES, Holding, Hour, In, Input, Seed};
use dataset::stream::{Dark, Kind, Stream, StreamDataset};
use dataset::stream_out::HistoryOut;
use dataset::{Cadence, Descriptor, Instance, Shape, handover};
use game_model::civil_wars::is_at_war;
use replay_data::rows::TableId;

pub static CIVIL_WARS: Descriptor = Descriptor {
    name: "diplomacy.civil-wars",
    version: 1,
    title: "Civil wars",
    shape: Shape::History,
    key: "Unordered held country slot pair (low_slot << 32 | high_slot) with lane low_slot for each active civil-war pair listed in CountryCivilWars while at least one side owns a state in CountryCounterInputs",
    columns: &[],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "An hour the recording does not cover, or covers with CountryCivilWars or who holds each tag not complete, or with active civil-war listings while CountryCounterInputs is not complete, or holds an unreadable target or state count, ends every run unseen and is a gap in the history; a listing whose endpoint no held slot holds at the hour has no run then",
};

const INPUTS: [Input; 4] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    Input { table: TableId::CountryCivilWars, columns: &["target"], keyed: false },
    Input { table: TableId::CountryCounterInputs, columns: &["owned_state_count"], keyed: false },
];

pub static DATASET: StreamDataset = StreamDataset { descriptor: &CIVIL_WARS, inputs: &INPUTS, kind: Kind::History, seed: Seed::HourBefore, open };

pub const UNREADABLE_WAR: &str = "CountryCivilWars holds a listing whose target is not recorded at this hour";
pub const UNREADABLE_STATES: &str = "CountryCounterInputs holds a country whose owned state count is not recorded at this hour";

fn open(_: &Instance, _: &Facts) -> Box<dyn Stream> {
    Box::new(CivilWars::default())
}

pub const fn civil_war_key(a: u32, b: u32) -> u64 {
    let (low, high) = if a <= b { (a, b) } else { (b, a) };
    ((low as u64) << 32) | (high as u64)
}

pub const fn civil_war_a(key: u64) -> u32 {
    (key >> 32) as u32
}

pub const fn civil_war_b(key: u64) -> u32 {
    (key & (u32::MAX as u64)) as u32
}

pub struct CivilWars {
    out: HistoryOut,
    cols: [usize; 2],
    holding: Holding,
    seen_holding: u64,
    wars: BTreeMap<u128, (u32, u32)>,
    wars_complete: bool,
    owned: BTreeMap<u32, i64>,
    owned_complete: bool,
    placed: BTreeSet<u64>,
}

impl Default for CivilWars {
    fn default() -> Self {
        Self {
            out: HistoryOut::new(),
            cols: [
                fold::column(TableId::CountryCivilWars, "target"),
                fold::column(TableId::CountryCounterInputs, "owned_state_count"),
            ],
            holding: Holding::default(),
            seen_holding: u64::MAX,
            wars: BTreeMap::new(),
            wars_complete: false,
            owned: BTreeMap::new(),
            owned_complete: false,
            placed: BTreeSet::new(),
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
        self.out.dark(dark);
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
            self.out.present(key, lane, 0, began);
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
            self.dark(Dark::Blind(Arc::from(wars_in.refusal(TableId::CountryCivilWars))));
            return;
        }
        if let Some(why) = self.holding.refused() {
            let why: Arc<str> = Arc::from(why);
            self.dark(Dark::Blind(why));
            return;
        }
        let was_dark = self.out.lit();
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
            if !self.placed.is_empty() {
                for &gone in &self.placed {
                    self.out.absent(gone);
                }
                self.placed.clear();
            }
            return;
        }
        if !owned_in.complete() {
            self.dark(Dark::Blind(Arc::from(owned_in.refusal(TableId::CountryCounterInputs))));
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
        self.placed = self.out.open().map(|(key, _)| key).collect();
        Ok(())
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        self.out.changed(handover::HISTORY, out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::make_campaign;
    use dataset::stream::Decoder;
    use dataset::stream_replay::HistoryReplay;
    use dataset::testing::{holder, snapshot};
    use replay_data::rows::{CountryCivilWarRow, CountryCounterInputRow, TableId, TagNameRow};

    fn cw(country: u32, ordinal: u32, target: u32) -> CountryCivilWarRow {
        CountryCivilWarRow { country, ordinal, target }
    }

    fn states(country: u32, owned_state_count: i32) -> CountryCounterInputRow {
        CountryCounterInputRow { country, owned_state_count, ..CountryCounterInputRow::default() }
    }

    #[test]
    fn civil_wars_tracks_episodes_state_predicate_gaps_and_blind_hours() {
        let campaign = make_campaign!(Facts::default(), 8, vec![(0, 0, 5), (0, 7, 7)], |s, h| {
            snapshot(s, TableId::TagNames, &[TagNameRow { number: 1, tag: b"KQA".to_vec() }, TagNameRow { number: 2, tag: b"KQB".to_vec() }, TagNameRow { number: 3, tag: b"KQC".to_vec() }]);
            snapshot(s, TableId::TagHolders, &[holder("KQA", 1, 1, 101), holder("KQB", 2, 2, 102), holder("KQC", 3, 3, 103)]);
            if h == 3 {
                return;
            }
            let war_rows = match h {
                0 => vec![cw(101, 0, 102), cw(102, 0, 101), cw(101, 1, 999)],
                1 => vec![cw(101, 0, 102), cw(102, 0, 103)],
                2 => vec![cw(101, 0, 102), cw(102, 0, 103)],
                4 => vec![cw(102, 0, 103)],
                5 => Vec::new(),
                7 => vec![cw(101, 0, 103)],
                _ => Vec::new(),
            };
            snapshot(s, TableId::CountryCivilWars, &war_rows);
            if h != 5 {
                let state_rows = match h {
                    0 => vec![states(101, 3), states(102, 2), states(103, 0)],
                    1 => vec![states(101, 3), states(102, 1), states(103, 1)],
                    2 => vec![states(101, 0), states(102, 0), states(103, 1)],
                    4 => vec![states(102, 1), states(103, 1)],
                    7 => vec![states(101, 2), states(103, 1)],
                    _ => Vec::new(),
                };
                snapshot(s, TableId::CountryCounterInputs, &state_rows);
            }
        });

        let instance = CIVIL_WARS.instance(CIVIL_WARS.defaults());
        let hours = crate::test_support::capture_stream(&campaign, &DATASET, &instance);
        let mut decoder = Decoder::default();
        let mut replay = HistoryReplay::default();
        for (hour, bytes) in &hours {
            let records = decoder.hour(*hour, bytes).unwrap();
            replay.hour(*hour, &records);
        }
        let runs = replay.shown(0).runs;
        let find = |k: u64| runs.iter().filter(|r| r.key == k).copied().collect::<Vec<_>>();

        let p12 = find(civil_war_key(1, 2));
        assert_eq!(p12.len(), 1, "symmetric listing deduplicated and ended when neither side owned states: {p12:?}");
        assert_eq!((p12[0].start, p12[0].end, p12[0].held_before, p12[0].unseen), (0, Some(1), true, false));

        let p23 = find(civil_war_key(2, 3));
        assert_eq!(p23.len(), 2, "pair opens at 1, closes unseen at blind hour 3, re-enters at 4, ends seen at 4: {p23:?}");
        assert_eq!((p23[0].start, p23[0].end, p23[0].held_before, p23[0].unseen), (1, Some(2), false, true));
        assert_eq!((p23[1].start, p23[1].end, p23[1].held_before, p23[1].unseen), (4, Some(4), true, false));

        let p13 = find(civil_war_key(1, 3));
        assert_eq!(p13.len(), 1);
        assert_eq!((p13[0].start, p13[0].end, p13[0].held_before), (7, None, true));

        assert!(runs.iter().all(|r| civil_war_b(r.key) != 999), "unheld targets are omitted");

        bake::testing::check_dataset(&campaign, dataset::Registration::Stream(&DATASET), &instance, &[2, 4]).unwrap();
    }
}
