use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{self, Hour, In, Input, Seed};
use dataset::handover::{self, Kept, i32_of, id_of, put_i32, put_id, put_u32};
use dataset::keyed::{Keyed, NameKey, Named};
use dataset::log::{Amendment, Birth, LogOut, Occurrence};
use dataset::rows::reason;
use dataset::stream::Dark;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Facts, Instance, Kind, Names, Shape, Stream, StreamDataset};
use game_model::battle_link::NavalBattleKey;
use replay_data::rows::{NavalCombatAirHit, NavalCombatHit, NavalCombatSideDetails, NavalResultObservationRow, TableId};
use widget_data::model::{Cell, Codec, CodecError, Reader, RowKey, Writer};
use widget_data::{Bound, Fixed, Text, TextValue, Value};

pub const COL_DATE: usize = 0;
pub(crate) const COL_BATTLE: usize = 1;
pub(crate) const COL_ATTACKER: usize = 2;
pub(crate) const COL_DEFENDER: usize = 3;
pub(crate) const COL_ATTACKER_SHIPS: usize = 4;
pub(crate) const COL_DEFENDER_SHIPS: usize = 5;
pub(crate) const COL_ATTACKER_CONVOYS: usize = 6;
pub(crate) const COL_DEFENDER_CONVOYS: usize = 7;
pub(crate) const COL_ATTACKER_SUNK: usize = 8;
pub(crate) const COL_DEFENDER_SUNK: usize = 9;
pub(crate) const COL_ATTACKER_CONVOYS_SUNK: usize = 10;
pub(crate) const COL_DEFENDER_CONVOYS_SUNK: usize = 11;
pub(crate) const COL_ATTACKER_IC: usize = 12;
pub(crate) const COL_DEFENDER_IC: usize = 13;
pub const COL_RESULT: usize = 14;
pub const COL_COUNTRY: usize = 15;
pub(crate) const COL_BATTLE_KEY: usize = 16;

pub fn battle_key(occurrence: &Occurrence) -> Option<NavalBattleKey> {
    occurrence.cells.get(COL_BATTLE_KEY)?.key().and_then(|key| NavalBattleKey::parse(key.as_str()))
}

pub(crate) const KEY_COUNTRY: &str = "country";
pub const FIXED5: u8 = 5;
pub(crate) const STATUS_ONGOING: &str = "Ongoing";
pub(crate) const STATUS_ATTACKER_WON: &str = "Attacker Won";
pub(crate) const STATUS_DEFENDER_WON: &str = "Defender Won";
pub const STATUS_ENDED: &str = "Ended";

pub(crate) const LIVE_LOSSES_BOUND: &str = "Observed losses so far: a lower bound until the battle result is recorded";
pub(crate) const LOCATION_MISSING: &str = "Battle location was not recorded";
pub(crate) const SHIPS_MISSING: &str = "Engaged ships were not recorded";
pub(crate) const CONVOYS_MISSING: &str = "Engaged convoys were not recorded";
pub(crate) const SUNK_MISSING: &str = "Ships sunk were not recorded";
pub(crate) const CONVOYS_SUNK_MISSING: &str = "Convoys sunk were not recorded";
pub(crate) const IC_MISSING: &str = "IC lost was not recorded";
const SUNK_FLAG: i64 = 0x20;

