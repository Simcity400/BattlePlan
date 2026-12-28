use crate::moves::rules;
use crate::tell::{Lines, Tell, answer, answered, bit, digest, list, made, maybe, word_behind, yes};
use engagement_fold::engaged::{Ambiguity, Continuity, Engaged};
use engagement_fold::fold::continuity;
use engagement_fold::icons::{Kept, engaged_seen};
use engagement_fold::naval_icons::{CensusMember, censuses_of, convoy_variant};
use map_display_data::color_list::ColorList;
use map_display_data::landscape::*;
use map_display_data::retained::Retained;
use map_display_data::value_index::ValueIndex;
use playhead::Clock;
use replay_country_names::country_names::flag_keys;
use replay_data::rows::NavalRegionalMineRow;
use replay_derive::directed_war_derive::ReceiverWars;
use replay_derive::eta_derive::*;
use replay_derive::naval_mission_derive as missions;
use replay_derive::visibility::{AccessLinks, Families, ProvinceAccess, Relations, active_war, intel_fraction};
use replay_derive::{air_mission_counts, air_region_derive, attack_derive, naval_dominance_derive, naval_mine_levels, naval_region_control};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

const ODD: [i64; 11] = [0, 1, -1, 100_000, -100_000, 99_999, 4_294_967_295, i64::MAX, i64::MIN, i64::MIN + 1, i64::MAX - 1];

fn wide(seed: u64, which: u64) -> i64 {
    let number = made(seed, which);
    if number % 8 == 0 {
        return ODD[(number / 8 % 11) as usize];
    }
    let span = 10_u64.pow((number % 12 + 1) as u32);
    (number / 16 % (2 * span)) as i64 - span as i64
}

fn small(seed: u64, which: u64, span: u64, offset: i64) -> i64 {
    (made(seed, which) % span) as i64 - offset
}

pub fn pure(options: &[String], from: u64, count: u64) -> String {
    let mut tell = Tell::new(options);
    for seed in from..from + count {
        let at = format!("seed {seed}");
        let mut topic = |name: &str, of: fn(&mut Lines, u64)| tell.topic(&at, name, |out| (0..40).for_each(|round| of(out, seed * 1000 + round)));
        topic("dominance", dominance);
        topic("naval", naval);
        topic("speed", speed);
        topic("fight", fight);
        topic("air", air);
        topic("flags", flags);
        topic("relations", relations);
        topic("mines", mines);
        topic("modes", modes);
        topic("colours", colours);
        topic("playhead", playhead);
        topic("words", words);
        topic("censuses", made_censuses);
    }
    let _ = word_behind;
    tell.out
}

fn fixed(seed: u64, file: &str, name: &str) -> Result<i64, String> {
    let number = made(seed, digest(name) ^ digest(file));
    if number % 97 == 0 { Err(format!("{file}.{name} is not there")) } else { Ok((number % 300_000) as i64 - 50_000) }
}

fn dominance(out: &mut Lines, seed: u64) {
    use naval_dominance_derive::*;
    let defines = match Defines::read(|file, name| fixed(seed, file, name)) {
        Ok(held) => held,
        Err(why) => {
            out.say(format!("!{why}"));
            return;
        }
    };
    let raw = std::array::from_fn(|at| wide(seed, 10 + at as u64));
    let counts = BuildingCounts { naval_base: small(seed, 20, 50, 10) as i32, air_base: small(seed, 21, 50, 10) as i32, radar: small(seed, 22, 50, 10) as i32 };
    let all = sources(wide(seed, 31), wide(seed, 32), wide(seed, 33), wide(seed, 34), wide(seed, 35));
    out.say(format!(
        "{} {} {} {}",
        ship_power(raw, defines),
        strike_effect(wide(seed, 30), small(seed, 36, 12, 2) as i32, defines),
        list(counts.modifiers(defines)),
        building_factor(counts.modifiers(defines))
    ));
    out.say(list([all.patrol, all.strike_multiplier, all.enemy_raiding, all.building_multiplier, all.target]));
    let odd = [wide(seed, 40), wide(seed, 41), wide(seed, 42)];
    out.say(building_factor(odd).to_string());
}

