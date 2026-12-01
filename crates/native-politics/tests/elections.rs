use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Dataset, Facts, Fold, Hour, Identities, Identity, Instance, Registration, State};
use game_model::calendar::{GameDate, engine_hour};
use game_model::elections::{NULL_ELECTION_HOUR, RESET_LAST_ELECTION, election_date};
use native_politics::elections::{DATASET, ELECTIONS};
use native_politics::next_elections;
use replay_data::rows::{CountryCounterInputRow, PoliticsRow, Recorded, TableId, TagHolderRow, TagNameRow};
use timeline::Span;
use views::{Beside, OptionValue, Population, Program};
use widget_core::model::{Cell, Column, Paint, RowKey, Table};
use widget_core::{Direction, Fixed, Reason, Text, TextValue, Value};

type Captured = Arc<Mutex<Vec<(i32, State)>>>;

thread_local! {
    static CAPTURE: RefCell<Option<Captured>> = const { RefCell::new(None) };
}

struct SpyFold {
    inner: Box<dyn Fold>,
    captured: Captured,
    last_hour: Option<i32>,
}

impl Fold for SpyFold {
    fn hour(&mut self, at: &Hour<'_>) {
        self.inner.hour(at);
        self.last_hour = Some(at.hour);
    }

    fn gap(&mut self, reason: &str) {
        self.inner.gap(reason);
    }

    fn gap_at(&mut self, hour: i32, reason: &str) {
        self.inner.gap_at(hour, reason);
        self.last_hour = Some(hour);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        let changed = self.inner.take(out);
        if let Some(hour) = self.last_hour.take() {
            self.captured.lock().unwrap().push((hour, self.inner.shown().clone()));
        }
        changed
    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.inner.take_day(out)
    }

    fn fault(&self) -> Option<&str> {
        self.inner.fault()
    }

    fn shown(&self) -> &State {
        self.inner.shown()
    }
}

fn open_spy(instance: &Instance, facts: &Facts) -> Box<dyn Fold> {
    let captured = CAPTURE.with(|slot| slot.borrow().clone()).expect("capture slot installed");
    Box::new(SpyFold { inner: (DATASET.open)(instance, facts), captured, last_hour: None })
}

static SPY: Dataset = Dataset {
    descriptor: DATASET.descriptor,
    inputs: DATASET.inputs,
    stored: DATASET.stored,
    seed: DATASET.seed,
    series: DATASET.series,
    open: open_spy,
};

fn capture(campaign: &Campaign) -> BTreeMap<i32, State> {
    let held: Captured = Arc::new(Mutex::new(Vec::new()));
    CAPTURE.with(|slot| *slot.borrow_mut() = Some(Arc::clone(&held)));
    let instance = ELECTIONS.instance(ELECTIONS.defaults());
    let _ = bake::testing::stored_digest(campaign, Registration::Chain(&SPY), &instance, &[]);
    CAPTURE.with(|slot| *slot.borrow_mut() = None);
    let rows = held.lock().unwrap().clone();
    rows.into_iter().collect()
}

fn base_hour() -> i32 {
    engine_hour(GameDate { year: 1936, month: 1, day: 1, hour: 1 }).unwrap()
}

fn cached_hour() -> i32 {
    engine_hour(GameDate { year: 1939, month: 6, day: 15, hour: 1 }).unwrap()
}

fn synthetic_identities() -> Identities {
    let mut identities = Identities::default();
    identities.known(0, 1_000);
    for (tag, name, index) in [
        ("KRR", "Korr Republic", 0),
        ("QRR", "Qorr Commonwealth", 1),
        ("MNN", "Menn Directorate", 2),
        ("PQQ", "Peqq Freeholds", 3),
        ("VXX", "Vexx League", 4),
        ("ZYY", "Zeyy Federation", 5),
        ("WQQ", "Weqq Canton", 6),
    ] {
        identities.push(
            tag,
            0,
            Identity { name: TextValue::Known(Text::new(name).unwrap()), paint: Paint::Series(index), art: Some(dataset::art::flag([tag], tag)) },
        );
    }
    identities
}

