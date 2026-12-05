use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::definitions::{Decision, DefinitionSource, Definitions, Focus, Goal, Hasher, Idea, LeaderTrait, Operation, State as StateDef, TokenOf};
use dataset::fold::{Dataset, Facts, Fold, Hour};
use dataset::level::Held;
use dataset::stream::{Dark, Reading, Stream, StreamDataset};
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Instance, Names, Registration, State};
use replay_data::rows::{
    CountryLinkRow, GarrisonStrengthRow, OccupationGroupLaw, OccupationSettingsRow, OccupierTotalRow, Recorded, StateAssignedManpowerRow, StateGarrisonRow, StateOccupationLawRow, StateResistanceRow, StateRow, TableId,
    TagHolderRow, TagNameRow,
};
use timeline::Span;
use views::{OptionValue, Program, View};
use widget_core::model::{Cell, Column, Paint, RowKey, Table};
use widget_core::{Fixed, Reason, TextValue};

#[derive(Clone, Copy)]
struct Variant {
    ids: u32,
    bare: bool,
    alias: bool,
    twins: Option<bool>,
}

const ORDINARY: Variant = Variant { ids: 3000, bare: false, alias: false, twins: None };
const UNLINKED: u32 = 4444;
const ALIAS: u32 = 9000;
const COUNT: u32 = 12;
const HOURS: u32 = 120;
const CUTS: [i32; 2] = [33, 70];
const TWINS_CHANGE: u32 = 20;

fn tag(number: u32) -> String {
    format!("K{number:02}")
}

fn number(slot: u32, h: u32) -> u32 {
    if slot == 5 && h >= 60 { COUNT } else { slot }
}

fn id(variant: Variant, slot: u32, h: u32) -> u32 {
    variant.ids + if slot == 5 && h >= 60 { 100 } else { slot }
}

fn occupier(variant: Variant, slot: u32, h: u32) -> Option<OccupierTotalRow> {
    let compliance = |states: Recorded<i64>| match (slot, states) {
        (0, _) if (15..18).contains(&h) => Recorded::NotRecorded,
        (_, Recorded::Value(states)) => Recorded::Value((i64::from(h) * 7_000 + i64::from(slot) * 300_000) * states),
        (_, other) => other,
    };
    let row = |sum: Recorded<i64>, states: Recorded<i64>| Some(OccupierTotalRow { slot, id: id(variant, slot, h), resistance_sum: sum, compliance_sum: compliance(states), states, held_states: states, held_complete: 1 });
    let level = |states: i64| Recorded::Value((i64::from(h) * 13_000 + i64::from(slot) * 700_000) * states);
    match slot {
        0 => row(level(3), Recorded::Value(3)),
        1 if (h / 10) % 3 == 1 => row(Recorded::NotRecorded, Recorded::NotRecorded),
        1 => row(level(2), Recorded::Value(2)),
        2 if (h / 20) % 2 == 1 => row(Recorded::Value(0), Recorded::Value(0)),
        2 => row(level(4), Recorded::Value(4)),
        3 if h % 40 >= 25 => None,
        3 => row(level(1), Recorded::Value(1)),
        4 if (90..95).contains(&h) => row(Recorded::Value(i64::MAX), Recorded::Value(2)),
        4 => row(level(5), Recorded::Value(5)),
        5 => row(level(2), Recorded::Value(2)),
        _ if variant.bare => row(Recorded::Value(0), Recorded::Value(0)),
        _ => None,
    }
}

fn occupier_of(state: u32, h: u32) -> u32 {
    if (state == 9 || state == 10) && h >= 80 { 5 } else { state % 4 }
}

fn owner_of(state: u32) -> u32 {
    6 + state % 3
}

fn place(variant: Variant, state: u32, h: u32) -> StateRow {
    let occupier = occupier_of(state, h);
    let controller = match state {
        7 => UNLINKED,
        _ if variant.alias => ALIAS + occupier,
        _ => id(variant, occupier, h),
    };
    let custom_name = if state == 2 { b"Northmarch".to_vec() } else { Vec::new() };
    let owner_name = if state == 3 { b"Vale of Osk".to_vec() } else { Vec::new() };
    StateRow { id: state, owner: id(variant, owner_of(state), h), controller, custom_name, owner_name, ..Default::default() }
}

fn resistance(variant: Variant, state: u32, h: u32) -> StateResistanceRow {
    let active = !(state == 14 || (state == 4 && h >= 50));
    let country = if state == 15 { 0 } else { id(variant, owner_of(state), h) };
    let (level, compliance) = levels(state, h);
    let (speed, compliance_speed) = speeds(state, h);
    StateResistanceRow { state, country, level, speed, compliance, compliance_speed, active: u8::from(active), ..Default::default() }
}

fn speeds(state: u32, h: u32) -> (i64, i64) {
    (i64::from(state) * 10_000 + i64::from(h), -i64::from(state) * 1_000)
}

fn group(occupied: u32, law: Option<&str>) -> OccupationGroupLaw {
    OccupationGroupLaw { occupied, scope_country: None, law: law.map(|law| law.as_bytes().to_vec()) }
}

fn settings(variant: Variant, h: u32) -> Vec<OccupationSettingsRow> {
    let row = |slot: u32, group_laws: Recorded<Option<Vec<OccupationGroupLaw>>>| OccupationSettingsRow {
        country: id(variant, slot, h),
        group_laws,
        fallback_law: Recorded::Value(Some(b"law_fallback".to_vec())),
        ..Default::default()
    };
    vec![
        row(0, Recorded::Value(Some(vec![group(id(variant, 6, h), Some("law_group")), group(id(variant, 7, h), None)]))),
        row(1, Recorded::Value(Some(Vec::new()))),
        row(2, Recorded::NotRecorded),
    ]
}

