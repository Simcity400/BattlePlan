use std::collections::BTreeMap;
use std::sync::Arc;

use dataset_fixtures::{Dark, Held};
use dataset::army::{ARMY, Groups, Part};
use dataset::level::LEVELS;
use dataset::stream::Reading;
use dataset::stream_out::SeriesOut;
use dataset::testing::{Campaign, holder, recording, snapshot, snapshot_in_part};
use dataset::{Facts, Registration, State};
use native_land::army_parts_view;
use native_land::losses_months::{self, AIR_PART, GROUND_PART, LOSSES_MONTHS, NAVY_PART, month_bucket};
use native_land::equipment_losses_months::{self, EQUIPMENT_LOSSES_MONTHS};
use native_land::losses_month_totals::{self, LOSSES_MONTH_TOTALS};
use native_land::losses_months_view;
use native_land::supply::{self, IN_SUPPLY_PART, NO_SUPPLY_PART, STRAINED_PART, SUPPLY};
use native_land::supply_view;
use replay_data::rows::{
    ArmyMixRow, ArmyTotalRow, COMBAT_LOG_VARIANT_TYPE, CampaignRow, CombatLogDroppedRow, CombatLogStateRow, PlayerRow, DivisionEquipmentCountRow, DivisionEquipmentDesignRow, VariantStatsRow, CombatLogEnemyEquipmentRow, CombatLogEquipmentRow, CombatLogGroupRow, CombatLogManpowerRow, CombatLogMonthRow, CountryLinkRow,
    LexicalTokenRow, OrdersGroupRow, Recorded, SliceReadRow, SupplyHealthRow, TableId, TagNameRow, VariantDefinitionRow,
};
use timeline::Span;
use views::{Beside, OptionValue, Program, Side, Slice, View, Window};
use widget_data::model::{Cell, Column, Paint, RowKey, Table};
use widget_data::{Fixed, Reason, TextValue};
use widget_models::time_chart::{Answer, Form};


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

fn known(text: &str) -> TextValue {
    TextValue::from_option(Some(text), Reason::new("not recorded").unwrap())
}

fn country_labels() -> Arc<State> {
    let mut t = Table::new(dataset::countries::COUNTRIES.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    for (key, name, paint) in [("KRR#0", "Korr Republic", 0), ("MNN#1", "Menn Directorate", 1)] {
        let tag = key.split_once('#').map_or(key, |(tag, _)| tag);
        let art = Cell::Art(dataset::art::flag([tag], tag));
        t.push(RowKey::from(key), vec![Cell::Text(known(name)), Cell::Paint(Paint::Series(paint)), art, Cell::Text(known(tag))]).unwrap();
    }
    Arc::new(State::new(t))
}

fn make_slice(source: &mut Hours, from: i32, through: i32) -> (Slice, dataset::chart_read::Edge) {
    let mut read = dataset::chart_read::read(source, None, from, through, 0).unwrap();
    let edge = read.edge.clone();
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
    (Slice { window: Window::new(views::Base::Series(Box::new(read)), from, through, gains), through }, edge)
}

fn army_groups() -> Arc<Groups> {
    let group = |key: &str, label: &str, support: bool| Part { key: key.to_owned(), label: label.to_owned(), missing: None, support: Ok(support) };
    let parts = BTreeMap::from([
        ("zq_foot".to_owned(), group("zq_g_foot", "Foot Troops", false)),
        ("zq_wheels".to_owned(), group("zq_g_wheels", "Wheeled Troops", false)),
        ("zq_eng".to_owned(), group("zq_g_support", "Support Troops", true)),
    ]);
    let order = BTreeMap::from([("zq_g_foot".to_owned(), 0), ("zq_g_wheels".to_owned(), 1), ("zq_g_support".to_owned(), 2)]);
    Arc::new(Groups::new(parts, order))
}

const WHEELS_LEAVE: u32 = 10;
const UNRECONCILED: u32 = 6;
const UNSPLIT: u32 = 7;

fn army_campaign() -> Campaign {
    let recording = recording(1, |synthetic, hour| {
        snapshot(synthetic, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }]);
        snapshot(synthetic, TableId::TagHolders, &[holder("KRR", 0, 0, 100), holder("MNN", 1, 1, 101)]);
        let spelled = [(10, "zq_foot"), (11, "zq_wheels"), (12, "zq_eng"), (30, "zq_rifles"), (31, "zq_trucks")];
        snapshot(synthetic, TableId::LexicalTokens, &spelled.map(|(token, literal)| LexicalTokenRow { token, literal: literal.as_bytes().to_vec() }));
        let wheels = if hour < WHEELS_LEAVE { 4 } else { 0 };
        let totals = [
            ArmyTotalRow { slot: 0, owner_battalions: Recorded::Value(8 + wheels + 2 + i64::from(hour == UNRECONCILED)), owner_manpower: Recorded::Value(30_000), ..ArmyTotalRow::default() },
            ArmyTotalRow { slot: 1, owner_battalions: Recorded::Value(8), owner_manpower: Recorded::Value(20_000), ..ArmyTotalRow::default() },
        ];
        snapshot(synthetic, TableId::ArmyTotals, &totals);
        let mut mix = vec![ArmyMixRow { slot: 0, attribution: 0, token: 10, battalions: 8 }, ArmyMixRow { slot: 0, attribution: 0, token: 12, battalions: 2 }];
        if hour < WHEELS_LEAVE {
            mix.push(ArmyMixRow { slot: 0, attribution: 0, token: 11, battalions: wheels });
        }
        if hour != UNSPLIT {
            mix.extend([ArmyMixRow { slot: 1, attribution: 0, token: 10, battalions: 6 }, ArmyMixRow { slot: 1, attribution: 0, token: 11, battalions: 2 }]);
        }
        snapshot(synthetic, TableId::ArmyMix, &mix);
        let counts = [0, 1].map(|slot| DivisionEquipmentCountRow { slot, side: 0, divisions: Recorded::Value(2), unpooled: Recorded::Value(0), ..Default::default() });
        snapshot(synthetic, TableId::DivisionEquipmentCounts, &counts);
        let design = |slot: u32, archetype: u32, variant: u32, items: i64| DivisionEquipmentDesignRow { slot, side: 0, archetype: Some(archetype), variant: Some(variant), held: Recorded::Value(items * 100_000) };
        snapshot(synthetic, TableId::DivisionEquipmentByDesign, &[design(0, 30, 5, 100), design(0, 31, 6, 10), design(1, 30, 5, 20)]);
        let cost = |variant: u32, raw: i64| {
            let mut values = [None; 10];
            values[VariantStatsRow::BUILD_COST_IC] = Some(raw);
            VariantStatsRow { variant: (u64::from(variant) << 32) | u64::from(COMBAT_LOG_VARIANT_TYPE), values, ..Default::default() }
        };
        snapshot(synthetic, TableId::VariantStats, &[cost(5, 50_000), cost(6, 100_000)]);
    });
    let mut names = dataset::Names::default();
    names.insert("zq_rifles", "Rifles");
    names.insert("zq_trucks", "Trucks");
    let facts = Facts { groups: army_groups(), names: Arc::new(names), ..Facts::default() };
    Campaign { facts, recording, stretches: vec![(0, 0, 12)], span: Span::new(0, 12).unwrap(), witnessed: BTreeMap::new() }
}

fn army_of(parts: &str) -> dataset::Instance {
    ARMY.instance(ARMY.params([("parts", parts)]).unwrap())
}

fn part_line(group: &str) -> String {
    format!("part{}", dataset::parts::series_id(group))
}