fn synthetic_elections_campaign() -> Campaign {
    let last = base_hour();
    let cached = cached_hour();
    let recording = recording(1, |synthetic, hour| {
        let names = vec![
            TagNameRow { number: 0, tag: b"KRR".to_vec() },
            TagNameRow { number: 1, tag: b"MNN".to_vec() },
            TagNameRow { number: 2, tag: b"PQQ".to_vec() },
            TagNameRow { number: 3, tag: b"VXX".to_vec() },
            TagNameRow { number: 4, tag: b"ZYY".to_vec() },
            TagNameRow { number: 5, tag: b"WQQ".to_vec() },
            TagNameRow { number: 6, tag: b"QRR".to_vec() },
        ];
        snapshot(synthetic, TableId::TagNames, &names);
        if hour != 12 {
            let slot0 = if hour >= 15 { holder("QRR", 6, 0, 100) } else { holder("KRR", 0, 0, 100) };
            let holders: Vec<TagHolderRow> = vec![
                slot0,
                holder("MNN", 1, 1, 101),
                holder("PQQ", 2, 2, 102),
                holder("VXX", 3, 3, 103),
                holder("ZYY", 4, 4, 104),
                holder("WQQ", 5, 5, 105),
            ];
            snapshot(synthetic, TableId::TagHolders, &holders);
        }
        if hour != 10 {
            let politics = vec![
                PoliticsRow {
                    country: 100,
                    last_election: last,
                    has_elections: Recorded::Value(true),
                    election_interval: Recorded::Value(48),
                    next_election_cache: Recorded::Value(None),
                    ..Default::default()
                },
                PoliticsRow {
                    country: 101,
                    last_election: last,
                    has_elections: Recorded::Value(false),
                    election_interval: Recorded::Value(48),
                    next_election_cache: Recorded::Value(None),
                    ..Default::default()
                },
                PoliticsRow {
                    country: 102,
                    last_election: last,
                    has_elections: Recorded::Value(true),
                    election_interval: Recorded::Value(48),
                    next_election_cache: Recorded::Value(None),
                    ..Default::default()
                },
                PoliticsRow {
                    country: 103,
                    last_election: last,
                    has_elections: Recorded::NotRecorded,
                    election_interval: Recorded::Value(48),
                    next_election_cache: Recorded::Value(None),
                    ..Default::default()
                },
                PoliticsRow {
                    country: 104,
                    last_election: RESET_LAST_ELECTION,
                    has_elections: Recorded::Value(true),
                    election_interval: Recorded::Value(48),
                    next_election_cache: Recorded::Value(Some(cached)),
                    ..Default::default()
                },
                PoliticsRow {
                    country: 105,
                    last_election: NULL_ELECTION_HOUR,
                    has_elections: Recorded::Value(true),
                    election_interval: Recorded::Value(48),
                    next_election_cache: Recorded::Value(None),
                    ..Default::default()
                },
                PoliticsRow {
                    country: 999,
                    last_election: last,
                    has_elections: Recorded::Value(true),
                    election_interval: Recorded::Value(24),
                    next_election_cache: Recorded::Value(None),
                    ..Default::default()
                },
            ];
            snapshot(synthetic, TableId::Politics, &politics);
        }
        if hour != 5 {
            let counters = vec![
                CountryCounterInputRow { country: 100, owned_state_count: 3, ..Default::default() },
                CountryCounterInputRow { country: 101, owned_state_count: 2, ..Default::default() },
                CountryCounterInputRow { country: 102, owned_state_count: 0, ..Default::default() },
                CountryCounterInputRow { country: 103, owned_state_count: 2, ..Default::default() },
                CountryCounterInputRow { country: 104, owned_state_count: 1, ..Default::default() },
                CountryCounterInputRow { country: 105, owned_state_count: 1, ..Default::default() },
                CountryCounterInputRow { country: 999, owned_state_count: 1, ..Default::default() },
            ];
            snapshot(synthetic, TableId::CountryCounterInputs, &counters);
        }
    });
    let facts = Facts { identities: Arc::new(synthetic_identities()), ..Facts::default() };
    Campaign { facts, recording, stretches: vec![(0, 0, 19), (0, 23, 29)], span: Span::new(0, 29).unwrap(), witnessed: BTreeMap::new() }
}

fn cell<'a>(state: &'a State, key: &str, col: &str) -> &'a Cell {
    let row = state.table.position(&RowKey::from(key)).unwrap_or_else(|| panic!("missing row {key}"));
    state.table.cell(row, state.table.column(col).unwrap())
}

