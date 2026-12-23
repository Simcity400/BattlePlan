use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;
use std::path::Path;
use std::sync::Arc;

use dashboard_base::test_fixtures::{fixture_loads_with, fixture_loads_with_files};
use dashboard_engine::live::{Ask, Generation, Live};
use dashboard_engine::reader_windows::{Windowed, windowed};
use dataset::level::{Held, RECORDED};
use dataset::{Descriptor, Instance, State};
use recorder_forms::series_rows::timeline;
use replay_data::rows::{
    CountryAppearanceRow, CountryLinkRow, CountryRow, LexicalTokenRow, LogisticsEquipmentRow, ProductionLineOutputRow, ProductionLineRow, Recorded, ReservedCountryNamingRow, RaidAirScoreRow, RocketProductionOutputRow, StockpileRow, TableId,
    TableRows, VariantDefinitionRow, WarRelationRow,
};
use replay_frame::frame::TableView;
use widget_core::TextValue;

use super::rich;

pub const ZZA: u64 = 7;
pub const ZZB: u64 = 8;
pub const RIFLES: u32 = 90_001;
pub const GUNS: u32 = 90_002;
pub const TRUCKS: u32 = 90_003;
pub const HAULERS: u32 = 90_004;
pub const SHARE: u32 = 1 << 31;
pub const STOCK_LAST: i32 = 53;
pub const POOL_GROWS: i32 = 52;
pub const PEACE: i32 = 30;
pub const STRANGERS_PEACE: i32 = 10;
pub const MILITARY_FACTORIES: u32 = u32::MAX - 3;
pub const PRODUCTION_FIRST: i32 = 60_759_360;
pub const PRODUCTION_LAST: i32 = PRODUCTION_FIRST + 41 * 24;
pub const CEASED: RangeInclusive<i32> = 42..=44;
pub const UNREAD: RangeInclusive<i32> = 47..=49;

pub type Lines = BTreeMap<u64, Vec<(i32, Held)>>;

pub fn every_table_with_a_load(path: &Path, gaps: bool) {
    fixture_loads_with(path, b"every-table-gaps", &[(0..30, 0), (24..49, 1)], &|hour, frame| {
        rich::enrich(hour, frame);
        if !gaps {
            return;
        }
        for table in TableId::ALL {
            let at = table.index();
            let out = 3 + i32::try_from(at).unwrap() * 7 % 40;
            if matches!(&*frame.tables[at], TableView::Unavailable { .. }) {
                continue;
            }
            if (out..out + 3).contains(&hour) {
                frame.tables[at] = TableView::Unavailable { reason: "not read for three hours".into() }.into();
            }
            if (out..out + 4).contains(&hour) {
                frame.metrics.table_ns[at] = 1;
            }
        }
    });
}

pub fn war_that_ends(path: &Path) {
    fixture_loads_with(path, b"war-that-ends", &[(0..40, 0)], &|_, frame| {
        let score = |country: u32, friendly: i64, enemy: i64| RaidAirScoreRow { country, region: 5, friendly, enemy, ..Default::default() };
        let against = |country: u32, end_hour: i32| WarRelationRow { first_country: country, second_country: 901, start_hour: 1, end_hour, ..Default::default() };
        let countries = [(701, 7, "ZZA"), (801, 8, "ZZB"), (901, 9, "ZZC")];
        for rows in [
            TableRows::Countries(countries.map(|(id, canonical_slot, tag)| CountryRow { border_land_doctrine_level: Recorded::Value(None), id, canonical_slot, tag: tag.into(), ..Default::default() }).to_vec()),
            TableRows::CountryLinks(countries.map(|(id, canonical_slot, _)| CountryLinkRow { id, canonical_slot }).to_vec()),
            TableRows::RaidAirScores(vec![score(701, 300_000, 100_000), score(801, 300_000, 100_000), score(901, 100_000, 300_000)]),
            TableRows::WarRelations(vec![against(701, PEACE), against(801, PEACE), against(999, STRANGERS_PEACE)]),
            TableRows::Factions(Vec::new()),
            TableRows::FactionMembers(Vec::new()),
        ] {
            let at = rows.table().index();
            frame.tables[at] = TableView::Complete(rows).into();
            frame.metrics.table_ns[at] = 1;
        }
    });
}

