use std::collections::BTreeMap;
use std::sync::Arc;

use dataset_fixtures::{Dark, Held, series, states};
use dataset::chart_read::read;
use dataset::definitions::{Decision, DefinitionSource, Definitions, Focus, Goal, Hasher, Idea, LeaderTrait, Operation, SubUnit, TokenOf};
use dataset::level::build;
use dataset::stream_out::SeriesOut;
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Facts, Identities, Identity, Names, Registration, State};
use game_model::naval_losses::{CONVOYS, SHIPS, retention_note, uncounted_note};
use native_naval::losses::{self, BOTH, CONVOYS_NOT_COUNTING, LOSSES, LOST, MONTH_OPENING_MISSING, NOT_COUNTING, PERIOD_PARAM, SUNK_BY, part};
use native_naval::losses_view;
use native_naval::sunk_classes::{self, ATTRIBUTION_PARAM, CONVOY_PART, NOT_RECONCILED, SUNK_CLASSES, UNAVAILABLE};
use replay_data::rows::{CountryLinkRow, LexicalTokenRow, NavalLossTotalRow, Recorded, SunkShipEntry, SunkShipsRow, TableId, TagNameRow};
use timeline::Span;
use views::series::{HOLDERS, part_key};
use views::{Beside, OptionValue, Program, Side, Window};
use widget_models::bars::{Bind, Population as BarsPopulation, project as project_bars, project_population};
use widget_data::model::{Cell, Paint, RowKey};
use widget_data::{Bound, Fixed, Text, TextValue, Value};

const KRR: u32 = 100;
const MNN: u32 = 101;
const ZRR: u32 = 102;
const GAP: u32 = 8;

fn facts() -> Facts {
    let mut identities = Identities::default();
    identities.known(0, 1_000);
    for (index, (tag, name)) in [(0, ("KRR", "Korrland")), (1, ("MNN", "Mennish")), (2, ("ZRR", "Zerran"))] {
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
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }, TagNameRow { number: 2, tag: b"ZRR".to_vec() }]);
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR), holder("MNN", 1, 1, MNN), holder("ZRR", 2, 2, ZRR)]);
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
    assert_eq!(cell(h1, "ZRR#2", "lost:ships"), &Cell::Value(Value::Zero), "a held country NavalLossTotals has no row for lost nothing while the kind is counted");
    assert_eq!(not_recorded(cell(h1, "ZRR#2", "lost:convoys")), Some(CONVOYS_NOT_COUNTING), "and is not recorded while it is not");
    assert_eq!(stream.at(1, key(2, LOST, SHIPS)), Held::Value(0));
    let classes = states(&campaign, Registration::Chain(&sunk_classes::DATASET), &SUNK_CLASSES.instance(SUNK_CLASSES.defaults()));
    let quiet = classes[&1].table.position(&RowKey::from("ZRR#2")).map(|row| classes[&1].table.cell(row, classes[&1].table.column(sunk_classes::SHIPS_COL.key).unwrap()).clone());
    assert_eq!(quiet, Some(Cell::Value(Value::Zero)), "the sunk-class mix gives a held country that lost nothing a zero row too, never no row");
    assert!(matches!(stream.at(1, key(0, LOST, BOTH)), Held::Missing(why) if why.as_ref() == CONVOYS_NOT_COUNTING));
    assert_eq!(h1.population.unplaced, 1, "losses of a country with no holder are not placed");

    let h2 = &by_hour[&2];
    assert_eq!(cell(h2, "KRR#0", "lost:convoys"), &Cell::Value(Value::Zero), "a counted kind with no row is zero");
    assert_eq!(cell(h2, "KRR#0", "lost"), &count(3));
    assert_eq!(cell(h2, "KRR#0", "sunk"), &count(5));
    assert_eq!(cell(h2, "KRR#0", "sunk:convoys"), &count(5));
    assert_eq!(cell(h2, "MNN#1", "lost"), &count(5));
    for column in ["lost", "sunk", "lost:ships", "lost:convoys", "sunk:ships", "sunk:convoys"] {
        assert_eq!(cell(h2, "ZRR#2", column), &Cell::Value(Value::Zero), "{column}: a country with no losses while both kinds are counted is a recorded zero, not absent");
    }
    assert_eq!(stream.at(2, key(2, LOST, BOTH)), Held::Value(0));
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

    assert_eq!(by_hour[&6].missing.as_deref(), Some("Naval losses are not recorded at this hour"), "an hour the loss totals were not read is refused by name");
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
    assert_eq!((view.kind, view.view, view.title, view.label, view.group), ("naval-losses", "lines", "Naval Losses", "Lines", "Navy"));
    let Program::TimeChart(stepping) = view.program else { panic!("expected a time chart") };
    let both_lost = (stepping.project)(&view.options([]).unwrap(), &slice, &beside, 1).unwrap();
    assert_eq!(both_lost.spec.0.measure.as_ref(), "Ships And Convoys Lost");
    let keys: Vec<String> = both_lost.keys().map(|k| k.as_str().to_owned()).collect();
    assert_eq!(keys, ["KRR".to_owned(), "MNN".to_owned()], "a line is a country through its slots");

    let chosen = view
        .options([("kind".to_owned(), OptionValue::Choice(Arc::from("convoys"))), ("attribution".to_owned(), OptionValue::Choice(Arc::from("sunkBy")))])
        .unwrap();
    let convoys_sunk = (stepping.project)(&chosen, &slice, &beside, 1).unwrap();
    assert_eq!(convoys_sunk.spec.0.measure.as_ref(), "Convoys Sunk By");
    let keys: Vec<String> = convoys_sunk.keys().map(|k| k.as_str().to_owned()).collect();
    assert_eq!(keys, ["KRR".to_owned(), "MNN".to_owned()]);
}