fn naval(out: &mut Lines, seed: u64) {
    let defines = match missions::Defines::read(|file, name| fixed(seed, file, name)) {
        Ok(held) => held,
        Err(why) => {
            out.say(format!("!{why}"));
            return;
        }
    };
    let some = |which: u64| wide(seed, which);
    let place = (made(seed, 1) % 3 != 0).then(|| missions::Location { terrain: some(2), weather: some(3), weather_reduction: some(4), local: some(5) });
    let staff: Vec<i64> = (0..made(seed, 6) % 4).map(|at| some(7 + at)).collect();
    out.say(missions::combined(some(11), place, some(12), staff).to_string());
    out.say(missions::headquarters_sum([some(13), some(14), some(15), some(16)]).to_string());
    out.say(missions::weather_reduction(some(17)).to_string());
    let classes: Vec<(i32, i64)> = (0..made(seed, 18) % 5).map(|at| (small(seed, 19 + at, 9, 2) as i32, small(seed, 29 + at, 400_000, 200_000))).collect();
    out.say(missions::terrain_mean(classes).to_string());
    out.say(missions::fuel_fraction(some(35), some(36)).to_string());
    out.say(missions::underway_bonus(small(seed, 37, 20, 2) as i32, small(seed, 38, 20, 2) as i32, some(39), some(40)).to_string());
    out.say(missions::mission_range(some(41), some(42), some(43), some(44), some(45), some(46), some(47), some(48)).to_string());
    let coordination = small(seed, 49, 200_000, 50_000);
    out.say(format!("{} {} {}", missions::escort_capacity(coordination, &defines), missions::escort_region_ratio(coordination, &defines), missions::raid_region_ratio(coordination, &defines)));
    let shares: Vec<missions::EscortShare> = (0..made(seed, 50) % 5).map(|at| missions::EscortShare { ships: small(seed, 51 + at, 20, 0) as u32, capacity: small(seed, 61 + at, 3_000_000, 100_000) }).collect();
    let span = small(seed, 70, 12, 1) as i32;
    out.say(missions::escort_efficiency(shares, small(seed, 71, 500, 10) as i32, small(seed, 72, 200_000, 50_000), small(seed, 73, 400_000, 1000), [0, span], &defines).to_string());
    out.say(missions::raiding_efficiency(made(seed, 74) % 5 != 0, [0, span], small(seed, 75, 60, 5) as i32, small(seed, 76, 400_000, 1000), small(seed, 77, 200_000, 50_000), small(seed, 78, 200_000, 50_000), &defines).to_string());
    let registered: Vec<missions::Registration> = (0..made(seed, 80) % 7).map(|at| missions::Registration { kind: made(seed, 81 + at) as u32 % 12, fleet: made(seed, 91 + at) % 4, convoys: small(seed, 101 + at, 9, 2) as i32 }).collect();
    let mut asked = Vec::new();
    let ledger = missions::escort_ledger(&registered, |at| {
        asked.push(at);
        if made(seed, 110 + at as u64) % 11 == 0 { Err("no efficiency") } else { Ok(small(seed, 120 + at as u64, 200_000, 50_000)) }
    });
    out.say(format!("{} asked {}", answer(&ledger), list(asked)));
    out.say(missions::raiding_ledger((0..made(seed, 130) % 5).map(|at| some(131 + at))).to_string());
    let presence = missions::presence(made(seed, 140) % 4 != 0, small(seed, 141, 50, 5) as i32, small(seed, 142, 50, 5) as i32);
    out.say(format!("{presence} {} {}", missions::escort_shown(some(143), presence), bit(missions::escort_alert(some(144), presence, &defines))));
}