pub fn daily_production(path: &Path, gaps: bool) {
    const DESIGN: u64 = (4 << 32) | 0x46;
    const OTHER: u64 = (5 << 32) | 0x46;
    let files = [("common/units/equipment/zz_arms.txt", "equipments = { zz_rifle = { is_archetype = yes type = infantry interface_category = interface_category_land } }")];
    fixture_loads_with_files(path, b"daily-production", &[(PRODUCTION_FIRST..PRODUCTION_LAST + 1, 0)], &files, &|hour, frame| {
        let day = (hour - PRODUCTION_FIRST) / 24;
        let made = 24 * i64::from(day) * i64::from(day);
        let line = |line: u64, variant: u64| ProductionLineOutputRow { line, country: 701, variant, units: made, exact: true, purpose: Recorded::Value(1), spent_raw: Recorded::Value(Some(made * 100_000)), ..Default::default() };
        let rockets = RocketProductionOutputRow { exact: true, units_exact: true, ..Default::default() };
        let design = |id: u64, archetype_token: u32| VariantDefinitionRow { id, creator_link: 701, origin_link: 701, archetype_token, ..Default::default() };
        let words = vec![LexicalTokenRow { token: RIFLES, literal: b"zz_rifle".to_vec() }];
        for rows in [
            TableRows::ProductionLineOutput(vec![line(1, DESIGN), line(2, OTHER)]),
            TableRows::RocketProductionOutput(vec![rockets]),
            TableRows::VariantDefinitions(vec![design(DESIGN, RIFLES), design(OTHER, GUNS)]),
            TableRows::LexicalTokens(words),
        ] {
            let at = rows.table().index();
            frame.tables[at] = TableView::Complete(rows).into();
            frame.metrics.table_ns[at] = u64::from(hour % 24 == 0);
        }
        for (table, out) in [(TableId::Countries, 33), (TableId::RocketProductionOutput, 35), (TableId::CountryLinks, 37), (TableId::ProductionLineOutput, 39)] {
            let out = PRODUCTION_FIRST + out * 24;
            if gaps && (out..out + 3).contains(&hour) {
                frame.tables[table.index()] = TableView::Unavailable { reason: "not read for three hours".into() }.into();
            }
            if (out..out + 4).contains(&hour) {
                frame.metrics.table_ns[table.index()] = 1;
            }
        }
    });
}

