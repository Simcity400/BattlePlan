use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{self, Hour, In, Input, Seed};
use dataset::handover::{self, Kept};
use dataset::keyed::{Keyed, NameKey, Named};
use dataset::log::{Amendment, Birth, LogOut, Occurrence};
use dataset::rows::reason;
use dataset::stream::Dark;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Facts, Instance, Kind, Names, Shape, Stream, StreamDataset};
use game_model::battle_link::NavalBattleKey;
use replay_data::rows::{NavalResultObservationRow, TableId};
use widget_data::model::{Cell, Codec, CodecError, Reader, RowKey, Writer};
use widget_data::{Bound, Fixed, Text, TextValue, Value};

pub const COL_DATE: usize = 0;
pub const COL_BATTLE: usize = 1;
pub const COL_ATTACKER: usize = 2;
pub const COL_DEFENDER: usize = 3;
pub const COL_ATTACKER_SHIPS: usize = 4;
pub const COL_DEFENDER_SHIPS: usize = 5;
pub const COL_ATTACKER_CONVOYS: usize = 6;
pub const COL_DEFENDER_CONVOYS: usize = 7;
pub const COL_ATTACKER_SUNK: usize = 8;
pub const COL_DEFENDER_SUNK: usize = 9;
pub const COL_ATTACKER_CONVOYS_SUNK: usize = 10;
pub const COL_DEFENDER_CONVOYS_SUNK: usize = 11;
pub const COL_ATTACKER_IC: usize = 12;
pub const COL_DEFENDER_IC: usize = 13;
pub const COL_RESULT: usize = 14;
pub const COL_COUNTRY: usize = 15;
pub const COL_BATTLE_KEY: usize = 16;

pub fn battle_key(occurrence: &Occurrence) -> Option<NavalBattleKey> {
    occurrence.cells.get(COL_BATTLE_KEY)?.key().and_then(|key| NavalBattleKey::parse(key.as_str()))
}

pub const KEY_COUNTRY: &str = "country";
pub const FIXED5: u8 = 5;
pub const STATUS_ONGOING: &str = "Ongoing";
pub const STATUS_ATTACKER_WON: &str = "Attacker Won";
pub const STATUS_DEFENDER_WON: &str = "Defender Won";
pub const STATUS_ENDED: &str = "Ended";

pub const LIVE_LOSSES_BOUND: &str = "Observed losses so far: a lower bound until the battle result is recorded";
pub const LOCATION_MISSING: &str = "Battle location was not recorded";
pub const SHIPS_MISSING: &str = "Engaged ships were not recorded";
pub const CONVOYS_MISSING: &str = "Engaged convoys were not recorded";
pub const SUNK_MISSING: &str = "Ships sunk were not recorded";
pub const CONVOYS_SUNK_MISSING: &str = "Convoys sunk were not recorded";
pub const IC_MISSING: &str = "IC lost was not recorded";
const SUNK_FLAG: i64 = 0x20;

pub static BATTLES_LOG: Descriptor = Descriptor {
    name: "naval.battles-log",
    version: 4,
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
    missing: "An hour whose NavalBattles or NavalResults table is not complete is marked dark and placed as a gap; missing ancillary tables (NavalCombats, NavalCombatParticipants, NavalCombatShips, VariantStats, NavalResultObservations, NavalResultCountries, CountryLinks) withhold only the affected columns by name while keeping the battle; session gaps reset open battles and emit darkness",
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

const INPUTS: [Input; 9] = [
    Input { table: TableId::NavalBattles, columns: &["first_hour", "attacker_sunk", "defender_sunk", "attacker_convoys_sunk", "defender_convoys_sunk"], keyed: false },
    Input { table: TableId::NavalResults, columns: &["province", "result_hour", "flag_a", "winning_side"], keyed: false },
    Input { table: TableId::NavalCombats, columns: &["province"], keyed: true },
    Input { table: TableId::NavalCombatParticipants, columns: &["ship", "owner", "state"], keyed: false },
    Input { table: TableId::NavalCombatShips, columns: &["variant"], keyed: true },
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
    Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: true },
];

pub static DATASET: StreamDataset = StreamDataset {
    descriptor: &BATTLES_LOG,
    inputs: &INPUTS,
    kind: Kind::Log,
    seed: Seed::RunStart,
    open,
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
}

