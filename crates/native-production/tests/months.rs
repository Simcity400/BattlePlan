use std::collections::BTreeMap;
use std::sync::Arc;

use bake::testing::{Dark, Held};
use dataset::level::LEVELS;
use dataset::stream::Reading;
use dataset::stream_out::SeriesOut;
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Facts, Registration, State};
use native_production::months::{self, ABSENT, CONVERTED, DATASET, MONTHS, NEW, REFIT, REPAIR, UNRECORDED};
use native_production::months_view::{DOCKYARD_MONTHS, FACTORY_MONTHS};
use replay_data::rows::{
    CountryLinkRow, DockyardRepairRateRow, EquipmentDomain, OutputPurpose, ProductionCountryTotalRow, ProductionCoverageRow, ProductionTotalRow, Recorded, TableId, TagNameRow,
    VariantDefinitionRow,
};
use timeline::Span;
use views::series::part_key;
use views::{Beside, OptionValue, Program, Side, Slice, View, Window};
use widget_core::model::{Cell, Column, Paint, RowKey, Table};
use widget_core::{Reason, TextValue};

const KRR: u32 = 100;
const MNN: u32 = 101;
const SKIFF: u64 = 2001;
const FIGHTER: u64 = 2002;
const UNDEFINED: u64 = 2003;
const RAFT: u64 = 2004;
const BARGE: u64 = 2005;
const FEB: i32 = 744;
const MAR: i32 = 1416;
const DARK_HOUR: i32 = 739;
const RESTART: i32 = 748;
const LOST_RATE: i32 = 746;
const UNRESOLVED_FROM: i32 = 750;
const CUTS: [i32; 2] = [741, 1410];

fn variant(id: u64, domain: EquipmentDomain) -> VariantDefinitionRow {
    VariantDefinitionRow { id, equipment_token: 7, archetype_token: 7, creator_link: KRR, classifier_flags: domain.flags(), ..Default::default() }
}

fn line(country: u32, variant: u64, purpose: OutputPurpose, spent: i64) -> ProductionTotalRow {
    ProductionTotalRow { country, variant, purpose: purpose.raw(), spent: Recorded::Value(spent), ..Default::default() }
}

fn counted(h: i32) -> i64 {
    if (RESTART..FEB + 100).contains(&h) { i64::from(h - RESTART + 1) * 1_000 } else { i64::from(h + 1) * 1_000 }
}

fn campaign() -> Campaign {
    campaign_with(None)
}

fn campaign_with(unread_lines: Option<bool>) -> Campaign {
    campaign_of(unread_lines, None)
}

fn campaign_of(unread_lines: Option<bool>, second_total_first: Option<bool>) -> Campaign {
    let recording = recording(2, |s, ordinal| {
        let h = ordinal as i32;
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR), holder("MNN", 1, 1, MNN)]);
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }]);
        snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: KRR, canonical_slot: 0 }, CountryLinkRow { id: MNN, canonical_slot: 1 }]);
        let mut definitions = vec![variant(SKIFF, EquipmentDomain::Naval), variant(FIGHTER, EquipmentDomain::Air)];
        if unread_lines.is_some() {
            definitions.extend([variant(RAFT, EquipmentDomain::Naval), variant(BARGE, EquipmentDomain::Naval)]);
        }
        snapshot(s, TableId::VariantDefinitions, &definitions);
        if h != DARK_HOUR {
            let mut totals = vec![
                line(KRR, SKIFF, OutputPurpose::New, counted(h)),
                line(KRR, SKIFF, OutputPurpose::Refit, 50_000),
                line(KRR, FIGHTER, OutputPurpose::New, 2 * counted(h)),
                line(KRR, FIGHTER, OutputPurpose::Converted, counted(h) / 2),
                line(MNN, SKIFF, OutputPurpose::New, 7_000),
            ];
            if h >= UNRESOLVED_FROM {
                totals.push(line(KRR, UNDEFINED, OutputPurpose::Refit, i64::from(h - UNRESOLVED_FROM + 1) * 10));
            }
            if let Some(barge_first) = unread_lines {
                let unread = |variant: u64, reason: u8| {
                    let spent = if h < LOST_RATE - 1 { Recorded::Value(0) } else { Recorded::NotRecorded };
                    ProductionTotalRow { spent, spent_reason: reason, ..line(KRR, variant, OutputPurpose::Refit, 0) }
                };
                let (early, late) = if barge_first { (BARGE, RAFT) } else { (RAFT, BARGE) };
                for (variant, from) in [(early, DARK_HOUR + 2), (late, DARK_HOUR + 3)] {
                    if h >= from {
                        totals.push(unread(variant, if variant == RAFT { ProductionTotalRow::LOST_OUTPUT } else { ProductionTotalRow::MISSED_PUBLICATION }));
                    }
                }
            }
            snapshot(s, TableId::ProductionTotals, &totals);
        }
        snapshot(s, TableId::ProductionCountryTotals, &[ProductionCountryTotalRow { country: KRR, spent: Recorded::Value(1), ..Default::default() }]);
        let since = if (RESTART..FEB + 100).contains(&h) { RESTART } else { 0 };
        snapshot(s, TableId::ProductionCoverage, &[ProductionCoverageRow { country: ProductionCoverageRow::RUN, source: ProductionCoverageRow::LINES, observation_since: Some(since), ..Default::default() }]);
        let mut rates = if h == LOST_RATE { Vec::new() } else { vec![DockyardRepairRateRow { country: KRR, part: DockyardRepairRateRow::TOTAL, rate: Recorded::Value(240_000), ..Default::default() }] };
        if let Some(second_first) = second_total_first
            && h != LOST_RATE
        {
            let second = DockyardRepairRateRow { country: KRR, part: DockyardRepairRateRow::TOTAL, design: 9, rate: Recorded::Value(480_000), ..Default::default() };
            match (h < 700, second_first) {
                (true, true) => rates = vec![second],
                (true, false) => {}
                (false, _) => rates.push(second),
            }
        }
        snapshot(s, TableId::DockyardRepairRates, &rates);
    });
    Campaign { recording, stretches: vec![(0, 735, 752), (0, 1405, 1420)], span: Span::new(735, 1420).unwrap(), facts: Facts::default(), witnessed: BTreeMap::new() }
}