pub fn stock_of_two_countries(path: &Path) {
    const IDS: [u32; 2] = [701, 801];
    const DESIGNS: [u64; 4] = [(4 << 32) | 0x46, (5 << 32) | 0x46, (6 << 32) | 0x46, (7 << 32) | 0x46];
    let files = [("common/units/equipment/zz_ships.txt", "equipments = { zz_hauler = { is_archetype = yes type = convoy } }")];
    fixture_loads_with_files(path, b"stock-of-two", &[(0..STOCK_LAST + 1, 0)], &files, &|hour, frame| {
        let still = hour.min(39);
        if let TableView::Complete(TableRows::Countries(rows)) = &*frame.tables[TableId::Countries.index()] {
            let pool = |id: u32| match hour {
                POOL_GROWS.. if id == IDS[1] => 900_000,
                12..15 | 50.. if id == IDS[1] => 700_000,
                _ => 0,
            };
            let rows = rows.iter().cloned().map(|row| CountryRow { convoys_raw: Some(pool(row.id)), ..row }).collect();
            frame.tables[TableId::Countries.index()] = TableView::Complete(TableRows::Countries(rows)).into();
        }
        if let TableView::Complete(TableRows::CountryAppearance(rows)) = &*frame.tables[TableId::CountryAppearance.index()] {
            let original = Recorded::Value(Some(if CEASED.contains(&hour) { 0 } else { 7 }));
            let rows = rows.iter().cloned().map(|row| if row.country == IDS[1] { CountryAppearanceRow { original_tag_reference: original.clone(), ..row } } else { row }).collect();
            frame.tables[TableId::CountryAppearance.index()] = TableView::Complete(TableRows::CountryAppearance(rows)).into();
        }
        let mut stock = Vec::new();
        for (&country, share) in IDS.iter().zip(1_i64..) {
            for (&variant_handle, ordinal) in DESIGNS[..2].iter().zip(0_u32..) {
                let gone = country == IDS[1] && ordinal == 1 && (28..30).contains(&hour);
                let handed_over = country == IDS[0] && ordinal == 0 && hour >= 33;
                let told = if ordinal == 1 && hour == 26 { 25 } else { still };
                if !gone && !handed_over {
                    stock.push(StockpileRow { country, ordinal, variant_handle, amount_raw: 100_000 * share * (i64::from(told) + 1 + i64::from(ordinal)) });
                }
            }
        }
        if hour >= 33 {
            stock.push(StockpileRow { country: IDS[1], ordinal: 2, variant_handle: DESIGNS[0], amount_raw: 100_000 * (i64::from(still) + 1) });
        }
        if (7..11).contains(&hour) {
            stock.push(StockpileRow { country: IDS[0], ordinal: 3, variant_handle: DESIGNS[3], amount_raw: if hour == 10 { 0 } else { 300_000 } });
        }
        stock.sort_by_key(|row| (row.country, row.ordinal));
        let line = ProductionLineRow { handle: 9, country: IDS[usize::from((23..36).contains(&hour))], variant: DESIGNS[2], cost_raw: 200_000, speed_raw: if hour == 35 { 0 } else { 100_000 }, ..Default::default() };
        let types = [RIFLES, if hour < 26 { RIFLES } else { GUNS }, TRUCKS];
        let designs = types.into_iter().zip(DESIGNS).map(|(archetype_token, id)| VariantDefinitionRow { id, creator_link: IDS[0], origin_link: IDS[0], archetype_token, ..Default::default() }).collect();
        let need = LogisticsEquipmentRow { country: IDS[0], archetype: 1, token: RIFLES, balance_raw: 100_000 * i64::from(still - 15), stock_raw: 0, available_raw: Recorded::Value(Some(1_000_000 + 210_000 * i64::from(still))) };
        let needs = if (36..38).contains(&hour) { Vec::new() } else { vec![need] };
        let words = [(10, "zz_walkers"), (HAULERS, "zz_hauler")].into_iter().filter(|&(token, _)| token != HAULERS || hour >= 48).map(|(token, literal)| LexicalTokenRow { token, literal: literal.into() }).collect();
        let naming = ReservedCountryNamingRow { dynamic_tag_boundary: Recorded::Value(Some(8)), ..Default::default() };
        for (table, rows, unread) in [
            (TableId::VariantDefinitions, TableRows::VariantDefinitions(designs), (17..=20).contains(&hour)),
            (TableId::Stockpiles, TableRows::Stockpiles(stock), UNREAD.contains(&hour)),
            (TableId::ProductionLines, TableRows::ProductionLines(vec![line]), UNREAD.contains(&hour)),
            (TableId::LogisticsEquipment, TableRows::LogisticsEquipment(needs), UNREAD.contains(&hour)),
            (TableId::LexicalTokens, TableRows::LexicalTokens(words), false),
            (TableId::ReservedCountryNaming, TableRows::ReservedCountryNaming(vec![naming]), false),
        ] {
            frame.tables[table.index()] = if unread { TableView::Unavailable { reason: "not read at this hour".into() } } else { TableView::Complete(rows) }.into();
            frame.metrics.table_ns[table.index()] = 1;
        }
        for table in [TableId::Countries, TableId::CountryAppearance] {
            frame.metrics.table_ns[table.index()] = 1;
        }
    });
}

fn variants(descriptor: &'static Descriptor) -> Vec<Instance> {
    let mut chosen: Vec<Vec<(&'static str, &'static str)>> = vec![Vec::new()];
    for param in descriptor.params {
        let choices = if param.choices.is_empty() { std::slice::from_ref(&param.default) } else { param.choices };
        chosen = chosen.into_iter().flat_map(|given| choices.iter().map(move |&choice| given.iter().copied().chain([(param.name, choice)]).collect())).collect();
    }
    chosen.into_iter().filter_map(|given| descriptor.params(given).ok()).map(|params| descriptor.instance(params)).collect()
}

pub fn read_live() -> Vec<Instance> {
    let scope = views::Scope { trailing: None, px: 512, zoom: None, log: None };
    catalogue::datasets()
        .flat_map(|registration| variants(registration.descriptor()))
        .filter(|instance| matches!(windowed(catalogue::dataset, catalogue::recorded_series, instance, &scope), Ok(Windowed::SeriesRows(_))))
        .collect()
}

