use std::collections::BTreeMap;
use std::sync::Arc;

use dataset_fixtures::{Dark, Held};
use dataset::definitions::{Decision, DefinitionSource, Definitions, EquipmentLogistics, Focus, Goal, Idea, LeaderTrait, Operation, TokenOf};
use dataset::stream::Reading;
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Dataset, Facts, Fold, Hour, Identities, Identity, Instance, NAME, Names, Registration, State};
use native_production::{losses, produced, produced_designs, produced_types, produced_view, stockpile, stockpile_view, type_names};
use replay_data::rows::{
    CountryAppearanceRow, CountryLinkRow, CountryRow, EquipmentDestructionCause, EquipmentDomain, EquipmentLossCoverageRow, EquipmentLossTotalRow, LexicalTokenRow, LogisticsEquipmentRow, ProducedValueRow,
    ProductionCountryTotalRow, ProductionCoverageRow, ProductionLineRow, ProductionTotalRow, RocketProductionOutputRow, Recorded, ShipLossRow, StockByVariantRow, TableId, TagHolderRow, TagNameRow, VariantDefinitionRow, VariantStatsRow,
};
use game_model::production_detail::{PURPOSE_NEW, PURPOSE_REFIT};
use timeline::Span;
use views::series::part_key;
use views::{Beside, OptionValue, Population, Program, Side};
use widget_models::breakdown::{BreakdownModel, Form, child_key};
use widget_data::model::{Cell, Column, Paint, RowKey, Table, Valid};
use widget_data::{Bound, Fixed, Reason, Text, TextValue, Value};
use widget_models::table::TableModel;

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
    tables: bool,
    freighter: bool,
}

const DEFS: LossDefs = LossDefs { type_icons: true, tables: true, freighter: true };

impl DefinitionSource for LossDefs {
    fn equipment_logistics(&self, archetype: &str) -> Result<EquipmentLogistics, String> {
        let category = match archetype {
            "zq_cannon_arch" | "zq_transport_arch" => 1,
            "zq_freighter_arch" if self.freighter => 2,
            "zq_locomotive_arch" => 4,
            _ => return Err(format!("No recorded archetype {archetype}")),
        };
        Ok(EquipmentLogistics { category, supply_truck: archetype == "zq_transport_arch" })
    }

    fn unit_category_mask(&self, name: &str) -> Result<Option<u64>, String> {
        if !self.tables {
            return Err("The recording's unit category names are unavailable: it carries no executable tables".to_owned());
        }
        Ok(match name {
            "convoy" => Some(2),
            "train" => Some(4),
            _ => None,
        })
    }

    fn equipment_type_icon(&self, archetype: &str, _: Option<&str>) -> Result<Option<String>, String> {
        Ok((self.type_icons && archetype == "zq_cannon_arch").then(|| "GFX_zq_cannon_type".to_owned()))
    }