#[test]
fn naval_losses_are_a_function_of_the_recording_and_pinned() {
    let campaign = campaign();
    let reg = Registration::Chain(&losses::DATASET);
    let instance = LOSSES.instance(LOSSES.defaults());

    dataset_fixtures::shapes::property(&campaign, reg, &instance, 16).unwrap();
}

const FEB: i32 = 744;

struct SubUnitDefs;

impl DefinitionSource for SubUnitDefs {
    fn idea(&self, _: &str) -> Result<Option<Idea>, String> { Ok(None) }
    fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
    fn decision(&self, _: &str) -> Result<Option<Decision>, String> { Ok(None) }
    fn focus(&self, _: &str) -> Result<Option<Focus>, String> { Ok(None) }
    fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
    fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> { Ok(None) }
    fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> { Ok(None) }
    fn operation(&self, _: &str) -> Result<Option<Operation>, String> { Ok(None) }

    fn sub_unit(&self, token: &str) -> Result<Option<SubUnit>, String> {
        let found = match token.to_ascii_lowercase().as_str() {
            "zz_skiff" => Some((0, 0)),
            "zz_corvette" => Some((2, 1)),
            "zz_ironclad" => Some((1, 2)),
            _ => None,
        };
        Ok(found.map(|(order, naval_order)| SubUnit {
            group: None,
            order,
            naval: Ok(true),
            naval_order: Some(naval_order),
            requirements: Vec::new(),
            role: Err("Not a test fact".to_owned()),
        }))
    }

    fn digest(&self, hash: &mut Hasher) {
        hash.update(b"naval-losses-test-sub-units/v1");
    }
}

fn class_facts() -> Facts {
    let mut names = Names::default();
    names.insert("zz_skiff", "Korr Skiff");
    names.insert("zz_corvette", "Fast Corvette");
    names.insert("zz_ironclad", "Ironclad Hull");
    names.insert("zz_barge", "River Barge");
    Facts {
        names: Arc::new(names),
        definitions: Arc::new(Definitions::with_source(Arc::new(SubUnitDefs))),
        ..facts()
    }
}

fn sunk_entry(name: &[u8], victim: u32, attacker: u32, sink_hour: i32, class_token: u32, cause_record: u8) -> SunkShipEntry {
    SunkShipEntry {
        ship_name: name.to_vec(),
        victim_country: victim,
        attacker_country: attacker,
        sink_hour,
        class_token,
        cause_record,
        ..Default::default()
    }
}

fn month_campaign() -> Campaign {
    let first = FEB - 4;
    let last = FEB + 6;
    let recorded = recording(2, |s, ordinal| {
        let h = ordinal as i32;
        if !(first..=last).contains(&h) {
            return;
        }
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }]);
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR), holder("MNN", 1, 1, MNN)]);
        snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: KRR, canonical_slot: 0 }, CountryLinkRow { id: MNN, canonical_slot: 1 }]);
        let tokens = [
            LexicalTokenRow { token: 10, literal: b"ZZ_SKIFF".to_vec() },
            LexicalTokenRow { token: 11, literal: b"zz_skiff".to_vec() },
            LexicalTokenRow { token: 12, literal: b"zz_ironclad".to_vec() },
            LexicalTokenRow { token: 13, literal: b"zz_corvette".to_vec() },
            LexicalTokenRow { token: 14, literal: b"zz_barge".to_vec() },
        ];
        if h != FEB + 4 {
            snapshot(s, TableId::LexicalTokens, &tokens);
        }

        if h == FEB + 2 {
            return;
        }

        let ships_lost_krr = if h < FEB - 2 {
            0
        } else if h < FEB - 1 {
            2
        } else if h < FEB + 1 {
            3
        } else {
            5
        };
        let ships_unknown_krr = if h < FEB - 2 {
            0
        } else if h < FEB + 1 {
            1
        } else {
            2
        };
        let convoys_lost_krr = if h < FEB - 2 {
            0
        } else if h < FEB + 1 {
            3
        } else {
            7
        };
        let ships_sunk_mnn = if h < FEB - 2 {
            0
        } else if h < FEB - 1 {
            1
        } else if h < FEB + 1 {
            2
        } else {
            4
        };
        let totals = vec![
            run(SHIPS, h >= FEB - 3, FEB - 3, (h >= FEB - 2).then_some(FEB - 2)),
            run(CONVOYS, h >= FEB - 3, FEB - 3, None),
            total(0, KRR, LOST, SHIPS, ships_lost_krr, ships_unknown_krr),
            total(0, KRR, LOST, CONVOYS, convoys_lost_krr, 0),
            total(1, MNN, SUNK_BY, SHIPS, ships_sunk_mnn, 0),
            total(1, MNN, SUNK_BY, CONVOYS, convoys_lost_krr, 0),
        ];
        snapshot(s, TableId::NavalLossTotals, &totals);

        let mut entries = vec![sunk_entry(b"PreBase", KRR, MNN, FEB - 10, 10, 0)];
        if h >= FEB - 2 {
            entries.push(sunk_entry(b"S1", KRR, MNN, FEB - 2, 10, 0));
            entries.push(sunk_entry(b"S2", KRR, MNN, FEB - 2, 12, 1));
        }
        if h >= FEB - 1 {
            entries.push(sunk_entry(b"S3", KRR, MNN, FEB - 1, 11, 0));
        }
        if h >= FEB + 1 {
            entries.push(sunk_entry(b"S4", KRR, MNN, FEB + 1, 13, 0));
            entries.push(sunk_entry(b"S5", KRR, MNN, FEB + 1, 99, 0));
        }
        if h != FEB + 5 {
            snapshot(s, TableId::SunkShips, &[SunkShipsRow { entries }]);
        }
    });
    let stretches = vec![(0, first, last)];
    let tenures = Arc::new(dataset::tenures::Tenures::read(&recorded, &stretches));
    Campaign { facts: Facts { tenures, ..class_facts() }, recording: recorded, stretches, span: Span::new(first, last).unwrap(), witnessed: BTreeMap::new() }
}

