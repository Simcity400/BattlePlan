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

#[cfg(test)]
mod tests {
    use replay_data::rows::NavalCombatDamage;

    use super::*;

    fn row(side: u8, slot: u32, ship: u64, convoy: u64, name: &str, hp: i64, max: i64, org: i64, base: i64) -> NavalCombatShipRow {
        NavalCombatShipRow {
            combat: 1,
            side,
            battle_slot: slot,
            ship,
            convoy,
            is_convoy: u8::from(ship == 0),
            name: name.as_bytes().to_vec(),
            type_name: b"Basic Destroyer".to_vec(),
            sprite: b"destroyer".to_vec(),
            strength: hp,
            maximum_hit_points: max,
            organisation: org,
            base_organisation: base,
            live_ship: u8::from(ship != 0),
            live_convoy: u8::from(ship == 0),
            ..NavalCombatShipRow::default()
        }
    }

    fn sunk(mut row: NavalCombatShipRow, by: &str) -> NavalCombatShipRow {
        row.live_ship = 0;
        row.live_convoy = 0;
        row.strength = 0;
        row.maximum_hit_points = 0;
        row.organisation = 0;
        row.base_organisation = 0;
        row.sunk_by = by.as_bytes().to_vec();
        row
    }

    #[test]
    fn damage_lanes_sum_per_side_and_a_sunk_ship_keeps_its_earlier_maximum() {
        let mut first = row(0, 0, 11, 0, "USS Ward", 1_000_000, 1_000_000, 500_000, 500_000);
        first.received_damage = [100_000, 0, 0, 0, 0, 0];
        let mut other = row(1, 0, 21, 0, "Z 1", 800_000, 1_000_000, 300_000, 600_000);
        other.received_damage = [0, 50_000, 200_000, 0, 0, 0];
        other.damage_entries = vec![NavalCombatDamage { source: 11, country: 68, damage: 250_000 }];
        let mut ships = NavalShips::default();
        ships.push(10, Ok(&[first.clone(), other.clone()]));
        let mut gone = sunk(other.clone(), "USS Ward");
        gone.received_damage = [0, 50_000, 900_000, 0, 0, 0];
        first.received_damage = [300_000, 0, 0, 0, 0, 0];
        ships.push(11, Ok(&[first, gone]));
        let [attacker, defender] = ships.hours()[1].sides.clone().expect("read");
        assert_eq!(attacker.received, [300_000, 0, 0, 0, 0, 0]);
        assert_eq!(defender.received, [0, 50_000, 900_000, 0, 0, 0], "the sunk ship's damage stays in its side's total");
        assert_eq!((defender.hit_points, defender.maximum), (0, 1_000_000), "strength is measured against every ship seen so far");
        assert_eq!(defender.strength(), Some(0));
        assert_eq!(defender.organisation_share(), Some(0));
        let z1 = ships.ship(ShipKey::Ship(21)).unwrap();
        assert_eq!((z1.sunk, z1.maximum, z1.entered), (Some(11), 1_000_000, 800_000));
        assert_eq!(z1.sunk_by.as_deref(), Some("USS Ward"));
        assert_eq!(z1.damage_from, [DamageFrom { source: 11, country: 68, damage: 250_000 }], "the last recorded damage entries are kept");
        assert_eq!(ships.source(11).and_then(|ship| ship.name.as_deref()), Some("USS Ward"), "a damage source is named through the battle's own ships");
        assert_eq!(ships.sunk(11, 1).len(), 1);
        assert!(ships.sunk(10, 1).is_empty(), "a ship sunk after the playhead is not listed yet");
        assert_eq!(ships.damaged(0).len(), 1);
        assert!(ships.damaged(1).is_empty(), "a sunk ship is not listed as damaged");
    }

    #[test]
    fn convoys_without_ship_handles_are_counted_one_by_one() {
        let mut ships = NavalShips::default();
        let a = row(1, 3, 0, 900, "", 100_000, 100_000, 0, 0);
        let b = row(1, 4, 0, 901, "", 100_000, 100_000, 0, 0);
        ships.push(5, Ok(&[a.clone(), b.clone()]));
        ships.push(6, Ok(&[b, sunk(a, "U-47")]));
        assert_eq!(ships.ships().len(), 2, "two convoys sharing ship 0 stay two convoys across hours, keyed by their convoy handles");
        assert_eq!(ships.ship(ShipKey::Convoy(900)).and_then(|ship| ship.sunk), Some(6));
        assert_eq!(ships.hours()[1].sides.as_ref().unwrap()[1].ships, 1);
        let mut loose = NavalShips::default();
        loose.push(5, Ok(&[row(1, 3, 0, 0, "", 1, 1, 0, 0), row(1, 4, 0, 0, "", 1, 1, 0, 0)]));
        assert_eq!(loose.ships().len(), 2, "convoys with no handle at all are told apart by their place in the hour");
    }

    #[test]
    fn an_unread_hour_is_named_and_an_empty_hour_is_left_out() {
        let mut ships = NavalShips::default();
        ships.push(3, Err("NavalCombatShips not recorded".into()));
        ships.push(4, Ok(&[]));
        assert_eq!(ships.hours().len(), 1);
        assert!(ships.hours()[0].sides.as_ref().is_err_and(|why| why.contains("NavalCombatShips")));
        assert_eq!(FleetSide::default().strength(), None, "no ship seen is no strength, not zero");
    }
}
