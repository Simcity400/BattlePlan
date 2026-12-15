use std::collections::BTreeMap;
use std::sync::Arc;

use dataset_fixtures::{Dark, Held};
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Facts, Registration, State};
use game_model::calendar::{month_index, month_last_hour};
use native_production::month_totals::{self, MONTH_TOTALS};
use native_production::months::{self, CONVERTED, DATASET, MONTHS, NEW, REFIT, REPAIR, UNRECORDED};
use native_production::months_view::{DOCKYARD_MONTHS, FACTORY_MONTHS};
use replay_data::rows::{
    CampaignRow, CountryLinkRow, DockyardRepairRateRow, EquipmentDomain, OutputPurpose, ProductionCountryTotalRow, ProductionCoverageRow, ProductionTotalRow, Recorded, TableId, TagNameRow,
    VariantDefinitionRow,
};
use timeline::Span;
use views::series::part_key;
use views::{Beside, OptionValue, Program, Side, Slice, View, Window};
use widget_data::model::{Cell, Column, Paint, RowKey, Table};
use widget_data::{Reason, TextValue};

const KRR: u32 = 100;
const MNN: u32 = 101;
const SKIFF: u64 = 2001;
const FIGHTER: u64 = 2002;
const UNDEFINED: u64 = 2003;
const RAFT: u64 = 2004;
const BARGE: u64 = 2005;
const TANK: u64 = 2006;
const FEB: i32 = 744;
const MAR: i32 = 1416;
const DARK_HOUR: i32 = 739;
const RESTART: i32 = 748;
const LOST_RATE: i32 = 746;
const UNRESOLVED_FROM: i32 = 750;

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
    let dock = dataset_fixtures::series(&campaign, Registration::Stream(&DATASET), &instance("dockyards"));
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

    assert!(missing(&dock.at(1410, key(NEW)), "began before this history"), "February began before the stretch while the recording was counting: {:?}", dock.at(1410, key(NEW)));
    assert_eq!(dock.at(MAR, key(NEW)), Held::Value(1_000), "March is counted from the last hour of February, read inside the stretch");
    assert_eq!(dock.at(1410, key(REPAIR)), Held::Value(60_000), "repairs are counted from the stretch's first hour");

    let air = dataset_fixtures::series(&campaign, Registration::Stream(&DATASET), &instance("air"));
    assert_eq!(air.at(FEB + 2, key(NEW)), Held::Value(6_000), "air takes the fighter only");
    assert_eq!(air.at(FEB + 2, key(CONVERTED)), Held::Value(1_500));
    assert_eq!(air.at(FEB + 2, key(REPAIR)), Held::Absent, "repairs are a dockyard part");
    let land = dataset_fixtures::series(&campaign, Registration::Stream(&DATASET), &instance("land"));
    assert_eq!(land.keys(751).keys().copied().collect::<Vec<u64>>(), [key(REFIT)], "land holds only the refit part a design of unknown kind leaves unknown");
}

#[test]
fn a_months_spending_names_the_same_reason_for_two_unread_lines_of_one_part_whichever_order_storage_holds_them() {
    let refit = |barge_first: bool| dataset_fixtures::series(&campaign_with(Some(barge_first)), Registration::Stream(&DATASET), &instance("dockyards"));
    let (raft_first, barge_first) = (refit(false), refit(true));
    let key = part_key(0, REFIT);
    assert!(matches!(raft_first.at(LOST_RATE, key), Held::Missing(_)), "two unread refit lines leave the refit part not recorded: {:?}", raft_first.at(LOST_RATE, key));
    for hour in DARK_HOUR + 1..=752 {
        assert_eq!(raft_first.at(hour, key), barge_first.at(hour, key), "hour {hour}: the same lines stored in another order name another reason");
    }
}

#[test]
fn a_months_repairs_take_a_countrys_total_from_its_lowest_keyed_total_row_whichever_storage_holds_first() {
    let dock = |second_first: bool| dataset_fixtures::series(&campaign_of(None, Some(second_first)), Registration::Stream(&DATASET), &instance("dockyards"));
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
    for scope in ["dockyards", "air"] {
        let instance = instance(scope);
        dataset_fixtures::shapes::property(&campaign, registration, &instance, 16).unwrap();
    }
}