pub static BATTLES_LOG: Descriptor = Descriptor {
    name: "naval.battles-log",
    version: 5,
    title: "Naval battles",
    shape: Shape::Log,
    key: "One occurrence for every live naval combat incarnation or standalone naval battle result witnessed in the stretch, amended as losses and the final result arrive",
    columns: &[
        ColumnSpec::new("date", CellKind::Value, "The game hour the battle started, or its result hour when only the result was recorded").label("Date"),
        ColumnSpec::new("battle", CellKind::Text, "Battle sea zone (and port-strike marker when flagged) resolved from the recording's strategic regions and localisation; partial with the recorded province id and reason when unavailable").label("Battle"),
        ColumnSpec::new("attacker", CellKind::Value, "Lead attacker's canonical holder slot; empty when no attacker country was recorded on a complete roster, or not recorded with the reason").label("Attacker"),
        ColumnSpec::new("defender", CellKind::Value, "Lead defender's canonical holder slot; empty when no defender country was recorded on a complete roster, or not recorded with the reason").label("Defender"),
        ColumnSpec::new("attacker_ships", CellKind::Value, "Ships engaged on the attacker side").label("Attacker Ships"),
        ColumnSpec::new("defender_ships", CellKind::Value, "Ships engaged on the defender side").label("Defender Ships"),
        ColumnSpec::new("attacker_convoys", CellKind::Value, "Convoys engaged on the attacker side").label("Attacker Convoys"),
        ColumnSpec::new("defender_convoys", CellKind::Value, "Convoys engaged on the defender side").label("Defender Convoys"),
        ColumnSpec::new("attacker_sunk", CellKind::Value, "Attacker ships sunk (lower bound while ongoing)").label("Attacker Ships Sunk"),
        ColumnSpec::new("defender_sunk", CellKind::Value, "Defender ships sunk (lower bound while ongoing)").label("Defender Ships Sunk"),
        ColumnSpec::new("attacker_convoys_sunk", CellKind::Value, "Attacker convoys sunk (lower bound while ongoing)").label("Attacker Convoys Sunk"),
        ColumnSpec::new("defender_convoys_sunk", CellKind::Value, "Defender convoys sunk (lower bound while ongoing)").label("Defender Convoys Sunk"),
        ColumnSpec::new("attacker_ic", CellKind::Value, "Attacker IC lost from recorded sunk ship variants (fixed5, lower bound while ongoing)").label("Attacker IC Lost").decimals(FIXED5),
        ColumnSpec::new("defender_ic", CellKind::Value, "Defender IC lost from recorded sunk ship variants (fixed5, lower bound while ongoing)").label("Defender IC Lost").decimals(FIXED5),
        ColumnSpec::new("result", CellKind::Text, "Battle status: Ongoing, Attacker Won, Defender Won, or Ended (winner not recorded)").label("Result"),
        ColumnSpec::new(KEY_COUNTRY, CellKind::Value, "Every participating country's canonical holder slot known when the battle was born: the column a view filters on").indexed(),
        ColumnSpec::new("battle_key", CellKind::Text, "Canonical naval battle key identifying the recorded combat incarnation or standalone result (combat:<combat>:<first_hour> or result:<result_id>)"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "An hour whose NavalBattles or NavalResults table is not complete is marked dark and placed as a gap; a reportless convoy engagement has zero losses only when complete hit records, result sources and surviving ships with unchanged convoy kills confirm it; other unconfirmed losses remain lower bounds; missing ancillary tables withhold only the affected columns; session gaps reset open battles and emit darkness",
};

const BATTLES_AT: usize = 0;
const RESULTS_AT: usize = 1;
const COMBATS_AT: usize = 2;
const PARTICIPANTS_AT: usize = 3;
const COMBAT_SHIPS_AT: usize = 4;
const VARIANT_STATS_AT: usize = 5;
const OBSERVATIONS_AT: usize = 6;
const RESULT_COUNTRIES_AT: usize = 7;
const LINKS_AT: usize = 8;

const SHIPS_AT: usize = 9;
const SOURCES_AT: usize = 10;
const DETAILS_AT: usize = 11;

const INPUTS: [Input; 12] = [
    Input { table: TableId::NavalBattles, columns: &["first_hour", "attacker_sunk", "defender_sunk", "attacker_convoys_sunk", "defender_convoys_sunk"], keyed: false },
    Input { table: TableId::NavalResults, columns: &["province", "result_hour", "flag_a", "winning_side"], keyed: false },
    Input { table: TableId::NavalCombats, columns: &["province"], keyed: true },
    Input { table: TableId::NavalCombatParticipants, columns: &["ship", "owner", "state"], keyed: false },
    Input { table: TableId::NavalCombatShips, columns: &["variant", "air_hits", "naval_hits"], keyed: true },
    Input { table: TableId::VariantStats, columns: &["values[9]"], keyed: true },
    Input {
        table: TableId::NavalResultObservations,
        columns: &[
            "refusal",
            "combat",
            "first_hour",
            "attacker_ships",
            "attacker_convoys",
            "attacker_sunk",
            "attacker_convoys_sunk",
            "defender_ships",
            "defender_convoys",
            "defender_sunk",
            "defender_convoys_sunk",
        ],
        keyed: true,
    },
    Input { table: TableId::NavalResultCountries, columns: &["ordinal"], keyed: false },
    fold::LINKS,
    Input { table: TableId::Ships, columns: &["strength", "sunk_convoys"], keyed: true },
    Input { table: TableId::NavalResultSources, columns: &["combat"], keyed: false },
    Input { table: TableId::NavalCombatDetails, columns: &["sides"], keyed: true },
];

pub static DATASET: StreamDataset = StreamDataset {
    descriptor: &BATTLES_LOG,
    inputs: &INPUTS,
    kind: Kind::Log,
    seed: Seed::BranchStart,
    open,
    stored: dataset::Stored::Form(dataset::form::Form::new(dataset::form::Shape::Log, dataset::form::Carry::None, dataset::form::Served::Hours).display(&["battle"])),
};

fn open(_: &Instance, facts: &Facts) -> Box<dyn Stream> {
    Box::new(BattlesFold::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions)))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Status {
    Ongoing,
    AttackerWon,
    DefenderWon,
    Ended,
    NoLoss,
}

impl Status {
    fn label(self) -> &'static str {
        match self {
            Status::Ongoing => STATUS_ONGOING,
            Status::AttackerWon => STATUS_ATTACKER_WON,
            Status::DefenderWon => STATUS_DEFENDER_WON,
            Status::Ended | Status::NoLoss => STATUS_ENDED,
        }
    }
}

struct Fields {
    battle_first_hour: usize,
    battle_atk_sunk: usize,
    battle_def_sunk: usize,
    battle_atk_conv_sunk: usize,
    battle_def_conv_sunk: usize,
    res_province: usize,
    res_hour: usize,
    res_flag_a: usize,
    res_winner: usize,
    combat_province: usize,
    part_ship: usize,
    part_owner: usize,
    part_state: usize,
    cship_variant: usize,
    air_hits: usize,
    naval_hits: usize,
    sides: usize,
    strength: usize,
    sunk_convoys: usize,
    source_combat: usize,
    vstat_ic: usize,
    obs_refusal: usize,
    obs_combat: usize,
    obs_first_hour: usize,
    obs_atk_ships: usize,
    obs_atk_convoys: usize,
    obs_atk_sunk: usize,
    obs_atk_conv_sunk: usize,
    obs_def_ships: usize,
    obs_def_convoys: usize,
    obs_def_sunk: usize,
    obs_def_conv_sunk: usize,
    rc_ordinal: usize,
    link_slot: usize,
}

impl Fields {
    fn new() -> Self {
        Self {
            battle_first_hour: fold::column(TableId::NavalBattles, "first_hour"),
            battle_atk_sunk: fold::column(TableId::NavalBattles, "attacker_sunk"),
            battle_def_sunk: fold::column(TableId::NavalBattles, "defender_sunk"),
            battle_atk_conv_sunk: fold::column(TableId::NavalBattles, "attacker_convoys_sunk"),
            battle_def_conv_sunk: fold::column(TableId::NavalBattles, "defender_convoys_sunk"),
            res_province: fold::column(TableId::NavalResults, "province"),
            res_hour: fold::column(TableId::NavalResults, "result_hour"),
            res_flag_a: fold::column(TableId::NavalResults, "flag_a"),
            res_winner: fold::column(TableId::NavalResults, "winning_side"),
            combat_province: fold::column(TableId::NavalCombats, "province"),
            part_ship: fold::column(TableId::NavalCombatParticipants, "ship"),
            part_owner: fold::column(TableId::NavalCombatParticipants, "owner"),
            part_state: fold::column(TableId::NavalCombatParticipants, "state"),
            cship_variant: fold::column(TableId::NavalCombatShips, "variant"),
            air_hits: fold::column(TableId::NavalCombatShips, "air_hits"),
            naval_hits: fold::column(TableId::NavalCombatShips, "naval_hits"),
            sides: fold::column(TableId::NavalCombatDetails, "sides"),
            strength: fold::column(TableId::Ships, "strength"),
            sunk_convoys: fold::column(TableId::Ships, "sunk_convoys"),
            source_combat: fold::column(TableId::NavalResultSources, "combat"),
            vstat_ic: fold::column(TableId::VariantStats, "values[9]"),
            obs_refusal: fold::column(TableId::NavalResultObservations, "refusal"),
            obs_combat: fold::column(TableId::NavalResultObservations, "combat"),
            obs_first_hour: fold::column(TableId::NavalResultObservations, "first_hour"),
            obs_atk_ships: fold::column(TableId::NavalResultObservations, "attacker_ships"),
            obs_atk_convoys: fold::column(TableId::NavalResultObservations, "attacker_convoys"),
            obs_atk_sunk: fold::column(TableId::NavalResultObservations, "attacker_sunk"),
            obs_atk_conv_sunk: fold::column(TableId::NavalResultObservations, "attacker_convoys_sunk"),
            obs_def_ships: fold::column(TableId::NavalResultObservations, "defender_ships"),
            obs_def_convoys: fold::column(TableId::NavalResultObservations, "defender_convoys"),
            obs_def_sunk: fold::column(TableId::NavalResultObservations, "defender_sunk"),
            obs_def_conv_sunk: fold::column(TableId::NavalResultObservations, "defender_convoys_sunk"),
            rc_ordinal: fold::column(TableId::NavalResultCountries, "ordinal"),
            link_slot: fold::column(TableId::CountryLinks, "canonical_slot"),
        }
    }
}