impl Status {
    fn label(self) -> &'static str {
        match self {
            Status::Ongoing => STATUS_ONGOING,
            Status::AttackerWon => STATUS_ATTACKER_WON,
            Status::DefenderWon => STATUS_DEFENDER_WON,
            Status::Ended => STATUS_ENDED,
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

fn compute_ic(lost: &BTreeMap<u128, Option<i64>>, sunk: [Option<u32>; 2]) -> [Option<i64>; 2] {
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
        let lower_bound = self.result_id.is_none();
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

fn put_i32(w: &mut Writer, value: &i32) {
    w.i64(i64::from(*value));
}

fn i32_of(r: &mut Reader<'_>) -> Result<i32, CodecError> {
    i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)
}

fn put_u32(w: &mut Writer, value: &u32) {
    w.u64(u64::from(*value));
}

fn u32_read(r: &mut Reader<'_>) -> Result<u32, CodecError> {
    u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)
}

fn put_pair(w: &mut Writer, pair: &[Option<u32>; 2]) {
    w.opt(&pair[0], put_u32);
    w.opt(&pair[1], put_u32);
}

fn pair_of(r: &mut Reader<'_>) -> Result<[Option<u32>; 2], CodecError> {
    Ok([r.opt(u32_read)?, r.opt(u32_read)?])
}

fn put_id(id: &u64, w: &mut Writer) {
    w.u64(*id);
}

fn id_of(r: &mut Reader<'_>) -> Result<u64, CodecError> {
    r.u64()
}

fn put_unit(_: &(), _: &mut Writer) {}

fn unit_of(_: &mut Reader<'_>) -> Result<(), CodecError> {
    Ok(())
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
    active_live: Kept<(u64, i32), ()>,
    told: handover::Scalars,
    keyed: Keyed,
}

impl BattlesFold {
    fn new(names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        Self {
            out: LogOut::new(&BATTLES_LOG),
            names,
            definitions,
            fields: Fields::new(),
            next_id: 0,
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
        self.next_id = 0;
        self.live_ids.clear();
        self.result_ids.clear();
        self.battles.clear();
        self.active_live.clear();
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

fn push_unique(list: &mut Vec<u32>, slot: u32) {
    if !list.contains(&slot) {
        list.push(slot);
    }
}

fn u32_of(table: &In<'_>, col: usize, slot: u32) -> Option<u32> {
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
        if at.fresh {
            self.reset();
        }
        let battles_in = at.input(BATTLES_AT);
        let results_in = at.input(RESULTS_AT);
        if !battles_in.complete() || !results_in.complete() {
            let why = if !battles_in.complete() {
                battles_in.refused("Naval battles are")
            } else {
                results_in.refused("Naval results are")
            };
            self.out.dark(Dark::Blind(Arc::from(why)));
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

            let province = if combats_in.complete() {
                combats_in.find(u128::from(combat)).and_then(|s| u32_of(&combats_in, self.fields.combat_province, s))
            } else {
                None
            };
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
                state.status = Status::Ended;
                touched_ids.insert(id);
            }
            self.active_live.remove(&live_key);
        }
        for live_key in current_live {
            if !self.active_live.contains_key(&live_key) {
                self.active_live.insert(live_key, ());
            }
        }

        let mut rc_by_result: HashMap<u64, Vec<(u8, u32, u32)>> = HashMap::new();
        if res_countries_in.complete() {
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

        let mut result_rows = results_in.rows();
        result_rows.sort_unstable_by_key(|&(_, key)| key);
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
            && self.active_live.export(ACTIVE_LIVE, out, put_unit)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[SCALARS, handover::LOG, LIVE_IDS, RESULT_IDS, BATTLES, ACTIVE_LIVE])?;
        let mut scalars = handover::of(records, SCALARS);
        let (Some((0, bytes)), None) = (scalars.next(), scalars.next()) else {
            return Err("the naval battles log's loose fields are not one record".to_owned());
        };
        self.next_id = handover::read("naval battles log's fields", bytes, |r| r.u64())?;
        self.told.import();
        self.out.import(handover::LOG, records)?;
        self.live_ids.import(LIVE_IDS, records, id_of)?;
        self.result_ids.import(RESULT_IDS, records, id_of)?;
        self.battles.import(BATTLES, records, battle_of)?;
        self.active_live.import(ACTIVE_LIVE, records, unit_of)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let log = self.out.changed(handover::LOG, out);
        let live_ids = self.live_ids.changed(LIVE_IDS, out, put_id);
        let result_ids = self.result_ids.changed(RESULT_IDS, out, put_id);
        let battles = self.battles.changed(BATTLES, out, put_battle);
        let active_live = self.active_live.changed(ACTIVE_LIVE, out, put_unit);
        scalars && log && live_ids && result_ids && battles && active_live
    }

    fn closed(&mut self, out: &mut dyn FnMut(i32, u64)) {
        self.out.closed(out);
    }
}

#[cfg(test)]
mod tests {
    use dataset::definitions::{Decision, DefinitionSource, Focus, Goal, Hasher, Idea, LeaderTrait, Operation, StrategicRegion, TokenOf};
    use dataset::log::Filter;
    use dataset::log_read::Ask;
    use dataset::testing::{Campaign, recording, snapshot};
    use dataset::Registration;
    use replay_data::rows::{
        CountryLinkRow, NavalBattleRow, NavalCombatParticipantRow, NavalCombatRow, NavalCombatShipRow, NavalResultCountryRow, NavalResultRow, Recorded, VariantStatsRow,
    };
    use timeline::Span;

