use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::{self, Lexicon};
use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Holding, Hour, In, Input, Seed, Stored};
use dataset::rows::reason;
use dataset::stream::{Dark, Kind, Stream, StreamDataset};
use dataset::stream_out::HistoryOut;
use dataset::{Cadence, Descriptor, Grouping, Instance, NAME, NAME_NOTE, Names, PAINT, Shape, Shown, State, handover};
use game_model::diplomacy::{PACT_TOKENS, canonical_pact_kind, normalize_pact, pact_kind_words, relation_title_key};
use replay_data::rows::TableId;
use widget_data::TextValue;
use widget_data::model::{Cell, Column, Paint, RowKey};

pub static PACTS: Descriptor = Descriptor {
    name: "diplomacy.pacts",
    version: 2,
    title: "Diplomatic agreements",
    shape: Shape::History,
    key: "Normalized agreement key (first_slot << 48 | second_slot << 32 | kind_token) with lane (first_slot << 32 | second_slot) for active agreements between distinct held country slots; offer relations are merged into their access kind with endpoints reversed, mutual non-aggression pacts are canonicalized by slot order, and relations shown in other views are excluded; a run's id holds the agreement's start hour (0 where not written) in its low 32 bits and, where the game dates an end later than the start, that end hour in its high 32 bits, so a changed end date is a new run",
    columns: &[],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "An hour the recording does not cover, or covers with RelationTuples or who holds each tag not complete, or holds an unreadable relation or a holder slot above u16::MAX, ends every run unseen and is a gap in the history; a relation whose endpoint no held slot holds at the hour has no run then",
};

pub static PACT_KINDS: Descriptor = Descriptor {
    name: "diplomacy.pact-kinds",
    version: 2,
    title: "Diplomatic agreement kinds",
    shape: Shape::Table,
    key: "#{token} for each standard diplomatic agreement kind and any additional canonical relation token active in RelationTuples at the hour",
    columns: &[NAME, PAINT, NAME_NOTE],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "Standard kinds stay named from the recording's localisation even while RelationTuples is empty or unread, and a kind it holds no text for is named in the app's own words with its key in the name note; unsupported or modded relation tokens carry a named refusal instead of a guessed name",
};

const PACTS_INPUTS: [Input; 5] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: false },
    Input { table: TableId::RelationTuples, columns: &["first_country", "second_country", "start_hour", "end_hour"], keyed: false },
    definitions::LEXICON,
];

const KINDS_INPUTS: [Input; 2] = [
    Input { table: TableId::RelationTuples, columns: &[], keyed: false },
    definitions::LEXICON,
];

pub static DATASET: StreamDataset = StreamDataset { descriptor: &PACTS, inputs: &PACTS_INPUTS, kind: Kind::History, seed: Seed::HourBefore, open: open_pacts };

pub static KINDS_DATASET: Dataset = Dataset {
    descriptor: &PACT_KINDS,
    inputs: &KINDS_INPUTS,
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| Box::new(PactKinds::new(Arc::clone(&facts.names))),
};

pub const UNREADABLE: &str = "An agreement's countries or dates were not recorded at this hour";
const KIND_OF_AGREEMENT: &str = "kind of agreement";
const NO_NAME_TO_NOTE: &str = "This kind's name was not recorded, so there is no name to note";
pub const SLOT_OVERFLOW: &str = "This country cannot be shown on the pacts timeline";

fn open_pacts(_: &Instance, _: &Facts) -> Box<dyn Stream> {
    Box::new(Pacts::default())
}

pub const fn pact_key(first: u32, second: u32, kind: u32) -> u64 {
    ((first as u64) << 48) | (((second as u64) & 0xFFFF) << 32) | (kind as u64)
}

pub const fn pact_lane(first: u32, second: u32) -> u64 {
    ((first as u64) << 32) | (second as u64)
}

pub const fn pact_first(key: u64) -> u32 {
    (key >> 48) as u32
}

pub const fn pact_second(key: u64) -> u32 {
    ((key >> 32) & 0xFFFF) as u32
}

pub const fn pact_kind(key: u64) -> u32 {
    (key & (u32::MAX as u64)) as u32
}