pub fn lines(live: &Live, instance: &Instance, hours: RangeInclusive<i32>) -> Lines {
    let (on, generation) = (live.reader(), Generation::default());
    let registration = catalogue::dataset(instance.name()).unwrap();
    let told = on
        .scoped(|| timeline(on.reader(), on.line(), &generation, registration, instance, on.facts(), *hours.start(), *hours.end(), generation.load()))
        .unwrap_or_else(|why| panic!("{instance} over {hours:?}: {why:?}"))
        .unwrap();
    let mut lines = Lines::new();
    for (hour, changes) in told {
        for (key, held) in changes {
            lines.entry(key).or_default().push((hour, held));
        }
    }
    lines
}

pub fn at(lines: &Lines, hour: i32) -> BTreeMap<u64, Held> {
    lines.iter().filter_map(|(&key, line)| line[..line.partition_point(|&(since, _)| since <= hour)].last().map(|(_, held)| (key, held.clone()))).filter(|(_, held)| *held != Held::Absent).collect()
}

pub fn unlike_the_hours_alone(live: &Live, instance: &Instance, every: usize) -> (usize, Vec<String>) {
    let (mut figures, mut unlike) = (0, Vec::new());
    for (_, first, last) in live.reader().stretches() {
        let whole = lines(live, instance, first..=last);
        for hour in (first..=last).step_by(every) {
            let (over, alone) = (at(&whole, hour), at(&lines(live, instance, hour..=hour), hour));
            figures += alone.iter().filter(|(key, held)| **key != RECORDED && matches!(held, Held::Value(_))).count();
            for key in over.keys().chain(alone.keys()).copied().collect::<BTreeSet<_>>() {
                if over.get(&key) != alone.get(&key) {
                    unlike.push(format!("{instance} hour {hour}, line {}:{}: {:?} over the range, {:?} for the hour alone", key >> 32, key as u32, over.get(&key), alone.get(&key)));
                }
            }
        }
    }
    (figures, unlike)
}

pub fn untrue_in_spite_of_gaps(whole: &Live, gapped: &Live, instance: &Instance) -> (usize, Vec<String>) {
    let (mut figures, mut untrue) = (0, Vec::new());
    for (_, first, last) in whole.reader().stretches() {
        let (is, says) = (lines(whole, instance, first..=last), lines(gapped, instance, first..=last));
        for hour in first..=last {
            let is = at(&is, hour);
            for (key, held) in at(&says, hour).into_iter().filter(|(key, held)| *key != RECORDED && matches!(held, Held::Value(_))) {
                figures += 1;
                if is.get(&key) != Some(&held) {
                    untrue.push(format!("{instance} hour {hour}, line {}:{}: {held:?}, and is {:?}", key >> 32, key as u32, is.get(&key)));
                }
            }
        }
    }
    (figures, untrue)
}

pub fn lines_of_stock_table(state: &State) -> BTreeMap<u64, Held> {
    let [stored, need, balance] = ["stored", "need", "balance"].map(|name| state.table.column(name).unwrap());
    let mut told = BTreeMap::new();
    for (row, listed) in state.table.rows().iter().enumerate().filter(|(_, row)| !row.key.as_str().contains("/v#")) {
        let (country, token) = listed.key.as_str().split_once("/t#").unwrap();
        let (slot, token): (u64, u32) = (country.split_once('#').unwrap().1.parse().unwrap(), token.parse().unwrap());
        let figure = |column| {
            let value = state.table.cell(row, column).value().unwrap();
            value.exact().map(|figure| figure.units() * 10_i128.pow(u32::from(5 - figure.scale()))).ok_or_else(|| Arc::<str>::from(value.reason().unwrap().as_str()))
        };
        let share = figure(need).and_then(|need| {
            let scaled = figure(balance)? * 10_000;
            if need <= 0 { Err(Arc::from("This type has no need at this hour, so a surplus has no share of it.")) } else { Ok((scaled.abs() * 2 + need) / (need * 2) * scaled.signum()) }
        });
        let share = match state.table.cell(row, state.table.column("name").unwrap()).text() {
            Some(TextValue::Partial { reason, .. }) if token == 0 => Err(Arc::from(reason.as_str())),
            _ => share,
        };
        for (part, told_of) in [(token, figure(stored)), (token | SHARE, share)] {
            told.insert(views::series::part_key(slot, part), told_of.map_or_else(Held::Missing, |units| Held::Value(i64::try_from(units).unwrap())));
        }
    }
    told
}

pub fn stock_table(live: &Live, instance: &Instance, hour: i32) -> Arc<State> {
    live.answer(&[Ask { instance: instance.clone(), at: live.at(hour) }], &Generation::default()).remove(0).unwrap().state
}