fn country_labels() -> Arc<State> {
    let known = |text: &str| TextValue::from_option(Some(text), Reason::new("not recorded").unwrap());
    let mut t = Table::new(dataset::countries::COUNTRIES.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    t.push(RowKey::from("KRR#0"), vec![Cell::Text(known("Korr Republic")), Cell::Paint(Paint::Series(0)), Cell::Art(dataset::art::flag(["KRR"], "KRR")), Cell::Text(known("KRR"))]).unwrap();
    Arc::new(State::new(t))
}

const JAN_LAST: i32 = FEB - 1;
const FEB_LAST: i32 = MAR - 1;
const APR: i32 = 2160;
const TOTALS_DARK: i32 = 1000;
const TOTALS_STRETCHES: [(u32, i32, i32); 2] = [(0, 735, 1430), (0, 2170, 2190)];

struct Started(i32);

impl dataset::definitions::DefinitionSource for Started {
    fn idea(&self, _: &str) -> Result<Option<dataset::definitions::Idea>, String> {
        Ok(None)
    }

    fn idea_category(&self, _: &str) -> Result<Option<String>, String> {
        Ok(None)
    }

    fn decision(&self, _: &str) -> Result<Option<dataset::definitions::Decision>, String> {
        Ok(None)
    }

    fn focus(&self, _: &str) -> Result<Option<dataset::definitions::Focus>, String> {
        Ok(None)
    }

    fn faction_template(&self, _: &str, _: &mut dataset::definitions::TokenOf<'_>) -> Result<Option<String>, String> {
        Ok(None)
    }

    fn faction_goal(&self, _: &str, _: &mut dataset::definitions::TokenOf<'_>) -> Result<Option<dataset::definitions::Goal>, String> {
        Ok(None)
    }

    fn leader_trait(&self, _: u32) -> Result<Option<dataset::definitions::LeaderTrait>, String> {
        Ok(None)
    }

    fn operation(&self, _: &str) -> Result<Option<dataset::definitions::Operation>, String> {
        Ok(None)
    }

    fn game_start(&self) -> Result<i32, String> {
        Ok(self.0)
    }

    fn digest(&self, hash: &mut dataset::definitions::Hasher) {
        hash.update(&self.0.to_le_bytes());
    }
}

fn started_at(hour: i32) -> dataset::definitions::Definitions {
    dataset::definitions::Definitions::with_source(Arc::new(Started(hour)))
}

fn totals_campaign() -> Campaign {
    totals_campaign_counting_from(0)
}

fn totals_campaign_counting_from(since: i32) -> Campaign {
    totals_campaign_started(since, None)
}

fn totals_campaign_started(since: i32, start: Option<i32>) -> Campaign {
    totals_campaign_read(since, start.map(|start| move |_: i32| Some(Some(start))), false)
}

fn totals_campaign_read(since: i32, campaign_row: Option<impl Fn(i32) -> Option<Option<i32>>>, quiet: bool) -> Campaign {
    let recording = recording(4, |s, ordinal| {
        let h = ordinal as i32;
        match campaign_row.as_ref().map(|row| row(h)) {
            Some(Some(start)) => snapshot(s, TableId::Campaign, &[CampaignRow { id: b"campaign".to_vec(), start: start.into() }]),
            Some(None) => snapshot::<CampaignRow>(s, TableId::Campaign, &[]),
            None => {}
        }
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR), holder("MNN", 1, 1, MNN)]);
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }]);
        snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: KRR, canonical_slot: 0 }, CountryLinkRow { id: MNN, canonical_slot: 1 }]);
        snapshot(s, TableId::VariantDefinitions, &[variant(SKIFF, EquipmentDomain::Naval), variant(FIGHTER, EquipmentDomain::Air), variant(TANK, EquipmentDomain::Land)]);
        if h != TOTALS_DARK {
            let spent = if quiet { 1_000 } else { i64::from(h + 1) * 1_000 };
            snapshot(s, TableId::ProductionTotals, &[line(KRR, SKIFF, OutputPurpose::New, spent), line(KRR, FIGHTER, OutputPurpose::New, 2 * spent), line(KRR, TANK, OutputPurpose::New, 3 * spent)]);
        }
        snapshot(s, TableId::ProductionCountryTotals, &[ProductionCountryTotalRow { country: KRR, spent: Recorded::Value(1), ..Default::default() }]);
        snapshot(s, TableId::ProductionCoverage, &[ProductionCoverageRow { country: ProductionCoverageRow::RUN, source: ProductionCoverageRow::LINES, observation_since: Some(since), ..Default::default() }]);
        snapshot(s, TableId::DockyardRepairRates, &[DockyardRepairRateRow { country: KRR, part: DockyardRepairRateRow::TOTAL, rate: Recorded::Value(if quiet { 0 } else { 240_000 }), ..Default::default() }]);
    });
    Campaign { recording, stretches: TOTALS_STRETCHES.to_vec(), span: Span::new(735, 2190).unwrap(), facts: Facts::default(), witnessed: BTreeMap::new() }
}