pub const fn pact_id(start: i32, end: i32) -> i64 {
    let start = if start > 0 { start } else { 0 };
    let expires = if end > start { end as i64 } else { 0 };
    (expires << 32) | start as i64
}

pub const fn pact_expires(id: i64) -> Option<i32> {
    let expires = (id >> 32) as i32;
    if expires > 0 { Some(expires) } else { None }
}

pub fn kinds_columns() -> Vec<Column> {
    PACT_KINDS.columns.iter().map(|c| Column::new(c.key, c.label)).collect()
}

fn prefer_start(a: i32, b: i32) -> i32 {
    match (a > 0, b > 0) {
        (true, false) => a,
        (false, true) => b,
        (true, true) => a.min(b),
        (false, false) => a,
    }
}

fn kind_paint(kind: u32) -> Paint {
    if let Some(index) = PACT_TOKENS.iter().position(|&token| token == kind) {
        Paint::Series(u8::try_from(index).unwrap_or(0))
    } else {
        let base = u8::try_from(PACT_TOKENS.len()).unwrap_or(9);
        Paint::Series(base.saturating_add(u8::try_from(kind % 16).unwrap_or(0)))
    }
}

pub struct Pacts {
    out: HistoryOut,
    cols: [usize; 5],
    holding: Holding,
    seen_holding: u64,
    links: HashMap<u32, u32>,
    links_complete: bool,
    rows: BTreeMap<u128, (u32, u32, i32, i32)>,
    placed: BTreeSet<u64>,
    lexicon: Lexicon,
}

impl Default for Pacts {
    fn default() -> Self {
        Self {
            out: HistoryOut::new(),
            cols: [
                fold::column(TableId::CountryLinks, "canonical_slot"),
                fold::column(TableId::RelationTuples, "first_country"),
                fold::column(TableId::RelationTuples, "second_country"),
                fold::column(TableId::RelationTuples, "start_hour"),
                fold::column(TableId::RelationTuples, "end_hour"),
            ],
            holding: Holding::default(),
            seen_holding: u64::MAX,
            links: HashMap::new(),
            links_complete: false,
            rows: BTreeMap::new(),
            placed: BTreeSet::new(),
            lexicon: Lexicon::default(),
        }
    }
}

impl Pacts {
    fn update_links(&mut self, links_in: &In<'_>) -> bool {
        if !links_in.complete() {
            if self.links_complete || !self.links.is_empty() {
                self.links.clear();
                self.links_complete = false;
                return true;
            }
            return false;
        }
        let whole = !self.links_complete || links_in.whole;
        self.links_complete = true;
        if whole {
            let mut next = HashMap::new();
            for (slot, key) in links_in.rows() {
                if let Some(canon) = links_in.number(self.cols[0], slot).and_then(|v| u32::try_from(v).ok()) {
                    next.insert(key as u32, canon);
                }
            }
            if next != self.links {
                self.links = next;
                return true;
            }
            return false;
        }
        if links_in.quiet() {
            return false;
        }
        let mut changed = false;
        for &(_, key) in links_in.deleted() {
            changed |= self.links.remove(&(key as u32)).is_some();
        }
        for (slot, key) in links_in.touched() {
            let k = key as u32;
            match links_in.number(self.cols[0], slot).and_then(|v| u32::try_from(v).ok()) {
                Some(canon) => changed |= self.links.insert(k, canon) != Some(canon),
                None => changed |= self.links.remove(&k).is_some(),
            }
        }
        changed
    }

    fn resolve(&self, id: u32) -> Option<u32> {
        if self.links_complete
            && let Some(&canon) = self.links.get(&id)
            && self.holding.held(canon)
        {
            return Some(canon);
        }
        self.holding.slots_of_id(id).find(|&slot| self.holding.held(slot))
    }

    fn dark(&mut self, dark: Dark) {
        self.rows.clear();
        self.placed.clear();
        self.out.dark(dark);
    }

