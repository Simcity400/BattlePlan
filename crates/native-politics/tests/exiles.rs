use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Dataset, Facts, Fold, Hour, Identities, Identity, Instance, Registration, State};
use native_politics::exiles::{DATASET, EXILES};
use native_politics::governments_in_exile;
use replay_data::rows::{CountryDeployedManpowerRow, CountryStabilityInputRow, Recorded, SliceReadRow, TableId, TagHolderRow, TagNameRow};
use timeline::Span;
use views::{Beside, OptionValue, Population, Program};
use widget_core::model::{Cell, Column, Paint, RowKey, Table};
use widget_core::{Bound, Direction, Fixed, Format, NumberFormat, Percent, Reason, Text, TextValue, Value};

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
    let instance = EXILES.instance(EXILES.defaults());
    let _ = bake::testing::stored_digest(campaign, Registration::Chain(&SPY), &instance, &[]);
    CAPTURE.with(|slot| *slot.borrow_mut() = None);
    let rows = held.lock().unwrap().clone();
    rows.into_iter().collect()
}

fn synthetic_identities() -> Identities {
    let mut identities = Identities::default();
    identities.known(0, 1_000);
    for (tag, name, index) in [
        ("KRR", "Korr Republic", 0),
        ("MNN", "Menn Directorate", 1),
        ("QRR", "Qorr Commonwealth", 2),
        ("PQQ", "Peqq Freeholds", 3),
        ("VXX", "Vexx League", 4),
        ("ZYY", "Zeyy Federation", 5),
    ] {
        identities.push(
            tag,
            0,
            Identity { name: TextValue::Known(Text::new(name).unwrap()), paint: Paint::Series(index), art: Some(dataset::art::flag([tag], tag)) },
        );
    }
    identities
}

