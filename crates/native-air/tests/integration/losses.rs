use std::collections::BTreeMap;
use std::sync::Arc;

use dataset_fixtures::{Dark, Held, series, states};
use dataset::chart_read::read;
use dataset::level::build;
use dataset::stream_out::SeriesOut;
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Facts, Identities, Identity, Registration, State};
use native_air::losses::{self, ABSENT, CAUSE_PREFIX, DEALT_COL, DEALT_PART, LOSSES, OVERFLOW_WHY, TAKEN_COL, TAKEN_PART, UNATTRIBUTED};
use native_air::losses_view;
use replay_data::rows::{AirLossEventRow, AirLossTotalRow, CountryLinkRow, Recorded, TableId, TagNameRow};
use timeline::Span;
use views::series::{HOLDERS, part_key};
use views::{Beside, Family, OptionValue, Program, Side, Window};
use widget_models::bars::{Bind, Form, Head, RatioTone, col as bars_col, project as project_bars};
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

fn loss_row(slot: u32, id: u32, region: u32, cause: u32, dk: i64, du: i64, tk: i64, tu: i64) -> AirLossTotalRow {
    AirLossTotalRow {
        slot,
        id,
        region,
        cause,
        dealt_known: Recorded::Value(dk),
        dealt_unknown: Recorded::Value(du),
        taken_known: Recorded::Value(tk),
        taken_unknown: Recorded::Value(tu),
        late: 0,
    }
}

fn synthetic_losses_campaign() -> Campaign {
    let recorded = recording(1, |synthetic, hour| {
        if hour == 8 {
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
        if hour != 6 {
            let krr_holder = if hour >= 7 { holder("QRR", 3, 0, KRR_ID) } else { holder("KRR", 0, 0, KRR_ID) };
            snapshot(synthetic, TableId::TagHolders, &[krr_holder, holder("MNN", 1, 1, MNN_ID), holder("PQQ", 2, 2, PQQ_ID)]);
        }
        if hour != 5 {
            let mut rows = vec![
                loss_row(0, KRR_ID, 10, 1, 100_000, 50_000, 200_000, 0),
                loss_row(0, KRR_ID, 20, 1, 50_000, 0, 100_000, 0),
                loss_row(0, KRR_ID, 10, 3, 0, 0, 400_000, 0),
                loss_row(1, MNN_ID, 10, 2, 500_000, 0, 100_000, 0),
            ];
            if hour == 2 || hour == 4 {
                rows.push(loss_row(1, MNN_ID, 10, 9, 0, 0, 150_000, 0));
            }
            if hour == 2 {
                rows.push(loss_row(AirLossTotalRow::NONE, MNN_ID, 10, 2, 0, 0, 30_000, 0));
            }
            if hour == 3 {
                rows.push(loss_row(AirLossTotalRow::NONE, AirLossTotalRow::NONE, 10, 1, 0, 0, 50_000, 0));
            }
            if hour == 4 {
                rows[0].taken_known = Recorded::NotRecorded;
            }
            snapshot(synthetic, TableId::AirLossTotals, &rows);
        }
    });
    let stretches = vec![(0, 0, 7), (0, 9, 10)];
    let tenures = Arc::new(dataset::tenures::Tenures::read(&recorded, &stretches));
    Campaign {
        facts: Facts { tenures, ..facts() },
        recording: recorded,
        stretches: vec![(0, 0, 7), (0, 9, 10)],
        span: Span::new(0, 10).unwrap(),
        witnessed: BTreeMap::new(),
    }
}

fn cell<'s>(state: &'s State, key: &str, col: &str) -> &'s Cell {
    let row = state.table.position(&RowKey::from(key)).unwrap_or_else(|| panic!("row {key} missing"));
    let col = state.table.column(col).unwrap_or_else(|| panic!("column {col} missing"));
    state.table.cell(row, col)
}

