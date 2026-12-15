use std::sync::Arc;

use replay_data::rows::{
    AirTheatreGroupRow, AirTheatreMemberRow, AirWingRow, BombingTotalRow, CombatLogGroupRow, CombatLogManpowerRow, CombatLogMonthRow, OrdersGroupRow, BuildingBombingDamageCause, ConvoyClientRow, CountryDeployedManpowerRow, CountryMarketRow, CountryStabilityInputRow, DivisionHistoryRow, DivisionRow, DockyardRepairRateRow, MarketEquipment, MarketPool,
    MarketPriceLevel, MilitaryAidRow, NavalLossTotalRow, OperativeMembershipRow, PeaceSettlementRow, Recorded, RegionalConvoyEfficiencyRow, ResourceOriginRow, RowCodec, SettledPeaceAction, SettledPeaceSubject,
    SettledPeaceTransfer, StabilityPartKeyRow, StabilityPartRow, TableId, TableRows, TradeRouteRow, ProvinceTemperature, TemperatureContentRow, TemperatureFacts, WeatherProvinceRow,
};
use replay_data::temperature::{Content, Province};

use super::scripted::{Moment, moment};
use super::{FIRST_DAY, object};

pub const SCRIPTED: [TableId; 22] = [
    TableId::MilitaryAid,
    TableId::BombingTotals,
    TableId::NavalLossTotals,
    TableId::CountryMarket,
    TableId::DockyardRepairRates,
    TableId::CountryStabilityInputs,
    TableId::StabilityParts,
    TableId::StabilityPartKeys,
    TableId::CountryDeployedManpower,
    TableId::OperativeMemberships,
    TableId::RegionalConvoyEfficiency,
    TableId::ConvoyClients,
    TableId::ResourceOrigins,
    TableId::TradeRoutes,
    TableId::OrdersGroups,
    TableId::CombatLogGroups,
    TableId::CombatLogManpower,
    TableId::CombatLogMonths,
    TableId::AirTheatreGroups,
    TableId::AirTheatreMembers,
    TableId::WeatherProvinces,
    TableId::TemperatureContent,
];

pub const ADDED: [TableId; 4] = [TableId::PeaceSettlements, TableId::Divisions, TableId::DivisionHistory, TableId::AirWings];

const UNHELD: u8 = 4;
const COUNTED_FROM: i32 = FIRST_DAY * 24 - 24;
const SETTLED: i32 = 14;
const FAILED: i32 = 16;
const DIVISIONS: u64 = 9_000;
const ARMIES: u32 = 9_100;
const STRAYS: u32 = 9_200;
const ARMY_GROUPS: u32 = 9_300;
const THEATRE_GROUPS: u64 = 9_400;
const THEATRES: u64 = 9_500;
const WINGS: u64 = 9_600;
const ENEMY_KIND: u8 = 5;
const TOTAL_HANDLE: u32 = 0;
const BASE_HANDLE: u32 = 1;

fn within(at: &Moment, from: i32, to: i32) -> bool {
    (from..=to).contains(&at.phase)
}

fn count(at: &Moment, step: i64) -> i64 {
    i64::from(at.origin.max(COUNTED_FROM) - COUNTED_FROM + at.phase + 1) * step
}

fn held_slots(at: &Moment) -> Vec<u8> {
    let mut slots = vec![0, 1, 2];
    if within(at, 4, 15) {
        slots.push(3);
    }
    if within(at, 6, 9) {
        slots.push(UNHELD);
    }
    slots
}

fn value<T>(missing: bool, value: T) -> Recorded<T> {
    if missing { Recorded::NotRecorded } else { Recorded::Value(value) }
}