#[test]
fn politics_elections_covers_eligibility_cache_missing_refusal_gap_and_rekey() {
    let campaign = synthetic_elections_campaign();
    let states = capture(&campaign);
    let last = base_hour();
    let expected_next = election_date(last, 48);
    let cached = cached_hour();

    let h0 = &states[&0];
    assert_eq!(h0.missing, None);
    assert_eq!(h0.population.unplaced, 1, "unplaced eligible id 999 is counted");
    assert!(h0.table.position(&RowKey::from("MNN#1")).is_none(), "has_elections false has no row");
    assert!(h0.table.position(&RowKey::from("PQQ#2")).is_none(), "zero owned states has no row");
    assert_eq!(cell(h0, "KRR#0", "last"), &Cell::Value(Value::known(Fixed::from(i64::from(last)))));
    assert_eq!(cell(h0, "KRR#0", "next"), &Cell::Value(Value::known(Fixed::from(i64::from(expected_next)))));
    assert!(matches!(cell(h0, "VXX#3", "last"), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains("holds elections")));
    assert!(matches!(cell(h0, "VXX#3", "next"), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains("holds elections")));
    assert!(matches!(cell(h0, "ZYY#4", "last"), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains("cache")));
    assert_eq!(cell(h0, "ZYY#4", "next"), &Cell::Value(Value::known(Fixed::from(i64::from(cached)))));
    assert!(matches!(cell(h0, "WQQ#5", "last"), Cell::Value(Value::NotRecorded(_))));
    assert!(matches!(cell(h0, "WQQ#5", "next"), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains("cache")));

    let h5 = &states[&5];
    assert_eq!(h5.missing, None, "missing counters leaves politics lit with unknown owned states");
    assert!(h5.table.position(&RowKey::from("MNN#1")).is_none(), "has_elections false still has no row when counters are missing");
    assert!(matches!(cell(h5, "KRR#0", "last"), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains("not recorded")));
    assert!(matches!(cell(h5, "KRR#0", "next"), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains("not recorded")));
    assert!(h5.table.position(&RowKey::from("PQQ#2")).is_some(), "PQQ cannot be excluded when owned states are not recorded");

    let h10 = &states[&10];
    assert!(h10.missing.as_deref().is_some_and(|why| why.contains("Politics")), "missing politics refuses the hour: {:?}", h10.missing);
    assert_eq!(h10.table.len(), 0);

    let h12 = &states[&12];
    assert!(h12.missing.as_deref().is_some_and(|why| why.contains("Who holds each tag")), "missing holders refuses the hour: {:?}", h12.missing);
    assert_eq!(h12.table.len(), 0);

    let h15 = &states[&15];
    assert_eq!(h15.missing, None);
    assert!(h15.table.position(&RowKey::from("KRR#0")).is_none());
    assert_eq!(cell(h15, "QRR#0", "next"), &Cell::Value(Value::known(Fixed::from(i64::from(expected_next)))));

    let h21 = &states[&21];
    assert!(h21.missing.is_some(), "gap refuses the hour");
    assert_eq!(h21.table.len(), 0);

    let h23 = &states[&23];
    assert_eq!(h23.missing, None, "recovers after gap");
    assert_eq!(cell(h23, "QRR#0", "next"), &Cell::Value(Value::known(Fixed::from(i64::from(expected_next)))));
}