fn bar_pop(state: &State) -> BarsPopulation {
    BarsPopulation {
        refused: state.population.refused.clone(),
        unplaced: state.population.unplaced,
        breakdown: state.population.breakdown.clone(),
    }
}

#[test]
fn naval_losses_month_mode_resets_at_calendar_month_and_clears_prior_retention_until_unread_hour() {
    let campaign = month_campaign();
    let reg = Registration::Chain(&losses::DATASET);
    let month_instance = LOSSES.instance(LOSSES.params([(PERIOD_PARAM.name, "month")]).unwrap());
    let by_hour = states(&campaign, reg, &month_instance);
    let stream = series(&campaign, reg, &month_instance);

    assert_eq!(by_hour[&(FEB - 4)].missing.as_deref(), Some(NOT_COUNTING));
    assert_eq!(cell(&by_hour[&(FEB - 3)], "KRR#0", "lost:ships"), &Cell::Value(Value::Zero));
    assert_eq!(cell(&by_hour[&(FEB - 3)], "KRR#0", "lost:convoys"), &Cell::Value(Value::Zero));

    let jan_31 = &by_hour[&(FEB - 1)];
    let jan_note = format!("{} {}", retention_note(SHIPS, i64::from(FEB - 2)), uncounted_note(SHIPS, 1));
    assert_eq!(cell(jan_31, "KRR#0", "lost:ships"), &at_least(3, &jan_note));
    assert_eq!(cell(jan_31, "KRR#0", "lost:convoys"), &count(3));
    assert_eq!(cell(jan_31, "KRR#0", "lost"), &at_least(6, &jan_note));

    let feb_0 = &by_hour[&FEB];
    assert_eq!(cell(feb_0, "KRR#0", "lost:ships"), &Cell::Value(Value::Zero), "month resets cleanly at Feb 1 and clears Jan retention and refusals");
    assert_eq!(cell(feb_0, "KRR#0", "lost:convoys"), &Cell::Value(Value::Zero));
    assert_eq!(cell(feb_0, "KRR#0", "lost"), &Cell::Value(Value::Zero));
    assert_eq!(stream.at(FEB, key(0, LOST, SHIPS)), Held::Value(0));

    let feb_1 = &by_hour[&(FEB + 1)];
    let feb_uncounted = uncounted_note(SHIPS, 1);
    assert_eq!(cell(feb_1, "KRR#0", "lost:ships"), &at_least(2, &feb_uncounted), "only Feb's new refusal applies while reads are continuous");
    assert_eq!(cell(feb_1, "KRR#0", "lost:convoys"), &count(4));
    assert_eq!(cell(feb_1, "KRR#0", "lost"), &at_least(6, &feb_uncounted));
    assert!(matches!(stream.at(FEB + 1, key(0, LOST, SHIPS)), Held::AtLeast(2, why) if *why == *feb_uncounted));

    assert!(by_hour[&(FEB + 2)].missing.is_some());
    assert!(matches!(stream.dark(FEB + 2), Some(Dark::Blind(_))));

    let feb_3 = &by_hour[&(FEB + 3)];
    let resumed_note = format!("{} {}", retention_note(SHIPS, i64::from(FEB - 2)), feb_uncounted);
    assert_eq!(cell(feb_3, "KRR#0", "lost:ships"), &at_least(2, &resumed_note), "an unread hour in Feb restores the retention warning");
    assert!(matches!(stream.at(FEB + 3, key(0, LOST, SHIPS)), Held::AtLeast(2, why) if *why == *resumed_note));

    dataset_fixtures::shapes::property(&campaign, reg, &month_instance, 16).unwrap();
}