#[test]
fn losses_dataset_aggregates_totals_causes_unattributed_overflow_refusals_rekey_and_gap() {
    let campaign = synthetic_losses_campaign();
    let reg = Registration::Chain(&losses::DATASET);
    let instance = LOSSES.instance(LOSSES.defaults());
    let by_hour = states(&campaign, reg, &instance);
    let stream = series(&campaign, reg, &instance);

    let h0 = &by_hour[&0];
    assert_eq!(h0.missing, None);
    let zero = Cell::Value(Value::known(Fixed::new(0, 5).unwrap()));
    assert_eq!((cell(h0, "PQQ#2", TAKEN_COL.key), cell(h0, "PQQ#2", DEALT_COL.key), cell(h0, "PQQ#2", "cause:1")), (&zero, &zero, &zero), "a held country AirLossTotals holds no row for lost and shot down nothing: a recorded zero, not absent");
    assert_eq!(cell(h0, "KRR#0", TAKEN_COL.key), &Cell::Value(Value::known(Fixed::new(700_000, 5).unwrap())));
    assert_eq!(cell(h0, "KRR#0", DEALT_COL.key), &Cell::Value(Value::known(Fixed::new(200_000, 5).unwrap())));
    assert_eq!(cell(h0, "KRR#0", "cause:1"), &Cell::Value(Value::known(Fixed::new(300_000, 5).unwrap())));
    assert_eq!(cell(h0, "KRR#0", "cause:3"), &Cell::Value(Value::known(Fixed::new(400_000, 5).unwrap())));
    assert_eq!(cell(h0, "KRR#0", "cause:2"), &Cell::Value(Value::known(Fixed::new(0, 5).unwrap())));
    assert_eq!(stream.at(0, part_key(0, TAKEN_PART)), Held::Value(700_000));
    assert_eq!(stream.at(0, part_key(0, DEALT_PART)), Held::Value(200_000));
    assert_eq!(stream.at(0, part_key(1, TAKEN_PART)), Held::Value(100_000));
    assert_eq!(stream.at(0, part_key(1, DEALT_PART)), Held::Value(500_000));
    assert_eq!(stream.at(0, part_key(2, TAKEN_PART)), Held::Value(0));

    assert!(project_bars(&Bind::paired(TAKEN_COL.key, DEALT_COL.key), &h0.table, 0).is_ok());
    assert!(project_bars(&Bind::stacked_pair(TAKEN_COL.key, DEALT_COL.key), &h0.table, 0).is_ok());
    assert!(project_bars(&Bind::stacked(TAKEN_COL.key, CAUSE_PREFIX), &h0.table, 0).is_ok());

    let h2 = &by_hour[&2];
    assert_eq!(cell(h2, "MNN#1", "cause:9"), &Cell::Value(Value::known(Fixed::new(150_000, 5).unwrap())));
    assert_eq!(cell(h2, "MNN#1", TAKEN_COL.key), &Cell::Value(Value::known(Fixed::new(280_000, 5).unwrap())), "a loss the recorder could not place when it was read names its country, which counts it where it is held now");
    assert_eq!(cell(h2, "KRR#0", TAKEN_COL.key), &Cell::Value(Value::known(Fixed::new(700_000, 5).unwrap())), "and leaves every other country's total exact");
    assert_eq!(h2.population.refused, None);

    let h3 = &by_hour[&3];
    assert!(matches!(
        cell(h3, "KRR#0", TAKEN_COL.key),
        Cell::Value(Value::Partial { value, reason, bound: Bound::AtLeast }) if *value == Fixed::new(700_000, 5).unwrap() && reason.as_str() == UNATTRIBUTED
    ));
    assert_eq!(cell(h3, "KRR#0", DEALT_COL.key), &Cell::Value(Value::known(Fixed::new(200_000, 5).unwrap())));
    assert_eq!(h3.population.refused.as_ref().map(|r| r.as_str()), Some(UNATTRIBUTED));
    assert!(matches!(stream.at(3, part_key(0, TAKEN_PART)), Held::AtLeast(700_000, why) if why.as_ref() == UNATTRIBUTED), "unattributed losses keep the line as at least, like the table, never a break: {:?}", stream.at(3, part_key(0, TAKEN_PART)));
    assert_eq!(stream.at(3, part_key(0, DEALT_PART)), Held::Value(200_000));

    let h4 = &by_hour[&4];
    assert!(matches!(cell(h4, "KRR#0", TAKEN_COL.key), Cell::Value(Value::NotRecorded(why)) if why.as_str() == OVERFLOW_WHY));
    assert!(matches!(stream.at(4, part_key(0, TAKEN_PART)), Held::Missing(why) if why.as_ref() == OVERFLOW_WHY));

    assert!(by_hour[&5].missing.as_deref().is_some_and(|why| why.contains("Air losses are")));
    assert!(by_hour[&5].table.column("cause:9").is_none(), "a refused hour heads only the proved causes, whatever unproved cause the hour before it showed, so it reads the same however it was reached");
    assert!(matches!(stream.dark(5), Some(Dark::Blind(_))));
    assert!(by_hour[&6].missing.as_deref().is_some_and(|why| why.contains("Countries are")));
    assert!(matches!(stream.dark(6), Some(Dark::Blind(_))));

    let h7 = &by_hour[&7];
    assert_eq!(h7.missing, None);
    assert!(h7.table.position(&RowKey::from("QRR#0")).is_some());
    assert_eq!(stream.at(7, part_key(0, TAKEN_PART)), Held::Value(700_000));

    assert!(by_hour[&8].missing.is_some());
    assert!(matches!(stream.dark(8), Some(Dark::Gap(_))));
    assert_eq!(stream.at(9, part_key(0, TAKEN_PART)), Held::Value(700_000));
}

struct Hours {
    chunks: Vec<Span>,
    hours: Vec<(i32, Vec<u8>)>,
    levels: [Vec<(i32, Vec<u8>)>; dataset::level::LEVELS.len()],
}

impl dataset::chart_read::Source for Hours {
    fn chunks(&self) -> &[Span] {
        &self.chunks
    }