    fn equipment_category(&self, token: &str) -> Result<Option<String>, String> {
        match token {
            "zq_skiff_arch" => Ok(Some("interface_category_other_ships".to_owned())),
            "zq_glider_arch" => Ok(Some("interface_category_air".to_owned())),
            _ => Err(dataset::definitions::NOT_OPENED.to_owned()),
        }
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
    names.insert("LEDGER_CHART_DAMAGED_CONVOYS", "Zeqq Convoys Gone: $NUM|H$ (so far $UNTIL_TODAY|H$)");
    names.insert("LEND_LEASE_DETAILS_EQUIPMENT_SUNK", "Zeqq gear lost at sea from $DATE|Y$ on");
    names.insert("COMBAT_LOG_EQ_LOST_ATTR_OTHER", "Zeqq gone some other way: $NUM|R$");
    names.insert("COMBAT_LOG_LOSS_REASON_COMBAT", "Zeqq In Combat");
    names.insert("COMBAT_LOG_LOSS_REASON_ATTRITION", "Zeqq By Attrition");
    names
}

fn output_campaign() -> Campaign {
    let rifle_a = variant_handle(11);
    let rifle_b = variant_handle(12);
    let cannon_v = variant_handle(13);
    let ship_v = variant_handle(14);
    let air_v = variant_handle(15);
    let untyped_v = variant_handle(16);
    let convoy_v = variant_handle(17);

    let tags = [TagNameRow { number: 0, tag: b"KQA".to_vec() }, TagNameRow { number: 1, tag: b"KQB".to_vec() }];
    let appearance = [CountryAppearanceRow { country: KQA, ..Default::default() }, CountryAppearanceRow { country: KQB, ..Default::default() }];
    let lexical = [
        LexicalTokenRow { token: 41, literal: b"zq_carbine_arch".to_vec() },
        LexicalTokenRow { token: 42, literal: b"zq_cannon_arch".to_vec() },
        LexicalTokenRow { token: 43, literal: b"zq_skiff_arch".to_vec() },
        LexicalTokenRow { token: 44, literal: b"zq_glider_arch".to_vec() },
        LexicalTokenRow { token: 45, literal: b"zq_transport_arch".to_vec() },
        LexicalTokenRow { token: 46, literal: b"zq_unidentified_arch".to_vec() },
        LexicalTokenRow { token: 47, literal: b"zq_freighter_arch".to_vec() },
        LexicalTokenRow { token: 48, literal: b"zq_locomotive_arch".to_vec() },
    ];
    let variants = [
        VariantDefinitionRow { id: rifle_a, equipment_token: 41, archetype_token: 41, creator_link: KQA, classifier_flags: EquipmentDomain::Land.flags(), display_name: b"Keqqa Mk1".to_vec(), icon_active: 1, icon_kind: 0, icon: b"GFX_zq_mk1".to_vec(), ..Default::default() },
        VariantDefinitionRow { id: rifle_b, equipment_token: 41, archetype_token: 41, creator_link: KQA, classifier_flags: EquipmentDomain::Land.flags(), display_name: b"Keqqa Mk2".to_vec(), icon_active: 1, icon_kind: 0, icon: b"GFX_zq_mk2".to_vec(), ..Default::default() },
        VariantDefinitionRow { id: cannon_v, equipment_token: 42, archetype_token: 42, creator_link: KQA, classifier_flags: EquipmentDomain::Land.flags(), display_name: Vec::new(), icon_active: 1, icon_kind: 0, icon: b"GFX_zq_boomer".to_vec(), ..Default::default() },
        VariantDefinitionRow { id: ship_v, equipment_token: 43, archetype_token: 43, creator_link: KQA, classifier_flags: dataset::variant_icons::CAPITAL_FLAG, display_name: b"Wave Runner".to_vec(), icon_active: 1, icon_kind: 0, icon: b"GFX_zq_skiff".to_vec(), ..Default::default() },
        VariantDefinitionRow { id: air_v, equipment_token: 44, archetype_token: 44, creator_link: KQA, classifier_flags: EquipmentDomain::Air.flags(), display_name: b"Sky Dart".to_vec(), icon_active: 1, icon_kind: 0, icon: b"GFX_zq_dart".to_vec(), ..Default::default() },
        VariantDefinitionRow { id: untyped_v, equipment_token: 0, archetype_token: 0, creator_link: KQB, display_name: b"Mystery Box".to_vec(), ..Default::default() },
        VariantDefinitionRow { id: convoy_v, equipment_token: 43, archetype_token: 43, creator_link: KQB, classifier_flags: dataset::variant_icons::CONVOY_FLAG, display_name: b"Zeqq Barge".to_vec(), ..Default::default() },
    ];
    let new = |country: u32, variant: u64, units: i64, spent: Recorded<i64>| ProductionTotalRow { country, variant, purpose: PURPOSE_NEW, units, spent, ..ProductionTotalRow::default() };
    let production = [
        new(KQA, ship_v, 10, Recorded::Value(5_000_000)),
        new(KQB, ship_v, 30, Recorded::Value(7_000_000)),
        ProductionTotalRow { purpose: PURPOSE_REFIT, ..new(KQA, ship_v, 5, Recorded::Value(9_000_000)) },
        new(KQA, rifle_a, 1_000, Recorded::Value(100_000_000)),
        new(KQA, air_v, 4, Recorded::Value(2_000_000)),
        new(STRAY, air_v, 2, Recorded::NotRecorded),
        new(KQB, convoy_v, 20, Recorded::Value(1_000_000)),
    ];
    let production_coverage = [ProductionCoverageRow { country: ProductionCoverageRow::RUN, source: ProductionCoverageRow::LINES, observation_since: Some(BASE_HOUR), units_unknown_from: None, spending_unknown_from: Some(BASE_HOUR + 12), spending_reason: 0 }];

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
        snapshot(synthetic, TableId::ProductionTotals, &production);
        snapshot(synthetic, TableId::ProductionCoverage, &production_coverage);
        if h >= 1 {
            let cost = |variant: u64, ic: i64| {
                let mut row = VariantStatsRow { variant, ..VariantStatsRow::default() };
                row.values[VariantStatsRow::BUILD_COST_IC] = Some(ic);
                row
            };
            snapshot(synthetic, TableId::VariantStats, &[cost(cannon_v, if h >= 3 { 400_000 } else { 250_000 }), cost(ship_v, 9_900_000)]);
        }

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
        ];
        if h != 2 {
            let amount = Recorded::Value(if h == 1 { 0 } else { 4_000_000 });
            stock_rows.push(StockByVariantRow { slot: slot_b, variant: cannon_v, amount, positions: Recorded::Value(1) });
        }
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
        let mut logistics_rows = vec![
            LogisticsEquipmentRow { country: KQA, archetype: 1, token: 41, balance_raw: -120_000, stock_raw: 75_000_000, available_raw: Recorded::Value(Some(250_000)) },
            LogisticsEquipmentRow { country: KQA, archetype: 2, token: 42, balance_raw: 80_000, stock_raw: 100_000, available_raw: Recorded::Value(None) },
        ];
        if h == 1 || h == 2 {
            for token in 45..=48 {
                let available_raw = match (h, token) {
                    (2, _) => Recorded::Value(Some(250_000)),
                    (_, 46) => Recorded::NotRecorded,
                    _ => Recorded::Value(None),
                };
                logistics_rows.push(LogisticsEquipmentRow { country: KQA, archetype: token - 42, token, balance_raw: 80_000, stock_raw: 100_000, available_raw });
            }
        }
        snapshot(synthetic, TableId::LogisticsEquipment, &logistics_rows);
        let pool = match h {
            1 => None,
            2 => Some(91_400_000),
            _ => Some(0),
        };
        snapshot(synthetic, TableId::Countries, &[CountryRow { id: KQA, canonical_slot: slot_a, convoys_raw: pool, ..CountryRow::default() }, CountryRow { id: KQB, canonical_slot: slot_b, convoys_raw: Some(0), ..CountryRow::default() }]);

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
                    source: EquipmentLossTotalRow::DESTRUCTION + EquipmentDestructionCause::LandCombat as u8,
                    variant: Some(16),
                    total: Recorded::Value(100_000),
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
    let facts = Facts { identities: Arc::new(identities()), names: Arc::new(names()), definitions: Arc::new(Definitions::with_source(Arc::new(DEFS))), ..Facts::default() };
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

fn produced_instance(count: &str, refits: &str, measure: &str) -> Instance {
    produced::PRODUCED.instance(produced::PRODUCED.params([("count", count), ("refits", refits), ("measure", measure)]).unwrap())
}

const KQC: u32 = 302;

fn window_campaign() -> Campaign {
    let tags = [TagNameRow { number: 0, tag: b"KQA".to_vec() }, TagNameRow { number: 1, tag: b"KQB".to_vec() }];
    let lexical = [LexicalTokenRow { token: 41, literal: b"zq_carbine_arch".to_vec() }, LexicalTokenRow { token: 42, literal: b"zq_cannon_arch".to_vec() }];
    let recording = recording(1, |synthetic, h| {
        let hour = i32::try_from(h).unwrap();
        let slot_b = if hour >= 30 { 2 } else { 1 };
        snapshot(synthetic, TableId::TagNames, &tags);
        snapshot(synthetic, TableId::TagHolders, &[holder("KQA", 0, 0, KQA), holder("KQB", 1, slot_b, KQC)]);
        snapshot(synthetic, TableId::LexicalTokens, &lexical);
        if hour == 10 {
            return;
        }
        let read = hour - hour % 6;
        let since = if hour >= 40 { 40 } else { 0 };
        let counted = i64::from(read - since);
        let ic = |per_hour: i64| Recorded::Value(per_hour * counted);
        let units = |per_read: i64| Recorded::Value(per_read * counted / 6);
        let rows = [
            ProducedValueRow { country: ProducedValueRow::CLOCK, archetype: 0, since: Some(since), as_of: Some(read), ..Default::default() },
            ProducedValueRow { country: KQA, archetype: ProducedValueRow::WHOLE, units: units(5), units_without_refits: units(3), ic: ic(1_100), ic_without_refits: ic(1_000), ..Default::default() },
            ProducedValueRow { country: KQA, archetype: 41, units: units(2), units_without_refits: units(2), ic: ic(400), ic_without_refits: ic(400), ..Default::default() },
            ProducedValueRow { country: KQA, archetype: 42, units: units(3), units_without_refits: units(1), ic: ic(700), ic_without_refits: ic(600), ..Default::default() },
            ProducedValueRow { country: KQC, archetype: ProducedValueRow::WHOLE, units: units(9), units_without_refits: units(9), ic: ic(2_000), ic_without_refits: ic(2_000), ..Default::default() },
            ProducedValueRow { country: KQC, archetype: 41, units: units(9), units_without_refits: units(9), ic: ic(2_000), ic_without_refits: ic(2_000), ..Default::default() },
        ];
        snapshot(synthetic, TableId::ProducedValues, &rows);
    });
    let facts = Facts { identities: Arc::new(identities()), names: Arc::new(names()), definitions: Arc::new(Definitions::with_source(Arc::new(DEFS))), ..Facts::default() };
    Campaign { recording, stretches: vec![(0, 0, 50), (0, 55, 80)], span: Span::new(0, 80).unwrap(), facts, witnessed: BTreeMap::new() }
}

fn amount(units: i64) -> Held {
    Held::Value(units * produced::UNIT_SCALE)
}

fn refused(held: &Held, why: &str) -> bool {
    matches!(held, Held::Missing(said) if &**said == why)
}

#[test]
fn a_country_held_from_the_run_s_start_whose_output_is_first_read_later_has_its_day() {
    let tags = [TagNameRow { number: 0, tag: b"KQA".to_vec() }];
    let recording = recording(1, |synthetic, h| {
        let hour = i32::try_from(h).unwrap();
        snapshot(synthetic, TableId::TagNames, &tags);
        snapshot(synthetic, TableId::TagHolders, &[holder("KQA", 0, 0, KQA)]);
        let read = hour - hour % 6;
        let clock = ProducedValueRow { country: ProducedValueRow::CLOCK, archetype: 0, since: Some(0), as_of: Some(read), ..Default::default() };
        let ic = Recorded::Value(1_000 * i64::from(read));
        let whole = ProducedValueRow { country: KQA, archetype: ProducedValueRow::WHOLE, units: Recorded::Value(0), units_without_refits: Recorded::Value(0), ic, ic_without_refits: ic, ..Default::default() };
        let rows: &[ProducedValueRow] = if read >= 12 { &[clock, whole] } else { std::slice::from_ref(&clock) };
        snapshot(synthetic, TableId::ProducedValues, rows);
    });
    let facts = Facts { identities: Arc::new(identities()), names: Arc::new(names()), definitions: Arc::new(Definitions::with_source(Arc::new(DEFS))), ..Facts::default() };
    let campaign = Campaign { recording, stretches: vec![(0, 0, 40)], span: Span::new(0, 40).unwrap(), facts, witnessed: BTreeMap::new() };
    let day = dataset_fixtures::series(&campaign, Registration::Stream(&produced::DATASET), &produced_instance("ic", "without", "day"));
    assert_eq!(
        day.at(36, produced::key_of(0, produced::WHOLE)),
        Held::Value(24_000),
        "a slot held since the run began keeps its holders from then, though its output was first read later"
    );
}

fn designs_campaign() -> Campaign {
    let tags = [TagNameRow { number: 0, tag: b"KQA".to_vec() }];
    let (rifle, mortar) = (variant_handle(3), variant_handle(5));
    let recording = recording(1, |synthetic, h| {
        let hour = i32::try_from(h).unwrap();
        let n = i64::from(hour);
        snapshot(synthetic, TableId::TagNames, &tags);
        snapshot(synthetic, TableId::TagHolders, &[holder("KQA", 0, 0, KQA)]);
        snapshot(synthetic, TableId::LexicalTokens, &[LexicalTokenRow { token: 41, literal: b"zq_carbine_arch".to_vec() }]);
        let total = |variant: u64, purpose: u8, units: i64, spent: i64| ProductionTotalRow { country: KQA, variant, purpose, units, spent: Recorded::Value(spent), archetype: 41, ..ProductionTotalRow::default() };
        snapshot(synthetic, TableId::ProductionTotals, &[total(rifle, PURPOSE_NEW, 2 * n, 100 * n), total(rifle, PURPOSE_REFIT, n, 50 * n), total(mortar, PURPOSE_NEW, n, 40 * n)]);
        let lines_unknown = (hour >= 6).then_some(6);
        snapshot(synthetic, TableId::ProductionCoverage, &[ProductionCoverageRow { country: ProductionCoverageRow::RUN, source: ProductionCoverageRow::LINES, observation_since: Some(0), units_unknown_from: lines_unknown, spending_unknown_from: None, spending_reason: 0 }]);
        snapshot(synthetic, TableId::ProductionCountryTotals, &[ProductionCountryTotalRow { country: KQA, ..ProductionCountryTotalRow::default() }]);
        let world = RocketProductionOutputRow { ticks: 1, ..RocketProductionOutputRow::default() };
        let launched = RocketProductionOutputRow { country: KQA, variant: mortar, spent_raw: 7, ticks: 1, exact: true, units: 1, units_exact: true, deliveries: 1, ..RocketProductionOutputRow::default() };
        snapshot(synthetic, TableId::RocketProductionOutput, &[world, launched]);
        let units = |value: i64| if lines_unknown.is_some() { Recorded::NotRecorded } else { Recorded::Value(value) };
        let units_reason = if lines_unknown.is_some() { ProducedValueRow::SPENDING_UNAVAILABLE } else { ProducedValueRow::KNOWN };
        let rows = [
            ProducedValueRow { country: ProducedValueRow::CLOCK, archetype: 0, since: Some(0), as_of: Some(hour), ..Default::default() },
            ProducedValueRow { country: KQA, archetype: 41, units: units(4 * n + 1), units_reason: units_reason, units_without_refits: units(3 * n + 1), units_without_refits_reason: units_reason, ic: Recorded::Value(190 * n + 7), ic_without_refits: Recorded::Value(140 * n + 7), ..Default::default() },
        ];
        snapshot(synthetic, TableId::ProducedValues, &rows);
    });
    let facts = Facts { identities: Arc::new(identities()), names: Arc::new(names()), definitions: Arc::new(Definitions::with_source(Arc::new(DEFS))), ..Facts::default() };
    Campaign { recording, stretches: vec![(0, 0, 10)], span: Span::new(0, 10).unwrap(), facts, witnessed: BTreeMap::new() }
}

#[test]
fn equipment_produced_counts_each_design_as_its_type_is_counted_from_the_design_totals() {
    let campaign = designs_campaign();
    let design = |id: u32| produced::key_of(0, produced_designs::design_part(variant_handle(id)).unwrap());
    let read = |count: &str, refits: &str, measure: &str| dataset_fixtures::series(&campaign, Registration::Stream(&produced::DATASET), &produced_instance(count, refits, measure));
    let ic = read("ic", "with", "total");
    assert_eq!(ic.at(4, design(3)), Held::Value(600), "a design's IC with refits is its new and refit totals together: 100 × 4 + 50 × 4");
    assert_eq!(ic.at(4, design(5)), Held::Value(167), "a rocket design adds the IC its sites applied, as its type's total does");
    assert_eq!(ic.at(4, produced::key_of(0, 41)), Held::Value(767), "the designs add up to their type");
    let ic_new = read("ic", "without", "total");
    assert_eq!(ic_new.at(4, design(3)), Held::Value(400), "without refits a design counts only the lines that did not refit it");
    let day = read("ic", "without", "day");
    assert_eq!(day.at(4, design(3)), Held::Missing(Arc::from(produced::INCOMPLETE)), "a design's day before the recording held a whole day is incomplete, as its type's is");
    let units = read("units", "with", "total");
    assert_eq!(units.at(4, design(3)), amount(12), "units count every line's deliveries: 2 × 4 new and 4 refitted");
    assert_eq!(units.at(4, design(5)), amount(5), "a delivered rocket counts with the lines' units");
    assert!(refused(&units.at(6, design(3)), "The factory IC a line applied was not recorded"), "once the run's lines go uncounted a design's units are not recorded with ProducedValues' own words for its type: {:?}", units.at(6, design(3)));
    assert_eq!(units.at(6, design(3)), units.at(6, produced::key_of(0, 41)), "and its type's units say the same");
    for (count, refits) in [("units", "with"), ("units", "without"), ("ic", "with"), ("ic", "without")] {
        let read = read(count, refits, "total");
        let sum = |hour: i32| [3, 5].iter().map(|&id| match read.at(hour, design(id)) {
            Held::Value(value) => value,
            other => panic!("{count} {refits}: a design reads {other:?}"),
        }).sum::<i64>();
        assert_eq!(Held::Value(sum(4)), read.at(4, produced::key_of(0, 41)), "{count} {refits}: the designs add up to their type, as ProducedValues counts it");
    }
    assert_eq!(ic.at(6, design(3)), Held::Value(900), "the run's uncounted units leave its IC known");
}

#[test]
fn equipment_produced_lines_hover_gives_each_design_s_amount_under_its_country() {
    use views::{Drilled, OptionValue as O};
    let lines = &produced_view::LINES;
    let part = |id: u32| produced_designs::design_part(variant_handle(id)).unwrap();
    let mut src = series_source(0, 3, |h, out| {
        let n = i64::from(h);
        out.set(produced::key_of(0, 41), Reading::Value(700 * n));
        out.set(produced::key_of(0, part(3)), Reading::Value(400 * n));
        out.set(produced::key_of(0, part(5)), Reading::Value(300 * n));
        out.set(produced::key_of(0, part(6)), Reading::Value(9));
    });
    let sl = slice(&mut src, 0, 3);
    let text = |t: &str| Cell::Text(TextValue::Known(Text::new(t).unwrap()));
    let mut types = Table::new([TYPE_KEY_COLUMN, dataset::categories::CATEGORY_KEY.key].iter().map(|k| Column::new(*k, *k)).collect());
    types.push(RowKey::new("t#41"), vec![text("zeqq_carbine"), text("interface_category_land")]).unwrap();
    types.push(RowKey::new("t#43"), vec![text("zeqq_hull"), text("interface_category_capital_ships")]).unwrap();
    let models = models_table(
        &[("KQA#0", 1 | 2)],
        &[
            ("KQA#0", variant_handle(3), "Zq-3", "Zeqq Carbine", "Zeqq Gear", "interface_category_land", false, &[(1, 4, Some(4))]),
            ("KQA#0", variant_handle(5), "Zq-5", "Zeqq Carbine", "Zeqq Gear", "interface_category_land", false, &[(1, 3, Some(3))]),
            ("KQA#0", variant_handle(6), "Big Hull", "Zeqq Hull", "Zeqq Hulls", "interface_category_capital_ships", false, &[(1, 1, Some(9))]),
        ],
    );
    let sides = [Side::Read(Arc::new(holders_table(&[("KQA", 0, 0, None)]))), Side::Read(Arc::new(State::new(types))), Side::Read(Arc::new(models))];
    let beside = Beside::new(lines.beside(), &sides);
    let options = lines.options([("count".to_owned(), O::Choice(Arc::from("ic"))), ("period".to_owned(), O::Choice(Arc::from("total")))]).unwrap().drilled(Some(Drilled { path: vec![Arc::from("token:41")], root: 0, label: None }));
    let Program::TimeChart(stepping) = lines.program else { panic!("expected time chart") };
    let chart = (stepping.project)(&options, &sl, &beside, 3).unwrap();
    let line = chart.keys().next().expect("KQA's carbine line").clone();
    let facts: Vec<(String, Value)> = chart.fact_at(line.as_str(), 3).into_iter().map(|(spec, value)| (spec.label.to_string(), value)).collect();
    let ic = |n: i64| Value::known(Fixed::new(i128::from(n), 5).unwrap());
    assert_eq!(facts, [("Zq-3".to_owned(), ic(800)), ("Zq-5".to_owned(), ic(600))], "the hover lists each design of the line's type with its own amount, and no design of another type");
    let picked = lines.options([("count".to_owned(), O::Choice(Arc::from("ic"))), ("period".to_owned(), O::Choice(Arc::from("total"))), ("type".to_owned(), O::Row(Some(Arc::from("41"))))]).unwrap();
    let chart = (stepping.project)(&picked, &sl, &beside, 3).unwrap();
    let line = chart.keys().next().expect("KQA's carbine line").clone();
    let labels: Vec<String> = chart.fact_at(line.as_str(), 3).into_iter().map(|(spec, _)| spec.label.to_string()).collect();
    assert_eq!(labels, ["Zq-3", "Zq-5"], "choosing the type in the picker draws that type's lines with their designs, as drilling into it does");
    for chosen in ["44", "43"] {
        let stale = lines.options([("count".to_owned(), O::Choice(Arc::from("ic"))), ("type".to_owned(), O::Row(Some(Arc::from(chosen))))]).unwrap();
        let drawn = (stepping.project)(&stale, &sl, &beside, 3);
        assert!(matches!(drawn, Err(views::Blocked::Choose(_))), "a chosen type the recording has not produced yet (44), or a ship type in Equipment Produced (43), asks for a type again, never drawing the factory total in its place: {chosen}");
    }

    let mut r = dataset::chart_read::read(&mut src, None, 0, 1, 0).unwrap();
    let gained = |gains: Vec<dataset::chart_read::Gain>| -> Vec<(i32, views::Gain)> {
        gains
            .into_iter()
            .map(|g| {
                let at = match &g {
                    dataset::chart_read::Gain::Hour { hour, .. } => *hour,
                    dataset::chart_read::Gain::Closed { bucket } => i32::try_from(bucket + 1).unwrap(),
                };
                (at, views::Gain::Series(g))
            })
            .collect()
    };
    let first = gained(std::mem::take(&mut r.gains));
    let mut edge = r.edge.clone();
    let window = views::Window::new(views::Base::Series(Box::new(r)), 0, 1, first);
    let mut stepped = (stepping.project)(&options, &views::Slice { window: Arc::clone(&window), through: 1 }, &beside, 1).unwrap();
    let appended = edge.append(&mut src, 2);
    assert_eq!(appended.failed, None);
    let gains = gained(appended.gains);
    assert!(window.extend(2, gains.clone()));
    let later = views::Slice { window: Arc::clone(&window), through: 2 };
    (stepping.step)(&options, &later, &beside, &mut stepped, &gains, 2).unwrap();
    assert_eq!(*stepped, *(stepping.project)(&options, &later, &beside, 2).unwrap(), "stepping an hour moves each design's amount as projecting it again does");
}

const TYPE_KEY_COLUMN: &str = "type-key";

#[test]
fn each_country_s_factory_ic_is_the_sum_of_the_types_each_kind_of_factory_builds_and_at_least_that_when_a_type_is_unplaced() {
    let tags = [TagNameRow { number: 0, tag: b"KQA".to_vec() }, TagNameRow { number: 1, tag: b"KQB".to_vec() }];
    let lexical = [
        LexicalTokenRow { token: 41, literal: b"zq_carbine_arch".to_vec() },
        LexicalTokenRow { token: 43, literal: b"zq_skiff_arch".to_vec() },
        LexicalTokenRow { token: 44, literal: b"zq_glider_arch".to_vec() },
    ];
    let recording = recording(1, |synthetic, h| {
        let read = i32::try_from(h).unwrap();
        snapshot(synthetic, TableId::TagNames, &tags);
        snapshot(synthetic, TableId::TagHolders, &[holder("KQA", 0, 0, KQA), holder("KQB", 1, 1, KQB)]);
        snapshot(synthetic, TableId::LexicalTokens, &lexical);
        let ic = |per_hour: i64| Recorded::Value(per_hour * i64::from(read));
        let typed = |country: u32, archetype: u32, per_hour: i64| ProducedValueRow { country, archetype, units: Recorded::Value(1), units_without_refits: Recorded::Value(1), ic: ic(per_hour), ic_without_refits: ic(per_hour), ..Default::default() };
        let rows = [
            ProducedValueRow { country: ProducedValueRow::CLOCK, archetype: 0, since: Some(0), as_of: Some(read), ..Default::default() },
            ProducedValueRow { country: KQA, archetype: ProducedValueRow::WHOLE, ic: ic(1_300), ic_without_refits: ic(1_300), ..Default::default() },
            typed(KQA, 44, 1_000),
            typed(KQA, 43, 300),
            ProducedValueRow { country: KQB, archetype: ProducedValueRow::WHOLE, ic: ic(700), ic_without_refits: ic(700), ..Default::default() },
            typed(KQB, 44, 500),
            typed(KQB, 41, 200),
        ];
        snapshot(synthetic, TableId::ProducedValues, &rows);
    });
    let facts = Facts { identities: Arc::new(identities()), names: Arc::new(names()), definitions: Arc::new(Definitions::with_source(Arc::new(DEFS))), ..Facts::default() };
    let campaign = Campaign { recording, stretches: vec![(0, 0, 10)], span: Span::new(0, 10).unwrap(), facts, witnessed: BTreeMap::new() };
    let reg = Registration::Stream(&produced::DATASET);
    let total = dataset_fixtures::series(&campaign, reg, &produced_instance("ic", "with", "total"));
    let (military, dockyards) = (|slot: u32| produced::key_of(slot, produced::MILITARY_TOTAL), |slot: u32| produced::key_of(slot, produced::DOCKYARD_TOTAL));
    assert_eq!(total.at(10, military(0)), Held::Value(10_000), "military factories' IC is the sum of the types they build (air)");
    assert_eq!(total.at(10, dockyards(0)), Held::Value(3_000), "and dockyards' the sum of theirs (other ships)");
    assert_eq!(total.at(10, military(1)), Held::AtLeast(5_000, Arc::from(produced::UNPLACED_TYPE)), "a produced type whose factories the recording does not say makes each total at least the types it places");
    assert_eq!(total.at(10, dockyards(1)), Held::AtLeast(0, Arc::from(produced::UNPLACED_TYPE)), "including a factory that built nothing placed");
    let units = dataset_fixtures::series(&campaign, reg, &produced_instance("units", "with", "total"));
    assert_eq!(units.at(10, military(0)), Held::Absent, "units of different types are not added together");

    let view = &produced_view::LINES;
    let Program::TimeChart(stepping) = view.program else { panic!("the Lines view is a time chart") };
    let mut src = series_source(0, 3, |h, out| {
        out.set(produced::key_of(0, produced::MILITARY_TOTAL), Reading::Value(1_000 * i64::from(h)));
        out.set(produced::key_of(1, produced::MILITARY_TOTAL), Reading::Value(500 * i64::from(h)));
        out.set(produced::key_of(0, 44), Reading::Value(1_000 * i64::from(h)));
    });
    let sl = slice(&mut src, 0, 3);
    let sides = [Side::Read(Arc::new(holders_table(&[("KQA", 0, 0, None), ("KQB", 1, 0, None)])))];
    let beside = Beside::new(view.beside(), &sides);
    let root = (stepping.project)(&view.options(Vec::new()).unwrap(), &sl, &beside, 3).unwrap();
    assert_eq!(root.keys().len(), 2, "at the root the Lines view draws each country's military factory IC, one line each");
    assert_ne!(root.spec().empty.as_ref().map(|e| e.label()), Some(produced_view::ONE_TYPE), "and never asks for one type");
    let counted = view.options([("count".to_owned(), OptionValue::Choice(Arc::from("units")))]).unwrap();
    use widget_data::body::{Action, Pick};
    let asked = |options: &views::Options| match (stepping.project)(options, &sl, &beside, 3) {
        Err(views::Blocked::Choose(ask)) => ask,
        other => panic!("a choice the user must make is asked for, never drawn or called not recorded: {other:?}"),
    };
    let offered = asked(&counted);
    assert_eq!(offered.title.as_deref(), Some(produced_view::ONE_TYPE), "units of different types are never added, so units still ask for one type");
    assert_eq!(offered.control, Some(Action::Pick(Pick::new("count", "ic", produced_view::COUNT_IC))), "and offers the one move that draws here: count IC");
    let unconverted = asked(&view.options([("conversions".to_owned(), OptionValue::Toggle(false))]).unwrap());
    assert_eq!((unconverted.title.as_deref(), unconverted.control), (Some(produced_view::IC_WITH_CONVERSIONS), Some(Action::Pick(Pick::toggle("conversions", true, "Count Conversions")))), "IC without conversions has no series here, so the one move is the toggle that counts them");
    let category = view.options(Vec::new()).unwrap().drilled(Some(views::Drilled { path: vec![Arc::from("c:interface_category_land")], root: 0, label: Some(Arc::from("Land Equipment")) }));
    let drilled = asked(&category);
    assert_eq!((drilled.title.as_deref(), drilled.control), (Some(produced_view::ONE_TYPE), Some(Action::Choose(produced_view::TYPE_CHOICES.choose))), "a category in IC asks for one type and opens the equipment type chooser");
    let text = |t: &str| Cell::Text(TextValue::Known(Text::new(t).unwrap()));
    let mut types = Table::new(vec![Column::new("type-key", "type-key"), Column::new("category-key", "category-key")]);
    types.push(RowKey::from("t#44"), vec![text("zeqq_tank"), text("interface_category_land")]).unwrap();
    let typed_sides = [Side::Read(Arc::new(holders_table(&[("KQA", 0, 0, None), ("KQB", 1, 0, None)]))), Side::Read(Arc::new(State::new(types)))];
    let typed_beside = Beside::new(view.beside(), &typed_sides);
    let chosen = view.options([("type".to_owned(), OptionValue::Row(Some(Arc::from("44"))))]).unwrap().drilled(category.drill().cloned());
    assert!((stepping.project)(&chosen, &sl, &typed_beside, 3).is_ok_and(|lines| lines.keys().len() > 0), "the chosen type draws its lines in the category");
    let elsewhere = view.options([("type".to_owned(), OptionValue::Row(Some(Arc::from("44"))))]).unwrap().drilled(Some(views::Drilled { path: vec![Arc::from("c:interface_category_air")], root: 0, label: Some(Arc::from("Air Equipment")) }));
    assert!(matches!((stepping.project)(&elsewhere, &sl, &typed_beside, 3), Err(views::Blocked::Choose(_))), "a chosen type from another category asks again rather than drawing the wrong one");
    let mut older = series_source(0, 3, |h, out| {
        out.set(produced::key_of(0, produced::WHOLE), Reading::Value(1_000 * i64::from(h)));
        out.set(produced::key_of(0, 44), Reading::Value(1_000 * i64::from(h)));
    });
    let older = slice(&mut older, 0, 3);
    assert_eq!((stepping.project)(&view.options(Vec::new()).unwrap(), &older, &beside, 3).err(), Some(views::not_recorded(produced_view::TOTALS_UNKEPT)), "a series written before it kept factory totals says they are not recorded, never that no country produced");
}

#[test]
fn equipment_produced_series_lines_and_race_match_recorded_totals_and_follow_holders() {
    let campaign = output_campaign();
    let reg = Registration::Stream(&produced::DATASET);
    let whole = |slot: u32| produced::key_of(slot, produced::WHOLE);
    let read = dataset_fixtures::series(&campaign, reg, &produced_instance("ic", "without", "total"));
    for mix in [&produced_view::MIX, &produced_view::SHIPS_MIX] {
        assert_eq!(mix.options(Vec::new()).unwrap().choice(views::chart::SHOW_AS), views::chart::COUNT, "{}: a mix draws its stacks at their length, so the largest producer reads first, as the race does", mix.id());
    }

    assert_eq!(read.at(BASE_HOUR, whole(0)), Held::Value(1_000_000));
    assert_eq!(read.at(BASE_HOUR, produced::key_of(0, 41)), Held::Value(999_999), "each equipment type is its own line");
    assert_eq!(read.at(BASE_HOUR, whole(1)), Held::Value(600_000));
    assert_eq!(read.at(BASE_HOUR, whole(STRAY)), Held::Absent, "stray country is withheld");
    assert!(matches!(read.at(BASE_HOUR + 3, whole(1)), Held::Missing(why) if why.contains("final count")));
    assert!(matches!(read.dark(BASE_HOUR + 5), Some(Dark::Blind(_))));
    assert!(matches!(read.dark(BASE_HOUR + 8), Some(Dark::Gap(_))));
    assert_eq!(read.at(BASE_HOUR + 12, whole(1)), Held::Value(1_600_000), "KQA re-keys onto slot 1 after swap");
    assert_eq!(read.at(BASE_HOUR + 12, whole(0)), Held::Value(600_000), "KQB re-keys onto slot 0 after swap");

    let windows = window_campaign();
    let day = dataset_fixtures::series(&windows, reg, &produced_instance("ic", "without", "day"));
    assert!(refused(&day.at(23, whole(0)), produced::INCOMPLETE), "a day before the first read is not held");
    assert_eq!(day.at(24, whole(0)), Held::Value(24_000), "the day before the read at 24 is the running total at 24 less the total at 0");
    assert_eq!(day.at(29, whole(0)), Held::Value(24_000), "until the next read the day is the one ending at the latest read");
    assert!(matches!(day.dark(10), Some(Dark::Blind(_))));
    assert_eq!(day.at(36, whole(0)), Held::Value(24_000), "a day reaching across an hour the table was missing still ends at a read either side");
    assert!(refused(&day.at(36, whole(2)), produced::INCOMPLETE), "a slot whose holder changed inside the day is not given the day");
    assert_eq!(day.at(36, whole(1)), Held::Absent, "the slot left behind is no longer anyone's");
    assert!(refused(&day.at(42, whole(0)), produced::RESTARTED), "a day that began before counting restarted");
    assert!(refused(&day.at(48, whole(0)), produced::RESTARTED));
    assert!(matches!(day.dark(52), Some(Dark::Gap(_))));
    assert!(refused(&day.at(66, whole(0)), produced::INCOMPLETE), "after a gap a day needs a read a day after the gap");
    assert_eq!(day.at(24, produced::key_of(0, 42)), Held::Value(14_400), "each type has its own day");
    let week = dataset_fixtures::series(&windows, reg, &produced_instance("ic", "without", "week"));
    assert!(refused(&week.at(36, whole(0)), produced::INCOMPLETE), "a week needs a read a week back");
    let units = dataset_fixtures::series(&windows, reg, &produced_instance("units", "without", "day"));
    assert_eq!(units.at(24, produced::key_of(0, 41)), amount(8), "units delivered in the day, whole units at five decimals");
    assert_eq!(units.at(24, produced::key_of(0, 42)), amount(4));
    let refits = dataset_fixtures::series(&windows, reg, &produced_instance("units", "with", "day"));
    assert_eq!(refits.at(24, produced::key_of(0, 42)), amount(12), "counting refitted ships reads the units with refits");
    let total = dataset_fixtures::series(&windows, reg, &produced_instance("units", "without", "total"));
    assert_eq!(total.at(30, produced::key_of(0, 41)), amount(10), "since recording start is the running total itself");

    let types_reg = Registration::Chain(&produced_types::DATASET);
    let types = dataset_fixtures::states(&windows, types_reg, &produced_types::TYPES.instance(produced_types::TYPES.defaults()));
    let listed = &types[&24];
    let rows: Vec<&str> = listed.table.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(rows, ["t#41", "t#42"], "every type some country produced, never the whole or the clock");
    let name_col = listed.table.column(NAME.key).unwrap();
    assert_eq!(listed.table.cell(0, name_col).text().and_then(TextValue::text).map(Text::as_str), Some("Zeqq Carbines"));
    let units_col = listed.table.column(produced_types::UNITS.key).unwrap();
    assert_eq!(listed.table.cell(0, units_col).value().and_then(Value::measured), Some(Fixed::new(i128::from(44 * produced::UNIT_SCALE), 5).unwrap()), "carbines of every country together");
    let offered: Vec<(String, String)> = views::choices::listed(&produced_view::TYPE_CHOICES, listed).into_iter().map(|row| (row.key, row.label)).collect();
    assert!(offered.contains(&("41".to_owned(), "Zeqq Carbines".to_owned())) && offered.len() == 2, "the equipment type chooser lists each produced type by its recorded name, keyed by its token");
    assert_eq!(views::choices::hosted(&produced_view::LINES, &produced_view::TYPE_OPTION), Ok(()), "and the Lines view reads the table it lists from");

    let _ = listed;
}

type Line = (u8, i64, Option<i64>);
type Design<'a> = (&'a str, u64, &'a str, &'a str, &'a str, &'a str, bool, &'a [Line]);

fn models_table(countries: &[(&str, i64)], designs: &[Design<'_>]) -> State {
    let keys = ["name", "type-name", "factory", "category", "category-art", "category-key", "type-key", "reworks", "flags", "payload"];
    let mut table = Table::new(keys.iter().map(|k| Column::new(*k, *k)).collect());
    let text = |t: &str| Cell::Text(TextValue::Known(Text::new(t).unwrap()));
    for (holder, flags) in countries {
        let flags = Cell::Value(Value::known(Fixed::integer(i128::from(*flags))));
        table.push(RowKey::new(format!("C/{holder}")), vec![text(holder), Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, Cell::Empty, flags, Cell::Empty]).unwrap();
    }
    for (holder, variant, name, kind, category, key, reworks, lines) in designs {
        let rows: Vec<game_model::production_detail::DesignRow> =
            lines.iter().map(|&(purpose, units, spent)| game_model::production_detail::DesignRow { purpose, units, inexact_rows: 0, spent: spent.map(|ic| ic * 100_000), spent_reason: 1 }).collect();
        let payload = game_model::production_detail::encode_design_rows(&rows);
        let factory = if key.contains("ships") { "Dockyards" } else { "Military Factories" };
        let type_key = kind.to_lowercase().replace(' ', "_");
        let one = Cell::Value(Value::known(Fixed::integer(1)));
        let reworks = Cell::Value(Value::known(Fixed::integer(i128::from(*reworks))));
        table.push(RowKey::new(format!("M/{holder}/d:{variant}")), vec![text(name), text(kind), text(factory), text(category), Cell::Empty, text(key), text(&type_key), reworks, one, text(&payload)]).unwrap();
    }
    State { table, missing: None, population: dataset::rows::Population::default() }
}

#[test]
fn equipment_and_ships_produced_drill_from_categories_to_designs_and_hold_what_has_no_meaning() {
    use views::{Drilled, OptionValue as O};
    const ARMOR: &str = "interface_category_armor";
    let armor = format!("c:{ARMOR}");
    let state = models_table(
        &[("KQA#0", 1), ("KQB#1", 1 | 4)],
        &[
            ("KQA#0", 1, "Zq-1", "Heavy Tread", "Zeqq Treads", ARMOR, true, &[(1, 10, Some(100)), (2, 0, Some(20))]),
            ("KQA#0", 2, "Zq-2", "Light Tread", "Zeqq Treads", ARMOR, true, &[(1, 25, Some(50))]),
            ("KQA#0", 3, "Zq-3", "Zeqq Carbine", "Zeqq Gear", "interface_category_land", false, &[(1, 300, Some(30))]),
            ("KQA#0", 4, "Zq-4", "Big Hull", "Zeqq Hulls", "interface_category_capital_ships", false, &[(1, 1, Some(300)), (2, 0, Some(0))]),
            ("KQB#1", 5, "Zq-5", "Heavy Tread", "Zeqq Treads", ARMOR, true, &[(1, 4, Some(40))]),
        ],
    );
    let race = &produced_view::RACE;
    let Program::BarsAt(project) = race.program else { panic!("expected bars per hour") };
    let sides = [Side::Read(Arc::new(state)), Side::Read(countries_table()), Side::Without("no types".into())];
    let beside = Beside::new(race.beside(), &sides);
    let state = State::new(Table::new(Vec::new()));
    let at = |path: &[&str], root: usize, options: &[(&str, O)]| {
        let given = options.iter().map(|(k, v)| ((*k).to_owned(), v.clone()));
        race.options(given).unwrap().drilled(Some(Drilled { path: path.iter().map(|p| Arc::from(*p)).collect(), root, label: Some(Arc::from("Panther")) }))
    };
    let project_at = |options: &views::Options| project(options, &state, &Population::default(), &beside, BASE_HOUR);
    let labels = |m: &Valid<widget_models::bars::BarsModel>| m.rows.columns().iter().filter(|c| c.key.starts_with("part:")).map(|c| c.label.to_string()).collect::<Vec<_>>();
    let total = |m: &Valid<widget_models::bars::BarsModel>| m.spec.0.total.as_ref().unwrap().printed();

    let top = project_at(&race.options([]).unwrap()).unwrap();
    assert_eq!(
        labels(&top),
        ["Zeqq Gear", "Zeqq Treads: Heavy Tread", "Zeqq Treads: Light Tread"],
        "Zeqq Treads is 210 of 240 IC, past two thirds, so it opens into its types; the dockyard's capital ship is not here"
    );
    assert_eq!(total(&top), "Total 240+ IC", "the foot adds every country, at least where a load missed hours, and marks the bound with a plus alone");
    let gear = top.rows.columns().iter().find(|c| &*c.label == "Zeqq Gear").map(|c| Arc::clone(&c.key)).unwrap();
    let without = project_at(&race.options([("hidden".to_owned(), O::Rows(vec![gear]))]).unwrap()).unwrap();
    assert_eq!(total(&without), "Total 210 IC", "a hidden part leaves the foot: the 30 IC of Zeqq Gear");
    assert!(matches!(without.spec.0.total.as_ref().unwrap().value, Value::Partial { .. }), "a lower bound less a lower bound is still partial, with no direction to mark");
    let kept = widget_models::bars::parts::SHOWN;
    let kinds: Vec<String> = (0..kept + 2).map(|n| format!("Tread {n}")).collect();
    let line: &[Line] = &[(1, 1, Some(10))];
    let designs: Vec<Design<'_>> = kinds.iter().enumerate().map(|(n, kind)| ("KQA#0", u64::try_from(n).unwrap(), kind.as_str(), kind.as_str(), "Zeqq Treads", ARMOR, false, line)).collect();
    let many = models_table(&[("KQA#0", 1)], &designs);
    let parts = [Side::Read(Arc::new(many)), Side::Read(countries_table()), Side::Without("no types".into())];
    let options = race.options([("hidden".to_owned(), O::Rows(vec![Arc::from(widget_data::legend_toggle::OTHER_ID)]))]).unwrap();
    let without_other = project(&options, &state, &Population::default(), &Beside::new(race.beside(), &parts), BASE_HOUR).unwrap();
    assert_eq!(total(&without_other), format!("Total {} IC", kept * 10), "the world total excludes the same parts as the hidden Other segments");
    let drill = top.spec.0.drill.as_ref().unwrap();
    let into = drill.part(&format!("part:{armor}/t:heavy_tread")).map(|i| (i.ids.iter().map(ToString::to_string).collect::<Vec<_>>(), i.title.to_string()));
    assert_eq!(into, Some((vec![armor.clone(), "t:heavy_tread".to_owned()], "Heavy Tread Produced".to_owned())), "a part inside an open part drills through it");

    let heavy = at(&[&armor, "t:heavy_tread"], 0, &[("count", O::Choice(Arc::from("units")))]);
    let m = project_at(&heavy).unwrap();
    assert_eq!(m.rows.rows().iter().map(|r| r.key.as_str()).collect::<Vec<_>>(), ["KQA#0", "KQB#1"]);
    assert_eq!(m.rows.cell(0, m.rows.column("value").unwrap()).value().and_then(Value::measured), Some(Fixed::integer(10)), "units count new production only");
    assert_eq!(total(&m), "Total 14+ Units");
    let trail: Vec<String> = m.spec.0.drill.as_ref().unwrap().trail.iter().map(|s| s.title.to_string()).collect();
    assert_eq!(trail, ["Zeqq Treads Produced", "Heavy Tread Produced"]);
    assert_eq!(m.spec.0.drill.as_ref().unwrap().share.as_deref(), None, "the share is said only when counting IC");

    let table = &produced_view::TABLE;
    let Program::Table(project_table) = table.program else { panic!("expected a table") };
    let drilled = table.options([]).unwrap().drilled(Some(Drilled { path: vec![Arc::from(armor.as_str()), Arc::from("t:heavy_tread")], root: 0, label: None }));
    let t = project_table(&drilled, &state, &Population::default(), &Beside::new(table.beside(), &sides), BASE_HOUR).unwrap();
    let kqa = t.rows().position(&RowKey::new("KQA#0")).unwrap();
    let cell = |key: &str| t.rows().cell(kqa, t.column(key).unwrap()).value().cloned();
    assert_eq!(cell("per-unit"), Some(Value::known(Fixed::new(1000, 2).unwrap())), "IC per unit is new production's IC over its units: 100 IC for 10");
    assert_eq!((cell("new"), cell("conversions")), (Some(Value::known(Fixed::integer(100))), Some(Value::known(Fixed::integer(20)))));

    let converted = at(&[&armor, "t:heavy_tread", "p:conversions"], 0, &[("count", O::Choice(Arc::from("units")))]);
    assert_eq!(total(&project_at(&converted).unwrap()), "Total 20 IC", "under Conversions units mean nothing, so the widget counts IC");
    let lean = at(&[&armor, "t:heavy_tread"], 0, &[("conversions", O::Toggle(false))]);
    assert_eq!(total(&project_at(&lean).unwrap()), "Total 140+ IC", "Count Conversions off leaves conversions out");
    let ic = project_at(&at(&[&armor], 0, &[])).unwrap();
    assert_eq!(ic.spec.0.drill.as_ref().unwrap().share.as_deref(), Some("88%"), "a drilled part says its share of the widget's whole");

    assert_eq!(project_at(&at(&["t:panther"], 1, &[])).err(), Some(views::common::drill_gone("Panther")), "a rooted widget whose part is gone says so by its last-known name and offers the way out");
    assert!(project_at(&at(&[&armor, "t:panther"], 1, &[])).is_ok(), "below the root a part that is gone steps back to the deepest level that exists");

    let held = |m: &Valid<widget_models::bars::BarsModel>| m.spec.0.drill.as_ref().unwrap().held.iter().map(|held| format!("{}: {}", held.option, held.why)).collect::<Vec<_>>();
    let light = project_at(&at(&[&armor, "t:light_tread"], 0, &[])).unwrap();
    assert_eq!((labels(&light), held(&light)), (vec!["New Production".to_owned(), "Conversions".to_owned()], Vec::new()), "a type the definitions let convert shows Conversions, empty until something converts");
    let carbine = project_at(&at(&["c:interface_category_land", "t:zeqq_carbine"], 0, &[])).unwrap();
    assert_eq!((labels(&carbine), held(&carbine)), (vec!["New Production".to_owned()], vec![format!("conversions: {}", produced_view::NOTHING_CONVERTS)]), "a type that cannot be converted has New Production alone, and Count Conversions is held");

    let ships = &produced_view::SHIPS_RACE;
    let Program::BarsAt(project_ships) = ships.program else { panic!("expected bars per hour") };
    let m = project_ships(&ships.options([]).unwrap(), &state, &Population::default(), &Beside::new(ships.beside(), &sides), BASE_HOUR).unwrap();
    assert_eq!((labels(&m), total(&m)), (vec!["Zeqq Hulls".to_owned()], "Total 300 IC".to_owned()), "Ships Produced holds dockyard output alone");
    let hull = ships.options([]).unwrap().drilled(Some(Drilled { path: vec![Arc::from("c:interface_category_capital_ships"), Arc::from("t:big_hull")], root: 0, label: None }));
    let m = project_ships(&hull, &state, &Population::default(), &Beside::new(ships.beside(), &sides), BASE_HOUR).unwrap();
    assert_eq!(labels(&m), ["New Ships"], "the recorded definitions rule out a refit into this hull");
    assert_eq!(held(&m), [format!("refits: {}", produced_view::NOTHING_REFITS)], "and Count Refits is held with its reason");

    let Side::Read(original) = &sides[0] else { unreachable!() };
    let mut unknown = original.as_ref().clone();
    let row = unknown.table.position(&RowKey::from("M/KQA#0/d:4")).unwrap();
    unknown.table.set(row, unknown.table.column("reworks").unwrap(), Cell::Empty);
    let sides = [Side::Read(Arc::new(unknown)), Side::Read(countries_table()), Side::Without("no types".into())];
    let m = project_ships(&hull, &state, &Population::default(), &Beside::new(ships.beside(), &sides), BASE_HOUR).unwrap();
    assert_eq!(labels(&m), ["New Ships", "Refits"]);

    let held = |path: &str, option: &str, choice: Option<&str>| produced_view::greyed("equipment-produced", option, choice, &|name: &str| (name == produced_view::DRILL_PATH).then(|| path.to_owned()));
    assert_eq!(held("", "count", Some("units")), Some(produced_view::ONE_TYPE));
    assert_eq!(held(&format!("{armor}/t:heavy_tread"), "count", Some("units")), None);
    assert_eq!(held(&format!("{armor}/t:heavy_tread/p:conversions"), "count", Some("units")), Some(produced_view::NEW_ONLY));
    assert_eq!(held(&format!("{armor}/t:heavy_tread/p:new"), "split", None), Some(produced_view::ALWAYS_BY_DESIGN));
    let typed = format!("{armor}/t:heavy_tread");
    let period = |count: &str, conversions: &str| {
        produced_view::greyed("equipment-produced", "period", Some("week"), &|name: &str| match name {
            produced_view::DRILL_PATH => Some(typed.clone()),
            "count" => Some(count.to_owned()),
            "conversions" => Some(conversions.to_owned()),
            _ => None,
        })
    };
    assert_eq!(period("ic", "on"), None, "a period at one type reads production.produced, which matches produced-models' IC with conversions counted");
    assert_eq!(period("units", "on"), Some(produced_view::IC_WITH_CONVERSIONS), "the series' units count converted units, which Units leaves out");
    assert_eq!(period("ic", "off"), Some(produced_view::IC_WITH_CONVERSIONS), "the series without refits still counts conversions");
}

#[test]
fn a_part_opens_at_two_thirds_stays_open_down_to_sixty_two_percent_and_keeps_its_colour_for_the_session() {
    const ARMOR: &str = "interface_category_armor";
    let armor: Arc<str> = Arc::from(format!("c:{ARMOR}"));
    let race = &produced_view::RACE;
    let Program::BarsAt(project) = race.program else { panic!("expected bars per hour") };
    let empty = State::new(Table::new(Vec::new()));
    let drawn = |treads: i64, kept: &widget_data::drill::Kept| {
        let heavy = [(1, 10, Some(treads - 20))];
        let light = [(1, 10, Some(20))];
        let gear = [(1, 10, Some(100 - treads))];
        let state = models_table(
            &[("KQA#0", 1)],
            &[
                ("KQA#0", 1, "Zq-1", "Heavy Tread", "Zeqq Treads", ARMOR, true, &heavy),
                ("KQA#0", 2, "Zq-2", "Light Tread", "Zeqq Treads", ARMOR, true, &light),
                ("KQA#0", 3, "Zq-3", "Zeqq Carbine", "Zeqq Gear", "interface_category_land", false, &gear),
            ],
        );
        let sides = [Side::Read(Arc::new(state)), Side::Read(countries_table()), Side::Without("no types".into())];
        let options = race.options([]).unwrap().remembering(kept);
        project(&options, &empty, &Population::default(), &Beside::new(race.beside(), &sides), BASE_HOUR).unwrap()
    };
    let labels = |m: &Valid<widget_models::bars::BarsModel>| m.rows.columns().iter().filter(|c| c.key.starts_with("part:")).map(|c| c.label.to_string()).collect::<Vec<_>>();
    let open = vec!["Zeqq Gear".to_owned(), "Zeqq Treads: Heavy Tread".to_owned(), "Zeqq Treads: Light Tread".to_owned()];
    let closed = vec!["Zeqq Gear".to_owned(), "Zeqq Treads".to_owned()];
    let none = widget_data::drill::Kept::default();
    let was_open = widget_data::drill::Kept { opened: vec![Arc::clone(&armor)], colours: Vec::new() };

    let grown = drawn(67, &none);
    assert_eq!(labels(&grown), open, "at two thirds the part opens");
    assert_eq!(grown.spec.0.kept.as_ref().map(|k| k.opened.clone()), Some(vec![Arc::clone(&armor)]), "and the model remembers it for the next projection");
    assert_eq!(labels(&drawn(64, &none)), closed, "at 64% a closed part stays closed");
    assert_eq!(labels(&drawn(64, &was_open)), open, "at 64% a part already open stays open");
    assert_eq!(labels(&drawn(61, &was_open)), closed, "below 62% it closes");

    let paint = |m: &Valid<widget_models::bars::BarsModel>, label: &str| m.rows.columns().iter().find(|c| &*c.label == label).and_then(|c| c.paint);
    let held = widget_data::drill::Kept { opened: Vec::new(), colours: vec![(Arc::from("c:interface_category_land"), 5)] };
    let m = drawn(50, &held);
    assert_eq!(paint(&m, "Zeqq Gear"), Some(Paint::Series(5)), "a part keeps the colour it was given earlier in the session");
    assert_eq!(paint(&m, "Zeqq Treads"), Some(Paint::Series(0)), "a part new to the level takes the first colour not in use");

    let names = ["Tread A", "Tread B", "Tread C", "Tread D", "Tread E", "Tread F", "Tread G", "Tread H", "Tread I"];
    let made: Vec<[Line; 1]> = (0..names.len()).map(|at| [(1, 10, Some(100 - i64::try_from(at).unwrap()))]).collect();
    let gear = [(1, 10, Some(5))];
    let mut designs: Vec<Design<'_>> = names.iter().zip(&made).enumerate().map(|(at, (name, made))| ("KQA#0", u64::try_from(at).unwrap() + 1, "Zq", *name, "Zeqq Treads", ARMOR, true, &made[..])).collect();
    designs.push(("KQA#0", 20, "Zq-G", "Zeqq Carbine", "Zeqq Gear", "interface_category_land", false, &gear));
    let state = models_table(&[("KQA#0", 1)], &designs);
    let sides = [Side::Read(Arc::new(state)), Side::Read(countries_table()), Side::Without("no types".into())];
    let wide = project(&race.options([]).unwrap().remembering(&none), &empty, &Population::default(), &Beside::new(race.beside(), &sides), BASE_HOUR).unwrap();
    let mut every: Vec<String> = names.iter().map(|name| format!("Zeqq Treads: {name}")).collect();
    every.insert(0, "Zeqq Gear".to_owned());
    assert_eq!(labels(&wide), every, "an open part hands every one of its parts, however many; the bars fold what has no room");

    let drilled = |path: &[&str]| race.options([]).unwrap().drilled(Some(views::Drilled { path: path.iter().map(|p| Arc::from(*p)).collect(), root: 0, label: None }));
    let category = project(&drilled(&[&armor]), &empty, &Population::default(), &Beside::new(race.beside(), &sides), BASE_HOUR).unwrap();
    assert_eq!(labels(&category), names.map(str::to_owned), "a category hands every one of its types, however many; the bars fold what has no room");
    let saved = project(&drilled(&[&armor, "o:", "t:tread_i"]), &empty, &Population::default(), &Beside::new(race.beside(), &sides), BASE_HOUR).unwrap();
    let trail: Vec<String> = saved.spec.0.drill.as_ref().unwrap().trail.iter().map(|s| s.title.to_string()).collect();
    assert_eq!(trail, ["Zeqq Treads Produced", "Tread I Produced"], "a drill saved through the Other the view once made still reaches its type");

    let made: Vec<[Line; 1]> = (0..7).map(|at| [(1, 10, Some(70 - 5 * at))]).collect();
    let titles: Vec<String> = (1..=7).map(|n| format!("Zq-{n}")).collect();
    let many: Vec<Design<'_>> = made.iter().zip(&titles).enumerate().map(|(at, (made, title))| ("KQA#0", u64::try_from(at).unwrap() + 1, title.as_str(), "Heavy Tread", "Zeqq Treads", ARMOR, true, &made[..])).collect();
    let sides = [Side::Read(Arc::new(models_table(&[("KQA#0", 1)], &many))), Side::Read(countries_table()), Side::Without("no types".into())];
    let designs = project(&drilled(&[&armor, "t:heavy_tread", "p:new"]), &empty, &Population::default(), &Beside::new(race.beside(), &sides), BASE_HOUR).unwrap();
    let parts: Vec<_> = designs.rows.columns().iter().filter(|c| c.key.starts_with("part:")).collect();
    assert_eq!(parts.len(), 7, "a country hands every one of its designs, however many; the bars fold what has no room: {:?}", labels(&designs));
}

#[test]
fn an_equipment_widget_saved_on_a_dockyard_type_draws_ships_produced_and_asks_to_become_it_once_the_recording_names_the_type() {
    use views::Drilled;
    let state = models_table(&[("KQA#0", 1)], &[("KQA#0", 4, "Zq-4", "Big Hull", "Zeqq Hulls", "interface_category_capital_ships", false, &[(1, 1, Some(300))])]);
    let text = |t: &str| Cell::Text(TextValue::Known(Text::new(t).unwrap()));
    let mut types = Table::new(vec![Column::new("type-key", "Type Key"), Column::new(dataset::categories::CATEGORY_KEY.key, "Category Key")]);
    types.push(RowKey::new("t#7"), vec![text("big_hull"), text("interface_category_capital_ships")]).unwrap();
    let types = State { table: types, missing: None, population: dataset::rows::Population::default() };
    let race = &produced_view::RACE;
    let Program::BarsAt(project) = race.program else { panic!("expected bars per hour") };
    let empty = State::new(Table::new(Vec::new()));
    let rooted = race.options([]).unwrap().drilled(Some(Drilled { path: vec![Arc::from("token:7")], root: 1, label: Some(Arc::from("Big Hull")) }));
    let total = |m: &Valid<widget_models::bars::BarsModel>| m.spec.0.total.as_ref().unwrap().words(false).into_iter().map(|(t, _)| t).collect::<Vec<_>>().join(" ");
    let named = [Side::Read(Arc::new(state.clone())), Side::Read(countries_table()), Side::Read(Arc::new(types))];
    let m = project(&rooted, &empty, &Population::default(), &Beside::new(race.beside(), &named), BASE_HOUR).unwrap();
    assert_eq!(total(&m), "Total 300 IC", "the hull is drawn from dockyard output");
    assert_eq!(m.spec.0.drill.as_ref().unwrap().moved.as_deref(), Some(produced_view::SHIPS.kind), "and the widget asks to become Ships Produced");
    let unnamed = [Side::Read(Arc::new(state)), Side::Read(countries_table()), Side::Without("no types".into())];
    let m = project(&rooted, &empty, &Population::default(), &Beside::new(race.beside(), &unnamed), BASE_HOUR);
    assert!(m.is_err() || m.as_ref().is_ok_and(|m| m.spec.0.drill.as_ref().is_some_and(|d| d.moved.is_none())), "while the type is not named it stays what it was saved as");
}

#[test]
fn equipment_produced_counts_rocket_site_output_as_its_lines_total_does_and_ships_produced_never_does() {
    use views::{Drilled, OptionValue as O};
    const AIR: &str = "interface_category_air";
    let models = |country_flags: i64, rocket: &str| {
        let mut state = models_table(
            &[("KQA#0", country_flags)],
            &[
                ("KQA#0", 3, "Zq-3", "Zeqq Carbine", "Zeqq Gear", "interface_category_land", false, &[(1, 300, Some(30))]),
                ("KQA#0", 4, "Zq-4", "Big Hull", "Zeqq Hulls", "interface_category_capital_ships", false, &[(1, 1, Some(300))]),
            ],
        );
        let text = |t: &str| Cell::Text(TextValue::Known(Text::new(t).unwrap()));
        let value = |n: i128| Cell::Value(Value::known(Fixed::integer(n)));
        let cells = vec![text("Zq-R"), text("Zeqq Rocket"), text("Military Factories"), text("Zeqq Rockets"), Cell::Empty, text(AIR), text("zeqq_rocket"), value(0), value(1 | 2), text(rocket)];
        state.table.push(RowKey::new("M/KQA#0/r:9"), cells).unwrap();
        Side::Read(Arc::new(state))
    };
    let race = &produced_view::RACE;
    let empty = State::new(Table::new(Vec::new()));
    let drawn = |view: &views::View, models: Side, options: &views::Options| {
        let Program::BarsAt(project) = view.program else { panic!("expected bars per hour") };
        let sides = [models, Side::Read(countries_table()), Side::Without("no types".into())];
        project(options, &empty, &Population::default(), &Beside::new(view.beside(), &sides), BASE_HOUR).unwrap()
    };
    let total = |m: &Valid<widget_models::bars::BarsModel>| m.spec.0.total.as_ref().unwrap().printed();
    let labels = |m: &Valid<widget_models::bars::BarsModel>| m.rows.columns().iter().filter(|c| c.key.starts_with("part:")).map(|c| c.label.to_string()).collect::<Vec<_>>();

    let delivered = "5:1:1200000";
    let top = drawn(race, models(1 | 2, delivered), &race.options([]).unwrap());
    assert_eq!(total(&top), "Total 42 IC", "the 12 IC rocket sites applied count with the 30 IC of carbines, as the military factory total of production.produced counts them; the hull is not here");
    assert_eq!(labels(&top), ["Zeqq Gear", "Zeqq Rockets"], "rockets sit in the category the game's definitions give them");
    let rockets = race.options([("count".to_owned(), O::Choice(Arc::from("units")))]).unwrap().drilled(Some(Drilled { path: vec![Arc::from(format!("c:{AIR}")), Arc::from("t:zeqq_rocket")], root: 0, label: None }));
    let units = drawn(race, models(1 | 2, delivered), &rockets);
    assert_eq!(units.rows.cell(0, units.rows.column("value").unwrap()).value().and_then(Value::measured), Some(Fixed::integer(5)), "rockets delivered are new production's units");

    let unexact = drawn(race, models(1 | 2, "5:0:1200000"), &rockets);
    assert!(matches!(unexact.rows.cell(0, unexact.rows.column("value").unwrap()).value(), Some(Value::NotRecorded(why)) if why.as_str() == game_model::production_detail::ProducedUnknown::RocketInputInexact.reason_text()), "a rocket count the site did not keep exactly is not recorded, never a guess");
    let unread = drawn(race, models(1, delivered), &race.options([]).unwrap());
    assert!(total(&unread).contains("30+") && !total(&unread).contains("Not Recorded"), "while rocket site output was not recorded the total is at least the lines' output, marked by a plus alone: {}", total(&unread));

    let ships = &produced_view::SHIPS_RACE;
    assert_eq!(total(&drawn(ships, models(1 | 2, delivered), &ships.options([]).unwrap())), "Total 300 IC", "Ships Produced holds dockyard output alone, never a rocket");
}

#[test]
fn a_month_before_is_the_same_day_or_the_shorter_months_last() {
    use game_model::calendar::HOUR_EPOCH;
    let day = |days: i32, hour: i32| HOUR_EPOCH + days * 24 + hour;
    assert_eq!(produced::month_before(day(365 + 31 + 14, 6)), Some(day(365 + 14, 6)));
    assert_eq!(produced::month_before(day(365 + 31 + 28 + 30, 0)), Some(day(365 + 31 + 27, 0)));
    assert_eq!(produced::month_before(day(365 + 3, 1)), Some(day(334 + 3, 1)));
    assert_eq!(produced::month_before(day(3, 1)), None);
    assert_eq!(produced::month_before(HOUR_EPOCH - 1), None);
}

#[test]
fn equipment_stockpile_table_and_time_lines_sum_variants_compute_logistics_and_name_parts() {
    let campaign = output_campaign();
    let reg = Registration::Chain(&stockpile::DATASET);
    let instance = stockpile::STOCKPILE.instance(stockpile::STOCKPILE.defaults());
    let states = dataset_fixtures::states(&campaign, reg, &instance);
    let read = dataset_fixtures::series(&campaign, reg, &instance);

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
    let (mk1, mk2) = (format!("KQA#0/t#41/v#{}", variant_handle(11)), format!("KQA#0/t#41/v#{}", variant_handle(12)));
    assert_eq!(cell(h0, &mk1, NAME.key), &Cell::Text(TextValue::Known(Text::new("Keqqa Mk1").unwrap())), "each design the country stores or makes sits under its type");
    let cannon = format!("KQA#0/t#42/v#{}", variant_handle(13));
    assert_eq!(cell(h0, &cannon, NAME.key), cell(h0, "KQA#0/t#42", NAME.key), "a design with no name of its own takes the name the game gives it, its equipment's, even where that is its type's, and is still listed");
    assert_eq!((cell(h0, &mk1, stockpile::STORED.key), cell(h0, &mk2, stockpile::STORED.key)), (&Cell::Value(Value::known(Fixed::new(50_000_000, 5).unwrap())), &Cell::Value(Value::known(Fixed::new(25_000_000, 5).unwrap()))), "the type's stock split by design");
    assert_eq!((cell(h0, &mk1, stockpile::PRODUCED.key), cell(h0, &mk2, stockpile::PRODUCED.key)), (&Cell::Value(Value::known(Fixed::new(250_000, 5).unwrap())), &Cell::Value(Value::known(Fixed::ZERO))), "a design no line makes makes none");
    assert_eq!(cell(h0, &mk1, stockpile::ORIGIN.key), &Cell::Value(Value::known(Fixed::integer(0))), "the design's own country, by its slot");
    assert_eq!(cell(h0, &mk1, stockpile::NEED.key), &Cell::Empty, "the game keeps need and balance for the whole type, never a design");

    assert_eq!(cell(h0, "KQA#0/t#42", stockpile::NEED.key), &Cell::Value(Value::known(Fixed::new(20_000, 5).unwrap())), "stock.max(0) (100k) - balance (80k) = 20k");
    assert_eq!(cell(h0, "KQA#0/t#43", stockpile::PRODUCED.key), &Cell::Value(Value::known(Fixed::new(20_000, 5).unwrap())), "a naval line completes its speed over its cost a day, as the lines table counts it");
    assert!(matches!(cell(h0, "KQB#1/t#42", stockpile::NEED.key), Cell::Value(Value::NotApplicable(why)) if why.as_str().contains("AI-controlled")), "the game computes no need for an AI country: not applicable, never missing");
    assert!(matches!(cell(h0, "KQB#1/t#42", stockpile::BALANCE.key), Cell::Value(Value::NotApplicable(_))));

    let h1 = &states[&(BASE_HOUR + 1)];
    let h2 = &states[&(BASE_HOUR + 2)];
    for (token, missing) in [(45, "supply trucks"), (46, "zq_unidentified_arch"), (47, "convoys"), (48, "trains")] {
        let key = format!("KQA#0/t#{token}");
        assert!(matches!(cell(h1, &key, stockpile::NEED.key), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains(missing)), "{key}: stock alone cannot establish need");
        assert_eq!(cell(h1, &key, stockpile::BALANCE.key), &Cell::Value(Value::known(Fixed::new(80_000, 5).unwrap())));
        assert_eq!(cell(h2, &key, stockpile::NEED.key), &Cell::Value(Value::known(Fixed::new(170_000, 5).unwrap())));
    }
    assert_eq!(
        cell(h2, "KQA#0/t#47", stockpile::STORED.key),
        &Cell::Value(Value::known(Fixed::new(91_400_000, 5).unwrap())),
        "the game keeps a country's convoys in their own pool, not the equipment stockpile, so the convoy type holds the pool's 914 beside no stockpile rows, never 0"
    );
    assert!(
        matches!(cell(h1, "KQA#0/t#47", stockpile::STORED.key), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains("convoy")),
        "an hour the pool's total was not read leaves the convoys not recorded, never 0"
    );
    assert_eq!(cell(h2, "KQA#0/t#45", stockpile::STORED.key), &Cell::Value(Value::Zero), "only a convoy type takes the convoy pool");
    assert_eq!(read.at(BASE_HOUR + 2, part_key(0, 47)), Held::Value(91_400_000), "the stock chart draws the convoys the table holds");
    let mut untabled = output_campaign();
    untabled.facts.definitions = Arc::new(Definitions::with_source(Arc::new(LossDefs { tables: false, ..DEFS })));
    let unclassified = dataset_fixtures::states(&untabled, reg, &instance);
    let unknown = |state: &State, key: &str| matches!(cell(state, key, stockpile::STORED.key), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains("which equipment types are convoys") && why.as_str().contains("no executable tables"));
    assert!(
        ["KQA#0/t#41", "KQA#0/t#45", "KQA#0/t#47"].iter().all(|key| unknown(&unclassified[&(BASE_HOUR + 2)], key) && unknown(&unclassified[&(BASE_HOUR + 1)], key)),
        "while the recording cannot tell which types are convoys, a country whose pool holds convoys or was not read has no Stored it can prove, naming why, never 0"
    );
    assert_eq!(cell(&unclassified[&BASE_HOUR], "KQA#0/t#41", stockpile::STORED.key), cell(h0, "KQA#0/t#41", stockpile::STORED.key), "an empty pool leaves the stockpile exact");
    let mut unfreighted = output_campaign();
    unfreighted.facts.definitions = Arc::new(Definitions::with_source(Arc::new(LossDefs { freighter: false, ..DEFS })));
    let freighterless = dataset_fixtures::states(&unfreighted, reg, &instance);
    for hour in [BASE_HOUR + 1, BASE_HOUR + 2] {
        assert!(
            matches!(cell(&freighterless[&hour], "KQA#0/t#47", stockpile::STORED.key), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains("which equipment types are convoys") && why.as_str().contains("zq_freighter_arch")),
            "hour {hour}: the cannons' definition alone cannot place the pooled convoys, so with the freighter's own definition missing its Stored is not recorded, naming why, never 0"
        );
    }
    assert_eq!(cell(&freighterless[&(BASE_HOUR + 2)], "KQA#0/t#45", stockpile::STORED.key), &Cell::Value(Value::Zero), "a type the recording reads as no convoy keeps its exact stock");
    assert_eq!(cell(&freighterless[&(BASE_HOUR + 2)], "KQA#0/t#42", stockpile::STORED.key), cell(h2, "KQA#0/t#42", stockpile::STORED.key));
    assert_eq!(cell(&freighterless[&BASE_HOUR], "KQA#0/t#41", stockpile::STORED.key), cell(h0, "KQA#0/t#41", stockpile::STORED.key), "an empty pool leaves the stockpile exact");
    assert!(matches!(dataset_fixtures::series(&unfreighted, reg, &instance).at(BASE_HOUR + 2, part_key(0, 47)), Held::Missing(_)), "the stock chart withholds the convoys the table withholds");
    let unclassified_series = dataset_fixtures::series(&untabled, reg, &instance);
    assert!(matches!(unclassified_series.at(BASE_HOUR + 1, part_key(0, 41)), Held::Missing(_)), "the stock chart withholds what the table withholds");
    assert_eq!(unclassified_series.at(BASE_HOUR + 1, part_key(1, 42)), Held::Value(0), "as it keeps the recorded zero of a country whose pool is empty at the same hour");
    assert_eq!(read.at(BASE_HOUR + 1, part_key(1, 42)), Held::Value(0), "the recorded zero stays on the stock chart");
    assert_eq!(read.at(BASE_HOUR + 2, part_key(1, 42)), Held::Absent);

    let h4 = &states[&(BASE_HOUR + 4)];
    assert!(matches!(cell(h4, "KQB#1/t#42", stockpile::STORED.key), Cell::Value(Value::NotRecorded(why)) if why.as_str().contains("no recorded type")), "untyped variant blocks resolved types");

    assert_eq!(read.at(BASE_HOUR, part_key(0, 41)), Held::Value(75_000_000));
    assert_eq!(read.at(BASE_HOUR, part_key(0, 42)), Held::Value(10_000_000));
    let share = |token: u32| part_key(0, token | stockpile::SHARE);
    assert_eq!(read.at(BASE_HOUR, share(41)), Held::Value(-3_243), "a shortage of 120k against a need of 370k is -32.43% of the need, in hundredths of a percent");
    assert_eq!(read.at(BASE_HOUR, share(42)), Held::Value(40_000), "a surplus of 80k against a need of 20k is 400%");
    assert!(matches!(read.at(BASE_HOUR, part_key(1, 42 | stockpile::SHARE)), Held::Missing(why) if why.contains("AI-controlled")), "the game computes no surplus or shortage for an AI country, so its share is missing with the game's reason");
    assert!(matches!(read.at(BASE_HOUR + 1, share(45)), Held::Missing(why) if why.contains("supply trucks")), "a share without its need is missing with the need's reason");
    assert_eq!(read.at(BASE_HOUR + 2, share(45)), Held::Value(4_706), "80k over a need of 170k is 47.06%, rounded half away from zero");
    assert!(matches!(read.dark(BASE_HOUR + 5), Some(Dark::Blind(_))), "missing StockByVariant blinds the stockpile series");

    let bars = &stockpile_view::BARS;
    let time = &stockpile_view::TIME;
    assert_eq!((bars.kind, bars.view, bars.title, bars.group, bars.label), ("equipment-stockpile", "bars", "Equipment Stockpile", "Economy", "Table"));
    assert_eq!((time.kind, time.view, time.title, time.group, time.label), ("equipment-stockpile", "time", "Equipment Stockpile", "Economy", "Over Time"));
    assert_eq!(bars.hosted(), Ok(()));
    assert_eq!(time.hosted(), Ok(()));

    let Program::Stamped(views::Stamped::Table(f)) = bars.program else { panic!("expected table") };
    let opts = bars.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KQA"))))]).unwrap();
    let named = [Side::Read(countries_table())];
    let table_model: Valid<TableModel> = f(&opts, h0, &Population::default(), &Beside::new(bars.beside(), &named), BASE_HOUR).unwrap();
    let rows = widget_models::table::default_sorted_keys(&table_model);
    assert_eq!(&rows[..2], [RowKey::new("KQA#0/t#41"), RowKey::new("KQA#0/t#42")], "shortfalls lead: the carbines' -120K balance before the cannons' surplus");
    let keys: Vec<&str> = table_model.columns().iter().map(|c| &*c.key).filter(|key| !key.is_empty()).collect();
    assert_eq!(keys, ["item", "stored", "produced", "need", "balance"], "the stock on hand and three game figures in their own labelled columns, Stored as the Over Time chart draws it");
    let at = |model: &TableModel, key: &str| model.columns().iter().position(|c| &*c.key == key).unwrap();
    let labels: Vec<&str> = ["produced", "need", "balance"].iter().map(|key| &*table_model.columns()[at(&table_model, key)].label).collect();
    assert_eq!(labels, ["Output Per Day At Line Speed", "Need", "Balance"], "the game's own words for its logistics figures: its need and balance are amounts of equipment, not rates, so only the output is a day's");
    let kinds: Vec<widget_models::table::Kind> = ["produced", "need", "balance"].iter().map(|key| table_model.look(at(&table_model, key)).kind).collect();
    assert_eq!(kinds, [widget_models::table::Kind::Figure, widget_models::table::Kind::Figure, widget_models::table::Kind::TwoWay], "the balance is the game's own signed figure, drawn either side of zero");
    let (produced, balance) = (table_model.look(at(&table_model, "produced")), table_model.look(at(&table_model, "balance")));
    assert!(produced.hideable && !balance.hideable && produced.priority > balance.priority, "a narrow table gives up production and need first and keeps the names and the balance");
    assert!(!table_model.look(at(&table_model, "stored")).hideable, "and the stock on hand");
    let figure = |row: &str, key: &str| {
        let row = table_model.rows().position(&RowKey::new(row)).unwrap();
        match table_model.rows().cell(row, at(&table_model, key)) {
            widget_models::table::TableCell::Figure(figure) => figure.value.clone(),
            other => panic!("{key} is a figure cell, not {other:?}"),
        }
    };
    assert_eq!(
        (figure("KQA#0/t#41", "produced"), figure("KQA#0/t#41", "need"), figure("KQA#0/t#41", "balance")),
        (Value::known(Fixed::new(250_000, 5).unwrap()), Value::known(Fixed::new(370_000, 5).unwrap()), Value::known(Fixed::new(-120_000, 5).unwrap()))
    );
    assert_eq!(figure("KQA#0/t#42", "balance"), Value::known(Fixed::new(80_000, 5).unwrap()), "a recorded balance shows whatever the need");
    assert_eq!(figure("KQA#0/t#41", "stored"), Value::known(Fixed::new(75_000_000, 5).unwrap()));
    assert!(bars.options.iter().all(|option| option.name != "layout"), "one honest layout, so no layout choice");
    let design = table_model.rows().position(&RowKey::new(format!("KQA#0/t#41/v#{}", variant_handle(11)))).unwrap();
    let carbines = table_model.rows().position(&RowKey::new("KQA#0/t#41")).unwrap();
    assert!(table_model.rows().info(carbines).branch, "a type with designs opens to them");
    assert_eq!(table_model.rows().info(design).parent.as_ref().map(RowKey::as_str), Some("KQA#0/t#41"));
    let tips: Vec<&str> = table_model.rows().info(design).tips.iter().map(|tip| &*tip.label).collect();
    assert_eq!(tips, ["Design Origin"], "a design's stock is in its own Stored column");
    assert_eq!(figure(&format!("KQA#0/t#41/v#{}", variant_handle(11)), "stored"), Value::known(Fixed::new(50_000_000, 5).unwrap()));
    assert_eq!(table_model.rows().info(design).tips[0].figure, widget_models::table::TipFigure::Text(TextValue::Known(Text::new("Keqqa Federation").unwrap())), "named as the countries list names it");

    let types = dataset_fixtures::states(&campaign, Registration::Chain(&type_names::DATASET), &type_names::TYPE_NAMES.instance(type_names::TYPE_NAMES.defaults()));
    let typed: Vec<&str> = types[&BASE_HOUR].table.rows().iter().map(|row| row.key.as_str()).collect();
    assert_eq!(typed, ["t#41", "t#42", "t#43", "t#44"], "every type a recorded design belongs to is named, held in stock or not, and a design with no type names none");
    assert!(h0.table.position(&RowKey::new("KQA#0/t#44")).is_none() && h0.table.position(&RowKey::new("KQB#1/t#44")).is_none(), "no country stocks gliders at the hour");

    let mut src = series_source(0, 3, |h, out| {
        out.set(part_key(0, 41), Reading::Value(75_000_000 + i64::from(h) * 1_000_000));
        out.set(part_key(0, 42), Reading::Value(10_000_000));
        out.set(part_key(0, 44), Reading::Value(3_000_000));
    });
    let sl = slice(&mut src, 0, 3);
    let holders = Arc::new(holders_table(&[("KQA", 0, 0, None)]));
    let sides = [Side::Read(holders), Side::Read(Arc::new(h0.clone())), Side::Read(Arc::new(types[&BASE_HOUR].clone()))];
    let beside = Beside::new(time.beside(), &sides);
    let time_opts = time.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KQA"))))]).unwrap();
    assert_eq!(time.options.iter().map(|o| o.name).collect::<Vec<_>>(), ["country", "measure", "endLabels", "legend", widget_data::legend_toggle::OPTION], "the Measure switch chooses stock or share, and the legend the types shown");
    let Program::TimeChart(stepping) = time.program else { panic!("expected time chart") };
    let chart = (stepping.project)(&time_opts, &sl, &beside, 3).unwrap();
    let name_col = widget_models::time_chart::LOOK_COLS.name;
    let line_names: Vec<&str> = (0..chart.looks.len())
        .filter_map(|row| match chart.looks.cell(row, name_col) {
            Cell::Text(tv) => tv.text().map(|t| t.as_str()),
            _ => None,
        })
        .collect();
    assert!(line_names.contains(&"Zeqq Carbines"), "part 41 is named from production.stockpile beside: {line_names:?}");
    assert!(line_names.contains(&"Zeqq Cannons"), "part 42 is named from production.stockpile beside: {line_names:?}");
    assert!(line_names.contains(&"Zeqq Gliders"), "a type no country holds a stockpile row for at the hour is named from the type names: {line_names:?}");
    let art_of = |name: &str| (0..chart.looks.len()).find(|&row| chart.looks.cell(row, name_col).text().and_then(TextValue::text).is_some_and(|t| t.as_str() == name)).map(|row| chart.looks.cell(row, widget_models::time_chart::LOOK_COLS.art).clone());
    let carbines_art = h0.table.cell(h0.table.position(&RowKey::new("KQA#0/t#41")).unwrap(), h0.table.column(dataset::ART.key).unwrap()).clone();
    assert_eq!(art_of("Zeqq Carbines"), Some(carbines_art), "a type the stockpile holds keeps the stockpile's own picture");
    assert_eq!(line_names.len(), 3, "the stock measure draws only the stored parts, never their shares: {line_names:?}");

    let mut src = series_source(0, 3, |_, out| {
        out.set(part_key(0, 41), Reading::Value(75_000_000));
        out.set(part_key(0, 41 | stockpile::SHARE), Reading::Value(-3_243));
        out.set(part_key(0, 42 | stockpile::SHARE), Reading::Missing(Arc::from("The game doesn't compute surplus or shortage for AI-controlled countries.")));
    });
    let sl = slice(&mut src, 0, 3);
    let share_opts = time.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KQA")))), ("measure".to_owned(), OptionValue::Choice(Arc::from("share")))]).unwrap();
    let chart = (stepping.project)(&share_opts, &sl, &beside, 3).unwrap();
    assert_eq!(&*chart.spec().measure, "Surplus Or Shortage, Share Of Need", "the Measure switch swaps the drawn figure");
    let shares: Vec<(String, Option<Value>)> = chart
        .keys()
        .map(|key| (chart.name(key).and_then(TextValue::text).map(|t| t.as_str().to_owned()).unwrap_or_default(), chart.answer(key, 3).and_then(|answer| match answer {
            widget_models::time_chart::Answer::At { value, .. } => Some(value),
            _ => None,
        })))
        .collect();
    assert_eq!(shares.len(), 2, "the share measure draws each type's share and no stored figure: {shares:?}");
    assert!(shares.contains(&("Zeqq Carbines".to_owned(), Some(Value::known(Fixed::new(-3_243, 2).unwrap())))), "a share keeps its type's name and reads in percent: {shares:?}");
    let cannons = chart.keys().find(|key| chart.name(key).and_then(TextValue::text).is_some_and(|t| t.as_str() == "Zeqq Cannons")).expect("the cannons' share has its line");
    let said = chart.answer(cannons, 3);
    assert!(matches!(&said, Some(widget_models::time_chart::Answer::Listed { value, .. }) if value.reason().is_some_and(|why| why.as_str().contains("AI-controlled"))), "a share the game does not compute says why, never zero: {said:?}");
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
    let states = dataset_fixtures::states(&campaign, reg, &instance);
    let no_design = BASE_HOUR + 5;
    assert_eq!(art_of(&states[&no_design], "KQA#0/t#42"), Cell::Art(equipment(EquipmentIcon::Sprite("GFX_zq_cannon_type"), "Zeqq Cannons")), "with no stock or line this hour, the cannon row is the logistics balance alone and draws the type's own icon");
    assert!(matches!(art_of(&states[&BASE_HOUR], "KQA#0/t#42"), Cell::Art(art) if art.handle.contains("GFX_zq_boomer")), "a row with a design keeps its design's picture");

    let mut bare = output_campaign();
    bare.facts.definitions = Arc::new(Definitions::with_source(Arc::new(LossDefs { type_icons: false, ..DEFS })));
    let states = dataset_fixtures::states(&bare, reg, &instance);
    assert_eq!(art_of(&states[&no_design], "KQA#0/t#42"), Cell::Art(equipment(EquipmentIcon::Unresolved(dataset::art::EQUIPMENT_TYPE_ABSENT_REASON), "Zeqq Cannons")), "an installation without the type's icon gives the named placeholder, never an empty cell");
}

#[test]
fn equipment_losses_accumulates_ships_splits_three_levels_and_supports_combat_log_mode() {
    let campaign = output_campaign();
    let dest_inst = losses::LOSSES.instance(losses::LOSSES.params([("source", "destruction")]).unwrap());
    let dest_states = dataset_fixtures::states(&campaign, Registration::Chain(&losses::DATASET), &dest_inst);
    let value = |state: &State, key: &str| -> Value {
        let t = &state.table;
        let full = if key.is_empty() { "KQA#0".to_owned() } else { format!("KQA#0/{key}") };
        let at = t.position(&RowKey::new(full)).unwrap_or_else(|| panic!("missing losses row {key}; have {:?}", t.rows().iter().map(|r| r.key.as_str()).collect::<Vec<_>>()));
        t.cell(at, t.column("value").unwrap()).value().unwrap().clone()
    };
    let name = |state: &State, owner: &str, key: &str| -> TextValue {
        let t = &state.table;
        let at = t.position(&RowKey::new(format!("{owner}/{key}"))).unwrap_or_else(|| panic!("missing losses row {key}"));
        t.cell(at, t.column("name").unwrap()).text().unwrap().clone()
    };
    let h2 = &dest_states[&(BASE_HOUR + 2)];
    assert_eq!(name(h2, "KQA#0", "destruction-land_combat"), TextValue::Known(Text::new("Zeqq In Combat").unwrap()), "land combat is named as the game's combat log names it");
    for key in ["sunk-convoys", "lend-lease-sunk"] {
        let named = name(h2, "KQA#0", key);
        assert!(matches!(&named, TextValue::Known(text) if !text.as_str().contains('$') && !text.as_str().contains(':')), "{key} is named without an unfilled game template: {named:?}");
    }
    assert_eq!(name(h2, "KQB#1", "destruction-attrition"), TextValue::Known(Text::new("Zeqq By Attrition").unwrap()), "attrition is named as the game's combat log names it");
    assert_eq!(value(h2, "sunk-ships/t43/v14"), Value::known(Fixed::new(200_000, 5).unwrap()), "larger ship listing replaces smaller, never adds");
    assert!(matches!(value(&dest_states[&(BASE_HOUR + 3)], ""), Value::Partial { bound: Bound::Partial, .. }), "incomplete_from at hour +3 marks air losses and whole partial");
    let h11 = &dest_states[&(BASE_HOUR + 11)];
    let unread = format!("3 hours between {} and {} were not recorded, so anything in them is not counted", widget_data::date::format_day(BASE_HOUR + 7), widget_data::date::format_day(BASE_HOUR + 9));
    assert_eq!(value(h11, "sunk-ships"), Value::partial(Fixed::new(300_000, 5).unwrap(), Reason::new(unread.as_str()).unwrap(), Bound::AtLeast), "ship losses go on across the gap into stretch 2, at least, as ships sunk in hours no session read are not counted");
    assert!(dest_states[&(BASE_HOUR + 5)].missing.as_deref().is_some_and(|m| m.ends_with("at this hour")));

    let cl_inst = losses::LOSSES.instance(losses::LOSSES.params([("source", "combat-log")]).unwrap());
    let cl_states = dataset_fixtures::states(&campaign, Registration::Chain(&losses::DATASET), &cl_inst);
    let c2 = &cl_states[&(BASE_HOUR + 2)];
    assert_eq!(value(c2, "combat-log-0"), Value::known(Fixed::new(9_000_000, 5).unwrap()), "combat-log mode uses CombatLog(0) instead of Destruction(LandCombat)");
    assert_eq!(value(c2, "destruction-air_mission_aa"), Value::known(Fixed::new(3_000_000, 5).unwrap()), "air destruction remains shown in combat-log mode");
    assert!(c2.table.position(&RowKey::new("KQA#0/destruction-land_combat")).is_none(), "land destruction is excluded in combat-log mode");
}

#[test]
fn equipment_losses_price_each_lost_unit_at_its_designs_average_new_production_cost_or_else_its_recorded_build_cost() {
    let campaign = output_campaign();
    let inst = losses::LOSSES.instance(losses::LOSSES.params([("source", "destruction")]).unwrap());
    let states = dataset_fixtures::states(&campaign, Registration::Chain(&losses::DATASET), &inst);
    let ic = |state: &State, key: &str| -> Value {
        let t = &state.table;
        let at = t.position(&RowKey::new(key)).unwrap_or_else(|| panic!("missing losses row {key}; have {:?}", t.rows().iter().map(|r| r.key.as_str()).collect::<Vec<_>>()));
        t.cell(at, t.column(losses::IC.key).expect("production.losses carries the IC of what was lost")).value().unwrap().clone()
    };
    let h2 = &states[&(BASE_HOUR + 2)];
    let ic_of = |raw: i128| Value::known(Fixed::new(raw, 5).unwrap());
    assert_eq!(ic(h2, "KQA#0/sunk-ships/t43/v14"), ic_of(600_000), "2 ships lost at the 120 IC every country spent on New Production of 40 of the design, refits left out, are 6 IC");
    assert_eq!(ic(h2, "KQA#0/destruction-land_combat/t41/v11"), ic_of(12_000_000), "120 rifles lost at 1 IC each");
    assert_eq!(ic(h2, "KQA#0/sunk-convoys"), ic_of(250_000), "sunk convoys are priced at what New Production of every convoy design cost");
    let text = |state: &State, key: &str, column: &str| {
        let t = &state.table;
        t.cell(t.position(&RowKey::new(key)).unwrap(), t.column(column).unwrap()).text().cloned()
    };
    assert_eq!((text(h2, "KQA#0/sunk-convoys", "factory"), text(h2, "KQA#0/sunk-convoys", "category-key")), (Some(TextValue::Known(Text::new("Dockyards").unwrap())), Some(TextValue::Known(Text::new("interface_category_other_ships").unwrap()))), "sunk convoys take their convoy designs' production category");
    let facts = Facts { names: Arc::new(names()), definitions: Arc::new(Definitions::with_source(Arc::new(DEFS))), ..Facts::default() };
    let convoys_of = |types: &[&str]| {
        let types = types.iter().map(|t| dataset::keyed::NameKey::Spelling(Arc::from(*t))).collect();
        let key = dataset::keyed::NameKey::List(vec![dataset::keyed::NameKey::Code(16), dataset::keyed::NameKey::Code(2), dataset::keyed::NameKey::Code(0), dataset::keyed::NameKey::List(types)]);
        let Some(dataset::keyed::Named::Cells(cells)) = losses::named(&facts, "", Some(&key), 0) else { panic!("the sunk convoys cause is named") };
        cells[6].text().cloned()
    };
    assert_eq!(convoys_of(&["zq_skiff_arch"]), Some(TextValue::Known(Text::new("interface_category_other_ships").unwrap())), "a stored form names the same category");
    assert_eq!(convoys_of(&["zq_skiff_arch", "zq_glider_arch"]), Some(TextValue::NotRecorded(Reason::new(losses::CONVOYS_MIXED).unwrap())), "convoy designs in two categories say so rather than pick one");
    assert!(
        matches!(ic(h2, "KQA#0/destruction-air_mission_aa/t44/v15"), Value::Partial { value, bound: Bound::Partial, .. } if value == Fixed::new(15_000_000, 5).unwrap()),
        "a design some of whose production has no recorded IC is priced at what was recorded, and says so"
    );
    assert_eq!(ic(h2, "KQA#0/sunk-ships/t43/v14"), ic_of(600_000), "a design built in the recording keeps its average production cost, not its recorded build cost");
    assert_eq!(ic(h2, "KQA#0/lend-lease-sunk/t42/v13"), ic_of(500_000), "2 of a design never produced in the recording are priced at its recorded build cost of 2.5 IC");
    assert_eq!(ic(&states[&(BASE_HOUR + 4)], "KQA#0/lend-lease-sunk/t42/v13"), ic_of(500_000), "at the cost first recorded, though the design's build cost changed since");
    assert_eq!(ic(&states[&BASE_HOUR], "KQA#0/lend-lease-sunk/t42/v13"), Value::NotRecorded(Reason::new(losses::NO_COST).unwrap()), "before the recording holds any cost of the design, it is not recorded");
    assert_eq!(ic(h2, "KQA#0/destruction-land_combat/~type/v16"), Value::NotRecorded(Reason::new(losses::NO_COST).unwrap()), "a design with neither production nor a build cost recorded is not recorded, never guessed");
    assert!(matches!(ic(h2, "KQA#0"), Value::Partial { bound: Bound::AtLeast, .. }), "losses with no production cost leave the whole at least its priced IC");
    assert!(matches!(ic(&states[&(BASE_HOUR + 13)], "KQA#1/destruction-land_combat/t41/v11"), Value::Partial { bound: Bound::Partial, .. }), "from the hour production spending went unread, the average is marked partial");

    for (view, form, label) in [(&losses_view::PARTS, Form::Parts, "Parts"), (&losses_view::RING, Form::Ring, "Ring"), (&losses_view::MOSAIC, Form::Mosaic, "Mosaic")] {
        assert_eq!((view.kind, view.title, view.group, view.label), ("equipment-losses", "Equipment Losses", "Army", label));
        assert_eq!(view.hosted(), Ok(()));
        let _ = form;
    }
    let view = &losses_view::PARTS;
    assert!(view.beside().is_empty(), "the widget prices from production.losses alone, as the CLI and exports read it");
    let project = |given: Vec<(String, OptionValue)>, state: &State| -> Result<Valid<BreakdownModel>, views::Blocked> {
        let opts = view.options(given).unwrap();
        let Program::Stamped(views::Stamped::Breakdown(f)) = view.program else { panic!("expected breakdown") };
        f(&opts, state, &Population::default(), &Beside::new(view.beside(), &[]), BASE_HOUR + 2)
    };
    let kqa = || ("country".to_owned(), OptionValue::Country(Some(Arc::from("KQA"))));
    assert!(project(vec![], h2).unwrap_err() == views::common::choose_country());
    let m = project(vec![kqa()], h2).unwrap();
    assert_eq!((m.spec.0.unit.as_deref(), m.spec.0.label.as_ref(), m.spec.0.count_label.as_deref()), (Some("IC"), "Lost", Some("Units")));
    let yards = m.rows.position(&RowKey::new("Dockyards")).expect("the dockyards' group keeps its key");
    assert!(matches!(m.rows.cell(yards, m.rows.column("name").unwrap()), Cell::Text(TextValue::Known(t)) if t.as_str() == "Dockyard IC Lost"), "a factory group names the IC it lost, which the foot shows when it is the only one: {:?}", m.rows.cell(yards, m.rows.column("name").unwrap()));
    assert!(matches!(m.rows.cell(yards, m.rows.column("title").unwrap()), Cell::Text(TextValue::Known(t)) if t.as_str() == "Dockyard IC Lost"), "and is titled by that name alone, with no Losses after it: {:?}", m.rows.cell(yards, m.rows.column("title").unwrap()));
    let key = child_key(&child_key(&child_key("Dockyards", "interface_category_capital_ships"), "t43"), "v14");
    let at = m.rows.position(&RowKey::new(key.as_str())).unwrap_or_else(|| panic!("{key} missing; have {:?}", m.rows.rows().iter().map(|r| r.key.as_str()).collect::<Vec<_>>()));
    let cell = |col: &str| m.rows.cell(at, m.rows.column(col).unwrap()).value().unwrap().clone();
    assert_eq!(cell("value"), ic_of(600_000), "the widget shows the IC production.losses priced");
    assert_eq!(cell("count").measured().map(|f| f.approx_f64()), Some(2.0), "the units stay beside the IC");
    assert!(matches!(&m.spec.0.whole, Value::Partial { bound: Bound::AtLeast, reason, .. } if reason.as_str().ends_with(losses_view::unpriced("x").trim_start_matches('x'))), "designs with no recorded cost leave the whole a lower bound: {:?}", m.spec.0.whole);
    let unpriced = m.rows.rows().iter().position(|r| r.key.as_str().ends_with("v16")).map(|i| m.rows.cell(i, m.rows.column("value").unwrap()).value().unwrap().clone());
    assert_eq!(unpriced, Some(Value::NotRecorded(Reason::new(losses::NO_COST).unwrap())), "a design with no recorded cost is not recorded, never guessed");
    let by_cause = project(vec![kqa(), ("splitBy".to_owned(), OptionValue::Choice(Arc::from("cause")))], h2).unwrap();
    assert!(by_cause.rows.position(&RowKey::new(child_key(&child_key("sunk-ships", "t43"), "v14").as_str())).is_some(), "Split By Cause regroups the same IC by cause");
    assert_eq!(by_cause.spec.0.whole, m.spec.0.whole, "one whole either way");
    let convoys = child_key(&child_key(&child_key("Dockyards", "interface_category_other_ships"), "convoy"), "convoy");
    assert!(m.rows.position(&RowKey::new(convoys.as_str())).is_some(), "sunk convoys sit under their category, never Category Not Recorded");
    let naval = project(vec![kqa(), ("scope".to_owned(), OptionValue::Choice(Arc::from("naval")))], h2).unwrap();
    assert!(naval.rows.rows().iter().all(|r| r.key.as_str().starts_with("Dockyards")), "one branch holds only its own factories' losses");
    use native_production::losses_view::{self, LAND_SOURCE, SCOPE, SPLIT_BY};
    let kind = losses_view::PARTS.kind;
    assert_eq!(losses_view::greyed(kind, SPLIT_BY.name, Some("branch"), &|o| (o == SCOPE.name).then(|| "naval".to_owned())), Some(losses_view::ONE_BRANCH_SHOWN));
    let land_losses = |scope: &str| losses_view::greyed(kind, LAND_SOURCE.name, None, &|o| (o == SCOPE.name).then(|| scope.to_owned()));
    assert_eq!((land_losses("air"), land_losses("naval"), land_losses("land"), land_losses("all")), (Some(losses_view::LAND_ONLY), Some(losses_view::LAND_ONLY), None, None), "Land Losses is held while Air or Naval losses are shown, and live for Land and every branch");

    let mut unpriced = h2.clone();
    let without: Vec<Column> = unpriced.table.columns().iter().filter(|c| &*c.key != losses::IC.key).cloned().collect();
    let mut table = Table::new(without.clone());
    for (i, row) in h2.table.rows().iter().enumerate() {
        let cells: Vec<Cell> = without.iter().map(|c| h2.table.cell(i, h2.table.column(&c.key).unwrap()).clone()).collect();
        table.push(row.key.clone(), cells).unwrap();
    }
    unpriced.table = table;
    let older = project(vec![kqa()], &unpriced).unwrap();
    let at = older.rows.position(&RowKey::new(key.as_str())).unwrap();
    assert_eq!(older.rows.cell(at, older.rows.column("value").unwrap()).value(), Some(&Value::NotRecorded(Reason::new(losses_view::FORMED_WITHOUT_IC).unwrap())), "losses formed before they carried IC say so, never that the design was never built");
}

#[test]
fn equipment_losses_banked_by_a_country_object_the_game_recreated_at_a_load_stay_on_that_country() {
    const REMADE: u32 = 453;
    let recording = dataset::testing::recording_runs(&[(0, 3), (3, 3)], |s, run, _| {
        let id = if run == 0 { KQA } else { REMADE };
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KQA".to_vec() }]);
        snapshot(s, TableId::TagHolders, &[holder("KQA", 0, 0, id)]);
        snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: KQA, canonical_slot: 0 }, CountryLinkRow { id: REMADE, canonical_slot: 0 }]);
        snapshot(s, TableId::CountryAppearance, &[CountryAppearanceRow { country: id, ..Default::default() }]);
        snapshot(s, TableId::LexicalTokens, &[LexicalTokenRow { token: 41, literal: b"zq_carbine_arch".to_vec() }]);
        snapshot(s, TableId::VariantDefinitions, &[VariantDefinitionRow { id: variant_handle(11), equipment_token: 41, archetype_token: 41, creator_link: KQA, classifier_flags: EquipmentDomain::Land.flags(), display_name: b"Keqqa Mk1".to_vec(), ..Default::default() }]);
        let lost = EquipmentLossTotalRow { slot: 0, country: id, source: EquipmentLossTotalRow::DESTRUCTION + EquipmentDestructionCause::LandCombat as u8, variant: Some(11), total: Recorded::Value(if run == 0 { 1_000_000 } else { 200_000 }), incomplete_from: None, freed: Recorded::Value(0) };
        snapshot(s, TableId::EquipmentLossTotals, &[lost]);
        let run_coverage = EquipmentLossCoverageRow { slot: EquipmentLossCoverageRow::RUN, country: EquipmentLossCoverageRow::RUN, counted_from: Recorded::Value(Some(if run == 0 { 0 } else { 3 })), withheld_from: Recorded::Value(None), drain_state: Recorded::Value(EquipmentLossCoverageRow::DRAIN_STATE_COMPLETE), unread: Recorded::Value(0), ..Default::default() };
        snapshot(s, TableId::EquipmentLossCoverage, &[run_coverage, EquipmentLossCoverageRow { slot: 0, country: id, land: Recorded::Value(EquipmentLossCoverageRow::LOGGED), ..Default::default() }]);
        snapshot(s, TableId::ShipLosses, &Vec::<ShipLossRow>::new());
    });
    let campaign = Campaign { recording, stretches: vec![(0, 0, 2), (1, 3, 5)], span: Span::new(0, 5).unwrap(), witnessed: BTreeMap::new(), ..output_campaign() };
    let inst = losses::LOSSES.instance(losses::LOSSES.params([("source", "destruction")]).unwrap());
    let last = &dataset_fixtures::states(&campaign, Registration::Chain(&losses::DATASET), &inst)[&5];
    assert_eq!((last.population.unplaced, last.population.refused.as_ref().map(Reason::as_str)), (0, None), "the earlier object's link names the country's slot, so its losses are placed");
    assert!(last.table.position(&RowKey::new("KQA#0")).is_some(), "the country's row holds the losses whichever object the game gave it");
}

