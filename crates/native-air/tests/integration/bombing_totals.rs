use std::collections::BTreeMap;
use std::sync::Arc;

use dataset_fixtures::{states};
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Facts, Identities, Identity, Registration, State};
use native_air::bombing_totals::{
    self, BOMBING_TOTALS, DEALT_COL, OVERFLOW_WHY, TAKEN_COL, UNATTRIBUTED_BOTH, UNATTRIBUTED_DEALT, UNATTRIBUTED_TAKEN, UNSUPPORTED_CAUSE,
};
use native_air::bombing_totals_view;
use replay_data::rows::{BombingTotalRow, BuildingBombingDamageCause, BuildingBombingDamageRow, CountryLinkRow, Recorded, TableId, TagNameRow};
use timeline::Span;
use views::{Beside, Family, OptionValue, Program};
use widget_models::bars::{Form, col as bars_col};
use widget_data::model::{Cell, Paint, RowKey};
use widget_data::date::format_day;
use widget_data::{Bound, Fixed, Text, TextValue, Value};

const KRR_ID: u32 = 100;
const MNN_ID: u32 = 101;
const PQQ_ID: u32 = 102;

fn facts() -> Facts {
    let mut identities = Identities::default();
    identities.known(0, 1_000);
    for (index, (tag, name)) in [(0, ("KRR", "Korrland")), (1, ("MNN", "Mennish")), (2, ("PQQ", "Peqqia")), (3, ("QRR", "Qorrland"))] {
        identities.push(tag, 0, Identity { name: TextValue::Known(Text::new(name).unwrap()), paint: Paint::Series(index), art: None });
    }
    Facts { identities: Arc::new(identities), ..Facts::default() }
}

fn bombing_row(slot: u32, id: u32, cause: BuildingBombingDamageCause, dealt: i64, taken: i64) -> BombingTotalRow {
    BombingTotalRow {
        slot,
        id,
        cause: cause as u8,
        dealt: Recorded::Value(dealt),
        taken: Recorded::Value(taken),
        late: 0,
    }
}

fn synthetic_bombing_totals_campaign() -> Campaign {
    let recorded = recording(1, |synthetic, hour| {
        if hour == 9 {
            return;
        }
        snapshot(
            synthetic,
            TableId::TagNames,
            &["KRR", "MNN", "PQQ", "QRR"]
                .iter()
                .zip(0..)
                .map(|(tag, number)| TagNameRow { number, tag: tag.as_bytes().to_vec() })
                .collect::<Vec<_>>(),
        );
        if hour != 7 {
            let krr_holder = if hour >= 8 { holder("QRR", 3, 0, KRR_ID) } else { holder("KRR", 0, 0, KRR_ID) };
            snapshot(synthetic, TableId::TagHolders, &[krr_holder, holder("MNN", 1, 1, MNN_ID), holder("PQQ", 2, 2, PQQ_ID)]);
        }
        if hour != 6 {
            let mut rows = vec![
                bombing_row(0, KRR_ID, BuildingBombingDamageCause::AirMission, 10_000_000, 25_000_000),
                bombing_row(0, KRR_ID, BuildingBombingDamageCause::AirNaval, 5_000_000, 10_000_000),
                bombing_row(0, KRR_ID, BuildingBombingDamageCause::LandCombat, 90_000_000, 90_000_000),
                bombing_row(1, MNN_ID, BuildingBombingDamageCause::AirMission, 60_000_000, 5_000_000),
            ];
            if hour == 2 {
                rows.push(bombing_row(0, KRR_ID, BuildingBombingDamageCause::Unknown, 3_000_000, 0));
            }
            if hour == 3 {
                rows.push(bombing_row(BombingTotalRow::NONE, BombingTotalRow::NONE, BuildingBombingDamageCause::AirMission, 2_000_000, 0));
            }
            if hour == 4 {
                rows.push(bombing_row(BombingTotalRow::NONE, BombingTotalRow::NONE, BuildingBombingDamageCause::AirMission, 2_000_000, 1_000_000));
            }
            if hour == 5 {
                rows[0].taken = Recorded::NotRecorded;
            }
            if hour == 8 {
                rows.push(bombing_row(9, 999, BuildingBombingDamageCause::AirMission, 4_000_000, 0));
            }
            snapshot(synthetic, TableId::BombingTotals, &rows);
        }
    });
    Campaign {
        facts: facts(),
        recording: recorded,
        stretches: vec![(0, 0, 8), (0, 10, 11)],
        span: Span::new(0, 11).unwrap(),
        witnessed: BTreeMap::new(),
    }
}