    fn hours(&mut self, _: usize, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String> {
        let shows = through.min(self.chunks[0].last());
        self.hours.iter().filter(|(at, _)| (from..=shows).contains(at)).for_each(|(at, bytes)| each(*at, bytes));
        Ok(shows)
    }

    fn level(&mut self, level: usize, _: usize, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String> {
        let span = dataset::level::level_span(self.chunks[0], dataset::level::LEVELS[level]);
        let shows = through.min(span.last());
        self.levels[level].iter().filter(|(at, _)| (from..=shows).contains(at)).for_each(|(at, bytes)| each(*at, bytes));
        Ok(shows)
    }
}

fn hour_of(gain: &dataset::chart_read::Gain) -> i32 {
    match gain {
        dataset::chart_read::Gain::Hour { hour, .. } => *hour,
        dataset::chart_read::Gain::Closed { bucket } => i32::try_from(bucket + 1).unwrap(),
    }
}

#[test]
fn losses_lines_view_draws_both_losses_per_country_ranks_by_one_and_steps() {
    let campaign = synthetic_losses_campaign();
    let holders = states(&campaign, Registration::Chain(&dataset::holders::DATASET), &dataset::holders::HOLDERS.instance(dataset::holders::HOLDERS.defaults()));
    let mut out = SeriesOut::new(ABSENT);
    let mut records: Vec<(i32, Vec<u8>)> = Vec::new();
    for hour in 0..=2 {
        out.begin(hour);
        out.lit();
        let taken = 700_000 + i64::from(hour) * 100_000;
        out.set(part_key(0, TAKEN_PART), if hour == 1 { dataset::stream::Reading::AtLeast(taken, Arc::from(UNATTRIBUTED)) } else { dataset::stream::Reading::Value(taken) });
        out.set(part_key(0, DEALT_PART), dataset::stream::Reading::Value(200_000));
        out.set(part_key(1, TAKEN_PART), dataset::stream::Reading::Value(100_000));
        out.set(part_key(1, DEALT_PART), dataset::stream::Reading::Value(500_000));
        let mut bytes = Vec::new();
        if hour == 0 {
            out.take(&mut Vec::new());
            out.seed(&mut bytes);
        } else {
            out.take(&mut bytes);
        }
        records.push((hour, bytes));
    }
    let chunk = Span::new(0, 2).unwrap();
    let levels = build(chunk, &records).unwrap();
    let mut source = Hours { chunks: vec![chunk], hours: records, levels };
    let mut r = read(&mut source, None, 0, 1, 0).unwrap();
    let initial_gains: Vec<(i32, views::Gain)> = std::mem::take(&mut r.gains).into_iter().map(|g| (hour_of(&g), views::Gain::Series(g))).collect();
    let mut edge = r.edge.clone();
    let window = Window::new(views::Base::Series(Box::new(r)), 0, 1, initial_gains);
    let slice = views::Slice { window: Arc::clone(&window), through: 1 };
    let reads = [HOLDERS];
    let sides = [Side::Read(Arc::new(holders[&0].clone()))];
    let beside = Beside::new(&reads, &sides);

    let Program::TimeChart(stepping) = losses_view::LINES.program else { panic!("expected time chart") };
    let taken_opts = losses_view::LINES.options([]).unwrap();
    let taken_model = (stepping.project)(&taken_opts, &slice, &beside, 1).unwrap();
    assert_eq!(taken_model.spec.0.measure.as_ref(), "Air Kills & Losses");
    assert_eq!(losses_view::RANK_BY.label, "Rank By");
    let taken_keys: Vec<String> = taken_model.keys().map(|k| k.as_str().to_owned()).collect();
    assert_eq!(taken_keys, ["KRR~part0", "KRR~part1", "MNN~part0", "MNN~part1"], "a country through its slots draws its own losses and enemy losses together");
    let named = |model: &widget_models::time_chart::TimeChartModel, key: &str| (model.name(&RowKey::from(key)).and_then(TextValue::text).map(|t| t.as_str().to_owned()), model.role(&RowKey::from(key)), model.paint(&RowKey::from(key)));
    assert_eq!(named(&taken_model, "KRR~part1"), (Some("Korrland · Kills".to_owned()), widget_models::time_chart::Role::Primary, Paint::Series(0)));
    assert_eq!(named(&taken_model, "KRR~part0"), (Some("Korrland · Losses".to_owned()), widget_models::time_chart::Role::Comparison, Paint::Series(0)), "losses are the country's secondary line in its own colour");
    let at = |key: &str| match taken_model.answer(&RowKey::from(key), 1) {
        Some(widget_models::time_chart::Answer::At { value, .. }) => value.measured(),
        other => panic!("{key}: {other:?}"),
    };
    assert_eq!(
        [at("KRR~part0"), at("KRR~part1"), at("MNN~part0"), at("MNN~part1")],
        [Some(Fixed::new(800_000, 5).unwrap()), Some(Fixed::new(200_000, 5).unwrap()), Some(Fixed::new(100_000, 5).unwrap()), Some(Fixed::new(500_000, 5).unwrap())],
        "the hour's hover lists every line, so it gives both losses of each country at the date"
    );
    match taken_model.answer(&RowKey::from("KRR~part0"), 1) {
        Some(widget_models::time_chart::Answer::At { value: value @ Value::Partial { bound: Bound::AtLeast, .. }, .. }) => {
            assert_eq!(value.measured(), Some(Fixed::new(800_000, 5).unwrap()));
            let spoken = widget_data::fact::printed(&value, &taken_model.spec.0.format).spoken;
            assert_eq!(spoken, "8 or more", "an hour with unattributed losses is said as at least its number, never its reason");
            assert!(value.reason().is_some_and(|r| r.as_str().ends_with(UNATTRIBUTED)), "the reading keeps its reason by type: {value:?}");
        }
        other => panic!("an hour with unattributed losses is drawn as at least, never as a break: {other:?}"),
    }

    let dealt_opts = losses_view::LINES
        .options([("measure".to_owned(), OptionValue::Choice(Arc::from("dealt")))])
        .unwrap();
    let dealt_model = (stepping.project)(&dealt_opts, &slice, &beside, 1).unwrap();
    let dealt_keys: Vec<String> = dealt_model.keys().map(|k| k.as_str().to_owned()).collect();
    assert_eq!(dealt_keys, taken_keys, "rank by changes only the ranking, never which lines a country draws");
    let top = |rank: &str| {
        let opts = losses_view::LINES.options([("measure".to_owned(), OptionValue::Choice(Arc::from(rank))), ("top".to_owned(), OptionValue::Count(Some(1)))]).unwrap();
        (stepping.project)(&opts, &slice, &beside, 1).unwrap().keys().map(|k| k.as_str().to_owned()).collect::<Vec<String>>()
    };
    assert_eq!(top("taken"), ["KRR~part0", "KRR~part1"], "ranked by own losses, Korrland (8) leads Mennish (1), and both its lines are drawn");
    assert_eq!(top("dealt"), ["MNN~part0", "MNN~part1"], "ranked by enemy losses, Mennish (5) leads Korrland (2)");

    let mut stepped = (stepping.project)(&taken_opts, &slice, &beside, 1).unwrap();
    let appended = edge.append(&mut source, 2);
    assert_eq!(appended.failed, None);
    let gains: Vec<(i32, views::Gain)> = appended.gains.into_iter().map(|g| (hour_of(&g), views::Gain::Series(g))).collect();
    assert!(window.extend(2, gains.clone()));
    let slice2 = views::Slice { window: Arc::clone(&window), through: 2 };
    (stepping.step)(&taken_opts, &slice2, &beside, &mut stepped, &gains, 2).unwrap();
    let expected = (stepping.project)(&taken_opts, &slice2, &beside, 2).unwrap();
    assert_eq!(*stepped, *expected);
}

#[test]
fn losses_count_only_the_chosen_regions_and_causes_and_the_views_list_them_to_choose() {
    use native_air::choices::{CAUSES_DATASET, CAUSE_CHOICES, REGIONS_DATASET, REGION_CHOICES};
    let campaign = synthetic_losses_campaign();
    let reg = Registration::Chain(&losses::DATASET);
    let filtered = |regions: &str, causes: &str| LOSSES.instance(LOSSES.params([("regions", regions), ("causes", causes)]).unwrap());
    let known = |raw: i128| Cell::Value(Value::known(Fixed::new(raw, 5).unwrap()));

    let region = states(&campaign, reg, &filtered("10", "")).remove(&0).unwrap();
    assert_eq!(cell(&region, "KRR#0", TAKEN_COL.key), &known(600_000), "own losses in the chosen region only");
    assert_eq!(cell(&region, "KRR#0", DEALT_COL.key), &known(150_000), "enemy losses in the chosen region only");
    assert_eq!(cell(&region, "MNN#1", TAKEN_COL.key), &known(100_000));

    let cause = states(&campaign, reg, &filtered("", "3")).remove(&0).unwrap();
    assert_eq!(cell(&cause, "KRR#0", TAKEN_COL.key), &known(400_000), "own losses to the chosen cause only");
    assert_eq!(cell(&cause, "MNN#1", TAKEN_COL.key), &known(0), "a country with no losses to the chosen causes lost none to them");
    assert!(cause.table.column("cause:1").is_none() && cause.table.column("cause:3").is_some(), "only the chosen causes are drawn");
    let stream = series(&campaign, reg, &filtered("", "3"));
    assert_eq!(stream.at(0, part_key(0, TAKEN_PART)), Held::Value(400_000), "the dated lines count the chosen causes too");

    let refused = states(&campaign, reg, &filtered("ten", "")).remove(&0).unwrap();
    assert!(refused.missing.as_deref().is_some_and(|why| why.contains("not a list of region ids")), "{:?}", refused.missing);

    let regions = states(&campaign, Registration::Chain(&REGIONS_DATASET), &REGIONS_DATASET.descriptor.instance(REGIONS_DATASET.descriptor.defaults()));
    let listed: Vec<(String, String)> = views::choices::listed(&REGION_CHOICES, &regions[&0]).into_iter().map(|row| (row.key, row.label)).collect();
    assert_eq!(listed, [("10".to_owned(), "Region 10".to_owned()), ("20".to_owned(), "Region 20".to_owned())], "every region the totals hold, named from the recording's facts");
    assert!(regions[&5].missing.is_some(), "the hour without air loss totals is refused");
    let causes = states(&campaign, Registration::Chain(&CAUSES_DATASET), &CAUSES_DATASET.descriptor.instance(CAUSES_DATASET.descriptor.defaults()));
    let keys: Vec<String> = views::choices::listed(&CAUSE_CHOICES, &causes[&2]).into_iter().map(|row| row.key).collect();
    assert_eq!(keys.len(), 4, "the four causes held at hour 2: {keys:?}");
    assert!(views::choices::listed(&CAUSE_CHOICES, &causes[&2]).iter().any(|row| row.key == "9" && row.label == "Cause 9 (Unproved)"));

    for view in [&losses_view::LINES, &losses_view::BUTTERFLY, &losses_view::BREAKDOWN] {
        assert_eq!(view.hosted(), Ok(()), "{}", view.id());
        let options = view.options([("regions".to_owned(), OptionValue::Rows(vec![Arc::from("20"), Arc::from("10")])), ("causes".to_owned(), OptionValue::Rows(vec![Arc::from("3")]))]).unwrap();
        let sources = view.sources(&options).unwrap();
        assert_eq!((sources[0].params.get("regions"), sources[0].params.get("causes")), (Some("10,20"), Some("3")), "{} reads the chosen regions and causes", view.id());
        let every = view.sources(&view.options([]).unwrap()).unwrap();
        assert_eq!((every[0].params.get("regions"), every[0].params.get("causes")), (Some(""), Some("")), "{} counts every region and cause by default", view.id());
    }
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
fn losses_breakdown_view_stacks_own_losses_by_cause_and_keeps_unproved_and_unattributed_honest() {
    let view = &losses_view::BREAKDOWN;
    assert_eq!((view.kind, view.view, view.title, view.label, view.group, view.family), ("air-kills-losses", "breakdown", "Air Kills & Losses", "Loss Causes", "Air", Family::Bars));
    assert_eq!(view.hosted(), Ok(()));
    let Program::Stamped(views::Stamped::Bars(project)) = view.program else { panic!("expected a stamped bars program") };

    let campaign = synthetic_losses_campaign();
    let by_hour = states(&campaign, Registration::Chain(&losses::DATASET), &LOSSES.instance(LOSSES.defaults()));

    let opts = view.options([]).unwrap();
    let h0 = &by_hour[&0];
    let m0 = project(&opts, h0, &dataset::rows::population(h0), &Beside::NONE, 0).unwrap();
    assert_eq!(m0.spec.0.form, Form::Stacked);
    assert_eq!(m0.spec.0.unit.as_deref(), Some("Aircraft"));
    assert_eq!(m0.spec.0.unranked, None);
    assert_eq!(bar_keys(&m0), vec!["KRR#0", "MNN#1"]);
    assert_eq!(bar_cell(&m0, "KRR#0", bars_col::WHOLE), &Cell::Value(Value::known(Fixed::new(700_000, 5).unwrap())));
    assert_eq!(bar_cell(&m0, "KRR#0", "part:cause:1"), &Cell::Value(Value::known(Fixed::new(300_000, 5).unwrap())));
    assert_eq!(bar_cell(&m0, "KRR#0", "part:cause:3"), &Cell::Value(Value::known(Fixed::new(400_000, 5).unwrap())));

    let h2 = &by_hour[&2];
    let m2 = project(&opts, h2, &dataset::rows::population(h2), &Beside::NONE, 2).unwrap();
    let col9 = m2.rows.column("part:cause:9").expect("unproved cause:9 column");
    assert_eq!(m2.rows.columns()[col9].label.as_ref(), "Cause 9 (Unproved)");
    assert_eq!(bar_cell(&m2, "MNN#1", "part:cause:9"), &Cell::Value(Value::known(Fixed::new(150_000, 5).unwrap())));

    let h3 = &by_hour[&3];
    let m3 = project(&opts, h3, &dataset::rows::population(h3), &Beside::NONE, 3).unwrap();
    assert_eq!(m3.spec.0.unranked.as_deref(), Some(UNATTRIBUTED));
    assert!(matches!(bar_cell(&m3, "KRR#0", bars_col::WHOLE), Cell::Value(Value::Partial { bound: Bound::AtLeast, .. })));

    let only_opts = view
        .options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from("MNN"), Arc::from("PQQ")]))])
        .unwrap();
    let m_only = project(&only_opts, h0, &dataset::rows::population(h0), &Beside::NONE, 0).unwrap();
    assert_eq!(bar_keys(&m_only), vec!["MNN#1", "PQQ#2"]);
    assert_eq!(bar_cell(&m_only, "PQQ#2", bars_col::WHOLE), &Cell::Value(Value::known(Fixed::new(0, 5).unwrap())), "a country that lost no aircraft draws a recorded zero");
    assert!(["MNN#1", "PQQ#2"].iter().all(|key| bar_cell(&m_only, key, bars_col::ACTION).text().is_none()), "a row opens no popup: its bar and hover already show the loss causes, so a click shows the country");
}

