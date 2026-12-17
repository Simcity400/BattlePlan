use crate::battle_link::{HourSpan, NavalBattleKey, OccurrenceId};
use crate::land_battle::{Figure, SideCountries};

pub const SHIPS_NOT_RECORDED: &str = "Engaged ships were not recorded";
pub const CONVOYS_NOT_RECORDED: &str = "Engaged convoys were not recorded";
pub const SHIPS_SUNK_NOT_RECORDED: &str = "Ships sunk were not recorded";
pub const CONVOYS_SUNK_NOT_RECORDED: &str = "Convoys sunk were not recorded";
pub const IC_NOT_RECORDED: &str = "IC lost was not recorded";
pub const LOSSES_SO_FAR: &str = "Observed losses so far; actual losses may be higher until the battle result is recorded.";
pub const FLEETS_NOT_RECORDED: &str = "Fleet identities not recorded";
pub const NO_FLEETS: &str = "No fleets";
pub const NAMED_SHIPS_UNAVAILABLE: &str = "Named ship losses unavailable.";
pub const NO_NAMED_SHIPS: &str = "No named ship losses recorded.";
pub const SHIP_NAME_UNAVAILABLE: &str = "Ship name unavailable";
pub const CLASS_UNAVAILABLE: &str = "Class unavailable";
pub const RESULT_NOT_RECORDED: &str = "Result not recorded";
pub const NOT_AT_THIS_HOUR: &str = "Not recorded at this hour";
pub const COUNTRIES_GAP: &str = "The battle’s countries are not recorded at this hour.";
pub const COUNTRIES_INCOMPLETE: &str = "The recording does not list every country on this side.";
pub const LOCATION_NOT_RECORDED: &str = "Battle location was not recorded";
pub const GAP_RESULT_REASON: &str = "The recording does not cover this hour of the battle.";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NavalBattleStatus {
    Ongoing,
    AttackerWon,
    DefenderWon,
    Unknown,
}