fn totals_instance(scope: &str) -> dataset::Instance {
    MONTH_TOTALS.instance(MONTH_TOTALS.params(vec![("scope", scope)]).unwrap())
}

fn amount(state: &State, key: &str) -> Option<widget_data::Value> {
    let at = state.table.column("amount")?;
    state.table.row(&RowKey::new(key.to_owned()))?.cells[at].value().cloned()
}

fn ic(state: &State, key: &str) -> Option<i128> {
    let exact = amount(state, key)?.exact()?;
    Some(exact.units() * 10i128.pow(u32::from(5 - exact.scale())))
}

fn unknown(state: &State, key: &str) -> Option<String> {
    match amount(state, key)? {
        widget_data::Value::NotRecorded(why) => Some(why.as_str().to_owned()),
        _ => None,
    }
}

#[test]
fn spending_month_totals_keep_each_closed_month_at_its_last_hour_and_name_a_month_they_cannot_know() {
    let campaign = totals_campaign();
    let (jan, feb, mar, apr) = (month_index(0), month_index(FEB), month_index(MAR), month_index(APR));
    assert_eq!((month_last_hour(jan), month_last_hour(feb)), (JAN_LAST, FEB_LAST));
    let states = dataset_fixtures::states(&campaign, Registration::Chain(&month_totals::DATASET), &totals_instance("dockyards"));
    let running = dataset_fixtures::series(&campaign, Registration::Stream(&DATASET), &instance("dockyards"));
    let key = |part| part_key(0, part);

    let closed = &states[&1420];
    assert_eq!(closed.missing, None);
    assert_eq!(running.at(FEB_LAST, key(NEW)), Held::Value(672_000));
    assert_eq!(ic(closed, &format!("s0/m{feb}/new")), Some(672_000), "a closed month's total is the running value at its last hour");
    assert_eq!(running.at(FEB_LAST, key(REPAIR)), Held::Value(6_720_000));
    assert_eq!(ic(closed, &format!("s0/m{feb}/repair")), Some(6_720_000), "repairs close with the month too");
    assert_eq!(ic(closed, &format!("s0/m{feb}/")), Some(0), "the whole month is recorded, so a part with no row spent nothing");
    assert_eq!(ic(closed, &format!("s1/m{feb}/")), Some(0), "a held country that spent nothing has its month, never a gap");
    assert_eq!(amount(closed, &format!("s0/m{feb}/refit")), None, "a part with no spending has no row");
    assert!(states[&TOTALS_DARK].missing.is_some(), "an hour whose totals are not complete is refused");
    assert_eq!(ic(&states[&FEB_LAST], &format!("s0/m{feb}/new")), Some(672_000), "a dark hour inside the month leaves its total exact");

    let partial = |value: Option<widget_data::Value>| match value {
        Some(widget_data::Value::Partial { value, reason, bound: widget_data::Bound::AtLeast }) => Some((value.units() * 10i128.pow(u32::from(5 - value.scale())), reason.as_str().to_owned())),
        _ => None,
    };
    for since in [0, 735] {
        let campaign = totals_campaign_counting_from(since);
        let states = dataset_fixtures::states(&campaign, Registration::Chain(&month_totals::DATASET), &totals_instance("dockyards"));
        let running = dataset_fixtures::series(&campaign, Registration::Stream(&DATASET), &instance("dockyards"));
        let first = &states[&1420];
        let (whole, said) = partial(amount(first, &format!("s0/m{jan}/"))).unwrap_or_else(|| panic!("counting from {since}: the recording's first month is counted from its first hour, never a gap: {:?}", amount(first, &format!("s0/m{jan}/"))));
        assert_eq!(whole, 0);
        assert!(said.starts_with("From ") && !said.contains("not known"), "the first month names where the recording began: {said}");
        let Held::Value(counted) = running.at(JAN_LAST, key(NEW)) else { panic!("January's spending is counted") };
        assert_eq!(partial(amount(first, &format!("s0/m{jan}/new"))).map(|(v, _)| v), Some(i128::from(counted)), "the first month holds what the recording counted, as at least");
        assert!(partial(amount(first, &format!("s0/m{jan}/repair"))).is_some(), "repairs counted from the first hour are at least too");
        assert!(unknown(&states[&2175], &format!("s0/m{apr}/")).is_some_and(|why| why.contains("after the month began")), "a stretch after a gap, with recorded hours on both sides, keeps its month not recorded");
    }

    for since in [0, 735] {
        let campaign = Campaign { facts: Facts { definitions: Arc::new(started_at(735)), ..Facts::default() }, ..totals_campaign_counting_from(since) };
        let states = dataset_fixtures::states(&campaign, Registration::Chain(&month_totals::DATASET), &totals_instance("dockyards"));
        let running = dataset_fixtures::series(&campaign, Registration::Stream(&DATASET), &instance("dockyards"));
        let first = &states[&1420];
        assert_eq!(ic(first, &format!("s0/m{jan}/")), Some(0), "counting from {since}: a recording that began at NGame.START_DATE missed no hour of its first month, so the month is whole: {:?}", amount(first, &format!("s0/m{jan}/")));
        let Held::Value(counted) = running.at(JAN_LAST, key(NEW)) else { panic!("January's spending is counted") };
        assert_eq!(ic(first, &format!("s0/m{jan}/new")), Some(i128::from(counted)), "and its parts are exact");
        assert_eq!(ic(first, &format!("s1/m{jan}/")), Some(0), "a country that spent nothing in it spent nothing");
        assert!(unknown(&states[&2175], &format!("s0/m{apr}/")).is_some_and(|why| why.contains("after the month began")), "a stretch after a gap still cannot vouch for its month");
    }

    for define in [None, Some(0)] {
        let facts = Facts { definitions: Arc::new(define.map_or_else(dataset::definitions::Definitions::default, started_at)), ..Facts::default() };
        let campaign = Campaign { facts, ..totals_campaign_started(735, Some(735)) };
        let states = dataset_fixtures::states(&campaign, Registration::Chain(&month_totals::DATASET), &totals_instance("dockyards"));
        assert_eq!(ic(&states[&1420], &format!("s0/m{jan}/")), Some(0), "define {define:?}: a recording that began at the campaign's own start date, a bookmark after NGame.START_DATE, missed no hour of its first month: {:?}", amount(&states[&1420], &format!("s0/m{jan}/")));
    }
    let facts = Facts { definitions: Arc::new(started_at(735)), ..Facts::default() };
    let campaign = Campaign { facts, ..totals_campaign_started(735, Some(0)) };
    let states = dataset_fixtures::states(&campaign, Registration::Chain(&month_totals::DATASET), &totals_instance("dockyards"));
    assert!(partial(amount(&states[&1420], &format!("s0/m{jan}/"))).is_some(), "a campaign the game says began before the recording leaves the first month counted from the recording's first hour, whatever the define says");

    assert_eq!(ic(closed, &format!("s0/m{mar}/new")), Some(5_000), "the month in progress holds its running value");
    assert_eq!(ic(closed, &format!("s0/m{mar}/repair")), Some(50_000));
    assert_eq!(ic(&states[&1430], &format!("s0/m{mar}/new")), Some(15_000));

    let after = &states[&2175];
    assert!(unknown(after, &format!("s0/m{mar}/")).is_some_and(|why| why.contains("last hour")), "a month whose last hour fell in a gap is not recorded: {:?}", amount(after, &format!("s0/m{mar}/")));
    assert_eq!(amount(after, &format!("s0/m{mar}/new")), None);
    assert!(unknown(after, &format!("s0/m{apr}/")).is_some_and(|why| why.contains("after the month began")));
    assert_eq!(ic(after, &format!("s0/m{feb}/new")), Some(672_000), "a closed month is carried across the gap");

    let air = dataset_fixtures::states(&campaign, Registration::Chain(&month_totals::DATASET), &totals_instance("air"));
    assert_eq!(ic(&air[&1420], &format!("s0/m{feb}/new")), Some(1_344_000), "air takes the fighter only");
    assert_eq!(amount(&air[&1420], &format!("s0/m{feb}/repair")), None, "repairs are a dockyard part");
}