fn cell<'s>(state: &'s State, key: &str, col: &str) -> &'s Cell {
    let row = state.table.position(&RowKey::from(key)).unwrap_or_else(|| panic!("row {key} missing"));
    let col = state.table.column(col).unwrap_or_else(|| panic!("column {col} missing"));
    state.table.cell(row, col)
}

fn bar_cell<'m>(model: &'m widget_models::bars::BarsModel, key: &str, col: &str) -> &'m Cell {
    let row = model.rows.position(&RowKey::from(key)).unwrap_or_else(|| panic!("bar row {key} missing"));
    let col = model.rows.column(col).unwrap_or_else(|| panic!("bar column {col} missing"));
    model.rows.cell(row, col)
}

fn bar_keys(model: &widget_models::bars::BarsModel) -> Vec<&str> {
    model.rows.rows().iter().map(|r| r.key.as_str()).collect()
}

#[test]
fn bombing_totals_dataset_aggregates_air_causes_ignores_land_and_handles_unsupported_unattributed_overflow_refusals_rekey_and_gap() {
    let campaign = synthetic_bombing_totals_campaign();
    let reg = Registration::Chain(&bombing_totals::DATASET);
    let instance = BOMBING_TOTALS.instance(BOMBING_TOTALS.defaults());
    let by_hour = states(&campaign, reg, &instance);

    let h0 = &by_hour[&0];
    assert_eq!(h0.missing, None);
    let zero = Cell::Value(Value::known(Fixed::new(0, 7).unwrap()));
    assert_eq!((cell(h0, "PQQ#2", TAKEN_COL.key), cell(h0, "PQQ#2", DEALT_COL.key)), (&zero, &zero), "a held country BombingTotals holds no row for bombed and was bombed by nothing: a recorded zero, not absent");
    assert_eq!(cell(h0, "KRR#0", TAKEN_COL.key), &Cell::Value(Value::known(Fixed::new(35_000_000, 7).unwrap())));
    assert_eq!(cell(h0, "KRR#0", DEALT_COL.key), &Cell::Value(Value::known(Fixed::new(15_000_000, 7).unwrap())));
    assert!(h0.table.column("total").is_none(), "damage inflicted and suffered are two views of the same hits, so no figure adds them");
    assert_eq!(cell(h0, "MNN#1", TAKEN_COL.key), &Cell::Value(Value::known(Fixed::new(5_000_000, 7).unwrap())));
    assert_eq!(cell(h0, "MNN#1", DEALT_COL.key), &Cell::Value(Value::known(Fixed::new(60_000_000, 7).unwrap())));

    let h2 = &by_hour[&2];
    assert!(matches!(
        cell(h2, "KRR#0", TAKEN_COL.key),
        Cell::Value(Value::Partial { value, reason, bound: Bound::AtLeast }) if *value == Fixed::new(35_000_000, 7).unwrap() && reason.as_str() == UNSUPPORTED_CAUSE
    ));
    assert_eq!(cell(h2, "MNN#1", DEALT_COL.key), &Cell::Value(Value::known(Fixed::new(60_000_000, 7).unwrap())));
    assert_eq!(h2.population.refused.as_ref().map(|r| r.as_str()), Some(UNSUPPORTED_CAUSE));

    let h3 = &by_hour[&3];
    assert_eq!(cell(h3, "KRR#0", TAKEN_COL.key), &Cell::Value(Value::known(Fixed::new(35_000_000, 7).unwrap())));
    assert!(matches!(
        cell(h3, "KRR#0", DEALT_COL.key),
        Cell::Value(Value::Partial { value, reason, bound: Bound::AtLeast }) if *value == Fixed::new(15_000_000, 7).unwrap() && reason.as_str() == UNATTRIBUTED_DEALT
    ));
    assert_eq!(h3.population.refused.as_ref().map(|r| r.as_str()), Some(UNATTRIBUTED_DEALT));

    let h4 = &by_hour[&4];
    assert!(matches!(
        cell(h4, "KRR#0", TAKEN_COL.key),
        Cell::Value(Value::Partial { reason, bound: Bound::AtLeast, .. }) if reason.as_str() == UNATTRIBUTED_TAKEN
    ));
    assert!(matches!(
        cell(h4, "KRR#0", DEALT_COL.key),
        Cell::Value(Value::Partial { reason, bound: Bound::AtLeast, .. }) if reason.as_str() == UNATTRIBUTED_DEALT
    ));
    assert_eq!(h4.population.refused.as_ref().map(|r| r.as_str()), Some(UNATTRIBUTED_BOTH));

    let h5 = &by_hour[&5];
    assert!(matches!(cell(h5, "KRR#0", TAKEN_COL.key), Cell::Value(Value::NotRecorded(why)) if why.as_str() == OVERFLOW_WHY));
    assert_eq!(cell(h5, "KRR#0", DEALT_COL.key), &Cell::Value(Value::known(Fixed::new(15_000_000, 7).unwrap())));

    assert!(by_hour[&6].missing.as_deref().is_some_and(|why| why.contains("Bombing totals")));
    assert!(by_hour[&7].missing.as_deref().is_some_and(|why| why.contains("Countries are")));

    let h8 = &by_hour[&8];
    assert_eq!(h8.missing, None);
    assert!(h8.table.position(&RowKey::from("QRR#0")).is_some());
    assert_eq!(cell(h8, "QRR#0", TAKEN_COL.key), &Cell::Value(Value::known(Fixed::new(35_000_000, 7).unwrap())));
    assert_eq!(h8.population.unplaced, 1);

    assert!(by_hour[&9].missing.is_some());
    assert_eq!(by_hour[&10].missing, None);
    assert_eq!(cell(&by_hour[&10], "QRR#0", DEALT_COL.key), &Cell::Value(Value::known(Fixed::new(15_000_000, 7).unwrap())));
}

