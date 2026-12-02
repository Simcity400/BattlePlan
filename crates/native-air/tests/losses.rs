use std::collections::BTreeMap;
use std::sync::Arc;

use bake::testing::{Dark, Held, assert_pin, check_dataset, series, states};
use dataset::chart_read::read;
use dataset::level::build;
use dataset::stream_out::SeriesOut;
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Facts, Identities, Identity, Registration, State};
use native_air::losses::{self, ABSENT, CAUSE_PREFIX, DEALT_COL, DEALT_PART, LOSSES, OVERFLOW_WHY, TAKEN_COL, TAKEN_PART, UNATTRIBUTED};
use native_air::losses_view;
use replay_data::rows::{AirLossTotalRow, Recorded, TableId, TagNameRow};
use timeline::Span;
use views::series::{HOLDERS, part_key};
use views::{Beside, OptionValue, Program, Side, Window};
use widget_bars::{Bind, project as project_bars};
use widget_core::model::{Cell, Paint, RowKey};
use widget_core::{Bound, Fixed, Text, TextValue, Value};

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
            if hour == 2 {
                rows.push(loss_row(1, MNN_ID, 10, 9, 0, 0, 150_000, 0));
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
    assert!(h0.table.position(&RowKey::from("PQQ#2")).is_none());
    assert_eq!(cell(h0, "KRR#0", TAKEN_COL.key), &Cell::Value(Value::known(Fixed::new(700_000, 5).unwrap())));
    assert_eq!(cell(h0, "KRR#0", DEALT_COL.key), &Cell::Value(Value::known(Fixed::new(200_000, 5).unwrap())));
    assert_eq!(cell(h0, "KRR#0", "cause:1"), &Cell::Value(Value::known(Fixed::new(300_000, 5).unwrap())));
    assert_eq!(cell(h0, "KRR#0", "cause:3"), &Cell::Value(Value::known(Fixed::new(400_000, 5).unwrap())));
    assert_eq!(cell(h0, "KRR#0", "cause:2"), &Cell::Value(Value::known(Fixed::new(0, 5).unwrap())));
    assert_eq!(stream.at(0, part_key(0, TAKEN_PART)), Held::Value(700_000));
    assert_eq!(stream.at(0, part_key(0, DEALT_PART)), Held::Value(200_000));
    assert_eq!(stream.at(0, part_key(1, TAKEN_PART)), Held::Value(100_000));
    assert_eq!(stream.at(0, part_key(1, DEALT_PART)), Held::Value(500_000));
    assert_eq!(stream.at(0, part_key(2, TAKEN_PART)), Held::Absent);

    assert!(project_bars(&Bind::paired(TAKEN_COL.key, DEALT_COL.key), &h0.table, 0).is_ok());
    assert!(project_bars(&Bind::stacked_pair(TAKEN_COL.key, DEALT_COL.key), &h0.table, 0).is_ok());
    assert!(project_bars(&Bind::stacked(TAKEN_COL.key, CAUSE_PREFIX), &h0.table, 0).is_ok());

    let h2 = &by_hour[&2];
    assert_eq!(cell(h2, "MNN#1", "cause:9"), &Cell::Value(Value::known(Fixed::new(150_000, 5).unwrap())));
    assert_eq!(cell(h2, "MNN#1", TAKEN_COL.key), &Cell::Value(Value::known(Fixed::new(250_000, 5).unwrap())));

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

    assert!(by_hour[&5].missing.as_deref().is_some_and(|why| why.contains("Air loss totals")));
    assert!(matches!(stream.dark(5), Some(Dark::Blind(_))));
    assert!(by_hour[&6].missing.as_deref().is_some_and(|why| why.contains("Who holds")));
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
fn losses_lines_view_switches_between_own_and_enemy_losses_and_steps() {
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
    assert_eq!(taken_model.spec.0.measure.as_ref(), "Own losses");
    let taken_keys: Vec<String> = taken_model.keys().map(|k| k.as_str().to_owned()).collect();
    assert_eq!(taken_keys, vec!["KRR".to_owned(), "MNN".to_owned()], "a line is a country through its slots");
    match taken_model.answer(&RowKey::from("KRR"), 1) {
        Some(widget_time_chart::Answer::At { value: value @ Value::Partial { bound: Bound::AtLeast, .. }, .. }) => {
            assert_eq!(value.measured(), Some(Fixed::new(800_000, 5).unwrap()));
            let spoken = widget_core::fact::printed(&value, &taken_model.spec.0.format).spoken;
            assert!(spoken.starts_with("at least 8") && spoken.ends_with(UNATTRIBUTED), "an hour with unattributed losses is spoken as at least, with the reason: {spoken}");
        }
        other => panic!("an hour with unattributed losses is drawn as at least, never as a break: {other:?}"),
    }

    let dealt_opts = losses_view::LINES
        .options([("measure".to_owned(), OptionValue::Choice(Arc::from("dealt")))])
        .unwrap();
    let dealt_model = (stepping.project)(&dealt_opts, &slice, &beside, 1).unwrap();
    assert_eq!(dealt_model.spec.0.measure.as_ref(), "Enemy losses");
    let dealt_keys: Vec<String> = dealt_model.keys().map(|k| k.as_str().to_owned()).collect();
    assert_eq!(dealt_keys, vec!["KRR".to_owned(), "MNN".to_owned()]);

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
fn losses_dataset_is_a_function_of_the_recording_and_pinned() {
    let campaign = synthetic_losses_campaign();
    let reg = Registration::Chain(&losses::DATASET);
    let instance = LOSSES.instance(LOSSES.defaults());
    check_dataset(&campaign, reg, &instance, &[3, 7]).unwrap();
    assert_pin(&campaign, reg, &instance, &[3, 7], 2, "PENDING");
}
