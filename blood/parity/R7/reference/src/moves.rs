use crate::tell::{Lines, Tell, answer, answered, digest, list, made, maybe, yes};
use crate::world::{raws_of, links_of, some};
use replay_data::rows::{DivisionMovementRow, DivisionRow, tables};
use replay_derive::attack_derive::{self, Context, FrameInputs, Inputs, Terrain, preview};
use replay_derive::eta_derive::frame_terms::{FrameTerms, Geography, SubUnitContent};
use replay_derive::eta_derive::*;
use replay_frame::frame::DecodedFrame;
use std::collections::BTreeMap;

pub const LAND: u8 = engine_executable::native_values::province::LAND_FLAG;

pub struct Map;

impl SubUnitContent for Map {
    fn special_forces(&self, name: &[u8]) -> Result<bool, String> {
        let number = digest(&String::from_utf8_lossy(name));
        if number % 17 == 0 { Err("a unit nobody knows".to_owned()) } else { Ok(number % 3 == 0) }
    }
    fn sub_unit_types(&self, name: &[u8]) -> Result<u64, String> {
        let number = digest(&String::from_utf8_lossy(name));
        if number % 19 == 0 { Err("a unit without types".to_owned()) } else { Ok(number & 0xff) }
    }
}

impl Geography for Map {
    fn terrain_index(&self, province: u32) -> Option<i32> {
        (province % 211 != 0).then_some((province % 12) as i32)
    }
    fn terrain_flags(&self, province: u32) -> Option<u8> {
        let other = (made(u64::from(province), 1) as u8) & !LAND;
        (province % 197 != 0).then_some(if province % 13 == 0 { other } else { other | LAND })
    }
    fn terrain_movement(&self, index: i32) -> Option<i64> {
        (index != 11).then(|| (made(index as u64, 2) % 60_000) as i64 - 40_000)
    }
    fn crossing_kind(&self, from: u32, to: u32) -> Option<u8> {
        let kind = made(u64::from(from), u64::from(to)) % 9;
        (kind < 6).then_some(kind as u8)
    }
    fn region(&self, province: u32) -> Option<u32> {
        (province % 199 != 0).then_some(province % 330)
    }
}

pub fn province(id: u32) -> Option<ProvinceOperands> {
    if id % 189 == 0 {
        return None;
    }
    Some(ProvinceOperands { terrain_flags: Map.terrain_flags(id)?, terrain_index: Map.terrain_index(id)?, fort_positive: id % 9 == 0, state: id % 1000 })
}

pub fn distance(from: u32, to: u32) -> Option<i64> {
    let number = made(u64::from(from), u64::from(to));
    (number % 140 != 0).then_some((number % 900_000) as i64 + 10_000)
}

pub fn rules(which: u64) -> Defines {
    let whole = which % 3 != 2;
    Defines {
        embark_distance: 300_000,
        transport_scale: 80_000,
        invasion_speed: 250_000,
        outer_scale: 90_000,
        river_crossing_two: -25_000,
        river_crossing_three: -50_000,
        organisation: whole.then_some(OrganisationDefines { threshold: 25_000, penalty: -30_000 }),
        rail: whole.then_some(RailDefines { speed: [400_000, 100_000, 1_000_000, 250_000], maximum_level: 5 }),
        noncore_supply: if whole { [Some(-20_000), Some(-10_000)] } else { [None, Some(-10_000)] },
        combat_movement: whole.then_some(33_000),
    }
}

pub fn tell(tell: &mut Tell, at: &str, frame: &DecodedFrame) {
    tell.topic(at, "movement", |out| movement(out, frame));
    tell.topic(at, "infrastructure", |out| infrastructure(out, frame));
    tell.topic(at, "guns", |out| guns(out, frame));
    tell.topic(at, "attack", |out| attack(out, frame));
}

fn moving(frame: &DecodedFrame) -> Option<Vec<(&DivisionRow, &DivisionMovementRow)>> {
    let divisions = frame.complete::<tables::Divisions>().ok()?;
    let movements = frame.complete::<tables::DivisionMovement>().ok()?;
    let by_id: BTreeMap<u64, &DivisionRow> = divisions.iter().map(|row| (row.id, row)).collect();
    Some(movements.iter().filter_map(|row| Some((*by_id.get(&row.division)?, row))).collect())
}