fn instance(scope: &str) -> dataset::Instance {
    MONTHS.instance(MONTHS.params(vec![("scope", scope)]).unwrap())
}

fn missing(held: &Held, says: &str) -> bool {
    matches!(held, Held::Missing(why) if why.contains(says))
}

#[test]
fn a_months_spending_runs_from_the_months_first_hour_by_purpose_and_names_what_it_cannot_know() {
    assert_eq!((months::month_of(0), months::month_of(FEB - 1), months::month_of(FEB), months::month_of(MAR)), ((-60_000, 0), (-60_000, 0), (-59_999, i64::from(FEB)), (-59_998, i64::from(MAR))));

    let campaign = campaign();
    let dock = bake::testing::series(&campaign, Registration::Stream(&DATASET), &instance("dockyards"));
    let key = |part| part_key(0, part);

    assert_eq!(dock.at(738, key(NEW)), Held::Value(739_000), "the month began when the recording began counting, so January's spending is the recorded total");
    assert_eq!(dock.at(738, key(REFIT)), Held::Value(50_000));
    assert_eq!(dock.at(740, key(REPAIR)), Held::Value(60_000), "six hours of a 240000 daily rate from the stretch's first hour, a twenty-fourth of it each hour");
    assert!(matches!(dock.dark(DARK_HOUR), Some(Dark::Blind(_))), "an hour whose totals are not complete is dark");
    assert_eq!(dock.at(FEB - 1, key(NEW)), Held::Value(744_000), "after a dark hour the month's running total comes back from the cumulative totals");

    assert_eq!(dock.at(FEB, key(NEW)), Held::Value(1_000), "February starts again from the last hour of January");
    assert_eq!(dock.at(FEB, key(REFIT)), Held::Value(0), "nothing refitted this month");
    assert_eq!(dock.at(FEB, key(REPAIR)), Held::Value(10_000), "repairs start again with the month");
    assert_eq!(dock.at(FEB + 1, key(NEW)), Held::Value(2_000));
    assert!(missing(&dock.at(LOST_RATE, key(REPAIR)), "Repair spending was not recorded"), "{:?}", dock.at(LOST_RATE, key(REPAIR)));
    assert!(missing(&dock.at(752, key(REPAIR)), "Repair spending was not recorded"), "a lost hour leaves repairs not recorded for the rest of the month");
    assert_eq!(dock.at(RESTART, key(NEW)), Held::Value(1_000), "counting restarted inside the month, so the month counts from the restart");
    assert!(missing(&dock.at(UNRESOLVED_FROM, key(REFIT)), "equipment kinds"), "a design of unknown kind that spent on refits leaves this month's refits unknown: {:?}", dock.at(UNRESOLVED_FROM, key(REFIT)));
    assert_eq!(dock.at(UNRESOLVED_FROM, key(NEW)), Held::Value(3_000), "other purposes stay known");
    assert!(missing(&dock.at(FEB, part_key(1, NEW)), "Spending was not recorded"), "a country with no country totals row is not recorded");
    assert_eq!(dock.at(FEB, key(CONVERTED)), Held::Absent, "a purpose with no spending row is absent, never zero");
    assert_eq!(dock.at(FEB, key(UNRECORDED)), Held::Absent);

    assert!(missing(&dock.at(1410, key(NEW)), "began before this stretch"), "February began before the stretch while the recording was counting: {:?}", dock.at(1410, key(NEW)));
    assert_eq!(dock.at(MAR, key(NEW)), Held::Value(1_000), "March is counted from the last hour of February, read inside the stretch");
    assert_eq!(dock.at(1410, key(REPAIR)), Held::Value(60_000), "repairs are counted from the stretch's first hour");

    let air = bake::testing::series(&campaign, Registration::Stream(&DATASET), &instance("air"));
    assert_eq!(air.at(FEB + 2, key(NEW)), Held::Value(6_000), "air takes the fighter only");
    assert_eq!(air.at(FEB + 2, key(CONVERTED)), Held::Value(1_500));
    assert_eq!(air.at(FEB + 2, key(REPAIR)), Held::Absent, "repairs are a dockyard part");
    let land = bake::testing::series(&campaign, Registration::Stream(&DATASET), &instance("land"));
    assert_eq!(land.keys(751).keys().copied().collect::<Vec<u64>>(), [key(REFIT)], "land holds only the refit part a design of unknown kind leaves unknown");
}