    use super::*;

    struct BattleDefs;

    impl DefinitionSource for BattleDefs {
        fn idea(&self, _: &str) -> Result<Option<Idea>, String> { Ok(None) }
        fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
        fn decision(&self, _: &str) -> Result<Option<Decision>, String> { Ok(None) }
        fn focus(&self, _: &str) -> Result<Option<Focus>, String> { Ok(None) }
        fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
        fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> { Ok(None) }
        fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> { Ok(None) }
        fn operation(&self, _: &str) -> Result<Option<Operation>, String> { Ok(None) }
        fn strategic_region(&self, id: u32) -> Result<Option<StrategicRegion>, String> {
            Ok(match id {
                1 => Some(StrategicRegion { name_key: "ZZ_SEA_SOLVIK".to_owned(), sea: Ok(true), naval_terrain: None }),
                2 => Some(StrategicRegion { name_key: "ZZ_SEA_BEX".to_owned(), sea: Ok(true), naval_terrain: None }),
                _ => None,
            })
        }
        fn province_strategic_region(&self, province: u32) -> Result<Option<u32>, String> {
            Ok(match province {
                42 => Some(1),
                60 => Some(2),
                _ => None,
            })
        }
        fn digest(&self, hash: &mut Hasher) {
            hash.update(b"naval-battles-test-defs/v1");
        }
    }

    fn test_facts() -> Facts {
        let mut names = Names::default();
        names.insert("ZZ_SEA_SOLVIK", "Solvik Sound");
        names.insert("ZZ_SEA_BEX", "Bex Bay");
        Facts {
            names: Arc::new(names),
            definitions: Arc::new(Definitions::with_source(Arc::new(BattleDefs))),
            ..Facts::default()
        }
    }