fn known_text(s: &str) -> Cell {
    Cell::Text(TextValue::Known(Text::new(s).expect("fixed non-empty text")))
}

fn count_cell(value: Option<u32>, lower_bound: bool, missing: &str) -> Cell {
    Cell::Value(match value {
        Some(n) if lower_bound => Value::partial(Fixed::integer(i128::from(n)), reason(LIVE_LOSSES_BOUND), Bound::AtLeast),
        Some(n) => Value::known(Fixed::integer(i128::from(n))),
        None => Value::NotRecorded(reason(missing)),
    })
}

fn ic_cell(value: Option<i64>, lower_bound: bool) -> Cell {
    Cell::Value(match value.and_then(|raw| Fixed::from_i64(raw, FIXED5).ok()) {
        Some(fixed) if lower_bound => Value::partial(fixed, reason(LIVE_LOSSES_BOUND), Bound::AtLeast),
        Some(fixed) => Value::known(fixed),
        None => Value::NotRecorded(reason(IC_MISSING)),
    })
}

const NO_LOCATION: u8 = 0;

fn location_key(province: Option<u32>, port_strike: bool) -> NameKey {
    NameKey::List(vec![province.map_or(NameKey::Code(NO_LOCATION), |province| NameKey::Id(u64::from(province))), NameKey::Code(u8::from(port_strike))])
}

pub fn named(facts: &Facts, _: &str, key: Option<&NameKey>, _: i32) -> Option<Named> {
    let [province, NameKey::Code(port_strike)] = key?.list() else { return None };
    let province = match province {
        NameKey::Code(NO_LOCATION) => None,
        NameKey::Id(province) => Some(u32::try_from(*province).ok()?),
        _ => return None,
    };
    Some(Named::Cells(vec![battle_text(province, *port_strike != 0, &facts.names, &facts.definitions)]))
}

fn battle_text(province: Option<u32>, port_strike: bool, names: &Names, definitions: &Definitions) -> Cell {
    let Some(province) = province.filter(|&p| p != 0) else {
        return Cell::Text(TextValue::NotRecorded(reason(LOCATION_MISSING)));
    };
    match dataset::definitions::province_region_name(province, names, definitions) {
        Ok(region) => {
            let label = if port_strike { format!("Port strike · {region}") } else { region };
            match Text::new(label) {
                Ok(text) => Cell::Text(TextValue::Known(text)),
                Err(_) => Cell::Text(TextValue::NotRecorded(reason(LOCATION_MISSING))),
            }
        }
        Err(why) => {
            let label = if port_strike { format!("Port strike · Sea zone {province}") } else { format!("Sea zone {province}") };
            Cell::Text(TextValue::Partial {
                text: Text::new(label).expect("province label non-empty"),
                reason: reason(&why),
                bound: Bound::Partial,
            })
        }
    }
}

fn side_cell(countries: &[u32], missing: &Option<String>) -> Cell {
    if let Some(&lead) = countries.first() {
        return Cell::Int(i64::from(lead));
    }
    match missing {
        Some(why) => Cell::Text(TextValue::NotRecorded(reason(why))),
        None => Cell::Empty,
    }
}

pub(crate) fn compute_ic(lost: &BTreeMap<u128, Option<i64>>, sunk: [Option<u32>; 2]) -> [Option<i64>; 2] {
    std::array::from_fn(|side| {
        let (count, sum) = lost
            .iter()
            .filter(|(key, _)| ((*key >> 32) & 1) as usize == side)
            .fold((0_u32, Some(0_i128)), |(count, sum), (_, cost)| {
                (count + 1, sum.zip(*cost).map(|(sum, cost)| sum + i128::from(cost)))
            });
        (sunk[side] == Some(count)).then_some(sum).flatten().and_then(|sum| i64::try_from(sum).ok())
    })
}

#[derive(Clone, PartialEq)]
struct BattleState {
    key: NavalBattleKey,
    born: i32,
    date: i32,
    province: Option<u32>,
    port_strike: bool,
    countries: [Vec<u32>; 2],
    countries_missing: [Option<String>; 2],
    ships: [Option<u32>; 2],
    convoys: [Option<u32>; 2],
    sunk: [Option<u32>; 2],
    convoys_sunk: [Option<u32>; 2],
    lost_members: BTreeMap<u128, Option<i64>>,
    ic: [Option<i64>; 2],
    status: Status,
    result_id: Option<u64>,
    last_digest: Option<[u8; 16]>,
}

fn battle_digest(cells: &[Cell], named: &NameKey) -> [u8; 16] {
    let mut w = Writer::default();
    w.list(cells, |w, cell| cell.encode(w));
    named.put(&mut w);
    dataset::digest16(&w.bytes)
}