#[test]
fn naval_losses_month_mode_withholds_when_month_opening_precedes_stretch() {
    let first = FEB + 2;
    let last = FEB + 4;
    let recorded = recording(2, |s, ordinal| {
        let h = ordinal as i32;
        if !(first..=last).contains(&h) {
            return;
        }
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }]);
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR)]);
        snapshot(
            s,
            TableId::NavalLossTotals,
            &[run(SHIPS, true, FEB - 10, None), run(CONVOYS, true, FEB - 10, None), total(0, KRR, LOST, SHIPS, 4, 0)],
        );
    });
    let stretches = vec![(0, first, last)];
    let tenures = Arc::new(dataset::tenures::Tenures::read(&recorded, &stretches));
    let camp = Campaign { facts: Facts { tenures, ..facts() }, recording: recorded, stretches, span: Span::new(first, last).unwrap(), witnessed: BTreeMap::new() };
    let reg = Registration::Chain(&losses::DATASET);
    let month_instance = LOSSES.instance(LOSSES.params([(PERIOD_PARAM.name, "month")]).unwrap());
    let by_hour = states(&camp, reg, &month_instance);
    assert_eq!(not_recorded(cell(&by_hour[&first], "KRR#0", "lost:ships")), Some(MONTH_OPENING_MISSING));
    assert_eq!(not_recorded(cell(&by_hour[&first], "KRR#0", "lost")), Some(MONTH_OPENING_MISSING));
}

#[test]
fn naval_losses_race_and_lines_wire_period_kind_attribution_and_split() {
    let campaign = month_campaign();
    let reg = Registration::Chain(&losses::DATASET);

    let race = &losses_view::RACE;
    race.hosted().unwrap();
    assert_eq!((race.kind, race.view, race.title, race.label, race.group), ("naval-losses", "race", "Naval Losses", "Race", "Navy"));
    let lines = &losses_view::LINES;
    lines.hosted().unwrap();

    let month_opts = race
        .options([
            ("period".to_owned(), OptionValue::Choice(Arc::from("month"))),
            ("kind".to_owned(), OptionValue::Choice(Arc::from("both"))),
            ("attribution".to_owned(), OptionValue::Choice(Arc::from("lost"))),
            ("split".to_owned(), OptionValue::Toggle(true)),
        ])
        .unwrap();
    let race_sources = race.sources(&month_opts).unwrap();
    assert_eq!(race_sources[0].params.get("period"), Some("month"));
    let lines_month = lines.options([("period".to_owned(), OptionValue::Choice(Arc::from("month")))]).unwrap();
    assert_eq!(lines.sources(&lines_month).unwrap()[0].params.get("period"), Some("month"));

    let by_hour = states(&campaign, reg, &race_sources[0]);
    let Program::Bars(bind_fn) = race.program else { panic!("expected bars program") };
    let split_model = project_population(&bind_fn(&month_opts), &by_hour[&(FEB + 1)].table, &bar_pop(&by_hour[&(FEB + 1)]), FEB + 1).unwrap();
    let value_col = split_model.rows.column(widget_models::bars::col::VALUE).unwrap();
    assert_eq!(split_model.rows.columns()[value_col].label.as_ref(), "Ships And Convoys Lost");
    assert_eq!(split_model.spec.0.unit.as_deref(), Some("Ships And Convoys"));
    assert_eq!(split_model.spec.0.info, None, "the race carries no footnote under its bars");
    let split_labels: Vec<&str> = split_model
        .rows
        .columns()
        .iter()
        .filter(|c| c.key.starts_with(widget_models::bars::col::PART))
        .map(|c| c.label.as_ref())
        .collect();
    assert_eq!(split_labels, vec!["Ships", "Convoys"]);

    let ships_sunk_opts = race
        .options([
            ("period".to_owned(), OptionValue::Choice(Arc::from("month"))),
            ("kind".to_owned(), OptionValue::Choice(Arc::from("ships"))),
            ("attribution".to_owned(), OptionValue::Choice(Arc::from("sunkBy"))),
        ])
        .unwrap();
    let sunk_model = project_population(&bind_fn(&ships_sunk_opts), &by_hour[&(FEB + 1)].table, &bar_pop(&by_hour[&(FEB + 1)]), FEB + 1).unwrap();
    let sunk_col = sunk_model.rows.column(widget_models::bars::col::VALUE).unwrap();
    assert_eq!(sunk_model.rows.columns()[sunk_col].label.as_ref(), "Ships Sunk By");
    assert_eq!(sunk_model.spec.0.unit.as_deref(), Some("Ships"));
}