    fn place(&mut self, hour: i32, was_dark: bool) {
        let mut next: BTreeMap<u64, (u64, i32, i32)> = BTreeMap::new();
        for (&raw_key, &(raw_first, raw_second, start_hour, end_hour)) in &self.rows {
            let raw_kind = ((raw_key >> 16) & u128::from(u32::MAX)) as u32;
            let (Some(a), Some(b)) = (self.resolve(raw_first), self.resolve(raw_second)) else {
                continue;
            };
            if a > u32::from(u16::MAX) || b > u32::from(u16::MAX) {
                self.dark(Dark::Blind(Arc::from(SLOT_OVERFLOW)));
                return;
            }
            let Some((kind, first, second)) = normalize_pact(raw_kind, a, b) else {
                continue;
            };
            let key = pact_key(first, second, kind);
            let lane = pact_lane(first, second);
            next.entry(key)
                .and_modify(|(_, existing, end)| {
                    *existing = prefer_start(*existing, start_hour);
                    *end = (*end).max(end_hour);
                })
                .or_insert((lane, start_hour, end_hour));
        }
        for &gone in self.placed.iter().filter(|key| !next.contains_key(key)) {
            self.out.absent(gone);
        }
        for (&key, &(lane, start, end)) in &next {
            let id = pact_id(start, end);
            let began = if start > 0 { start == hour } else { !was_dark && !self.placed.contains(&key) };
            self.out.present(key, lane, id, began);
        }
        self.placed = next.into_keys().collect();
    }
}

impl Stream for Pacts {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        self.holding.update(&at.input(0), &at.input(1));
        let links_changed = self.update_links(&at.input(2));
        let tuples = at.input(3);
        if !tuples.complete() {
            self.dark(Dark::Blind(Arc::from(tuples.refusal())));
            return;
        }
        let tokens = at.input(4);
        self.lexicon.hour(&tokens);
        if let Err(why) = self.lexicon.fixed_all(&tokens, &game_model::diplomacy::RELATIONS) {
            self.dark(Dark::Blind(Arc::from(why)));
            return;
        }
        if let Some(why) = self.holding.refused() {
            let why: Arc<str> = Arc::from(why);
            self.dark(Dark::Blind(why));
            return;
        }
        let was_dark = self.out.lit();
        let listing = was_dark || tuples.whole;
        let holders_changed = self.holding.version() != self.seen_holding;
        self.seen_holding = self.holding.version();
        if !listing && !holders_changed && !links_changed && tuples.quiet() {
            return;
        }
        let source = if listing { tuples.rows() } else { tuples.touched() };
        let mut read = Vec::with_capacity(source.len());
        for (slot, key) in source {
            let first = tuples.number(self.cols[1], slot).and_then(|v| u32::try_from(v).ok());
            let second = tuples.number(self.cols[2], slot).and_then(|v| u32::try_from(v).ok());
            let start = tuples.number(self.cols[3], slot).and_then(|v| i32::try_from(v).ok());
            let end = tuples.number(self.cols[4], slot).and_then(|v| i32::try_from(v).ok());
            let (Some(first), Some(second), Some(start), Some(end)) = (first, second, start, end) else {
                self.dark(Dark::Blind(Arc::from(UNREADABLE)));
                return;
            };
            read.push((key, (first, second, start, end)));
        }
        let mut rows_changed = false;
        if listing {
            let next_rows: BTreeMap<u128, (u32, u32, i32, i32)> = read.into_iter().collect();
            if next_rows != self.rows {
                self.rows = next_rows;
                rows_changed = true;
            }
        } else {
            for &(_, key) in tuples.deleted() {
                rows_changed |= self.rows.remove(&key).is_some();
            }
            for (key, row) in read {
                rows_changed |= self.rows.insert(key, row) != Some(row);
            }
        }
        if was_dark || holders_changed || links_changed || rows_changed {
            self.place(at.hour, was_dark);
        }
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.out.begin(hour);
        self.holding = Holding::default();
        self.seen_holding = u64::MAX;
        self.links.clear();
        self.links_complete = false;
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

pub struct PactKinds {
    shown: Shown<u32>,
    names: Arc<Names>,
    lexicon: Lexicon,
    raw_types: HashMap<u128, u32>,
    counts: BTreeMap<u32, usize>,
    tuples_complete: bool,
    seeded: bool,
    keys: BTreeSet<u32>,
}

impl PactKinds {
    pub fn new(names: Arc<Names>) -> Self {
        Self {
            shown: Shown::new(kinds_columns()),
            names,
            lexicon: Lexicon::default(),
            raw_types: HashMap::new(),
            counts: BTreeMap::new(),
            tuples_complete: false,
            seeded: false,
            keys: BTreeSet::new(),
        }
    }

