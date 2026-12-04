use std::collections::BTreeMap;
use std::sync::Arc;

use bake::testing::{Dark, Held};
use dataset::definitions::{Decision, DefinitionSource, Definitions, Focus, Goal, Idea, LeaderTrait, Operation, TokenOf};
use dataset::level::RECORDED;
use dataset::stream::Reading;
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Dataset, Facts, Fold, Hour, Identities, Identity, Instance, NAME, Names, Registration, State};
use native_production::{losses, losses_view, produced, produced_view, stockpile, stockpile_view};
use replay_data::rows::{
    CountryAppearanceRow, CountryLinkRow, EquipmentDestructionCause, EquipmentDomain, EquipmentLossCoverageRow, EquipmentLossTotalRow, LexicalTokenRow, LogisticsEquipmentRow, ProducedValueRow,
    ProductionLineRow, Recorded, ShipLossRow, StockByVariantRow, TableId, TagHolderRow, TagNameRow, VariantDefinitionRow,
};
use timeline::Span;
use views::series::{self, part_key};
use views::{Beside, OptionValue, Population, Program, Side};
use widget_breakdown::{BreakdownModel, Form, child_key};
use widget_core::model::{Cell, Column, Paint, RowKey, Table, Valid};
use widget_core::{Bound, Fixed, Reason, Text, TextValue, Value};
use widget_table::{TableModel, TableState};

const KQA: u32 = 300;
const KQB: u32 = 301;
const STRAY: u32 = 399;

const BASE_HOUR: i32 = 0;

fn variant_handle(id: u32) -> u64 {
    let low = (0..=200_u32).find(|&t| EquipmentLossTotalRow::variant_id((1_u64 << 32) | u64::from(t)).is_some()).expect("variant reference type");
    (u64::from(id) << 32) | u64::from(low)
}

fn identities() -> Identities {
    let mut ids = Identities::default();
    ids.known(0, BASE_HOUR + 200);
    for (tag, name, index) in [("KQA", "Keqqa Federation", 0), ("KQB", "Keqqb League", 1)] {
        ids.push(tag, 0, Identity { name: TextValue::Known(Text::new(name).unwrap()), paint: Paint::Series(index), art: Some(dataset::art::flag([tag], tag)) });
    }
    ids
}

struct LossDefs {
    type_icons: bool,
}

impl DefinitionSource for LossDefs {
    fn equipment_type_icon(&self, archetype: &str, _: Option<&str>) -> Result<Option<String>, String> {
        Ok((self.type_icons && archetype == "zq_cannon_arch").then(|| "GFX_zq_cannon_type".to_owned()))
    }

    fn idea(&self, _: &str) -> Result<Option<Idea>, String> {
        Ok(None)
    }

    fn idea_category(&self, _: &str) -> Result<Option<String>, String> {
        Ok(None)
    }

    fn decision(&self, _: &str) -> Result<Option<Decision>, String> {
        Ok(None)
    }

    fn focus(&self, _: &str) -> Result<Option<Focus>, String> {
        Ok(None)
    }

    fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> {
        Ok(None)
    }

    fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> {
        Ok(None)
    }

    fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> {
        Ok(None)
    }

    fn operation(&self, _: &str) -> Result<Option<Operation>, String> {
        Ok(None)
    }

    fn define_i32(&self, section: &str, name: &str) -> Result<i32, String> {
        if section == "NGame" && name == "COMBAT_LOG_MAX_MONTHS" {
            Ok(19)
        } else {
            Err(format!("{section}.{name} not defined"))
        }
    }

    fn digest(&self, hash: &mut dataset::definitions::Hasher) {
        hash.update(b"native-production-output-defs-v1");
    }
}

fn names() -> Names {
    let mut names = Names::default();
    names.insert("zq_carbine_arch", "Zeqq Carbines");
    names.insert("zq_cannon_arch", "Zeqq Cannons");
    names.insert("zq_skiff_arch", "Zeqq Skiffs");
    names.insert("zq_glider_arch", "Zeqq Gliders");
    names.insert("LEDGER_CHART_DAMAGED_CONVOYS", "Convoys sunk");
    names.insert("LEND_LEASE_DETAILS_EQUIPMENT_SUNK", "Lend-lease sunk");
    names.insert("COMBAT_LOG_EQ_LOST_ATTR_OTHER", "Attrition (other)");
    names
}