    fn campaign() -> Campaign {
        let rec = recording(1, |s, h| {
            if h > 9 {
                return;
            }
            let links = [CountryLinkRow { id: 100, canonical_slot: 1 }, CountryLinkRow { id: 200, canonical_slot: 2 }];
            snapshot(s, TableId::CountryLinks, &links);
            let mut stats = VariantStatsRow { variant: 50, ..Default::default() };
            stats.values[VariantStatsRow::BUILD_COST_IC] = Some(350_000);
            snapshot(s, TableId::VariantStats, &[stats]);

            match h {
                0 => {
                    snapshot::<NavalBattleRow>(s, TableId::NavalBattles, &[]);
                    snapshot::<NavalResultRow>(s, TableId::NavalResults, &[]);
                    snapshot::<NavalCombatRow>(s, TableId::NavalCombats, &[]);
                    snapshot::<NavalCombatParticipantRow>(s, TableId::NavalCombatParticipants, &[]);
                    snapshot::<NavalCombatShipRow>(s, TableId::NavalCombatShips, &[]);
                    snapshot::<NavalResultObservationRow>(s, TableId::NavalResultObservations, &[]);
                    snapshot::<NavalResultCountryRow>(s, TableId::NavalResultCountries, &[]);
                }
                1 => {
                    snapshot(s, TableId::NavalBattles, &[NavalBattleRow {
                        combat: 77,
                        first_hour: 1,
                        attacker_sunk: Recorded::Value(0),
                        defender_sunk: Recorded::Value(1),
                        attacker_convoys_sunk: Recorded::Value(0),
                        defender_convoys_sunk: Recorded::Value(0),
                        ..Default::default()
                    }]);
                    snapshot::<NavalResultRow>(s, TableId::NavalResults, &[]);
                    snapshot(s, TableId::NavalCombats, &[NavalCombatRow { id: 77, province: 42, ..Default::default() }]);
                    snapshot(s, TableId::NavalCombatParticipants, &[
                        NavalCombatParticipantRow { combat: 77, side: 0, battle_slot: 0, ship: 10, owner: 100, state: 0 },
                        NavalCombatParticipantRow { combat: 77, side: 1, battle_slot: 0, ship: 20, owner: 200, state: 0x20 },
                    ]);
                    snapshot(s, TableId::NavalCombatShips, &[
                        NavalCombatShipRow { combat: 77, side: 1, battle_slot: 0, ship: 20, owner: 200, state: 0x20, variant: 50, ..Default::default() },
                    ]);
                    snapshot::<NavalResultObservationRow>(s, TableId::NavalResultObservations, &[]);
                    snapshot::<NavalResultCountryRow>(s, TableId::NavalResultCountries, &[]);
                }
                2 => {
                    snapshot::<NavalBattleRow>(s, TableId::NavalBattles, &[]);
                    snapshot(s, TableId::NavalResults, &[NavalResultRow {
                        id: 900,
                        province: 42,
                        result_hour: 2,
                        winning_side: 1,
                        ..Default::default()
                    }]);
                    snapshot::<NavalCombatRow>(s, TableId::NavalCombats, &[]);
                    snapshot::<NavalCombatParticipantRow>(s, TableId::NavalCombatParticipants, &[]);
                    snapshot::<NavalCombatShipRow>(s, TableId::NavalCombatShips, &[]);
                    snapshot(s, TableId::NavalResultObservations, &[NavalResultObservationRow {
                        result: 900,
                        refusal: NavalResultObservationRow::OBSERVED,
                        combat: 77,
                        first_hour: Recorded::Value(1),
                        attacker_ships: Recorded::Value(1),
                        attacker_convoys: Recorded::Value(0),
                        attacker_sunk: Recorded::Value(0),
                        attacker_convoys_sunk: Recorded::Value(0),
                        defender_ships: Recorded::Value(1),
                        defender_convoys: Recorded::Value(0),
                        defender_sunk: Recorded::Value(1),
                        defender_convoys_sunk: Recorded::Value(0),
                        ..Default::default()
                    }]);
                    snapshot(s, TableId::NavalResultCountries, &[
                        NavalResultCountryRow { result: 900, list: 0, country: 100, ordinal: 0 },
                        NavalResultCountryRow { result: 900, list: 1, country: 200, ordinal: 0 },
                    ]);
                }
                3 => {
                    snapshot(s, TableId::NavalBattles, &[NavalBattleRow {
                        combat: 88,
                        first_hour: 3,
                        attacker_sunk: Recorded::Value(0),
                        defender_sunk: Recorded::Value(0),
                        attacker_convoys_sunk: Recorded::Value(0),
                        defender_convoys_sunk: Recorded::Value(0),
                        ..Default::default()
                    }]);
                    snapshot::<NavalResultRow>(s, TableId::NavalResults, &[]);
                    snapshot(s, TableId::NavalCombats, &[NavalCombatRow { id: 88, province: 55, ..Default::default() }]);
                    snapshot(s, TableId::NavalCombatParticipants, &[
                        NavalCombatParticipantRow { combat: 88, side: 0, battle_slot: 0, ship: 30, owner: 100, state: 0 },
                    ]);
                    snapshot::<NavalCombatShipRow>(s, TableId::NavalCombatShips, &[]);
                    snapshot::<NavalResultObservationRow>(s, TableId::NavalResultObservations, &[]);
                    snapshot::<NavalResultCountryRow>(s, TableId::NavalResultCountries, &[]);
                }
                4 => {
                    snapshot::<NavalBattleRow>(s, TableId::NavalBattles, &[]);
                    snapshot::<NavalResultRow>(s, TableId::NavalResults, &[]);
                    snapshot::<NavalCombatRow>(s, TableId::NavalCombats, &[]);
                    snapshot::<NavalCombatParticipantRow>(s, TableId::NavalCombatParticipants, &[]);
                    snapshot::<NavalCombatShipRow>(s, TableId::NavalCombatShips, &[]);
                    snapshot::<NavalResultObservationRow>(s, TableId::NavalResultObservations, &[]);
                    snapshot::<NavalResultCountryRow>(s, TableId::NavalResultCountries, &[]);
                }
                5 | 6 => {}
                _ => {
                    snapshot::<NavalBattleRow>(s, TableId::NavalBattles, &[]);
                    snapshot(s, TableId::NavalResults, &[NavalResultRow {
                        id: 950,
                        province: 60,
                        result_hour: 7,
                        flag_a: 1,
                        winning_side: 2,
                        ..Default::default()
                    }]);
                    snapshot::<NavalCombatRow>(s, TableId::NavalCombats, &[]);
                    snapshot::<NavalCombatParticipantRow>(s, TableId::NavalCombatParticipants, &[]);
                    snapshot::<NavalCombatShipRow>(s, TableId::NavalCombatShips, &[]);
                    snapshot::<NavalResultObservationRow>(s, TableId::NavalResultObservations, &[]);
                    snapshot(s, TableId::NavalResultCountries, &[
                        NavalResultCountryRow { result: 950, list: 0, country: 200, ordinal: 0 },
                        NavalResultCountryRow { result: 950, list: 1, country: 100, ordinal: 0 },
                    ]);
                }
            }
        });
        Campaign {
            facts: test_facts(),
            recording: rec,
            stretches: vec![(0, 0, 5), (0, 7, 9)],
            span: Span::new(0, 9).unwrap(),
            witnessed: BTreeMap::new(),
        }
    }