pub fn rows(table: TableId, seed: u64, hour: i32) -> TableRows {
    let at = |shift: u64| moment(seed, hour, shift);
    match table {
        TableId::MilitaryAid => TableRows::MilitaryAid(military_aid(&at(3))),
        TableId::BombingTotals => TableRows::BombingTotals(bombing_totals(&at(4))),
        TableId::NavalLossTotals => TableRows::NavalLossTotals(naval_losses(&at(6))),
        TableId::CountryMarket => TableRows::CountryMarket(market(&at(7))),
        TableId::DockyardRepairRates => TableRows::DockyardRepairRates(repairs(&at(8))),
        TableId::CountryStabilityInputs => TableRows::CountryStabilityInputs(exiles(&at(9))),
        TableId::StabilityParts => TableRows::StabilityParts(stability_parts(&at(9))),
        TableId::StabilityPartKeys => TableRows::StabilityPartKeys(vec![
            StabilityPartKeyRow { handle: TOTAL_HANDLE, kind: StabilityPartKeyRow::TOTAL, ..Default::default() },
            StabilityPartKeyRow { handle: BASE_HANDLE, kind: StabilityPartKeyRow::TERM, identity: b"base".to_vec(), ..Default::default() },
        ]),
        TableId::CountryDeployedManpower => TableRows::CountryDeployedManpower(deployed(&at(9))),
        TableId::OperativeMemberships => TableRows::OperativeMemberships(operatives(&at(10))),
        TableId::RegionalConvoyEfficiency => TableRows::RegionalConvoyEfficiency(efficiencies(&at(12))),
        TableId::ConvoyClients => TableRows::ConvoyClients(clients(&at(12))),
        TableId::ResourceOrigins => TableRows::ResourceOrigins(origins(&at(12))),
        TableId::TradeRoutes => TableRows::TradeRoutes(routes(&at(12))),
        TableId::OrdersGroups => TableRows::OrdersGroups(orders(&at(14))),
        TableId::CombatLogGroups => TableRows::CombatLogGroups(combat_groups(&at(14))),
        TableId::CombatLogManpower => TableRows::CombatLogManpower(manpower(&at(14))),
        TableId::CombatLogMonths => TableRows::CombatLogMonths(months(&at(14))),
        TableId::AirTheatreGroups => TableRows::AirTheatreGroups(theatre_groups(&at(15))),
        TableId::AirTheatreMembers => TableRows::AirTheatreMembers(theatre_members(&at(15))),
        TableId::WeatherProvinces => TableRows::WeatherProvinces(weather_provinces(&at(16))),
        TableId::TemperatureContent => TableRows::TemperatureContent(vec![temperature_content()]),
        _ => TableRows::empty(table),
    }
}

pub fn added(rows: TableRows, seed: u64, hour: i32) -> TableRows {
    match rows {
        TableRows::PeaceSettlements(mut held) => {
            held.extend(settlements(&moment(seed, hour, 0), hour));
            held.sort_by_key(RowCodec::key);
            TableRows::PeaceSettlements(held)
        }
        TableRows::Divisions(mut held) => {
            held.extend(divisions(&moment(seed, hour, 13)));
            held.sort_by_key(RowCodec::key);
            TableRows::Divisions(held)
        }
        TableRows::AirWings(mut held) => {
            let added = wings(&moment(seed, hour, 15));
            held.retain(|row| added.iter().all(|wing| wing.id != row.id));
            held.extend(added);
            held.sort_by_key(RowCodec::key);
            TableRows::AirWings(held)
        }
        TableRows::DivisionHistory(mut held) => {
            held.extend(division_history(&moment(seed, hour, 13)).into_iter().map(Arc::new));
            held.sort_by_key(RowCodec::key);
            TableRows::DivisionHistory(held)
        }
        rows => rows,
    }
}

fn military_aid(at: &Moment) -> Vec<MilitaryAidRow> {
    let aid = |sender: u32, host: u32, channel: u8, divisions: Recorded<i64>| MilitaryAidRow { sender, host, channel, divisions };
    let mut rows = vec![aid(0, 1, MilitaryAidRow::VOLUNTEERS, Recorded::Value(1 + i64::from(at.phase / 5))), aid(0, 0, MilitaryAidRow::TALLIES, Recorded::Value(5))];
    if within(at, 5, 14) {
        rows.push(aid(0, 1, MilitaryAidRow::EXPEDITIONARIES, Recorded::Value(2)));
    }
    if within(at, 8, 12) {
        rows.push(aid(3, 2, MilitaryAidRow::VOLUNTEERS, value(at.phase >= 10, 3)));
    }
    if at.phase == 13 {
        rows.push(aid(2, u32::MAX, MilitaryAidRow::VOLUNTEERS, Recorded::Value(1)));
    }
    if within(at, 16, 17) {
        rows.push(aid(1, 0, MilitaryAidRow::VOLUNTEERS, Recorded::Value(0)));
    }
    rows.sort_by_key(RowCodec::key);
    rows
}