fn output_campaign() -> Campaign {
    let rifle_a = variant_handle(11);
    let rifle_b = variant_handle(12);
    let cannon_v = variant_handle(13);
    let ship_v = variant_handle(14);
    let air_v = variant_handle(15);
    let untyped_v = variant_handle(16);

    let tags = [TagNameRow { number: 0, tag: b"KQA".to_vec() }, TagNameRow { number: 1, tag: b"KQB".to_vec() }];
    let appearance = [CountryAppearanceRow { country: KQA, ..Default::default() }, CountryAppearanceRow { country: KQB, ..Default::default() }];
    let lexical = [
        LexicalTokenRow { token: 41, literal: b"zq_carbine_arch".to_vec() },
        LexicalTokenRow { token: 42, literal: b"zq_cannon_arch".to_vec() },
        LexicalTokenRow { token: 43, literal: b"zq_skiff_arch".to_vec() },
        LexicalTokenRow { token: 44, literal: b"zq_glider_arch".to_vec() },
    ];
    let variants = [
        VariantDefinitionRow { id: rifle_a, equipment_token: 41, archetype_token: 41, creator_link: KQA, classifier_flags: EquipmentDomain::Land.flags(), display_name: b"Keqqa Mk1".to_vec(), icon_active: 1, icon_kind: 0, icon: b"GFX_zq_mk1".to_vec(), ..Default::default() },
        VariantDefinitionRow { id: rifle_b, equipment_token: 41, archetype_token: 41, creator_link: KQA, classifier_flags: EquipmentDomain::Land.flags(), display_name: b"Keqqa Mk2".to_vec(), icon_active: 1, icon_kind: 0, icon: b"GFX_zq_mk2".to_vec(), ..Default::default() },
        VariantDefinitionRow { id: cannon_v, equipment_token: 42, archetype_token: 42, creator_link: KQA, classifier_flags: EquipmentDomain::Land.flags(), display_name: b"Boomer".to_vec(), icon_active: 1, icon_kind: 0, icon: b"GFX_zq_boomer".to_vec(), ..Default::default() },
        VariantDefinitionRow { id: ship_v, equipment_token: 43, archetype_token: 43, creator_link: KQA, classifier_flags: EquipmentDomain::Naval.flags(), display_name: b"Wave Runner".to_vec(), icon_active: 1, icon_kind: 0, icon: b"GFX_zq_skiff".to_vec(), ..Default::default() },
        VariantDefinitionRow { id: air_v, equipment_token: 44, archetype_token: 44, creator_link: KQA, classifier_flags: EquipmentDomain::Air.flags(), display_name: b"Sky Dart".to_vec(), icon_active: 1, icon_kind: 0, icon: b"GFX_zq_dart".to_vec(), ..Default::default() },
        VariantDefinitionRow { id: untyped_v, equipment_token: 0, archetype_token: 0, creator_link: KQB, display_name: b"Mystery Box".to_vec(), ..Default::default() },
    ];

    let recording = recording(1, |synthetic, h| {
        let abs_hour = BASE_HOUR + i32::try_from(h).unwrap();
        let swapped = h >= 12;
        let (slot_a, slot_b) = if swapped { (1_u32, 0_u32) } else { (0_u32, 1_u32) };
        let holders: Vec<TagHolderRow> = vec![holder("KQA", 0, slot_a, KQA), holder("KQB", 1, slot_b, KQB)];
        let links = [CountryLinkRow { id: KQA, canonical_slot: slot_a }, CountryLinkRow { id: KQB, canonical_slot: slot_b }];
        snapshot(synthetic, TableId::TagNames, &tags);
        snapshot(synthetic, TableId::TagHolders, &holders);
        snapshot(synthetic, TableId::CountryLinks, &links);
        snapshot(synthetic, TableId::CountryAppearance, &appearance);
        snapshot(synthetic, TableId::LexicalTokens, &lexical);
        snapshot(synthetic, TableId::VariantDefinitions, &variants);

        if h != 5 {
            let produced_rows = [
                ProducedValueRow { country: ProducedValueRow::CLOCK, archetype: 0, since: Some(BASE_HOUR), as_of: Some(abs_hour), ..Default::default() },
                ProducedValueRow { country: KQA, archetype: 41, ic_without_refits: Recorded::Value(999_999), ..Default::default() },
                ProducedValueRow { country: KQA, archetype: ProducedValueRow::WHOLE, ic_without_refits: Recorded::Value(1_000_000 + i64::from(h) * 50_000), ic_without_refits_reason: ProducedValueRow::KNOWN, ..Default::default() },
                ProducedValueRow {
                    country: KQB,
                    archetype: ProducedValueRow::WHOLE,
                    ic_without_refits: if h == 3 { Recorded::NotRecorded } else { Recorded::Value(600_000) },
                    ic_without_refits_reason: if h == 3 { ProducedValueRow::LOST_OUTPUT } else { ProducedValueRow::KNOWN },
                    ..Default::default()
                },
                ProducedValueRow { country: STRAY, archetype: ProducedValueRow::WHOLE, ic_without_refits: Recorded::Value(888_888), ..Default::default() },
            ];
            snapshot(synthetic, TableId::ProducedValues, &produced_rows);
        }

        let mut stock_rows = vec![
            StockByVariantRow { slot: slot_a, variant: rifle_a, amount: Recorded::Value(50_000_000 + i64::from(h) * 1_000_000), positions: Recorded::Value(1) },
            StockByVariantRow { slot: slot_a, variant: rifle_b, amount: Recorded::Value(25_000_000), positions: Recorded::Value(1) },
            StockByVariantRow { slot: slot_a, variant: cannon_v, amount: Recorded::Value(10_000_000), positions: Recorded::Value(1) },
            StockByVariantRow { slot: slot_b, variant: cannon_v, amount: Recorded::Value(4_000_000), positions: Recorded::Value(1) },
        ];
        if h == 4 {
            stock_rows.push(StockByVariantRow { slot: slot_b, variant: untyped_v, amount: Recorded::Value(2_000_000), positions: Recorded::Value(1) });
        }
        if h != 5 {
            snapshot(synthetic, TableId::StockByVariant, &stock_rows);
        }
        let line_rows = [
            ProductionLineRow { handle: 1, country: KQA, kind: 0, variant: rifle_a, active_factories: 6, cost_raw: 100_000, speed_raw: 250_000, ..Default::default() },
            ProductionLineRow { handle: 2, country: KQA, kind: 1, variant: ship_v, active_factories: 2, cost_raw: 500_000, speed_raw: 100_000, ..Default::default() },
        ];
        snapshot(synthetic, TableId::ProductionLines, &line_rows);
        let logistics_rows = [
            LogisticsEquipmentRow { country: KQA, archetype: 1, token: 41, balance_raw: -120_000, stock_raw: 75_000_000, available_raw: Recorded::Value(Some(250_000)) },
            LogisticsEquipmentRow { country: KQA, archetype: 2, token: 42, balance_raw: 80_000, stock_raw: 100_000, available_raw: Recorded::Value(None) },
        ];
        snapshot(synthetic, TableId::LogisticsEquipment, &logistics_rows);

        if h != 5 {
            let mut loss_totals = vec![
                EquipmentLossTotalRow {
                    slot: slot_a,
                    country: KQA,
                    source: EquipmentLossTotalRow::DESTRUCTION + EquipmentDestructionCause::LandCombat as u8,
                    variant: Some(11),
                    total: Recorded::Value(12_000_000),
                    incomplete_from: None,
                    freed: Recorded::Value(0),
                },
                EquipmentLossTotalRow {
                    slot: slot_a,
                    country: KQA,
                    source: EquipmentLossTotalRow::DESTRUCTION + EquipmentDestructionCause::AirMissionAa as u8,
                    variant: Some(15),
                    total: Recorded::Value(3_000_000),
                    incomplete_from: if h >= 3 { Some(BASE_HOUR + 3) } else { None },
                    freed: Recorded::Value(0),
                },
                EquipmentLossTotalRow {
                    slot: slot_a,
                    country: KQA,
                    source: EquipmentLossTotalRow::COMBAT_LOG,
                    variant: Some(11),
                    total: Recorded::Value(9_000_000),
                    incomplete_from: None,
                    freed: Recorded::Value(0),
                },
                EquipmentLossTotalRow {
                    slot: slot_a,
                    country: KQA,
                    source: EquipmentLossTotalRow::SUNK_CONVOYS,
                    variant: None,
                    total: Recorded::Value(500_000),
                    incomplete_from: None,
                    freed: Recorded::Value(0),
                },
                EquipmentLossTotalRow {
                    slot: slot_a,
                    country: KQA,
                    source: EquipmentLossTotalRow::LEND_LEASE + 1,
                    variant: Some(13),
                    total: Recorded::Value(200_000),
                    incomplete_from: None,
                    freed: Recorded::Value(0),
                },
                EquipmentLossTotalRow {
                    slot: slot_a,
                    country: KQA,
                    source: 4,
                    variant: Some(11),
                    total: Recorded::Value(999_999),
                    incomplete_from: None,
                    freed: Recorded::Value(0),
                },
            ];
            if h >= 1 {
                loss_totals.push(EquipmentLossTotalRow {
                    slot: slot_b,
                    country: KQB,
                    source: EquipmentLossTotalRow::DESTRUCTION + EquipmentDestructionCause::Attrition as u8,
                    variant: Some(13),
                    total: Recorded::Value(4_000_000),
                    incomplete_from: None,
                    freed: Recorded::Value(0),
                });
            }
            snapshot(synthetic, TableId::EquipmentLossTotals, &loss_totals);
        }
        let cov_rows = [
            EquipmentLossCoverageRow {
                slot: EquipmentLossCoverageRow::RUN,
                country: EquipmentLossCoverageRow::RUN,
                counted_from: Recorded::Value(Some(BASE_HOUR)),
                withheld_from: Recorded::Value(None),
                drain_state: Recorded::Value(EquipmentLossCoverageRow::DRAIN_STATE_COMPLETE),
                unread: Recorded::Value(0),
                ..Default::default()
            },
            EquipmentLossCoverageRow {
                slot: slot_a,
                country: KQA,
                land: Recorded::Value(EquipmentLossCoverageRow::LOGGED),
                ..Default::default()
            },
        ];
        snapshot(synthetic, TableId::EquipmentLossCoverage, &cov_rows);

        let mut ship_rows = Vec::new();
        if h == 1 {
            ship_rows.push(ShipLossRow { slot: slot_a, country: KQA, hour: abs_hour, signature: 77, sink_hour: abs_hour, variant: ship_v, count: 1, check: 55 });
        } else if h == 2 {
            ship_rows.push(ShipLossRow { slot: slot_a, country: KQA, hour: abs_hour, signature: 77, sink_hour: BASE_HOUR + 1, variant: ship_v, count: 2, check: 55 });
        } else if h == 11 {
            ship_rows.push(ShipLossRow { slot: slot_a, country: KQA, hour: abs_hour, signature: 88, sink_hour: abs_hour, variant: ship_v, count: 1, check: 66 });
        }
        snapshot(synthetic, TableId::ShipLosses, &ship_rows);
    });
    let facts = Facts { identities: Arc::new(identities()), names: Arc::new(names()), definitions: Arc::new(Definitions::with_source(Arc::new(LossDefs { type_icons: true }))), ..Facts::default() };
    Campaign { recording, stretches: vec![(0, 0, 6), (0, 10, 14)], span: Span::new(0, 14).unwrap(), facts, witnessed: BTreeMap::new() }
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

fn series_source(first: i32, last: i32, emit: impl Fn(i32, &mut dataset::stream_out::SeriesOut)) -> Hours {
    let mut out = dataset::stream_out::SeriesOut::new("absent");
    let hours: Vec<(i32, Vec<u8>)> = (first..=last)
        .map(|hour| {
            out.begin(hour);
            out.lit();
            emit(hour, &mut out);
            let mut bytes = Vec::new();
            if hour == first {
                out.take(&mut Vec::new());
                out.seed(&mut bytes);
            } else {
                out.take(&mut bytes);
            }
            (hour, bytes)
        })
        .collect();
    let chunk = Span::new(first, last).unwrap();
    let levels = dataset::level::build(chunk, &hours).unwrap();
    Hours { chunks: vec![chunk], hours, levels }
}

fn slice(source: &mut Hours, first: i32, last: i32) -> views::Slice {
    let read = dataset::chart_read::read(source, None, first, last, 0).unwrap();
    let window = views::Window::new(views::Base::Series(Box::new(read)), first, last, Vec::new());
    views::Slice { window, through: last }
}

fn holders_table(entries: &[(&str, u32, i32, Option<i32>)]) -> State {
    let mut t = Table::new(dataset::holders::HOLDERS.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    let known = |text: &str| TextValue::from_option(Some(text), Reason::new("not recorded").unwrap());
    let n = |v: i64| Cell::Value(Value::known(Fixed::from(v)));
    for &(tag, slot, first, last) in entries {
        let (name, paint) = match tag {
            "KQA" => ("Keqqa Federation", 0),
            _ => ("Keqqb League", 1),
        };
        let cells = vec![
            Cell::Text(known(name)),
            Cell::Paint(Paint::Series(paint)),
            Cell::Art(dataset::art::flag([tag], tag)),
            Cell::Text(known(tag)),
            n(i64::from(slot)),
            n(i64::from(first)),
            last.map_or(Cell::Empty, |l| n(i64::from(l))),
        ];
        t.push(RowKey::new(format!("{tag}#{slot}@{first}")), cells).unwrap();
    }
    State::new(t)
}

fn countries_table() -> Arc<State> {
    let mut t = Table::new(dataset::countries::COUNTRIES.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    for (key, name, paint) in [("KQA#0", "Keqqa Federation", 0), ("KQB#1", "Keqqb League", 1)] {
        let tag = key.split_once('#').map_or(key, |(t, _)| t);
        let known = |text: &str| TextValue::from_option(Some(text), Reason::new("not recorded").unwrap());
        let art = Cell::Art(dataset::art::flag([tag], tag));
        t.push(RowKey::from(key), vec![Cell::Text(known(name)), Cell::Paint(Paint::Series(paint)), art, Cell::Text(known(tag))]).unwrap();
    }
    Arc::new(State::new(t))
}

#[test]
fn equipment_produced_series_lines_and_race_match_recorded_totals_and_follow_holders() {
    let campaign = output_campaign();
    let reg = Registration::Stream(&produced::DATASET);
    let instance = produced::PRODUCED.instance(produced::PRODUCED.defaults());
    let read = bake::testing::series(&campaign, reg, &instance);

    assert_eq!(read.at(BASE_HOUR, 0), Held::Value(1_000_000));
    assert_eq!(read.at(BASE_HOUR, 1), Held::Value(600_000));
    assert_eq!(read.at(BASE_HOUR, u64::from(STRAY)), Held::Absent, "stray country is withheld");
    assert!(matches!(read.at(BASE_HOUR + 3, 1), Held::Missing(why) if why.contains("final count")));
    assert!(matches!(read.dark(BASE_HOUR + 5), Some(Dark::Blind(_))));
    assert!(matches!(read.dark(BASE_HOUR + 8), Some(Dark::Gap(_))));
    assert_eq!(read.at(BASE_HOUR + 12, 1), Held::Value(1_600_000), "KQA re-keys onto slot 1 after swap");
    assert_eq!(read.at(BASE_HOUR + 12, 0), Held::Value(600_000), "KQB re-keys onto slot 0 after swap");

    let lines = &produced_view::LINES;
    let race = &produced_view::RACE;
    assert_eq!((lines.kind, lines.view, lines.title, lines.group, lines.label), ("equipment-produced", "lines", "Equipment produced", "Economy", "Lines"));
    assert_eq!((race.kind, race.view, race.title, race.group, race.label), ("equipment-produced", "race", "Equipment produced", "Economy", "Race"));
    assert_eq!(lines.hosted(), Ok(()));
    assert_eq!(race.hosted(), Ok(()));
    assert_eq!(lines.reads[1].dataset.name, "world.holders", "lines reads world.holders across time");
    assert_eq!(race.reads[1].dataset.name, "world.countries", "race reads world.countries at the playhead");

    let mut src = series_source(0, 5, |h, out| {
        if h < 3 {
            out.set(0, Reading::Value(1_000_000 + i64::from(h) * 100_000));
            out.set(1, Reading::Value(500_000));
        } else {
            out.set(1, Reading::Value(1_000_000 + i64::from(h) * 100_000));
            out.set(0, Reading::Value(500_000));
        }
    });
    let sl = slice(&mut src, 0, 5);
    let holders = Arc::new(holders_table(&[("KQA", 0, 0, Some(2)), ("KQA", 1, 3, None), ("KQB", 1, 0, Some(2)), ("KQB", 0, 3, None)]));
    let sides = [Side::Read(holders)];
    let beside = Beside::new(lines.beside(), &sides);
    let opts = lines.options([]).unwrap();
    let Program::TimeChart(stepping) = lines.program else { panic!("expected time chart") };
    let model = (stepping.project)(&opts, &sl, &beside, 5).unwrap();
    assert!(model.keys().any(|k| k.as_str() == "KQA"), "KQA is one continuous country line across the slot swap");

    let Program::Stamped(views::Stamped::Bars(race_fn)) = race.program else { panic!("expected stamped bars") };
    let held: BTreeMap<u64, Held> = [(RECORDED, Held::Value(1)), (0, Held::Value(1_000_000)), (1, Held::Value(600_000))].into();
    let race_sides = [Side::Read(countries_table())];
    let race_beside = Beside::new(race.beside(), &race_sides);
    let state = series::label_state(&series::state(&produced::PRODUCED, &held), &race_beside);
    let race_opts = race.options([("top".to_owned(), OptionValue::Count(Some(2)))]).unwrap();
    let bars = race_fn(&race_opts, &state, &views::Population::default(), &race_beside, BASE_HOUR).unwrap();
    let keys: Vec<&str> = bars.rows.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(keys, ["KQA#0", "KQB#1"]);
    let val_col = bars.rows.column(widget_bars::col::VALUE).unwrap();
    assert_eq!(bars.rows.cell(0, val_col).value().and_then(Value::measured), Some(Fixed::new(1_000_000, 5).unwrap()));
    let action_col = bars.rows.column(widget_bars::col::ACTION).unwrap();
    assert_eq!(bars.rows.cell(0, action_col), &Cell::Text(TextValue::Known(Text::new(produced_view::DETAIL).unwrap())));
    assert_eq!(bars.rows.cell(1, action_col), &Cell::Text(TextValue::Known(Text::new(produced_view::DETAIL).unwrap())));
}

#[test]
fn equipment_stockpile_table_and_time_lines_sum_variants_compute_logistics_and_name_parts() {
    let campaign = output_campaign();
    let reg = Registration::Chain(&stockpile::DATASET);
    let instance = stockpile::STOCKPILE.instance(stockpile::STOCKPILE.defaults());
    let states = bake::testing::states(&campaign, reg, &instance);
    let read = bake::testing::series(&campaign, reg, &instance);

    let h0 = &states[&BASE_HOUR];
    fn cell<'a>(state: &'a State, key: &str, col: &str) -> &'a Cell {
        let row = state.table.position(&RowKey::new(key)).unwrap_or_else(|| panic!("missing row {key}"));
        state.table.cell(row, state.table.column(col).unwrap())
    }
    assert_eq!(cell(h0, "KQA#0/t#41", NAME.key), &Cell::Text(TextValue::Known(Text::new("Zeqq Carbines").unwrap())));
    assert_eq!(cell(h0, "KQA#0/t#41", stockpile::STORED.key), &Cell::Value(Value::known(Fixed::new(75_000_000, 5).unwrap())), "sums both carbine variants");
    assert_eq!(cell(h0, "KQA#0/t#41", stockpile::PRODUCED.key), &Cell::Value(Value::known(Fixed::new(250_000, 5).unwrap())));
    assert_eq!(cell(h0, "KQA#0/t#41", stockpile::NEED.key), &Cell::Value(Value::known(Fixed::new(370_000, 5).unwrap())), "available (250k) - balance (-120k) = 370k");
    assert_eq!(cell(h0, "KQA#0/t#41", stockpile::BALANCE.key), &Cell::Value(Value::known(Fixed::new(-120_000, 5).unwrap())));

    assert_eq!(cell(h0, "KQA#0/t#42", stockpile::NEED.key), &Cell::Value(Value::known(Fixed::new(20_000, 5).unwrap())), "stock.max(0) (100k) - balance (80k) = 20k");
    assert!(matches!(cell(h0, "KQA#0/t#43", stockpile::PRODUCED.key), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains("naval")), "naval line daily output is not established");
    assert!(matches!(cell(h0, "KQB#1/t#42", stockpile::NEED.key), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains("AI-controlled")));

    let h4 = &states[&(BASE_HOUR + 4)];
    assert!(matches!(cell(h4, "KQB#1/t#42", stockpile::STORED.key), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains("no recorded type")), "untyped variant blocks resolved types");

    assert_eq!(read.at(BASE_HOUR, part_key(0, 41)), Held::Value(75_000_000));
    assert_eq!(read.at(BASE_HOUR, part_key(0, 42)), Held::Value(10_000_000));
    assert!(matches!(read.dark(BASE_HOUR + 5), Some(Dark::Blind(_))), "missing StockByVariant blinds the stockpile series");

    let bars = &stockpile_view::BARS;
    let time = &stockpile_view::TIME;
    assert_eq!((bars.kind, bars.view, bars.title, bars.group, bars.label), ("equipment-stockpile", "bars", "Equipment stockpile", "Economy", "Table"));
    assert_eq!((time.kind, time.view, time.title, time.group, time.label), ("equipment-stockpile", "time", "Equipment stockpile", "Economy", "Over time"));
    assert_eq!(bars.hosted(), Ok(()));
    assert_eq!(time.hosted(), Ok(()));

    let Program::Stamped(views::Stamped::Table(f)) = bars.program else { panic!("expected table") };
    let opts = bars.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KQA"))))]).unwrap();
    let table_model: Valid<TableModel> = f(&opts, h0, &Population::default(), &Beside::NONE, BASE_HOUR).unwrap();
    let rows = widget_table::sorted_keys(&table_model, &TableState::default());
    assert_eq!(&rows[..2], [RowKey::new("KQA#0/t#42"), RowKey::new("KQA#0/t#41")], "types read in name order, as the old table did");
    let keys: Vec<&str> = table_model.columns().iter().map(|c| &*c.key).filter(|key| !key.is_empty()).collect();
    assert_eq!(keys, ["item", "net", "sum"], "Short or over, then Produced − Need = Balance; Stored is a hover fact");
    let at = |model: &TableModel, key: &str| model.columns().iter().position(|c| &*c.key == key).unwrap();
    assert_eq!(table_model.look(at(&table_model, "sum")).kind, widget_table::Kind::Stock(widget_table::StockForm::Sum));
    let carbines = table_model.rows().position(&RowKey::new("KQA#0/t#41")).unwrap();
    let widget_table::TableCell::Stock(stock) = table_model.rows().cell(carbines, at(&table_model, "net")) else { panic!("Short or over is a stock cell") };
    assert_eq!((&stock.produced, &stock.need, &stock.balance), (&Value::known(Fixed::new(250_000, 5).unwrap()), &Value::known(Fixed::new(370_000, 5).unwrap()), &Value::known(Fixed::new(-120_000, 5).unwrap())));
    assert_eq!(stock.share, Fixed::from_ratio(-120_000, 370_000), "short or over is the balance as a share of the need");
    let stored = &table_model.rows().info(carbines).tips;
    assert_eq!(stored.iter().map(|tip| (&*tip.label, &tip.figure)).collect::<Vec<_>>(), [("Stored", &widget_table::TipFigure::Value(Value::known(Fixed::new(75_000_000, 5).unwrap()), widget_core::Format::Integer))]);
    let parts = bars.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KQA")))), ("layout".to_owned(), OptionValue::Choice(Arc::from("parts")))]).unwrap();
    let laid: Valid<TableModel> = f(&parts, h0, &Population::default(), &Beside::NONE, BASE_HOUR).unwrap();
    assert_eq!(laid.look(at(&laid, "sum")).kind, widget_table::Kind::Stock(widget_table::StockForm::Balance), "Balance and its parts is the other layout");

    let mut src = series_source(0, 3, |h, out| {
        out.set(part_key(0, 41), Reading::Value(75_000_000 + i64::from(h) * 1_000_000));
        out.set(part_key(0, 42), Reading::Value(10_000_000));
    });
    let sl = slice(&mut src, 0, 3);
    let holders = Arc::new(holders_table(&[("KQA", 0, 0, None)]));
    let sides = [Side::Read(holders), Side::Read(Arc::new(h0.clone()))];
    let beside = Beside::new(time.beside(), &sides);
    let time_opts = time.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KQA"))))]).unwrap();
    let Program::TimeChart(stepping) = time.program else { panic!("expected time chart") };
    let chart = (stepping.project)(&time_opts, &sl, &beside, 3).unwrap();
    let name_col = widget_time_chart::LOOK_COLS.name;
    let line_names: Vec<&str> = (0..chart.looks.len())
        .filter_map(|row| match chart.looks.cell(row, name_col) {
            Cell::Text(tv) => tv.text().map(|t| t.as_str()),
            _ => None,
        })
        .collect();
    assert!(line_names.contains(&"Zeqq Carbines"), "part 41 is named from production.stockpile beside: {line_names:?}");
    assert!(line_names.contains(&"Zeqq Cannons"), "part 42 is named from production.stockpile beside: {line_names:?}");
}

#[test]
fn a_stockpile_type_with_no_design_this_hour_carries_the_types_own_icon_or_its_named_placeholder() {
    use dataset::art::{EquipmentIcon, equipment};
    let reg = Registration::Chain(&stockpile::DATASET);
    let instance = stockpile::STOCKPILE.instance(stockpile::STOCKPILE.defaults());
    let art_of = |state: &State, key: &str| -> Cell {
        let row = state.table.position(&RowKey::new(key)).unwrap_or_else(|| panic!("missing row {key}"));
        state.table.cell(row, state.table.column(dataset::ART.key).unwrap()).clone()
    };
    let campaign = output_campaign();
    let states = bake::testing::states(&campaign, reg, &instance);
    let no_design = BASE_HOUR + 5;
    assert_eq!(art_of(&states[&no_design], "KQA#0/t#42"), Cell::Art(equipment(EquipmentIcon::Sprite("GFX_zq_cannon_type"), "Zeqq Cannons")), "with no stock or line this hour, the cannon row is the logistics balance alone and draws the type's own icon");
    assert!(matches!(art_of(&states[&BASE_HOUR], "KQA#0/t#42"), Cell::Art(art) if art.handle.contains("GFX_zq_boomer")), "a row with a design keeps its design's picture");

    let mut bare = output_campaign();
    bare.facts.definitions = Arc::new(Definitions::with_source(Arc::new(LossDefs { type_icons: false })));
    let states = bake::testing::states(&bare, reg, &instance);
    assert_eq!(art_of(&states[&no_design], "KQA#0/t#42"), Cell::Art(equipment(EquipmentIcon::Unresolved(dataset::art::EQUIPMENT_TYPE_ABSENT_REASON), "Zeqq Cannons")), "an installation without the type's icon gives the named placeholder, never an empty cell");
}

#[test]
fn equipment_losses_accumulates_ships_splits_three_levels_and_supports_combat_log_mode() {
    let campaign = output_campaign();
    let dest_inst = losses::LOSSES.instance(losses::LOSSES.params([("source", "destruction")]).unwrap());
    let dest_states = bake::testing::states(&campaign, Registration::Chain(&losses::DATASET), &dest_inst);

    let view = &losses_view::DEFAULT;
    assert_eq!((view.kind, view.view, view.title, view.group, view.label), ("equipment-losses", "default", "Equipment losses", "Army", "Ring"));
    assert_eq!(view.hosted(), Ok(()));

    let project = |state: &State, tag: Option<&str>, mode: &str, hour: i32| -> Result<Valid<BreakdownModel>, String> {
        let mut given: Vec<(String, OptionValue)> = vec![("land-source".to_owned(), OptionValue::Choice(Arc::from(mode)))];
        if let Some(t) = tag {
            given.push(("country".to_owned(), OptionValue::Country(Some(Arc::from(t)))));
        }
        let opts = view.options(given).unwrap();
        let Program::Stamped(views::Stamped::Breakdown(f)) = view.program else { panic!("expected breakdown") };
        f(&opts, state, &Population::default(), &Beside::NONE, hour)
    };
    let row_val = |model: &BreakdownModel, key: &str| -> Value {
        let at = model.rows.position(&RowKey::new(key)).unwrap_or_else(|| panic!("missing breakdown row {key}; have {:?}", model.rows.rows().iter().map(|r| r.key.as_str()).collect::<Vec<_>>()));
        model.rows.cell(at, model.rows.column("value").unwrap()).value().unwrap().clone()
    };

    assert!(project(&dest_states[&BASE_HOUR], None, "destruction", BASE_HOUR).unwrap_err().contains("Choose a country"));
    let m2 = project(&dest_states[&(BASE_HOUR + 2)], Some("KQA"), "destruction", BASE_HOUR + 2).unwrap();
    assert_eq!(m2.spec.0.form, Form::Ring);
    assert_eq!(m2.spec.0.unit.as_deref(), Some("units"));
    assert_eq!(m2.spec.0.whole, Value::known(Fixed::new(15_900_000, 5).unwrap()), "120 land + 30 air + 5 convoys + 2 lend-lease + 2 ships (deduped) = 159 units");
    let ship_design = child_key(&child_key("sunk-ships", "t43"), "v14");
    assert_eq!(row_val(&m2, &ship_design), Value::known(Fixed::new(200_000, 5).unwrap()), "larger ship listing replaces smaller, never adds");

    let m3 = project(&dest_states[&(BASE_HOUR + 3)], Some("KQA"), "destruction", BASE_HOUR + 3).unwrap();
    assert!(matches!(m3.spec.0.whole, Value::Partial { bound: Bound::Partial, .. }), "incomplete_from at hour +3 marks air losses and whole partial");

    let m11 = project(&dest_states[&(BASE_HOUR + 11)], Some("KQA"), "destruction", BASE_HOUR + 11).unwrap();
    assert_eq!(row_val(&m11, "sunk-ships"), Value::known(Fixed::new(100_000, 5).unwrap()), "ship losses reset across gap into stretch 2");

    assert!(dest_states[&(BASE_HOUR + 5)].missing.as_deref().is_some_and(|m| m.contains("Equipment loss totals")));

    let cl_inst = losses::LOSSES.instance(losses::LOSSES.params([("source", "combat-log")]).unwrap());
    let cl_states = bake::testing::states(&campaign, Registration::Chain(&losses::DATASET), &cl_inst);
    let mc2 = project(&cl_states[&(BASE_HOUR + 2)], Some("KQA"), "combat-log", BASE_HOUR + 2).unwrap();
    assert_eq!(row_val(&mc2, "combat-log-0"), Value::known(Fixed::new(9_000_000, 5).unwrap()), "combat-log mode uses CombatLog(0) instead of Destruction(LandCombat)");
    assert_eq!(row_val(&mc2, "destruction-air_mission_aa"), Value::known(Fixed::new(3_000_000, 5).unwrap()), "air destruction remains shown in combat-log mode");
    assert!(mc2.rows.position(&RowKey::new("destruction-land_combat")).is_none(), "land destruction is excluded in combat-log mode");
}

#[test]
fn production_produced_stored_bytes_and_version_pin() {
    let campaign = output_campaign();
    let cuts = [BASE_HOUR + 3, BASE_HOUR + 12];
    let reg = Registration::Stream(&produced::DATASET);
    let inst = produced::PRODUCED.instance(produced::PRODUCED.defaults());
    bake::testing::check_dataset(&campaign, reg, &inst, &cuts).unwrap();
    bake::testing::assert_pin(&campaign, reg, &inst, &cuts, 1, "2033 bytes e7238fb7c3072b760701f621df0ff420db420a2820d8734a4830686cfe430b5b");
}

#[test]
fn production_stockpile_stored_bytes_and_version_pin() {
    let campaign = output_campaign();
    let cuts = [BASE_HOUR + 3, BASE_HOUR + 12];
    let reg = Registration::Chain(&stockpile::DATASET);
    let inst = stockpile::STOCKPILE.instance(stockpile::STOCKPILE.defaults());
    bake::testing::check_dataset(&campaign, reg, &inst, &cuts).unwrap();
    bake::testing::assert_pin(&campaign, reg, &inst, &cuts, 2, "8156 bytes eb2d5cadeb5a5f8fef5158989bb750914a57a1aaa6cb8e3b4a7df464ac881765");
}

#[test]
fn production_losses_destruction_stored_bytes_and_version_pin() {
    let campaign = output_campaign();
    let cuts = [BASE_HOUR + 3, BASE_HOUR + 12];
    let reg = Registration::Chain(&losses::DATASET);
    let inst = losses::LOSSES.instance(losses::LOSSES.params([("source", "destruction")]).unwrap());
    bake::testing::check_dataset(&campaign, reg, &inst, &cuts).unwrap();
    bake::carried::check_dataset(&campaign, reg, &inst, &cuts).unwrap();
    bake::shapes::property(&campaign, reg, &inst, 16).unwrap();
    bake::testing::assert_pin(&campaign, reg, &inst, &cuts, 1, "15625 bytes 1197619539a82d5b3b89b5aa37dca1851fe154061c51a845df7a8acfce4b9307");
}

#[test]
fn production_losses_combat_log_stored_bytes_and_version_pin() {
    let campaign = output_campaign();
    let cuts = [BASE_HOUR + 3, BASE_HOUR + 12];
    let reg = Registration::Chain(&losses::DATASET);
    let inst = losses::LOSSES.instance(losses::LOSSES.params([("source", "combat-log")]).unwrap());
    bake::testing::check_dataset(&campaign, reg, &inst, &cuts).unwrap();
    bake::carried::check_dataset(&campaign, reg, &inst, &cuts).unwrap();
    bake::shapes::property(&campaign, reg, &inst, 16).unwrap();
    bake::testing::assert_pin(&campaign, reg, &inst, &cuts, 1, "12055 bytes 7c67b86ab7dc05d2126f57a99917848a8d0ccd038d645e34ca4df34077dbff18");
}

thread_local! {
    static HAND_OVER: std::cell::Cell<Option<i32>> = const { std::cell::Cell::new(None) };
}

struct HandedOver {
    instance: Instance,
    facts: Facts,
    inner: Box<dyn Fold>,
    at: Option<i32>,
    ledger: BTreeMap<u128, Vec<u8>>,
    hour: i32,
}

impl Fold for HandedOver {
    fn hour(&mut self, at: &Hour<'_>) {
        if self.at.is_none_or(|hour| hour == at.hour) {
            let mut records = Vec::new();
            assert!(self.inner.export(&mut |key, bytes| records.push((key, bytes.to_vec()))), "production.losses hands over its state");
            self.inner = (losses::DATASET.open)(&self.instance, &self.facts);
            self.inner.import(&records).unwrap_or_else(|why| panic!("hour {}: {why}", at.hour));
        }
        self.hour = at.hour;
        self.inner.hour(at);
    }

    fn gap(&mut self, why: &str) {
        self.inner.gap(why);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        let taken = self.inner.take(out);
        let mut exported = BTreeMap::new();
        self.inner.export(&mut |key, bytes| {
            exported.insert(key, bytes.to_vec());
        });
        let mut changed = Vec::new();
        if self.inner.changed(&mut |key, bytes| changed.push((key, bytes.map(<[u8]>::to_vec)))) {
            for (key, bytes) in changed {
                match bytes {
                    Some(bytes) => self.ledger.insert(key, bytes),
                    None => self.ledger.remove(&key),
                };
            }
            assert!(self.ledger == exported, "hour {}: the records the fold says changed do not carry its state forward", self.hour);
        }
        self.ledger = exported;
        taken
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

fn handed_over(at: Option<i32>) -> Registration {
    HAND_OVER.with(|hour| hour.set(at));
    let dataset: &'static Dataset = Box::leak(Box::new(Dataset {
        descriptor: losses::DATASET.descriptor,
        inputs: losses::DATASET.inputs,
        stored: losses::DATASET.stored,
        seed: losses::DATASET.seed,
        series: losses::DATASET.series,
        open: |instance, facts| Box::new(HandedOver { instance: instance.clone(), facts: facts.clone(), inner: (losses::DATASET.open)(instance, facts), at: HAND_OVER.with(std::cell::Cell::get), ledger: BTreeMap::new(), hour: 0 }),
    }));
    Registration::Chain(dataset)
}