impl BattleState {
    fn cells(&self, names: &Names, definitions: &Definitions) -> Vec<Cell> {
        let lower_bound = self.result_id.is_none() && self.status != Status::NoLoss;
        vec![
            Cell::Int(i64::from(self.date)),
            battle_text(self.province, self.port_strike, names, definitions),
            side_cell(&self.countries[0], &self.countries_missing[0]),
            side_cell(&self.countries[1], &self.countries_missing[1]),
            count_cell(self.ships[0], false, SHIPS_MISSING),
            count_cell(self.ships[1], false, SHIPS_MISSING),
            count_cell(self.convoys[0], false, CONVOYS_MISSING),
            count_cell(self.convoys[1], false, CONVOYS_MISSING),
            count_cell(self.sunk[0], lower_bound, SUNK_MISSING),
            count_cell(self.sunk[1], lower_bound, SUNK_MISSING),
            count_cell(self.convoys_sunk[0], lower_bound, CONVOYS_SUNK_MISSING),
            count_cell(self.convoys_sunk[1], lower_bound, CONVOYS_SUNK_MISSING),
            ic_cell(self.ic[0], lower_bound),
            ic_cell(self.ic[1], lower_bound),
            known_text(self.status.label()),
            Cell::Empty,
            Cell::Key(RowKey::new(self.key.encode())),
        ]
    }

    fn country_index(&self) -> Vec<(u8, u64)> {
        let mut slots = BTreeSet::new();
        for side in &self.countries {
            for &slot in side {
                slots.insert(u64::from(slot));
            }
        }
        slots.into_iter().map(|slot| (COL_COUNTRY as u8, slot)).collect()
    }
}

const SCALARS: u8 = handover::OWN;
const LIVE_IDS: u8 = handover::OWN + 1;
const RESULT_IDS: u8 = handover::OWN + 2;
const BATTLES: u8 = handover::OWN + 3;
const ACTIVE_LIVE: u8 = handover::OWN + 4;

pub(crate) fn u32_read(r: &mut Reader<'_>) -> Result<u32, CodecError> {
    u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)
}

fn put_pair(w: &mut Writer, pair: &[Option<u32>; 2]) {
    w.opt(&pair[0], put_u32);
    w.opt(&pair[1], put_u32);
}

fn pair_of(r: &mut Reader<'_>) -> Result<[Option<u32>; 2], CodecError> {
    Ok([r.opt(u32_read)?, r.opt(u32_read)?])
}

#[derive(Clone, PartialEq)]
struct LiveRoster {
    hour: i32,
    ships: Vec<(u64, i64)>,
    convoy_only: bool,
}

fn put_roster(roster: &LiveRoster, w: &mut Writer) {
    put_i32(w, &roster.hour);
    w.bool(roster.convoy_only);
    w.list(&roster.ships, |w, (ship, sunk)| {
        w.u64(*ship);
        w.i64(*sunk);
    });
}

fn roster_of(r: &mut Reader<'_>) -> Result<LiveRoster, CodecError> {
    Ok(LiveRoster { hour: i32_of(r)?, convoy_only: r.bool()?, ships: r.list(|r| Ok((r.u64()?, r.i64()?)))? })
}

fn nonfatal(hit: &NavalCombatHit) -> bool {
    hit.convoy == 1 && hit.last_hit == 0
}

impl Fields {
    fn roster(&self, at: &Hour<'_>, combat: u64, parts: &[(u128, u32)]) -> LiveRoster {
        let participants = at.input(PARTICIPANTS_AT);
        let members = at.input(COMBAT_SHIPS_AT);
        let ships = at.input(SHIPS_AT);
        let details = at.input(DETAILS_AT);
        let mut roster = LiveRoster { hour: at.hour, ships: Vec::new(), convoy_only: false };
        let mut clear = members.complete();
        let mut convoy = false;
        for &(key, slot) in parts {
            clear = clear && participants.number(self.part_state, slot).is_some_and(|v| v & SUNK_FLAG == 0)
                && self.convoy_hits_only(&members, key) == Some(true);
            let ship = participants.number(self.part_ship, slot);
            if ship == Some(0) {
                convoy = true;
                continue;
            }
            let Some((ship, count)) = ship.and_then(|id| self.ship_counter(&ships, id as u64).map(|count| (id as u64, count))) else {
                roster.ships.clear();
                return roster;
            };
            roster.ships.push((ship, count));
        }
        roster.convoy_only = convoy && clear && details.complete() && self.air_attacks_clear(&details, combat) == Some(true);
        roster
    }

    fn ship_counter(&self, ships: &In<'_>, ship: u64) -> Option<i64> {
        if !ships.complete() {
            return None;
        }
        let slot = ships.find(u128::from(ship))?;
        if ships.number(self.strength, slot)? <= 0 {
            return None;
        }
        ships.number(self.sunk_convoys, slot).filter(|count| *count >= 0)
    }

    fn convoy_hits_only(&self, members: &In<'_>, key: u128) -> Option<bool> {
        let slot = members.find(key)?;
        let air = members.opaque::<[Vec<NavalCombatAirHit>; 2]>(self.air_hits, slot)?.ok()?;
        let hits = members.opaque::<Vec<NavalCombatHit>>(self.naval_hits, slot)?.ok()?;
        Some(air.iter().all(Vec::is_empty) && hits.iter().all(nonfatal))
    }

    fn air_attacks_clear(&self, details: &In<'_>, combat: u64) -> Option<bool> {
        let slot = details.find(u128::from(combat))?;
        let sides = details.opaque::<[NavalCombatSideDetails; 2]>(self.sides, slot)?.ok()?;
        Some(sides.iter().flat_map(|side| &side.planes).all(|plane| plane.naval_hits.iter().all(nonfatal)))
    }
}

impl LiveRoster {
    fn survived(&self, at: &Hour<'_>, fields: &Fields, combat: u64) -> bool {
        if !self.convoy_only || self.hour.checked_add(1) != Some(at.hour) || self.ships.is_empty() {
            return false;
        }
        let sources = at.input(SOURCES_AT);
        let ships = at.input(SHIPS_AT);
        sources.complete()
            && sources.rows().iter().all(|&(row, _)| sources.number(fields.source_combat, row).is_some_and(|id| id as u64 != combat))
            && self.ships.iter().all(|&(ship, sunk)| fields.ship_counter(&ships, ship) == Some(sunk))
    }
}