fn garrisons(variant: Variant, h: u32) -> (Vec<StateGarrisonRow>, Vec<GarrisonStrengthRow>, Vec<StateAssignedManpowerRow>) {
    let (mut held, mut strengths) = (Vec::new(), Vec::new());
    for state in (1..=6).filter(|&state| state != 3) {
        let controller = id(variant, occupier_of(state, h), h);
        let required_manpower = i32::try_from(state).unwrap() * 1_000;
        held.push(StateGarrisonRow { controller, occupied: id(variant, owner_of(state), h), state, required_manpower, garrison_required: i64::from(state) * 100_000, ..Default::default() });
        let (strength, reason) = if state == 5 { (Recorded::NotRecorded, GarrisonStrengthRow::OPERANDS) } else { (Recorded::Value(i64::from(state) * 10_000), GarrisonStrengthRow::KNOWN) };
        strengths.push(GarrisonStrengthRow { controller, state, strength, reason });
    }
    let assigned = [300, 200]
        .into_iter()
        .zip(0..)
        .map(|(amount, ordinal)| StateAssignedManpowerRow { controller: id(variant, occupier_of(1, h), h), occupied: id(variant, owner_of(1), h), state: 1, ordinal, source_country: 0, amount })
        .collect();
    (held, strengths, assigned)
}

fn levels(state: u32, h: u32) -> (i64, i64) {
    if state == 10 {
        return (5_000_000, 1_000_000);
    }
    (i64::from(state) * 500_000 + i64::from(h) * 1_000, i64::from(state) * 100_000 + i64::from(h) * 500)
}

struct StateDefs;

impl DefinitionSource for StateDefs {
    fn idea(&self, _: &str) -> Result<Option<Idea>, String> { Ok(None) }
    fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
    fn decision(&self, _: &str) -> Result<Option<Decision>, String> { Ok(None) }
    fn focus(&self, _: &str) -> Result<Option<Focus>, String> { Ok(None) }
    fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
    fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> { Ok(None) }
    fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> { Ok(None) }
    fn operation(&self, _: &str) -> Result<Option<Operation>, String> { Ok(None) }

    fn state(&self, id: u32) -> Result<Option<StateDef>, String> {
        Ok((id == 5).then(|| StateDef { name_key: Ok("ZZ_STATE_5".to_owned()) }))
    }

    fn digest(&self, hash: &mut Hasher) {
        hash.update(b"wars-occupied-state-defs/v1");
    }
}

fn state_facts() -> Facts {
    let mut names = Names::default();
    names.insert("ZZ_STATE_5", "Ashford Vale");
    names.insert("law_group", "Quiet Watch");
    names.insert("law_fallback", "Open Hand");
    names.insert("law_override", "Iron Rule");
    Facts {
        names: Arc::new(names),
        definitions: Arc::new(Definitions::with_source(Arc::new(StateDefs))),
        ..Facts::default()
    }
}

fn campaign(variant: Variant) -> Campaign {
    let recording = recording(1, |synthetic, h| {
        let holders: Vec<TagHolderRow> = (0..COUNT).map(|slot| holder(&tag(number(slot, h)), number(slot, h), slot, id(variant, slot, h))).collect();
        snapshot(synthetic, TableId::TagHolders, &holders);
        let names: Vec<TagNameRow> = (0..=COUNT).map(|number| TagNameRow { number, tag: tag(number).into_bytes() }).collect();
        snapshot(synthetic, TableId::TagNames, &names);
        let mut occupiers: Vec<OccupierTotalRow> = (0..COUNT).filter_map(|slot| occupier(variant, slot, h)).collect();
        if let Some(second_changes) = variant.twins {
            let row = |id: u32, mean: i64| OccupierTotalRow { slot: 6, id, resistance_sum: Recorded::Value(mean * 2), compliance_sum: Recorded::Value(mean), states: Recorded::Value(2), held_states: Recorded::Value(2), held_complete: 1 };
            let (first, second) = match (second_changes, h < TWINS_CHANGE) {
                (false, true) => (100_000, 400_000),
                (true, true) => (200_000, 300_000),
                (_, false) => (200_000, 400_000),
            };
            occupiers.extend([row(variant.ids + 6, first), row(variant.ids + 60, second)]);
        }
        let mut links: Vec<CountryLinkRow> = (0..COUNT).map(|slot| CountryLinkRow { id: id(variant, slot, h), canonical_slot: slot }).collect();
        links.extend((0..COUNT).filter(|_| variant.alias).map(|slot| CountryLinkRow { id: ALIAS + slot, canonical_slot: slot }));
        snapshot(synthetic, TableId::CountryLinks, &links);
        snapshot(synthetic, TableId::States, &(1..=15).filter(|&state| state != 13).map(|state| place(variant, state, h)).collect::<Vec<_>>());
        let law = StateOccupationLawRow { controller: id(variant, occupier_of(2, h), h), occupied: id(variant, owner_of(2), h), state: 2, name: b"law_override".to_vec() };
        snapshot(synthetic, TableId::StateOccupationLaws, &[law]);
        snapshot(synthetic, TableId::OccupationSettings, &settings(variant, h));
        let (held, strengths, assigned) = garrisons(variant, h);
        snapshot(synthetic, TableId::StateGarrisons, &held);
        snapshot(synthetic, TableId::GarrisonStrengths, &strengths);
        snapshot(synthetic, TableId::StateAssignedManpower, &assigned);
        if !(100..104).contains(&h) {
            snapshot(synthetic, TableId::OccupierTotals, &occupiers);
            snapshot(synthetic, TableId::StateResistance, &(1..=15).map(|state| resistance(variant, state, h)).collect::<Vec<_>>());
        }
    });
    let last = i32::try_from(HOURS).unwrap() - 1;
    Campaign { facts: state_facts(), recording, stretches: vec![(0, 0, 44), (0, 50, last)], span: Span::new(0, last).unwrap(), witnessed: BTreeMap::new() }
}

fn defaults(registration: Registration) -> Instance {
    let descriptor = registration.descriptor();
    descriptor.instance(descriptor.defaults())
}

fn stored(registration: Registration, variant: Variant) -> String {
    bake::testing::stored_digest(&campaign(variant), registration, &defaults(registration), &CUTS)
}