fn bombing_totals(at: &Moment) -> Vec<BombingTotalRow> {
    let row = |slot: u8, cause: BuildingBombingDamageCause, dealt: Recorded<i64>, taken: Recorded<i64>| BombingTotalRow { slot: u32::from(slot), id: object(slot), cause: cause as u8, dealt, taken, late: 0 };
    let mut rows: Vec<BombingTotalRow> = held_slots(at)
        .into_iter()
        .map(|slot| row(slot, BuildingBombingDamageCause::AirMission, Recorded::Value(count(at, 10_000_000 * i64::from(slot + 1))), value(slot == 0 && at.phase == 18, count(at, 5_000_000))))
        .collect();
    rows.push(row(1, BuildingBombingDamageCause::AirNaval, Recorded::Value(count(at, 2_500_000)), Recorded::Value(0)));
    rows.push(row(3, BuildingBombingDamageCause::LandCombat, Recorded::Value(count(at, 1_000_000)), Recorded::Value(0)));
    if within(at, 10, 12) {
        rows.push(row(2, BuildingBombingDamageCause::Unknown, Recorded::Value(10_000_000), Recorded::Value(0)));
    }
    if within(at, 15, 16) {
        rows.push(BombingTotalRow { slot: BombingTotalRow::NONE, id: 0, cause: BuildingBombingDamageCause::AirMission as u8, dealt: Recorded::Value(10_000_000), taken: Recorded::Value(10_000_000), late: 0 });
    }
    rows.sort_by_key(RowCodec::key);
    rows
}

fn naval_losses(at: &Moment) -> Vec<NavalLossTotalRow> {
    let run = |kind: u8, known: bool| NavalLossTotalRow {
        slot: NavalLossTotalRow::RUN,
        country: NavalLossTotalRow::RUN,
        attribution: 0,
        kind,
        total: Recorded::Value(0),
        unknown: Recorded::Value(0),
        counted_from: Recorded::Value(COUNTED_FROM),
        known: Recorded::Value(known),
        lost_from: Recorded::Value(None),
    };
    let mut rows = vec![run(0, true), run(1, !within(at, 0, 2))];
    for slot in held_slots(at) {
        for attribution in 0..2u8 {
            for kind in 0..2u8 {
                let step = i64::from(slot) + i64::from(attribution) + i64::from(kind) + 1;
                rows.push(NavalLossTotalRow {
                    slot: u32::from(slot),
                    country: object(slot),
                    attribution,
                    kind,
                    total: value(slot == 2 && attribution == 0 && kind == 0 && at.phase == 13, count(at, step) / 8),
                    unknown: Recorded::Value(u32::from(slot == 1 && within(at, 10, 12))),
                    ..run(kind, true)
                });
            }
        }
    }
    rows.sort_by_key(RowCodec::key);
    rows
}

fn market(at: &Moment) -> Vec<CountryMarketRow> {
    held_slots(at)
        .into_iter()
        .map(|slot| {
            let variant = u64::from(slot) + 1;
            let mut items = vec![MarketEquipment { variant, amount_raw: count(at, 100_000) }];
            if slot == 1 && within(at, 5, 14) {
                items.push(MarketEquipment { variant: 7, amount_raw: 300_000 });
            }
            let prices = if slot == 2 { Vec::new() } else { vec![MarketPriceLevel { variant, level: at.phase % 4 }] };
            CountryMarketRow { country: object(slot), inventory: MarketPool { items, ..MarketPool::default() }.into(), prices: prices.into(), ..CountryMarketRow::default() }
        })
        .collect()
}