fn put_battle(state: &BattleState, w: &mut Writer) {
    match state.key {
        NavalBattleKey::Live { combat, first_hour } => {
            w.u8(0);
            w.u64(combat);
            put_i32(w, &first_hour);
        }
        NavalBattleKey::Result { id } => {
            w.u8(1);
            w.u64(id);
        }
    }
    put_i32(w, &state.born);
    put_i32(w, &state.date);
    w.opt(&state.province, put_u32);
    w.bool(state.port_strike);
    for side in [0, 1] {
        w.list(&state.countries[side], put_u32);
        w.opt(&state.countries_missing[side], |w, why| w.str(why));
    }
    put_pair(w, &state.ships);
    put_pair(w, &state.convoys);
    put_pair(w, &state.sunk);
    put_pair(w, &state.convoys_sunk);
    w.usize(state.lost_members.len());
    for (member, cost) in &state.lost_members {
        w.uv(*member);
        w.opt(cost, |w, cost| w.i64(*cost));
    }
    w.opt(&state.ic[0], |w, ic| w.i64(*ic));
    w.opt(&state.ic[1], |w, ic| w.i64(*ic));
    w.u8(match state.status {
        Status::Ongoing => 0,
        Status::AttackerWon => 1,
        Status::DefenderWon => 2,
        Status::Ended => 3,
        Status::NoLoss => 4,
    });
    w.opt(&state.result_id, |w, id| w.u64(*id));
    match &state.last_digest {
        None => w.u8(0),
        Some(digest) => {
            w.u8(2);
            w.bytes.extend_from_slice(digest);
        }
    }
}

fn battle_of(r: &mut Reader<'_>) -> Result<BattleState, CodecError> {
    let key = match r.u8()? {
        0 => NavalBattleKey::Live { combat: r.u64()?, first_hour: i32_of(r)? },
        1 => NavalBattleKey::Result { id: r.u64()? },
        tag => return Err(CodecError::BadTag(tag)),
    };
    let born = i32_of(r)?;
    let date = i32_of(r)?;
    let province = r.opt(u32_read)?;
    let port_strike = r.bool()?;
    let mut countries = [Vec::new(), Vec::new()];
    let mut countries_missing = [None, None];
    for side in [0, 1] {
        countries[side] = r.list(u32_read)?;
        countries_missing[side] = r.opt(|r| Ok(r.str()?.to_string()))?;
    }
    let ships = pair_of(r)?;
    let convoys = pair_of(r)?;
    let sunk = pair_of(r)?;
    let convoys_sunk = pair_of(r)?;
    let lost_members = r.list(|r| Ok((r.uv()?, r.opt(|r| r.i64())?)))?.into_iter().collect();
    let ic = [r.opt(|r| r.i64())?, r.opt(|r| r.i64())?];
    let status = match r.u8()? {
        0 => Status::Ongoing,
        1 => Status::AttackerWon,
        2 => Status::DefenderWon,
        3 => Status::Ended,
        4 => Status::NoLoss,
        tag => return Err(CodecError::BadTag(tag)),
    };
    let result_id = r.opt(|r| r.u64())?;
    let last_digest = match r.u8()? {
        0 => {
            let _ = r.opt(NameKey::take)?;
            None
        }
        1 => {
            let cells = r.list(Cell::decode)?;
            let named = r.opt(NameKey::take)?;
            named.map(|n| battle_digest(&cells, &n))
        }
        2 => {
            let mut digest = [0u8; 16];
            for slot in &mut digest {
                *slot = r.u8()?;
            }
            Some(digest)
        }
        tag => return Err(CodecError::BadTag(tag)),
    };
    Ok(BattleState {
        key,
        born,
        date,
        province,
        port_strike,
        countries,
        countries_missing,
        ships,
        convoys,
        sunk,
        convoys_sunk,
        lost_members,
        ic,
        status,
        result_id,
        last_digest,
    })
}

struct BattlesFold {
    out: LogOut,
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    fields: Fields,
    next_id: u64,
    live_ids: Kept<(u64, i32), u64>,
    result_ids: Kept<u64, u64>,
    battles: Kept<u64, BattleState>,
    active_live: Kept<(u64, i32), LiveRoster>,
    told: handover::Scalars,
    keyed: Keyed,
    following: bool,
}

impl BattlesFold {
    fn new(names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        Self {
            out: LogOut::new(&BATTLES_LOG),
            names,
            definitions,
            fields: Fields::new(),
            next_id: 0,
            following: false,
            live_ids: Kept::new(),
            result_ids: Kept::new(),
            battles: Kept::new(),
            active_live: Kept::new(),
            told: handover::Scalars::default(),
            keyed: Keyed::default(),
        }
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| w.u64(self.next_id))
    }

    fn settle_kept(&mut self) {
        self.live_ids.settle();
        self.result_ids.settle();
        self.battles.settle();
        self.active_live.settle();
    }

    fn reset(&mut self) {
        self.live_ids.clear();
        self.result_ids.clear();
        self.battles.clear();
        self.active_live.clear();
        self.following = false;
    }

    fn resume(&mut self, key: (u64, i32), province: Option<u32>, roster: &LiveRoster) {
        let Some(old) = self.active_live.iter().find_map(|(&old, previous)| {
            (old.0 == key.0 && previous.hour.checked_add(1) == Some(roster.hour) && previous.ships == roster.ships).then_some(old)
        }) else { return };
        let Some(&id) = self.live_ids.get(&old) else { return };
        let Some(state) = self.battles.get_mut(&id) else { return };
        if state.status == Status::Ongoing && state.province == province {
            self.active_live.remove(&old);
            self.live_ids.insert(key, id);
            state.key = NavalBattleKey::Live { combat: key.0, first_hour: key.1 };
        }
    }

    fn resolve_slot(&self, links: &In<'_>, raw: u32) -> Result<u32, String> {
        if !links.complete() {
            return Err(links.refusal().to_string());
        }
        let Some(row_slot) = links.find(u128::from(raw)) else {
            return Err("This owner's country is not known".to_owned());
        };
        links
            .number(self.fields.link_slot, row_slot)
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(|| "This owner's country is not known".to_owned())
    }

    fn lookup_ic(&self, combat_ships: &In<'_>, variant_stats: &In<'_>, member_key: u128) -> Option<i64> {
        if !combat_ships.complete() || !variant_stats.complete() {
            return None;
        }
        let ship_slot = combat_ships.find(member_key)?;
        let variant = combat_ships.number(self.fields.cship_variant, ship_slot).and_then(|v| u64::try_from(v).ok())?;
        if variant == 0 {
            return None;
        }
        let stat_slot = variant_stats.find(u128::from(variant))?;
        variant_stats.number(self.fields.vstat_ic, stat_slot)
    }

    fn publish_battle(&mut self, id: u64) {
        let Some(state) = self.battles.get(&id) else { return };
        let cells = state.cells(&self.names, &self.definitions);
        let named = location_key(state.province, state.port_strike);
        let digest = battle_digest(&cells, &named);
        if state.last_digest == Some(digest) {
            return;
        }
        let Some(state) = self.battles.get_mut(&id) else { return };
        let is_new = state.last_digest.is_none();
        state.last_digest = Some(digest);
        self.keyed.set(&RowKey::new(id.to_string()), named);
        if is_new {
            let index = state.country_index();
            self.out.born(Birth { id, index, cells, children: Vec::new() });
        } else {
            self.out.amend(Amendment { index: Vec::new(), born: state.born, id, cells, children: Vec::new() });
        }
    }
}