#[test]
fn production_losses_destruction_stored_bytes_and_version_pin() {
    let campaign = output_campaign();
    let reg = Registration::Chain(&losses::DATASET);
    let inst = losses::LOSSES.instance(losses::LOSSES.params([("source", "destruction")]).unwrap());
    dataset_fixtures::shapes::property(&campaign, reg, &inst, 16).unwrap();
}

#[test]
fn production_losses_combat_log_stored_bytes_and_version_pin() {
    let campaign = output_campaign();
    let reg = Registration::Chain(&losses::DATASET);
    let inst = losses::LOSSES.instance(losses::LOSSES.params([("source", "combat-log")]).unwrap());
    dataset_fixtures::shapes::property(&campaign, reg, &inst, 16).unwrap();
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
    pending_join: Option<dataset::fold::Seam>,
}

impl Fold for HandedOver {
    fn hour(&mut self, at: &Hour<'_>) {
        if self.at.is_none_or(|hour| hour == at.hour) {
            let mut records = Vec::new();
            assert!(self.inner.export(&mut |key, bytes| records.push((key, bytes.to_vec()))), "production.losses hands over its state");
            self.inner = (losses::DATASET.open)(&self.instance, &self.facts);
            self.inner.import(&records).unwrap_or_else(|why| panic!("hour {}: {why}", at.hour));
        }
        if let Some(seam) = self.pending_join.take() {
            self.inner.joined(seam);
        }
        self.hour = at.hour;
        self.inner.hour(at);
    }