#[test]
fn naval_sunk_classes_canonicalises_orders_reconciles_and_projects_mix_in_running_and_month_modes() {
    let campaign = month_campaign();
    let reg = Registration::Chain(&sunk_classes::DATASET);

    let running_lost = SUNK_CLASSES.instance(SUNK_CLASSES.defaults());
    let by_running = states(&campaign, reg, &running_lost);

    let h_feb1 = &by_running[&(FEB + 1)];
    let part_cols: Vec<(&str, &str)> = h_feb1
        .table
        .columns()
        .iter()
        .filter(|c| c.key.starts_with(dataset::catalogue::PART))
        .map(|c| (c.key.as_ref(), c.label.as_ref()))
        .collect();
    assert_eq!(
        part_cols,
        vec![
            ("part:ship:zz_skiff", "Korr Skiff"),
            ("part:ship:zz_corvette", "Fast Corvette"),
            ("part:ship:zz_ironclad", "Ironclad Hull"),
            ("part:ship::token/99", UNAVAILABLE),
            (CONVOY_PART, "Convoys"),
        ],
        "case-variant tokens canonicalise into one class, authored naval sub-units follow naval_order, unresolved tokens stay separate, and convoys follow"
    );
    let ship_note = format!("{} {}", retention_note(SHIPS, i64::from(FEB - 2)), uncounted_note(SHIPS, 2));
    assert_eq!(cell(h_feb1, "KRR#0", "ships"), &at_least(5, &ship_note));
    assert_eq!(cell(h_feb1, "KRR#0", "convoys"), &count(7));
    assert_eq!(cell(h_feb1, "KRR#0", "both"), &at_least(12, &ship_note));
    assert_eq!(cell(h_feb1, "KRR#0", "composition"), &Cell::Empty);
    assert_eq!(cell(h_feb1, "KRR#0", "part:ship:zz_skiff"), &at_least(2, &ship_note));
    assert_eq!(cell(h_feb1, "KRR#0", "part:ship:zz_corvette"), &at_least(1, &ship_note));
    assert_eq!(cell(h_feb1, "KRR#0", "part:ship:zz_ironclad"), &at_least(1, &ship_note));
    assert_eq!(cell(h_feb1, "KRR#0", "part:ship::token/99"), &at_least(1, &ship_note));
    assert_eq!(cell(h_feb1, "KRR#0", CONVOY_PART), &count(7));

    let h_no_tokens = &by_running[&(FEB + 4)];
    assert!(h_no_tokens.population.breakdown.is_some(), "missing LexicalTokens refuses breakdown while keeping totals");
    assert_eq!(cell(h_no_tokens, "KRR#0", "ships"), &at_least(5, &ship_note));
    assert!(matches!(cell(h_no_tokens, "KRR#0", "composition"), Cell::Text(TextValue::NotRecorded(_))));

    let h_no_sunk = &by_running[&(FEB + 5)];
    assert!(h_no_sunk.population.breakdown.is_some(), "missing SunkShips refuses breakdown while keeping totals");
    assert_eq!(cell(h_no_sunk, "KRR#0", "ships"), &at_least(5, &ship_note));

    let month_lost = SUNK_CLASSES.instance(SUNK_CLASSES.params([(PERIOD_PARAM.name, "month")]).unwrap());
    let by_month = states(&campaign, reg, &month_lost);
    let m_feb1 = &by_month[&(FEB + 1)];
    let month_part_cols: Vec<&str> = m_feb1
        .table
        .columns()
        .iter()
        .filter(|c| c.key.starts_with(dataset::catalogue::PART))
        .map(|c| c.key.as_ref())
        .collect();
    assert_eq!(month_part_cols, vec!["part:ship:zz_corvette", "part:ship::token/99", CONVOY_PART], "month mode shows only classes sunk in Feb plus convoys");
    let feb_note = uncounted_note(SHIPS, 1);
    assert_eq!(cell(m_feb1, "KRR#0", "ships"), &at_least(2, &feb_note));
    assert_eq!(cell(m_feb1, "KRR#0", "part:ship:zz_corvette"), &at_least(1, &feb_note));
    assert_eq!(cell(m_feb1, "KRR#0", "part:ship::token/99"), &at_least(1, &feb_note));
    assert_eq!(cell(m_feb1, "KRR#0", CONVOY_PART), &count(4));

    let running_sunk = SUNK_CLASSES.instance(SUNK_CLASSES.params([(ATTRIBUTION_PARAM.name, "sunkBy")]).unwrap());
    let by_sunk = states(&campaign, reg, &running_sunk);
    let s_feb1 = &by_sunk[&(FEB + 1)];
    assert_eq!(cell(s_feb1, "MNN#1", "composition"), &Cell::Empty, "cause_record=1 ship excluded from sunkBy reconciles cleanly");
    assert_eq!(cell(s_feb1, "MNN#1", "part:ship:zz_skiff"), &at_least(2, &retention_note(SHIPS, i64::from(FEB - 2))));
    assert_eq!(cell(s_feb1, "MNN#1", "part:ship:zz_corvette"), &at_least(1, &retention_note(SHIPS, i64::from(FEB - 2))));
    assert_eq!(cell(s_feb1, "MNN#1", "part:ship::token/99"), &at_least(1, &retention_note(SHIPS, i64::from(FEB - 2))));

    let mix = &losses_view::MIX;
    mix.hosted().unwrap();
    assert_eq!((mix.kind, mix.view, mix.title, mix.label, mix.group), ("naval-losses", "mix", "Naval Losses", "Mix", "Navy"));
    let Program::Bars(bind_fn) = mix.program else { panic!("expected bars program for mix") };

    let mix_both = mix.options([]).unwrap();
    let mix_sources = mix.sources(&mix_both).unwrap();
    assert_eq!((mix_sources[0].params.get("attribution"), mix_sources[0].params.get("period")), (Some("lost"), Some("running")));
    let both_model = project_population(&bind_fn(&mix_both), &h_feb1.table, &bar_pop(h_feb1), FEB + 1).unwrap();
    let both_whole = both_model.rows.column(widget_models::bars::col::WHOLE).unwrap();
    assert_eq!(both_model.rows.columns()[both_whole].label.as_ref(), "Ships And Convoys Lost");
    assert_eq!(both_model.spec.0.info, None, "nor does the mix");
    let both_parts: Vec<&str> = both_model
        .rows
        .columns()
        .iter()
        .filter(|c| c.key.starts_with(widget_models::bars::col::PART))
        .map(|c| c.label.as_ref())
        .collect();
    assert_eq!(both_parts.len(), 5);

    let mix_ships = mix.options([("kind".to_owned(), OptionValue::Choice(Arc::from("ships")))]).unwrap();
    let ships_model = project_population(&bind_fn(&mix_ships), &h_feb1.table, &bar_pop(h_feb1), FEB + 1).unwrap();
    let ships_whole = ships_model.rows.column(widget_models::bars::col::WHOLE).unwrap();
    assert_eq!(ships_model.rows.columns()[ships_whole].label.as_ref(), "Ships Lost");
    let ships_parts: Vec<&str> = ships_model
        .rows
        .columns()
        .iter()
        .filter(|c| c.key.starts_with(widget_models::bars::col::PART))
        .map(|c| c.label.as_ref())
        .collect();
    assert_eq!(ships_parts.len(), 4);
    assert!(!ships_parts.contains(&"Convoys"));

    let mix_convoys = mix.options([("kind".to_owned(), OptionValue::Choice(Arc::from("convoys")))]).unwrap();
    let convoys_model = project_population(&bind_fn(&mix_convoys), &h_feb1.table, &bar_pop(h_feb1), FEB + 1).unwrap();
    let convoys_whole = convoys_model.rows.column(widget_models::bars::col::WHOLE).unwrap();
    assert_eq!(convoys_model.rows.columns()[convoys_whole].label.as_ref(), "Convoys Lost");
    let convoys_parts: Vec<&str> = convoys_model
        .rows
        .columns()
        .iter()
        .filter(|c| c.key.starts_with(widget_models::bars::col::PART))
        .map(|c| c.label.as_ref())
        .collect();
    assert_eq!(convoys_parts, vec!["Convoys"]);

    dataset_fixtures::shapes::property(&campaign, reg, &running_lost, 16).unwrap();
}