fn speed(out: &mut Lines, seed: u64) {
    let some = |which: u64| wide(seed, which);
    let near = |which: u64| small(seed, which, 300_000, 150_000);
    let entry = (made(seed, 1) % 3 != 0).then(|| some(2));
    out.say(combat_base(entry, some(3)).to_string());
    let modifiers = CommonModifiers {
        combat_base: (made(seed, 4) % 4 == 0).then(|| near(5)),
        country_speed: near(6),
        leader_speed: near(7),
        armour_speed: [near(8), near(9)],
        country_attack_speed: near(10),
        state_speed: near(11),
        state_attack_speed: near(12),
        unit_speed: near(13),
        noncore: near(14),
        weather: [near(15), near(16), near(17), near(18)],
    };
    out.say(common_modifier(&modifiers, made(seed, 19) % 2 == 0, some(20), some(21), some(22), some(23)).to_string());
    let days = |which: u64| small(seed, which, 40, 5) as i32;
    let operands = SupplyOperands { grace_maximum: small(seed, 24, 600_000, 1000), grace_remaining: small(seed, 25, 600_000, 1000), ratio: small(seed, 26, 130_000, 10_000), days: days(27), supply_days: days(28), supply_grace: days(29), penalty: near(30) };
    let share = || if made(seed, 31) % 5 == 0 { Err("nobody counted them".to_owned()) } else { Ok(small(seed, 32, 100_001, 0)) };
    let special = if made(seed, 33) % 3 == 0 { [0, 0] } else { [near(34), near(35)] };
    out.say(answer(&supply_severity(&operands, &SupplyFactors { country: near(36), leader: near(37), special_forces: special, share: &share })));
    out.say(answered(&fuel_factor(some(38), some(39), some(40), some(41))));
    out.say(answered(&fuel_factor(small(seed, 42, 3_000_000, 0), small(seed, 43, 300_000, 0), small(seed, 44, 3_000_000, 0), small(seed, 45, 100_000, 0))));
    let term = match made(seed, 46) % 3 {
        0 => EdgeTerm::Fixed(some(47)),
        _ => EdgeTerm::Scaled { speed: small(seed, 48, 3_000_000, 0), scale: near(49) },
    };
    let edge = |_, _| Ok(term);
    let terms = SpeedTerms { modifier: near(50), edge: &edge, organisation: (made(seed, 51) % 2 == 0).then(|| near(52)), fuel: (made(seed, 53) % 2 == 0).then(|| near(54)), base_speed: (made(seed, 55) % 3 != 0).then(|| small(seed, 56, 900_000, 0)) };
    out.say(answer(&edge_speed_with(|| base_speed(&terms), 1, 2, &terms, &rules(seed))));
}

fn fight(out: &mut Lines, seed: u64) {
    let some = |which: u64| wide(seed, which);
    out.say(list(attack_derive::river([some(1), some(2)], some(3), some(4))));
    out.say(maybe(attack_derive::fort([some(5), some(6)], some(7), small(seed, 8, 13, 2) as i32, some(9)).map(list)));
    out.say(list(attack_derive::weather([some(10), some(11)], some(12))));
    out.say(attack_derive::night(some(13), some(14), some(15), some(16)).to_string());
    out.say(replay_combat::land::attacker_progress(some(17), some(18)).to_string());
    out.say(replay_combat::land::attacker_progress(small(seed, 19, 900_000, 0), small(seed, 20, 900_000, 0)).to_string());
    out.say(answer(&intel_fraction(some(21), some(22))));
    out.say(yes(&active_war([(made(seed, 23) % 3) as u8, (made(seed, 24) % 3) as u8])));
    out.say(answer(&naval_region_control::share(some(25), some(26))));
    out.say(answer(&naval_region_control::control(some(27), some(28), some(29), some(30))));
    let near = |which: u64| small(seed, which, 900_000, 0);
    out.say(format!("{} {}", answer(&naval_region_control::share(near(31), near(32))), answer(&naval_region_control::control(near(33), near(34), near(35), near(36) / 9))));
}