    fn gap(&mut self, why: &str) {
        self.pending_join = None;
        self.inner.gap(why);
    }

    fn gap_at(&mut self, hour: i32, why: &str) {
        self.pending_join = None;
        self.inner.gap_at(hour, why);
    }

    fn joined(&mut self, seam: dataset::fold::Seam) {
        self.pending_join = Some(seam);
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
        open: |instance, facts| Box::new(HandedOver { instance: instance.clone(), facts: facts.clone(), inner: (losses::DATASET.open)(instance, facts), at: HAND_OVER.with(std::cell::Cell::get), ledger: BTreeMap::new(), hour: 0, pending_join: None }),
    }));
    Registration::Chain(dataset)
}

struct War {
    countries: u32,
    designs: u32,
}

impl War {
    const ARCHETYPES: [&'static [u8]; 4] = [b"zq_carbine_arch", b"zq_cannon_arch", b"zq_skiff_arch", b"zq_glider_arch"];

    fn country(c: u32) -> u32 {
        1_000 + c
    }

    fn design(d: u32) -> u32 {
        100 + d
    }

    fn hour(&self, s: &mut replay_journal::synthetic::Synthetic, h: u32) {
        let tag = |c: u32| vec![b'Q', b'A' + u8::try_from(c / 26 % 26).unwrap(), b'A' + u8::try_from(c % 26).unwrap()];
        let countries = 0..self.countries;
        let designs = 0..self.designs;
        snapshot(s, TableId::TagNames, &countries.clone().map(|c| TagNameRow { number: c, tag: tag(c) }).collect::<Vec<_>>());
        snapshot(s, TableId::TagHolders, &countries.clone().map(|c| TagHolderRow { number: c, epoch: 0, slot: c, id: Self::country(c), tag: tag(c) }).collect::<Vec<_>>());
        snapshot(s, TableId::CountryLinks, &countries.clone().map(|c| CountryLinkRow { id: Self::country(c), canonical_slot: c }).collect::<Vec<_>>());
        snapshot(s, TableId::CountryAppearance, &countries.clone().map(|c| CountryAppearanceRow { country: Self::country(c), ..Default::default() }).collect::<Vec<_>>());
        snapshot(s, TableId::LexicalTokens, &(0..4_u32).map(|a| LexicalTokenRow { token: 41 + a, literal: Self::ARCHETYPES[a as usize].to_vec() }).collect::<Vec<_>>());
        let domain = |d: u32| match d % 4 {
            0 | 1 => EquipmentDomain::Land.flags(),
            2 if d % 50 == 2 => dataset::variant_icons::CONVOY_FLAG,
            2 => dataset::variant_icons::CAPITAL_FLAG,
            _ => EquipmentDomain::Air.flags(),
        };
        let variants: Vec<VariantDefinitionRow> = designs
            .clone()
            .map(|d| VariantDefinitionRow {
                id: variant_handle(Self::design(d)),
                equipment_token: 41 + d % 4,
                archetype_token: 41 + d % 4,
                creator_link: Self::country(d % self.countries),
                classifier_flags: domain(d),
                display_name: format!("Design {d}").into_bytes(),
                ..Default::default()
            })
            .collect();
        snapshot(s, TableId::VariantDefinitions, &variants);
        let hour = i64::from(h);
        let production: Vec<ProductionTotalRow> = designs
            .clone()
            .filter(|d| d % 9 != 4 || h >= 4)
            .flat_map(|d| (0..3_u32).map(move |k| (d, k)))
            .map(|(d, k)| {
                let units = 10 * (hour + 1) + i64::from(k);
                let spent = units * 100_000 + hour * 13_337 + i64::from(d) * 17 + i64::from(k) * 5;
                let inexact_rows = u32::from(d == 1 && k == 0 && h >= 5);
                ProductionTotalRow { country: Self::country((d * 7 + k) % self.countries), variant: variant_handle(Self::design(d)), purpose: PURPOSE_NEW, units, inexact_rows, spent: Recorded::Value(spent), ..ProductionTotalRow::default() }
            })
            .collect();
        snapshot(s, TableId::ProductionTotals, &production);
        snapshot(s, TableId::ProductionCoverage, &[ProductionCoverageRow { country: ProductionCoverageRow::RUN, source: ProductionCoverageRow::LINES, observation_since: Some(0), units_unknown_from: None, spending_unknown_from: None, spending_reason: 0 }]);
        let stats: Vec<VariantStatsRow> = designs
            .map(|d| {
                let mut row = VariantStatsRow { variant: variant_handle(Self::design(d)), ..VariantStatsRow::default() };
                row.values[VariantStatsRow::BUILD_COST_IC] = Some(500_000 + i64::from(d) * 1_000);
                row
            })
            .collect();
        snapshot(s, TableId::VariantStats, &stats);
        let causes = [EquipmentDestructionCause::LandCombat, EquipmentDestructionCause::Attrition, EquipmentDestructionCause::AirMissionAa];
        let mut losses = Vec::new();
        for c in countries {
            let grown = if c % 2 == 0 { hour / 2 } else { hour };
            let lost = if c == 1 && h >= 9 { 21 } else { 20 };
            for j in 0..lost {
                let d = (c * 11 + j) % self.designs;
                let total = if c == 2 && j == 0 && h == 7 { Recorded::NotRecorded } else { Recorded::Value(i64::from(j + 1) * 100_000 * (1 + grown)) };
                losses.push(EquipmentLossTotalRow {
                    slot: c,
                    country: Self::country(c),
                    source: EquipmentLossTotalRow::DESTRUCTION + causes[(j % 3) as usize] as u8,
                    variant: Some(Self::design(d)),
                    total,
                    incomplete_from: None,
                    freed: Recorded::Value(0),
                });
            }
            if c % 5 == 0 {
                losses.push(EquipmentLossTotalRow { slot: c, country: Self::country(c), source: EquipmentLossTotalRow::SUNK_CONVOYS, variant: None, total: Recorded::Value(300_000 * (1 + grown)), incomplete_from: None, freed: Recorded::Value(0) });
            }
        }
        snapshot(s, TableId::EquipmentLossTotals, &losses);
        let counting = EquipmentLossCoverageRow {
            slot: EquipmentLossCoverageRow::RUN,
            country: EquipmentLossCoverageRow::RUN,
            counted_from: Recorded::Value(Some(0)),
            withheld_from: Recorded::Value(None),
            drain_state: Recorded::Value(EquipmentLossCoverageRow::DRAIN_STATE_COMPLETE),
            unread: Recorded::Value(0),
            ..Default::default()
        };
        snapshot(s, TableId::EquipmentLossCoverage, &[counting]);
        snapshot(s, TableId::ShipLosses, &Vec::<ShipLossRow>::new());
    }

    fn facts() -> Facts {
        Facts { identities: Arc::new(identities()), names: Arc::new(names()), definitions: Arc::new(Definitions::with_source(Arc::new(DEFS))), ..Facts::default() }
    }

    fn campaign(self, hours: u32) -> Campaign {
        let recording = dataset::testing::recording_runs(&[(0, hours)], |synthetic, _, h| self.hour(synthetic, h));
        let last = i32::try_from(hours).unwrap() - 1;
        Campaign { recording, stretches: vec![(0, 0, last)], span: Span::new(0, last).unwrap(), facts: Self::facts(), witnessed: BTreeMap::new() }
    }
}

fn incremental_campaign() -> Campaign {
    let countries = 5_u32;
    let designs = 12_u32;
    let tag = |c: u32| vec![b'Q', b'A' + u8::try_from(c / 26 % 26).unwrap(), b'A' + u8::try_from(c % 26).unwrap()];
    let recording = dataset::testing::recording_runs(&[(0, 5), (5, 7)], |s, run, h| {
        let run_step = i64::from(h);
        let h = if run == 0 { h } else { h + 5 };
        let country_id = |c: u32| if c == 3 && h >= 8 { 2_000 + c } else { War::country(c) };
        snapshot(s, TableId::TagNames, &(0..countries).map(|c| TagNameRow { number: c, tag: tag(c) }).collect::<Vec<_>>());
        snapshot(s, TableId::TagHolders, &(0..countries).map(|c| TagHolderRow { number: c, epoch: u32::from(c == 3 && h >= 8), slot: c, id: country_id(c), tag: tag(c) }).collect::<Vec<_>>());
        snapshot(s, TableId::CountryLinks, &(0..countries).map(|c| CountryLinkRow { id: country_id(c), canonical_slot: c }).collect::<Vec<_>>());
        snapshot(s, TableId::CountryAppearance, &(0..countries).map(|c| CountryAppearanceRow { country: country_id(c), ..Default::default() }).collect::<Vec<_>>());
        let mut lexical: Vec<LexicalTokenRow> = (0..4_u32)
            .map(|a| {
                let literal = if a == 0 && h >= 6 { War::ARCHETYPES[1] } else { War::ARCHETYPES[a as usize] };
                LexicalTokenRow { token: 41 + a, literal: literal.to_vec() }
            })
            .collect();
        if h >= 3 {
            lexical.push(LexicalTokenRow { token: 999, literal: b"unrelated_token".to_vec() });
        }
        snapshot(s, TableId::LexicalTokens, &lexical);
        let domain = |d: u32| match d % 4 {
            0 | 1 => EquipmentDomain::Land.flags(),
            2 if d == 2 => dataset::variant_icons::CONVOY_FLAG,
            2 => dataset::variant_icons::CAPITAL_FLAG,
            _ => EquipmentDomain::Air.flags(),
        };
        let variants: Vec<VariantDefinitionRow> = (0..designs)
            .map(|d| VariantDefinitionRow {
                id: variant_handle(War::design(d)),
                equipment_token: 41 + d % 4,
                archetype_token: 41 + d % 4,
                creator_link: country_id(d % countries),
                classifier_flags: domain(d),
                display_name: format!("Design {d}").into_bytes(),
                ..Default::default()
            })
            .collect();
        snapshot(s, TableId::VariantDefinitions, &variants);
        let production: Vec<ProductionTotalRow> = (0..designs)
            .filter(|&d| d != 9)
            .map(|d| {
                let units = 10 * (run_step + 1);
                let spent = units * 100_000 + i64::from(h) * 7_777 + i64::from(d) * 19;
                ProductionTotalRow { country: country_id(d % countries), variant: variant_handle(War::design(d)), purpose: PURPOSE_NEW, units, inexact_rows: 0, spent: Recorded::Value(spent), ..ProductionTotalRow::default() }
            })
            .collect();
        snapshot(s, TableId::ProductionTotals, &production);
        snapshot(s, TableId::ProductionCoverage, &[ProductionCoverageRow { country: ProductionCoverageRow::RUN, source: ProductionCoverageRow::LINES, observation_since: Some(0), units_unknown_from: None, spending_unknown_from: None, spending_reason: 0 }]);
        let stats: Vec<VariantStatsRow> = (0..designs)
            .filter(|&d| d != 9)
            .map(|d| {
                let mut row = VariantStatsRow { variant: variant_handle(War::design(d)), ..VariantStatsRow::default() };
                row.values[VariantStatsRow::BUILD_COST_IC] = Some(400_000 + i64::from(d) * 1_000);
                row
            })
            .collect();
        snapshot(s, TableId::VariantStats, &stats);
        let mut losses = Vec::new();
        for c in 0..countries {
            if !(run == 1 && c == 0 && h < 7) {
                let incomplete_from = (run == 1 && c == 0 && h >= 7).then_some(10);
                losses.push(EquipmentLossTotalRow {
                    slot: c,
                    country: country_id(c),
                    source: EquipmentLossTotalRow::DESTRUCTION + EquipmentDestructionCause::LandCombat as u8,
                    variant: Some(War::design(c * 2)),
                    total: Recorded::Value(100_000 * (run_step + 1)),
                    incomplete_from,
                    freed: Recorded::Value(0),
                });
            }
            if c == 1 && h >= 7 {
                losses.push(EquipmentLossTotalRow {
                    slot: c,
                    country: country_id(c),
                    source: EquipmentLossTotalRow::DESTRUCTION + EquipmentDestructionCause::Attrition as u8,
                    variant: Some(War::design(1)),
                    total: Recorded::Value(200_000 * (i64::from(h) - 6)),
                    incomplete_from: Some(10),
                    freed: Recorded::Value(0),
                });
            }
            if c == 2 && h >= 8 {
                losses.push(EquipmentLossTotalRow {
                    slot: c,
                    country: country_id(c),
                    source: EquipmentLossTotalRow::DESTRUCTION + EquipmentDestructionCause::AirMissionAa as u8,
                    variant: Some(War::design(9)),
                    total: Recorded::Value(150_000),
                    incomplete_from: None,
                    freed: Recorded::Value(0),
                });
            }
            if c == 0 {
                losses.push(EquipmentLossTotalRow {
                    slot: c,
                    country: country_id(c),
                    source: EquipmentLossTotalRow::SUNK_CONVOYS,
                    variant: None,
                    total: Recorded::Value(100_000 * (run_step + 1)),
                    incomplete_from: None,
                    freed: Recorded::Value(0),
                });
            }
            if c == 4 {
                losses.push(EquipmentLossTotalRow {
                    slot: c,
                    country: country_id(c),
                    source: EquipmentLossTotalRow::COMBAT_LOG,
                    variant: Some(War::design(0)),
                    total: Recorded::Value(100_000 * (run_step + 1)),
                    incomplete_from: None,
                    freed: Recorded::Value(0),
                });
            }
        }
        snapshot(s, TableId::EquipmentLossTotals, &losses);
        let mut cov = vec![EquipmentLossCoverageRow {
            slot: EquipmentLossCoverageRow::RUN,
            country: EquipmentLossCoverageRow::RUN,
            counted_from: Recorded::Value(Some(0)),
            withheld_from: Recorded::Value(None),
            drain_state: Recorded::Value(EquipmentLossCoverageRow::DRAIN_STATE_COMPLETE),
            unread: Recorded::Value(0),
            ..Default::default()
        }];
        if h >= 4 {
            cov.push(EquipmentLossCoverageRow {
                slot: 4,
                country: country_id(4),
                land: Recorded::Value(EquipmentLossCoverageRow::NOT_LOGGED),
                ..Default::default()
            });
        }
        snapshot(s, TableId::EquipmentLossCoverage, &cov);
        snapshot(s, TableId::ShipLosses, &Vec::<ShipLossRow>::new());
    });
    Campaign { recording, stretches: vec![(0, 0, 4), (1, 5, 11)], span: Span::new(0, 11).unwrap(), facts: War::facts(), witnessed: BTreeMap::new() }
}

fn losses_by_hour(campaign: &Campaign, registration: Registration, instance: &Instance) -> Vec<State> {
    match dataset_fixtures::shapes::fold(campaign, registration, instance, &campaign.stretches, campaign.hours()) {
        dataset_fixtures::shapes::Hours::Chain(states) => states,
        _ => panic!("production.losses folds a table chain"),
    }
}

#[test]
fn production_losses_folds_what_each_hour_changed_to_the_table_a_whole_rebuild_gives_and_continues_after_a_hand_over() {
    let war = || War { countries: 6, designs: 20 }.campaign(12);
    for (campaign, source) in [
        (output_campaign(), "destruction"),
        (output_campaign(), "combat-log"),
        (war(), "destruction"),
        (war(), "combat-log"),
        (incremental_campaign(), "destruction"),
        (incremental_campaign(), "combat-log"),
    ] {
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

use replay_journal::synthetic::stores;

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
    stores(hours, write, |store, hour| {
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

fn loaded_losses(missed: bool) -> Campaign {
    loaded_losses_from(missed, 5)
}

fn loaded_losses_from(missed: bool, load: i32) -> Campaign {
    let rifle = variant_handle(11);
    let ship = variant_handle(14);
    let paused = load == 4;
    let recording = dataset::testing::recording_runs(&[(0, 5), (load, u32::try_from(10 - load).unwrap())], |synthetic, run, ordinal| {
        let from = if run == 0 { 0 } else { load };
        let hour = from + i32::try_from(ordinal).unwrap();
        snapshot(synthetic, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KQA".to_vec() }]);
        snapshot(synthetic, TableId::TagHolders, &[holder("KQA", 0, 0, KQA)]);
        snapshot(synthetic, TableId::CountryLinks, &[CountryLinkRow { id: KQA, canonical_slot: 0 }]);
        snapshot(synthetic, TableId::CountryAppearance, &[CountryAppearanceRow { country: KQA, ..Default::default() }]);
        snapshot(synthetic, TableId::LexicalTokens, &[LexicalTokenRow { token: 41, literal: b"zq_carbine_arch".to_vec() }, LexicalTokenRow { token: 43, literal: b"zq_skiff_arch".to_vec() }]);
        let variants = [
            VariantDefinitionRow { id: rifle, equipment_token: 41, archetype_token: 41, creator_link: KQA, classifier_flags: EquipmentDomain::Land.flags(), display_name: b"Keqqa Mk1".to_vec(), ..Default::default() },
            VariantDefinitionRow { id: ship, equipment_token: 43, archetype_token: 43, creator_link: KQA, classifier_flags: EquipmentDomain::Naval.flags(), display_name: b"Wave Runner".to_vec(), ..Default::default() },
        ];
        snapshot(synthetic, TableId::VariantDefinitions, &variants);
        let destroyed = EquipmentLossTotalRow {
            slot: 0,
            country: KQA,
            source: EquipmentLossTotalRow::DESTRUCTION + EquipmentDestructionCause::LandCombat as u8,
            variant: Some(11),
            total: Recorded::Value((i64::from(ordinal) + i64::from(!(paused && run == 1))) * 1_000_000),
            incomplete_from: None,
            freed: Recorded::Value(0),
        };
        snapshot(synthetic, TableId::EquipmentLossTotals, &[destroyed]);
        let made = i64::from(ordinal) + 1;
        let cost = if run == 0 { 2_000_000 } else { 4_000_000 };
        snapshot(synthetic, TableId::ProductionTotals, &[ProductionTotalRow { country: KQA, variant: rifle, purpose: PURPOSE_NEW, units: 10 * made, spent: Recorded::Value(cost * made), ..ProductionTotalRow::default() }]);
        let partial = paused && ordinal == 0;
        let counting = EquipmentLossCoverageRow {
            slot: EquipmentLossCoverageRow::RUN,
            country: EquipmentLossCoverageRow::RUN,
            counted_from: Recorded::Value(Some(if paused { from + 1 } else { from })),
            withheld_from: Recorded::Value(None),
            drain_state: Recorded::Value(if partial { EquipmentLossCoverageRow::DRAIN_STATE_PARTIAL_INTERVAL } else { EquipmentLossCoverageRow::DRAIN_STATE_COMPLETE }),
            unread: Recorded::Value(0),
            ..Default::default()
        };
        snapshot(synthetic, TableId::EquipmentLossCoverage, &[counting]);
        let mut stats = VariantStatsRow { variant: ship, ..VariantStatsRow::default() };
        stats.values[VariantStatsRow::BUILD_COST_IC] = Some(if run == 0 { 3_000_000 } else { 5_000_000 });
        snapshot(synthetic, TableId::VariantStats, &[stats]);
        let sunk = if ordinal == 1 { vec![ShipLossRow { slot: 0, country: KQA, hour, signature: 70 + u64::from(run), sink_hour: hour, variant: ship, count: 1, check: 50 + u64::from(run) }] } else { Vec::new() };
        snapshot(synthetic, TableId::ShipLosses, &sunk);
    });
    let facts = Facts { identities: Arc::new(identities()), names: Arc::new(names()), definitions: Arc::new(Definitions::with_source(Arc::new(DEFS))), ..Facts::default() };
    Campaign { recording, stretches: vec![(0, 0, if missed { 3 } else { 4 }), (1, load, 9)], span: Span::new(0, 9).unwrap(), facts, witnessed: BTreeMap::new() }
}

#[test]
fn equipment_losses_after_a_load_at_the_parents_last_hour_say_they_may_miss_what_was_done_while_the_game_was_paused() {
    let campaign = loaded_losses_from(false, 4);
    let instance = losses::LOSSES.instance(losses::LOSSES.params([("source", "destruction")]).unwrap());
    let reg = &losses::DATASET;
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
    let paused = format!("Anything in the hour of the load on {}, or done while the game was paused there, was not recorded", widget_data::date::format_day(4));
    let state = next.shown();
    let whole = state.table.cell(state.table.position(&RowKey::new("KQA#0")).expect("the country's row"), state.table.column(dataset::parts::VALUE).unwrap()).value().cloned().unwrap();
    let both = format!("{paused}. An hour on {} was only partly recorded, so anything in it may not be counted", widget_data::date::format_day(0));
    assert!(matches!(&whole, Value::Partial { reason, .. } if reason.as_str() == both), "the drain the collector could not count at the load and at the attach before it are both named, though each run's coverage starts again: {whole:?}");
}

#[test]
fn equipment_losses_handed_the_parents_reading_of_the_load_hour_count_it_and_miss_nothing_there() {
    let campaign = loaded_losses_from(false, 4);
    let instance = losses::LOSSES.instance(losses::LOSSES.params([("source", "destruction")]).unwrap());
    let reg = &losses::DATASET;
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
    let state = next.shown();
    let whole = state.table.cell(state.table.position(&RowKey::new("KQA#0")).expect("the country's row"), state.table.column(dataset::parts::VALUE).unwrap()).value().cloned().unwrap();
    let attach = format!("An hour on {} was only partly recorded, so anything in it may not be counted", widget_data::date::format_day(0));
    assert!(matches!(&whole, Value::Partial { reason, .. } if reason.as_str() == attach), "the drain the collector could not count at the attach is named, and the one at the load, where the game ran no hour while paused, loses nothing: {whole:?}");
}

#[test]
fn equipment_losses_carry_across_a_load() {
    let instance = losses::LOSSES.instance(losses::LOSSES.params([("source", "destruction")]).unwrap());
    let whole = |state: &State| state.table.cell(state.table.position(&RowKey::new("KQA#0")).expect("the country's row"), state.table.column(dataset::parts::VALUE).unwrap()).value().cloned().unwrap();
    let carried = dataset_fixtures::states(&loaded_losses(false), Registration::Chain(&losses::DATASET), &instance);
    let in_part = format!("An hour on {} was only partly recorded, so anything in it may not be counted", widget_data::date::format_day(5));
    let lower = |raw: i128, why: &str| Value::partial(Fixed::new(raw, 5).unwrap(), Reason::new(why).unwrap(), Bound::AtLeast);
    assert_eq!([4, 9].map(|hour| whole(&carried[&hour])), [Value::known(Fixed::new(5_100_000, 5).unwrap()), lower(10_200_000, &in_part)], "the recorder counts losses again from zero after a load, and its ship tally starts again too; the branch's losses so far are carried on, at least, since a run that starts the hour after its parent's last missed that hour's update");

    let missed = dataset_fixtures::states(&loaded_losses(true), Registration::Chain(&losses::DATASET), &instance);
    let at_least = whole(&missed[&9]);
    let unread = format!("An hour on {} was not recorded, so anything in it is not counted. {in_part}", widget_data::date::format_day(4));
    assert!(matches!(&at_least, Value::Partial { value, bound: Bound::AtLeast, reason } if *value == Fixed::new(9_200_000, 5).unwrap() && reason.as_str() == unread), "hours missed at the load make the carried losses a lower bound that names them: {at_least:?}");

    let rifles = |state: &State| state.table.cell(state.table.position(&RowKey::new("KQA#0/destruction-land_combat/t41/v11")).expect("the rifle row"), state.table.column(losses::IC.key).unwrap()).value().cloned().unwrap();
    let carried_rifles = rifles(&carried[&9]);
    let average = |why: &str| format!("{why}. This average cost may leave out what was produced in those hours");
    assert!(matches!(&carried_rifles, Value::Partial { value, bound: Bound::Partial, reason } if *value == Fixed::new(30_000_000, 5).unwrap() && reason.as_str() == average(&in_part)), "the recorder counts production again from zero after a load; 100 rifles lost are priced at the 300 IC the branch spent on 100, not at this run's 4 IC each, and the hour the run missed leaves that average partial, never at least, naming that hour: {carried_rifles:?}");
    let ships = |state: &State| state.table.cell(state.table.position(&RowKey::new("KQA#0/sunk-ships/t43/v14")).expect("the ship row"), state.table.column(losses::IC.key).unwrap()).value().cloned().unwrap();
    assert_eq!(ships(&carried[&9]), lower(6_000_000, &in_part), "at least 2 ships never produced are priced at the 30 IC build cost the branch first recorded, before the load, not the 50 IC this run reads");
    let partly = rifles(&missed[&9]);
    assert!(matches!(&partly, Value::Partial { value, bound: Bound::Partial, reason } if *value == Fixed::new(28_000_000, 5).unwrap() && reason.as_str() == average(&unread)), "production in hours missed at the load leaves the average partial, naming those hours: {partly:?}");
}

fn loaded_production(missed: bool) -> Campaign {
    let recording = dataset::testing::recording_runs(&[(0, 5), (5, 5)], |synthetic, run, ordinal| {
        let from = if run == 0 { 0 } else { 5 };
        let read = from + i32::try_from(ordinal).unwrap();
        snapshot(synthetic, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KQA".to_vec() }]);
        snapshot(synthetic, TableId::TagHolders, &[holder("KQA", 0, 0, KQA)]);
        let made = Recorded::Value(i64::from(ordinal + 1) * 10);
        let rows = [
            ProducedValueRow { country: ProducedValueRow::CLOCK, archetype: 0, since: Some(from), as_of: Some(read), ..Default::default() },
            ProducedValueRow { country: KQA, archetype: ProducedValueRow::WHOLE, units: made.clone(), units_without_refits: made, ..Default::default() },
        ];
        snapshot(synthetic, TableId::ProducedValues, &rows);
    });
    let facts = Facts { identities: Arc::new(identities()), names: Arc::new(names()), ..Facts::default() };
    Campaign { recording, stretches: vec![(0, 0, if missed { 3 } else { 4 }), (1, 5, 9)], span: Span::new(0, 9).unwrap(), facts, witnessed: BTreeMap::new() }
}

#[test]
fn the_produced_total_carries_across_a_load() {
    let reg = Registration::Stream(&produced::DATASET);
    let whole = produced::key_of(0, produced::WHOLE);
    let carried = dataset_fixtures::series(&loaded_production(false), reg, &produced_instance("units", "without", "total"));
    let first_hour = format!("An hour on {} was only partly recorded, so anything in it may not be counted", widget_data::date::format_day(5));
    assert_eq!(
        [4, 9].map(|hour| carried.at(hour, whole)),
        [amount(50), Held::AtLeast(100 * produced::UNIT_SCALE, Arc::from(first_hour.as_str()))],
        "the branch's total so far is carried on, and a run that starts the hour after its parent's last misses the update its first read follows"
    );

    let missed = dataset_fixtures::series(&loaded_production(true), reg, &produced_instance("units", "without", "total"));
    let gap = format!("An hour on {} was not recorded, so anything in it is not counted. {first_hour}", widget_data::date::format_day(4));
    assert_eq!(missed.at(9, whole), Held::AtLeast(90 * produced::UNIT_SCALE, Arc::from(gap.as_str())), "hours missed at the load make the carried total a lower bound naming them");

    let window = dataset_fixtures::series(&loaded_production(false), reg, &produced_instance("units", "without", "day"));
    assert!(matches!(window.at(9, whole), Held::Missing(_)), "a window measure does not bank run 0's totals across a load; after a restart it reports incomplete until a full window elapses");
}

fn loaded_types(missed: bool) -> Campaign {
    let recording = dataset::testing::recording_runs(&[(0, 5), (5, 5)], |synthetic, run, ordinal| {
        let from = if run == 0 { 0 } else { 5 };
        let read = from + i32::try_from(ordinal).unwrap();
        snapshot(synthetic, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KQA".to_vec() }]);
        snapshot(synthetic, TableId::TagHolders, &[holder("KQA", 0, 0, KQA)]);
        let mut spelled = vec![LexicalTokenRow { token: 41, literal: b"zq_carbine_arch".to_vec() }];
        if run == 0 {
            spelled.push(LexicalTokenRow { token: 43, literal: b"zq_skiff_arch".to_vec() });
        }
        snapshot(synthetic, TableId::LexicalTokens, &spelled);
        let made = Recorded::Value(i64::from(ordinal + 1) * 10);
        let mut rows = vec![ProducedValueRow { country: ProducedValueRow::CLOCK, archetype: 0, since: Some(from), as_of: Some(read), ..Default::default() }];
        if run == 0 {
            rows.push(ProducedValueRow { country: KQA, archetype: 43, units: made.clone(), units_without_refits: made.clone(), ..Default::default() });
        }
        rows.push(ProducedValueRow { country: KQA, archetype: 41, units: made.clone(), units_without_refits: made, ..Default::default() });
        snapshot(synthetic, TableId::ProducedValues, &rows);
    });
    let facts = Facts { identities: Arc::new(identities()), names: Arc::new(names()), ..Facts::default() };
    Campaign { recording, stretches: vec![(0, 0, if missed { 3 } else { 4 }), (1, 5, 9)], span: Span::new(0, 9).unwrap(), facts, witnessed: BTreeMap::new() }
}

#[test]
fn produced_types_carry_across_a_load() {
    let reg = Registration::Chain(&produced_types::DATASET);
    let instance = produced_types::TYPES.instance(produced_types::TYPES.defaults());
    let units = |state: &State, row: &str| state.table.position(&RowKey::from(row)).map(|at| state.table.cell(at, state.table.column(produced_types::UNITS.key).unwrap()).clone());
    let carried = dataset_fixtures::states(&loaded_types(false), reg, &instance);
    let whole = |units: i64| Some(Cell::Value(Value::known(Fixed::new(i128::from(units * produced::UNIT_SCALE), 5).unwrap())));
    let first_hour = format!("An hour on {} was only partly recorded, so anything in it may not be counted", widget_data::date::format_day(5));
    let bound = |units: i64, why: &str| Some(Cell::Value(Value::partial(Fixed::new(i128::from(units * produced::UNIT_SCALE), 5).unwrap(), dataset::rows::reason(why), Bound::AtLeast)));
    assert_eq!(
        [4, 9].map(|hour| units(&carried[&hour], "t#41")),
        [whole(50), bound(100, &first_hour)],
        "the branch's units so far are carried on, and a run that starts the hour after its parent's last misses the update its first read follows"
    );
    assert_eq!(units(&carried[&9], "t#43"), bound(50, &first_hour), "a type the new run has not produced keeps the units the branch produced of it, as the same lower bound");
    let name_col = carried[&9].table.column(NAME.key).unwrap();
    let named = carried[&9].table.position(&RowKey::from("t#43")).map(|at| carried[&9].table.cell(at, name_col).clone());
    assert_eq!(named.as_ref().and_then(Cell::text).and_then(TextValue::text).map(Text::as_str), Some("Zeqq Skiffs"), "a carried type keeps the name its spelling gave, though this run's lexical tokens no longer spell it");

    let missed = dataset_fixtures::states(&loaded_types(true), reg, &instance);
    let gap = format!("An hour on {} was not recorded, so anything in it is not counted. {first_hour}", widget_data::date::format_day(4));
    assert_eq!(units(&missed[&9], "t#41"), bound(90, &gap), "hours missed at the load make the carried units a lower bound naming them");
}

fn produced_at_the_parents_last_hour() -> Campaign {
    let recording = dataset::testing::recording_runs(&[(0, 5), (4, 6)], |synthetic, run, ordinal| {
        let from = if run == 0 { 0 } else { 4 };
        let read = from + i32::try_from(ordinal).unwrap();
        snapshot(synthetic, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KQA".to_vec() }]);
        snapshot(synthetic, TableId::TagHolders, &[holder("KQA", 0, 0, KQA)]);
        snapshot(synthetic, TableId::LexicalTokens, &[LexicalTokenRow { token: 41, literal: b"zq_carbine_arch".to_vec() }]);
        let made = Recorded::Value((i64::from(ordinal) + i64::from(run == 0)) * 10);
        let rows = [
            ProducedValueRow { country: ProducedValueRow::CLOCK, archetype: 0, since: Some(from), as_of: Some(read), ..Default::default() },
            ProducedValueRow { country: KQA, archetype: ProducedValueRow::WHOLE, units: made.clone(), units_without_refits: made.clone(), ..Default::default() },
            ProducedValueRow { country: KQA, archetype: 41, units: made.clone(), units_without_refits: made, ..Default::default() },
        ];
        snapshot(synthetic, TableId::ProducedValues, &rows);
    });
    let facts = Facts { identities: Arc::new(identities()), names: Arc::new(names()), ..Facts::default() };
    Campaign { recording, stretches: vec![(0, 0, 4), (1, 4, 9)], span: Span::new(0, 9).unwrap(), facts, witnessed: BTreeMap::new() }
}

#[test]
fn produced_totals_handed_the_parents_reading_of_the_load_hour_count_it() {
    let campaign = produced_at_the_parents_last_hour();
    let whole = produced::key_of(0, produced::WHOLE);
    let total = |handed: i32| dataset_fixtures::across_a_load(&campaign, Registration::Stream(&produced::DATASET), &produced_instance("units", "without", "total"), (0, 0), (1, 4, 9), handed).series.get(&whole).cloned();
    assert_eq!(total(4), Some(amount(100)), "handed the parent's reading of the hour of the load, the branch counts every hour an unbroken run would");
    let load_hour = format!("Anything in the hour of the load on {}, or done while the game was paused there, was not recorded", widget_data::date::format_day(4));
    assert_eq!(total(3), Some(Held::AtLeast(90 * produced::UNIT_SCALE, Arc::from(load_hour.as_str()))), "handed the hour before, the run counts again from zero and misses what the parent counted in the hour of the load, so the total is a lower bound naming that load");
    let instance = produced_types::TYPES.instance(produced_types::TYPES.defaults());
    let units = |handed: i32| {
        let state = dataset_fixtures::across_a_load(&campaign, Registration::Chain(&produced_types::DATASET), &instance, (0, 0), (1, 4, 9), handed).state.expect("a table");
        state.table.position(&RowKey::from("t#41")).map(|at| state.table.cell(at, state.table.column(produced_types::UNITS.key).unwrap()).clone())
    };
    let whole = |units: i64| Some(Cell::Value(Value::known(Fixed::new(i128::from(units * produced::UNIT_SCALE), 5).unwrap())));
    assert_eq!(units(4), whole(100), "the types count it as the totals do");
    let at_least = Value::partial(Fixed::new(i128::from(90 * produced::UNIT_SCALE), 5).unwrap(), dataset::rows::reason(&load_hour), Bound::AtLeast);
    assert_eq!(units(3), Some(Cell::Value(at_least)), "and name the same load when they miss it");
}