fn repairs(at: &Moment) -> Vec<DockyardRepairRateRow> {
    let row = |slot: u8, part: u8, design: u64, rate: Recorded<i64>, split_known: bool| DockyardRepairRateRow {
        country: object(slot),
        part,
        design,
        rate,
        used_dockyards: Recorded::Value(i32::from(slot) + 2),
        output: Recorded::Value(240_000),
        split_known: Recorded::Value(split_known),
    };
    let mut rows = Vec::new();
    for slot in held_slots(at) {
        let (design, unattributed) = (240_000 * i64::from(slot + 1), 24_000 * i64::from(at.phase % 3));
        rows.push(row(slot, DockyardRepairRateRow::TOTAL, 0, value(slot == 2 && at.phase == 13, design + unattributed), !(slot == 1 && within(at, 10, 12))));
        rows.push(row(slot, DockyardRepairRateRow::DESIGN, u64::from(slot) * 10 + 1, Recorded::Value(design), true));
        rows.push(row(slot, DockyardRepairRateRow::UNATTRIBUTED, 0, Recorded::Value(unattributed), true));
    }
    rows.sort_by_key(RowCodec::key);
    rows
}

fn exiles(at: &Moment) -> Vec<CountryStabilityInputRow> {
    (0..=UNHELD)
        .map(|slot| {
            let host = match slot {
                2 => Some(object(1)),
                3 if within(at, 3, 14) => Some(object(0)),
                UNHELD if within(at, 6, 9) => Some(object(0)),
                _ => None,
            };
            let exiled = host.is_some();
            CountryStabilityInputRow {
                country: object(slot),
                exile_host: value(slot == 0 && at.phase == 17, host.map(|host| i32::try_from(host).unwrap_or(0))),
                exile_legitimacy: Recorded::Value(exiled.then_some(count(at, 1_000))),
                exile_leaders: value(slot == 3 && at.phase == 12, exiled.then_some(2)),
                exile_manpower: Recorded::Value(exiled.then_some(1_000 * (i32::from(slot) + at.phase))),
                exile_manpower_cap: Recorded::Value(exiled.then_some(50_000)),
                ..CountryStabilityInputRow::default()
            }
        })
        .collect()
}

fn stability_parts(at: &Moment) -> Vec<StabilityPartRow> {
    let mut rows = Vec::new();
    for slot in held_slots(at) {
        let part = |measure, handle, value| StabilityPartRow { country: object(slot), measure, handle, value };
        let stability = Recorded::Value(40_000 + i64::from(at.phase) * 1_000 + i64::from(slot) * 100);
        rows.push(part(StabilityPartRow::STABILITY, TOTAL_HANDLE, stability));
        rows.push(part(StabilityPartRow::STABILITY, BASE_HANDLE, stability));
        rows.push(part(StabilityPartRow::WAR_SUPPORT, TOTAL_HANDLE, Recorded::NotRecorded));
    }
    rows
}

fn deployed(at: &Moment) -> Vec<CountryDeployedManpowerRow> {
    (0..UNHELD)
        .map(|slot| CountryDeployedManpowerRow {
            slot: u32::from(slot),
            army: Recorded::Value(1_000),
            navy: Recorded::Value(500),
            navy_required: Recorded::Value(600),
            air: Recorded::Value(200),
            exile_air: value(slot == 2 && at.phase == 12, 10 * i32::from(slot) + at.phase),
        })
        .collect()
}

fn operatives(at: &Moment) -> Vec<OperativeMembershipRow> {
    use game_model::operatives::{CAPTURED, KILLED, MISSION, OPERATION};
    let member = |id: u64, owner: u8, assignment: u32, target: Recorded<Option<u32>>| OperativeMembershipRow {
        id,
        owner_country: object(owner),
        roster_country: object(owner),
        roster_kind: game_model::operatives::ACTIVE_ROSTER,
        assignment,
        experience_raw: count(at, 1_000),
        skill: Some(1 + i32::from(owner)),
        action_variant: (assignment == MISSION).then_some(2),
        ordinal: Recorded::Value(u32::try_from(id).unwrap_or(0)),
        target_country: target,
        operation: Recorded::Value((assignment == OPERATION).then_some(7)),
        name: Recorded::Value(b"generated_operative".to_vec()),
        ..OperativeMembershipRow::default()
    };
    let mut rows = vec![
        member(1, 0, MISSION, Recorded::Value(Some(object(1)))),
        member(2, 0, OPERATION, Recorded::Value(Some(object(2)))),
        member(3, 1, MISSION, Recorded::Value(None)),
        member(4, 2, if within(at, 15, 19) { KILLED } else { MISSION }, Recorded::Value(Some(object(0)))),
        member(7, 1, CAPTURED, Recorded::Value(Some(object(0)))),
        member(8, 2, MISSION, Recorded::Value(Some(object(2)))),
    ];
    if within(at, 5, 14) {
        rows.push(member(6, 1, MISSION, if at.phase >= 11 { Recorded::NotRecorded } else { Recorded::Value(Some(object(UNHELD))) }));
    }
    if within(at, 6, 9) {
        rows.push(member(5, UNHELD, MISSION, Recorded::Value(Some(object(0)))));
    }
    rows.sort_by_key(RowCodec::key);
    rows
}

