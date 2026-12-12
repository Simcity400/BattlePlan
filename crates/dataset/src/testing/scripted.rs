use replay_data::event_feed_rows::{EventPresentation, OfferedOption};
use replay_data::rows::{
    CapitulationRow, CountryLinkRow, FactionMemberRow, FeedEventRow, LocalPlayerRow, MarketContractTermsRow, MarketEquipment, MarketEventRow, MarketPool, PeaceOutcomeRow, Recorded, RowCodec, TableId,
    TableRows, WarLendLeaseHistoryRow, WarNameRuleRow, WarOverviewCountryRow, WarOwnedRelationRow, WarParticipationRow, WarRelationGoalRow, WarRelationRow,
};

use super::{object, twin};

pub const SCRIPTED: [TableId; 13] = [
    TableId::CountryLinks,
    TableId::LocalPlayer,
    TableId::WarNameRules,
    TableId::WarRelations,
    TableId::WarOwnedRelations,
    TableId::WarRelationGoals,
    TableId::FactionMembers,
    TableId::WarOverviewCountries,
    TableId::WarParticipation,
    TableId::WarLendLeaseHistories,
    TableId::Capitulation,
    TableId::MarketEvents,
    TableId::MarketContractTerms,
];

const SLOTS: u8 = 5;
const CYCLE: i32 = 20;
const VIEW: u8 = 0;
const ENEMY: u8 = 1;
const LATE_ENEMY: u8 = 2;
const ALLY: u8 = 3;
const SELLER: u8 = 0;
const BUYER: u8 = 1;
const REQUESTER: u8 = 2;

pub(super) struct Moment {
    pub(super) phase: i32,
    pub(super) origin: i32,
    pub(super) cycle: i32,
}

pub(super) fn moment(seed: u64, hour: i32, shift: u64) -> Moment {
    let offset = i32::try_from(seed.wrapping_mul(7).wrapping_add(shift) % CYCLE as u64).unwrap_or(0);
    let shifted = hour + offset;
    let phase = shifted.rem_euclid(CYCLE);
    Moment { phase, origin: hour - phase, cycle: shifted.div_euclid(CYCLE) }
}

struct War {
    first: u8,
    second: u8,
    start: i32,
}

fn wars(at: &Moment) -> Vec<War> {
    let mut wars = Vec::new();
    let mut open = |first: u8, second: u8, from: i32, to: i32| {
        if (from..=to).contains(&at.phase) {
            wars.push(War { first, second, start: at.origin + from });
        }
    };
    open(VIEW, ENEMY, 2, 17);
    open(ALLY, ENEMY, 5, 10);
    open(LATE_ENEMY, VIEW, 11, 15);
    wars
}

fn claimed(at: &Moment) -> bool {
    (8..=13).contains(&at.phase)
}

fn grown(hour: i32, start: i32, step: i64) -> i64 {
    i64::from(hour - start + 1) * step
}

fn owned(at: &Moment) -> Vec<WarOwnedRelationRow> {
    let mut ordinals = [0u32; SLOTS as usize];
    let mut rows = Vec::new();
    for war in wars(at) {
        for owner in [war.first, war.second] {
            let ordinal = &mut ordinals[usize::from(owner)];
            let goals = u32::from(owner == VIEW && war.second == ENEMY && claimed(at));
            rows.push(WarOwnedRelationRow { owner: object(owner), ordinal: *ordinal, first_country: object(war.first), second_country: object(war.second), first_goal_count: goals, ..WarOwnedRelationRow::default() });
            *ordinal += 1;
        }
    }
    rows
}

fn fighting(at: &Moment) -> Vec<u8> {
    let mut slots: Vec<u8> = wars(at).iter().flat_map(|war| [war.first, war.second]).collect();
    slots.sort_unstable();
    slots.dedup();
    slots
}