#[test]
fn a_months_spending_names_the_same_reason_for_two_unread_lines_of_one_part_whichever_order_storage_holds_them() {
    let refit = |barge_first: bool| bake::testing::series(&campaign_with(Some(barge_first)), Registration::Stream(&DATASET), &instance("dockyards"));
    let (raft_first, barge_first) = (refit(false), refit(true));
    let key = part_key(0, REFIT);
    assert!(matches!(raft_first.at(LOST_RATE, key), Held::Missing(_)), "two unread refit lines leave the refit part not recorded: {:?}", raft_first.at(LOST_RATE, key));
    for hour in DARK_HOUR + 1..=752 {
        assert_eq!(raft_first.at(hour, key), barge_first.at(hour, key), "hour {hour}: the same lines stored in another order name another reason");
    }
}

#[test]
fn a_months_repairs_take_a_countrys_total_from_its_lowest_keyed_total_row_whichever_storage_holds_first() {
    let dock = |second_first: bool| bake::testing::series(&campaign_of(None, Some(second_first)), Registration::Stream(&DATASET), &instance("dockyards"));
    let (total_first, second_first) = (dock(false), dock(true));
    let key = part_key(0, REPAIR);
    for hour in 735..=752 {
        assert_eq!(total_first.at(hour, key), second_first.at(hour, key), "hour {hour}: the same total rows stored in another order repair otherwise");
    }
    assert_eq!(total_first.at(740, key), Held::Value(60_000), "the format's own total row, the lowest key, gives the rate");
}

#[test]
fn production_spending_months_holds_the_bakes_property_and_its_pins() {
    let campaign = campaign();
    let registration = Registration::Stream(&DATASET);
    for (scope, digest) in [("dockyards", "6845 bytes ef2dc19639f8d09b896f0d9672161a14a77cb9f51905800d710e810bf6e71997"), ("air", "6098 bytes 38d936b821e7355a483a921e886b6daf7e0fae0a03e0597e087fe24f64509a2b")] {
        let instance = instance(scope);
        bake::testing::check_dataset(&campaign, registration, &instance, &CUTS).unwrap();
        bake::carried::check_dataset(&campaign, registration, &instance, &CUTS).unwrap();
        bake::shapes::property(&campaign, registration, &instance, 16).unwrap();
        bake::testing::assert_pin(&campaign, registration, &instance, &CUTS, 1, digest);
    }
}

struct Hours {
    chunks: Vec<Span>,
    hours: Vec<(i32, Vec<u8>)>,
    levels: [Vec<(i32, Vec<u8>)>; LEVELS.len()],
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
        let span = dataset::level::level_span(self.chunks[0], LEVELS[level]);
        let shows = through.min(span.last());
        self.levels[level].iter().filter(|(at, _)| (from..=shows).contains(at)).for_each(|(at, bytes)| each(*at, bytes));
        Ok(shows)
    }
}