const NAVAL_ROUTE: u8 = 2;
const NO_ROUTE: u8 = 0;
const IMPORT: u8 = 2;
const STATE: u32 = 9;

fn efficiencies(at: &Moment) -> Vec<RegionalConvoyEfficiencyRow> {
    let mut rows: Vec<RegionalConvoyEfficiencyRow> =
        held_slots(at).into_iter().flat_map(|slot| (1..=2u32).map(move |region| RegionalConvoyEfficiencyRow { country: object(slot), region: region + u32::from(slot), efficiency: 40_000 + 5_000 * i64::from(at.phase) })).collect();
    rows.push(RegionalConvoyEfficiencyRow { country: object(0), region: u32::MAX, efficiency: 100_000 });
    rows.push(RegionalConvoyEfficiencyRow { country: 999, region: 1, efficiency: 100_000 });
    rows.sort_by_key(RowCodec::key);
    rows
}

fn clients(at: &Moment) -> Vec<ConvoyClientRow> {
    let client = |handle: u32, owner: u8, route_other: u32, assigned: i32| ConvoyClientRow {
        handle,
        category: IMPORT,
        owner: object(owner),
        other: object(1),
        route_class: 0,
        route_country: object(owner),
        route_other,
        convoys_assigned: assigned,
        convoys_required: 4,
        efficiency_a: Recorded::Value(100_000),
        efficiency_b: Recorded::Value(100_000),
        convoys_base: Recorded::Value(4),
        ..ConvoyClientRow::default()
    };
    let mut rows = vec![client(1, 0, 7, 3), client(2, 1, 8, i32::from(within(at, 4, 15)) * 2)];
    if within(at, 16, 18) {
        rows.push(client(3, 2, 99, 1));
    }
    rows
}

fn origins(at: &Moment) -> Vec<ResourceOriginRow> {
    vec![ResourceOriginRow { ordinal: 0, state: STATE, country: object(2), list: 0, efficiency: 100_000, convoys_assigned: 1 + i32::from(at.phase % 2), convoys_required: 2, convoys_base: Recorded::Value(2), ..ResourceOriginRow::default() }]
}

fn routes(at: &Moment) -> Vec<TradeRouteRow> {
    let route = |country: u8, other: u32, kind: u8, path: Vec<u32>| TradeRouteRow { country: object(country), class: 0, other, kind, from: 1, to: 2, path, source_state: Some(1), destination_state: Some(other) };
    let mut rows = vec![route(0, 7, NAVAL_ROUTE, vec![2, 3]), route(1, 8, NAVAL_ROUTE, vec![4]), route(2, STATE, if within(at, 10, 14) { NO_ROUTE } else { NAVAL_ROUTE }, vec![5])];
    rows.sort_by_key(RowCodec::key);
    rows
}