fn air(out: &mut Lines, seed: u64) {
    let hour = 60_759_371 + small(seed, 1, 5000, 100) as i32;
    out.say(format!("{} {}", maybe(air_region_derive::last_pass(hour)), air_region_derive::cutoff(hour, small(seed, 2, 2000, 10) as i32)));
    let visited = |pass: i32| match made(seed, pass as u64) % 9 {
        0 => Err(format!("nobody saw {pass}")),
        1 | 2 => Ok(true),
        _ => Ok(false),
    };
    out.say(answered(&air_region_derive::visiting_pass(hour, hour - small(seed, 3, 400, 20) as i32, visited)));
    out.say(yes(&air_region_derive::pass_visited(hour, made(seed, 4) % 2 == 0, made(seed, 5) % 2 == 0)));
    let mut counts = [-1; air_mission_counts::MISSIONS];
    for at in 0..5 {
        air_mission_counts::count_of(&mut counts, small(seed, 10 + at, 200, 1) as i32, made(seed, 20 + at) as u32 & made(seed, 30 + at) as u32);
    }
    out.say(list(counts));
    let records: Vec<[i64; 89]> = (0..12).map(|row| std::array::from_fn(|column| wide(seed, 1000 + row * 89 + column as u64) / 4)).collect();
    let current = (made(seed, 40) % 13) as usize;
    out.say(list((0..89).step_by(7).map(|channel| replay_combat::air::channel_total(&records, current, made(seed, 41) % 2 == 0, channel))));
    out.say(replay_combat::air::window_sum(records[0]).to_string());
}

fn flags(out: &mut Lines, seed: u64) {
    let all = [Engaged::Yes, Engaged::No, Engaged::Unknown, Engaged::Ambiguous(Ambiguity::Scope), Engaged::Ambiguous(Ambiguity::Order)];
    let pick = |which: u64| all[(made(seed, which) % 5) as usize];
    let (first, second) = (pick(1), pick(2));
    out.say(format!("{} {} {} {}", first.code(), second.code(), first.either(second).code(), maybe(engaged_seen(first))));
    out.say(format!("{} | {}", Ambiguity::Scope.reason(), Ambiguity::Order.reason()));
    let kept = [Kept::Frame(made(seed, 3) as u32 % 900), Kept::Fresh, Kept::Unobserved, Kept::Undecided, Kept::Unindexed][(made(seed, 4) % 5) as usize];
    out.say(format!("{} {}", kept.number(), kept.limitation(["land", "sea"][(seed % 2) as usize])));
    let hour = 500 + small(seed, 5, 6, 3) as i32;
    let last = (made(seed, 6) % 5 != 0).then_some((500, made(seed, 7) % 2 == 0));
    let load = (made(seed, 8) % 3 == 0).then_some(500 + small(seed, 9, 6, 3) as i32);
    out.say(match continuity(last, hour, load, made(seed, 10) % 4 == 0) {
        Continuity::Load => "load",
        Continuity::Next => "next",
        Continuity::Gap => "gap",
    });
    let word = |which: u64| ["", "GER", "SOV", "D01"][(made(seed, which) % 4) as usize];
    let selected = (made(seed, 11) % 3 != 0).then(|| word(12));
    let group = (made(seed, 13) % 3 != 0).then(|| ["", "neutrality", "fascism"][(made(seed, 14) % 3) as usize]);
    out.say(flag_keys(selected, word(15), group).join("|"));
}