fn replayed(campaign: &Campaign, parts: &str, last: i32) -> Hours {
    let series = dataset_fixtures::series(campaign, Registration::Chain(&dataset::army::DATASET), &army_of(parts));
    let mut out = SeriesOut::new(dataset::army::ABSENT);
    let hours: Vec<(i32, Vec<u8>)> = (0..=last)
        .map(|hour| {
            out.begin(hour);
            match series.dark(hour) {
                Some(dark) => out.dark(dark.clone()),
                None => {
                    out.lit();
                    let held = series.keys(hour);
                    let gone: Vec<u64> = out.keys().filter(|key| !held.contains_key(key)).collect();
                    for key in gone {
                        out.gone(key);
                    }
                    for (&key, reading) in held {
                        match reading {
                            Held::Value(value) => out.set(key, Reading::Value(*value)),
                            Held::Missing(why) => out.set(key, Reading::Missing(Arc::clone(why))),
                            Held::AtLeast(value, why) => out.set(key, Reading::AtLeast(*value, Arc::clone(why))),
                            Held::Absent | Held::Dark(_) => out.gone(key),
                        }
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
            (hour, bytes)
        })
        .collect();
    let chunk = Span::new(0, last).unwrap();
    let levels = dataset::level::build(chunk, &hours).unwrap();
    Hours { chunks: vec![chunk], hours, levels }
}

#[test]
fn land_army_keeps_each_part_of_its_measure_as_a_series_not_recorded_by_name_and_gone_once_the_country_holds_none() {
    let campaign = army_campaign();
    let reg = Registration::Chain(&dataset::army::DATASET);
    let key = |slot: u64, part: &str| views::series::part_key(slot, dataset::parts::series_id(part));
    let line = dataset_fixtures::series(&campaign, reg, &army_of("line"));
    assert_eq!(line.at(0, views::series::part_key(0, dataset::army::PART_BATTALIONS)), Held::Value(12), "the line battalion total is still its own series");
    assert_eq!((line.at(0, key(0, "zq_g_foot")), line.at(0, key(0, "zq_g_wheels")), line.at(0, key(1, "zq_g_foot"))), (Held::Value(8), Held::Value(4), Held::Value(6)), "each unit group of a country's line battalions is a series beside the total");
    assert_eq!(line.at(0, key(0, "zq_g_support")), Held::Absent, "support companies are no part of line battalions");
    let unsplit = |slot: u64| views::series::part_key(slot, dataset::parts::UNSPLIT);
    assert_eq!((line.at(0, unsplit(0)), line.at(UNRECONCILED as i32, key(0, "zq_g_foot"))), (Held::Absent, Held::Absent), "while a country's parts are known there is no Parts series, and while they are not no part is kept");
    assert!(matches!(line.at(UNRECONCILED as i32, unsplit(0)), Held::Missing(why) if why.contains("reconcile")), "parts that do not add up to the total are not recorded, the Parts series saying why");
    assert!(matches!(line.at(UNSPLIT as i32, unsplit(1)), Held::Missing(why) if why.contains("Part breakdown was")), "a country's parts are not recorded while its breakdown is not");
    assert_eq!((line.at(UNSPLIT as i32, key(1, "zq_g_wheels")), line.at(UNSPLIT as i32 + 1, unsplit(1))), (Held::Absent, Held::Absent));
    assert_eq!(line.at(UNSPLIT as i32 + 1, key(1, "zq_g_wheels")), Held::Value(2));
    assert_eq!(line.at(WHEELS_LEAVE as i32, key(0, "zq_g_wheels")), Held::Absent, "a group the country no longer fields leaves, never kept as a zero");
    let support = dataset_fixtures::series(&campaign, reg, &army_of("support"));
    assert_eq!((support.at(0, key(0, "zq_g_support")), support.at(0, key(0, "zq_g_foot"))), (Held::Value(2), Held::Absent), "support companies split into their own groups");
    let equipment = dataset_fixtures::series(&campaign, reg, &army_of("equipment"));
    assert_eq!((equipment.at(0, key(0, "zq_rifles")), equipment.at(0, key(0, "zq_trucks"))), (Held::Value(5_000_000), Held::Value(1_000_000)), "the equipment value splits by equipment type, in hundred-thousandths of IC");
    let none = dataset_fixtures::series(&campaign, reg, &army_of("none"));
    assert!(none.keys(0).keys().all(|&key| !dataset::parts::is_series_part(key as u32)), "a measure without parts keeps only the totals");
}

#[test]
fn army_breakdown_follows_the_army_measure_and_names_its_parts_from_land_army() {
    let view: &View = &army_parts_view::BREAKDOWN;
    assert_eq!((view.kind, view.view, view.title, view.group, view.label), ("army-size", "breakdown", "Army Size", "Army", "Army Breakdown"));
    let Program::TimeChart(stepping) = view.program else { panic!("army breakdown is a time chart") };
    let campaign = army_campaign();
    let reg = Registration::Chain(&dataset::army::DATASET);
    let hour = 12;
    let sides = |parts: &str| [Side::Read(Arc::new(dataset::testing::holders_of(&country_labels(), 0))), Side::Read(Arc::new(dataset_fixtures::states(&campaign, reg, &army_of(parts))[&hour].clone()))];
    let options = |measure: Option<&str>| {
        let mut given = vec![("country".to_owned(), OptionValue::Country(Some(Arc::from("KRR"))))];
        given.extend(measure.map(|m| ("measure".to_owned(), OptionValue::Choice(Arc::from(m)))));
        view.options(given).unwrap()
    };
    let read = |model: &Chart, key: &str, at: i32| match model.answer(&RowKey::new(key.to_owned()), at) {
        Some(Answer::At { value, .. }) => value.measured(),
        other => panic!("{key} at {at}: {other:?}"),
    };
    let named = |model: &Chart| model.keys().map(|k| model.name(k).and_then(TextValue::text).map_or_else(String::new, |t| t.as_str().to_owned())).collect::<Vec<_>>();
    let none = view.options(Vec::new()).unwrap();
    let mut line_source = replayed(&campaign, "line", hour);
    let line_sides = sides("line");
    let (line_slice, _) = make_slice(&mut line_source, 0, hour);
    let beside = Beside::new(view.beside(), &line_sides);
    assert!((stepping.project)(&none, &line_slice, &beside, hour).is_err(), "it shows one chosen country");

    let lines = options(None);
    assert_eq!(view.sources(&lines).unwrap()[0].to_string(), "land.army?count=host&parts=line", "by default the breakdown is line battalions by unit group");
    let model = (stepping.project)(&lines, &line_slice, &beside, hour).unwrap();
    assert_eq!((model.spec().form, model.spec().measure.as_ref()), (Form::Stacked, "Line Battalions"));
    let unsplit = format!("part{}", dataset::parts::UNSPLIT);
    assert_eq!(model.keys().map(|k| k.as_str().to_owned()).collect::<Vec<_>>(), [part_line("zq_g_foot"), part_line("zq_g_wheels"), unsplit.clone()], "the country's unit groups in the order of land.army's columns, without support companies, then the hours its parts are not known");
    assert_eq!(named(&model), ["Foot Troops", "Wheeled Troops", dataset::parts::UNSPLIT_NAME], "named from land.army's own part columns");
    assert_eq!(read(&model, &part_line("zq_g_foot"), 0), Some(Fixed::integer(8)));
    assert!(matches!(model.answer(&RowKey::new(unsplit), UNRECONCILED as i32), Some(Answer::Listed { value: widget_data::Value::NotRecorded(why), .. }) if why.as_str().contains("reconcile")), "an hour whose parts do not add up is not recorded, saying why");
    assert!(matches!(model.answer(&RowKey::new(part_line("zq_g_foot")), UNRECONCILED as i32), Some(Answer::Absent { .. })), "and draws no group as if it were known");
    assert!(matches!(model.answer(&RowKey::new(part_line("zq_g_wheels")), hour), Some(Answer::Absent { .. })), "a group the country no longer fields is absent, not zero");
    let (early, mut edge) = make_slice(&mut line_source, 0, 8);
    let mut stepped = (stepping.project)(&lines, &early, &beside, 8).unwrap();
    let appended = edge.append(&mut line_source, hour);
    assert_eq!(appended.failed, None);
    let gains: Vec<(i32, views::Gain)> = appended
        .gains
        .into_iter()
        .map(|g| {
            let at = match &g {
                dataset::chart_read::Gain::Hour { hour, .. } => *hour,
                dataset::chart_read::Gain::Closed { bucket } => i32::try_from(*bucket + 1).unwrap_or(i32::MAX),
            };
            (at, views::Gain::Series(g))
        })
        .collect();
    assert!(early.window.extend(hour, gains.clone()));
    (stepping.step)(&lines, &Slice { window: early.window, through: hour }, &beside, &mut stepped, &gains, hour).unwrap();
    assert_eq!(*stepped, *model, "a step draws what a projection at the hour draws");

    let (support_sides, support_slice) = (sides("support"), make_slice(&mut replayed(&campaign, "support", hour), 0, hour).0);
    let model = (stepping.project)(&options(Some("support")), &support_slice, &Beside::new(view.beside(), &support_sides), hour).unwrap();
    assert_eq!((model.spec().measure.as_ref(), named(&model)), ("Support Companies", vec!["Support Troops".to_owned(), dataset::parts::UNSPLIT_NAME.to_owned()]), "support companies by group, and the hour they do not add up");
    assert_eq!(read(&model, &part_line("zq_g_support"), hour), Some(Fixed::integer(2)));

    let (equipment_sides, equipment_slice) = (sides("equipment"), make_slice(&mut replayed(&campaign, "equipment", hour), 0, hour).0);
    let model = (stepping.project)(&options(Some("equipment")), &equipment_slice, &Beside::new(view.beside(), &equipment_sides), hour).unwrap();
    assert_eq!((model.spec().measure.as_ref(), named(&model)), ("Equipment Value", vec!["Rifles".to_owned(), "Trucks".to_owned()]), "the equipment value by equipment type");
    assert_eq!(read(&model, &part_line("zq_rifles"), hour), Some(Fixed::integer(50)));

    for measure in ["manpower", "divisions", "strength"] {
        let chosen = options(Some(measure));
        assert_eq!(view.sources(&chosen).unwrap()[0].to_string(), format!("land.army?count=host&parts=group-{measure}"), "{measure} is broken down by army group");
    }
}

fn supply_campaign() -> Campaign {
    let recording = recording(1, |synthetic, hour| {
        if hour != 16 {
            let mut rows = vec![
                SupplyHealthRow {
                    slot: 0,
                    no_supply: if hour == 5 { Recorded::NotRecorded } else { Recorded::Value(2) },
                    strained: if hour == 6 { Recorded::Value(-1) } else { Recorded::Value(3) },
                    in_supply: Recorded::Value(15 + i64::from(hour)),
                },
            ];
            if !(25..=27).contains(&hour) {
                rows.push(SupplyHealthRow {
                    slot: 1,
                    no_supply: Recorded::Value(0),
                    strained: Recorded::Value(0),
                    in_supply: Recorded::Value(0),
                });
            }
            snapshot(synthetic, TableId::SupplyHealth, &rows);
        }
    });
    Campaign { facts: Facts::default(), recording, stretches: vec![(0, 0, 19), (0, 23, 40)], span: Span::new(0, 40).unwrap(), witnessed: BTreeMap::new() }
}

#[test]
fn land_supply_records_division_supply_bands_with_missing_negative_refusal_and_gap() {
    let campaign = supply_campaign();
    let reg = Registration::Stream(&supply::DATASET);
    let instance = SUPPLY.instance(SUPPLY.defaults());
    let read = dataset_fixtures::series(&campaign, reg, &instance);
    let key = views::series::part_key;

    assert_eq!(read.at(0, key(0, NO_SUPPLY_PART)), Held::Value(2));
    assert_eq!(read.at(0, key(0, STRAINED_PART)), Held::Value(3));
    assert_eq!(read.at(0, key(0, IN_SUPPLY_PART)), Held::Value(15));
    assert_eq!(read.at(0, key(1, IN_SUPPLY_PART)), Held::Value(0));

    assert!(matches!(read.at(5, key(0, NO_SUPPLY_PART)), Held::Missing(why) if why.contains("without supply")));
    assert!(matches!(read.at(6, key(0, STRAINED_PART)), Held::Missing(why) if why.contains("negative")));
    assert!(matches!(read.dark(16), Some(Dark::Blind(why)) if why.ends_with("at this hour")));
    assert!(matches!(read.dark(21), Some(Dark::Gap(_))));
    assert_eq!(read.at(26, key(1, NO_SUPPLY_PART)), Held::Absent);
    assert_eq!(read.at(35, key(0, IN_SUPPLY_PART)), Held::Value(50));
}

#[test]
fn supply_health_view_draws_share_bands_and_steps() {
    let view: &View = &supply_view::DEFAULT;
    assert_eq!((view.kind, view.view, view.title, view.group, view.label), ("supply-health", "default", "Supply Health", "Army", "Lines"));
    let Program::TimeChart(stepping) = view.program else { panic!("supply health is a time chart") };

    let mut out = SeriesOut::new(supply::ABSENT);
    let hours: Vec<(i32, Vec<u8>)> = (0..=10)
        .map(|hour| {
            out.begin(hour);
            out.lit();
            let key = views::series::part_key;
            out.set(key(0, NO_SUPPLY_PART), Reading::Value(1));
            out.set(key(0, STRAINED_PART), Reading::Value(3));
            out.set(key(0, IN_SUPPLY_PART), Reading::Value(6 + i64::from(hour)));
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
    let sides = [Side::Read(Arc::new(dataset::testing::holders_of(&country_labels(), 0)))];
    let beside = Beside::new(view.beside(), &sides);

    let (slice_full, _) = make_slice(&mut source, 0, 10);
    let chosen = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KRR"))))]).unwrap();
    let model = (stepping.project)(&chosen, &slice_full, &beside, 10).unwrap();
    assert_eq!(model.spec().form, Form::Share);
    assert_eq!(model.name(&RowKey::new("part0")).and_then(TextValue::text).map(|t| t.as_str()), Some("No Supply"));
    assert_eq!(model.name(&RowKey::new("part1")).and_then(TextValue::text).map(|t| t.as_str()), Some("Strained"));
    assert_eq!(model.name(&RowKey::new("part2")).and_then(TextValue::text).map(|t| t.as_str()), Some("In Supply"));
    assert_eq!(
        match model.answer(&RowKey::new("part2"), 10) {
            Some(Answer::At { value, .. }) => value.measured(),
            other => panic!("expected reading: {other:?}"),
        },
        Some(Fixed::integer(16))
    );
}

const LOSSES_JAN_END: i32 = 735;
const LOSSES_FEB_START: i32 = 744;

fn losses_months_campaign() -> Campaign {
    let first = LOSSES_JAN_END;
    let last = LOSSES_FEB_START + 15;
    let feb_start_u32 = LOSSES_FEB_START as u32;
    let recording = recording(2, move |synthetic, hour| {
        let names = vec![
            TagNameRow { number: 0, tag: b"KRR".to_vec() },
            TagNameRow { number: 1, tag: b"MNN".to_vec() },
        ];
        snapshot(synthetic, TableId::TagNames, &names);
        snapshot(synthetic, TableId::TagHolders, &[holder("KRR", 0, 0, 100), holder("MNN", 1, 1, 101)]);
        snapshot(synthetic, TableId::CountryLinks, &[CountryLinkRow { id: 100, canonical_slot: 0 }, CountryLinkRow { id: 101, canonical_slot: 1 }]);
        played(synthetic, 100, &[100]);
        snapshot(
            synthetic,
            TableId::OrdersGroups,
            &[
                OrdersGroupRow { handle: 1u64 << 32 | 1, country: 100, is_army_group: 0, parent: 3u64 << 32 | 1, ..OrdersGroupRow::default() },
                OrdersGroupRow { handle: 2u64 << 32 | 1, country: 100, is_army_group: 0, parent: 9u64 << 32 | 1, ..OrdersGroupRow::default() },
                OrdersGroupRow { handle: 3u64 << 32 | 1, country: 100, is_army_group: 1, name: Recorded::Value(Some(b"Northern Group".to_vec())), ..OrdersGroupRow::default() },
            ],
        );
        snapshot(
            synthetic,
            TableId::CombatLogGroups,
            &[
                CombatLogGroupRow { country: 100, group: 1u64 << 32 | 1, ordinal: 0 },
                CombatLogGroupRow { country: 100, group: 2u64 << 32 | 1, ordinal: 1 },
                CombatLogGroupRow { country: 100, group: 3u64 << 32 | 1, ordinal: 2 },
                CombatLogGroupRow { country: 100, group: 4u64 << 32 | 1, ordinal: 3 },
            ],
        );
        if hour != feb_start_u32 + 5 {
            let mut mp = vec![
                CombatLogManpowerRow { country: 100, group: 1, ordinal: 0, reason: 0, date: LOSSES_JAN_END, losses_0: 420, losses_1: 80, losses_2: 15 },
                CombatLogManpowerRow { country: 100, group: 2, ordinal: 0, reason: 0, date: LOSSES_JAN_END, losses_0: 180, losses_1: 20, losses_2: 5 },
                CombatLogManpowerRow { country: 100, group: 3, ordinal: 0, reason: 0, date: LOSSES_JAN_END, losses_0: 999, losses_1: 999, losses_2: 999 },
                CombatLogManpowerRow { country: 100, group: 4, ordinal: 0, reason: 0, date: LOSSES_JAN_END, losses_0: 888, losses_1: 888, losses_2: 888 },
            ];
            if hour >= feb_start_u32 + 3 {
                mp.retain(|row| row.group != 2);
            }
            if hour >= feb_start_u32 + 11 {
                mp.retain(|row| row.date != LOSSES_JAN_END);
            }
            if hour >= feb_start_u32 + 2 {
                mp.push(CombatLogManpowerRow { country: 100, group: 1, ordinal: 1, reason: 0, date: LOSSES_FEB_START + 2, losses_0: 310, losses_1: 45, losses_2: 0 });
            }
            snapshot(synthetic, TableId::CombatLogManpower, &mp);
        }
    });
    Campaign {
        facts: Facts::default(),
        recording,
        stretches: vec![(0, first, LOSSES_FEB_START + 7), (0, LOSSES_FEB_START + 10, last)],
        span: Span::new(first, last).unwrap(),
        witnessed: BTreeMap::new(),
    }
}

#[test]
fn month_bucket_matches_calendar_month_boundaries() {
    let jan_last = game_model::calendar::engine_hour(game_model::calendar::GameDate { year: 1938, month: 1, day: 31, hour: 24 }).unwrap();
    let feb_first = game_model::calendar::engine_hour(game_model::calendar::GameDate { year: 1938, month: 2, day: 1, hour: 1 }).unwrap();
    assert_eq!(month_bucket(jan_last), 1938 * 12);
    assert_eq!(month_bucket(feb_first), 1938 * 12 + 1);
    assert_eq!(month_bucket(LOSSES_JAN_END) + 1, month_bucket(LOSSES_FEB_START));
    for hour in [feb_first - 1, feb_first - 30 * 24, jan_last - 24 * 30] {
        assert_eq!(losses_months::month_last_hour(hour), feb_first - 1, "every hour of January ends its month at the hour before February's first");
    }
    assert_eq!(month_bucket(losses_months::month_last_hour(feb_first)), month_bucket(feb_first));
    assert_eq!(month_bucket(losses_months::month_last_hour(feb_first) + 1), month_bucket(feb_first) + 1);
}

#[test]
fn land_losses_months_sums_surviving_armies_per_calendar_month_and_resets_at_month_boundary() {
    let campaign = losses_months_campaign();
    let jan_end = LOSSES_JAN_END;
    let feb_start = LOSSES_FEB_START;
    let reg = Registration::Stream(&losses_months::DATASET);
    let instance = LOSSES_MONTHS.instance(LOSSES_MONTHS.defaults());
    let read = dataset_fixtures::series(&campaign, reg, &instance);
    let key = views::series::part_key;

    let late = |value: i64| Held::AtLeast(value, Arc::from(losses_month_totals::READ_LATE));
    assert_eq!(read.at(jan_end, key(0, GROUND_PART)), late(600), "January was read only from late in the month, so its month so far is a lower bound");
    assert_eq!(read.at(jan_end, key(0, AIR_PART)), late(100));
    assert_eq!(read.at(jan_end, key(0, NAVY_PART)), late(20));
    assert!(
        matches!(read.at(jan_end, key(1, GROUND_PART)), Held::Missing(why) if why.as_ref() == losses_month_totals::READ_LATE),
        "an empty log in a month read only from late in it is not zero"
    );

    assert_eq!(read.at(feb_start, key(0, GROUND_PART)), Held::Value(0));
    assert_eq!(read.at(feb_start, key(0, AIR_PART)), Held::Value(0));
    assert_eq!(read.at(feb_start, key(0, NAVY_PART)), Held::Value(0));

    assert_eq!(read.at(feb_start + 2, key(0, GROUND_PART)), Held::Value(310));
    assert_eq!(read.at(feb_start + 2, key(0, AIR_PART)), Held::Value(45));
    assert_eq!(read.at(feb_start + 2, key(0, NAVY_PART)), Held::Value(0));

    assert!(matches!(read.dark(feb_start + 5), Some(Dark::Blind(why)) if why.ends_with("at this hour")));
    assert!(matches!(read.dark(feb_start + 8), Some(Dark::Gap(_))));
}

fn whole_at(state: &State, key: &str, column: &str) -> Option<i64> {
    let at = state.table.column(column)?;
    state.table.row(&RowKey::new(key.to_owned()))?.cells[at].value().and_then(widget_data::Value::exact).and_then(|f| i64::try_from(f.trunc()).ok())
}

fn figure_at(state: &State, key: &str) -> Option<i64> {
    match amount_at(state, key)? {
        widget_data::Value::Partial { value, .. } => i64::try_from(value.trunc()).ok(),
        value => value.exact().and_then(|f| i64::try_from(f.trunc()).ok()),
    }
}

fn name_at(state: &State, key: &str) -> Option<TextValue> {
    let at = state.table.column("name")?;
    state.table.row(&RowKey::new(key.to_owned()))?.cells[at].text().cloned()
}

fn named(value: Option<TextValue>) -> Option<String> {
    value.as_ref().and_then(TextValue::text).map(|t| t.as_str().to_owned())
}

#[test]
fn land_losses_month_totals_keeps_each_month_the_combat_log_held_by_source_and_army_group() {
    let campaign = losses_months_campaign();
    let (jan, feb) = (month_bucket(LOSSES_JAN_END), month_bucket(LOSSES_FEB_START));
    let reg = Registration::Chain(&losses_month_totals::DATASET);
    let source = dataset_fixtures::states(&campaign, reg, &LOSSES_MONTH_TOTALS.instance(LOSSES_MONTH_TOTALS.defaults()));
    let at = &source[&(LOSSES_FEB_START + 2)];
    assert!(at.missing.is_none());
    let mut rows: Vec<(String, Option<i64>)> = at.table.rows().iter().map(|row| (row.key.as_str().to_owned(), figure_at(at, row.key.as_str()))).collect();
    rows.sort();
    let mut expected: Vec<(String, Option<i64>)> = [(jan, "ground", 1488), (jan, "air", 988), (jan, "navy", 908), (feb, "ground", 310), (feb, "air", 45), (feb, "navy", 0)]
        .into_iter()
        .map(|(month, part, amount)| (format!("s0/m{month}/{part}"), Some(amount)))
        .chain([(format!("s1/m{jan}/"), None), (format!("s1/m{feb}/"), None)])
        .collect();
    expected.sort();
    assert_eq!(rows, expected, "every month the log holds at the hour, by source; army groups are left out, and an army with a log but no order counts; a country with nothing in a month the recording began late in is not recorded for it, and its month in progress has a row of its own");
    assert!(matches!(amount_at(at, &format!("s1/m{jan}/")), Some(widget_data::Value::NotRecorded(why)) if why.as_str().contains("first day")));
    for part in ["ground", "air", "navy"] {
        assert!(
            matches!(amount_at(at, &format!("s0/m{jan}/{part}")), Some(widget_data::Value::Partial { bound: widget_data::Bound::AtLeast, reason, .. }) if reason.as_str().contains("first day")),
            "January was read only from late in the month, so an army disbanded before then may be missing: its figure is a lower bound, never exact"
        );
        assert!(whole_at(at, &format!("s0/m{feb}/{part}"), "amount").is_some(), "February was read from its first day, so its figure is exact");
    }
    assert_eq!(whole_at(at, &format!("s0/m{jan}/ground"), "slot"), Some(0));
    assert_eq!(whole_at(at, &format!("s0/m{jan}/ground"), "month"), Some(i64::from(jan)));
    assert_eq!(named(name_at(at, &format!("s0/m{feb}/air"))), Some("Air".to_owned()));
    assert_eq!(source[&LOSSES_JAN_END].table.rows().len(), 4, "before February's row is written, only January is held");
    assert!(source[&(LOSSES_FEB_START + 5)].missing.as_deref().is_some_and(|why| why.ends_with("at this hour")), "an incomplete combat log refuses the hour");
    assert!(source[&(LOSSES_FEB_START + 8)].missing.is_some(), "a gap refuses the hour");
    let after = &source[&(LOSSES_FEB_START + 12)];
    let mut rows: Vec<(String, Option<i64>)> = after.table.rows().iter().map(|row| (row.key.as_str().to_owned(), figure_at(after, row.key.as_str()))).collect();
    rows.sort();
    assert_eq!(rows, expected, "January keeps its figure at its last hour after an army's row leaves it, a gap passes and the log drops the month");

    let grouped = dataset_fixtures::states(&campaign, reg, &LOSSES_MONTH_TOTALS.instance(LOSSES_MONTH_TOTALS.params([("stack", "army-group")]).unwrap()));
    let at = &grouped[&(LOSSES_FEB_START + 2)];
    let northern = format!("g{}", 3u64 << 32 | 1);
    assert_eq!(figure_at(at, &format!("s0/m{jan}/{northern}")), Some(515), "an army's three sources add up under its army group");
    assert_eq!(whole_at(at, &format!("s0/m{feb}/{northern}"), "amount"), Some(355));
    assert_eq!(figure_at(at, &format!("s0/m{jan}/unresolved")), Some(2869), "armies whose group was never read, one with an unread parent and one with no order, share their own bucket");
    assert_eq!(at.table.rows().len(), 5, "the three army-group rows and MNN's two months, as by source");
    assert_eq!(named(name_at(at, &format!("s0/m{jan}/{northern}"))), Some("Northern Group".to_owned()));
    assert!(matches!(name_at(at, &format!("s0/m{jan}/unresolved")), Some(TextValue::NotRecorded(_))), "the unread army group has no name, never a guess");
}

#[test]
fn a_month_fold_refused_says_why_this_hour_after_an_input_that_refused_it_earlier_comes_back() {
    let recording = recording(1, |synthetic, hour| {
        snapshot(synthetic, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }]);
        snapshot(synthetic, TableId::TagHolders, &[holder("KRR", 0, 0, 100)]);
        snapshot(synthetic, TableId::CountryLinks, &[CountryLinkRow { id: 100, canonical_slot: 0 }]);
        if hour != 4 {
            snapshot(synthetic, TableId::OrdersGroups, &[OrdersGroupRow { handle: 1u64 << 32 | 1, country: 100, ..OrdersGroupRow::default() }]);
        }
        snapshot(synthetic, TableId::CombatLogGroups, &[CombatLogGroupRow { country: 100, group: 1u64 << 32 | 1, ordinal: 0 }]);
        let manpower = [CombatLogManpowerRow { country: 100, group: 1, ordinal: 0, reason: 0, date: 2, losses_0: 10, losses_1: 0, losses_2: 0 }];
        let months = [CombatLogMonthRow { country: 100, group: 1, kind: 0, ordinal: 0, date: 2, ..CombatLogMonthRow::default() }];
        if (4..=5).contains(&hour) {
            snapshot_in_part(synthetic, TableId::CombatLogManpower, &manpower);
            snapshot_in_part(synthetic, TableId::CombatLogMonths, &months);
        } else {
            snapshot(synthetic, TableId::CombatLogManpower, &manpower);
            snapshot(synthetic, TableId::CombatLogMonths, &months);
        }
    });
    let campaign = Campaign { facts: Facts::default(), recording, stretches: vec![(0, 0, 7)], span: Span::new(0, 7).unwrap(), witnessed: BTreeMap::new() };
    let in_part = format!("This was {}", widget_data::missing::AT_HOUR_IN_PART);
    let totals = dataset_fixtures::states(&campaign, Registration::Chain(&losses_month_totals::DATASET), &LOSSES_MONTH_TOTALS.instance(LOSSES_MONTH_TOTALS.defaults()));
    let equipment = dataset_fixtures::states(&campaign, Registration::Chain(&equipment_losses_months::DATASET), &EQUIPMENT_LOSSES_MONTHS.instance(EQUIPMENT_LOSSES_MONTHS.defaults()));
    for (name, states) in [("manpower", &totals), ("equipment", &equipment)] {
        assert_eq!(states[&4].missing.as_deref(), Some(format!("This was {}", widget_data::missing::AT_HOUR_NOT_RECORDED).as_str()), "{name}: the army orders not recorded refuse the hour");
        assert_eq!(states[&5].missing.as_deref(), Some(in_part.as_str()), "{name}: once the orders are read again, the combat log read only in part is why, as a run started at this hour says");
    }
}

fn campaign_slice(campaign: &Campaign, through: i32) -> Slice {
    slice_from(campaign, LOSSES_JAN_END, through)
}

fn slice_from(campaign: &Campaign, first: i32, through: i32) -> Slice {
    let instance = LOSSES_MONTHS.instance(LOSSES_MONTHS.defaults());
    let mut read = dataset_fixtures::chart(campaign, Registration::Stream(&losses_months::DATASET), &instance, first, through, 0);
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
    Slice { window: Window::new(views::Base::Series(Box::new(read)), first, through, gains), through }
}

type Chart = widget_data::model::Valid<widget_models::time_chart::TimeChartModel>;

fn bar(model: &Chart, key: &str, at: i32) -> Option<i64> {
    match model.answer(&RowKey::new(key.to_owned()), at) {
        Some(Answer::At { value, .. }) => value.measured().and_then(|f| i64::try_from(f.trunc()).ok()),
        other => panic!("{key} at {at}: {other:?}"),
    }
}

fn bar_exact(model: &Chart, key: &str, at: i32) -> bool {
    matches!(model.answer(&RowKey::new(key.to_owned()), at), Some(Answer::At { value, .. }) if value.exact().is_some())
}

#[test]
fn army_losses_by_month_view_draws_each_months_bar_on_a_month_axis_by_source_or_army_group() {
    let view: &View = &losses_months_view::DEFAULT;
    assert_eq!((view.kind, view.view, view.title, view.group, view.label), ("army-losses-by-month", "default", "Army Losses", "Army", "Manpower"));
    let Program::TimeChart(stepping) = view.program else { panic!("army losses by month is a time chart") };
    let campaign = losses_months_campaign();
    let hour = LOSSES_FEB_START + 2;
    let jan_close = game_model::calendar::month_last_hour(month_bucket(LOSSES_JAN_END));
    let slice = campaign_slice(&campaign, hour);
    let reg = Registration::Chain(&losses_month_totals::DATASET);
    let table = |stack: &str| Arc::new(dataset_fixtures::states(&campaign, reg, &LOSSES_MONTH_TOTALS.instance(LOSSES_MONTH_TOTALS.params([("stack", stack)]).unwrap()))[&hour].clone());
    let holders = Side::Read(Arc::new(dataset::testing::holders_of(&country_labels(), 0)));
    let options = |stack: &str, time: &str, tag: &str| {
        view.options([
            ("country".to_owned(), OptionValue::Country(Some(Arc::from(tag)))),
            ("stack".to_owned(), OptionValue::Choice(Arc::from(stack))),
            ("time".to_owned(), OptionValue::Choice(Arc::from(time))),
        ])
        .unwrap()
    };

    let sides = [holders.clone(), Side::Read(table("source"))];
    let beside = Beside::new(view.beside(), &sides);
    let model = (stepping.project)(&options("source", "fold", "KRR"), &slice, &beside, hour).unwrap();
    assert_eq!(model.spec().form, Form::Stacked);
    assert_eq!(model.spec().months, Some(widget_models::time_chart::Months { fold: true, yearly: true, quiet: None }), "Fold unrecorded months and By Year columns are the defaults");
    let monthly = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KRR")))), ("columns".to_owned(), OptionValue::Choice(Arc::from("month")))]).unwrap();
    assert_eq!((stepping.project)(&monthly, &slice, &beside, hour).unwrap().spec().months.map(|m| m.yearly), Some(false), "Columns By Month draws every month");
    let last_year = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KRR")))), ("window".to_owned(), OptionValue::Choice(Arc::from("year")))]).unwrap();
    assert_eq!(((stepping.trailing)(&last_year), (stepping.trailing)(&monthly)), (Some(365 * 24), None), "the Lines time menu's windows reach the month chart");
    assert_eq!((stepping.project)(&last_year, &slice, &beside, hour).unwrap().spec().span, widget_models::time_chart::Span::Trailing { hours: 365 * 24 });
    let keys: Vec<&str> = model.keys().map(RowKey::as_str).collect();
    assert_eq!(keys, ["ground", "air", "navy"]);
    assert_eq!(model.name(&RowKey::new("air")).and_then(TextValue::text).map(|t| t.as_str()), Some("Air"));
    assert_eq!((bar(&model, "ground", jan_close), bar(&model, "air", jan_close), bar(&model, "navy", jan_close)), (Some(1488), Some(988), Some(908)), "January's bar is its closing as the log holds it");
    assert!(!bar_exact(&model, "ground", jan_close), "January was read only from late in the month, so its bar is a lower bound");
    assert!(bar_exact(&model, "ground", hour), "February was read from its first day");
    assert_eq!((bar(&model, "ground", hour), bar(&model, "air", hour), bar(&model, "navy", hour)), (Some(310), Some(45), Some(0)), "the open month reads at the chart's hour");

    let true_time = (stepping.project)(&options("source", "true", "KRR"), &slice, &beside, hour).unwrap();
    assert_eq!(true_time.spec().months.map(|m| m.fold), Some(false));

    let mut stepped = (stepping.project)(&options("source", "fold", "KRR"), &slice, &beside, LOSSES_FEB_START).unwrap();
    (stepping.step)(&options("source", "fold", "KRR"), &slice, &beside, &mut stepped, &[], hour).unwrap();
    assert_eq!(stepped, model, "a step draws what a projection at the hour draws");

    let none = (stepping.project)(&options("source", "fold", "MNN"), &slice, &beside, hour).unwrap();
    assert_eq!(none.keys().len(), 0, "a country with no losses in its log draws no bar, never zeros");

    let sides = [holders, Side::Read(table("army-group"))];
    let beside = Beside::new(view.beside(), &sides);
    let grouped = (stepping.project)(&options("army-group", "fold", "KRR"), &slice, &beside, hour).unwrap();
    let northern = format!("g{}", 3u64 << 32 | 1);
    let keys: Vec<&str> = grouped.keys().map(RowKey::as_str).collect();
    assert_eq!(keys, ["unresolved", northern.as_str()], "army groups ordered by their total losses");
    assert_eq!(grouped.name(&RowKey::new(northern.clone())).and_then(TextValue::text).map(|t| t.as_str()), Some("Northern Group"));
    assert_eq!((bar(&grouped, &northern, jan_close), bar(&grouped, "unresolved", jan_close)), (Some(515), Some(2869)));
    assert_eq!((bar(&grouped, &northern, hour), bar(&grouped, "unresolved", hour)), (Some(355), Some(0)), "a part with no row in a held month is zero, as the game's page sums it");
}

struct EquipmentDefs;

impl dataset::definitions::DefinitionSource for EquipmentDefs {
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

    fn define_i32(&self, section: &str, name: &str) -> Result<i32, String> {
        match (section, name) {
            ("NGame", "COMBAT_LOG_MAX_MONTHS") => Ok(12),
            _ => Err(format!("{section}.{name} is not defined")),
        }
    }

    fn equipment_archetype(&self, token: &str) -> Result<Option<String>, String> {
        Ok(match token {
            "zq_rifle_1" => Some("zq_rifle".to_owned()),
            "zq_truck_1" => Some("zq_truck".to_owned()),
            _ => None,
        })
    }

    fn digest(&self, hash: &mut dataset::definitions::Hasher) {
        hash.update(b"p18-equipment-defs");
    }
}

const JAN_DATE: i32 = LOSSES_JAN_END - 20;
const JAN_FIRST_DAY: i32 = 5;
const LATE_FEB: i32 = LOSSES_FEB_START + 6;

fn variant(id: u64) -> u64 {
    id << 32 | u64::from(COMBAT_LOG_VARIANT_TYPE)
}

fn equipment_campaign() -> Campaign {
    let recording = recording(2, move |synthetic, _| equipment_tables(synthetic));
    Campaign { facts: equipment_facts(), recording, stretches: vec![(0, JAN_FIRST_DAY, LOSSES_FEB_START + 7)], span: Span::new(JAN_FIRST_DAY, LOSSES_FEB_START + 7).unwrap(), witnessed: BTreeMap::new() }
}

fn equipment_facts() -> Facts {
    let mut names = dataset::Names::default();
    names.insert("zq_rifle", "Rifles");
    Facts { names: Arc::new(names), definitions: Arc::new(dataset::definitions::Definitions::with_source(Arc::new(EquipmentDefs))), ..Facts::default() }
}

fn equipment_tables(synthetic: &mut replay_journal::synthetic::Synthetic) {
    snapshot(synthetic, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }]);
    snapshot(synthetic, TableId::TagHolders, &[holder("KRR", 0, 0, 100), holder("MNN", 1, 1, 101)]);
    snapshot(synthetic, TableId::CountryLinks, &[CountryLinkRow { id: 100, canonical_slot: 0 }, CountryLinkRow { id: 101, canonical_slot: 1 }]);
    played(synthetic, 100, &[100, 101]);
    snapshot(
        synthetic,
        TableId::OrdersGroups,
        &[
            OrdersGroupRow { handle: 1u64 << 32 | 1, country: 100, is_army_group: 0, parent: 3u64 << 32 | 1, ..OrdersGroupRow::default() },
            OrdersGroupRow { handle: 2u64 << 32 | 1, country: 100, is_army_group: 0, parent: 9u64 << 32 | 1, ..OrdersGroupRow::default() },
            OrdersGroupRow { handle: 3u64 << 32 | 1, country: 100, is_army_group: 1, name: Recorded::Value(Some(b"Northern Group".to_vec())), ..OrdersGroupRow::default() },
        ],
    );
    snapshot(synthetic, TableId::CombatLogGroups, &[CombatLogGroupRow { country: 100, group: 1u64 << 32 | 1, ordinal: 0 }, CombatLogGroupRow { country: 100, group: 2u64 << 32 | 1, ordinal: 1 }]);
    let header = |group: u32, kind: u8, ordinal: u32, date: i32| CombatLogMonthRow { country: 100, group, kind, ordinal, reason: 0, date, allow_zero: false };
    snapshot(synthetic, TableId::CombatLogMonths, &[header(1, 0, 0, JAN_DATE), header(1, 0, 1, LOSSES_FEB_START), header(1, 5, 2, JAN_DATE), header(2, 0, 0, JAN_DATE), header(2, 0, 1, LATE_FEB)]);
    let jan = game_model::calendar::month_index(JAN_DATE).rem_euclid(12) as u16;
    let listed = |variant: u32, amount_raw: i64| CombatLogEquipmentRow { country: 100, group: 1, kind: 0, month: jan, variant, date: JAN_DATE, amount_raw };
    snapshot(synthetic, TableId::CombatLogEquipment, &[listed(7, 150_000), listed(8, 250_000)]);
    snapshot(synthetic, TableId::CombatLogDropped, &[CombatLogDroppedRow { country: 100, group: 2, kind: 0, month: jan, variant: 7, date: Recorded::Value(JAN_DATE), amount: Recorded::Value(100_000) }]);
    snapshot(synthetic, TableId::CombatLogEnemyEquipment, &[CombatLogEnemyEquipmentRow { country: 100, group: 1, month: 2, ordinal: 0, variant: variant(9), amount_raw: 300_000 }]);
    snapshot(synthetic, TableId::SliceReads, &[SliceReadRow { table: TableId::CombatLogEquipment.index() as u32, owner: 100, sample_hour: LOSSES_FEB_START }]);
    let design = |id: u64, token: u32| VariantDefinitionRow { id: variant(id), equipment_token: token, ..VariantDefinitionRow::default() };
    snapshot(synthetic, TableId::VariantDefinitions, &[design(7, 70), design(8, 80), design(9, 90)]);
    snapshot(
        synthetic,
        TableId::LexicalTokens,
        &[
            LexicalTokenRow { token: 70, literal: b"zq_rifle_1".to_vec() },
            LexicalTokenRow { token: 80, literal: b"zq_truck_1".to_vec() },
            LexicalTokenRow { token: 90, literal: b"zq_tank_1".to_vec() },
        ],
    );
}

const START_GONE: i32 = LOSSES_JAN_END + 2;
const START_BACK: i32 = LOSSES_JAN_END + 4;

fn started_tables(synthetic: &mut replay_journal::synthetic::Synthetic, hour: i32, back: Option<i32>) {
    equipment_tables(synthetic);
    snapshot(synthetic, TableId::CombatLogManpower, &[CombatLogManpowerRow { country: 100, group: 1, ordinal: 0, reason: 0, date: JAN_DATE, losses_0: 420, losses_1: 80, losses_2: 15 }]);
    let start = match back {
        _ if hour < START_GONE => Some(LOSSES_JAN_END),
        Some(start) if hour >= START_BACK => Some(start),
        _ => None,
    };
    match start {
        Some(start) => snapshot(synthetic, TableId::Campaign, &[CampaignRow { id: b"campaign".to_vec(), start: Some(start).into() }]),
        None => snapshot::<CampaignRow>(synthetic, TableId::Campaign, &[]),
    }
}

fn land_month_instances() -> Vec<(Registration, dataset::Instance)> {
    let mut all: Vec<(Registration, dataset::Instance)> = losses_month_totals::STACK
        .choices
        .iter()
        .map(|stack| (Registration::Chain(&losses_month_totals::DATASET), LOSSES_MONTH_TOTALS.instance(LOSSES_MONTH_TOTALS.params([("stack", *stack)]).unwrap())))
        .collect();
    for ledger in equipment_losses_months::LEDGER.choices {
        for stack in equipment_losses_months::STACK.choices {
            all.push((Registration::Chain(&equipment_losses_months::DATASET), EQUIPMENT_LOSSES_MONTHS.instance(EQUIPMENT_LOSSES_MONTHS.params([("ledger", *ledger), ("stack", *stack)]).unwrap())));
        }
    }
    all.push((Registration::Stream(&losses_months::DATASET), LOSSES_MONTHS.instance(LOSSES_MONTHS.defaults())));
    all
}

#[test]
fn a_month_fold_keeps_the_campaign_start_across_a_handover_or_a_load_once_its_row_is_gone_and_judges_again_when_it_changes() {
    let (first, last) = (LOSSES_JAN_END, LOSSES_FEB_START + 3);
    let recording = recording(2, |synthetic, hour| started_tables(synthetic, hour as i32, Some(700)));
    let campaign = Campaign { facts: equipment_facts(), recording, stretches: vec![(0, first, last)], span: Span::new(first, last).unwrap(), witnessed: BTreeMap::new() };
    let jan = month_bucket(JAN_DATE);
    let ground = format!("s0/m{jan}/ground");
    let totals = dataset_fixtures::states(&campaign, Registration::Chain(&losses_month_totals::DATASET), &LOSSES_MONTH_TOTALS.instance(LOSSES_MONTH_TOTALS.defaults()));
    assert_eq!(
        whole_at(&totals[&(START_BACK - 1)], &ground, "amount"),
        Some(420),
        "the recording began at the campaign's own start, read before the Campaign row was gone, so January is read whole: {:?}",
        amount_at(&totals[&(START_BACK - 1)], &ground)
    );
    assert!(
        matches!(amount_at(&totals[&START_BACK], &ground), Some(widget_data::Value::Partial { reason, .. }) if reason.as_str() == losses_month_totals::READ_LATE),
        "a start that comes back before the recording began makes January read late at that hour, though nothing else changed: {:?}",
        amount_at(&totals[&START_BACK], &ground)
    );
    let read = dataset_fixtures::series(&campaign, Registration::Stream(&losses_months::DATASET), &LOSSES_MONTHS.instance(LOSSES_MONTHS.defaults()));
    let key = views::series::part_key(0, GROUND_PART);
    assert_eq!(read.at(START_BACK - 1, key), Held::Value(420));
    assert_eq!(read.at(START_BACK, key), Held::AtLeast(420, Arc::from(losses_month_totals::READ_LATE)), "the month so far is judged again when the start changes");
    for (registration, instance) in land_month_instances() {
        dataset_fixtures::hands_over(&campaign, registration, &instance).unwrap_or_else(|why| panic!("{instance}: {why}"));
    }

    let recording = dataset::testing::recording_runs(&[(first, 4), (first + 4, 9)], |synthetic, run, ordinal| started_tables(synthetic, first + 4 * run as i32 + ordinal as i32, None));
    let loaded = Campaign { facts: equipment_facts(), recording, stretches: vec![(0, first, first + 3), (1, first + 4, last)], span: Span::new(first, last).unwrap(), witnessed: BTreeMap::new() };
    for (registration, instance) in land_month_instances() {
        dataset_fixtures::carries_over_a_load(&loaded, registration, &instance).unwrap_or_else(|why| panic!("{instance}: {why}"));
    }
}

fn played(synthetic: &mut replay_journal::synthetic::Synthetic, viewing: i32, countries: &[u32]) {
    snapshot(synthetic, TableId::CombatLogState, &[CombatLogStateRow { viewing_country_raw: viewing, prune_observed: 0 }]);
    let players: Vec<PlayerRow> = countries.iter().enumerate().map(|(at, &country)| PlayerRow { ordinal: Recorded::Value(at as u32), id: at as i32 + 1, country, ..PlayerRow::default() }).collect();
    snapshot(synthetic, TableId::Players, &players);
}

#[test]
fn a_country_no_one_plays_has_only_its_battles_against_players_in_the_games_log_so_its_empty_month_is_not_zero() {
    let switched = LOSSES_FEB_START + 4;
    let recording = recording(3, move |synthetic, hour| {
        let hour = hour as i32;
        snapshot(synthetic, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }, TagNameRow { number: 2, tag: b"QQQ".to_vec() }]);
        snapshot(synthetic, TableId::TagHolders, &[holder("KRR", 0, 0, 100), holder("MNN", 1, 1, 101), holder("QQQ", 2, 2, 102)]);
        snapshot(synthetic, TableId::CountryLinks, &[CountryLinkRow { id: 100, canonical_slot: 0 }, CountryLinkRow { id: 101, canonical_slot: 1 }, CountryLinkRow { id: 102, canonical_slot: 2 }]);
        let players: &[u32] = if hour >= switched { &[100, 102] } else { &[100] };
        played(synthetic, 100, players);
        snapshot(synthetic, TableId::OrdersGroups, &[OrdersGroupRow { handle: 1u64 << 32 | 1, country: 101, is_army_group: 0, ..OrdersGroupRow::default() }]);
        snapshot(synthetic, TableId::CombatLogGroups, &[CombatLogGroupRow { country: 101, group: 1u64 << 32 | 1, ordinal: 0 }]);
        snapshot(synthetic, TableId::CombatLogManpower, &[CombatLogManpowerRow { country: 101, group: 1, ordinal: 0, reason: 0, date: LOSSES_FEB_START + 1, losses_0: 310, losses_1: 0, losses_2: 0 }]);
    });
    let facts = Facts { definitions: Arc::new(dataset::definitions::Definitions::with_source(Arc::new(EquipmentDefs))), ..Facts::default() };
    let campaign = Campaign { facts, recording, stretches: vec![(0, JAN_FIRST_DAY, LOSSES_FEB_START + 7)], span: Span::new(JAN_FIRST_DAY, LOSSES_FEB_START + 7).unwrap(), witnessed: BTreeMap::new() };
    let (jan, feb) = (month_bucket(JAN_DATE), month_bucket(LOSSES_FEB_START));
    let not_logged = |value: Option<widget_data::Value>| matches!(value, Some(widget_data::Value::NotRecorded(why)) if why.as_str() == losses_month_totals::NOT_LOGGED);

    let totals = dataset_fixtures::states(&campaign, Registration::Chain(&losses_month_totals::DATASET), &LOSSES_MONTH_TOTALS.instance(LOSSES_MONTH_TOTALS.defaults()));
    let at = &totals[&(LOSSES_FEB_START + 6)];
    assert!(at.missing.is_none(), "{:?}", at.missing);
    assert_eq!(amount_at(at, &format!("s0/m{jan}/")), Some(widget_data::Value::known(Fixed::ZERO)), "the played country's log holds every battle it fought, so a month read from its first day with nothing in it is zero");
    assert!(not_logged(amount_at(at, &format!("s1/m{jan}/"))), "a country no one plays with nothing in its log is not zero: {:?}", amount_at(at, &format!("s1/m{jan}/")));
    assert!(
        matches!(amount_at(at, &format!("s1/m{feb}/ground")), Some(widget_data::Value::Partial { bound: widget_data::Bound::AtLeast, .. })),
        "what the log holds for a country no one plays is a lower bound: {:?}",
        amount_at(at, &format!("s1/m{feb}/ground"))
    );
    assert!(not_logged(amount_at(at, &format!("s2/m{feb}/"))), "a country played only from part way through the month was not logged for all of it");
    assert!(not_logged(amount_at(at, &format!("s2/m{jan}/"))));

    let read = dataset_fixtures::series(&campaign, Registration::Stream(&losses_months::DATASET), &LOSSES_MONTHS.instance(LOSSES_MONTHS.defaults()));
    let key = views::series::part_key;
    let hour = LOSSES_FEB_START + 6;
    assert_eq!(read.at(hour, key(0, GROUND_PART)), Held::Value(0));
    assert!(matches!(read.at(hour, key(1, GROUND_PART)), Held::AtLeast(310, _)), "{:?}", read.at(hour, key(1, GROUND_PART)));
    assert!(matches!(read.at(hour, key(1, AIR_PART)), Held::Missing(_)));
    assert!(matches!(read.at(LOSSES_FEB_START + 2, key(2, GROUND_PART)), Held::Missing(_)), "before anyone plays it, its month so far is not zero");
    assert!(matches!(read.at(hour, key(2, GROUND_PART)), Held::Missing(why) if why.as_ref() == losses_month_totals::NOT_LOGGED), "played from part way through the month, its month so far still misses the battles of the hours no one played it");

    let loaded = |handed: i32| {
        let recording = dataset::testing::recording_runs(&[(LOSSES_FEB_START, 6), (LOSSES_FEB_START + 5, 5)], move |synthetic, _, ordinal| {
            let hour = LOSSES_FEB_START + ordinal as i32;
            snapshot(synthetic, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }]);
            snapshot(synthetic, TableId::TagHolders, &[holder("KRR", 0, 0, 100), holder("MNN", 1, 1, 101)]);
            snapshot(synthetic, TableId::CountryLinks, &[CountryLinkRow { id: 100, canonical_slot: 0 }, CountryLinkRow { id: 101, canonical_slot: 1 }]);
            played(synthetic, 100, if hour >= LOSSES_FEB_START + 3 { &[100, 101] } else { &[100] });
            snapshot(synthetic, TableId::OrdersGroups, &[OrdersGroupRow { handle: 1u64 << 32 | 1, country: 101, is_army_group: 0, ..OrdersGroupRow::default() }]);
            snapshot(synthetic, TableId::CombatLogGroups, &[CombatLogGroupRow { country: 101, group: 1u64 << 32 | 1, ordinal: 0 }]);
            snapshot(synthetic, TableId::CombatLogManpower, &[CombatLogManpowerRow { country: 101, group: 1, ordinal: 0, reason: 0, date: LOSSES_FEB_START + 1, losses_0: 310, losses_1: 0, losses_2: 0 }]);
        });
        let campaign = Campaign { facts: Facts::default(), recording, stretches: vec![(0, LOSSES_FEB_START, LOSSES_FEB_START + 5), (1, LOSSES_FEB_START + 5, LOSSES_FEB_START + 9)], span: Span::new(LOSSES_FEB_START, LOSSES_FEB_START + 9).unwrap(), witnessed: BTreeMap::new() };
        dataset_fixtures::across_a_load(&campaign, Registration::Stream(&losses_months::DATASET), &LOSSES_MONTHS.instance(LOSSES_MONTHS.defaults()), (0, LOSSES_FEB_START), (1, LOSSES_FEB_START + 5, LOSSES_FEB_START + 9), handed)
    };
    let taken_up = loaded(LOSSES_FEB_START + 5);
    assert!(
        matches!(taken_up.series.get(&key(1, GROUND_PART)), Some(Held::AtLeast(310, why)) if why.as_ref() == losses_month_totals::NOT_LOGGED),
        "a load that takes up the hour of the load keeps the month's unplayed hours: {:?}",
        taken_up.series.get(&key(1, GROUND_PART))
    );
}