fn settlements(at: &Moment, hour: i32) -> Vec<PeaceSettlementRow> {
    let sequence = (1u64 << 40) | u64::from(hour.unsigned_abs());
    let (view, enemy) = (object(0), object(1));
    match at.phase {
        SETTLED => vec![PeaceSettlementRow {
            sequence,
            conference: Some(u64::from(at.cycle.unsigned_abs())),
            hour: Some(hour),
            winners: vec![view, object(3)],
            losers: vec![enemy],
            actions: vec![
                SettledPeaceAction { country: view, turn: 1, ordinal: 0, taker: view, giver: enemy, state: Some(1), ..SettledPeaceAction::default() },
                SettledPeaceAction { country: view, turn: 1, ordinal: 1, taker: view, giver: enemy, form: 4, ship: Some(77), ..SettledPeaceAction::default() },
                SettledPeaceAction { country: object(3), turn: 2, ordinal: 0, taker: object(3), giver: enemy, form: 1, ..SettledPeaceAction::default() },
                SettledPeaceAction { country: object(3), turn: 2, ordinal: 1, taker: object(3), giver: enemy, form: 9, ..SettledPeaceAction::default() },
            ],
            transfers: vec![SettledPeaceTransfer { state: 1, taker: view, automatic: false }, SettledPeaceTransfer { state: 2, taker: object(3), automatic: true }],
            subjects: vec![SettledPeaceSubject { overlord: view, subject: object(UNHELD) }],
            failure: None,
            omitted: 0,
        }],
        FAILED if at.cycle % 2 == 0 => vec![PeaceSettlementRow { sequence, hour: Some(hour), winners: vec![enemy], losers: vec![object(2)], failure: Some(b"generated_failure".to_vec()), omitted: 2, ..PeaceSettlementRow::default() }],
        _ => Vec::new(),
    }
}

fn divisions(at: &Moment) -> Vec<DivisionRow> {
    let division = |n: u64, owner: u8| DivisionRow {
        id: DIVISIONS + n,
        roster_owner: object(owner),
        logical_owner: object(owner),
        template: 1,
        hit_points: 80_000,
        organisation: 60_000 + 1_000 * i64::from(at.phase),
        ..DivisionRow::default()
    };
    let mut rows = vec![division(1, 0), division(2, 1)];
    if !within(at, 15, 19) {
        rows.push(division(3, 2));
    }
    if within(at, 6, 9) {
        rows.push(division(4, UNHELD));
    }
    rows
}

fn division_history(at: &Moment) -> Vec<DivisionHistoryRow> {
    let summary = |n: u64, available: bool, amount: i32| DivisionHistoryRow {
        division: DIVISIONS + n,
        list: DivisionHistoryRow::SUMMARY,
        available: u8::from(available),
        reason: if available { Vec::new() } else { b"generated_unavailable".to_vec() },
        amount,
        ..DivisionHistoryRow::default()
    };
    let award = |n: u64, ordinal: u32| DivisionHistoryRow { division: DIVISIONS + n, list: DivisionHistoryRow::AWARDS, ordinal, medal_token: Some(1), medal_definition: Some(2), medal_enabled: 1, medal_count: 1, hour: at.origin, ..DivisionHistoryRow::default() };
    let mut rows = vec![summary(1, true, 1 + at.phase / 4), summary(2, !within(at, 10, 12), 2), summary(3, true, 3), summary(4, true, 1), award(1, 0)];
    if within(at, 5, 19) {
        rows.push(award(1, 1));
    }
    rows
}

fn handle(id: u32) -> u64 {
    u64::from(id) << 32 | 1
}

fn orders(at: &Moment) -> Vec<OrdersGroupRow> {
    let mut rows: Vec<OrdersGroupRow> = held_slots(at)
        .into_iter()
        .flat_map(|slot| {
            let country = object(slot);
            let (army, stray, group) = (ARMIES + u32::from(slot), STRAYS + u32::from(slot), ARMY_GROUPS + u32::from(slot));
            let named = value(slot == 0 && at.phase == 13, (!(slot == 1 && within(at, 10, 12))).then(|| format!("Group {slot}").into_bytes()));
            let parent = match slot {
                2 => 0,
                _ if within(at, 15, 16) => handle(group + 50),
                _ => handle(group),
            };
            [
                OrdersGroupRow { handle: handle(army), country, parent: handle(group), ..OrdersGroupRow::default() },
                OrdersGroupRow { handle: handle(stray), country, parent, ..OrdersGroupRow::default() },
                OrdersGroupRow { handle: handle(group), country, is_army_group: 1, name: named, ..OrdersGroupRow::default() },
            ]
        })
        .collect();
    rows.sort_by_key(RowCodec::key);
    rows
}

fn combat_groups(at: &Moment) -> Vec<CombatLogGroupRow> {
    let mut rows: Vec<CombatLogGroupRow> = held_slots(at)
        .into_iter()
        .flat_map(|slot| {
            let country = object(slot);
            let stray = (!within(at, 3, 5)).then_some(CombatLogGroupRow { country, group: handle(STRAYS + u32::from(slot)), ordinal: 1 });
            std::iter::once(CombatLogGroupRow { country, group: handle(ARMIES + u32::from(slot)), ordinal: 0 }).chain(stray)
        })
        .collect();
    rows.sort_by_key(RowCodec::key);
    rows
}