fn members(at: &Moment) -> Vec<FactionMemberRow> {
    let mut rows = vec![FactionMemberRow { country: object(VIEW), faction: 1, ordinal: 0 }];
    let fighting = fighting(at);
    if fighting.contains(&ALLY) {
        rows.push(FactionMemberRow { country: object(ALLY), faction: 1, ordinal: 1 });
    }
    if at.phase >= 10 && fighting.contains(&ENEMY) {
        rows.push(FactionMemberRow { country: object(ENEMY), faction: 2, ordinal: 0 });
    }
    rows
}

fn agreements(at: &Moment) -> (u64, u64) {
    let first = u64::from(at.cycle.unsigned_abs()) * 2;
    (first + 1, first + 2)
}

fn events(at: &Moment, hour: i32) -> Vec<MarketEventRow> {
    let (want, sale) = agreements(at);
    let event = |kind: u8, agreement: u64, country: u8, receiver: Option<u8>| MarketEventRow {
        occurrence: u64::from(hour.unsigned_abs()),
        hour,
        agreement,
        country: object(country),
        receiver: receiver.map_or(0, object),
        kind,
        ..MarketEventRow::default()
    };
    let delivered = |amount: i64| MarketEventRow { variant: 1, amount_raw: amount, ..event(20, sale, SELLER, Some(BUYER)) };
    let mut rows = match at.phase {
        1 => vec![event(10, want, REQUESTER, None)],
        3 => vec![event(11, sale, SELLER, Some(BUYER))],
        5 | 13 => vec![delivered(100_000)],
        7 | 11 => vec![MarketEventRow { amount_raw: 50_000, ..event(21, sale, SELLER, Some(BUYER)) }],
        9 => vec![MarketEventRow { total_raw: 400_000, flags: 0x80, ..delivered(200_000) }],
        12 => vec![MarketEventRow { variant: 1, mode: 20, ordinal: 2, ..event(34, sale, SELLER, Some(BUYER)) }],
        15 => vec![MarketEventRow { flags: 0, ..event(12, want, REQUESTER, None) }],
        17 => vec![MarketEventRow { flags: 1, ..event(12, sale, SELLER, Some(BUYER)) }],
        _ => Vec::new(),
    };
    let first = u64::from(hour.unsigned_abs()) << 4;
    for (index, row) in (0u64..).zip(&mut rows) {
        row.id = first | index;
    }
    rows
}

fn terms(at: &Moment) -> Vec<MarketContractTermsRow> {
    let (want, sale) = agreements(at);
    let pool = |variant: u64, amount_raw: i64| MarketPool { items: vec![MarketEquipment { variant, amount_raw }], ..MarketPool::default() }.into();
    let mut rows = Vec::new();
    if (1..=15).contains(&at.phase) {
        rows.push(MarketContractTermsRow { country: object(REQUESTER), id: want, kind: 0, equipment: pool(2, 200_000), ..MarketContractTermsRow::default() });
    }
    if (3..=17).contains(&at.phase) {
        rows.push(MarketContractTermsRow { country: object(SELLER), id: sale, kind: 1, buyer: object(BUYER), equipment: pool(1, 500_000), ..MarketContractTermsRow::default() });
    }
    rows
}