fn pinned(registration: Registration, version: u32, digest: &str) {
    let instance = defaults(registration);
    let ordinary = campaign(ORDINARY);
    bake::testing::check_dataset(&ordinary, registration, &instance, &CUTS).unwrap();
    bake::testing::check_dataset(&bake::testing::fixed_campaign(), registration, &instance, &[50, 120]).unwrap();
    bake::testing::assert_pin(&ordinary, registration, &instance, &CUTS, version, digest);
}

thread_local! {
    static HOURS_TAKEN: RefCell<Vec<(i32, Vec<u8>)>> = const { RefCell::new(Vec::new()) };
}

struct Capture {
    inner: Box<dyn Stream>,
    hour: i32,
}

impl Stream for Capture {
    fn hour(&mut self, at: &Hour<'_>) {
        self.hour = at.hour;
        self.inner.hour(at);
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.hour = hour;
        self.inner.gap(hour, reason);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        let from = out.len();
        let changed = self.inner.take(out);
        HOURS_TAKEN.with(|taken| taken.borrow_mut().push((self.hour, out[from..].to_vec())));
        changed
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        let from = out.len();
        self.inner.seed(out);
        HOURS_TAKEN.with(|taken| {
            if let Some(last) = taken.borrow_mut().last_mut() {
                last.1 = out[from..].to_vec();
            }
        });
    }
}

static CAPTURED_OCCUPIERS: StreamDataset = StreamDataset {
    descriptor: &crate::occupiers::OCCUPIERS,
    inputs: crate::occupiers::DATASET.inputs,
    kind: crate::occupiers::DATASET.kind,
    seed: crate::occupiers::DATASET.seed,
    open: |instance, facts| Box::new(Capture { inner: (crate::occupiers::DATASET.open)(instance, facts), hour: 0 }),
};

fn series_hours(dataset: &'static StreamDataset, campaign: &Campaign) -> BTreeMap<i32, BTreeMap<u64, Held>> {
    HOURS_TAKEN.with(|taken| taken.borrow_mut().clear());
    let registration = Registration::Stream(dataset);
    bake::testing::stored_digest(campaign, registration, &defaults(registration), &[]);
    let taken = HOURS_TAKEN.with(|taken| std::mem::take(&mut *taken.borrow_mut()));
    dataset::testing::hour_states(&taken).unwrap().into_iter().collect()
}

fn mean(slot: u32, h: u32) -> Held {
    Held::Value(i64::from(h) * 13_000 + i64::from(slot) * 700_000)
}

fn compliance(slot: u32, h: u32) -> Held {
    Held::Value(i64::from(h) * 7_000 + i64::from(slot) * 300_000)
}

const RESISTED: u32 = 0;
const COMPLIED: u32 = 1;

#[test]
fn occupiers_average_resistance_per_holder_slot_hour_by_hour() {
    let hours = series_hours(&CAPTURED_OCCUPIERS, &campaign(ORDINARY));
    let part = |h: i32, slot: u64, part: u32| hours[&h].get(&views::series::part_key(slot, part)).cloned().unwrap_or_default();
    let at = |h: i32, slot: u64| part(h, slot, RESISTED);
    let missing = |why: &str| Held::Missing(Arc::from(why));
    assert_eq!(at(7, 0), mean(0, 7), "the recorded sum over the occupied states, divided by their number");
    assert_eq!(at(7, 4), mean(4, 7));
    assert_eq!(at(12, 1), missing(crate::occupiers::UNRECORDED), "a sum or count not recorded is not recorded, never zero");
    assert_eq!(at(22, 1), mean(1, 22));
    assert_eq!(at(22, 2), Held::Absent, "an occupier holding no state with active resistance has no average");
    assert_eq!(at(41, 2), mean(2, 41));
    assert_eq!(at(30, 3), Held::Absent, "an occupier without a row is absent, never zero");
    assert_eq!(at(91, 4), missing(crate::occupiers::SATURATED), "a saturated sum has no average");
    assert_eq!((at(59, 5), at(60, 5), at(61, 5)), (mean(5, 59), mean(5, 60), mean(5, 61)), "the line stays on its slot when the slot's country id changes");
    assert_eq!(at(7, 6), Held::Absent, "a country that occupies nothing has no line");
    assert_eq!(part(7, 0, COMPLIED), compliance(0, 7), "compliance is the second part of the same slot: its recorded sum over the same states");
    assert_eq!(part(16, 0, COMPLIED), missing(crate::occupiers::COMPLIANCE_UNRECORDED), "a compliance sum not recorded is not recorded, while resistance is");
    assert_eq!(at(16, 0), mean(0, 16));
    assert_eq!((part(91, 4, COMPLIED), part(12, 1, COMPLIED), part(22, 2, COMPLIED), part(30, 3, COMPLIED)), (compliance(4, 91), missing(crate::occupiers::COMPLIANCE_UNRECORDED), Held::Absent, Held::Absent), "each part has its own reading; no states or no row is absent for both");
    assert_eq!(part(61, 5, COMPLIED), compliance(5, 61));
    let held = crate::occupiers::HELD;
    assert_eq!((part(7, 0, held), part(7, 4, held)), (Held::Value(3), Held::Value(5)), "the third part is the number of states behind the averages");
    assert_eq!(part(12, 1, held), missing(crate::occupiers::STATES_UNRECORDED), "a count not recorded is not recorded, never zero");
    assert_eq!((part(22, 2, held), part(30, 3, held)), (Held::Absent, Held::Absent), "no states or no row is absent, as the averages are");
    let recorded = dataset::level::RECORDED;
    assert!(matches!(hours[&46].get(&recorded), Some(Held::Dark(Dark::Gap(_)))) && at(46, 0) == Held::Absent && part(46, 0, COMPLIED) == Held::Absent, "an hour no session recorded is a gap: {:?}", hours[&46]);
    assert!(matches!(hours[&101].get(&recorded), Some(Held::Dark(Dark::Blind(why))) if why.contains("ccupier totals")), "the hour is blind while OccupierTotals is not recorded, naming it: {:?}", hours[&101]);
    assert_eq!((at(110, 0), part(110, 0, COMPLIED)), (mean(0, 110), compliance(0, 110)), "the lines come back with the table");
}