pub(crate) fn push_unique(list: &mut Vec<u32>, slot: u32) {
    if !list.contains(&slot) {
        list.push(slot);
    }
}

pub(crate) fn u32_of(table: &In<'_>, col: usize, slot: u32) -> Option<u32> {
    table.number(col, slot).and_then(|v| u32::try_from(v).ok())
}

impl Stream for BattlesFold {
    fn joined(&mut self, seam: dataset::fold::Seam) {
        self.out.joined(seam);
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
    }

    fn hour(&mut self, at: &Hour<'_>) {
        self.keyed.clear();
        self.out.begin(at.hour);
        let battles_in = at.input(BATTLES_AT);
        let results_in = at.input(RESULTS_AT);
        if !battles_in.complete() || !results_in.complete() {
            let why = if !battles_in.complete() {
                battles_in.refused("Naval battles are")
            } else {
                results_in.refused("Naval results are")
            };
            self.out.dark(Dark::Blind(Arc::from(why)));
            self.following = false;
            return;
        }
        self.out.lit();

        let combats_in = at.input(COMBATS_AT);
        let participants_in = at.input(PARTICIPANTS_AT);
        let combat_ships_in = at.input(COMBAT_SHIPS_AT);
        let variant_stats_in = at.input(VARIANT_STATS_AT);
        let observations_in = at.input(OBSERVATIONS_AT);
        let res_countries_in = at.input(RESULT_COUNTRIES_AT);
        let links_in = at.input(LINKS_AT);

        let mut parts_by_combat: HashMap<u64, Vec<(u128, u32)>> = HashMap::new();
        if participants_in.complete() {
            let mut rows = participants_in.rows();
            rows.sort_unstable_by_key(|&(_, key)| key);
            for (row_slot, key) in rows {
                let combat = (key >> 33) as u64;
                parts_by_combat.entry(combat).or_default().push((key, row_slot));
            }
        }

        let mut current_live = BTreeSet::new();
        let mut live_rows = battles_in.rows();
        live_rows.sort_unstable_by_key(|&(_, key)| key);
        let mut touched_ids = BTreeSet::new();

        for (row_slot, key) in live_rows {
            let combat = key as u64;
            let Some(first_hour) = battles_in.number(self.fields.battle_first_hour, row_slot).and_then(|v| i32::try_from(v).ok()) else {
                continue;
            };
            let live_key = (combat, first_hour);
            current_live.insert(live_key);

            let province = if combats_in.complete() {
                combats_in.find(u128::from(combat)).and_then(|s| u32_of(&combats_in, self.fields.combat_province, s))
            } else {
                None
            };
            let parts = parts_by_combat.get(&combat).map_or(&[][..], Vec::as_slice);
            let roster = self.fields.roster(at, combat, parts);
            if at.fresh && first_hour == at.hour && province.is_some() && !roster.ships.is_empty() {
                self.resume(live_key, province, &roster);
            }
            self.active_live.insert(live_key, roster);

            let id = match self.live_ids.get(&live_key).copied() {
                Some(id) => id,
                None => {
                    let id = self.next_id;
                    self.next_id += 1;
                    self.live_ids.insert(live_key, id);
                    self.battles.insert(
                        id,
                        BattleState {
                            key: NavalBattleKey::Live { combat, first_hour },
                            born: at.hour,
                            date: first_hour,
                            province: None,
                            port_strike: false,
                            countries: [Vec::new(), Vec::new()],
                            countries_missing: [None, None],
                            ships: [None, None],
                            convoys: [None, None],
                            sunk: [None, None],
                            convoys_sunk: [None, None],
                            lost_members: BTreeMap::new(),
                            ic: [None, None],
                            status: Status::Ongoing,
                            result_id: None,
                            last_digest: None,
                        },
                    );
                    id
                }
            };

            if self.battles.get(&id).is_some_and(|b| b.result_id.is_some()) {
                continue;
            }

            let sunk = [
                u32_of(&battles_in, self.fields.battle_atk_sunk, row_slot),
                u32_of(&battles_in, self.fields.battle_def_sunk, row_slot),
            ];
            let convoys_sunk = [
                u32_of(&battles_in, self.fields.battle_atk_conv_sunk, row_slot),
                u32_of(&battles_in, self.fields.battle_def_conv_sunk, row_slot),
            ];

            let (ships, convoys, countries, countries_missing, newly_sunk) = if participants_in.complete() {
                let mut ships = [Some(0_u32); 2];
                let mut convoys = [Some(0_u32); 2];
                let mut countries = [Vec::new(), Vec::new()];
                let mut missing = [None, None];
                let mut sunk_costs = Vec::new();
                if let Some(roster) = parts_by_combat.get(&combat) {
                    for &(member_key, p_slot) in roster {
                        let side = ((member_key >> 32) & 1) as usize;
                        match participants_in.number(self.fields.part_ship, p_slot) {
                            Some(0) => {
                                if let Some(n) = &mut convoys[side] {
                                    *n += 1;
                                }
                            }
                            Some(_) => {
                                if let Some(n) = &mut ships[side] {
                                    *n += 1;
                                }
                                if participants_in.number(self.fields.part_state, p_slot).is_some_and(|st| st & SUNK_FLAG != 0) {
                                    sunk_costs.push((member_key, self.lookup_ic(&combat_ships_in, &variant_stats_in, member_key)));
                                }
                            }
                            None => {
                                ships[side] = None;
                                convoys[side] = None;
                            }
                        }
                        match u32_of(&participants_in, self.fields.part_owner, p_slot) {
                            Some(owner) => match self.resolve_slot(&links_in, owner) {
                                Ok(slot) => push_unique(&mut countries[side], slot),
                                Err(why) => {
                                    if missing[side].is_none() {
                                        missing[side] = Some(why);
                                    }
                                }
                            },
                            None => {
                                if missing[side].is_none() {
                                    missing[side] = Some("Participant owner was not recorded".to_owned());
                                }
                            }
                        }
                    }
                }
                (ships, convoys, countries, missing, sunk_costs)
            } else {
                let why = participants_in.refusal().to_string();
                ([None, None], [None, None], [Vec::new(), Vec::new()], [Some(why.clone()), Some(why)], Vec::new())
            };

            let alters = self.battles.get(&id).is_some_and(|state| {
                let new_member = newly_sunk.iter().any(|(member_key, _)| !state.lost_members.contains_key(member_key));
                let side_alters = |side: usize| {
                    (!countries[side].is_empty() || state.countries[side].is_empty())
                        && (state.countries[side] != countries[side] || state.countries_missing[side] != countries_missing[side])
                };
                (province.is_some() && state.province != province)
                    || state.ships != ships
                    || state.convoys != convoys
                    || state.sunk != sunk
                    || state.convoys_sunk != convoys_sunk
                    || side_alters(0)
                    || side_alters(1)
                    || new_member
                    || state.ic != compute_ic(&state.lost_members, sunk)
                    || state.status != Status::Ongoing
            });
            if self.battles.contains_key(&id) {
                touched_ids.insert(id);
            }
            if alters && let Some(state) = self.battles.get_mut(&id) {
                if province.is_some() {
                    state.province = province;
                }
                state.ships = ships;
                state.convoys = convoys;
                state.sunk = sunk;
                state.convoys_sunk = convoys_sunk;
                for (side, (side_countries, side_missing)) in countries.into_iter().zip(countries_missing).enumerate() {
                    if !side_countries.is_empty() || state.countries[side].is_empty() {
                        state.countries[side] = side_countries;
                        state.countries_missing[side] = side_missing;
                    }
                }
                for (member_key, cost) in newly_sunk {
                    state.lost_members.entry(member_key).or_insert(cost);
                }
                state.ic = compute_ic(&state.lost_members, state.sunk);
                state.status = Status::Ongoing;
            }
        }

        let ended_live: Vec<(u64, i32)> = self.active_live.keys().filter(|live_key| !current_live.contains(*live_key)).copied().collect();
        for live_key in ended_live {
            if let Some(&id) = self.live_ids.get(&live_key)
                && self.battles.get(&id).is_some_and(|state| state.status == Status::Ongoing && state.result_id.is_none())
                && let Some(state) = self.battles.get_mut(&id)
            {
                let confirmed = state.sunk == [Some(0); 2] && state.convoys_sunk == [Some(0); 2] && state.lost_members.is_empty()
                    && combats_in.complete() && combats_in.find(u128::from(live_key.0)).is_none()
                    && self.active_live.get(&live_key).is_some_and(|roster| roster.survived(at, &self.fields, live_key.0));
                state.status = if confirmed { Status::NoLoss } else { Status::Ended };
                touched_ids.insert(id);
            }
            self.active_live.remove(&live_key);
        }

        let results_moved = !std::mem::replace(&mut self.following, true) || at.fresh || [&results_in, &observations_in, &res_countries_in, &links_in].into_iter().any(|input| !input.quiet() || input.moved);
        let mut rc_by_result: HashMap<u64, Vec<(u8, u32, u32)>> = HashMap::new();
        if results_moved && res_countries_in.complete() {
            for (r_slot, key) in res_countries_in.rows() {
                let result = (key >> 40) as u64;
                let list = (key >> 32) as u8;
                let country = key as u32;
                let ordinal = u32_of(&res_countries_in, self.fields.rc_ordinal, r_slot).unwrap_or(u32::MAX);
                rc_by_result.entry(result).or_default().push((list, ordinal, country));
            }
            for list in rc_by_result.values_mut() {
                list.sort_unstable_by_key(|&(side, ord, raw)| (side, ord, raw));
            }
        }

        let mut result_rows = if results_moved { results_in.rows() } else { Vec::new() };
        result_rows.sort_unstable_by_key(|&(_, key)| key);
        if results_moved {
            self.result_ids.retain(|id, _| result_rows.binary_search_by_key(&u128::from(*id), |&(_, key)| key).is_ok());
        }
        for (r_slot, key) in result_rows {
            let result_id = key as u64;
            let Some(result_hour) = results_in.number(self.fields.res_hour, r_slot).and_then(|v| i32::try_from(v).ok()) else {
                continue;
            };
            let province = u32_of(&results_in, self.fields.res_province, r_slot);
            let port_strike = results_in.number(self.fields.res_flag_a, r_slot).is_some_and(|f| f != 0);
            let status = match results_in.number(self.fields.res_winner, r_slot) {
                Some(1) => Status::AttackerWon,
                Some(2) => Status::DefenderWon,
                _ => Status::Ended,
            };

            let obs_slot = if observations_in.complete() {
                observations_in.find(u128::from(result_id)).filter(|&s| {
                    observations_in.number(self.fields.obs_refusal, s) == Some(i64::from(NavalResultObservationRow::OBSERVED))
                })
            } else {
                None
            };

            let linked_live = obs_slot.and_then(|s| {
                let combat = observations_in.number(self.fields.obs_combat, s).and_then(|v| u64::try_from(v).ok())?;
                let first_hour = observations_in.number(self.fields.obs_first_hour, s).and_then(|v| i32::try_from(v).ok())?;
                (combat != 0 && first_hour <= result_hour).then_some((combat, first_hour))
            });

            let id = if let Some(&existing) = self.result_ids.get(&result_id) {
                existing
            } else if let Some(live_key) = linked_live
                && let Some(&existing) = self.live_ids.get(&live_key)
            {
                self.result_ids.insert(result_id, existing);
                existing
            } else {
                let id = self.next_id;
                self.next_id += 1;
                self.result_ids.insert(result_id, id);
                self.battles.insert(
                    id,
                    BattleState {
                        key: NavalBattleKey::Result { id: result_id },
                        born: at.hour,
                        date: result_hour,
                        province,
                        port_strike,
                        countries: [Vec::new(), Vec::new()],
                        countries_missing: [None, None],
                        ships: [None, None],
                        convoys: [None, None],
                        sunk: [None, None],
                        convoys_sunk: [None, None],
                        lost_members: BTreeMap::new(),
                        ic: [None, None],
                        status,
                        result_id: Some(result_id),
                        last_digest: None,
                    },
                );
                id
            };

            let (res_countries, res_missing) = if res_countries_in.complete() {
                let mut sides = [Vec::new(), Vec::new()];
                let mut missing = [None, None];
                if let Some(entries) = rc_by_result.get(&result_id) {
                    for &(list, _, raw) in entries {
                        let side = usize::from(list);
                        if side < 2 {
                            match self.resolve_slot(&links_in, raw) {
                                Ok(slot) => push_unique(&mut sides[side], slot),
                                Err(why) => {
                                    if missing[side].is_none() {
                                        missing[side] = Some(why);
                                    }
                                }
                            }
                        }
                    }
                }
                (sides, missing)
            } else {
                let why = res_countries_in.refusal().to_string();
                ([Vec::new(), Vec::new()], [Some(why.clone()), Some(why)])
            };

            let (ships, convoys, sunk, convoys_sunk) = match obs_slot {
                Some(s) => (
                    [u32_of(&observations_in, self.fields.obs_atk_ships, s), u32_of(&observations_in, self.fields.obs_def_ships, s)],
                    [u32_of(&observations_in, self.fields.obs_atk_convoys, s), u32_of(&observations_in, self.fields.obs_def_convoys, s)],
                    [u32_of(&observations_in, self.fields.obs_atk_sunk, s), u32_of(&observations_in, self.fields.obs_def_sunk, s)],
                    [u32_of(&observations_in, self.fields.obs_atk_conv_sunk, s), u32_of(&observations_in, self.fields.obs_def_conv_sunk, s)],
                ),
                None => ([None, None], [None, None], [None, None], [None, None]),
            };

            let alters = self.battles.get(&id).is_some_and(|state| {
                let take_counts = obs_slot.is_some() || state.result_id.is_none();
                let side_alters = |side: usize| {
                    if res_countries[side].is_empty() {
                        state.countries[side].is_empty() && state.countries_missing[side] != res_missing[side]
                    } else {
                        state.countries[side] != res_countries[side] || state.countries_missing[side] != res_missing[side]
                    }
                };
                (province.is_some() && state.province != province)
                    || (port_strike && !state.port_strike)
                    || state.status != status
                    || state.result_id != Some(result_id)
                    || (take_counts
                        && (state.ships != ships
                            || state.convoys != convoys
                            || state.sunk != sunk
                            || state.convoys_sunk != convoys_sunk
                            || state.ic != compute_ic(&state.lost_members, sunk)))
                    || side_alters(0)
                    || side_alters(1)
            });
            if self.battles.contains_key(&id) {
                touched_ids.insert(id);
            }
            if alters && let Some(state) = self.battles.get_mut(&id) {
                if province.is_some() {
                    state.province = province;
                }
                state.port_strike |= port_strike;
                state.status = status;
                let first_result = state.result_id.is_none();
                state.result_id = Some(result_id);
                if obs_slot.is_some() || first_result {
                    state.ships = ships;
                    state.convoys = convoys;
                    state.sunk = sunk;
                    state.convoys_sunk = convoys_sunk;
                    state.ic = compute_ic(&state.lost_members, state.sunk);
                }
                for (side, (side_countries, side_missing)) in res_countries.into_iter().zip(res_missing).enumerate() {
                    if !side_countries.is_empty() {
                        state.countries[side] = side_countries;
                        state.countries_missing[side] = side_missing;
                    } else if state.countries[side].is_empty() {
                        state.countries_missing[side] = side_missing;
                    }
                }
            }
        }

        for id in touched_ids {
            self.publish_battle(id);
        }
    }