#[test]
fn with_no_local_player_the_game_logs_the_observed_country_and_the_players_and_says_so_when_the_observed_country_was_not_recorded() {
    let campaign = |observed: bool| {
        let recording = recording(3, move |synthetic, _| {
            snapshot(synthetic, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }, TagNameRow { number: 2, tag: b"QQQ".to_vec() }]);
            snapshot(synthetic, TableId::TagHolders, &[holder("KRR", 0, 0, 100), holder("MNN", 1, 1, 101), holder("QQQ", 2, 2, 102)]);
            snapshot(synthetic, TableId::CountryLinks, &[CountryLinkRow { id: 100, canonical_slot: 0 }, CountryLinkRow { id: 101, canonical_slot: 1 }, CountryLinkRow { id: 102, canonical_slot: 2 }]);
            played(synthetic, -1, &[100]);
            if observed {
                snapshot(synthetic, TableId::LocalPlayer, &[replay_data::rows::LocalPlayerRow { country: 0, observer_country: 101 }]);
            }
            snapshot::<OrdersGroupRow>(synthetic, TableId::OrdersGroups, &[]);
            snapshot::<CombatLogGroupRow>(synthetic, TableId::CombatLogGroups, &[]);
            snapshot::<CombatLogManpowerRow>(synthetic, TableId::CombatLogManpower, &[]);
        });
        let facts = Facts { definitions: Arc::new(dataset::definitions::Definitions::with_source(Arc::new(EquipmentDefs))), ..Facts::default() };
        Campaign { facts, recording, stretches: vec![(0, JAN_FIRST_DAY, LOSSES_FEB_START + 7)], span: Span::new(JAN_FIRST_DAY, LOSSES_FEB_START + 7).unwrap(), witnessed: BTreeMap::new() }
    };
    let jan = month_bucket(JAN_DATE);
    let zero = Some(widget_data::Value::known(Fixed::ZERO));
    let totals = |observed: bool| dataset_fixtures::states(&campaign(observed), Registration::Chain(&losses_month_totals::DATASET), &LOSSES_MONTH_TOTALS.instance(LOSSES_MONTH_TOTALS.defaults()));
    let seen = totals(true);
    let at = &seen[&(LOSSES_FEB_START + 6)];
    assert_eq!(amount_at(at, &format!("s0/m{jan}/")), zero, "a human player's country is logged");
    assert_eq!(amount_at(at, &format!("s1/m{jan}/")), zero, "with no local player the game logs the country the viewer observes");
    assert!(matches!(amount_at(at, &format!("s2/m{jan}/")), Some(widget_data::Value::NotRecorded(why)) if why.as_str() == losses_month_totals::NOT_LOGGED), "a country no one plays or observes is not logged");
    let unseen = totals(false);
    let at = &unseen[&(LOSSES_FEB_START + 6)];
    assert!(
        matches!(amount_at(at, &format!("s1/m{jan}/")), Some(widget_data::Value::NotRecorded(why)) if why.as_str() == losses_month_totals::LOGGING_UNREAD),
        "with no local player and the observed country not recorded, whom the game logged is not known, never everyone"
    );
}

