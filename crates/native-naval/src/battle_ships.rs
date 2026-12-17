use std::collections::BTreeMap;

use replay_data::rows::NavalCombatShipRow;

use crate::detail::naval_battle::clean_text;

pub const LANES: usize = 6;
pub const LANE_KEYS: [&str; 5] = ["damage_dealt_light_guns", "damage_dealt_heavy_guns", "damage_dealt_torpedoes", "damage_dealt_depth_charges", "damage_dealt_air"];
pub const SHIPS_NOT_RECORDED: &str = "The battle's ships were not recorded at this hour";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ShipKey {
    Ship(u64),
    Convoy(u64),
    Unnamed { side: u8, position: u32 },
}

pub fn key_of(row: &NavalCombatShipRow, unnamed: u32) -> ShipKey {
    match (row.ship, row.convoy) {
        (0, 0) => ShipKey::Unnamed { side: row.side, position: unnamed },
        (0, convoy) => ShipKey::Convoy(convoy),
        (ship, _) => ShipKey::Ship(ship),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DamageFrom {
    pub source: u64,
    pub country: u32,
    pub damage: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ship {
    pub key: ShipKey,
    pub side: u8,
    pub owner: u32,
    pub name: Option<String>,
    pub class: Option<String>,
    pub sprite: Option<String>,
    pub convoy: bool,
    pub first_hour: i32,
    pub last_hour: i32,
    pub entered: i64,
    pub maximum: i64,
    pub base_organisation: i64,
    pub hit_points: i64,
    pub organisation: i64,
    pub received: [i64; LANES],
    pub sunk: Option<i32>,
    pub sunk_by: Option<String>,
    pub damage_from: Vec<DamageFrom>,
}

impl Ship {
    pub fn damage_taken(&self) -> i64 {
        self.received.iter().copied().fold(0_i64, i64::saturating_add)
    }

    pub fn damaged(&self) -> bool {
        self.sunk.is_none() && self.damage_taken() > 0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FleetSide {
    pub ships: u32,
    pub hit_points: i64,
    pub maximum: i64,
    pub organisation: i64,
    pub base_organisation: i64,
    pub received: [i64; LANES],
}

impl FleetSide {
    pub fn strength(&self) -> Option<i64> {
        ratio(self.hit_points, self.maximum)
    }

    pub fn organisation_share(&self) -> Option<i64> {
        ratio(self.organisation, self.base_organisation)
    }
}

pub fn ratio(part: i64, whole: i64) -> Option<i64> {
    (whole > 0).then(|| i64::try_from(i128::from(part) * 100_000 / i128::from(whole)).unwrap_or(0))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FleetHour {
    pub hour: i32,
    pub sides: Result<[FleetSide; 2], String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NavalShips {
    ships: Vec<Ship>,
    at: BTreeMap<ShipKey, usize>,
    hours: Vec<FleetHour>,
}

impl NavalShips {
    pub fn push(&mut self, hour: i32, rows: Result<&[NavalCombatShipRow], String>) {
        if self.hours.last().is_some_and(|held| held.hour >= hour) {
            return;
        }
        let rows = match rows {
            Ok(rows) => rows,
            Err(why) => {
                self.hours.push(FleetHour { hour, sides: Err(format!("{SHIPS_NOT_RECORDED}: {why}")) });
                return;
            }
        };
        if rows.is_empty() {
            return;
        }
        let mut unnamed = [0_u32; 2];
        let mut present = [0_u32; 2];
        let mut hit_points = [0_i64; 2];
        let mut organisation = [0_i64; 2];
        for row in rows {
            let side = usize::from(row.side.min(1));
            let key = key_of(row, unnamed[side]);
            if matches!(key, ShipKey::Unnamed { .. }) {
                unnamed[side] += 1;
            }
            let at = *self.at.entry(key).or_insert_with(|| {
                self.ships.push(Ship {
                    key,
                    side: row.side,
                    owner: row.owner,
                    name: clean_text(&row.name),
                    class: clean_text(&row.type_name),
                    sprite: clean_text(&row.sprite),
                    convoy: row.is_convoy != 0,
                    first_hour: hour,
                    last_hour: hour,
                    entered: row.strength,
                    maximum: 0,
                    base_organisation: 0,
                    hit_points: row.strength,
                    organisation: row.organisation,
                    received: [0; LANES],
                    sunk: None,
                    sunk_by: None,
                    damage_from: Vec::new(),
                });
                self.ships.len() - 1
            });
            let ship = &mut self.ships[at];
            ship.last_hour = hour;
            ship.maximum = ship.maximum.max(row.maximum_hit_points);
            ship.base_organisation = ship.base_organisation.max(row.base_organisation);
            ship.received = row.received_damage;
            if !row.damage_entries.is_empty() {
                ship.damage_from = row.damage_entries.iter().map(|entry| DamageFrom { source: entry.source, country: entry.country, damage: entry.damage }).collect();
            }
            let live = if ship.convoy { row.live_convoy } else { row.live_ship };
            if live == 0 {
                if ship.sunk.is_none() {
                    ship.sunk = Some(hour);
                }
                ship.hit_points = 0;
                ship.organisation = 0;
                if let Some(by) = clean_text(&row.sunk_by) {
                    ship.sunk_by = Some(by);
                }
            } else {
                ship.hit_points = row.strength;
                ship.organisation = row.organisation;
                present[side] += 1;
                hit_points[side] = hit_points[side].saturating_add(row.strength);
                organisation[side] = organisation[side].saturating_add(row.organisation);
            }
        }
        let mut sides = [FleetSide::default(); 2];
        for ship in &self.ships {
            let side = &mut sides[usize::from(ship.side.min(1))];
            side.maximum = side.maximum.saturating_add(ship.maximum);
            side.base_organisation = side.base_organisation.saturating_add(ship.base_organisation);
            for (total, lane) in side.received.iter_mut().zip(ship.received) {
                *total = total.saturating_add(lane);
            }
        }
        for side in 0..2 {
            sides[side].ships = present[side];
            sides[side].hit_points = hit_points[side];
            sides[side].organisation = organisation[side];
        }
        self.hours.push(FleetHour { hour, sides: Ok(sides) });
    }

    pub fn ships(&self) -> &[Ship] {
        &self.ships
    }

    pub fn hours(&self) -> &[FleetHour] {
        &self.hours
    }

    pub fn upto(&self, at: i32) -> &[FleetHour] {
        &self.hours[..self.hours.partition_point(|held| held.hour <= at)]
    }

    pub fn reached(&self) -> Option<i32> {
        self.hours.last().map(|held| held.hour)
    }

    pub fn ship(&self, key: ShipKey) -> Option<&Ship> {
        self.at.get(&key).map(|&at| &self.ships[at])
    }

    pub fn source(&self, handle: u64) -> Option<&Ship> {
        self.ship(ShipKey::Ship(handle))
    }

    pub fn sunk(&self, at: i32, side: u8) -> Vec<&Ship> {
        let mut out: Vec<&Ship> = self.ships.iter().filter(|ship| ship.side == side && ship.sunk.is_some_and(|hour| hour <= at)).collect();
        out.sort_by_key(|ship| (ship.sunk, ship.name.clone()));
        out
    }

    pub fn damaged(&self, side: u8) -> Vec<&Ship> {
        let mut out: Vec<&Ship> = self.ships.iter().filter(|ship| ship.side == side && ship.damaged()).collect();
        out.sort_by(|a, b| b.damage_taken().cmp(&a.damage_taken()).then_with(|| a.name.cmp(&b.name)));
        out
    }
}