#[test]
fn naval_sunk_classes_month_is_carried_and_pinned() {
    let campaign = month_campaign();
    let reg = Registration::Chain(&sunk_classes::DATASET);
    let month_lost = SUNK_CLASSES.instance(SUNK_CLASSES.params([(PERIOD_PARAM.name, "month")]).unwrap());

    dataset_fixtures::shapes::property(&campaign, reg, &month_lost, 16).unwrap();
}

#[test]
fn naval_sunk_classes_withholds_unreconciled_ship_breakdown_while_keeping_totals() {
    let recorded = recording(1, |s, h| {
        if h > 2 {
            return;
        }
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }]);
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR)]);
        snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: KRR, canonical_slot: 0 }]);
        snapshot(s, TableId::LexicalTokens, &[LexicalTokenRow { token: 10, literal: b"zz_skiff".to_vec() }]);
        let totals = vec![run(SHIPS, true, 0, None), run(CONVOYS, true, 0, None), total(0, KRR, LOST, SHIPS, if h == 0 { 0 } else { 4 }, 0)];
        snapshot(s, TableId::NavalLossTotals, &totals);
        let entries = if h == 0 { Vec::new() } else { vec![sunk_entry(b"OnlyOne", KRR, MNN, 1, 10, 0)] };
        snapshot(s, TableId::SunkShips, &[SunkShipsRow { entries }]);
    });
    let stretches = vec![(0, 0, 2)];
    let tenures = Arc::new(dataset::tenures::Tenures::read(&recorded, &stretches));
    let camp = Campaign { facts: Facts { tenures, ..class_facts() }, recording: recorded, stretches, span: Span::new(0, 2).unwrap(), witnessed: BTreeMap::new() };
    let reg = Registration::Chain(&sunk_classes::DATASET);
    let by_hour = states(&camp, reg, &SUNK_CLASSES.instance(SUNK_CLASSES.defaults()));
    let h1 = &by_hour[&1];
    assert_eq!(cell(h1, "KRR#0", "ships"), &count(4));
    assert!(matches!(cell(h1, "KRR#0", "composition"), Cell::Text(TextValue::NotRecorded(why)) if why.as_str() == NOT_RECONCILED));
    assert_eq!(not_recorded(cell(h1, "KRR#0", "part:ship:zz_skiff")), Some(NOT_RECONCILED));
}