    fn gap(&mut self, hour: i32, why: &str) {
        self.out.begin(hour);
        self.reset();
        self.out.dark(Dark::Gap(Arc::from(why)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.settle_kept();
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(SCALARS, 0), self.scalars().as_slice());
        self.out.export(handover::LOG, out)
            && self.live_ids.export(LIVE_IDS, out, put_id)
            && self.result_ids.export(RESULT_IDS, out, put_id)
            && self.battles.export(BATTLES, out, put_battle)
            && self.active_live.export(ACTIVE_LIVE, out, put_roster)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[SCALARS, handover::LOG, LIVE_IDS, RESULT_IDS, BATTLES, ACTIVE_LIVE])?;
        let bytes = handover::scalars(records, SCALARS, "the naval battles log's loose fields are not one record")?;
        self.next_id = handover::read("naval battles log's fields", bytes, |r| r.u64())?;
        self.told.import();
        self.out.import(handover::LOG, records)?;
        self.live_ids.import(LIVE_IDS, records, id_of)?;
        self.result_ids.import(RESULT_IDS, records, id_of)?;
        self.battles.import(BATTLES, records, battle_of)?;
        self.active_live.import(ACTIVE_LIVE, records, roster_of)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let log = self.out.changed(handover::LOG, out);
        let live_ids = self.live_ids.changed(LIVE_IDS, out, put_id);
        let result_ids = self.result_ids.changed(RESULT_IDS, out, put_id);
        let battles = self.battles.changed(BATTLES, out, put_battle);
        let active_live = self.active_live.changed(ACTIVE_LIVE, out, put_roster);
        scalars && log && live_ids && result_ids && battles && active_live
    }

    fn closed(&mut self, out: &mut dyn FnMut(i32, u64)) {
        self.out.closed(out);
    }
}