#[test]
fn occupiers_answer_two_rows_feeding_one_occupier_from_the_hours_rows_whichever_of_them_changed() {
    let first_changed = series_hours(&CAPTURED_OCCUPIERS, &campaign(Variant { twins: Some(false), ..ORDINARY }));
    let second_changed = series_hours(&CAPTURED_OCCUPIERS, &campaign(Variant { twins: Some(true), ..ORDINARY }));
    let at = |hours: &BTreeMap<i32, BTreeMap<u64, Held>>, h: i32, part: u32| hours[&h].get(&views::series::part_key(6, part)).cloned().unwrap_or_default();
    let from = i32::try_from(TWINS_CHANGE).unwrap();
    assert_eq!(at(&first_changed, from + 3, RESISTED), Held::Value(200_000), "the row with the lower recorded key answers for the occupier");
    for h in (from..=44).chain(50..=99) {
        for part in [RESISTED, COMPLIED] {
            assert_eq!(at(&first_changed, h, part), at(&second_changed, h, part), "hour {h}, part {part}: the same rows answer otherwise for which of them changed");
        }
    }
}

#[test]
fn occupiers_are_keyed_by_the_holder_slot_a_function_of_the_recording_and_pinned() {
    let registration = Registration::Stream(&crate::occupiers::DATASET);
    assert_eq!(stored(registration, Variant { ids: 7000, ..ORDINARY }), stored(registration, ORDINARY), "a line is keyed by its holder slot, so other ids on the same slots store the same bytes");
    assert_eq!(stored(registration, Variant { bare: true, ..ORDINARY }), stored(registration, ORDINARY), "an occupier with no occupied state stores what an occupier without a row stores");
    pinned(registration, 3, "21128 bytes ff20caa9246a3038d566df47ebe386ebe082be75888d089a16869a6c24708b89");
}