    fn insert_raw(&mut self, key: u128) -> bool {
        let raw_kind = ((key >> 16) & u128::from(u32::MAX)) as u32;
        let Some(kind) = canonical_pact_kind(raw_kind) else {
            return false;
        };
        if PACT_TOKENS.contains(&kind) {
            return false;
        }
        if let Some(prev) = self.raw_types.insert(key, kind) {
            if prev == kind {
                return false;
            }
            let removed = self.dec_count(prev);
            let added = self.inc_count(kind);
            return removed || added;
        }
        self.inc_count(kind)
    }

    fn remove_raw(&mut self, key: u128) -> bool {
        let Some(kind) = self.raw_types.remove(&key) else {
            return false;
        };
        self.dec_count(kind)
    }

    fn inc_count(&mut self, kind: u32) -> bool {
        let count = self.counts.entry(kind).or_insert(0);
        *count += 1;
        *count == 1
    }

    fn dec_count(&mut self, kind: u32) -> bool {
        let Some(count) = self.counts.get_mut(&kind) else {
            return false;
        };
        *count -= 1;
        if *count == 0 {
            self.counts.remove(&kind);
            return true;
        }
        false
    }

    fn update_tuples(&mut self, tuples: &In<'_>) -> bool {
        if !tuples.complete() {
            let changed = !self.counts.is_empty();
            self.raw_types.clear();
            self.counts.clear();
            self.tuples_complete = false;
            return changed;
        }
        if !self.tuples_complete || tuples.whole {
            let before: BTreeSet<u32> = self.counts.keys().copied().collect();
            self.raw_types.clear();
            self.counts.clear();
            for (_, key) in tuples.rows() {
                self.insert_raw(key);
            }
            self.tuples_complete = true;
            return self.counts.len() != before.len() || self.counts.keys().any(|k| !before.contains(k));
        }
        if tuples.quiet() {
            return false;
        }
        let mut changed = false;
        for &(_, key) in tuples.deleted() {
            changed |= self.remove_raw(key);
        }
        for (_, key) in tuples.touched() {
            changed |= self.insert_raw(key);
        }
        changed
    }

    fn label_for(&self, tokens: &In<'_>, kind: u32) -> Grouping {
        let refused = |why: &str| Grouping { name: TextValue::NotRecorded(reason(why)), note: TextValue::NotApplicable(reason(NO_NAME_TO_NOTE)) };
        let spelling = if PACT_TOKENS.contains(&kind) { Ok(None) } else { self.lexicon.spelling(tokens, kind) };
        match spelling.map(|spelling| relation_title_key(kind, spelling.unwrap_or(""))) {
            Ok(Ok(key)) => match pact_kind_words(kind) {
                Some(own) => self.names.grouping(key, own, KIND_OF_AGREEMENT),
                None => Grouping { name: self.names.text(key), note: TextValue::NotApplicable(reason(NO_NAME_TO_NOTE)) },
            },
            Ok(Err(why)) | Err(why) => refused(&why),
        }
    }
}

impl Fold for PactKinds {
    fn hour(&mut self, at: &Hour<'_>) {
        self.shown.refuse(None);
        let tuples = at.input(0);
        let tokens = at.input(1);
        let lex_changed = !tokens.quiet() || tokens.moved;
        self.lexicon.hour(&tokens);
        if let Err(why) = self.lexicon.fixed_all(&tokens, &game_model::diplomacy::RELATIONS) {
            self.gap(&why);
            self.seeded = false;
            return;
        }
        let kinds_changed = self.update_tuples(&tuples);
        if self.seeded && !kinds_changed && !(lex_changed && !self.counts.is_empty()) {
            return;
        }
        self.seeded = true;
        let mut desired: BTreeSet<u32> = PACT_TOKENS.into_iter().collect();
        desired.extend(self.counts.keys().copied());
        for &gone in self.keys.difference(&desired) {
            self.shown.remove(gone);
        }
        for &kind in &desired {
            let Grouping { name, note } = self.label_for(&tokens, kind);
            self.shown.set(kind, RowKey::new(format!("#{kind}")), vec![Cell::Text(name), Cell::Paint(kind_paint(kind)), Cell::Text(note)]);
        }
        self.keys = desired;
    }