#[test]
fn losses_butterfly_ranks_by_measure_heads_its_sort_and_tones_its_ratio() {
    let butterfly = &losses_view::BUTTERFLY;
    assert_eq!(
        (butterfly.kind, butterfly.view, butterfly.title, butterfly.label, butterfly.group, butterfly.family),
        ("air-kills-losses", "butterfly", "Air Kills & Losses", "Butterfly", "Air", Family::Bars)
    );
    assert_eq!(butterfly.hosted(), Ok(()));
    assert!(native_air::VIEWS.iter().all(|v| (v.kind, v.view) != ("air-kills-losses", "paired")), "Air Kills & Losses keeps only the Butterfly of its two-sided views");
    let Program::Stamped(views::Stamped::Bars(butterfly_fn)) = butterfly.program else { panic!("expected a stamped bars program") };

    let campaign = synthetic_losses_campaign();
    let by_hour = states(&campaign, Registration::Chain(&losses::DATASET), &LOSSES.instance(LOSSES.defaults()));
    let h0 = &by_hour[&0];
    let pop0 = dataset::rows::population(h0);

    let taken_opts = butterfly.options([]).unwrap();
    let b0 = butterfly_fn(&taken_opts, h0, &pop0, &Beside::NONE, 0).unwrap();
    let spec = &b0.spec.0;
    assert_eq!(spec.form, Form::Paired);
    assert_eq!((spec.left_header.as_deref(), spec.right_header.as_deref(), spec.name_header.as_deref()), (Some("Losses"), Some("Kills"), Some("Country")));
    assert_eq!((spec.ratio, spec.order), (Some((RatioTone::HigherIsBetter, views::chart::RATIO_DECIMALS)), Some(Head::Left)), "enemy losses over own losses: more is better; rows come ranked by own losses");
    assert_eq!(widget_data::frame::said(&spec.foot), "Top 10 By Losses \u{b7} Aircraft", "the foot names the unit the figures count");
    assert_eq!(spec.unit.as_deref(), Some("Aircraft"));
    assert_eq!(spec.unranked, None);
    assert_eq!(bar_keys(&b0), vec!["KRR#0", "MNN#1"]);
    assert_eq!(bar_cell(&b0, "KRR#0", bars_col::LEFT), &Cell::Value(Value::known(Fixed::new(700_000, 5).unwrap())));
    assert_eq!(bar_cell(&b0, "KRR#0", bars_col::RIGHT), &Cell::Value(Value::known(Fixed::new(200_000, 5).unwrap())));

    let unratioed = butterfly_fn(&butterfly.options([("ratio".to_owned(), OptionValue::Toggle(false))]).unwrap(), h0, &pop0, &Beside::NONE, 0).unwrap();
    assert_eq!(unratioed.spec.0.ratio, None, "the Ratio switch turns the column off");

    let dealt_opts = butterfly
        .options([("measure".to_owned(), OptionValue::Choice(Arc::from("dealt")))])
        .unwrap();
    let b0_dealt = butterfly_fn(&dealt_opts, h0, &pop0, &Beside::NONE, 0).unwrap();
    assert_eq!(bar_keys(&b0_dealt), vec!["MNN#1", "KRR#0"]);
    assert_eq!((b0_dealt.spec.0.order, widget_data::frame::said(&b0_dealt.spec.0.foot).as_str()), (Some(Head::Right), "Top 10 By Kills \u{b7} Aircraft"));
    assert_eq!(bar_cell(&b0_dealt, "KRR#0", bars_col::LEFT), &Cell::Value(Value::known(Fixed::new(700_000, 5).unwrap())));
    assert_eq!(bar_cell(&b0_dealt, "KRR#0", bars_col::RIGHT), &Cell::Value(Value::known(Fixed::new(200_000, 5).unwrap())));

    let top_follow_opts = butterfly
        .options([("top".to_owned(), OptionValue::Count(Some(1))), ("follow".to_owned(), OptionValue::Country(Some(Arc::from("MNN"))))])
        .unwrap();
    let b0_tf = butterfly_fn(&top_follow_opts, h0, &pop0, &Beside::NONE, 0).unwrap();
    assert_eq!(bar_keys(&b0_tf), vec!["KRR#0", "MNN#1"]);
    assert_eq!(b0_tf.spec.0.followed, Some(RowKey::from("MNN#1")));
    assert_eq!(b0_tf.spec.0.top, Some(1), "the widget draws the Top, so an expanded plate can show more");
    assert_eq!(widget_data::frame::said(&b0_tf.spec.0.foot), "Top 1 By Losses \u{b7} Aircraft");

    let only_absent_opts = butterfly
        .options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from("PQQ")]))])
        .unwrap();
    let b0_absent = butterfly_fn(&only_absent_opts, h0, &pop0, &Beside::NONE, 0).unwrap();
    assert_eq!(bar_keys(&b0_absent), vec!["PQQ#2"]);
    assert_eq!(widget_data::frame::said(&b0_absent.spec.0.foot), "Chosen Countries By Losses \u{b7} Aircraft");
    assert_eq!(bar_cell(&b0_absent, "PQQ#2", bars_col::LEFT), &Cell::Value(Value::known(Fixed::new(0, 5).unwrap())), "a country with no air losses is a recorded zero, not absent");

    let h3 = &by_hour[&3];
    let pop3 = dataset::rows::population(h3);
    let b3 = butterfly_fn(&taken_opts, h3, &pop3, &Beside::NONE, 3).unwrap();
    assert_eq!(b3.spec.0.unranked.as_deref(), Some(UNATTRIBUTED));

    let h4 = &by_hour[&4];
    let pop4 = dataset::rows::population(h4);
    let b4 = butterfly_fn(&taken_opts, h4, &pop4, &Beside::NONE, 4).unwrap();
    assert!(b4.spec.0.unranked.as_deref().is_some_and(|why| why.contains("not recorded")));
    assert!(matches!(bar_cell(&b4, "KRR#0", bars_col::LEFT), Cell::Value(Value::NotRecorded(why)) if why.as_str() == OVERFLOW_WHY));
    assert_eq!(bar_cell(&b4, "KRR#0", bars_col::RIGHT), &Cell::Value(Value::known(Fixed::new(200_000, 5).unwrap())));

    let h5 = &by_hour[&5];
    let pop5 = dataset::rows::population(h5);
    assert!(butterfly_fn(&taken_opts, h5, &pop5, &Beside::NONE, 5).unwrap_err().to_string().contains("Air losses are"));
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Load {
    Whole,
    Missed,
    PartialFirstHour,
}