#[test]
fn bombing_damage_view_projects_butterfly_ranked_by_the_chosen_side_without_ratio_and_handles_options_and_refusals() {
    let view = &bombing_totals_view::DEFAULT;
    assert_eq!(
        (view.kind, view.view, view.title, view.label, view.group, view.family),
        ("bombing-damage", "default", "Bombing Damage", "Butterfly", "Air", Family::Bars)
    );
    assert_eq!(view.hosted(), Ok(()));
    let Program::Stamped(views::Stamped::Bars(project)) = view.program else { panic!("expected Program::BarsAt") };

    let campaign = synthetic_bombing_totals_campaign();
    let by_hour = states(&campaign, Registration::Chain(&bombing_totals::DATASET), &BOMBING_TOTALS.instance(BOMBING_TOTALS.defaults()));

    let opts = view.options([]).unwrap();
    let h0 = &by_hour[&0];
    let pop0 = dataset::rows::population(h0);
    let m0 = project(&opts, h0, &pop0, &Beside::NONE, 0).unwrap();
    assert_eq!(m0.spec.0.form, Form::Paired);
    assert_eq!(m0.spec.0.left_header.as_deref(), Some("Damage Suffered"));
    assert_eq!(m0.spec.0.right_header.as_deref(), Some("Damage Inflicted"));
    assert_eq!(m0.spec.0.readout_header, None);
    assert_eq!(m0.spec.0.unit.as_deref(), Some("Building Levels"));
    assert_eq!(m0.spec.0.unranked, None);
    assert_eq!(bar_keys(&m0), vec!["MNN#1", "KRR#0"], "damage inflicted ranks by default");
    let by_suffered = view.options([("measure".to_owned(), OptionValue::Choice(Arc::from("taken")))]).unwrap();
    assert_eq!(bar_keys(&project(&by_suffered, h0, &pop0, &Beside::NONE, 0).unwrap()), vec!["KRR#0", "MNN#1"], "damage suffered alone ranks when chosen, never the two added");
    assert_eq!(bar_cell(&m0, "MNN#1", bars_col::LEFT), &Cell::Value(Value::known(Fixed::new(5_000_000, 7).unwrap())));
    assert_eq!(bar_cell(&m0, "MNN#1", bars_col::RIGHT), &Cell::Value(Value::known(Fixed::new(60_000_000, 7).unwrap())));
    assert_eq!(bar_cell(&m0, "MNN#1", bars_col::READOUT), &Cell::Empty);
    assert_eq!(bar_cell(&m0, "KRR#0", bars_col::LEFT), &Cell::Value(Value::known(Fixed::new(35_000_000, 7).unwrap())));
    assert_eq!(bar_cell(&m0, "KRR#0", bars_col::RIGHT), &Cell::Value(Value::known(Fixed::new(15_000_000, 7).unwrap())));

    let top_follow = view
        .options([("top".to_owned(), OptionValue::Count(Some(1))), ("follow".to_owned(), OptionValue::Country(Some(Arc::from("KRR"))))])
        .unwrap();
    let m0_tf = project(&top_follow, h0, &pop0, &Beside::NONE, 0).unwrap();
    assert_eq!(bar_keys(&m0_tf), vec!["MNN#1", "KRR#0"]);
    assert_eq!(m0_tf.spec.0.followed, Some(RowKey::from("KRR#0")));

    let only_absent = view
        .options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from("PQQ")]))])
        .unwrap();
    let m0_absent = project(&only_absent, h0, &pop0, &Beside::NONE, 0).unwrap();
    assert_eq!(bar_keys(&m0_absent), vec!["PQQ#2"]);
    assert_eq!(bar_cell(&m0_absent, "PQQ#2", bars_col::LEFT), &Cell::Value(Value::known(Fixed::new(0, 7).unwrap())), "a country with no bombing is a recorded zero, not absent");

    let bounded = {
        let at_least = |raw: i128| Cell::Value(Value::partial(Fixed::new(raw, 7).unwrap(), dataset::rows::reason(native_air::bombing::MISSED_HOURS), Bound::AtLeast));
        let t = &h0.table;
        let (taken, dealt, name) = (t.column(TAKEN_COL.key).unwrap(), t.column(DEALT_COL.key).unwrap(), t.column(dataset::NAME.key).unwrap());
        let pqq = t.row(&RowKey::from("PQQ#2")).unwrap().cells.to_vec();
        let qorrland = pqq.iter().enumerate().map(|(c, cell)| if c == name { Cell::Text(TextValue::Known(Text::new("Qorrland").unwrap())) } else { cell.clone() }).collect();
        let rows = t.rows().iter().map(|row| (row.key.clone(), row.cells.to_vec())).chain([(RowKey::from("QRR#3"), qorrland)]);
        let totals = |key: &str| match key {
            "KRR#0" => (5_000_000, 0),
            "MNN#1" => (0, 60_000_000),
            "QRR#3" => (35_000_000, 0),
            _ => (0, 0),
        };
        let mut table = widget_data::model::Table::new(t.columns().to_vec());
        for (key, mut cells) in rows {
            let (suffered, inflicted) = totals(key.as_str());
            (cells[taken], cells[dealt]) = (at_least(suffered), at_least(inflicted));
            table.push(key, cells).unwrap();
        }
        State::new(table)
    };
    let pop_bounded = dataset::rows::population(&bounded);
    let ranked = |options: &views::Options| bar_keys(&project(options, &bounded, &pop_bounded, &Beside::NONE, 0).unwrap()).into_iter().map(str::to_owned).collect::<Vec<_>>();
    assert_eq!(ranked(&opts), ["MNN#1", "QRR#3", "KRR#0"], "after missed hours every total is a lower bound: a country known only to have done at least nothing holds no place in the top, one that suffered damage keeps its place, and ties on damage inflicted break on damage suffered before the name");
    assert_eq!(ranked(&by_suffered), ["QRR#3", "KRR#0", "MNN#1"]);
    let followed = view.options([("follow".to_owned(), OptionValue::Country(Some(Arc::from("PQQ"))))]).unwrap();
    assert_eq!(ranked(&followed), ["MNN#1", "QRR#3", "KRR#0", "PQQ#2"], "the followed country is pinned whatever it holds");
    let every = view.options([("top".to_owned(), OptionValue::Count(None))]).unwrap();
    assert_eq!(ranked(&every), ["MNN#1", "QRR#3", "KRR#0", "PQQ#2"], "without a top every country is listed, the one with neither side last");
    let pinned = project(&followed, &bounded, &pop_bounded, &Beside::NONE, 0).unwrap();
    assert!(matches!(bar_cell(&pinned, "PQQ#2", bars_col::LEFT), Cell::Value(Value::Partial { bound: Bound::AtLeast, .. })), "the pinned row keeps its lower bound, never an exact zero");
    let nothing = |value: Value| {
        let t = &bounded.table;
        let (taken, dealt) = (t.column(TAKEN_COL.key).unwrap(), t.column(DEALT_COL.key).unwrap());
        let mut table = widget_data::model::Table::new(t.columns().to_vec());
        for row in t.rows() {
            let mut cells = row.cells.to_vec();
            (cells[taken], cells[dealt]) = (Cell::Value(value.clone()), Cell::Value(value.clone()));
            table.push(row.key.clone(), cells).unwrap();
        }
        let state = State::new(table);
        let model = project(&followed, &state, &dataset::rows::population(&state), &Beside::NONE, 0).unwrap();
        (bar_keys(&model).len(), model.spec.0.empty.clone().map(|e| (e.label().to_owned(), e.why().map(ToString::to_string))))
    };
    assert_eq!(nothing(Value::Zero), (0, Some(("No Country Above Zero".to_owned(), None))), "with no country holding a place, the followed one included, the top says so rather than listing a lone zero");
    assert_eq!(
        nothing(Value::partial(Fixed::ZERO, dataset::rows::reason(native_air::bombing::MISSED_HOURS), Bound::AtLeast)),
        (0, Some(("Nothing Seen".to_owned(), Some(native_air::bombing::MISSED_HOURS.to_owned())))),
        "when every total is at least nothing the top says what is known, with the reason, never that no country is above zero"
    );

    let h3 = &by_hour[&3];
    let pop3 = dataset::rows::population(h3);
    let m3 = project(&opts, h3, &pop3, &Beside::NONE, 3).unwrap();
    assert_eq!(m3.spec.0.unranked.as_deref(), Some(UNATTRIBUTED_DEALT));

    let h5 = &by_hour[&5];
    let pop5 = dataset::rows::population(h5);
    let m5 = project(&by_suffered, h5, &pop5, &Beside::NONE, 5).unwrap();
    assert!(m5.spec.0.unranked.as_deref().is_some_and(|why| why.contains("not recorded")));
    assert!(matches!(bar_cell(&m5, "KRR#0", bars_col::LEFT), Cell::Value(Value::NotRecorded(why)) if why.as_str() == OVERFLOW_WHY));

    let h6 = &by_hour[&6];
    let pop6 = dataset::rows::population(h6);
    assert!(project(&opts, h6, &pop6, &Beside::NONE, 6).unwrap_err().to_string().contains("Bombing totals"));
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Load {
    Whole,
    Missed,
    PartialFirstHour,
}