#[test]
fn production_spending_month_totals_holds_the_bakes_property_its_handover_and_its_pins() {
    let campaign = totals_campaign();
    let registration = Registration::Chain(&month_totals::DATASET);
    for scope in ["dockyards", "air"] {
        let instance = totals_instance(scope);
        dataset_fixtures::shapes::property(&campaign, registration, &instance, 16).unwrap();
    }
    let row = |h: i32| match h {
        ..=736 => Some(Some(735)),
        737..=739 => None,
        _ => Some(Some(0)),
    };
    let started = Campaign { stretches: vec![(0, 735, 750)], span: Span::new(735, 750).unwrap(), ..totals_campaign_read(735, Some(row), true) };
    let jan = month_index(0);
    let states = dataset_fixtures::states(&started, registration, &totals_instance("dockyards"));
    assert_eq!(ic(&states[&739], &format!("s0/m{jan}/")), Some(0), "a recording that began at the campaign's own start, read before the Campaign row was gone, missed no hour of its first month: {:?}", amount(&states[&739], &format!("s0/m{jan}/")));
    assert!(
        matches!(amount(&states[&740], &format!("s0/m{jan}/")), Some(widget_data::Value::Partial { .. })),
        "a start that comes back before the recording began counts the first month only from the recording's first hour, at once, while spending and repairs hold still: {:?}",
        amount(&states[&740], &format!("s0/m{jan}/"))
    );
    for scope in ["dockyards", "air"] {
        dataset_fixtures::hands_over(&started, registration, &totals_instance(scope)).unwrap_or_else(|why| panic!("{scope}: {why}"));
    }
}