fn amount_at(state: &State, key: &str) -> Option<widget_data::Value> {
    let at = state.table.column("amount")?;
    state.table.row(&RowKey::new(key.to_owned()))?.cells[at].value().cloned()
}

fn items(units: i128) -> Option<widget_data::Value> {
    Some(widget_data::Value::known(Fixed::new(units, 5).unwrap()))
}

#[test]
fn land_equipment_losses_months_rolls_each_ledger_up_by_type_or_army_group_with_the_old_witness_rules() {
    let campaign = equipment_campaign();
    let (jan, feb) = (month_bucket(JAN_DATE), month_bucket(LOSSES_FEB_START));
    let hour = LOSSES_FEB_START + 3;
    let reg = Registration::Chain(&equipment_losses_months::DATASET);
    let at = |ledger: &str, stack: &str| dataset_fixtures::states(&campaign, reg, &EQUIPMENT_LOSSES_MONTHS.instance(EQUIPMENT_LOSSES_MONTHS.params([("ledger", ledger), ("stack", stack)]).unwrap()))[&hour].clone();

    let combat = at("combat", "type");
    assert!(combat.missing.is_none(), "{:?}", combat.missing);
    let keys: Vec<&str> = combat.table.rows().iter().map(|row| row.key.as_str()).collect();
    assert_eq!(keys.len(), 5, "{keys:?}");
    assert_eq!(amount_at(&combat, &format!("s1/m{jan}/")), items(0), "a country whose log held nothing for a month read from its first day lost nothing in it");
    assert_eq!(amount_at(&combat, &format!("s0/m{jan}/t:zq_rifle")), items(250_000), "a listed row and a kept dropped row of another army add up by type");
    assert_eq!(amount_at(&combat, &format!("s0/m{jan}/t:zq_truck")), items(250_000));
    assert_eq!(named(name_at(&combat, &format!("s0/m{jan}/t:zq_rifle"))), Some("Rifles".to_owned()));
    assert_eq!(named(name_at(&combat, &format!("s0/m{jan}/t:zq_truck"))), Some("zq_truck".to_owned()), "a type with no localisation entry shows its key");
    assert!(
        matches!(amount_at(&combat, &format!("s0/m{feb}/")), Some(widget_data::Value::NotRecorded(why)) if why.as_str().contains("after this country was last read")),
        "one army's month written after the latest read makes the whole month not recorded, though another army's month was read empty"
    );

    let grouped = at("combat", "army-group");
    let northern = format!("g{}", 3u64 << 32 | 1);
    assert_eq!(amount_at(&grouped, &format!("s0/m{jan}/{northern}")), items(400_000));
    assert_eq!(amount_at(&grouped, &format!("s0/m{jan}/unresolved")), items(100_000));

    let enemy = at("enemy", "type");
    assert_eq!(amount_at(&enemy, &format!("s0/m{jan}/unclassified")), items(300_000), "the enemy ledger reads the enemy rows of its month's ordinal");
    assert!(matches!(name_at(&enemy, &format!("s0/m{jan}/unclassified")), Some(TextValue::NotRecorded(_))), "a design with no equipment type is unclassified, never guessed");
    assert_eq!(enemy.table.rows().len(), 4, "the enemy rows, and each country's months with nothing in the ledger");

    let recovered = at("recovered", "type");
    let keys: Vec<&str> = recovered.table.rows().iter().map(|row| row.key.as_str()).collect();
    assert_eq!(keys, [format!("s0/m{jan}/"), format!("s0/m{feb}/"), format!("s1/m{jan}/"), format!("s1/m{feb}/")], "a ledger the log holds no month of lists each month read as empty, the month in progress so far");
    assert!(keys.iter().all(|key| amount_at(&recovered, key) == items(0)));
    let attrition = at("attrition", "type");
    assert!(attrition.missing.is_none());
    assert_eq!(attrition.table.rows().len(), 4);
}