pub(crate) struct Hours {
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

fn three_occupiers(last: i32) -> Hours {
    let mut out = dataset::stream_out::SeriesOut::new(crate::occupiers::ABSENT);
    let hours: Vec<(i32, Vec<u8>)> = (0..=last)
        .map(|hour| {
            out.begin(hour);
            out.lit();
            let key = views::series::part_key;
            out.set(key(3, RESISTED), Reading::Value(4_250_000));
            out.set(key(3, COMPLIED), Reading::Value(500_000));
            out.set(key(5, RESISTED), Reading::Value(1_000_000));
            out.set(key(5, COMPLIED), Reading::Value(if hour < 8 { 9_000_000 } else { 8_000_000 }));
            out.set(key(9, RESISTED), Reading::Value(2_500_000));
            out.set(key(3, crate::occupiers::HELD), Reading::Value(3));
            out.set(key(5, crate::occupiers::HELD), Reading::Value(if hour < 9 { 2 } else { 4 }));
            out.set(key(9, crate::occupiers::HELD), Reading::Value(1));
            if hour >= 6 {
                out.set(key(9, COMPLIED), Reading::Missing(Arc::from(crate::occupiers::COMPLIANCE_UNRECORDED)));
            }
            let mut bytes = Vec::new();
            if hour == 0 {
                out.take(&mut Vec::new());
                out.seed(&mut bytes);
            } else {
                out.take(&mut bytes);
            }
            (hour, bytes)
        })
        .collect();
    let chunk = Span::new(0, last).unwrap();
    let levels = dataset::level::build(chunk, &hours).unwrap();
    Hours { chunks: vec![chunk], hours, levels }
}

pub(crate) fn source(absent: &str, values: &[(u64, i64)], last: i32) -> Hours {
    let mut out = dataset::stream_out::SeriesOut::new(absent);
    let hours: Vec<(i32, Vec<u8>)> = (0..=last)
        .map(|hour| {
            out.begin(hour);
            out.lit();
            for &(key, value) in values {
                out.set(key, Reading::Value(value));
            }
            let mut bytes = Vec::new();
            if hour == 0 {
                out.take(&mut Vec::new());
                out.seed(&mut bytes);
            } else {
                out.take(&mut bytes);
            }
            (hour, bytes)
        })
        .collect();
    let chunk = Span::new(0, last).unwrap();
    let levels = dataset::level::build(chunk, &hours).unwrap();
    Hours { chunks: vec![chunk], hours, levels }
}

pub(crate) fn slice(source: &mut Hours, last: i32) -> views::Slice {
    let read = dataset::chart_read::read(source, None, 0, last, 0).unwrap();
    let window = views::Window::new(views::Base::Series(Box::new(read)), 0, last, Vec::new());
    views::Slice { window, through: last }
}

fn known(text: &str) -> TextValue {
    TextValue::from_option(Some(text), Reason::new("not recorded").unwrap())
}

fn labels() -> Arc<State> {
    let mut t = Table::new(dataset::countries::COUNTRIES.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    for (key, name, paint) in [("KAA#3", "Kandor", 4), ("KBB#5", "Brell", 6), ("KCC#9", "Covet", 8)] {
        let tag = key.split_once('#').map_or(key, |(tag, _)| tag);
        let art = Cell::Art(widget_core::Art::new(format!("flag-chain/1/{tag}"), tag));
        t.push(RowKey::from(key), vec![Cell::Text(known(name)), Cell::Paint(Paint::Series(paint)), art, Cell::Text(known(tag))]).unwrap();
    }
    Arc::new(State::new(t))
}

#[test]
fn the_occupation_trend_names_its_lines_from_the_labels_and_shows_the_most_resisted_occupiers() {
    let view: &View = &crate::occupation_trend::LINES;
    let mut source = three_occupiers(10);
    let slice = slice(&mut source, 10);
    let sides = [views::Side::Read(Arc::new(dataset::testing::holders_of(&labels(), 0)))];
    let Program::TimeChart(stepping) = view.program else { panic!("the occupation trend is a line chart") };
    assert_eq!(view.reads[1].dataset.name, "world.holders", "the holders are read beside the series");
    let options = view.options([("top".to_owned(), OptionValue::Count(Some(2)))]).unwrap();
    let model = (stepping.project)(&options, &slice, &views::Beside::new(view.beside(), &sides), 10).unwrap();
    let keys: Vec<String> = model.keys().map(|k| k.as_str().to_owned()).collect();
    assert_eq!(keys, ["KAA", "KCC"], "the two occupiers facing the most resistance at the playhead; compliance, the second part, is neither ranked nor drawn");
    let name = model.name(&RowKey::new("KCC")).and_then(TextValue::text).map(|t| t.as_str().to_owned());
    assert_eq!(name.as_deref(), Some("Covet"), "a line is a country, named as itself");
    assert_eq!(measured(&model, "KAA", 10), Some(Fixed::new(4_250_000, 5).unwrap()), "the stored hundred-thousandths are read as percent");
    let states = |model: &widget_time_chart::TimeChartModel, line: &str, hour: i32| model.fact_at(line, hour).into_iter().map(|(spec, value)| (spec.label.to_string(), value)).collect::<Vec<_>>();
    assert_eq!(states(&model, "KAA", 10), [("States".to_owned(), widget_core::Value::known(Fixed::from(3)))], "a line's hover gives the number of states behind its average");
    assert_eq!(states(&model, "KCC", 10), [("States".to_owned(), widget_core::Value::known(Fixed::from(1)))]);
    let complied = view.options([("top".to_owned(), OptionValue::Count(Some(2))), ("measure".to_owned(), OptionValue::Choice(Arc::from("compliance")))]).unwrap();
    let model = (stepping.project)(&complied, &slice, &views::Beside::new(view.beside(), &sides), 10).unwrap();
    let keys: Vec<String> = model.keys().map(|k| k.as_str().to_owned()).collect();
    assert_eq!(keys, ["KAA", "KBB"], "compliance draws the two occupiers with the most compliance; the one whose compliance is not recorded is not among them");
    assert_eq!(measured(&model, "KBB", 10), Some(Fixed::new(8_000_000, 5).unwrap()));
    use widget_time_chart::Role;
    let both = |rank: &str| view.options([("top".to_owned(), OptionValue::Count(Some(2))), ("measure".to_owned(), OptionValue::Choice(Arc::from("both"))), ("rank".to_owned(), OptionValue::Choice(Arc::from(rank)))]).unwrap();
    let looks = |model: &widget_time_chart::TimeChartModel| model.keys().map(|k| (k.as_str().to_owned(), model.name(k).and_then(TextValue::text).map(|t| t.as_str().to_owned()), model.role(k))).collect::<Vec<_>>();
    let line = |id: &str, name: &str, role: Role| (id.to_owned(), Some(name.to_owned()), role);
    let paired = (stepping.project)(&both("resistance"), &slice, &views::Beside::new(view.beside(), &sides), 10).unwrap();
    assert_eq!(
        looks(&paired),
        [line("KAA~part0", "Kandor", Role::Primary), line("KAA~part1", "Kandor · Average compliance", Role::Comparison), line("KCC~part0", "Covet", Role::Primary), line("KCC~part1", "Covet · Average compliance", Role::Comparison)],
        "both measures draw each of the two most resisted occupiers twice: resistance, by which they are ranked, and compliance as its comparison"
    );
    assert_eq!(paired.paint(&RowKey::new("KAA~part0")), paired.paint(&RowKey::new("KAA~part1")), "a country's two lines share its colour");
    assert_eq!(measured(&paired, "KAA~part1", 10), Some(Fixed::new(500_000, 5).unwrap()));
    assert!(matches!(paired.answer(&RowKey::new("KCC~part1"), 10), Some(widget_time_chart::Answer::Listed { value: widget_core::Value::NotRecorded(_), .. })), "a compliance not recorded stays missing on its comparison line, never zero");
    assert_eq!(states(&paired, "KAA~part0", 10), [("States".to_owned(), widget_core::Value::known(Fixed::from(3)))], "the number of states is given once, under the ranked line");
    assert!(states(&paired, "KAA~part1", 10).is_empty());
    let by_compliance = (stepping.project)(&both("compliance"), &slice, &views::Beside::new(view.beside(), &sides), 10).unwrap();
    assert_eq!(
        looks(&by_compliance),
        [line("KAA~part0", "Kandor · Average resistance", Role::Comparison), line("KAA~part1", "Kandor", Role::Primary), line("KBB~part0", "Brell · Average resistance", Role::Comparison), line("KBB~part1", "Brell", Role::Primary)],
        "ranking both by compliance draws the two occupiers with the most compliance, compliance as the ranked line"
    );
    let mut source = three_occupiers(12);
    let mut played = played(&mut source, 7);
    let beside = views::Beside::new(view.beside(), &sides);
    let mut stepped = (stepping.project)(&both("resistance"), &played.slice(7), &beside, 7).unwrap();
    let gains = played.extend(&mut source, 12);
    (stepping.step)(&both("resistance"), &played.slice(12), &beside, &mut stepped, &gains, 12).unwrap();
    assert_eq!(*stepped, *(stepping.project)(&both("resistance"), &played.slice(12), &beside, 12).unwrap(), "stepping both measures equals projecting them");
}

fn line(part: u32) -> String {
    format!("part{part}")
}

fn measured(model: &widget_time_chart::TimeChartModel, key: &str, hour: i32) -> Option<Fixed> {
    match model.answer(&RowKey::from(key), hour) {
        Some(widget_time_chart::Answer::At { value, .. }) => value.measured(),
        other => panic!("{key} has no reading at {hour}: {other:?}"),
    }
}

#[test]
fn the_occupation_mix_draws_one_countrys_resistance_and_compliance_named_by_part() {
    use widget_time_chart::Role;
    let view: &View = &crate::occupation_trend::MIX;
    let Program::TimeChart(stepping) = view.program else { panic!("the occupation mix is a line chart") };
    let mut source = three_occupiers(12);
    let sides = [views::Side::Read(Arc::new(dataset::testing::holders_of(&labels(), 0)))];
    let beside = views::Beside::new(view.beside(), &sides);
    let options = |country: Option<&str>, measure: &str| {
        let mut given = vec![("measure".to_owned(), OptionValue::Choice(Arc::from(measure)))];
        given.extend(country.map(|tag| ("country".to_owned(), OptionValue::Country(Some(Arc::from(tag))))));
        view.options(given).unwrap()
    };
    let read = slice(&mut source, 7);
    let project = |options: &views::Options, hour: i32| (stepping.project)(options, &read, &beside, hour);
    let looks = |model: &widget_time_chart::TimeChartModel| model.keys().map(|k| (k.as_str().to_owned(), model.name(k).and_then(TextValue::text).map(|t| t.as_str().to_owned()), model.role(k))).collect::<Vec<_>>();
    assert!(view.unbound(&options(None, "resistance")).is_some(), "with no country chosen the view asks for one");
    assert!(project(&options(None, "resistance"), 7).is_err_and(|why| why.contains("no country is chosen")));
    assert!(project(&options(Some("KZZ"), "resistance"), 7).is_err_and(|why| why.contains("holds no country KZZ")), "a country the labels do not hold is named, never another country's lines");
    let resisted = project(&options(Some("KBB"), "resistance"), 7).unwrap();
    assert_eq!(looks(&resisted), [(line(RESISTED), Some("Average resistance".to_owned()), Role::Primary)], "by default the chosen country's resistance, named by its part");
    assert_eq!(measured(&resisted, &line(RESISTED), 7), Some(Fixed::new(1_000_000, 5).unwrap()));
    let both = project(&options(Some("KBB"), "both"), 7).unwrap();
    assert_eq!(looks(&both), [(line(RESISTED), Some("Average resistance".to_owned()), Role::Primary), (line(COMPLIED), Some("Average compliance".to_owned()), Role::Comparison)], "both parts of the one slot, compliance as the comparison; no other slot's parts");
    assert_eq!(measured(&both, &line(COMPLIED), 7), Some(Fixed::new(9_000_000, 5).unwrap()));
    let by_compliance = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KBB")))), ("measure".to_owned(), OptionValue::Choice(Arc::from("both"))), ("rank".to_owned(), OptionValue::Choice(Arc::from("compliance")))]).unwrap();
    let swapped = project(&by_compliance, 7).unwrap();
    assert_eq!(looks(&swapped), [(line(RESISTED), Some("Average resistance".to_owned()), Role::Comparison), (line(COMPLIED), Some("Average compliance".to_owned()), Role::Primary)], "ranking both by compliance makes compliance the primary line");
    let complied = project(&options(Some("KBB"), "compliance"), 7).unwrap();

    assert_eq!(looks(&complied), [(line(COMPLIED), Some("Average compliance".to_owned()), Role::Primary)]);
    let missing = project(&options(Some("KCC"), "compliance"), 7).unwrap();
    assert!(matches!(missing.answer(&RowKey::new(line(COMPLIED)), 7), Some(widget_time_chart::Answer::Listed { value: widget_core::Value::NotRecorded(_), .. })), "a compliance not recorded stays missing, never zero");
    let mut played = played(&mut source, 7);
    let chosen = options(Some("KBB"), "both");
    let mut stepped = (stepping.project)(&chosen, &played.slice(7), &beside, 7).unwrap();
    let gains = played.extend(&mut source, 12);
    (stepping.step)(&chosen, &played.slice(12), &beside, &mut stepped, &gains, 12).unwrap();
    assert_eq!(*stepped, *(stepping.project)(&chosen, &played.slice(12), &beside, 12).unwrap(), "stepping one country's parts equals projecting them");
    assert_eq!(measured(&stepped, &line(COMPLIED), 12), Some(Fixed::new(8_000_000, 5).unwrap()));
    let states = |hour: i32| stepped.fact_at("", hour).into_iter().map(|(spec, value)| (spec.label.to_string(), value)).collect::<Vec<_>>();
    assert_eq!((states(7), states(12)), (vec![("States".to_owned(), widget_core::Value::known(Fixed::from(2)))], vec![("States".to_owned(), widget_core::Value::known(Fixed::from(4)))]), "the chosen country's hover gives its number of states at the hovered hour, stepped as projected");
}

struct Played {
    window: Arc<views::Window>,
    edge: dataset::chart_read::Edge,
}

impl Played {
    fn slice(&self, through: i32) -> views::Slice {
        views::Slice { window: Arc::clone(&self.window), through }
    }

    fn extend(&mut self, source: &mut Hours, through: i32) -> Vec<(i32, views::Gain)> {
        let appended = self.edge.append(source, through);
        assert_eq!(appended.failed, None);
        let gains: Vec<(i32, views::Gain)> = appended.gains.into_iter().map(|g| (hour_of(&g), views::Gain::Series(g))).collect();
        assert!(self.window.extend(through, gains.clone()));
        gains
    }
}

fn hour_of(gain: &dataset::chart_read::Gain) -> i32 {
    match gain {
        dataset::chart_read::Gain::Hour { hour, .. } => *hour,
        dataset::chart_read::Gain::Closed { bucket } => i32::try_from(bucket + 1).unwrap(),
    }
}

fn played(source: &mut Hours, last: i32) -> Played {
    let mut read = dataset::chart_read::read(source, None, 0, last, 0).unwrap();
    let gains: Vec<(i32, views::Gain)> = std::mem::take(&mut read.gains).into_iter().map(|g| (hour_of(&g), views::Gain::Series(g))).collect();
    let edge = read.edge.clone();
    Played { window: views::Window::new(views::Base::Series(Box::new(read)), 0, last, gains), edge }
}

thread_local! {
    static STATES_TAKEN: RefCell<Vec<(i32, State)>> = const { RefCell::new(Vec::new()) };
}

struct Watch {
    inner: Box<dyn Fold>,
    hour: i32,
}

impl Fold for Watch {
    fn hour(&mut self, at: &Hour<'_>) {
        self.hour = at.hour;
        self.inner.hour(at);
    }

    fn gap(&mut self, reason: &str) {
        self.inner.gap(reason);
    }

    fn gap_at(&mut self, hour: i32, reason: &str) {
        self.hour = hour;
        self.inner.gap_at(hour, reason);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        let changed = self.inner.take(out);
        let state = self.inner.shown().clone();
        STATES_TAKEN.with(|taken| taken.borrow_mut().push((self.hour, state)));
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

static WATCHED_STATES: Dataset = Dataset {
    descriptor: &crate::occupied_states::OCCUPIED_STATES,
    inputs: crate::occupied_states::DATASET.inputs,
    stored: crate::occupied_states::DATASET.stored,
    seed: crate::occupied_states::DATASET.seed,
    series: false,
    open: |instance, facts| Box::new(Watch { inner: (crate::occupied_states::DATASET.open)(instance, facts), hour: 0 }),
};

fn states_hours(campaign: &Campaign) -> BTreeMap<i32, State> {
    STATES_TAKEN.with(|taken| taken.borrow_mut().clear());
    let registration = Registration::Chain(&WATCHED_STATES);
    bake::testing::stored_digest(campaign, registration, &defaults(registration), &[]);
    STATES_TAKEN.with(|taken| std::mem::take(&mut *taken.borrow_mut())).into_iter().collect()
}

fn cell<'s>(state: &'s State, row: &str, column: &str) -> Option<&'s Cell> {
    let t = &state.table;
    Some(t.cell(t.position(&RowKey::from(row))?, t.column(column)?))
}

fn text(cell: Option<&Cell>) -> Option<(String, bool)> {
    match cell? {
        Cell::Text(TextValue::Known(text)) => Some((text.as_str().to_owned(), true)),
        Cell::Text(TextValue::Partial { text, .. }) => Some((text.as_str().to_owned(), false)),
        _ => None,
    }
}

fn why(cell: Option<&Cell>) -> Option<String> {
    match cell? {
        Cell::Text(TextValue::NotRecorded(why)) | Cell::Value(widget_core::Value::NotRecorded(why)) => Some(why.as_str().to_owned()),
        Cell::Text(TextValue::Partial { reason, .. }) => Some(reason.as_str().to_owned()),
        _ => None,
    }
}

fn figure(cell: Option<&Cell>) -> Option<Fixed> {
    cell?.value().and_then(widget_core::Value::measured)
}

fn keys(state: &State) -> Vec<&str> {
    state.table.rows().iter().map(|row| row.key.as_str()).collect()
}

#[test]
fn occupied_states_show_each_state_with_active_resistance_hour_by_hour() {
    let hours = states_hours(&campaign(ORDINARY));
    let at = |h: i32| &hours[&h];
    let mut seven = keys(at(7));
    seven.sort_unstable();
    let mut expected: Vec<String> = (1..=12).map(|state| format!("state#{state}")).collect();
    expected.sort_unstable();
    assert_eq!(seven, expected, "a row for every state whose resistance is active against an occupied country; none for an inactive one or one with no occupied country");
    assert_eq!(text(cell(at(7), "state#2", "name")), Some(("Northmarch".to_owned(), true)), "the custom name the game stored");
    assert_eq!(text(cell(at(7), "state#3", "name")), Some(("Vale of Osk".to_owned(), true)), "else the name its owner gave it");
    assert_eq!(text(cell(at(7), "state#5", "name")), Some(("Ashford Vale".to_owned(), true)), "else the localised template name from the recording's state definitions");
    assert_eq!(text(cell(at(7), "state#6", "name")), Some(("State 6".to_owned(), false)), "else the state's id, marked as partial");
    assert!(why(cell(at(7), "state#6", "name")).is_some_and(|why| why.contains("absent")), "and it says why");
    assert_eq!(text(cell(at(7), "state#1", "owner")).map(|t| t.0), Some(tag(owner_of(1))), "the owner is named through its country link and slot");
    assert_eq!(text(cell(at(7), "state#1", "occupier")).map(|t| t.0), Some(tag(occupier_of(1, 7))), "the occupier is the state's controller");
    assert!(matches!(cell(at(7), "state#1", "owner-art"), Some(Cell::Art(_)) | Some(Cell::Empty)), "the owner's flag sits beside its name");
    let (level, compliance) = levels(6, 7);
    assert_eq!(figure(cell(at(7), "state#6", "resistance")), Some(Fixed::new(i128::from(level), 5).unwrap()), "resistance in percent from hundred-thousandths");
    assert_eq!(figure(cell(at(7), "state#6", "compliance")), Some(Fixed::new(i128::from(compliance), 5).unwrap()));
    assert!(why(cell(at(7), "state#7", "occupier")).is_some_and(|why| why.contains("no recorded country link")), "a controller with no country link is not recorded, with why");
    assert!(at(7).population.refused.as_ref().is_some_and(|why| why.as_str().starts_with("1 occupied state is not shown")), "a state that States does not hold is counted, not dropped silently: {:?}", at(7).population);
    assert!(keys(at(40)).contains(&"state#4") && !keys(at(55)).contains(&"state#4"), "a state whose resistance ends leaves the table");
    assert_eq!(text(cell(at(85), "state#9", "occupier")).map(|t| t.0), Some(tag(COUNT)), "a new occupier is named by the tag its slot holds at the hour");
    assert_eq!(text(cell(at(85), "state#10", "occupier")).map(|t| t.0), Some(tag(COUNT)), "a new occupier is shown even while the state's resistance stands still");
    assert!(at(46).missing.is_some() && keys(at(46)).is_empty(), "an hour no session recorded is refused: {:?}", at(46).missing);
    assert!(at(101).missing.as_deref().is_some_and(|why| why.starts_with("Occupied states are not known at this hour")), "the hour is refused, naming the table, while StateResistance is not recorded: {:?}", at(101).missing);
    assert_eq!(keys(at(110)).len(), 11, "the rows come back with the table, less the state whose resistance ended");
}

#[test]
fn occupied_states_carry_the_law_garrison_manpower_speeds_and_occupied_country_of_each_state() {
    let hours = states_hours(&campaign(ORDINARY));
    let at = &hours[&7];
    let law = |state: u32| text(cell(at, &format!("state#{state}"), "law")).map(|t| t.0);
    let law_why = |state: u32| why(cell(at, &format!("state#{state}"), "law")).unwrap_or_default();
    assert_eq!(law(12), Some("Quiet Watch".to_owned()), "the law the occupier set for the occupied country, localised from its token");
    assert_eq!(law(8), Some("Open Hand".to_owned()), "an occupier that set no law for the occupied country uses its fallback law");
    assert_eq!(law(1), Some("Open Hand".to_owned()));
    assert_eq!(law(2), Some("Iron Rule".to_owned()), "the state's own law comes before the occupier's law set, even one the recording lost");
    assert!(law_why(4).contains("admission rules"), "where the occupier's default law would apply, its admission is not judged, never guessed: {}", law_why(4));
    assert!(law_why(6).contains("not recorded"), "an occupier whose law set was not recorded has no law: {}", law_why(6));
    assert!(law_why(3).contains("settings are missing"), "an occupier with no settings row has no law: {}", law_why(3));
    assert!(law_why(7).contains("unresolved"), "a controller with no country link has no law key: {}", law_why(7));
    let figure_of = |state: u32, column: &str| figure(cell(at, &format!("state#{state}"), column));
    assert_eq!(figure_of(1, "garrison"), Some(Fixed::new(100_000, 5).unwrap()), "the required garrison in hundred-thousandths");
    assert_eq!(figure_of(1, "required-manpower"), Some(Fixed::from(1_000_i64)));
    assert_eq!(figure_of(1, "assigned-manpower"), Some(Fixed::from(500_i64)), "the state's assigned manpower is the sum of its rows");
    assert_eq!(figure_of(2, "assigned-manpower"), Some(Fixed::from(0_i64)), "a state without assignment rows has none assigned");
    assert_eq!(figure_of(1, "garrison-strength"), Some(Fixed::new(1_000_000, 5).unwrap()), "strength is a fraction of the whole, shown in percent");
    assert!(why(cell(at, "state#5", "garrison-strength")).is_some_and(|why| why.contains("operands")), "a strength the derivation could not give is not recorded");
    assert!(why(cell(at, "state#3", "garrison")).is_some_and(|why| why.contains("no garrison row")), "a state without a garrison row has no garrison, never zero");
    let (speed, compliance_speed) = speeds(6, 7);
    assert_eq!(figure_of(6, "resistance-speed"), Some(Fixed::new(i128::from(speed), 5).unwrap()), "the daily change in percentage points");
    assert_eq!(figure_of(6, "compliance-speed"), Some(Fixed::new(i128::from(compliance_speed), 5).unwrap()));
    assert_eq!(text(cell(at, "state#1", "occupied")).map(|t| t.0), Some(tag(owner_of(1))), "the occupied country the resistance acts for");
    let occupier = occupier_of(1, 7);
    assert_eq!(text(cell(at, "state#1", "occupier-key")).map(|t| t.0), Some(format!("{}#{occupier}", tag(occupier))), "the occupier's key at the hour, for the filter");
}

#[test]
fn occupied_states_are_keyed_by_state_a_function_of_the_recording_and_pinned() {
    let registration = Registration::Chain(&crate::occupied_states::DATASET);
    assert_eq!(stored(registration, Variant { ids: 7000, ..ORDINARY }), stored(registration, ORDINARY), "countries are named through their slots, so other ids on the same slots store the same bytes");
    assert_eq!(stored(registration, Variant { alias: true, ..ORDINARY }), stored(registration, ORDINARY), "a controller named through another link of the same slot is the same occupier");
    pinned(registration, 3, "67043 bytes 30a2928092b7ccea9d9fc4f297fb6f749d5c09ae208f0bca20c3610324937315");
}

#[test]
fn the_occupied_states_table_sorts_by_resistance_and_shows_owner_and_occupier_with_their_flags() {
    let view: &View = &crate::occupied_states_table::TABLE;
    let Program::Stamped(views::Stamped::Table(program)) = view.program else { panic!("occupied states is a table") };
    let state = states_hours(&campaign(ORDINARY)).remove(&7).unwrap();
    let model = program(&view.options(Vec::new()).unwrap(), &state, &dataset::rows::population(&state), &views::Beside::NONE, 7).unwrap();
    let columns: Vec<&str> = model.columns().iter().map(|c| &*c.key).collect();
    assert_eq!(columns[1..], ["item", "owner", "resistance", "compliance", "law", "occupier", "garrison"], "the state, its owner, resistance, compliance, occupation law, its occupier and garrison");
    let resistance = model.column("resistance").unwrap();
    assert_eq!(model.spec().sort, Some((u16::try_from(resistance).unwrap(), widget_core::Direction::Descending)), "the most resisted state first");
    assert_eq!(model.len(), 12);
    assert!(model.spec().warnings.iter().any(|w| w.contains("1 occupied state is not shown")), "the table says a state is missing: {:?}", model.spec().warnings);
    let row = model.rows().position(&RowKey::from("state#6")).unwrap();
    let tips: Vec<&str> = model.rows().info(row).tips.iter().map(|tip| &*tip.label).collect();
    assert_eq!(tips, ["Resistance speed", "Compliance speed", "Required manpower", "Assigned manpower", "Garrison strength", "Occupied country"], "the old hover's readings, in its order");
    let filtered = |tag: &str, role: &str| {
        let given = [("countries".to_owned(), OptionValue::Countries(vec![Arc::from(tag)])), ("role".to_owned(), OptionValue::Choice(Arc::from(role)))];
        let model = program(&view.options(given).unwrap(), &state, &dataset::rows::population(&state), &views::Beside::NONE, 7).unwrap();
        let mut keys: Vec<String> = (0..model.len()).map(|row| model.rows().key(row).as_str().to_owned()).collect();
        keys.sort_unstable();
        keys
    };
    assert_eq!(filtered(&tag(0), "occupier"), ["state#12", "state#4", "state#8"], "by default the chosen countries are matched as the occupier");
    assert_eq!(filtered(&tag(6), "occupied"), ["state#12", "state#3", "state#6", "state#9"], "or as the occupied country");
    assert_eq!(view.options(Vec::new()).unwrap().choice("role"), "occupier", "the old default role");
}