fn loaded_losses(load: Load) -> Campaign {
    let recorded = dataset::testing::recording_runs(&[(0, 5), (5, 5)], |synthetic, run, ordinal| {
        snapshot(synthetic, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }]);
        snapshot(synthetic, TableId::TagHolders, &[holder("KRR", 0, 0, KRR_ID)]);
        let lost = (i64::from(ordinal) + 1) * 100_000;
        snapshot(synthetic, TableId::AirLossTotals, &[loss_row(0, KRR_ID, 7, 1, 0, 0, lost, 0)]);
        if load == Load::PartialFirstHour && run == 1 && ordinal == 0 {
            synthetic.unavailable_unwritten(&[TableId::AirLossEvents], b"event ledger first/branch/recovery interval is partial").unwrap();
        } else {
            snapshot::<AirLossEventRow>(synthetic, TableId::AirLossEvents, &[]);
        }
    });
    let last = if load == Load::Missed { 3 } else { 4 };
    Campaign { facts: facts(), recording: recorded, stretches: vec![(0, 0, last), (1, 5, 9)], span: Span::new(0, 9).unwrap(), witnessed: BTreeMap::new() }
}

#[test]
fn air_losses_keep_the_gap_when_events_were_read_without_country_links() {
    let recorded = dataset::testing::recording_runs(&[(0, 5)], |s, _, hour| {
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }]);
        if hour == 1 || hour == 3 {
            s.unavailable_unwritten(&[TableId::CountryLinks], b"country links unavailable").unwrap();
        } else {
            snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR_ID)]);
            snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: KRR_ID, canonical_slot: 0 }]);
        }
        let losses = [AirLossEventRow { id: 1, game_hour: 3, country: KRR_ID, region: 7, native_cause: 1, amount_raw: 100_000, ..Default::default() }];
        snapshot(s, TableId::AirLossEvents, if hour == 3 { &losses } else { &[] });
        snapshot(s, TableId::AirLossTotals, &[loss_row(0, KRR_ID, 7, 1, 0, 0, 200_000, 0)]);
    });
    let campaign = Campaign { facts: facts(), recording: recorded, stretches: vec![(0, 0, 4)], span: Span::new(0, 4).unwrap(), witnessed: BTreeMap::new() };
    let reg = Registration::Chain(&losses::DATASET);
    let instance = LOSSES.instance(LOSSES.defaults());
    let by_hour = states(&campaign, reg, &instance);
    let stream = series(&campaign, reg, &instance);
    assert_eq!(stream.at(2, part_key(0, TAKEN_PART)), Held::Value(200_000), "an empty event list needs no country links");
    let why = format!("An hour on {} was only partly recorded, so anything in it may not be counted", format_day(3));
    let partial = Cell::Value(Value::partial(Fixed::new(200_000, 5).unwrap(), dataset::rows::reason(&why), Bound::AtLeast));
    assert_eq!(cell(&by_hour[&4], "KRR#0", TAKEN_COL.key), &partial);
    assert_eq!(cell(&by_hour[&4], "KRR#0", "cause:1"), &partial);
    assert_eq!(stream.at(4, part_key(0, TAKEN_PART)), Held::AtLeast(200_000, Arc::from(why)));
    let elsewhere = LOSSES.instance(LOSSES.params([("regions", "10"), ("causes", "")]).unwrap());
    assert_eq!(series(&campaign, reg, &elsewhere).at(4, part_key(0, TAKEN_PART)), Held::Value(0), "the uncredited loss was in a different region");
}