fn loaded_totals(load: Load) -> Campaign {
    let recorded = dataset::testing::recording_runs(&[(0, 5), (5, 5)], |synthetic, run, ordinal| {
        snapshot(synthetic, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }]);
        snapshot(synthetic, TableId::TagHolders, &[holder("KRR", 0, 0, KRR_ID)]);
        let taken = (i64::from(ordinal) + 1) * 10_000_000;
        snapshot(synthetic, TableId::BombingTotals, &[bombing_row(0, KRR_ID, BuildingBombingDamageCause::AirMission, 0, taken)]);
        if load == Load::PartialFirstHour && run == 1 && ordinal == 0 {
            synthetic.unavailable_unwritten(&[TableId::BuildingBombingDamage], b"event ledger first/branch/recovery interval is partial").unwrap();
        } else {
            snapshot::<BuildingBombingDamageRow>(synthetic, TableId::BuildingBombingDamage, &[]);
        }
    });
    let last = if load == Load::Missed { 3 } else { 4 };
    Campaign { facts: facts(), recording: recorded, stretches: vec![(0, 0, last), (1, 5, 9)], span: Span::new(0, 9).unwrap(), witnessed: BTreeMap::new() }
}

#[test]
fn bombing_totals_keep_the_gap_when_events_were_read_without_country_links() {
    let recorded = dataset::testing::recording_runs(&[(0, 5)], |s, _, hour| {
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }]);
        let mut events = Vec::new();
        if hour == 1 || hour == 3 {
            s.unavailable_unwritten(&[TableId::CountryLinks], b"country links unavailable").unwrap();
            let cause = if hour == 1 { BuildingBombingDamageCause::LandCombat } else { BuildingBombingDamageCause::AirMission };
            events.push(BuildingBombingDamageRow { id: u64::from(hour), game_hour: hour as i32, victim: KRR_ID, cause, amount_raw: 10_000_000, ..Default::default() });
        } else {
            snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR_ID)]);
            snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: KRR_ID, canonical_slot: 0 }]);
        }
        snapshot(s, TableId::BuildingBombingDamage, &events);
        snapshot::<BombingTotalRow>(s, TableId::BombingTotals, &[]);
    });
    let campaign = Campaign { facts: facts(), recording: recorded, stretches: vec![(0, 0, 4)], span: Span::new(0, 4).unwrap(), witnessed: BTreeMap::new() };
    let by_hour = states(&campaign, Registration::Chain(&bombing_totals::DATASET), &BOMBING_TOTALS.instance(BOMBING_TOTALS.defaults()));
    assert_eq!(cell(&by_hour[&2], "KRR#0", TAKEN_COL.key), &Cell::Value(Value::Zero), "land combat cannot change the air total");
    let why = format!("An hour on {} was only partly recorded, so anything in it may not be counted", format_day(3));
    assert_eq!(cell(&by_hour[&4], "KRR#0", TAKEN_COL.key), &Cell::Value(Value::partial(Fixed::new(0, 7).unwrap(), dataset::rows::reason(&why), Bound::AtLeast)));
}