pub fn rows(table: TableId, seed: u64, hour: i32) -> TableRows {
    let at = moment(seed, hour, 0);
    let market = moment(seed, hour, 11);
    match table {
        TableId::CountryLinks => TableRows::CountryLinks((0..SLOTS).flat_map(|slot| [object(slot), twin(slot)].map(|id| CountryLinkRow { id, canonical_slot: u32::from(slot) })).collect()),
        TableId::LocalPlayer => TableRows::LocalPlayer(vec![LocalPlayerRow { country: object(VIEW), observer_country: 0 }]),
        TableId::WarNameRules => TableRows::WarNameRules(vec![WarNameRuleRow { index: 0, prefix: b"generated_war".to_vec(), viewpoint: object(VIEW) }]),
        TableId::WarRelations => TableRows::WarRelations(
            wars(&at)
                .into_iter()
                .map(|war| WarRelationRow {
                    first_country: object(war.first),
                    second_country: object(war.second),
                    start_hour: war.start,
                    first_casualties: grown(hour, war.start, 30),
                    second_casualties: grown(hour, war.start, 20),
                    first_was_instigator: 1,
                    ..WarRelationRow::default()
                })
                .collect(),
        ),
        TableId::WarOwnedRelations => TableRows::WarOwnedRelations(owned(&at)),
        TableId::WarRelationGoals => TableRows::WarRelationGoals(if claimed(&at) {
            vec![WarRelationGoalRow { owner: object(VIEW), resolved: 1, state_count: 1, first_state: 1, ..WarRelationGoalRow::default() }]
        } else {
            Vec::new()
        }),
        TableId::FactionMembers => TableRows::FactionMembers(members(&at)),
        TableId::WarOverviewCountries => TableRows::WarOverviewCountries(
            fighting(&at).into_iter().map(|slot| WarOverviewCountryRow { country: object(slot), major: u8::from(slot < 2), divisions: 10 + i32::from(slot), factories: 5 * i32::from(slot), view_subject: 0, score_available: 1 }).collect(),
        ),
        TableId::WarParticipation => TableRows::WarParticipation(
            wars(&at)
                .into_iter()
                .flat_map(|war| {
                    [(0, war.first, war.second), (1, war.second, war.first)].map(|(direction, from, to)| WarParticipationRow {
                        war_first: object(war.first),
                        war_second: object(war.second),
                        direction,
                        first_country: object(from),
                        second_country: object(to),
                        equipment_damage: grown(hour, war.start, 100_000 * i64::from(from + 1)),
                        casualties: grown(hour, war.start, 1_000),
                        ..WarParticipationRow::default()
                    })
                })
                .collect(),
        ),
        TableId::WarLendLeaseHistories => TableRows::WarLendLeaseHistories(
            wars(&at)
                .into_iter()
                .filter(|war| war.first == ALLY)
                .map(|war| WarLendLeaseHistoryRow { country: object(ALLY), target: object(VIEW), industry_sent: grown(hour, war.start, 100_000), ..WarLendLeaseHistoryRow::default() })
                .collect(),
        ),
        TableId::Capitulation => TableRows::Capitulation(
            (0..SLOTS)
                .map(|slot| {
                    let fallen = slot == ENEMY && (13..=17).contains(&at.phase);
                    CapitulationRow { country: object(slot), capitulated: u8::from(fallen), capitulated_hour: if fallen { at.origin + 13 } else { 0 }, ..CapitulationRow::default() }
                })
                .collect(),
        ),
        TableId::MarketEvents => TableRows::MarketEvents(events(&market, hour)),
        TableId::MarketContractTerms => TableRows::MarketContractTerms(terms(&market)),
        _ => TableRows::empty(table),
    }
}

pub const ADDED: [TableId; 2] = [TableId::PeaceOutcomes, TableId::FeedEvents];

const ADDED_ORDINAL: u32 = 1000;
const FEED_GENERATION: u64 = 1 << 20;
const SCRIPT_EVENT: u8 = 8;
const NEWS_EVENT: u8 = 9;
const EVENT_OPTION: u8 = 10;
const SELECTED: u8 = 11;
const REMOVED: u8 = 12;
const CANCELLED: u8 = 13;
const TIMED_OUT: u8 = 14;
const ACTIVATED: u8 = 15;
const COMPLETED: u8 = 16;
const REENABLED: u8 = 18;
const TIMEOUT_EFFECT: u8 = 22;
const DURATION_CHANGED: u8 = 23;

pub fn added(rows: TableRows, seed: u64, hour: i32) -> TableRows {
    match rows {
        TableRows::PeaceOutcomes(mut held) => {
            held.extend(war_end_transfer(&moment(seed, hour, 0)));
            held.sort_by_key(RowCodec::key);
            TableRows::PeaceOutcomes(held)
        }
        TableRows::FeedEvents(mut held) => {
            held.extend(decision_and_event(&moment(seed, hour, 5)));
            held.sort_by_key(RowCodec::key);
            TableRows::FeedEvents(held)
        }
        rows => rows,
    }
}