fn relations(out: &mut Lines, seed: u64) {
    let links: BTreeMap<u32, u32> = (0..14_u32).filter(|raw| made(seed, u64::from(*raw)) % 23 != 0).map(|raw| (raw + 100, raw % 11)).collect();
    let raw = |which: u64| 100 + (made(seed, which) % 14) as u32;
    let factions: Vec<(u32, u64)> = (0..made(seed, 30) % 7).map(|at| (raw(31 + at), made(seed, 41 + at) % 3)).collect();
    let pairs = |count: u64, base: u64| -> Vec<(u32, u32)> { (0..made(seed, count) % 6).map(|at| (raw(base + at), raw(base + 20 + at))).collect() };
    let (wars, subjects) = (pairs(50, 60), pairs(51, 100));
    let slots: Vec<u32> = (0..12).collect();
    match Relations::from_pairs(factions.clone(), wars.clone(), subjects, &links) {
        Err(why) => out.say(format!("!{why}")),
        Ok(held) => {
            let rows: Vec<(u32, u32, u8)> = (0..made(seed, 140) % 9).map(|at| (raw(141 + at), (made(seed, 151 + at) % 11) as u32, made(seed, 161 + at) as u8)).collect();
            let access = AccessLinks::from_rows(rows, &links);
            for &a in &slots {
                out.say(format!("{a} {} {}", list(held.enemies(a)), list(slots.iter().filter(|&&b| held.shared(a, b)))));
                if let Ok(access) = &access {
                    out.say(format!("{} {} {}", list(slots.iter().filter(|&&b| access.military(a, b))), list(slots.iter().filter(|&&b| access.docking(a, b))), list(slots.iter().filter(|&&b| held.known_port(access, a, b)))));
                    for at in 0..6 {
                        let one = |which: u64| (made(seed, which + at) % 4 != 0).then(|| (made(seed, which + 10 + at) % 11) as u32);
                        let province = ProvinceAccess { lake: made(seed, 200 + at) % 5 == 0, sea: made(seed, 210 + at) % 3 == 0, state_owner: one(220), controller: one(240) };
                        out.say(bit(held.province_access(access, a, province)));
                    }
                }
            }
            if let Err(why) = access {
                out.say(format!("!{why}"));
            }
        }
    }
    let known: BTreeMap<u32, u64> = factions.iter().filter_map(|(raw, faction)| Some((*links.get(raw)?, *faction))).collect();
    let families = Families::from_parts(known, wars.iter().map(|(a, b)| (a % 11, b % 11)));
    for &a in &slots {
        out.say(format!("{} {}", list(families.partners(a)), list(slots.iter().filter(|&&b| families.counter_shared(a, b)))));
    }
    for &slot in &slots {
        let numbers = links.iter().filter(|(_, held)| **held == slot).map(|(raw, _)| *raw);
        out.say(answer(&ReceiverWars::from_pairs(wars.iter().copied(), numbers, |raw| links.get(&raw).copied(), slot).map(|held| list(held.targets()))));
    }
}

fn mines(out: &mut Lines, seed: u64) {
    let links: BTreeMap<u32, u32> = (0..6_u32).map(|raw| (raw + 100, raw % 5)).collect();
    let mut rows = Vec::new();
    for country in 0..6_u32 {
        if made(seed, u64::from(country)) % 5 == 0 {
            continue;
        }
        let count = small(seed, 10 + u64::from(country), 5, 0) as u32;
        if made(seed, 20 + u64::from(country)) % 7 != 0 {
            rows.push(NavalRegionalMineRow { country: country + 100, kind: 0, region: count, amount: i64::from(made(seed, 30 + u64::from(country)) % 60 == 0) });
        }
        for region in 0..count {
            let number = made(seed, 100 + u64::from(country) * 10 + u64::from(region));
            if number % 19 != 0 {
                rows.push(NavalRegionalMineRow { country: country + 100, kind: 1, region, amount: small(number, 1, 1_000_000, 100) });
            }
        }
    }
    match naval_mine_levels::Levels::from_rows(&rows, &links) {
        Err(why) => out.say(format!("!{why}")),
        Ok(held) => {
            for country in 99..107 {
                out.say(list((0..6).map(|region| answer(&held.amount(country, region)))));
            }
        }
    }
}

fn made_censuses(out: &mut Lines, seed: u64) {
    let members = (0..made(seed, 1) % 14).map(|at| {
        let number = made(seed, 2 + at);
        CensusMember {
            combat: number % 3,
            side: (number / 8 % 2 + u64::from(number / 16 % 40 == 0)) as u8,
            ship: number / 1024 % 1000,
            member_source: u8::from(number / 4096 % 5 == 0),
            group_index: if number / 32768 % 6 == 0 { u32::MAX } else { 4 },
            live_convoy: u8::from(number / 262_144 % 3 == 0),
            live_ship: u8::from(number / 1_048_576 % 3 != 0),
            formation_flags: [0, 128, 64, 256, 192, 384][(number / 8_388_608 % 6) as usize],
        }
    });
    for (combat, held) in censuses_of(members) {
        out.say(format!("{combat} {}", answer(&held.map(|sides| format!("{} {}", list(sides.map(|side| format!("{}/{}/{}", side.other, side.submarines, side.convoys))), bit(convoy_variant(sides)))))));
    }
}