#[test]
fn next_elections_view_derives_days_and_term_served_and_propagates_not_recorded() {
    let view = &next_elections::DEFAULT;
    let Program::Table(program) = view.program else { panic!("next elections is a table view") };
    let last = base_hour();
    let next = last + 100 * 24;
    let cache_reason = Reason::new("The last election date is unset or reset").unwrap();
    let missing_next = Reason::new("The next election cache was not recorded").unwrap();

    let mut table = Table::new(vec![
        Column::new("name", "name"),
        Column::new("paint", "paint"),
        Column::new("art", "art"),
        Column::new("tag", "tag"),
        Column::new("last", "Last election"),
        Column::new("next", "Election"),
    ]);
    let text = |s: &str| Cell::Text(TextValue::Known(Text::new(s).unwrap()));
    table
        .push(
            RowKey::from("KRR#0"),
            vec![text("Korr Republic"), Cell::Paint(Paint::Series(0)), Cell::Empty, text("KRR"), Cell::Value(Value::known(Fixed::from(i64::from(last)))), Cell::Value(Value::known(Fixed::from(i64::from(next))))],
        )
        .unwrap();
    table
        .push(
            RowKey::from("ZYY#4"),
            vec![text("Zeyy Federation"), Cell::Paint(Paint::Series(1)), Cell::Empty, text("ZYY"), Cell::Value(Value::NotRecorded(cache_reason.clone())), Cell::Value(Value::known(Fixed::from(i64::from(next))))],
        )
        .unwrap();
    table
        .push(
            RowKey::from("WQQ#5"),
            vec![text("Weqq Canton"), Cell::Paint(Paint::Series(2)), Cell::Empty, text("WQQ"), Cell::Value(Value::NotRecorded(cache_reason.clone())), Cell::Value(Value::NotRecorded(missing_next.clone()))],
        )
        .unwrap();
    let state = State::new(table);
    let options = view.options(Vec::new()).unwrap();

    let hour_a = last + 25 * 24;
    let model_a = program(&options, &state, &Population::default(), &Beside::NONE, hour_a).unwrap();
    let keys: Vec<&str> = model_a.columns().iter().map(|c| &*c.key).collect();
    assert_eq!(keys[1..], ["country", "term", "days", "next"]);
    let (term_col, days_col, next_col) = (model_a.column("term").unwrap(), model_a.column("days").unwrap(), model_a.column("next").unwrap());
    assert_eq!(model_a.spec().sort, Some((u16::try_from(days_col).unwrap(), Direction::Ascending)));
    let row_a = |key: &str| model_a.rows().position(&RowKey::from(key)).unwrap();
    assert_eq!(model_a.rows().cell(row_a("KRR#0"), days_col).value().and_then(Value::measured), Some(Fixed::integer(75)));
    assert_eq!(model_a.rows().cell(row_a("KRR#0"), term_col).value().and_then(Value::measured), Some(Fixed::new(2500, 2).unwrap()));
    assert_eq!(model_a.rows().cell(row_a("KRR#0"), next_col).value().and_then(Value::measured), Some(Fixed::integer(i128::from(next))));
    assert_eq!(model_a.rows().cell(row_a("ZYY#4"), days_col).value().and_then(Value::measured), Some(Fixed::integer(75)));
    assert_eq!(model_a.rows().cell(row_a("ZYY#4"), term_col).value(), Some(&Value::NotRecorded(cache_reason.clone())));
    assert_eq!(model_a.rows().cell(row_a("WQQ#5"), days_col).value(), Some(&Value::NotRecorded(missing_next.clone())));
    assert_eq!(model_a.rows().cell(row_a("WQQ#5"), term_col).value(), Some(&Value::NotRecorded(missing_next.clone())));
    assert_eq!(model_a.rows().cell(row_a("WQQ#5"), next_col).value(), Some(&Value::NotRecorded(missing_next)));

    let hour_b = last + 80 * 24;
    let model_b = program(&options, &state, &Population::default(), &Beside::NONE, hour_b).unwrap();
    let row_b = model_b.rows().position(&RowKey::from("KRR#0")).unwrap();
    assert_eq!(model_b.rows().cell(row_b, days_col).value().and_then(Value::measured), Some(Fixed::integer(20)));
    assert_eq!(model_b.rows().cell(row_b, term_col).value().and_then(Value::measured), Some(Fixed::new(8000, 2).unwrap()));

    let only = view.options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from("KRR")]))]).unwrap();
    let filtered = program(&only, &state, &Population::default(), &Beside::NONE, hour_a).unwrap();
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered.rows().key(0).as_str(), "KRR#0");

    let bare = State::new(Table::new(vec![Column::new("name", "name")]));
    assert!(program(&options, &bare, &Population::default(), &Beside::NONE, hour_a).unwrap_err().contains("election dates"));
}

#[test]
fn politics_elections_stored_bytes_and_version_pin() {
    let campaign = synthetic_elections_campaign();
    let registration = Registration::Chain(&DATASET);
    let instance = ELECTIONS.instance(ELECTIONS.defaults());
    bake::testing::check_dataset(&campaign, registration, &instance, &[8, 17]).unwrap();
    bake::testing::assert_pin(
        &campaign,
        registration,
        &instance,
        &[8, 17],
        1,
        "5943 bytes a6096f7af9fd44f5b08a7acf84d994c99becadd9d5266ce2cc760be90c18aa1c",
    );
}