fn manpower(at: &Moment) -> Vec<CombatLogManpowerRow> {
    let mut rows = Vec::new();
    for slot in held_slots(at) {
        let country = object(slot);
        let losses = i32::from(slot + 1) * 100;
        for (group, ordinal, date) in [(ARMIES, 0, at.origin), (STRAYS, 0, at.origin + 2)] {
            rows.push(CombatLogManpowerRow { country, group: group + u32::from(slot), ordinal, reason: 0, date, losses_0: losses + at.phase, losses_1: losses / 10, losses_2: i32::from(slot) });
        }
        if at.phase >= 6 {
            rows.push(CombatLogManpowerRow { country, group: ARMIES + u32::from(slot), ordinal: 1, reason: 0, date: at.origin + 6, losses_0: 50, losses_1: 5, losses_2: 0 });
        }
    }
    rows.sort_by_key(RowCodec::key);
    rows
}

fn months(at: &Moment) -> Vec<CombatLogMonthRow> {
    let mut rows = Vec::new();
    for slot in held_slots(at) {
        let country = object(slot);
        for kind in 0..=ENEMY_KIND {
            let header = |group: u32, ordinal: u32, date: i32| CombatLogMonthRow { country, group: group + u32::from(slot), kind, ordinal, reason: 0, date, allow_zero: false };
            rows.push(header(ARMIES, u32::from(kind), at.origin));
            rows.push(header(STRAYS, u32::from(kind), at.origin + 1));
            if within(at, 8, 15) {
                rows.push(header(ARMIES, 10 + u32::from(kind), at.origin + 8));
            }
        }
    }
    rows.sort_by_key(RowCodec::key);
    rows
}

fn theatre_groups(at: &Moment) -> Vec<AirTheatreGroupRow> {
    let theatres = if within(at, 5, 12) { 2 } else { 1 };
    (0..theatres).map(|at| AirTheatreGroupRow { id: THEATRE_GROUPS + at, theatre: THEATRES + at, ordinal: u32::try_from(at).unwrap_or(0), name: Vec::new() }).collect()
}

fn theatre_members(at: &Moment) -> Vec<AirTheatreMemberRow> {
    let mut rows = vec![AirTheatreMemberRow { group: THEATRE_GROUPS, wing: WINGS, ordinal: 0 }, AirTheatreMemberRow { group: THEATRE_GROUPS, wing: WINGS + 1, ordinal: 1 }];
    if within(at, 5, 12) {
        rows.push(AirTheatreMemberRow { group: THEATRE_GROUPS + 1, wing: WINGS + 2, ordinal: 0 });
    }
    rows.sort_by_key(RowCodec::key);
    rows
}

fn wings(at: &Moment) -> Vec<AirWingRow> {
    let wing = |at_slot: u8, region: Option<u32>| AirWingRow { id: WINGS + u64::from(at_slot), owner: object(at_slot), mission_region: region, planes: 10, mission_mask: 1, ..AirWingRow::default() };
    vec![wing(0, Some(11 + u32::from(at.phase >= 10))), wing(1, (!within(at, 2, 4)).then_some(12)), wing(2, Some(13))]
}

const WEATHER_REGIONS: [Option<u32>; 4] = [None, Some(10), Some(10), Some(20)];

fn weather_provinces(at: &Moment) -> Vec<WeatherProvinceRow> {
    (0u32..)
        .zip(WEATHER_REGIONS)
        .map(|(id, _)| WeatherProvinceRow { id, temperature: ProvinceTemperature::historical(i64::from(id) * 300_000 - 400_000 + i64::from(at.phase) * 25_000), ..Default::default() })
        .collect()
}

fn temperature_content() -> TemperatureContentRow {
    let provinces = WEATHER_REGIONS.into_iter().map(|region| Province { active: true, neighbours: Vec::new(), region, terrain: Ok(None) }).collect();
    TemperatureContentRow { slot: 0, content: Recorded::Value(TemperatureFacts::of(&Content { provinces, ..Content::default() })) }
}