#[test]
fn a_retired_army_s_month_read_before_the_game_prunes_its_log_keeps_the_figure_read() {
    let written = LOSSES_FEB_START + 2;
    let retired = LOSSES_FEB_START + 4;
    let recording = recording(2, move |synthetic, hour| {
        let hour = hour as i32;
        snapshot(synthetic, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }]);
        snapshot(synthetic, TableId::TagHolders, &[holder("KRR", 0, 0, 100)]);
        snapshot(synthetic, TableId::CountryLinks, &[CountryLinkRow { id: 100, canonical_slot: 0 }]);
        played(synthetic, 100, &[100]);
        let army = OrdersGroupRow { handle: 1u64 << 32 | 1, country: 100, is_army_group: 0, ..OrdersGroupRow::default() };
        let orders: &[OrdersGroupRow] = if hour < retired { std::slice::from_ref(&army) } else { &[] };
        snapshot(synthetic, TableId::OrdersGroups, orders);
        let pruned = hour > retired;
        let group = CombatLogGroupRow { country: 100, group: 1u64 << 32 | 1, ordinal: 0 };
        let groups: &[CombatLogGroupRow] = if pruned { &[] } else { std::slice::from_ref(&group) };
        snapshot(synthetic, TableId::CombatLogGroups, groups);
        let header = CombatLogMonthRow { country: 100, group: 1, kind: 0, ordinal: 0, reason: 0, date: written, allow_zero: false };
        let headers: &[CombatLogMonthRow] = if pruned || hour < written { &[] } else { std::slice::from_ref(&header) };
        snapshot(synthetic, TableId::CombatLogMonths, headers);
        let month = game_model::calendar::month_index(written).rem_euclid(12) as u16;
        let listed = CombatLogEquipmentRow { country: 100, group: 1, kind: 0, month, variant: 7, date: written, amount_raw: 150_000 };
        let rows: &[CombatLogEquipmentRow] = if hour == retired { std::slice::from_ref(&listed) } else { &[] };
        snapshot(synthetic, TableId::CombatLogEquipment, rows);
        snapshot::<CombatLogDroppedRow>(synthetic, TableId::CombatLogDropped, &[]);
        snapshot::<CombatLogEnemyEquipmentRow>(synthetic, TableId::CombatLogEnemyEquipment, &[]);
        let read = if hour >= retired { retired } else { LOSSES_FEB_START };
        snapshot(synthetic, TableId::SliceReads, &[SliceReadRow { table: TableId::CombatLogEquipment.index() as u32, owner: 100, sample_hour: read }]);
        snapshot(synthetic, TableId::VariantDefinitions, &[VariantDefinitionRow { id: variant(7), equipment_token: 70, ..VariantDefinitionRow::default() }]);
        snapshot(synthetic, TableId::LexicalTokens, &[LexicalTokenRow { token: 70, literal: b"zq_rifle_1".to_vec() }]);
    });
    let facts = Facts { definitions: Arc::new(dataset::definitions::Definitions::with_source(Arc::new(EquipmentDefs))), ..Facts::default() };
    let campaign = Campaign { facts, recording, stretches: vec![(0, LOSSES_FEB_START, LOSSES_FEB_START + 7)], span: Span::new(LOSSES_FEB_START, LOSSES_FEB_START + 7).unwrap(), witnessed: BTreeMap::new() };
    let states = dataset_fixtures::states(&campaign, Registration::Chain(&equipment_losses_months::DATASET), &EQUIPMENT_LOSSES_MONTHS.instance(EQUIPMENT_LOSSES_MONTHS.defaults()));
    let feb = month_bucket(written);
    assert!(
        matches!(amount_at(&states[&written], &format!("s0/m{feb}/")), Some(widget_data::Value::NotRecorded(why)) if why.as_str().contains("after this country was last read")),
        "the month is unknown while it is written after the country's latest read"
    );
    for hour in [retired, LOSSES_FEB_START + 7] {
        assert_eq!(amount_at(&states[&hour], &format!("s0/m{feb}/t:zq_rifle")), items(150_000), "hour {hour}: the read the collector took of a retired army's log before the game pruned it gives the month's figure, which the month keeps after the prune");
        assert_eq!(amount_at(&states[&hour], &format!("s0/m{feb}/")), None, "hour {hour}: the month is no longer unknown");
    }
}