#[test]
fn naval_sunk_classes_keeps_a_held_country_whose_loss_totals_are_gone_as_a_recorded_zero_as_naval_losses_does() {
    let recorded = recording(1, |s, h| {
        if h > 3 {
            return;
        }
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"ZRR".to_vec() }]);
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR), holder("ZRR", 1, 1, ZRR)]);
        snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: KRR, canonical_slot: 0 }, CountryLinkRow { id: ZRR, canonical_slot: 1 }]);
        snapshot(s, TableId::LexicalTokens, &[LexicalTokenRow { token: 10, literal: b"zz_skiff".to_vec() }]);
        let mut totals = vec![run(SHIPS, true, 0, None), run(CONVOYS, true, 0, None), total(0, KRR, LOST, SHIPS, 1, 0)];
        if h < 2 {
            totals.push(total(1, ZRR, LOST, SHIPS, 0, 0));
        }
        snapshot(s, TableId::NavalLossTotals, &totals);
        snapshot(s, TableId::SunkShips, &[SunkShipsRow { entries: vec![sunk_entry(b"OnlyOne", KRR, ZRR, 0, 10, 0)] }]);
    });
    let stretches = vec![(0, 0, 3)];
    let tenures = Arc::new(dataset::tenures::Tenures::read(&recorded, &stretches));
    let camp = Campaign { facts: Facts { tenures, ..class_facts() }, recording: recorded, stretches, span: Span::new(0, 3).unwrap(), witnessed: BTreeMap::new() };
    let reg = Registration::Chain(&sunk_classes::DATASET);
    let instance = SUNK_CLASSES.instance(SUNK_CLASSES.defaults());
    let by_hour = states(&camp, reg, &instance);
    assert!(by_hour[&1].table.position(&RowKey::from("ZRR#1")).is_some(), "a country with loss totals has a class row");
    for hour in [2, 3] {
        assert_eq!(cell(&by_hour[&hour], "ZRR#1", sunk_classes::SHIPS_COL.key), &Cell::Value(Value::Zero), "hour {hour}: a held country whose loss totals are gone lost nothing, a recorded zero, as a fold begun there reads too");
    }
    dataset_fixtures::shapes::property(&camp, reg, &instance, 16).unwrap();
    let losses = states(&camp, Registration::Chain(&losses::DATASET), &LOSSES.instance(LOSSES.defaults()));
    assert_eq!(cell(&losses[&3], "ZRR#1", "lost:ships"), &Cell::Value(Value::Zero), "naval losses keeps the held country as a recorded zero");
}

fn loaded_campaign(missed: bool) -> Campaign {
    let recorded = dataset::testing::recording_runs(&[(0, 5), (5, 5)], |s, run, ordinal| {
        let o = i64::from(ordinal);
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }]);
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR), holder("MNN", 1, 1, MNN)]);
        snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: KRR, canonical_slot: 0 }, CountryLinkRow { id: MNN, canonical_slot: 1 }]);
        snapshot(s, TableId::LexicalTokens, &[LexicalTokenRow { token: 10, literal: b"zz_skiff".to_vec() }]);
        let from = if run == 0 { 0 } else { 5 };
        let totals = vec![run_row(SHIPS, from), run_row(CONVOYS, from), total(0, KRR, LOST, SHIPS, o, 0)];
        snapshot(s, TableId::NavalLossTotals, &totals);
        let earlier = if run == 0 { 0 } else { 4 };
        let mut entries: Vec<SunkShipEntry> = (1..=earlier).map(|i| sunk_entry(format!("Old{i}").as_bytes(), KRR, MNN, i, 10, 0)).collect();
        entries.extend((1..=ordinal).map(|i| sunk_entry(format!("Run{run}-{i}").as_bytes(), KRR, MNN, from + i32::try_from(i).unwrap(), 10, 0)));
        snapshot(s, TableId::SunkShips, &[SunkShipsRow { entries }]);
    });
    let stretches = vec![(0, 0, if missed { 3 } else { 4 }), (1, 5, 9)];
    let tenures = Arc::new(dataset::tenures::Tenures::read(&recorded, &stretches));
    Campaign { facts: Facts { tenures, ..class_facts() }, recording: recorded, stretches, span: Span::new(0, 9).unwrap(), witnessed: BTreeMap::new() }
}

fn run_row(kind: u8, from: i32) -> NavalLossTotalRow {
    run(kind, true, from, None)
}