#[test]
fn air_losses_carry_across_a_load() {
    let instance = LOSSES.instance(LOSSES.defaults());
    let carried = states(&loaded_losses(Load::Whole), Registration::Chain(&losses::DATASET), &instance);
    let taken = |state: &State| cell(state, "KRR#0", TAKEN_COL.key).clone();
    assert_eq!([4, 9].map(|hour| taken(&carried[&hour])), [Cell::Value(Value::known(Fixed::new(500_000, 5).unwrap())), Cell::Value(Value::known(Fixed::new(1_000_000, 5).unwrap()))], "the recorder counts air losses again from zero after a load, and the branch's losses so far are carried on");
    assert_eq!(cell(&carried[&9], "KRR#0", &format!("{CAUSE_PREFIX}1")), &Cell::Value(Value::known(Fixed::new(1_000_000, 5).unwrap())), "and so is each cause");
    let lines = series(&loaded_losses(Load::Whole), Registration::Chain(&losses::DATASET), &instance);
    assert_eq!(lines.at(9, part_key(0, TAKEN_PART)), Held::Value(1_000_000), "the line goes on from the carried total");

    let missed = states(&loaded_losses(Load::Missed), Registration::Chain(&losses::DATASET), &instance);
    let unread = format!("An hour on {} was not recorded, so anything in it is not counted", format_day(4));
    assert_eq!(taken(&missed[&9]), Cell::Value(Value::partial(Fixed::new(900_000, 5).unwrap(), dataset::rows::reason(&unread), Bound::AtLeast)), "hours missed at the load make the carried losses a lower bound that names them");

    let partial = loaded_losses(Load::PartialFirstHour);
    let read = states(&partial, Registration::Chain(&losses::DATASET), &instance);
    assert_eq!(taken(&read[&4]), Cell::Value(Value::known(Fixed::new(500_000, 5).unwrap())), "before the load every event was read");
    let in_part = format!("An hour on {} was only partly recorded, so anything in it may not be counted", format_day(5));
    assert_eq!(taken(&read[&9]), Cell::Value(Value::partial(Fixed::new(1_000_000, 5).unwrap(), dataset::rows::reason(&in_part), Bound::AtLeast)), "a run that starts an hour after its parent's last read misses that hour's update, so the losses from it on are a lower bound naming it");
    assert_eq!(series(&partial, Registration::Chain(&losses::DATASET), &instance).at(9, part_key(0, TAKEN_PART)), Held::AtLeast(1_000_000, Arc::from(in_part.as_str())), "and so is the line");
}

