use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::Names;
use game_model::battle_link::{BattleKind, HourSpan};
use native_land::battle_forces::{self, LandForces};
use native_naval::battle_ships::NavalShips;
use native_world::battle_weather::{self, BattleWeather};
use replay_data::rows::{TableId, TableSchema, tables};
use replay_frame::frame::{DecodedFrame, TableView};
use viewer::embed::reader_frames::{Framed, Frames};

pub const CHUNK: i32 = 48;
pub const REGION_UNKNOWN: &str = "The battle's strategic region is not in the recording's map definitions";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Walk {
    pub kind: BattleKind,
    pub combat: u64,
    pub branch: u64,
    pub hours: HourSpan,
    pub region: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BattleRows {
    pub land: LandForces,
    pub naval: NavalShips,
    pub weather: BattleWeather,
    pub tactic_names: BTreeMap<String, String>,
    pub lane_names: Vec<Option<String>>,
    pub reached: Option<i32>,
    pub done: bool,
    pub failed: Option<String>,
}

impl BattleRows {
    pub fn tactic_name<'a>(&'a self, token: &'a str) -> &'a str {
        self.tactic_names.get(token).map_or(token, String::as_str)
    }
}

fn rows<T: TableSchema>(frame: &DecodedFrame) -> Result<&[T::Row], String> {
    match frame.tables[T::ID.index()].held() {
        TableView::Complete(rows) | TableView::Truncated { rows, .. } => rows.rows::<T>().ok_or_else(|| format!("{:?} rows do not match the table's schema", T::ID)),
        TableView::Unavailable { reason } => Err(reason.clone()),
        TableView::NotRecorded { .. } => Err(format!("{:?} is not recorded at this hour", T::ID)),
    }
}

fn keyed<T: TableSchema>(frame: &DecodedFrame, key: u64, key_of: impl Fn(&T::Row) -> u64) -> Result<Option<&T::Row>, String> {
    let rows = rows::<T>(frame)?;
    Ok(rows.binary_search_by_key(&key, key_of).ok().map(|at| &rows[at]))
}

fn tables_of(kind: BattleKind) -> &'static [TableId] {
    match kind {
        BattleKind::Land => &[TableId::LandCombatDetails, TableId::LandCombats, TableId::Divisions, TableId::WeatherRegions],
        BattleKind::Naval => &[TableId::NavalCombatShips, TableId::WeatherRegions],
    }
}

fn localise(names: &Names, token: &str) -> String {
    match names.text(token) {
        widget_data::TextValue::Known(text) => text.as_str().to_owned(),
        _ => token.to_owned(),
    }
}

impl BattleRows {
    pub fn take_hour(&mut self, walk: &Walk, hour: i32, framed: &Framed, names: &Names) {
        let frame = match framed {
            Framed::Frame(frame) => Some(frame.as_ref()),
            _ => None,
        };
        let why = match framed {
            Framed::Frame(_) => String::new(),
            Framed::Gap(why) | Framed::Refused(why) => why.clone(),
            Framed::NotReady => "The hour was not read".to_owned(),
        };
        let weather = match (frame, walk.region) {
            (Some(frame), Some(region)) => battle_weather::condition_at(rows::<tables::WeatherRegions>(frame), region),
            (None, _) => Err(why.clone()),
            (_, None) => Err(REGION_UNKNOWN.to_owned()),
        };
        match walk.kind {
            BattleKind::Land => {
                let hour_rows = match frame {
                    Some(frame) => battle_forces::HourRows {
                        details: keyed::<tables::LandCombatDetails>(frame, walk.combat, |row| row.combat),
                        combat: keyed::<tables::LandCombats>(frame, walk.combat, |row| row.id),
                        divisions: rows::<tables::Divisions>(frame),
                    },
                    None => battle_forces::HourRows { details: Err(why.clone()), combat: Err(why.clone()), divisions: Err(why.clone()) },
                };
                if let Some(forces) = battle_forces::forces_at(hour, &hour_rows) {
                    if let Ok(sides) = &forces.sides {
                        for side in sides {
                            if let Some(token) = side.tactic.as_ref().filter(|token| !self.tactic_names.contains_key(*token)) {
                                self.tactic_names.insert(token.clone(), localise(names, token));
                            }
                        }
                    }
                    self.land.push(forces);
                    self.weather.push(hour, weather);
                }
            }
            BattleKind::Naval => {
                let ships = frame.map_or_else(|| Err(why.clone()), |frame| {
                    rows::<tables::NavalCombatShips>(frame).map(|all| {
                        let first = all.partition_point(|row| row.combat < walk.combat);
                        let last = all.partition_point(|row| row.combat <= walk.combat);
                        &all[first..last]
                    })
                });
                let present = ships.as_ref().map_or(true, |rows| !rows.is_empty());
                self.naval.push(hour, ships);
                if present {
                    self.weather.push(hour, weather);
                }
            }
        }
        self.reached = Some(hour);
    }
}

pub fn walk(frames: &Frames, walk: &Walk, names: &Names, mut deliver: impl FnMut(Arc<BattleRows>) -> bool) {
    let mut held = BattleRows::default();
    if walk.kind == BattleKind::Naval {
        held.lane_names = native_naval::battle_ships::LANE_KEYS.iter().map(|key| match names.text(key) {
            widget_data::TextValue::Known(text) => Some(text.as_str().to_owned()),
            _ => None,
        }).collect();
    }
    let tables = tables_of(walk.kind);
    let mut first = walk.hours.first;
    while first <= walk.hours.last {
        let last = first.saturating_add(CHUNK - 1).min(walk.hours.last);
        for (hour, framed) in frames.hours(walk.branch, first..=last, tables, None) {
            held.take_hour(walk, hour, &framed, names);
        }
        held.done = last >= walk.hours.last;
        if !deliver(Arc::new(held.clone())) {
            return;
        }
        first = last.saturating_add(1);
    }
}