#[test]
fn a_retired_army_s_months_stay_with_the_army_group_it_was_last_read_in_after_its_order_and_its_group_s_are_gone() {
    let (army, group) = (1u64 << 32 | 1, 3u64 << 32 | 1);
    let retired = LOSSES_FEB_START + 3;
    let pruned = LOSSES_FEB_START + 5;
    let last = LOSSES_FEB_START + 7;
    let recording = recording(2, move |synthetic, hour| {
        let hour = hour as i32;
        snapshot(synthetic, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }]);
        snapshot(synthetic, TableId::TagHolders, &[holder("KRR", 0, 0, 100)]);
        snapshot(synthetic, TableId::CountryLinks, &[CountryLinkRow { id: 100, canonical_slot: 0 }]);
        let orders = [
            OrdersGroupRow { handle: army, country: 100, is_army_group: 0, parent: group, ..OrdersGroupRow::default() },
            OrdersGroupRow { handle: group, country: 100, is_army_group: 1, name: Recorded::Value(Some(b"Northern Group".to_vec())), ..OrdersGroupRow::default() },
        ];
        snapshot(synthetic, TableId::OrdersGroups, if hour < retired { &orders[..] } else { &[] });
        let held = hour < pruned;
        let logged = CombatLogGroupRow { country: 100, group: army, ordinal: 0 };
        snapshot(synthetic, TableId::CombatLogGroups, if held { std::slice::from_ref(&logged) } else { &[] });
        let manpower = CombatLogManpowerRow { country: 100, group: 1, ordinal: 0, reason: 0, date: JAN_DATE, losses_0: 420, losses_1: 80, losses_2: 15 };
        snapshot(synthetic, TableId::CombatLogManpower, if held { std::slice::from_ref(&manpower) } else { &[] });
        let header = CombatLogMonthRow { country: 100, group: 1, kind: 0, ordinal: 0, reason: 0, date: JAN_DATE, allow_zero: false };
        snapshot(synthetic, TableId::CombatLogMonths, if held { std::slice::from_ref(&header) } else { &[] });
        let month = game_model::calendar::month_index(JAN_DATE).rem_euclid(12) as u16;
        let listed = CombatLogEquipmentRow { country: 100, group: 1, kind: 0, month, variant: 7, date: JAN_DATE, amount_raw: 150_000 };
        snapshot(synthetic, TableId::CombatLogEquipment, if held { std::slice::from_ref(&listed) } else { &[] });
        snapshot::<CombatLogDroppedRow>(synthetic, TableId::CombatLogDropped, &[]);
        snapshot::<CombatLogEnemyEquipmentRow>(synthetic, TableId::CombatLogEnemyEquipment, &[]);
        snapshot(synthetic, TableId::SliceReads, &[SliceReadRow { table: TableId::CombatLogEquipment.index() as u32, owner: 100, sample_hour: hour }]);
        snapshot(synthetic, TableId::VariantDefinitions, &[VariantDefinitionRow { id: variant(7), equipment_token: 70, ..VariantDefinitionRow::default() }]);
        snapshot(synthetic, TableId::LexicalTokens, &[LexicalTokenRow { token: 70, literal: b"zq_rifle_1".to_vec() }]);
    });
    let facts = Facts { definitions: Arc::new(dataset::definitions::Definitions::with_source(Arc::new(EquipmentDefs))), ..Facts::default() };
    let campaign = Campaign { facts, recording, stretches: vec![(0, LOSSES_FEB_START, last)], span: Span::new(LOSSES_FEB_START, last).unwrap(), witnessed: BTreeMap::new() };
    let jan = month_bucket(JAN_DATE);
    let (northern, unresolved) = (format!("s0/m{jan}/g{group}"), format!("s0/m{jan}/unresolved"));
    let totals = dataset_fixtures::states(&campaign, Registration::Chain(&losses_month_totals::DATASET), &LOSSES_MONTH_TOTALS.instance(LOSSES_MONTH_TOTALS.params([("stack", "army-group")]).unwrap()));
    let equipment = dataset_fixtures::states(&campaign, Registration::Chain(&equipment_losses_months::DATASET), &EQUIPMENT_LOSSES_MONTHS.instance(EQUIPMENT_LOSSES_MONTHS.params([("ledger", "combat"), ("stack", "army-group")]).unwrap()));
    for hour in [LOSSES_FEB_START + 1, retired, retired + 1, pruned, last] {
        let (totals, equipment) = (&totals[&hour], &equipment[&hour]);
        assert_eq!(figure_at(totals, &northern), Some(515), "hour {hour}: a retired army's month stays with the army group it was last read in");
        assert_eq!(named(name_at(totals, &northern)), Some("Northern Group".to_owned()), "hour {hour}: the army group keeps the name last read after the game deletes it");
        assert!(totals.table.row(&RowKey::new(unresolved.clone())).is_none(), "hour {hour}: a known army group is never re-filed as not read");
        assert_eq!(amount_at(equipment, &northern).and_then(|value| value.measured()), Fixed::new(150_000, 5).ok(), "hour {hour}: the equipment months keep the same army group");
        assert_eq!(named(name_at(equipment, &northern)), Some("Northern Group".to_owned()), "hour {hour}");
        assert!(equipment.table.row(&RowKey::new(unresolved.clone())).is_none(), "hour {hour}: the equipment months never re-file it as not read");
    }
}