fn losses_by_hour(campaign: &Campaign, registration: Registration, instance: &Instance) -> Vec<State> {
    match bake::shapes::fold(campaign, registration, instance, &campaign.stretches, campaign.hours()) {
        bake::shapes::Hours::Chain(states) => states,
        _ => panic!("production.losses folds a table chain"),
    }
}

#[test]
fn production_losses_folds_what_each_hour_changed_to_the_table_a_whole_rebuild_gives_and_continues_after_a_hand_over() {
    let campaign = output_campaign();
    for source in ["destruction", "combat-log"] {
        let instance = losses::LOSSES.instance(losses::LOSSES.params([("source", source)]).unwrap());
        let unbroken = losses_by_hour(&campaign, Registration::Chain(&losses::DATASET), &instance);
        let whole = losses_by_hour(&campaign, handed_over(None), &instance);
        for ((hour, kept), rebuilt) in campaign.hours().zip(&unbroken).zip(&whole) {
            assert!(kept == rebuilt, "{source} at hour {hour}: the fold differs from one rebuilt whole from its handed-over state");
        }
        for at in campaign.hours() {
            let resumed = losses_by_hour(&campaign, handed_over(Some(at)), &instance);
            for ((hour, kept), continued) in campaign.hours().zip(&unbroken).zip(&resumed) {
                assert!(kept == continued, "{source}: handed over at hour {at}, the fold differs at hour {hour}");
            }
        }
    }
}