fn totals_slice(campaign: &Campaign, through: i32) -> Slice {
    let mut read = dataset_fixtures::chart(campaign, Registration::Stream(&DATASET), &instance("dockyards"), 735, through, 0);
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
    Slice { window: Window::new(views::Base::Series(Box::new(read)), 735, through, gains), through }
}

type Chart = widget_data::model::Valid<widget_models::time_chart::TimeChartModel>;

fn bar(model: &Chart, key: &str, at: i32) -> Option<i128> {
    match model.answer(&RowKey::new(key.to_owned()), at) {
        Some(widget_models::time_chart::Answer::At { value, .. } | widget_models::time_chart::Answer::Listed { value, .. }) => value.exact().map(|f| f.units() * 10i128.pow(u32::from(5 - f.scale()))),
        other => panic!("{key} at {at}: {other:?}"),
    }
}

#[test]
fn the_months_views_draw_each_months_spending_total_as_yearly_columns_from_the_month_totals() {
    for (view, kind) in [(&DOCKYARD_MONTHS, "dockyard-spending"), (&FACTORY_MONTHS, "military-factory-spending")] {
        assert_eq!((view.kind, view.view, view.group, view.label), (kind, "months", "Economy", "Over Time"));
        assert_eq!(view.hosted(), Ok(()));
    }
    assert_eq!((DOCKYARD_MONTHS.title, FACTORY_MONTHS.title), ("Dockyard Spending", "Military Factory Spending"));
    let options = |view: &'static View, pairs: Vec<(&str, OptionValue)>| view.options(pairs.into_iter().map(|(k, v)| (k.to_owned(), v))).unwrap();
    let names = |sources: Vec<dataset::Instance>| sources.iter().map(ToString::to_string).collect::<Vec<_>>();
    assert_eq!(names(DOCKYARD_MONTHS.sources(&options(&DOCKYARD_MONTHS, Vec::new())).unwrap()), ["production.spending-months?scope=dockyards", "world.holders", "production.spending-month-totals?scope=dockyards"]);
    let land = vec![("scope", OptionValue::Choice(Arc::from("land")))];
    assert_eq!(names(FACTORY_MONTHS.sources(&options(&FACTORY_MONTHS, land)).unwrap())[2], "production.spending-month-totals?scope=land");
    assert_eq!(FACTORY_MONTHS.measure().map(|m| m.name), Some("scope"), "All, Land and Air are the factory widget's measure, shared with its Parts view");
    assert_eq!(FACTORY_MONTHS.options.iter().find(|o| o.name == "scope").map(|o| o.kind.clone()), native_production::spending_views::FACTORY_PARTS.options.iter().find(|o| o.name == "scope").map(|o| o.kind.clone()), "Over Time and Parts read one scope, so the companion shows the same spending");

    let campaign = totals_campaign();
    let hour = 1420;
    let (jan, feb) = (month_index(0), month_index(FEB));
    let slice = totals_slice(&campaign, hour);
    let table = |scope: &str| Side::Read(Arc::new(dataset_fixtures::states(&campaign, Registration::Chain(&month_totals::DATASET), &totals_instance(scope))[&hour].clone()));
    let holders = Side::Read(Arc::new(dataset::testing::holders_of(&country_labels(), 0)));
    let sides = [holders.clone(), table("dockyards")];
    let beside = Beside::new(DOCKYARD_MONTHS.beside(), &sides);
    let Program::TimeChart(stepping) = DOCKYARD_MONTHS.program else { panic!("a time chart") };
    assert!((stepping.project)(&options(&DOCKYARD_MONTHS, Vec::new()), &slice, &beside, hour).is_err(), "a country must be chosen");

    let krr = || vec![("country", OptionValue::Country(Some(Arc::from("KRR"))))];
    let model = (stepping.project)(&options(&DOCKYARD_MONTHS, krr()), &slice, &beside, hour).unwrap();
    assert_eq!((model.spec().form, model.spec().area, model.spec().months), (widget_models::time_chart::Form::Stacked, false, Some(widget_models::time_chart::Months { fold: true, yearly: true, quiet: None })), "spending is month columns, By Year by default, never an area");
    let keys: Vec<&str> = model.keys().map(RowKey::as_str).collect();
    assert_eq!(keys, ["new", "repair"], "the parts the country spent on, in the dataset's order");
    let named: Vec<Option<&str>> = model.keys().map(|k| model.name(k).and_then(TextValue::text).map(|t| t.as_str())).collect();
    assert_eq!(named, [Some("New"), Some("Repairs")]);
    assert!(model.keys().all(|k| model.paint(k) == Paint::Series(widget_data::series::slot_named(k.as_str()))), "a part takes the slot its key names, so it reads alike for every country whatever it ranks");
    assert_eq!((bar(&model, "new", FEB_LAST), bar(&model, "repair", FEB_LAST)), (Some(672_000), Some(6_720_000)), "February's column is its closing total");
    assert_eq!(bar(&model, "new", hour), Some(5_000), "the month in progress reads its running value at the chart's hour");
    let at_least = |key: &str| matches!(model.answer(&RowKey::new(key.to_owned()), JAN_LAST), Some(widget_models::time_chart::Answer::At { value: widget_data::Value::Partial { .. }, .. }));
    assert!(at_least("new") && at_least("repair"), "January, the recording's first month, draws what it counted from the recording's first hour as at least, never a gap");
    assert!(month_last_hour(jan) < month_last_hour(feb));

    let monthly = vec![("country", OptionValue::Country(Some(Arc::from("KRR")))), ("columns", OptionValue::Choice(Arc::from("month"))), ("time", OptionValue::Choice(Arc::from("true")))];
    assert_eq!((stepping.project)(&options(&DOCKYARD_MONTHS, monthly), &slice, &beside, hour).unwrap().spec().months, Some(widget_models::time_chart::Months { fold: false, yearly: false, quiet: None }));
    let last_year = vec![("country", OptionValue::Country(Some(Arc::from("KRR")))), ("window", OptionValue::Choice(Arc::from("year")))];
    assert_eq!((stepping.trailing)(&options(&DOCKYARD_MONTHS, last_year)), Some(365 * 24), "the Lines time menu's windows reach the spending chart");
    let mut stepped = (stepping.project)(&options(&DOCKYARD_MONTHS, krr()), &slice, &beside, FEB_LAST).unwrap();
    (stepping.step)(&options(&DOCKYARD_MONTHS, krr()), &slice, &beside, &mut stepped, &[], hour).unwrap();
    assert_eq!(stepped, model, "a step draws what a projection at the hour draws");

    let sides = [holders.clone(), table("air")];
    let beside = Beside::new(FACTORY_MONTHS.beside(), &sides);
    let Program::TimeChart(factory) = FACTORY_MONTHS.program else { panic!("a time chart") };
    let air = vec![("country", OptionValue::Country(Some(Arc::from("KRR")))), ("scope", OptionValue::Choice(Arc::from("air")))];
    let model = (factory.project)(&options(&FACTORY_MONTHS, air.clone()), &slice, &beside, hour).unwrap();
    assert_eq!(model.keys().map(RowKey::as_str).collect::<Vec<_>>(), ["new"]);
    assert_eq!(bar(&model, "new", FEB_LAST), Some(1_344_000));

    assert_eq!(names(FACTORY_MONTHS.sources(&options(&FACTORY_MONTHS, Vec::new())).unwrap())[2..], ["production.spending-month-totals?scope=land", "production.spending-month-totals?scope=air"], "All reads land and air");
    let both = [holders.clone(), table("land"), table("air")];
    let model = (factory.project)(&options(&FACTORY_MONTHS, krr()), &slice, &Beside::new(FACTORY_MONTHS.beside(), &both), hour).unwrap();
    assert_eq!(bar(&model, "new", FEB_LAST), Some(1_344_000 + 2_016_000), "All, the default, adds land and air spending as the Parts view does");

    let why = "The recording did not read this month's spending";
    let mut unread = Table::new(month_totals::MONTH_TOTALS.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    let whole = |n: i64| Cell::Value(widget_data::Value::known(widget_data::Fixed::from(n)));
    let cells: Vec<Cell> = month_totals::MONTH_TOTALS.columns.iter().map(|c| match c.key {
        views::months::SLOT => whole(0),
        views::months::MONTH => whole(i64::from(feb)),
        views::months::AMOUNT => Cell::Value(widget_data::Value::NotRecorded(Reason::new(why).unwrap())),
        _ => Cell::Empty,
    }).collect();
    unread.push(RowKey::from("unread"), cells).unwrap();
    let unread_sides = [holders.clone(), Side::Read(Arc::new(State::new(unread)))];
    let model = (factory.project)(&options(&FACTORY_MONTHS, vec![("country", OptionValue::Country(Some(Arc::from("KRR")))), ("scope", OptionValue::Choice(Arc::from("air")))]), &slice, &Beside::new(FACTORY_MONTHS.beside(), &unread_sides), hour).unwrap();
    assert_eq!(model.spec().empty.as_ref().map(|e| (e.label(), e.why())), Some((widget_data::body::STATE_NOT_RECORDED, Some(why))), "a country whose only months were not read says Not Recorded with the month's own reason");

    let mut quiet = Table::new(month_totals::MONTH_TOTALS.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    for month in [jan, feb] {
        let cells: Vec<Cell> = month_totals::MONTH_TOTALS.columns.iter().map(|c| match c.key {
            views::months::SLOT => whole(0),
            views::months::MONTH => whole(i64::from(month)),
            views::months::AMOUNT => whole(0),
            _ => Cell::Empty,
        }).collect();
        quiet.push(RowKey::new(format!("zero/{month}")), cells).unwrap();
    }
    let quiet_sides = [holders.clone(), Side::Read(Arc::new(State::new(quiet)))];
    let model = (factory.project)(&options(&FACTORY_MONTHS, air.clone()), &slice, &Beside::new(FACTORY_MONTHS.beside(), &quiet_sides), hour).unwrap();
    assert_eq!((model.keys().count(), model.spec().months.and_then(|m| m.quiet)), (0, Some((jan, feb))), "a country whose every month was read as zero draws no part and tells the chart its months were read, so its Total is a real zero, never Not Recorded");
    assert_eq!(model.spec().empty.as_ref().map(|e| (e.label(), e.why())), Some(("No Military Factory Spending", Some("Korr Republic spent no military factory output in these months"))), "and its empty state says what the recording establishes, naming the country");

    let without = [holders, Side::Without(Arc::from("production.spending-month-totals is not in this recording"))];
    let beside = Beside::new(FACTORY_MONTHS.beside(), &without);
    assert_eq!((factory.project)(&options(&FACTORY_MONTHS, air), &slice, &beside, hour).err(), Some(views::not_recorded("production.spending-month-totals is not in this recording")), "a recording made before the month totals refuses the chart by name");
}

fn loaded_campaign() -> Campaign {
    let recording = dataset::testing::recording_runs(&[(0, 10), (10, 10)], |s, run, ordinal| {
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR)]);
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }]);
        snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: KRR, canonical_slot: 0 }]);
        snapshot(s, TableId::VariantDefinitions, &[variant(SKIFF, EquipmentDomain::Naval), variant(FIGHTER, EquipmentDomain::Air)]);
        let spent = i64::from(ordinal + 1) * 1_000;
        let mut totals = vec![line(KRR, SKIFF, OutputPurpose::New, spent)];
        if run == 0 {
            totals.push(line(KRR, SKIFF, OutputPurpose::Refit, spent / 2));
        }
        snapshot(s, TableId::ProductionTotals, &totals);
        snapshot(s, TableId::ProductionCountryTotals, &[ProductionCountryTotalRow { country: KRR, spent: Recorded::Value(1), ..Default::default() }]);
        let since = if run == 0 { 0 } else { 10 };
        snapshot(s, TableId::ProductionCoverage, &[ProductionCoverageRow { country: ProductionCoverageRow::RUN, source: ProductionCoverageRow::LINES, observation_since: Some(since), ..Default::default() }]);
        snapshot(s, TableId::DockyardRepairRates, &[DockyardRepairRateRow { country: KRR, part: DockyardRepairRateRow::TOTAL, rate: Recorded::Value(240_000), ..Default::default() }]);
    });
    Campaign { recording, stretches: vec![(0, 0, 9), (1, 10, 19)], span: Span::new(0, 19).unwrap(), facts: Facts::default(), witnessed: BTreeMap::new() }
}