#[test]
fn bombing_totals_carry_across_a_load() {
    let instance = BOMBING_TOTALS.instance(BOMBING_TOTALS.defaults());
    let taken = |state: &State| state.table.cell(state.table.position(&RowKey::from("KRR#0")).expect("the country's row"), state.table.column(TAKEN_COL.key).unwrap()).clone();
    let at_least = |raw: i128, why: &str| Cell::Value(Value::partial(Fixed::new(raw, 7).unwrap(), dataset::rows::reason(why), Bound::AtLeast));
    let carried = states(&loaded_totals(Load::Whole), Registration::Chain(&bombing_totals::DATASET), &instance);
    assert_eq!([4, 9].map(|hour| taken(&carried[&hour])), [Cell::Value(Value::known(Fixed::new(50_000_000, 7).unwrap())), Cell::Value(Value::known(Fixed::new(100_000_000, 7).unwrap()))], "the recorder counts bombing again from zero after a load, and the branch's damage so far is carried on");
    let missed = states(&loaded_totals(Load::Missed), Registration::Chain(&bombing_totals::DATASET), &instance);
    let unread = format!("An hour on {} was not recorded, so anything in it is not counted", format_day(4));
    assert_eq!(taken(&missed[&9]), at_least(90_000_000, &unread), "hours missed at the load make the carried damage a lower bound that names them");
    let partial = states(&loaded_totals(Load::PartialFirstHour), Registration::Chain(&bombing_totals::DATASET), &instance);
    assert_eq!(taken(&partial[&4]), Cell::Value(Value::known(Fixed::new(50_000_000, 7).unwrap())), "before the load every event was read");
    let in_part = format!("An hour on {} was only partly recorded, so anything in it may not be counted", format_day(5));
    assert_eq!([5, 9].map(|hour| taken(&partial[&hour])), [at_least(60_000_000, &in_part), at_least(100_000_000, &in_part)], "a run that starts an hour after its parent's last read misses that hour's update, so the totals from it on are lower bounds naming it, as in air.bombing");
}