#[test]
fn naval_losses_and_ship_classes_carry_across_a_load() {
    let carried = loaded_campaign(false);
    let losses = states(&carried, Registration::Chain(&losses::DATASET), &LOSSES.instance(LOSSES.defaults()));
    let first_hour = format!("An hour on {} was only partly recorded, so anything in it may not be counted", widget_data::date::format_day(5));
    assert_eq!(
        [4, 9].map(|hour| cell(&losses[&hour], "KRR#0", "lost:ships").clone()),
        [count(4), at_least(8, &first_hour)],
        "the branch's losses so far are carried on, and a run that starts the hour after its parent's last misses the update its first list follows"
    );
    let classes = states(&carried, Registration::Chain(&sunk_classes::DATASET), &SUNK_CLASSES.instance(SUNK_CLASSES.defaults()));
    assert_eq!((cell(&classes[&9], "KRR#0", "ships"), cell(&classes[&9], "KRR#0", "part:ship:zz_skiff")), (&at_least(8, &first_hour), &at_least(8, &first_hour)), "the class breakdown carries with the total and still reconciles with it");

    let missed = loaded_campaign(true);
    let losses = states(&missed, Registration::Chain(&losses::DATASET), &LOSSES.instance(LOSSES.defaults()));
    let gap = format!("An hour on {} was not recorded, so anything in it is not counted. {first_hour}", widget_data::date::format_day(4));
    assert_eq!(cell(&losses[&9], "KRR#0", "lost:ships"), &at_least(7, &gap), "hours missed at the load make the carried losses a lower bound naming them");
}

#[test]
fn naval_losses_and_ship_classes_handed_the_parents_reading_of_the_load_hour_count_it() {
    let recorded = dataset::testing::recording_runs(&[(0, 5), (4, 6)], |s, session, ordinal| {
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }]);
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR), holder("MNN", 1, 1, MNN)]);
        snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: KRR, canonical_slot: 0 }, CountryLinkRow { id: MNN, canonical_slot: 1 }]);
        snapshot(s, TableId::LexicalTokens, &[LexicalTokenRow { token: 10, literal: b"zz_skiff".to_vec() }]);
        let from = if session == 0 { 0 } else { 4 };
        let o = i64::from(ordinal);
        let convoys = run(CONVOYS, true, from, (session == 0 && ordinal >= 3).then_some(3));
        snapshot(s, TableId::NavalLossTotals, &[run_row(SHIPS, from), convoys, total(0, KRR, LOST, SHIPS, o, 0), total(0, KRR, LOST, CONVOYS, o, 0)]);
        let earlier = if session == 0 { 0 } else { 4 };
        let mut entries: Vec<SunkShipEntry> = (1..=earlier).map(|i| sunk_entry(format!("Run0-{i}").as_bytes(), KRR, MNN, i, 10, 0)).collect();
        entries.extend((1..=ordinal).map(|i| sunk_entry(format!("Run{session}-{i}").as_bytes(), KRR, MNN, from + i32::try_from(i).unwrap(), 10, 0)));
        snapshot(s, TableId::SunkShips, &[SunkShipsRow { entries }]);
    });
    let stretches = vec![(0, 0, 4), (1, 4, 9)];
    let tenures = Arc::new(dataset::tenures::Tenures::read(&recorded, &stretches));
    let campaign = Campaign { facts: Facts { tenures, ..class_facts() }, recording: recorded, stretches, span: Span::new(0, 9).unwrap(), witnessed: BTreeMap::new() };
    let lost = |handed| dataset_fixtures::across_a_load(&campaign, Registration::Chain(&losses::DATASET), &LOSSES.instance(LOSSES.defaults()), (0, 0), (1, 4, 9), handed);
    let carried = lost(4);
    let totals = carried.state.expect("a table");
    assert_eq!(cell(&totals, "KRR#0", "lost:ships"), &count(9), "handed the parent's reading of the hour of the load, the branch counts every sinking an unbroken run would");
    let retention = retention_note(CONVOYS, 3);
    assert_eq!(cell(&totals, "KRR#0", "lost:convoys"), &at_least(9, &retention), "loading cannot restore convoys forgotten earlier");
    assert_eq!(carried.series[&key(0, LOST, BOTH)], Held::AtLeast(18, Arc::from(retention.as_str())));
    let load_hour = format!("Anything in the hour of the load on {}, or done while the game was paused there, was not recorded", widget_data::date::format_day(4));
    assert_eq!(cell(&lost(3).state.unwrap(), "KRR#0", "lost:ships"), &at_least(8, &load_hour), "handed the hour before, the run counts again from its first list and misses the sinking the parent counted in the hour of the load, so the total is a lower bound naming that load");
    let classes = dataset_fixtures::across_a_load(&campaign, Registration::Chain(&sunk_classes::DATASET), &SUNK_CLASSES.instance(SUNK_CLASSES.defaults()), (0, 0), (1, 4, 9), 4).state.expect("a table");
    assert_eq!(cell(&classes, "KRR#0", CONVOY_PART), &at_least(9, &retention));
    assert_eq!((cell(&classes, "KRR#0", "ships"), cell(&classes, "KRR#0", "part:ship:zz_skiff")), (&count(9), &count(9)), "the class breakdown counts it too and still reconciles with the total");
}