fn country_labels() -> Arc<State> {
    let known = |text: &str| TextValue::from_option(Some(text), Reason::new("not recorded").unwrap());
    let mut t = Table::new(dataset::countries::COUNTRIES.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    t.push(RowKey::from("KRR#0"), vec![Cell::Text(known("Korr Republic")), Cell::Paint(Paint::Series(0)), Cell::Art(dataset::art::flag(["KRR"], "KRR")), Cell::Text(known("KRR"))]).unwrap();
    Arc::new(State::new(t))
}

fn slice() -> Slice {
    let mut out = SeriesOut::new(ABSENT);
    let hours: Vec<(i32, Vec<u8>)> = (0..=10)
        .map(|hour| {
            out.begin(hour);
            out.lit();
            for part in [NEW, REFIT, REPAIR, UNRECORDED, CONVERTED] {
                out.set(part_key(0, part), Reading::Value(i64::from(hour) * 100_000 + i64::from(part)));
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
    let chunk = Span::new(0, 10).unwrap();
    let levels = dataset::level::build(chunk, &hours).unwrap();
    let mut source = Hours { chunks: vec![chunk], hours, levels };
    let mut read = dataset::chart_read::read(&mut source, None, 0, 10, 0).unwrap();
    let gains: Vec<(i32, views::Gain)> = std::mem::take(&mut read.gains)
        .into_iter()
        .map(|g| {
            let at = match &g {
                dataset::chart_read::Gain::Hour { hour, .. } => *hour,
                dataset::chart_read::Gain::Closed { bucket } => i32::try_from(*bucket + 1).unwrap_or(i32::MAX),
            };
            (at, views::Gain::Series(g))
        })
        .collect();
    Slice { window: Window::new(views::Base::Series(Box::new(read)), 0, 10, gains), through: 10 }
}

fn named_parts(view: &'static View, pairs: Vec<(String, OptionValue)>) -> Vec<String> {
    let Program::TimeChart(stepping) = view.program else { panic!("{} is a time chart", view.id()) };
    let sides = [Side::Read(Arc::new(dataset::testing::holders_of(&country_labels(), 0)))];
    let beside = Beside::new(view.beside(), &sides);
    let options = view.options(pairs).unwrap();
    let model = (stepping.project)(&options, &slice(), &beside, 10).unwrap();
    model.keys().map(|k| model.name(k).and_then(TextValue::text).map(|t| t.as_str().to_owned()).unwrap_or_default()).collect()
}

#[test]
fn the_months_views_are_stepped_stacked_charts_of_one_countrys_parts() {
    for (view, kind) in [(&DOCKYARD_MONTHS, "dockyard-spending"), (&FACTORY_MONTHS, "military-factory-spending")] {
        assert_eq!((view.kind, view.view, view.group, view.label), (kind, "months", "Economy", "Over Time"));
        assert_eq!(view.hosted(), Ok(()));
    }
    assert_eq!((DOCKYARD_MONTHS.title, FACTORY_MONTHS.title), ("Dockyard Spending", "Military Factory Spending"));
    let options = |view: &'static View, pairs: Vec<(String, OptionValue)>| view.options(pairs).unwrap();
    assert_eq!(DOCKYARD_MONTHS.sources(&options(&DOCKYARD_MONTHS, Vec::new())).unwrap()[0].to_string(), "production.spending-months?scope=dockyards");
    assert_eq!(FACTORY_MONTHS.sources(&options(&FACTORY_MONTHS, vec![("equipment".to_owned(), OptionValue::Choice(Arc::from("land")))])).unwrap()[0].to_string(), "production.spending-months?scope=land");

    let Program::TimeChart(stepping) = DOCKYARD_MONTHS.program else { panic!("a time chart") };
    let sides = [Side::Read(Arc::new(dataset::testing::holders_of(&country_labels(), 0)))];
    let beside = Beside::new(DOCKYARD_MONTHS.beside(), &sides);
    assert!((stepping.project)(&options(&DOCKYARD_MONTHS, Vec::new()), &slice(), &beside, 10).is_err(), "a country must be chosen");

    let krr = || vec![("country".to_owned(), OptionValue::Country(Some(Arc::from("KRR"))))];
    let model = (stepping.project)(&options(&DOCKYARD_MONTHS, krr()), &slice(), &beside, 10).unwrap();
    assert_eq!((model.spec().form, model.spec().area, model.spec().months), (widget_time_chart::Form::Stacked, false, Some(widget_time_chart::Months { fold: true, yearly: true })), "spending is month columns, By Year by default, never an area");
    let monthly = vec![("country".to_owned(), OptionValue::Country(Some(Arc::from("KRR")))), ("columns".to_owned(), OptionValue::Choice(Arc::from("month"))), ("time".to_owned(), OptionValue::Choice(Arc::from("true")))];
    assert_eq!((stepping.project)(&options(&DOCKYARD_MONTHS, monthly), &slice(), &beside, 10).unwrap().spec().months, Some(widget_time_chart::Months { fold: false, yearly: false }));
    assert_eq!(FACTORY_MONTHS.measure().map(|m| m.name), Some("equipment"), "Air and Land are the factory widget's measure");
    assert_eq!(named_parts(&DOCKYARD_MONTHS, krr()), ["New", "Refits", "Repairs", "Purpose not recorded", "Converted"]);
    assert_eq!(named_parts(&FACTORY_MONTHS, krr()), ["New", "Refits", "Purpose not recorded", "Converted"], "the factory view draws no repairs");
}