#[test]
fn army_losses_by_month_equipment_view_draws_the_chosen_ledger_by_type_and_a_month_it_cannot_read_as_not_recorded() {
    let view: &View = &losses_months_view::EQUIPMENT;
    assert_eq!((view.kind, view.view, view.label), ("army-losses-by-month", "equipment", "Equipment"));
    let Program::TimeChart(stepping) = view.program else { panic!("the equipment view is a time chart") };
    let campaign = equipment_campaign();
    let hour = LOSSES_FEB_START + 3;
    let jan_close = game_model::calendar::month_last_hour(month_bucket(JAN_DATE));
    let slice = campaign_slice(&losses_months_campaign(), hour);
    let reg = Registration::Chain(&equipment_losses_months::DATASET);
    let table = Arc::new(dataset_fixtures::states(&campaign, reg, &EQUIPMENT_LOSSES_MONTHS.instance(EQUIPMENT_LOSSES_MONTHS.defaults()))[&hour].clone());
    let sides = [Side::Read(Arc::new(dataset::testing::holders_of(&country_labels(), 0))), Side::Read(table)];
    let beside = Beside::new(view.beside(), &sides);
    let options = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KRR"))))]).unwrap();
    assert_eq!((options.choice("ledger"), options.choice("stack"), options.choice("time")), ("combat", "type", "fold"), "the old defaults");
    let model = (stepping.project)(&options, &slice, &beside, hour).unwrap();
    assert_eq!(model.spec().months.map(|m| m.fold), Some(true));
    let keys: Vec<&str> = model.keys().map(RowKey::as_str).collect();
    assert_eq!(keys, ["t:zq_rifle", "t:zq_truck"]);
    assert!(matches!(model.answer(&RowKey::new("t:zq_rifle"), jan_close), Some(Answer::At { value, .. }) if value.exact() == Fixed::new(250_000, 5).ok()));
    assert!(matches!(model.answer(&RowKey::new("t:zq_truck"), hour), Some(Answer::Listed { value: widget_data::Value::NotRecorded(_), .. })), "February cannot be read, so every part of it is not recorded");
    let options = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("MNN"))))]).unwrap();
    let none = (stepping.project)(&options, &slice, &beside, hour).unwrap();
    assert_eq!((none.keys().len(), none.spec().empty.as_ref().map(|e| e.label())), (0, Some("Nothing Lost In Combat")), "a country with nothing in the ledger says so in a short label");
}