fn movement(out: &mut Lines, frame: &DecodedFrame) {
    let Some(all) = moving(frame) else {
        out.say("no movement");
        return;
    };
    let terms = FrameTerms::new(frame);
    let places: Vec<usize> = (0..all.len()).collect();
    let on_the_way: Vec<usize> = places.iter().copied().filter(|&at| !all[at].1.path.is_empty()).collect();
    let mut asked = some(&places, 23, frame.hour);
    asked.extend(some(&on_the_way, 3, frame.hour));
    for at in asked {
        let (division, movement) = all[at];
        let defines = rules(division.id);
        let location = division.province;
        out.say(format!(
            "{} width {} organisation {} attrition {} {}",
            division.id,
            answer(&terms.panel_width(division)),
            answered(&terms.organisation(division, movement, &defines)),
            answered(&terms.attrition_supply(division, movement, 35_000, &Map)),
            answered(&terms.attrition_supply(division, movement, 100_000, &Map))
        ));
        out.say(format!(
            "panel {} {}",
            answer(&terms.panel_speed(division, movement, &Map, &defines, Ok(33_000))),
            answer(&terms.panel_speed(division, movement, &Map, &defines, Err("no battle".to_owned())))
        ));
        out.say(format!("progress {} {}", maybe(division_progress(movement, Some(location), province, distance, &defines)), maybe(division_progress(movement, None, province, distance, &defines))));
        let times = terms.with_terms(division, movement, &Map, &defines, |terms| {
            out.say(format!("terms {} {} {} {}", terms.modifier, maybe(terms.organisation), maybe(terms.fuel), maybe(terms.base_speed)));
            let mut from = location;
            for &to in &movement.path {
                out.say(match (terms.edge)(from, to) {
                    Ok(term @ EdgeTerm::Normal(_)) => format!("{from}-{to} on foot {} {}", answer(&edge_speed_with(|| Ok(400_000), from, to, terms, &defines)), matches!(term, EdgeTerm::Fixed(_))),
                    Ok(EdgeTerm::Scaled { speed, scale }) => format!("{from}-{to} scaled {speed} {scale}"),
                    Ok(EdgeTerm::Fixed(speed)) => format!("{from}-{to} fixed {speed}"),
                    Err(why) => format!("{from}-{to} !{why}"),
                });
                from = to;
            }
            estimate(movement, location, province, distance, terms, &defines)
        });
        out.say(match times {
            Ok((next, all)) => format!("times {next} {all}"),
            Err(why) => format!("times !{why}"),
        });
        let route = [location + 1, location + 2, location + 5];
        let time = terms.with_route_terms(division, movement, &route, &Map, &defines, |terms| estimate_route(movement, location, &route, province, distance, terms, &defines));
        out.say(format!("detour {}", answer(&time)));
    }
}

fn infrastructure(out: &mut Lines, frame: &DecodedFrame) {
    let terms = FrameTerms::new(frame);
    for province in some(&(0..14_000).collect::<Vec<u32>>(), 29, frame.hour) {
        out.say(format!("{province} {}", answer(&terms.infrastructure(province))));
    }
}

fn guns(out: &mut Lines, frame: &DecodedFrame) {
    use replay_data::rows::RailwayGunEtaOperands;
    let hour = frame.hour as u64;
    for gun in 0..200_u64 {
        let number = |which: u64| made(hour * 1000 + gun, which);
        let at = (number(1) % 13_000) as u32;
        let first = (number(2) % 5 != 0).then_some((number(3) % 13_000) as u32);
        let eta = || (number(4) % 7 != 0).then_some(RailwayGunEtaOperands { numerator: (number(5) % 2_000_000) as i64, current_speed: (number(6) % 700_000) as i64 - 20_000 });
        out.say(format!("{gun} {}", maybe(railway_gun_first_edge_of(gun, at, first, eta, province, distance, &rules(gun)))));
        out.say(format!("unit {}", maybe(unit_progress((number(7) % 5) as u32, (number(8) % 3_000_000) as i64, at, (number(9) % 13_000) as u32, province, distance, &rules(gun)))));
    }
}

struct Around;