    #[test]
    fn battles_log_tracks_live_to_result_amendment_ended_without_result_and_port_strike() {
        let campaign = campaign();
        let reg = Registration::Stream(&DATASET);
        let instance = BATTLES_LOG.instance(BATTLES_LOG.defaults());
        let mut baked = dataset_fixtures::log(&campaign, reg, &instance);

        let at1 = baked.page(1, Ask { offset: 0, limit: 10, filter: None, sift: Default::default() });
        assert_eq!(at1.total, 1);
        let live = &at1.rows[0].occurrence;
        assert_eq!(battle_key(live), Some(NavalBattleKey::Live { combat: 77, first_hour: 1 }));
        assert_eq!(live.cells[COL_BATTLE], known_text("Solvik Sound"));
        assert_eq!(live.cells[COL_RESULT], known_text(STATUS_ONGOING));
        assert!(matches!(&live.cells[COL_DEFENDER_SUNK], Cell::Value(Value::Partial { bound: Bound::AtLeast, .. })));
        assert!(matches!(&live.cells[COL_DEFENDER_IC], Cell::Value(Value::Partial { value, bound: Bound::AtLeast, .. }) if *value == Fixed::from_i64(350_000, FIXED5).unwrap()));

        let at2 = baked.page(2, Ask { offset: 0, limit: 10, filter: None, sift: Default::default() });
        assert_eq!(at2.total, 1);
        let resolved = &at2.rows[0].occurrence;
        assert_eq!(battle_key(resolved), Some(NavalBattleKey::Live { combat: 77, first_hour: 1 }));
        assert_eq!(resolved.cells[COL_RESULT], known_text(STATUS_ATTACKER_WON));
        assert_eq!(resolved.cells[COL_DEFENDER_SUNK], Cell::Value(Value::known(Fixed::integer(1))));
        assert_eq!(resolved.cells[COL_DEFENDER_IC], Cell::Value(Value::known(Fixed::from_i64(350_000, FIXED5).unwrap())));

        let at4 = baked.page(4, Ask { offset: 0, limit: 10, filter: None, sift: Default::default() });
        assert_eq!(at4.total, 2);
        assert!(matches!(
            &at4.rows[0].occurrence.cells[COL_BATTLE],
            Cell::Text(TextValue::Partial { text, reason, .. }) if text.as_str() == "Sea zone 55" && reason.as_str().contains("game content")
        ));
        assert_eq!(at4.rows[0].occurrence.cells[COL_RESULT], known_text(STATUS_ENDED));

        let at9 = baked.page(9, Ask { offset: 0, limit: 10, filter: None, sift: Default::default() });
        assert_eq!(at9.total, 3);
        assert!(at9.bounded);
        let strike = &at9.rows[0].occurrence;
        assert_eq!(battle_key(strike), Some(NavalBattleKey::Result { id: 950 }));
        assert_eq!(strike.cells[COL_RESULT], known_text(STATUS_DEFENDER_WON));
        assert_eq!(strike.cells[COL_BATTLE], known_text("Port strike · Bex Bay"));

        let slot2 = baked.page(4, Ask { offset: 0, limit: 10, filter: Some(Filter::one(COL_COUNTRY as u8, 2)), sift: Default::default() });
        assert_eq!(slot2.total, 1);
    }

    #[test]
    fn naval_battles_log_holds_bakes_property_carried_check_and_pin() {
        let campaign = campaign();
        let reg = Registration::Stream(&DATASET);
        let instance = BATTLES_LOG.instance(BATTLES_LOG.defaults());
        dataset_fixtures::shapes::property(&campaign, reg, &instance, 16).unwrap();
    }
}
