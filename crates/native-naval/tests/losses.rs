use std::collections::BTreeMap;
use std::sync::Arc;

use bake::testing::{Dark, Held, assert_pin, check_dataset, series, states};
use dataset::chart_read::read;
use dataset::level::build;
use dataset::stream_out::SeriesOut;
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Facts, Identities, Identity, Registration, State};
use game_model::naval_losses::{CONVOYS, SHIPS, retention_note, uncounted_note};
use native_naval::losses::{self, BOTH, CONVOYS_NOT_COUNTING, LOSSES, LOST, NOT_COUNTING, SUNK_BY, part};
use native_naval::losses_view;
use replay_data::rows::{NavalLossTotalRow, Recorded, TableId, TagNameRow};
use timeline::Span;
use views::series::{HOLDERS, part_key};
use views::{Beside, OptionValue, Program, Side, Window};
use widget_bars::{Bind, project as project_bars};
use widget_core::model::{Cell, Paint, RowKey};
use widget_core::{Bound, Fixed, Text, TextValue, Value};

const KRR: u32 = 100;
const MNN: u32 = 101;
const GAP: u32 = 8;

fn facts() -> Facts {
    let mut identities = Identities::default();
    identities.known(0, 1_000);
    for (index, (tag, name)) in [(0, ("KRR", "Korrland")), (1, ("MNN", "Mennish"))] {
        identities.push(tag, 0, Identity { name: TextValue::Known(Text::new(name).unwrap()), paint: Paint::Series(index), art: None });
    }
    Facts { identities: Arc::new(identities), ..Facts::default() }
}

fn run(kind: u8, known: bool, counted_from: i32, lost_from: Option<i32>) -> NavalLossTotalRow {
    NavalLossTotalRow {
        slot: NavalLossTotalRow::RUN,
        country: NavalLossTotalRow::RUN,
        attribution: LOST,
        kind,
        total: Recorded::NotRecorded,
        unknown: Recorded::NotRecorded,
        counted_from: Recorded::Value(counted_from),
        known: Recorded::Value(known),
        lost_from: Recorded::Value(lost_from),
    }
}

fn total(slot: u32, country: u32, attribution: u8, kind: u8, total: i64, unknown: u32) -> NavalLossTotalRow {
    NavalLossTotalRow {
        slot,
        country,
        attribution,
        kind,
        total: Recorded::Value(total),
        unknown: Recorded::Value(unknown),
        counted_from: Recorded::NotRecorded,
        known: Recorded::NotRecorded,
        lost_from: Recorded::NotRecorded,
    }
}

fn campaign() -> Campaign {
    let recorded = recording(10, |s, h| {
        if h == GAP {
            return;
        }
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }]);
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR), holder("MNN", 1, 1, MNN)]);
        if h == 6 {
            return;
        }
        let rows = vec![
            run(SHIPS, h >= 1, 0, (h >= 5).then_some(5)),
            run(CONVOYS, h >= 2, 2, None),
            total(0, KRR, LOST, SHIPS, 3, 0),
            total(0, KRR, SUNK_BY, CONVOYS, 5, 0),
            total(1, MNN, LOST, CONVOYS, if h >= 3 { 6 } else { 5 }, 0),
            total(1, MNN, SUNK_BY, SHIPS, 3, u32::from(h >= 4)),
            total(NavalLossTotalRow::NONE, 555, LOST, SHIPS, 1, 0),
        ];
        snapshot(s, TableId::NavalLossTotals, &rows);
    });
    let stretches = vec![(0, 0, 7), (0, 9, 9)];
    let tenures = Arc::new(dataset::tenures::Tenures::read(&recorded, &stretches));
    Campaign { facts: Facts { tenures, ..facts() }, recording: recorded, stretches, span: Span::new(0, 9).unwrap(), witnessed: BTreeMap::new() }
}

fn cell<'s>(state: &'s State, key: &str, column: &str) -> &'s Cell {
    let row = state.table.position(&RowKey::from(key)).unwrap_or_else(|| panic!("row {key} missing"));
    state.table.cell(row, state.table.column(column).unwrap())
}