impl NavalBattleStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ongoing => "Ongoing",
            Self::AttackerWon => "Attacker Won",
            Self::DefenderWon => "Defender Won",
            Self::Unknown => "Ended",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw {
            "Ongoing" => Self::Ongoing,
            "Attacker Won" => Self::AttackerWon,
            "Defender Won" => Self::DefenderWon,
            _ => Self::Unknown,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NavalResultAt {
    Ongoing,
    UnderWay,
    AttackerWon,
    DefenderWon,
    Unknown { reason: String },
    Gap { reason: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NavalCourseRead {
    pub hour: i32,
    pub status: NavalBattleStatus,
    pub resulted: bool,
    pub ships: [Option<u32>; 2],
    pub convoys: [Option<u32>; 2],
    pub ships_sunk: [Option<u32>; 2],
    pub convoys_sunk: [Option<u32>; 2],
    pub ic_fixed5: [Option<i64>; 2],
    pub countries: [Vec<u32>; 2],
    pub countries_missing: [Option<String>; 2],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NavalSideFigures {
    pub ships: Figure<u32>,
    pub convoys: Figure<u32>,
    pub ships_sunk: Figure<u32>,
    pub convoys_sunk: Figure<u32>,
    pub ic_fixed5: Figure<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NavalFleetSide {
    pub names: Vec<String>,
    pub unknown: Option<String>,
}

impl NavalFleetSide {
    pub fn unknown(reason: impl Into<String>) -> Self {
        Self { names: Vec::new(), unknown: Some(reason.into()) }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NavalFleetRead {
    pub hour: i32,
    pub sides: [NavalFleetSide; 2],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NavalNamedShip {
    pub sink_hour: i32,
    pub known_at: i32,
    pub name: Option<String>,
    pub class_name: Option<String>,
    pub cause: Option<String>,
    pub cause_missing: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NavalBattleDetail {
    pub key: NavalBattleKey,
    pub start_hour: i32,
    pub end_hour: Option<i32>,
    pub end_seen: bool,
    pub province: Option<u32>,
    pub port_strike: bool,
    pub place: Option<String>,
    pub place_missing: Option<String>,
    pub status: NavalBattleStatus,
    pub result_hour: Option<i32>,
    pub final_countries: [Vec<u32>; 2],
    pub final_countries_missing: [Option<String>; 2],
    pub reads: Vec<NavalCourseRead>,
    pub fleet_reads: Vec<NavalFleetRead>,
    pub named_ships: Vec<NavalNamedShip>,
    pub ship_read: Option<i32>,
    pub gaps: Vec<HourSpan>,
    pub unavailable: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SinkingSummary {
    pub occurrence: OccurrenceId,
    pub sink_hour: i32,
    pub ship: Option<String>,
    pub ship_missing: Option<String>,
    pub class_name: Option<String>,
    pub class_missing: Option<String>,
    pub victim_slot: Option<u32>,
    pub victim_missing: Option<String>,
    pub killer_slot: Option<u32>,
    pub killer_missing: Option<String>,
    pub sea_zone: Option<String>,
    pub sea_zone_missing: Option<String>,
    pub cause: Option<String>,
    pub cause_missing: Option<String>,
    pub combat_ref: Option<u64>,
    pub battle_missing: Option<String>,
}

pub fn encode_sinking_subject(sink_hour: i32, occurrence: OccurrenceId) -> String {
    format!("sinking:{sink_hour}@{}.{}", occurrence.born, occurrence.id)
}

pub fn parse_sinking_subject(subject: &str) -> Option<(i32, OccurrenceId)> {
    let (head, occ) = subject.rsplit_once('@')?;
    let sink_hour = head.strip_prefix("sinking:")?.parse().ok()?;
    let (born, id) = occ.split_once('.')?;
    Some((sink_hour, OccurrenceId { born: born.parse().ok()?, id: id.parse().ok()? }))
}

impl NavalBattleDetail {
    pub fn gated_end_hour(&self, as_of: i32) -> Option<i32> {
        self.end_hour.filter(|&h| h <= as_of)
    }

    pub fn in_gap(&self, hour: i32) -> bool {
        self.gaps.iter().any(|g| g.contains(hour))
    }

    pub fn settled(&self, local_hour: i32, span: Option<HourSpan>, as_of: i32) -> bool {
        if self.status == NavalBattleStatus::Ongoing {
            return false;
        }
        let Some(span) = span else {
            return false;
        };
        let ended = self.end_seen || self.gated_end_hour(as_of).is_some() || self.result_hour.is_some_and(|h| h <= as_of);
        ended && local_hour >= span.last
    }

    pub fn read_at(&self, local_hour: i32, settled: bool, as_of: i32) -> Option<&NavalCourseRead> {
        let reach = if settled { as_of } else { local_hour.min(as_of) };
        let mut found = None;
        for read in &self.reads {
            if read.hour > reach {
                break;
            }
            found = Some(read);
        }
        found
    }

    pub fn countries_at(&self, local_hour: i32, settled: bool, as_of: i32) -> [SideCountries; 2] {
        if !settled && self.in_gap(local_hour) {
            return [0, 1].map(|_| SideCountries {
                slots: Vec::new(),
                missing_reason: Some(COUNTRIES_GAP.to_owned()),
            });
        }
        if settled {
            return [0, 1].map(|side| {
                let slots = self.final_countries[side].clone();
                let missing = self.final_countries_missing[side]
                    .clone()
                    .or_else(|| slots.is_empty().then(|| COUNTRIES_INCOMPLETE.to_owned()));
                SideCountries { slots, missing_reason: missing }
            });
        }
        match self.read_at(local_hour, false, as_of) {
            Some(read) => [0, 1].map(|side| {
                let slots = read.countries[side].clone();
                let missing = read.countries_missing[side]
                    .clone()
                    .or_else(|| slots.is_empty().then(|| COUNTRIES_INCOMPLETE.to_owned()));
                SideCountries { slots, missing_reason: missing }
            }),
            None => [0, 1].map(|_| SideCountries {
                slots: Vec::new(),
                missing_reason: Some(COUNTRIES_GAP.to_owned()),
            }),
        }
    }

    pub fn figures_at(&self, local_hour: i32, settled: bool, as_of: i32) -> [NavalSideFigures; 2] {
        if !settled && self.in_gap(local_hour) {
            return [0, 1].map(|_| NavalSideFigures {
                ships: Figure::Missing(NOT_AT_THIS_HOUR.to_owned()),
                convoys: Figure::Missing(NOT_AT_THIS_HOUR.to_owned()),
                ships_sunk: Figure::Missing(NOT_AT_THIS_HOUR.to_owned()),
                convoys_sunk: Figure::Missing(NOT_AT_THIS_HOUR.to_owned()),
                ic_fixed5: Figure::Missing(NOT_AT_THIS_HOUR.to_owned()),
            });
        }
        let Some(read) = self.read_at(local_hour, settled, as_of) else {
            return [0, 1].map(|_| NavalSideFigures {
                ships: Figure::Missing(SHIPS_NOT_RECORDED.to_owned()),
                convoys: Figure::Missing(CONVOYS_NOT_RECORDED.to_owned()),
                ships_sunk: Figure::Missing(SHIPS_SUNK_NOT_RECORDED.to_owned()),
                convoys_sunk: Figure::Missing(CONVOYS_SUNK_NOT_RECORDED.to_owned()),
                ic_fixed5: Figure::Missing(IC_NOT_RECORDED.to_owned()),
            });
        };
        let so_far = !read.resulted && !settled;
        [0, 1].map(|side| NavalSideFigures {
            ships: match read.ships[side] {
                Some(v) => Figure::Known { value: v, so_far: false },
                None => Figure::Missing(SHIPS_NOT_RECORDED.to_owned()),
            },
            convoys: match read.convoys[side] {
                Some(v) => Figure::Known { value: v, so_far: false },
                None => Figure::Missing(CONVOYS_NOT_RECORDED.to_owned()),
            },
            ships_sunk: match read.ships_sunk[side] {
                Some(v) => Figure::Known { value: v, so_far },
                None => Figure::Missing(SHIPS_SUNK_NOT_RECORDED.to_owned()),
            },
            convoys_sunk: match read.convoys_sunk[side] {
                Some(v) => Figure::Known { value: v, so_far },
                None => Figure::Missing(CONVOYS_SUNK_NOT_RECORDED.to_owned()),
            },
            ic_fixed5: match read.ic_fixed5[side] {
                Some(v) => Figure::Known { value: v, so_far },
                None => Figure::Missing(IC_NOT_RECORDED.to_owned()),
            },
        })
    }

    pub fn result_at(&self, local_hour: i32, settled: bool, as_of: i32) -> NavalResultAt {
        if !settled && self.in_gap(local_hour) {
            return NavalResultAt::Gap { reason: GAP_RESULT_REASON.to_owned() };
        }
        if !settled {
            return match self.read_at(local_hour, false, as_of) {
                Some(read) if read.resulted => match read.status {
                    NavalBattleStatus::AttackerWon => NavalResultAt::AttackerWon,
                    NavalBattleStatus::DefenderWon => NavalResultAt::DefenderWon,
                    NavalBattleStatus::Ongoing => NavalResultAt::Ongoing,
                    NavalBattleStatus::Unknown => NavalResultAt::Unknown { reason: RESULT_NOT_RECORDED.to_owned() },
                },
                Some(_) if self.status == NavalBattleStatus::Ongoing => NavalResultAt::Ongoing,
                Some(_) => NavalResultAt::UnderWay,
                None => NavalResultAt::Gap { reason: GAP_RESULT_REASON.to_owned() },
            };
        }
        match self.status {
            NavalBattleStatus::Ongoing => NavalResultAt::Ongoing,
            NavalBattleStatus::AttackerWon => NavalResultAt::AttackerWon,
            NavalBattleStatus::DefenderWon => NavalResultAt::DefenderWon,
            NavalBattleStatus::Unknown => NavalResultAt::Unknown { reason: RESULT_NOT_RECORDED.to_owned() },
        }
    }

    pub fn fleets_at(&self, local_hour: i32, settled: bool, as_of: i32) -> (Option<i32>, [NavalFleetSide; 2]) {
        let reach = if settled { as_of } else { local_hour.min(as_of) };
        let mut found: Option<&NavalFleetRead> = None;
        for read in &self.fleet_reads {
            if read.hour > reach {
                break;
            }
            found = Some(read);
        }
        match found {
            Some(read) => (Some(read.hour), read.sides.clone()),
            None => (None, [NavalFleetSide::unknown(FLEETS_NOT_RECORDED), NavalFleetSide::unknown(FLEETS_NOT_RECORDED)]),
        }
    }

    pub fn named_ships_at(&self, local_hour: i32, settled: bool, as_of: i32) -> (Option<i32>, Vec<&NavalNamedShip>) {
        let reach = if settled { as_of } else { local_hour.min(as_of) };
        let ship_read = self.ship_read.filter(|&h| h <= reach).or_else(|| {
            self.named_ships
                .iter()
                .filter(|s| s.known_at <= reach)
                .map(|s| s.known_at)
                .max()
        });
        let mut ships: Vec<&NavalNamedShip> = self.named_ships.iter().filter(|s| s.known_at <= reach).collect();
        ships.sort_by(|a, b| a.sink_hour.cmp(&b.sink_hour).then_with(|| a.name.cmp(&b.name)));
        (ship_read, ships)
    }
}

fn escape_field(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.bytes() {
        if byte == b'%' || byte == b'|' || byte == b';' || byte == b'\n' || byte == b'\r' {
            out.push_str(&format!("%{byte:02X}"));
        } else {
            out.push(byte as char);
        }
    }
    out
}

fn unescape_field(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hi = (bytes[i + 1] as char).to_digit(16)?;
            let lo = (bytes[i + 2] as char).to_digit(16)?;
            out.push(((hi << 4) | lo) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

pub fn encode_fleet_side(side: &NavalFleetSide) -> String {
    let names = side.names.iter().map(|n| escape_field(n)).collect::<Vec<_>>().join(";");
    let unknown = side.unknown.as_deref().map(escape_field).unwrap_or_default();
    format!("fl:{names}|{unknown}")
}

pub fn decode_fleet_side(raw: &str) -> Option<NavalFleetSide> {
    let body = raw.strip_prefix("fl:")?;
    let (names_part, unknown_part) = body.split_once('|')?;
    let mut names = Vec::new();
    if !names_part.is_empty() {
        for part in names_part.split(';') {
            names.push(unescape_field(part)?);
        }
    }
    let unknown = if unknown_part.is_empty() {
        None
    } else {
        Some(unescape_field(unknown_part)?)
    };
    Some(NavalFleetSide { names, unknown })
}

pub fn encode_country_side(slots: &[u32], missing: Option<&str>) -> String {
    let ids = slots.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
    let why = missing.map(escape_field).unwrap_or_default();
    format!("cn:{ids}|{why}")
}

pub fn decode_country_side(raw: &str) -> Option<(Vec<u32>, Option<String>)> {
    let body = raw.strip_prefix("cn:")?;
    let (ids_part, why_part) = body.split_once('|')?;
    let mut slots = Vec::new();
    if !ids_part.is_empty() {
        for part in ids_part.split(',') {
            slots.push(part.parse().ok()?);
        }
    }
    let why = if why_part.is_empty() { None } else { Some(unescape_field(why_part)?) };
    Some((slots, why))
}