fn stores(hours: u32, mut write: impl FnMut(&mut replay_journal::synthetic::Synthetic, u32), seen: &mut dyn FnMut(&replay_columnar::store::Store, i32)) {
    let writers = recorder_derive_framework::framework::Writers::new(Vec::new());
    let mut file = replay_journal::fixtures::writer(writers, replay_journal::fixtures::identity(b"ship listings", 0), |_| {});
    file.start_run(1, replay_columnar::envelope::epoch::START, 0).unwrap();
    let mut synthetic = replay_journal::synthetic::Synthetic::new(1, 0).unwrap();
    for ordinal in 0..replay_columnar::envelope::UNIT_ORDINALS {
        write(&mut synthetic, ordinal);
        let recorded = ordinal < hours;
        synthetic.end_encoded(|manifest, sections| file.hour_seen(manifest, sections, &mut |store, hour| if recorded { seen(store, hour) })).unwrap().unwrap();
    }
}

fn losses_exported_each_hour(hours: u32, write: &dyn Fn(&mut replay_journal::synthetic::Synthetic, u32)) -> Vec<(i32, Vec<(u128, Vec<u8>)>)> {
    use dataset::fold;
    use dataset::source::StoreInputs;
    let facts = Facts::default();
    let instance = losses::LOSSES.instance(losses::LOSSES.params([("source", "destruction")]).unwrap());
    let tables: Vec<(TableId, Vec<usize>, bool)> = losses::DATASET
        .inputs
        .iter()
        .map(|input| {
            let mut columns: Vec<usize> = input.columns.iter().map(|name| fold::column(input.table, name)).collect();
            columns.sort_unstable();
            (input.table, columns, input.keyed)
        })
        .collect();
    let map: Vec<usize> = (0..tables.len()).collect();
    let fields: Vec<Vec<usize>> = tables.iter().map(|(_, columns, _)| columns.clone()).collect();
    let mut fold = (losses::DATASET.open)(&instance, &facts);
    let mut inputs: Option<StoreInputs> = None;
    let mut before = vec![None; tables.len()];
    let mut took = Vec::new();
    stores(hours, write, &mut |store, hour| {
        let first = inputs.is_none();
        let held = inputs.get_or_insert_with(|| StoreInputs::new(store, &tables));
        held.hour(store, first).unwrap();
        let at = Hour::stored(hour, first, held.inputs(), store, &map, &before).projecting(&fields);
        fold.hour(&at);
        held.statuses(store, &mut before);
        fold.take(&mut Vec::new());
        let mut records = Vec::new();
        assert!(fold.export(&mut |key, bytes| records.push((key, bytes.to_vec()))), "production.losses hands over its state");
        took.push((hour, records));
    });
    took
}