fn style(seed: u64, which: u64) -> Style {
    let number = made(seed, which);
    Style { color: (number as u32).to_le_bytes(), pulse: number % 3 == 0, fill: (number % 1000) as f32 / 7.0 }
}

fn layer(seed: u64, which: u64) -> Option<ModeLayer> {
    if made(seed, which) % 4 == 0 {
        return None;
    }
    let region_of: Vec<u32> = (0..20).map(|at| (made(seed, which * 100 + at) % 4) as u32).collect();
    let styles = ValueIndex::try_from_iter((1..4).map(|key| (key, style(seed, which + u64::from(key))))).expect("styles");
    Some(ModeLayer { region_of: region_of.into(), styles, thickness: (made(seed, which + 9) % 2 == 0).then_some(1.5), gradient: Some(which as u8), channel: [0.25, which as f32] })
}

fn style_told(held: Style) -> String {
    format!("{}/{}/{:08x}", list(held.color), bit(held.pulse), held.fill.to_bits())
}

fn layer_told(held: &Option<ModeLayer>) -> String {
    let Some(held) = held else { return "-".to_owned() };
    format!(
        "[{}] {} {} {} {}",
        list(held.region_of.iter()),
        list(held.styles.iter().map(|(key, style)| format!("{key}={}", style_told(*style)))),
        maybe(held.thickness.map(f32::to_bits)),
        maybe(held.gradient),
        list(held.channel.map(f32::to_bits))
    )
}

fn program(seed: u64, which: u64) -> LayerProgram {
    let mut targets: BTreeMap<TargetId, TargetOp> = BTreeMap::new();
    for at in 0..made(seed, which) % 6 {
        let number = made(seed, which * 50 + at);
        let small = (number / 8 % 6) as u32;
        let id = match number % 3 {
            0 => TargetId::Country(small),
            1 => TargetId::State(small),
            _ => TargetId::Portion { state: small, controller: (number / 64 % 3) as u32 },
        };
        let provinces = ProvinceIds(ValueIndex::try_from_iter((0..number / 512 % 5).map(|step| (small + step as u32 * 3 + (number / 100_000 % 2) as u32, ()))).expect("provinces"));
        let operation = match number / 4096 % 4 {
            0 | 1 => ColourOp::Keep {},
            2 => ColourOp::Set { style: style(number, 1) },
            _ => ColourOp::Clear {},
        };
        targets.insert(id, TargetOp { id, provinces, operation });
    }
    LayerProgram {
        targets: TargetPrograms(ValueIndex::try_from_iter(targets.into_iter().map(|(id, target)| (id, Retained::new(target)))).expect("targets")),
        refusals: if made(seed, which + 1) % 5 == 0 { vec![format!("refusal {which}")] } else { Vec::new() },
        refused: made(seed, which + 2) % 9 == 0,
    }
}

fn closed(seed: u64, which: u64) -> ClosedLayer {
    let kind = match made(seed, which + 3) % 3 {
        0 => NativeLayer::Country {},
        1 => NativeLayer::States {},
        _ => NativeLayer::Diplomacy {},
    };
    match made(seed, which) % 6 {
        0 => ClosedLayer::Empty {},
        1 | 2 => ClosedLayer::Game { kind, layer: layer(seed, which + 5), warnings: vec![format!("warning {which}")] },
        _ => ClosedLayer::Colour { program: program(seed, which + 7), settings: ColourSettings { thickness: Some(0.5), gradient: None, channel: [0.1, 0.2], province_count: 12 } },
    }
}