fn synthetic_exiles_campaign() -> Campaign {
    let recording = recording(1, |synthetic, hour| {
        let names = vec![
            TagNameRow { number: 0, tag: b"KRR".to_vec() },
            TagNameRow { number: 1, tag: b"MNN".to_vec() },
            TagNameRow { number: 2, tag: b"PQQ".to_vec() },
            TagNameRow { number: 3, tag: b"VXX".to_vec() },
            TagNameRow { number: 4, tag: b"ZYY".to_vec() },
            TagNameRow { number: 5, tag: b"QRR".to_vec() },
        ];
        snapshot(synthetic, TableId::TagNames, &names);
        if hour != 12 {
            let host_holder = if hour >= 15 { holder("QRR", 5, 1, 101) } else { holder("MNN", 1, 1, 101) };
            let holders: Vec<TagHolderRow> = vec![
                holder("KRR", 0, 0, 100),
                host_holder,
                holder("PQQ", 2, 2, 102),
                holder("VXX", 3, 3, 103),
                holder("ZYY", 4, 4, 104),
            ];
            snapshot(synthetic, TableId::TagHolders, &holders);
        }
        if hour != 10 {
            let stability = vec![
                CountryStabilityInputRow {
                    country: 100,
                    exile_host: Recorded::Value(Some(101)),
                    exile_legitimacy: Recorded::Value(Some(7_500_000)),
                    exile_manpower: Recorded::Value(Some(12_000)),
                    exile_manpower_cap: Recorded::Value(Some(50_000)),
                    exile_leaders: Recorded::Value(Some(3)),
                    ..Default::default()
                },
                CountryStabilityInputRow {
                    country: 101,
                    exile_host: Recorded::Value(Some(0)),
                    ..Default::default()
                },
                CountryStabilityInputRow {
                    country: 102,
                    exile_host: Recorded::Value(Some(9_999)),
                    exile_legitimacy: Recorded::Value(Some(4_000_000)),
                    exile_manpower: Recorded::NotRecorded,
                    exile_manpower_cap: Recorded::Value(Some(20_000)),
                    exile_leaders: Recorded::Value(Some(1)),
                    ..Default::default()
                },
                CountryStabilityInputRow {
                    country: 103,
                    exile_host: Recorded::NotRecorded,
                    ..Default::default()
                },
                CountryStabilityInputRow {
                    country: 888,
                    exile_host: Recorded::Value(Some(101)),
                    exile_legitimacy: Recorded::Value(Some(2_000_000)),
                    exile_manpower: Recorded::Value(Some(1_000)),
                    exile_manpower_cap: Recorded::Value(Some(5_000)),
                    exile_leaders: Recorded::Value(Some(0)),
                    ..Default::default()
                },
            ];
            snapshot(synthetic, TableId::CountryStabilityInputs, &stability);
        }
        if hour != 7 {
            let read = |owner: u32, sample_hour: i32| SliceReadRow { table: TableId::CountryStabilityInputs.index() as u32, owner, sample_hour };
            let sampled = i32::try_from(hour - hour % 4).unwrap();
            snapshot(synthetic, TableId::SliceReads, &[read(100, sampled), read(888, sampled)]);
        }
        if hour != 5 {
            let deployed = vec![
                CountryDeployedManpowerRow { slot: 0, exile_air: Recorded::Value(420), ..Default::default() },
                CountryDeployedManpowerRow { slot: 2, exile_air: Recorded::NotRecorded, ..Default::default() },
            ];
            snapshot(synthetic, TableId::CountryDeployedManpower, &deployed);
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
fn politics_exiles_covers_host_identity_missing_figures_refusals_and_host_rekey() {
    let campaign = synthetic_exiles_campaign();
    let states = capture(&campaign);

    let h0 = &states[&0];
    assert_eq!(h0.missing, None);
    assert_eq!(h0.population.unplaced, 1, "unplaced exiled id 888 is counted");
    assert!(
        h0.population.refused.as_ref().is_some_and(|why| why.as_str().contains("1 countries' exile hosts are not recorded")),
        "missing exile_host counted in refusal: {:?}",
        h0.population.refused
    );
    assert!(h0.table.position(&RowKey::from("MNN#1")).is_none(), "exile_host == 0 has no row");
    assert!(h0.table.position(&RowKey::from("VXX#3")).is_none(), "unrecorded exile_host has no row");

    assert_eq!(cell(h0, "KRR#0", "host"), &Cell::Text(TextValue::Known(Text::new("Menn Directorate").unwrap())));
    assert_eq!(cell(h0, "KRR#0", "host-art"), &Cell::Art(dataset::art::flag(["MNN"], "MNN")));
    assert_eq!(cell(h0, "KRR#0", "host-tag"), &Cell::Text(TextValue::Known(Text::new("MNN").unwrap())), "the host's tag, so a chosen host finds the governments it hosts");
    assert_eq!(cell(h0, "PQQ#2", "host-tag"), &Cell::Empty, "a host with no identity has no tag");
    assert_eq!(cell(h0, "KRR#0", "legitimacy"), &Cell::Value(Value::known(Fixed::from_i64(7_500_000, 5).unwrap())));
    assert_eq!(cell(h0, "KRR#0", "manpower"), &Cell::Value(Value::known(Fixed::from(12_000i64))));
    assert_eq!(cell(h0, "KRR#0", "manpower-cap"), &Cell::Value(Value::known(Fixed::from(50_000i64))));
    assert_eq!(cell(h0, "KRR#0", "air-crews"), &Cell::Value(Value::known(Fixed::from(420i64))));
    assert_eq!(cell(h0, "KRR#0", "leaders"), &Cell::Value(Value::known(Fixed::from(3i64))));

    assert!(matches!(
        cell(h0, "PQQ#2", "host"),
        Cell::Text(TextValue::Partial { text, reason, bound: Bound::Partial })
            if text.as_str() == "9999" && reason.as_str().contains("host has no identity")
    ));
    assert_eq!(cell(h0, "PQQ#2", "host-art"), &Cell::Empty);
    assert_eq!(cell(h0, "PQQ#2", "legitimacy"), &Cell::Value(Value::known(Fixed::from_i64(4_000_000, 5).unwrap())));
    assert!(matches!(cell(h0, "PQQ#2", "manpower"), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains("manpower")));
    assert_eq!(cell(h0, "PQQ#2", "manpower-cap"), &Cell::Value(Value::known(Fixed::from(20_000i64))));
    assert!(matches!(cell(h0, "PQQ#2", "air-crews"), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains("air crews")));
    assert_eq!(cell(h0, "PQQ#2", "leaders"), &Cell::Value(Value::known(Fixed::from(1i64))));
    assert_eq!(cell(h0, "KRR#0", "read-hour"), &Cell::Value(Value::Zero), "the hour its figures were read");
    assert!(matches!(cell(h0, "PQQ#2", "read-hour"), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains("were read was not recorded")));
    assert_eq!(cell(&states[&6], "KRR#0", "read-hour"), &Cell::Value(Value::known(Fixed::from(4i64))), "figures read four hours before are still shown, with the hour they were read");
    assert!(matches!(cell(&states[&7], "KRR#0", "read-hour"), Cell::Value(Value::NotRecorded(_))), "unknown read hours withhold only this column");
    assert_eq!(cell(&states[&7], "KRR#0", "manpower"), &Cell::Value(Value::known(Fixed::from(12_000i64))));

    let h5 = &states[&5];
    assert_eq!(h5.missing, None, "missing deployed manpower does not refuse the hour");
    assert_eq!(cell(h5, "KRR#0", "manpower"), &Cell::Value(Value::known(Fixed::from(12_000i64))));
    assert!(matches!(cell(h5, "KRR#0", "air-crews"), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains("not recorded")));

    let h10 = &states[&10];
    assert!(h10.missing.as_deref().is_some_and(|why| why.contains("Exile status")), "missing stability refuses hour: {:?}", h10.missing);
    assert_eq!(h10.table.len(), 0);

    let h12 = &states[&12];
    assert!(h12.missing.as_deref().is_some_and(|why| why.contains("Who holds each tag")), "missing holders refuses hour: {:?}", h12.missing);

    let h15 = &states[&15];
    assert_eq!(h15.missing, None);
    assert_eq!(cell(h15, "KRR#0", "host"), &Cell::Text(TextValue::Known(Text::new("Qorr Commonwealth").unwrap())));
    assert_eq!(cell(h15, "KRR#0", "host-art"), &Cell::Art(dataset::art::flag(["QRR"], "QRR")));

    let h21 = &states[&21];
    assert!(h21.missing.is_some());
    assert_eq!(h21.table.len(), 0);

    let h23 = &states[&23];
    assert_eq!(h23.missing, None);
    assert_eq!(cell(h23, "KRR#0", "host"), &Cell::Text(TextValue::Known(Text::new("Qorr Commonwealth").unwrap())));
}

#[test]
fn governments_in_exile_view_shows_host_legitimacy_track_and_manpower_of_cap_sorted_by_manpower() {
    let view = &governments_in_exile::DEFAULT;
    let Program::Stamped(views::Stamped::Table(program)) = view.program else { panic!("governments in exile is a table view") };
    let text = |s: &str| Cell::Text(TextValue::Known(Text::new(s).unwrap()));
    let missing = Reason::new("Exile manpower was not recorded at this hour").unwrap();
    let mut table = Table::new(vec![
        Column::new("name", "name"),
        Column::new("paint", "paint"),
        Column::new("art", "art"),
        Column::new("tag", "tag"),
        Column::new("host", "Host"),
        Column::new("host-art", "Host Flag"),
        Column::new("host-tag", "Host Tag"),
        Column::new("legitimacy", "Legitimacy").format(Format::Number(NumberFormat::new(0).percent(Percent::Points))),
        Column::new("manpower", "Manpower").format(Format::Integer),
        Column::new("manpower-cap", "Manpower Cap").format(Format::Integer),
        Column::new("air-crews", "Air Crews").format(Format::Integer),
        Column::new("leaders", "Army Leaders").format(Format::Integer),
        Column::new("read-hour", "Resources Last Read").format(Format::Integer),
    ]);
    table
        .push(
            RowKey::from("KRR#0"),
            vec![
                text("Korr Republic"),
                Cell::Paint(Paint::Series(0)),
                Cell::Art(dataset::art::flag(["KRR"], "KRR")),
                text("KRR"),
                text("Menn Directorate"),
                Cell::Art(dataset::art::flag(["MNN"], "MNN")),
                text("MNN"),
                Cell::Value(Value::known(Fixed::from_i64(7_500_000, 5).unwrap())),
                Cell::Value(Value::known(Fixed::from(12_000i64))),
                Cell::Value(Value::known(Fixed::from(50_000i64))),
                Cell::Value(Value::known(Fixed::from(420i64))),
                Cell::Value(Value::known(Fixed::from(3i64))),
                Cell::Value(Value::known(Fixed::from(4i64))),
            ],
        )
        .unwrap();
    table
        .push(
            RowKey::from("PQQ#2"),
            vec![
                text("Peqq Freeholds"),
                Cell::Paint(Paint::Series(1)),
                Cell::Empty,
                text("PQQ"),
                text("Menn Directorate"),
                Cell::Empty,
                Cell::Empty,
                Cell::Value(Value::known(Fixed::from_i64(4_000_000, 5).unwrap())),
                Cell::Value(Value::NotRecorded(missing.clone())),
                Cell::Value(Value::known(Fixed::from(20_000i64))),
                Cell::Value(Value::known(Fixed::from(0i64))),
                Cell::Value(Value::known(Fixed::from(1i64))),
                Cell::Value(Value::known(Fixed::from(10i64))),
            ],
        )
        .unwrap();
    let state = State::new(table);
    let options = view.options(Vec::new()).unwrap();
    let model = program(&options, &state, &Population::default(), &Beside::NONE, 10).unwrap();
    let keys: Vec<&str> = model.columns().iter().map(|c| &*c.key).collect();
    assert_eq!(keys[1..], ["country", "host", "legitimacy", "manpower", "air-crews", "leaders"], "the cap is read with the manpower, as its denominator");
    let leg_col = model.column("legitimacy").unwrap();
    let mp_col = model.column("manpower").unwrap();
    assert_eq!(model.spec().sort, Some((u16::try_from(mp_col).unwrap(), Direction::Descending)), "manpower first, as the old table sorted");
    assert_eq!((model.look(leg_col).kind, model.look(mp_col).kind, model.look(mp_col).bars), (widget_table::Kind::Track, widget_table::Kind::OutOf, true));
    let row_k = model.rows().position(&RowKey::from("KRR#0")).unwrap();
    let figure = |row: usize, col: usize| match model.rows().cell(row, col) {
        widget_table::TableCell::Figure(f) => (**f).clone(),
        other => panic!("not a figure: {other:?}"),
    };
    assert_eq!(figure(row_k, leg_col).bar.as_ref().and_then(Value::measured).map(Fixed::approx_f64), Some(0.75), "75% legitimacy fills three quarters of its track");
    let manpower = figure(row_k, mp_col);
    assert_eq!((manpower.value.measured(), manpower.of.as_ref().and_then(Value::measured)), (Some(Fixed::from(12_000i64)), Some(Fixed::from(50_000i64))));
    let row_p = model.rows().position(&RowKey::from("PQQ#2")).unwrap();
    assert_eq!(model.rows().cell(row_p, mp_col).value(), Some(&Value::NotRecorded(missing)));
    assert_eq!(figure(row_p, mp_col).of.as_ref().and_then(Value::measured), Some(Fixed::from(20_000i64)), "a cap is kept where the manpower was not read");
    let tips = |row: usize| match model.rows().cell(row, 0) {
        widget_table::TableCell::Info(info) => info.tips.iter().map(|tip| (tip.label.to_string(), tip.figure.clone())).collect::<Vec<_>>(),
        other => panic!("no row info: {other:?}"),
    };
    assert_eq!(
        tips(row_k),
        [("Resources Last Read".to_owned(), widget_table::TipFigure::Text(TextValue::Known(Text::new(widget_core::date::format_day(4)).unwrap())))],
        "figures read before the shown hour say when"
    );
    assert!(tips(row_p).is_empty(), "figures read at the shown hour say nothing more");

    let host = view.options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from("MNN")]))]).unwrap();
    let hosted = program(&host, &state, &Population::default(), &Beside::NONE, 10).unwrap();
    assert_eq!((0..hosted.len()).map(|i| hosted.rows().key(i).as_str()).collect::<Vec<_>>(), ["KRR#0"], "choosing a host shows the governments it hosts");

    let only = view.options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from("KRR")]))]).unwrap();
    let filtered = program(&only, &state, &Population::default(), &Beside::NONE, 10).unwrap();
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered.rows().key(0).as_str(), "KRR#0");

    let bare = State::new(Table::new(vec![Column::new("name", "name")]));
    assert!(program(&options, &bare, &Population::default(), &Beside::NONE, 10).unwrap_err().contains("exile readings"));
}

#[test]
fn politics_exiles_stored_bytes_and_version_pin() {
    let campaign = synthetic_exiles_campaign();
    let registration = Registration::Chain(&DATASET);
    let instance = EXILES.instance(EXILES.defaults());
    bake::testing::check_dataset(&campaign, registration, &instance, &[8, 17]).unwrap();
    bake::testing::assert_pin(
        &campaign,
        registration,
        &instance,
        &[8, 17],
        3,
        "6386 bytes 2775bd286dd7f4805f23a283de3a2ba7e23fae9668543d4500d1e1dd8e336f31",
    );
}