#[test]
fn bombing_totals_after_a_load_at_the_parents_last_hour_say_they_may_miss_what_was_done_while_the_game_was_paused() {
    let recorded = dataset::testing::recording_runs(&[(0, 5), (4, 6)], |synthetic, run, ordinal| {
        snapshot(synthetic, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }]);
        snapshot(synthetic, TableId::TagHolders, &[holder("KRR", 0, 0, KRR_ID)]);
        snapshot(synthetic, TableId::BombingTotals, &[bombing_row(0, KRR_ID, BuildingBombingDamageCause::AirMission, 0, (i64::from(ordinal) + i64::from(run == 0)) * 10_000_000)]);
        if run == 1 && ordinal == 0 {
            synthetic.unavailable_unwritten(&[TableId::BuildingBombingDamage], b"event ledger first/branch/recovery interval is partial").unwrap();
        } else {
            snapshot::<BuildingBombingDamageRow>(synthetic, TableId::BuildingBombingDamage, &[]);
        }
    });
    let campaign = Campaign { facts: facts(), recording: recorded, stretches: vec![(0, 0, 4), (1, 4, 9)], span: Span::new(0, 9).unwrap(), witnessed: BTreeMap::new() };
    let instance = BOMBING_TOTALS.instance(BOMBING_TOTALS.defaults());
    let reg = &bombing_totals::DATASET;
    let mut fold = (reg.open)(&instance, &campaign.facts);
    let mut cursor = campaign.recording.cursor(0, reg.inputs);
    for hour in 0..=3 {
        fold.hour(&cursor.at(hour, hour == 0));
        fold.take(&mut Vec::new());
    }
    let mut records = Vec::new();
    assert!(fold.export(&mut |k, b| records.push((k, b.to_vec()))), "the recorder hands the run the parent's state of the hour before the join");
    let mut next = (reg.open)(&instance, &campaign.facts);
    next.import(&records).expect("the new run's fold takes the hand-over");
    next.joined(dataset::fold::Seam { last: 4, first: 4, handed: 3 });
    let mut cursor = campaign.recording.cursor(1, reg.inputs);
    for hour in 4..=9 {
        next.hour(&cursor.at(hour, hour == 4));
        next.take(&mut Vec::new());
    }
    let paused = format!("Anything in the hour of the load on {}, or done while the game was paused there, was not recorded", format_day(4));
    let state = next.shown();
    let taken = state.table.cell(state.table.position(&RowKey::from("KRR#0")).expect("the country's row"), state.table.column(TAKEN_COL.key).unwrap());
    assert_eq!(taken, &Cell::Value(Value::partial(Fixed::new(90_000_000, 7).unwrap(), dataset::rows::reason(&paused), Bound::AtLeast)), "handed the parent's state of the hour before, the run loses the hour of the load, and the bound names that hour, the pause there and its date");
}