impl Context for Around {
    fn terrain(&self, province: u32) -> attack_derive::Fact<Terrain> {
        let index = Map.terrain_index(province).ok_or("no terrain there")?;
        Ok(Terrain { index, attack: (made(index as u64, 21) % 60_000) as i64 - 40_000 })
    }
    fn crossing(&self, from: u32, to: u32) -> attack_derive::Fact<Option<u8>> {
        if (from + to) % 61 == 0 { Err("no such edge".to_owned()) } else { Ok(Map.crossing_kind(from, to)) }
    }
    fn region(&self, province: u32) -> attack_derive::Fact<Option<u32>> {
        if province % 67 == 0 { Err("no region known".to_owned()) } else { Ok(Map.region(province)) }
    }
    fn land_fort(&self, building_type: u32) -> attack_derive::Fact<i32> {
        if building_type % 23 == 0 { Err("no such building".to_owned()) } else { Ok((building_type % 4) as i32) }
    }
    fn night_factor(&self, province: u32) -> attack_derive::Fact<i64> {
        if province % 71 == 0 { Err("no sun known".to_owned()) } else { Ok((made(u64::from(province), 22) % 100_001) as i64) }
    }
    fn at_war(&self, receiver: u32, target: u32) -> attack_derive::Fact<bool> {
        if (receiver + target) % 73 == 0 { Err("no war known".to_owned()) } else { Ok(receiver != target) }
    }
}

fn attack(out: &mut Lines, frame: &DecodedFrame) {
    let Some(all) = moving(frame) else {
        out.say("no divisions");
        return;
    };
    let countries = links_of(frame).map(|links| raws_of(&links)).unwrap_or_default();
    let places: Vec<usize> = (0..all.len()).collect();
    for at in some(&places, 19, frame.hour) {
        let (division, movement) = all[at];
        let inputs = FrameInputs::new(frame, &Around, division.id);
        let from = division.province;
        let mut targets = vec![from + 1, from + 7, (made(division.id, 31) % 13_000) as u32, (made(division.id, 32) % 13_000) as u32];
        targets.extend(movement.path.first());
        for target in targets {
            let pairs = |held: &[attack_derive::Fact<i64>]| list(held.iter().map(answer));
            out.say(format!(
                "{} {from}>{target} {} {} {} {} {} {} {}",
                division.id,
                answer(&inputs.controller(target)),
                answer(&inputs.terrain_attack(target)),
                answered(&inputs.crossing(from, target)),
                yes(&inputs.has_snow(target)),
                answer(&inputs.fort_level(target)),
                answer(&inputs.fort_base(target)),
                answer(&inputs.night_factor(target))
            ));
            out.say(match inputs.commander(target) {
                Ok(Some(held)) => format!("led {}", pairs(&[held.terrain, held.river, held.fort, held.snow, held.night])),
                Ok(None) => "led by nobody".to_owned(),
                Err(why) => format!("led !{why}"),
            });
            out.say(answer(&inputs.region_weather(target).map(|held| maybe(held.map(list)))));
            out.say(match preview(&inputs, from, target) {
                Ok(Some(held)) => format!("preview {} | {}", list(held.rows.iter().map(|row| format!("{:x}:{}", row.kind, row.value))), list(held.refusals.iter().map(|(name, why)| format!("{name}!{why}")))),
                Ok(None) => "no attack".to_owned(),
                Err(why) => format!("preview !{why}"),
            });
        }
        let pairs = |held: &[attack_derive::Fact<i64>]| list(held.iter().map(answer));
        out.say(match inputs.scalars() {
            Ok(held) => format!("own {} {} {} {}", pairs(&held.river), pairs(&held.fort), answer(&held.snow), answer(&held.night)),
            Err(why) => format!("own !{why}"),
        });
        out.say(match inputs.defines() {
            Ok(held) => format!("rules {}", pairs(&[held.river_small, held.river_large, held.night, held.fort])),
            Err(why) => format!("rules !{why}"),
        });
        out.say(format!("{} {} {}", answer(&inputs.weather_factor()), answer(&inputs.night_modifier()), yes(&inputs.enemy_air())));
        let (a, b) = (countries[at % countries.len()], countries[(at * 7 + 3) % countries.len()]);
        out.say(format!("{} {} {}", yes(&inputs.same_country(a, b)), yes(&inputs.same_country(a, a)), yes(&inputs.at_war(b))));
    }
}