#[test]
fn air_losses_carried_across_a_load_that_gave_the_country_a_new_object_stay_on_that_country() {
    const REMADE: u32 = 453;
    let recorded = dataset::testing::recording_runs(&[(0, 5), (5, 5)], |synthetic, run, ordinal| {
        let id = if run == 0 { KRR_ID } else { REMADE };
        snapshot(synthetic, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }]);
        snapshot(synthetic, TableId::TagHolders, &[holder("KRR", 0, 0, id)]);
        snapshot(synthetic, TableId::CountryLinks, &[CountryLinkRow { id: KRR_ID, canonical_slot: 0 }, CountryLinkRow { id: REMADE, canonical_slot: 0 }]);
        snapshot(synthetic, TableId::AirLossTotals, &[loss_row(0, id, 7, 1, 0, 0, (i64::from(ordinal) + 1) * 100_000, 0)]);
        snapshot::<AirLossEventRow>(synthetic, TableId::AirLossEvents, &[]);
    });
    let campaign = Campaign { facts: facts(), recording: recorded, stretches: vec![(0, 0, 4), (1, 5, 9)], span: Span::new(0, 9).unwrap(), witnessed: BTreeMap::new() };
    let last = &states(&campaign, Registration::Chain(&losses::DATASET), &LOSSES.instance(LOSSES.defaults()))[&9];
    assert_eq!((last.population.unplaced, last.population.refused.as_ref().map(widget_data::Reason::as_str)), (0, None), "the earlier object's link names the country's slot, so its losses are placed");
    assert_eq!(cell(last, "KRR#0", TAKEN_COL.key), &Cell::Value(Value::known(Fixed::new(1_000_000, 5).unwrap())), "the losses banked by the earlier object carry on under the country");
}