fn count(n: i128) -> Cell {
    Cell::Value(Value::known(Fixed::integer(n)))
}

fn at_least(n: i128, why: &str) -> Cell {
    Cell::Value(Value::partial(Fixed::integer(n), dataset::rows::reason(why), Bound::AtLeast))
}

fn not_recorded(cell: &Cell) -> Option<&str> {
    match cell {
        Cell::Value(Value::NotRecorded(why)) => Some(why.as_str()),
        _ => None,
    }
}

fn key(slot: u64, attribution: u8, kind: u8) -> u64 {
    part_key(slot, part(attribution, kind))
}

#[test]
fn naval_losses_count_ships_and_convoys_lost_and_sunk_by_each_country_from_when_the_counting_began() {
    let campaign = campaign();
    let reg = Registration::Chain(&losses::DATASET);
    let instance = LOSSES.instance(LOSSES.defaults());
    let by_hour = states(&campaign, reg, &instance);
    let stream = series(&campaign, reg, &instance);

    assert_eq!(by_hour[&0].missing.as_deref(), Some(NOT_COUNTING), "neither kind is being counted yet");
    assert!(matches!(stream.dark(0), Some(Dark::Blind(_))));

    let h1 = &by_hour[&1];
    assert_eq!(h1.missing, None);
    assert_eq!(cell(h1, "KRR#0", "lost:ships"), &count(3));
    assert_eq!(not_recorded(cell(h1, "KRR#0", "lost:convoys")), Some(CONVOYS_NOT_COUNTING));
    assert_eq!(not_recorded(cell(h1, "KRR#0", "lost")), Some(CONVOYS_NOT_COUNTING), "the sum of both kinds is not known while one is not counted");
    assert_eq!(stream.at(1, key(0, LOST, SHIPS)), Held::Value(3));
    assert!(matches!(stream.at(1, key(0, LOST, BOTH)), Held::Missing(why) if why.as_ref() == CONVOYS_NOT_COUNTING));
    assert_eq!(h1.population.unplaced, 1, "losses of a country with no holder are not placed");

    let h2 = &by_hour[&2];
    assert_eq!(cell(h2, "KRR#0", "lost:convoys"), &Cell::Value(Value::Zero), "a counted kind with no row is zero");
    assert_eq!(cell(h2, "KRR#0", "lost"), &count(3));
    assert_eq!(cell(h2, "KRR#0", "sunk"), &count(5));
    assert_eq!(cell(h2, "KRR#0", "sunk:convoys"), &count(5));
    assert_eq!(cell(h2, "MNN#1", "lost"), &count(5));
    assert_eq!(stream.at(2, key(1, SUNK_BY, BOTH)), Held::Value(3));
    assert_eq!(stream.at(3, key(1, LOST, CONVOYS)), Held::Value(6));
    assert!(project_bars(&Bind::race("lost"), &h2.table, 2).is_ok());
    assert!(project_bars(&Bind::stacked("lost", "lost:"), &h2.table, 2).is_ok());

    let h4 = &by_hour[&4];
    let uncounted = uncounted_note(SHIPS, 1);
    assert_eq!(cell(h4, "MNN#1", "sunk:ships"), &at_least(3, &uncounted));
    assert!(matches!(stream.at(4, key(1, SUNK_BY, SHIPS)), Held::AtLeast(3, why) if *why == *uncounted), "a count missing some sinkings is at least that many in the series too");

    let h5 = &by_hour[&5];
    let retention = retention_note(SHIPS, 5_i64);
    assert_eq!(cell(h5, "KRR#0", "lost:ships"), &at_least(3, &retention));
    assert_eq!(cell(h5, "MNN#1", "sunk:ships"), &at_least(3, &format!("{retention} {uncounted}")));
    assert_eq!(cell(h5, "KRR#0", "sunk:convoys"), &count(5), "convoys keep their own retention");

    assert!(by_hour[&6].missing.as_deref().is_some_and(|why| why.starts_with("Naval losses are not known at this hour")));
    assert!(matches!(stream.dark(6), Some(Dark::Blind(_))));
    assert_eq!(cell(&by_hour[&7], "KRR#0", "lost:ships"), &at_least(3, &retention));
    assert!(by_hour[&(GAP as i32)].missing.is_some());
    assert!(matches!(stream.dark(GAP as i32), Some(Dark::Gap(_))));
    assert!(matches!(stream.at(9, key(0, LOST, SHIPS)), Held::AtLeast(3, why) if *why == *retention));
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
fn naval_losses_lines_draw_the_chosen_count_for_each_country() {
    let campaign = campaign();
    let holders = states(&campaign, Registration::Chain(&dataset::holders::DATASET), &dataset::holders::HOLDERS.instance(dataset::holders::HOLDERS.defaults()));
    let mut out = SeriesOut::new(losses::ABSENT);
    let mut records: Vec<(i32, Vec<u8>)> = Vec::new();
    for hour in 0..=1 {
        out.begin(hour);
        out.lit();
        for slot in [0_u64, 1] {
            for attribution in [LOST, SUNK_BY] {
                for kind in [SHIPS, CONVOYS, BOTH] {
                    out.set(key(slot, attribution, kind), dataset::stream::Reading::Value(i64::from(part(attribution, kind)) + 10 * slot as i64 + i64::from(hour)));
                }
            }
        }
        let mut bytes = Vec::new();
        if hour == 0 {
            out.take(&mut Vec::new());
            out.seed(&mut bytes);
        } else {
            out.take(&mut bytes);
        }
        records.push((hour, bytes));
    }
    let chunk = Span::new(0, 1).unwrap();
    let levels = build(chunk, &records).unwrap();
    let mut source = Hours { chunks: vec![chunk], hours: records, levels };
    let mut r = read(&mut source, None, 0, 1, 0).unwrap();
    let gains: Vec<(i32, views::Gain)> = std::mem::take(&mut r.gains).into_iter().map(|g| (hour_of(&g), views::Gain::Series(g))).collect();
    let window = Window::new(views::Base::Series(Box::new(r)), 0, 1, gains);
    let slice = views::Slice { window: Arc::clone(&window), through: 1 };
    let reads = [HOLDERS];
    let sides = [Side::Read(Arc::new(holders[&2].clone()))];
    let beside = Beside::new(&reads, &sides);

    let view = &losses_view::LINES;
    assert_eq!((view.kind, view.view, view.title, view.label, view.group), ("naval-losses", "lines", "Naval losses", "Lines", "Navy"));
    let Program::TimeChart(stepping) = view.program else { panic!("expected a time chart") };
    let both_lost = (stepping.project)(&view.options([]).unwrap(), &slice, &beside, 1).unwrap();
    assert_eq!(both_lost.spec.0.measure.as_ref(), "Ships and convoys lost");
    let keys: Vec<String> = both_lost.keys().map(|k| k.as_str().to_owned()).collect();
    assert_eq!(keys, ["KRR".to_owned(), "MNN".to_owned()], "a line is a country through its slots");

    let chosen = view
        .options([("kind".to_owned(), OptionValue::Choice(Arc::from("convoys"))), ("attribution".to_owned(), OptionValue::Choice(Arc::from("sunkBy")))])
        .unwrap();
    let convoys_sunk = (stepping.project)(&chosen, &slice, &beside, 1).unwrap();
    assert_eq!(convoys_sunk.spec.0.measure.as_ref(), "Convoys sunk by");
    let keys: Vec<String> = convoys_sunk.keys().map(|k| k.as_str().to_owned()).collect();
    assert_eq!(keys, ["KRR".to_owned(), "MNN".to_owned()]);
}

#[test]
fn naval_losses_are_a_function_of_the_recording_and_pinned() {
    let campaign = campaign();
    let reg = Registration::Chain(&losses::DATASET);
    let instance = LOSSES.instance(LOSSES.defaults());
    check_dataset(&campaign, reg, &instance, &[3, 9]).unwrap();
    assert_pin(&campaign, reg, &instance, &[3, 9], 1, "13093 bytes 0a7b44a008574cb3131864b1edd219a33fbefe3995a6467fd0895c50aff938f5");
}