#[test]
fn a_months_spending_carries_across_an_adjacent_load() {
    let campaign = loaded_campaign();
    let jan = month_index(0);
    let key = |part| part_key(0, part);
    let running = dataset_fixtures::series(&campaign, Registration::Stream(&DATASET), &instance("dockyards"));
    let first_hour = format!("An hour on {} was only partly recorded, so anything in it may not be counted", widget_data::date::format_day(10));
    assert_eq!(running.at(19, key(NEW)), Held::AtLeast(20_000, Arc::from(first_hour.as_str())), "the month so far is carried on, and a run that starts the hour after its parent's last misses the update its first read follows");
    assert_eq!(running.at(19, key(REFIT)), Held::AtLeast(5_000, Arc::from(first_hour.as_str())), "a part only the earlier run spent on keeps its spending, as the same lower bound");
    assert_eq!(running.at(19, key(REPAIR)), Held::Value(200_000), "repairs, summed from the rate the run reads again, miss nothing");
    let states = dataset_fixtures::states(&campaign, Registration::Chain(&month_totals::DATASET), &totals_instance("dockyards"));
    let lower = |units: i64| Some(widget_data::Value::partial(widget_data::Fixed::from_i64(units, 5).unwrap(), dataset::rows::reason(&first_hour), widget_data::Bound::AtLeast));
    assert_eq!(amount(&states[&19], &format!("s0/m{jan}/")), lower(0), "the whole month is at least what was counted across the load, naming the hour it missed");
    assert_eq!(amount(&states[&19], &format!("s0/m{jan}/new")), lower(20_000));
    assert_eq!(amount(&states[&19], &format!("s0/m{jan}/refit")), lower(5_000));
}