fn ships_first_read_together(s: &mut replay_journal::synthetic::Synthetic, h: u32, partly: ShipLossRow) {
    use replay_journal::synthetic::{Input, Sample};
    snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KQA".to_vec() }]);
    snapshot(s, TableId::TagHolders, &[holder("KQA", 0, 0, KQA)]);
    let low = ShipLossRow { slot: 0, country: KQA, hour: 1, signature: 77, sink_hour: 1, variant: 0, count: 1, check: 55 };
    let high = ShipLossRow { signature: 88, check: 66, ..low };
    match h {
        0 => snapshot(s, TableId::ShipLosses, &Vec::<ShipLossRow>::new()),
        1 => s.table(TableId::ShipLosses, Input::Snapshot { rows: &[partly], partial: Some(1), read: true, sample: Sample::FromReadBit }).unwrap(),
        _ => snapshot(s, TableId::ShipLosses, &[low, high]),
    }
}

#[test]
fn production_losses_number_ship_listings_first_read_in_one_hour_by_their_recorded_keys_whichever_storage_holds_first() {
    let low = ShipLossRow { slot: 0, country: KQA, hour: 1, signature: 77, sink_hour: 1, variant: 0, count: 1, check: 55 };
    let high = ShipLossRow { signature: 88, check: 66, ..low };
    let low_first = losses_exported_each_hour(4, &|s, h| ships_first_read_together(s, h, low.clone()));
    let high_first = losses_exported_each_hour(4, &|s, h| ships_first_read_together(s, h, high.clone()));
    for ((hour, one), (_, other)) in low_first.iter().zip(&high_first) {
        assert!(one == other, "hour {hour}: the same two ship listings first read together hand over different records for another storage order");
    }
}