#[test]
fn air_losses_handed_over_at_a_load_go_on_from_the_bank() {
    let campaign = loaded_losses(Load::Whole);
    let instance = LOSSES.instance(LOSSES.defaults());
    let reg = &losses::DATASET;
    let mut fold = (reg.open)(&instance, &campaign.facts);
    let mut cursor = campaign.recording.cursor(0, reg.inputs);
    for hour in 0..=4 {
        fold.hour(&cursor.at(hour, hour == 0));
        fold.take(&mut Vec::new());
        if let Some(series) = fold.series() { series.take(&mut Vec::new()); }
    }
    let mut records = Vec::new();
    assert!(fold.export(&mut |k, b| records.push((k, b.to_vec()))));
    let mut next = (reg.open)(&instance, &campaign.facts);
    next.import(&records).expect("the new run's fold takes the hand-over");
    next.joined(dataset::fold::Seam { last: 4, first: 5, handed: 4 });
    let mut cursor = campaign.recording.cursor(1, reg.inputs);
    for hour in 5..=9 {
        next.hour(&cursor.at(hour, hour == 5));
        next.take(&mut Vec::new());
        if let Some(series) = next.series() { series.take(&mut Vec::new()); }
    }
    assert_eq!(cell(next.shown(), "KRR#0", TAKEN_COL.key), &Cell::Value(Value::known(Fixed::new(1_000_000, 5).unwrap())), "a fold opened for the new run, handed the old one's state and told of the join, goes on from its bank");
}

#[test]
fn air_losses_after_a_load_at_the_parents_last_hour_say_they_may_miss_what_was_done_while_the_game_was_paused() {
    let recorded = dataset::testing::recording_runs(&[(0, 5), (4, 6)], |synthetic, run, ordinal| {
        snapshot(synthetic, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }]);
        snapshot(synthetic, TableId::TagHolders, &[holder("KRR", 0, 0, KRR_ID)]);
        snapshot(synthetic, TableId::AirLossTotals, &[loss_row(0, KRR_ID, 7, 1, 0, 0, (i64::from(ordinal) + i64::from(run == 0)) * 100_000, 0)]);
        if run == 1 && ordinal == 0 {
            synthetic.unavailable_unwritten(&[TableId::AirLossEvents], b"event ledger first/branch/recovery interval is partial").unwrap();
        } else {
            snapshot::<AirLossEventRow>(synthetic, TableId::AirLossEvents, &[]);
        }
    });
    let campaign = Campaign { facts: facts(), recording: recorded, stretches: vec![(0, 0, 4), (1, 4, 9)], span: Span::new(0, 9).unwrap(), witnessed: BTreeMap::new() };
    let instance = LOSSES.instance(LOSSES.defaults());
    let reg = &losses::DATASET;
    let mut fold = (reg.open)(&instance, &campaign.facts);
    let mut cursor = campaign.recording.cursor(0, reg.inputs);
    for hour in 0..=3 {
        fold.hour(&cursor.at(hour, hour == 0));
        fold.take(&mut Vec::new());
        if let Some(series) = fold.series() { series.take(&mut Vec::new()); }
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
        if let Some(series) = next.series() { series.take(&mut Vec::new()); }
    }
    let paused = format!("Anything in the hour of the load on {}, or done while the game was paused there, was not recorded", format_day(4));
    assert_eq!(cell(next.shown(), "KRR#0", TAKEN_COL.key), &Cell::Value(Value::partial(Fixed::new(900_000, 5).unwrap(), dataset::rows::reason(&paused), Bound::AtLeast)), "handed the parent's state of the hour before, the run does not count what the parent counted in the hour of the load, and the bound names that hour and the pause there with the load's date");
}

#[test]
fn air_losses_handed_the_parents_reading_of_the_load_hour_count_it_and_miss_nothing() {
    let recorded = dataset::testing::recording_runs(&[(0, 5), (4, 6)], |synthetic, run, ordinal| {
        snapshot(synthetic, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }]);
        snapshot(synthetic, TableId::TagHolders, &[holder("KRR", 0, 0, KRR_ID)]);
        snapshot(synthetic, TableId::AirLossTotals, &[loss_row(0, KRR_ID, 7, 1, 0, 0, (i64::from(ordinal) + i64::from(run == 0)) * 100_000, 0)]);
        if run == 1 && ordinal == 0 {
            synthetic.unavailable_unwritten(&[TableId::AirLossEvents], b"event ledger first/branch/recovery interval is partial").unwrap();
        } else {
            snapshot::<AirLossEventRow>(synthetic, TableId::AirLossEvents, &[]);
        }
    });
    let campaign = Campaign { facts: facts(), recording: recorded, stretches: vec![(0, 0, 4), (1, 4, 9)], span: Span::new(0, 9).unwrap(), witnessed: BTreeMap::new() };
    let instance = LOSSES.instance(LOSSES.defaults());
    let reg = &losses::DATASET;
    let mut fold = (reg.open)(&instance, &campaign.facts);
    let mut cursor = campaign.recording.cursor(0, reg.inputs);
    for hour in 0..=4 {
        fold.hour(&cursor.at(hour, hour == 0));
        fold.take(&mut Vec::new());
        if let Some(series) = fold.series() { series.take(&mut Vec::new()); }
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
        if let Some(series) = next.series() { series.take(&mut Vec::new()); }
    }
    assert_eq!(cell(next.shown(), "KRR#0", TAKEN_COL.key), &Cell::Value(Value::known(Fixed::new(1_000_000, 5).unwrap())), "handed the parent's reading of the hour of the load, the run counts what the parent counted there, as an unbroken run would; the game runs no hour while paused at the load, so nothing is missed there");
}