fn loaded_at_the_parents_last_hour() -> Campaign {
    let recording = dataset::testing::recording_runs(&[(0, 10), (9, 11)], |s, run, ordinal| {
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR)]);
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }]);
        snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: KRR, canonical_slot: 0 }]);
        snapshot(s, TableId::VariantDefinitions, &[variant(SKIFF, EquipmentDomain::Naval), variant(FIGHTER, EquipmentDomain::Air)]);
        let spent = (i64::from(ordinal) + i64::from(run == 0)) * 1_000;
        snapshot(s, TableId::ProductionTotals, &[line(KRR, SKIFF, OutputPurpose::New, spent)]);
        snapshot(s, TableId::ProductionCountryTotals, &[ProductionCountryTotalRow { country: KRR, spent: Recorded::Value(1), ..Default::default() }]);
        let since = if run == 0 { 0 } else { 9 };
        snapshot(s, TableId::ProductionCoverage, &[ProductionCoverageRow { country: ProductionCoverageRow::RUN, source: ProductionCoverageRow::LINES, observation_since: Some(since), ..Default::default() }]);
        snapshot(s, TableId::DockyardRepairRates, &[DockyardRepairRateRow { country: KRR, part: DockyardRepairRateRow::TOTAL, rate: Recorded::Value(240_000), ..Default::default() }]);
    });
    Campaign { recording, stretches: vec![(0, 0, 9), (1, 9, 19)], span: Span::new(0, 19).unwrap(), facts: Facts::default(), witnessed: BTreeMap::new() }
}