    fn gap(&mut self, why: &str) {
        self.shown.clear();
        self.shown.refuse(Some(Arc::from(why)));
        self.lexicon.forget();
        self.raw_types.clear();
        self.counts.clear();
        self.tuples_complete = false;
        self.seeded = false;
        self.keys.clear();
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.shown.take_changed(out)
    }

    fn settle(&mut self) -> bool {

        self.shown.settle()

    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take_day(out)
    }

    fn settle_day(&mut self) {
        self.shown.settle_day();
    }

    fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }

    fn shown_view(&self) -> dataset::ShownView<'_> {
        self.shown.view()
    }

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::make_campaign;
    use dataset::stream::Decoder;
    use dataset::stream_replay::HistoryReplay;
    use dataset::testing::{holder, snapshot};
    use game_model::diplomacy::{
        BOOST_PARTY_POPULARITY, EMBARGO, GUARANTEE, LEND_LEASE, MILITARY_ACCESS, NON_AGGRESSION_PACT, OFFER_MILITARY_ACCESS,
    };
    use replay_data::rows::{CountryLinkRow, LexicalTokenRow, RelationTupleRow, TableId, TagNameRow};

    fn tuple(owner: u32, target: u32, kind: u32, first: u32, second: u32, start_hour: i32) -> RelationTupleRow {
        RelationTupleRow { owner_country: owner, target_country: target, type_id: kind, ordinal: 0, first_country: first, second_country: second, start_hour, end_hour: 0, cancel: 0, retired: 0 }
    }

    fn relation_spellings() -> Vec<LexicalTokenRow> {
        let spellings: [&[u8]; 17] = [
            b"naval_blockade",
            b"air_base_access",
            b"offer_air_base_access",
            b"guarantee",
            b"military_access",
            b"offer_military_access",
            b"improve_relation",
            b"non_aggression_pact",
            b"boost_party_popularity",
            b"lend_lease",
            b"embargo",
            b"equipment_purchase_contract_relation",
            b"market_access_rights",
            b"send_attache",
            b"docking_rights",
            b"offer_docking_rights",
            b"licence_production_access",
        ];
        game_model::diplomacy::RELATIONS
            .into_iter()
            .zip(spellings)
            .map(|(row, literal)| LexicalTokenRow { token: row.id(), literal: literal.to_vec() })
            .collect()
    }

    #[test]
    fn pacts_normalizes_deduplicates_tracks_renewals_gaps_and_blind_hours() {
        let campaign = make_campaign!(Facts::default(), 8, vec![(0, 0, 5), (0, 7, 7)], |s, h| {
            snapshot(s, TableId::TagNames, &[TagNameRow { number: 1, tag: b"KQA".to_vec() }, TagNameRow { number: 2, tag: b"KQB".to_vec() }, TagNameRow { number: 3, tag: b"KQC".to_vec() }]);
            snapshot(s, TableId::TagHolders, &[holder("KQA", 1, 1, 101), holder("KQB", 2, 2, 102), holder("KQC", 3, 3, 103)]);
            snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: 101, canonical_slot: 1 }, CountryLinkRow { id: 102, canonical_slot: 2 }, CountryLinkRow { id: 902, canonical_slot: 2 }, CountryLinkRow { id: 103, canonical_slot: 3 }]);
            snapshot(s, TableId::LexicalTokens, &relation_spellings());
            if h == 3 {
                return;
            }
            let rows = match h {
                0 => vec![
                    tuple(101, 102, NON_AGGRESSION_PACT, 102, 101, 0),
                    tuple(102, 101, NON_AGGRESSION_PACT, 101, 102, 0),
                    tuple(102, 101, OFFER_MILITARY_ACCESS, 902, 101, 0),
                    tuple(101, 102, LEND_LEASE, 101, 102, 0),
                    tuple(101, 999, GUARANTEE, 101, 999, 0),
                ],
                1 => vec![
                    tuple(101, 102, NON_AGGRESSION_PACT, 101, 102, 0),
                    tuple(101, 103, GUARANTEE, 101, 103, 1),
                    RelationTupleRow { end_hour: 30, ..tuple(103, 101, EMBARGO, 103, 101, 0) },
                ],
                2 => vec![
                    tuple(101, 102, NON_AGGRESSION_PACT, 101, 102, 0),
                    tuple(101, 103, GUARANTEE, 101, 103, 2),
                ],
                4 => vec![tuple(101, 103, GUARANTEE, 101, 103, 2)],
                5 => Vec::new(),
                7 => vec![tuple(102, 103, GUARANTEE, 102, 103, 7)],
                _ => Vec::new(),
            };
            snapshot(s, TableId::RelationTuples, &rows);
        });

        let instance = PACTS.instance(PACTS.defaults());
        let hours = crate::test_support::capture_stream(&campaign, &DATASET, &instance);
        let mut decoder = Decoder::default();
        let mut replay = HistoryReplay::default();
        for (hour, bytes) in &hours {
            let records = decoder.hour(*hour, bytes).unwrap();
            replay.hour(*hour, &records);
        }
        let runs = replay.shown(0).runs;
        let find = |k: u64| runs.iter().filter(|r| r.key == k).copied().collect::<Vec<_>>();

        let nap = find(pact_key(1, 2, NON_AGGRESSION_PACT));
        assert_eq!(nap.len(), 1, "mutual pact deduplicated across both owners: {nap:?}");
        assert!(nap[0].held_before && nap[0].start == 0 && nap[0].end == Some(2) && nap[0].unseen);

        let mil = find(pact_key(1, 2, MILITARY_ACCESS));
        assert_eq!(mil.len(), 1, "offer military access normalized and flipped through CountryLinks: {mil:?}");
        assert_eq!((mil[0].start, mil[0].end, mil[0].unseen), (0, Some(0), false));

        assert!(runs.iter().all(|r| pact_kind(r.key) != LEND_LEASE), "elsewhere relations are excluded");
        assert!(runs.iter().all(|r| pact_second(r.key) != 999), "unheld endpoints are omitted");

        let guar = find(pact_key(1, 3, GUARANTEE));
        assert_eq!(guar.len(), 3, "guarantee opens at 1, renews at 2, closes unseen at 3, re-enters at 4 and ends seen at 4: {guar:?}");
        assert_eq!((guar[0].start, guar[0].end, guar[0].held_before, guar[0].unseen), (1, Some(1), false, false));
        assert_eq!((guar[1].start, guar[1].end, guar[1].held_before, guar[1].unseen), (2, Some(2), false, true));
        assert_eq!((guar[2].start, guar[2].end, guar[2].held_before, guar[2].unseen), (4, Some(4), true, false));

        let emb = find(pact_key(3, 1, EMBARGO));
        assert_eq!(emb.len(), 1);
        assert_eq!((emb[0].start, emb[0].end, emb[0].held_before, emb[0].unseen), (1, Some(1), false, false));
        assert_eq!(pact_expires(emb[0].id), Some(30), "the game's end date rides on the run");
        assert!(guar.iter().chain(&nap).all(|run| pact_expires(run.id).is_none()), "an agreement the game gives no end date has no expiry");

        let late = find(pact_key(2, 3, GUARANTEE));
        assert_eq!(late.len(), 1);
        assert_eq!((late[0].start, late[0].end, late[0].held_before), (7, None, false));

    }

    #[test]
    fn a_pacts_run_id_holds_its_start_and_an_end_later_than_the_start() {
        assert_eq!((pact_id(12, 0), pact_expires(pact_id(12, 0))), (12, None), "no end date keeps the id the start hour");
        assert_eq!(pact_expires(pact_id(12, 300)), Some(300));
        assert_eq!(pact_id(12, 300) & i64::from(u32::MAX), 12, "the start stays in the low half");
        assert_eq!(pact_expires(pact_id(12, 12)), None, "an end not later than the start is no expiry");
        assert_eq!(pact_expires(pact_id(-5, 40)), Some(40), "an unwritten start still carries a written end");
        assert_ne!(pact_id(12, 300), pact_id(12, 400), "a changed end date is a new run");
    }

    #[test]
    fn pact_kinds_names_standard_and_refuses_unsupported_tokens() {
        let mut names = Names::default();
        names.insert("DIPLOMACY_NONAGGRESSIONPACT", "Non-Aggression Pact");
        names.insert("DIPLOMACY_GUARANTEE_TITLE", "Guarantee");
        names.insert("DIPLOMACY_MILACC", "Military Access");
        let facts = Facts { names: Arc::new(names), ..Facts::default() };
        let campaign = make_campaign!(facts, 2, vec![(0, 0, 1)], |s, h| {
            let mut tokens = relation_spellings();
            tokens.push(LexicalTokenRow { token: 999_001, literal: b"mod_secret_treaty".to_vec() });
            tokens.sort_by_key(|row| row.token);
            snapshot(s, TableId::LexicalTokens, &tokens);
            let rows = if h == 0 {
                vec![
                    tuple(1, 2, NON_AGGRESSION_PACT, 1, 2, 0),
                    tuple(1, 2, 999_001, 1, 2, 0),
                    tuple(1, 2, BOOST_PARTY_POPULARITY, 1, 2, 0),
                    tuple(1, 2, LEND_LEASE, 1, 2, 0),
                ]
            } else {
                Vec::new()
            };
            snapshot(s, TableId::RelationTuples, &rows);
        });

        let instance = PACT_KINDS.instance(PACT_KINDS.defaults());
        let states = dataset_fixtures::states(&campaign, dataset::Registration::Chain(&KINDS_DATASET), &instance);
        let name_at = |state: &State, token: u32| {
            let row = state.table.position(&RowKey::new(format!("#{token}"))).unwrap_or_else(|| panic!("missing #{token}"));
            let col = state.table.column(NAME.key).unwrap();
            state.table.cell(row, col).text().cloned().unwrap()
        };

        assert_eq!(name_at(&states[&0], NON_AGGRESSION_PACT).text().map(|t| t.as_str()), Some("Non-Aggression Pact"));
        assert_eq!(name_at(&states[&0], GUARANTEE).text().map(|t| t.as_str()), Some("Guarantee"));
        let note_at = |state: &State, token: u32| {
            let row = state.table.position(&RowKey::new(format!("#{token}"))).unwrap();
            state.table.cell(row, state.table.column(dataset::NAME_NOTE.key).unwrap()).text().cloned().unwrap()
        };
        assert_eq!(name_at(&states[&0], EMBARGO).text().map(|t| t.as_str()), Some("Embargo"), "a kind the localisation has no text for is named in the app's own words, never by its key");
        assert!(matches!(note_at(&states[&0], EMBARGO), TextValue::Known(note) if note.as_str() == "The game has no name for this kind of agreement; its key is DIPLOMACY_EMBARGO_TITLE"));
        assert!(matches!(note_at(&states[&0], GUARANTEE), TextValue::NotApplicable(_)), "a kind the game names needs no note");
        assert!(matches!(name_at(&states[&0], 999_001), TextValue::NotRecorded(why) if why.as_str().contains("mod_secret_treaty") && why.as_str().contains("not supported")));
        assert!(matches!(name_at(&states[&0], BOOST_PARTY_POPULARITY), TextValue::NotRecorded(why) if why.as_str().contains("ideology-group")));
        assert!(states[&0].table.position(&RowKey::new(format!("#{LEND_LEASE}"))).is_none());

        assert_eq!(name_at(&states[&1], NON_AGGRESSION_PACT).text().map(|t| t.as_str()), Some("Non-Aggression Pact"), "standard kinds remain named after pacts end");
        assert!(states[&1].table.position(&RowKey::from("#999001")).is_none());

    }
}