fn quiet_months_campaign(facts: Facts, stretches: Vec<(u32, i32, i32)>) -> Campaign {
    let fought = game_model::calendar::month_first_hour(month_bucket(LOSSES_JAN_END)) + 100;
    let recording = recording(5, move |synthetic, _| {
        snapshot(synthetic, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }]);
        snapshot(synthetic, TableId::TagHolders, &[holder("KRR", 0, 0, 100), holder("MNN", 1, 1, 101)]);
        snapshot(synthetic, TableId::CountryLinks, &[CountryLinkRow { id: 100, canonical_slot: 0 }, CountryLinkRow { id: 101, canonical_slot: 1 }]);
        played(synthetic, 100, &[100, 101]);
        snapshot(synthetic, TableId::OrdersGroups, &[OrdersGroupRow { handle: 1u64 << 32 | 1, country: 100, is_army_group: 0, ..OrdersGroupRow::default() }]);
        snapshot(synthetic, TableId::CombatLogGroups, &[CombatLogGroupRow { country: 100, group: 1u64 << 32 | 1, ordinal: 0 }]);
        snapshot(synthetic, TableId::CombatLogManpower, &[CombatLogManpowerRow { country: 100, group: 1, ordinal: 0, reason: 0, date: fought, losses_0: 420, losses_1: 80, losses_2: 15 }]);
    });
    let (first, last) = (stretches[0].1, stretches[stretches.len() - 1].2);
    Campaign { facts, recording, stretches, span: Span::new(first, last).unwrap(), witnessed: BTreeMap::new() }
}

#[test]
fn a_month_read_whole_with_nothing_in_the_combat_log_is_a_recorded_empty_month_and_a_month_the_recording_cannot_vouch_for_stays_not_recorded() {
    use game_model::calendar::{month_first_hour, month_last_hour};
    let jan = month_bucket(LOSSES_JAN_END);
    let (feb, mar, apr) = (jan + 1, jan + 2, jan + 3);
    let feb_close = month_last_hour(feb);
    let resumed = month_first_hour(mar) + 30;
    let last = month_first_hour(apr) + 5;
    let stretches = vec![(0, month_first_hour(jan) + 5, feb_close - 10), (0, feb_close + 10, resumed - 20), (0, resumed, last)];
    let retention = || Facts { definitions: Arc::new(dataset::definitions::Definitions::with_source(Arc::new(EquipmentDefs))), ..Facts::default() };
    let campaign = quiet_months_campaign(retention(), stretches.clone());
    let reg = Registration::Chain(&losses_month_totals::DATASET);
    let states = dataset_fixtures::states(&campaign, reg, &LOSSES_MONTH_TOTALS.instance(LOSSES_MONTH_TOTALS.defaults()));
    let at = &states[&last];
    assert!(at.missing.is_none(), "{:?}", at.missing);
    let mut keys: Vec<&str> = at.table.rows().iter().map(|row| row.key.as_str()).collect();
    keys.sort_unstable();
    let mut expected = [format!("s0/m{jan}/ground"), format!("s0/m{jan}/air"), format!("s0/m{jan}/navy"), format!("s1/m{jan}/")]
        .into_iter()
        .chain([feb, mar, apr].into_iter().flat_map(|month| [format!("s0/m{month}/"), format!("s1/m{month}/")]))
        .collect::<Vec<_>>();
    expected.sort_unstable();
    assert_eq!(keys, expected, "every month from the first, to the one in progress");
    assert_eq!(whole_at(at, &format!("s0/m{jan}/ground"), "amount"), Some(420));
    assert_eq!(amount_at(at, &format!("s1/m{jan}/")), Some(widget_data::Value::known(Fixed::ZERO)), "a country whose log held nothing at the last hour of a month read from its first day lost nothing in it");
    for slot in [0, 1] {
        assert!(
            matches!(amount_at(at, &format!("s{slot}/m{feb}/")), Some(widget_data::Value::NotRecorded(why)) if why.as_str().contains("last hour was not read")),
            "slot {slot}: February's last hour was not read, so nothing so far does not say nothing in the month"
        );
        assert!(
            matches!(amount_at(at, &format!("s{slot}/m{mar}/")), Some(widget_data::Value::NotRecorded(why)) if why.as_str().contains("first day")),
            "slot {slot}: March was read only from after its first day, so an army disbanded in the gap may be missing; it is not recorded, never zero"
        );
        assert_eq!(amount_at(at, &format!("s{slot}/m{apr}/")), Some(widget_data::Value::known(Fixed::ZERO)), "slot {slot}: April, read from its first day, has nothing so far");
    }
    assert_eq!(amount_at(&states[&(feb_close - 10)], &format!("s1/m{feb}/")), Some(widget_data::Value::known(Fixed::ZERO)), "while February runs, nothing so far reads as zero so far");

    let unknown = dataset_fixtures::states(&quiet_months_campaign(Facts::default(), stretches.clone()), reg, &LOSSES_MONTH_TOTALS.instance(LOSSES_MONTH_TOTALS.defaults()));
    assert!(
        matches!(amount_at(&unknown[&last], &format!("s1/m{jan}/")), Some(widget_data::Value::NotRecorded(why)) if why.as_str().contains("Combat Log")),
        "without the game's retention the recording cannot say the game did not delete the month's entries"
    );

    let view: &View = &losses_months_view::DEFAULT;
    let Program::TimeChart(stepping) = view.program else { panic!("army losses by month is a time chart") };
    let slice = slice_from(&campaign, stretches[0].1, last);
    let holders = Side::Read(Arc::new(dataset::testing::holders_of(&country_labels(), 0)));
    let options = |tag: &str| view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from(tag))))]).unwrap();
    let draw = |state: &State, tag: &str, hour: i32| {
        let sides = [holders.clone(), Side::Read(Arc::new(state.clone()))];
        (stepping.project)(&options(tag), &slice, &Beside::new(view.beside(), &sides), hour).unwrap()
    };
    let krr = draw(at, "KRR", last);
    assert_eq!(bar(&krr, "ground", month_last_hour(jan)), Some(420));
    assert!(matches!(krr.answer(&RowKey::new("ground"), month_last_hour(mar)), Some(Answer::Listed { value: widget_data::Value::NotRecorded(_), .. })), "a month the recording cannot vouch for stays not recorded");
    let mnn_quiet = draw(&states[&(feb_close - 10)], "MNN", feb_close - 10);
    assert_eq!((mnn_quiet.keys().len(), mnn_quiet.spec().empty.as_ref().map(|e| e.label())), (0, Some("No Manpower Lost")), "a country that lost nothing is the empty state, not a chart of zeros");
    let mnn = draw(at, "MNN", last);
    assert_eq!((mnn.keys().len(), mnn.spec().empty.as_ref().map(|e| e.label())), (0, Some(widget_data::missing::BLANK_VALUE)), "nothing lost in January does not say nothing was lost in a March the recording cannot vouch for: the body is a dash");

    let mut old = Table::new(LOSSES_MONTH_TOTALS.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    for (part, amount) in [("ground", 420), ("air", 80), ("navy", 15)] {
        let n = |v: i64| Cell::Value(widget_data::Value::known(Fixed::integer(i128::from(v))));
        old.push(RowKey::new(format!("s0/m{jan}/{part}")), vec![n(0), n(i64::from(jan)), Cell::Text(known(part)), Cell::Text(known(part)), n(amount)]).unwrap();
    }
    let old = State::new(old);
    let krr_old = draw(&old, "KRR", last);
    assert_eq!(bar(&krr_old, "ground", month_last_hour(jan)), Some(420));
    let mar_old = krr_old.answer(&RowKey::new("ground"), month_last_hour(mar));
    assert!(!matches!(mar_old, Some(Answer::At { hour, .. }) if hour >= month_first_hour(mar)), "a version-1 form lists no quiet month, and none is read as zero: {mar_old:?}");
    assert_eq!(draw(&old, "MNN", last).spec().empty.as_ref().map(|e| e.label()), Some("No Manpower Lost"), "a version-1 form reads as it did");
}