#[test]
fn bombing_totals_handed_the_parents_reading_of_the_load_hour_count_it_and_may_miss_only_the_pause() {
    let recorded = dataset::testing::recording_runs(&[(0, 5), (4, 6)], |synthetic, run, ordinal| {
        snapshot(synthetic, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }]);
        snapshot(synthetic, TableId::TagHolders, &[holder("KRR", 0, 0, KRR_ID)]);
        snapshot(synthetic, TableId::BombingTotals, &[bombing_row(0, KRR_ID, BuildingBombingDamageCause::AirMission, 0, (i64::from(ordinal) + i64::from(run == 0)) * 10_000_000)]);
        if run == 1 && ordinal == 0 {
            synthetic.unavailable_unwritten(&[TableId::BuildingBombingDamage], b"event ledger first/branch/recovery interval is partial").unwrap();
        } else {
            snapshot::<BuildingBombingDamageRow>(synthetic, TableId::BuildingBombingDamage, &[]);
        }
    });
    let campaign = Campaign { facts: facts(), recording: recorded, stretches: vec![(0, 0, 4), (1, 4, 9)], span: Span::new(0, 9).unwrap(), witnessed: BTreeMap::new() };
    let instance = BOMBING_TOTALS.instance(BOMBING_TOTALS.defaults());
    let reg = &bombing_totals::DATASET;
    let mut fold = (reg.open)(&instance, &campaign.facts);
    let mut cursor = campaign.recording.cursor(0, reg.inputs);
    for hour in 0..=4 {
        fold.hour(&cursor.at(hour, hour == 0));
        fold.take(&mut Vec::new());
    }
    let mut records = Vec::new();
    assert!(fold.export(&mut |k, b| records.push((k, b.to_vec()))), "the recorder hands the run the parent's reading of the hour of the load");
    let mut next = (reg.open)(&instance, &campaign.facts);
    next.import(&records).expect("the new run's fold takes the hand-over");
    next.joined(dataset::fold::Seam { last: 4, first: 4, handed: 4 });
    let mut cursor = campaign.recording.cursor(1, reg.inputs);
    for hour in 4..=9 {
        next.hour(&cursor.at(hour, hour == 4));
        next.take(&mut Vec::new());
    }
    let paused = format!("Anything done while the game was paused at the load on {} was not recorded", format_day(4));
    let state = next.shown();
    let taken = state.table.cell(state.table.position(&RowKey::from("KRR#0")).expect("the country's row"), state.table.column(TAKEN_COL.key).unwrap());
    assert_eq!(taken, &Cell::Value(Value::partial(Fixed::new(100_000_000, 7).unwrap(), dataset::rows::reason(&paused), Bound::AtLeast)), "handed the parent's reading of the hour of the load, the run counts it as an unbroken run would, and the bound names only the pause");
}