fn modes(out: &mut Lines, seed: u64) {
    let mut held: Option<Arc<ColourState>> = None;
    for step in 0..6_u64 {
        let now = seed * 7 + step;
        let projection = ModeProjection::Scripted {
            program: ScriptedProjection {
                mode: format!("mode {}", u64::from(step == 4)),
                hour: 60_000_000 + (made(now, 1) % 3) as i32 * 8,
                update_daily: made(now, 2) % 2 == 0,
                forced: if made(now, 3) % 7 == 0 { RefreshDecision::Refused { reason: "no occurrence".to_owned() } } else { RefreshDecision::Value { forced: made(now, 4) % 2 == 0 } },
                refresh: None,
                political: [0.5, 0.75],
                layers: [closed(now, 1000), closed(now, 2000)],
            },
        };
        let fill = apply_mode(&projection, held.as_deref()).expect("a fill");
        let draw = fill.draw.as_ref().expect("a picture");
        out.say(format!("{:?} {:?} {}", draw.channels[0], draw.channels[1], fill.warnings.join("|")));
        out.say(format!("{} | {} | {}", layer_told(&draw.country), layer_told(&draw.layer), layer_told(&draw.second)));
        out.say(list(draw.channel_constants().map(|pair| maybe(pair.map(|pair| list(pair.map(f32::to_bits)))))));
        for layer in fill.colour.iter().flat_map(|colour| &colour.layers) {
            out.say(format!("{} {}", bit(layer.refused), layer.refusals.join("|")));
            for (id, border) in &layer.borders {
                let id = match id {
                    TargetId::Country(id) => format!("c{id}"),
                    TargetId::State(id) => format!("s{id}"),
                    TargetId::Portion { state, controller } => format!("p{state}/{controller}"),
                };
                out.say(format!("{id} [{}] {}", list(&border.provinces), maybe(border.style.map(style_told))));
            }
        }
        if fill.colour.is_some() {
            held = fill.colour.clone();
        }
    }
}

fn colours(out: &mut Lines, seed: u64) {
    let part = |which: u64| small(seed, which, 2000, 700) as f32 / 37.0;
    let count = [10, 15, 25, 5, 12][(made(seed, 1) % 5) as usize];
    let mut value = part(2);
    let colours: Vec<f32> = (0..count)
        .map(|at| {
            if at % 5 != 0 {
                return part(100 + at);
            }
            value += (made(seed, 200 + at) % 4) as f32 * 0.7;
            value
        })
        .collect();
    let all = ColorList(colours);
    for at in 0..8 {
        let asked = if at == 7 { f32::NAN } else { part(2) + small(seed, 300 + at, 100, 20) as f32 / 10.0 };
        out.say(list(all.color(asked).map(f32::to_bits)));
    }
    let attributes = Attributes { control: made(seed, 3) as u8, contested: made(seed, 4) as u8, gradient: (made(seed, 5) % 2 == 0).then_some(made(seed, 6) as u8) };
    out.say(attributes.packed().to_string());
    let (x, y) = world_from_pixel(made(seed, 7) as u32 % 4000, part(8), part(9));
    out.say(format!("{} {}", x.to_bits(), y.to_bits()));
    let number = |which: u64| (made(seed, which) % 3 * 1234) as usize;
    out.say(map_display_data::Summary { provinces: number(10), complete: made(seed, 11) % 2 == 0, with_snow: number(12), shown_snow: number(13), shown_mud: number(14), missing_edges: number(15) }.line());
    let letters = (0..made(seed, 16) % 4).map(|at| (std::array::from_fn(|corner| std::array::from_fn(|axis| part(400 + at * 20 + corner as u64 * 3 + axis as u64))), [0.0, 0.25, 0.5, 1.0], at as usize, [1.0; 4]));
    let Some(mut name) = WorldName::from_glyphs("GER".to_owned(), "Gro\u{df} \"D\"\n".to_owned(), letters, 0.5) else {
        out.say("no letter");
        return;
    };
    name.font_size = part(17);
    name.spaces = 2;
    out.say(format!("{} {}", name.summary(), list(name.aabb.map(f32::to_bits))));
}