fn war_end_transfer(at: &Moment) -> Vec<PeaceOutcomeRow> {
    if at.phase < 14 {
        return Vec::new();
    }
    vec![PeaceOutcomeRow {
        after_hour: at.origin + 14,
        ordinal: ADDED_ORDINAL,
        observation: PeaceOutcomeRow::UNKNOWN,
        conference: None,
        before_hour: at.origin + 13,
        change: PeaceOutcomeRow::TRANSFER,
        group: ADDED_ORDINAL,
        state: 1,
        from_slot: u32::from(ENEMY),
        from_id: object(ENEMY),
        to_slot: u32::from(VIEW),
        to_id: object(VIEW),
        victory_points: Some(5),
    }]
}

fn decision_and_event(at: &Moment) -> Vec<FeedEventRow> {
    let sequence = |phase: i32| u64::try_from(i64::from(at.origin + phase) + (1 << 32)).unwrap_or_default();
    let edge = |phase: i32, kind: u8, token: &[u8], opener: Option<i32>| FeedEventRow {
        generation: FEED_GENERATION,
        sequence: sequence(phase),
        hour: at.origin + phase,
        read_hour: at.origin + phase,
        kind,
        actor_id: Recorded::Value(object(VIEW)),
        actor_slot: Recorded::Value(u32::from(VIEW)),
        token: Recorded::Value(token.to_vec()),
        opener: opener.map(sequence),
        ..FeedEventRow::default()
    };
    let aimed = |row: FeedEventRow, slot: u8| FeedEventRow { target_id: Recorded::Value(object(slot)), target_slot: Recorded::Value(u32::from(slot)), ..row };
    let window = EventPresentation {
        option_count: 3,
        token: Recorded::Value(b"generated_event".to_vec()),
        picture: Recorded::Value(Some(b"GFX_generated_event".to_vec())),
        options: Recorded::Value(vec![OfferedOption { ordinal: Some(1), label: Some(b"Generated choice".to_vec()) }, OfferedOption { ordinal: None, label: None }]),
        shown: Some(true),
        ..EventPresentation::default()
    };
    let edges = [
        (3, FeedEventRow { dated: Some(at.origin + 1), ..edge(3, FeedEventRow::CEASED_TO_EXIST, b"", None) }),
        (4, FeedEventRow { instance: Some(1), days: Some(3), ..edge(4, SELECTED, b"generated_decision", None) }),
        (5, aimed(edge(5, NEWS_EVENT, b"generated_news", None), ALLY)),
        (6, edge(6, SCRIPT_EVENT, b"generated_event", None)),
        (7, FeedEventRow { days: Some(5), lifecycle: Some(0), ..edge(7, ACTIVATED, b"generated_mission", None) }),
        (8, FeedEventRow { option: Some(0), ..edge(8, EVENT_OPTION, b"generated_event", Some(6)) }),
        (9, FeedEventRow { instance: Some(1), ..edge(9, COMPLETED, b"generated_decision", Some(4)) }),
        (10, FeedEventRow { days: Some(2), ..edge(10, DURATION_CHANGED, b"generated_mission", Some(7)) }),
        (11, aimed(FeedEventRow { dated: Some(at.origin - 26), ..edge(11, FeedEventRow::GUARANTEE_GRANTED, b"", None) }, ALLY)),
        (12, edge(12, TIMEOUT_EFFECT, b"generated_mission", Some(7))),
        (13, FeedEventRow { lifecycle: Some(3), ..edge(13, TIMED_OUT, b"generated_mission", Some(7)) }),
        (14, aimed(FeedEventRow { country_target: Some(object(ALLY)), ..edge(14, SELECTED, b"generated_aimed", None) }, ALLY)),
        (15, edge(15, CANCELLED, b"generated_aimed", Some(14))),
        (16, edge(16, REENABLED, b"generated_aimed", Some(14))),
        (17, edge(17, REMOVED, b"generated_aimed", Some(14))),
        (18, FeedEventRow { presentation: Recorded::Value(Some(window)), ..edge(18, FeedEventRow::WINDOW_PRESENTED, b"", None) }),
    ];
    edges.into_iter().filter(|(phase, _)| *phase <= at.phase).map(|(_, row)| row).collect()
}