#[test]
fn a_months_spending_handed_the_parents_reading_of_the_load_hour_counts_it_and_its_repairs_once() {
    let campaign = loaded_at_the_parents_last_hour();
    let jan = month_index(0);
    let key = |part| part_key(0, part);
    let running = |handed: i32| dataset_fixtures::across_a_load(&campaign, Registration::Stream(&DATASET), &instance("dockyards"), (0, 0), (1, 9, 19), handed).series;
    let taken = running(9);
    assert_eq!(taken.get(&key(NEW)), Some(&Held::Value(20_000)), "handed the parent's reading of the hour of the load, the month counts every hour an unbroken run would");
    assert_eq!(taken.get(&key(REPAIR)), Some(&Held::Value(200_000)), "and the run does not add again the repairs the parent summed in that hour");
    let before = running(8);
    let load_hour = format!("Anything in the hour of the load on {}, or done while the game was paused there, was not recorded", widget_data::date::format_day(9));
    assert_eq!(before.get(&key(NEW)), Some(&Held::AtLeast(19_000, Arc::from(load_hour.as_str()))), "handed the hour before, the run misses the spending the parent counted in the hour of the load, so the month is a lower bound naming that load");
    assert_eq!(before.get(&key(REPAIR)), Some(&Held::Value(200_000)), "while repairs, summed from the rate the run reads again, count that hour once");
    let totals = |handed: i32| dataset_fixtures::across_a_load(&campaign, Registration::Chain(&month_totals::DATASET), &totals_instance("dockyards"), (0, 0), (1, 9, 19), handed).state.expect("a table");
    assert_eq!(ic(&totals(9), &format!("s0/m{jan}/new")), Some(20_000), "the month totals count it as the months do");
    assert_eq!(amount(&totals(8), &format!("s0/m{jan}/new")), Some(widget_data::Value::partial(widget_data::Fixed::from_i64(19_000, 5).unwrap(), dataset::rows::reason(&load_hour), widget_data::Bound::AtLeast)));
}