fn playhead(out: &mut Lines, seed: u64) {
    let start = Instant::now();
    let base = 1_000_000_000_000_u64;
    let at = |ns: u64| start + Duration::from_nanos(ns);
    let (first, last) = (60_000_000, 60_000_000 + small(seed, 1, 500, 0) as i32);
    let mut clock = Clock::new(first, last, 24.0);
    clock.place(first, start);
    let mut now = 0_u64;
    let mut jump = 0_u64;
    let _ = base;
    for step in 0..40_u64 {
        let number = made(seed, 100 + step);
        now += number % 700_000_001;
        let hour = first + small(number, 1, 600, 50) as i32;
        let speed = small(number, 2, 5000, 0) as f64 / 13.0;
        match number / 8 % 9 {
            0 => {
                jump += 1;
                clock.seek(hour, jump);
            }
            1 => clock.place(hour, at(now)),
            2 | 3 => clock.play(speed, at(now)),
            4 => clock.pause(at(now)),
            5 => clock.anchor(f64::from(hour) + 0.75, number % 3 == 0, speed, at(now)),
            6 => clock.shown(jump, at(now)),
            7 => clock.shown(jump + 1, at(now)),
            _ => out.say(clock.frame(at(now)).to_string()),
        }
        out.say(format!("{} {:016x} {} {} {} {:016x}", clock.head(at(now)), clock.position(at(now)).to_bits(), bit(clock.playing()), maybe(clock.held()), maybe(clock.held_hour()), clock.speed().to_bits()));
    }
    let drawn = (made(seed, 2) % 3 != 0).then_some(small(seed, 3, 9, 0) as i32);
    out.say(bit(playhead::whole_picture_drawn(made(seed, 4) % 2 == 0, drawn, 2..=5)));
}

const PIECES: [&str; 40] = [
    "a", "Z", "9", " ", "  ", ".", "..", "/", "\\", ":", "<", ">", "|", "?", "*", "\"", "\t", "\n", "\u{0}", "\u{85}", "\u{7f}", "\u{a0}", "\u{3000}", "\u{e9}", "\u{df}", "\u{1f600}", "\u{4e2d}", "CON", "com1", "LPT\u{b9}", "nul.txt", "aux", "campaign", "GER", " (2)", " (1)", " (02)", ".battleplan", ".BATTLEPLAN",
    "\u{130}",
];

fn text_of(seed: u64, which: u64, most: u64) -> String {
    (0..made(seed, which) % most).map(|at| PIECES[(made(seed, which * 100 + at) % 40) as usize]).collect()
}

fn words(out: &mut Lines, seed: u64) {
    use replay_files::recording_files as files;
    use replay_settings::recorder_settings::{folder_in, same_path};
    use std::path::Path;
    let shown = |text: &str| crate::tell::text(text.as_bytes());
    let long = text_of(seed, 1, 9).repeat((made(seed, 2) % 90 + 1) as usize);
    let short = text_of(seed, 3, 6);
    out.say(maybe(files::file_stem(&short).as_deref().map(shown)));
    out.say(maybe(files::file_stem(&long).as_deref().map(shown)));
    out.say(format!("{} {} {}", files::name_units(&long), shown(files::truncate(&long, (made(seed, 4) % 300) as usize)), files::MAX_STEM));
    let wanted = text_of(seed, 5, 3);
    out.say(format!("{} {}", bit(files::stem_is(&format!("{wanted}{}", text_of(seed, 6, 3)), &wanted)), bit(files::stem_is(&format!("{wanted} ({})", made(seed, 7) % 4), &wanted))));
    let plain: String = text_of(seed, 8, 6).chars().filter(|letter| *letter != '\0').collect();
    out.say(bit(files::is_recording(Path::new(&plain))));
    let other: String = text_of(seed, 9, 5).chars().filter(|letter| *letter != '\0').collect();
    out.say(bit(same_path(Path::new(&plain), Path::new(&other))));
    let twisted = if made(seed, 10) % 2 == 0 { plain.to_uppercase() } else { plain.replace('/', "\\") };
    out.say(format!("{} {}", bit(same_path(Path::new(&plain), Path::new(&twisted))), bit(same_path(Path::new(&format!("\\\\?\\{plain}")), Path::new(&plain)))));
    out.say(bit(same_path(Path::new(&format!("\\\\?\\UNC\\{plain}")), Path::new(&format!("\\\\{plain}")))));
    out.say(shown(&folder_in(Path::new("C:\\root"), (made(seed, 11) % 9 != 0).then_some(plain.as_str())).to_string_lossy()));
}
