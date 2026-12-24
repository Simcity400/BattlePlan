use crate::common::map::{PANIC, Session};
use crate::common::navy::{self, BATTLESHIP, CARRIER, CRUISER, DESTROYER, LONG_GUN, OWN, OWN_NAME, RIVAL, RIVAL_NAME, SCALE, SUBMARINE, TWIN_GUN, World};
use crate::common::{self, battleplan};

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::Command;

use app_shell::chrome::NAVAL_SIMULATOR;
use app_state::simulator::{Panel, Tab};
use app_ui::menu::controls::INCREASE;
use app_ui::simulator::{ADD_ALLY, ALIKE, BATTLE_NAME, CHANGE_FLEET, COMPARE_THIS, COPY_BATTLE, COULD_NOT_READ, FIND, FLEETS_TO_TRY, NOBODY_LOOKING, NOT_DRAWN, PASTE_CODE, PLAY, RECORDED_BATTLES, SAVE, SAVED, SEND_PATROLS, SHARE, SOME_LEFT_OUT, START_IN_BATTLE, STARTING_NAVIES, UNDO, USE_CODE, USE_FLEET, WHOLE_ENCOUNTER};
use serde_json::{Value, json};

const FIGHT: &str = "InBattle";
const HUNT: &str = "Hunting";
const LINE: &str = "StrikeForce";
const TO_THE_END: &str = "AlwaysEngage";
const SAVED_NAME: &str = "Zed Clash";

struct Bench {
    session: Session,
    world: World,
    profile: String,
}

impl Bench {
    fn new(name: &'static str) -> Self {
        Self::with(name, Vec::new())
    }

    fn with(name: &'static str, layers: Vec<synthetic_game::Mod>) -> Self {
        app_shell::install();
        let session = Session::new(name);
        let world = navy::world(&session.folder, name, layers);
        let profile = session.profile(&world.game).to_string_lossy().into_owned();
        Self { session, world, profile }
    }

    fn file(&self, name: &str, held: &Value) -> String {
        let path = self.session.folder.join(format!("{name}.json"));
        std::fs::write(&path, serde_json::to_vec(held).unwrap()).unwrap();
        path.to_string_lossy().into_owned()
    }

    fn args(&self, command: &str, more: &[&str]) -> Vec<String> {
        let recording = self.world.recording.to_string_lossy();
        ["simulator", command].iter().chain(more).chain(&["--recording", &*recording, "--data", &self.profile]).map(|arg| (*arg).to_owned()).collect()
    }

    fn sim(&self, command: &str, more: &[&str]) -> Value {
        let args = self.args(command, more);
        self.session.ok(&args.iter().map(String::as_str).collect::<Vec<_>>())
    }

    fn refusal(&self, args: &[String]) -> (String, String, String) {
        let reply = self.session.cli(&args.iter().map(String::as_str).collect::<Vec<_>>());
        assert_eq!(reply["ok"], false, "{args:?} is refused: {reply:#}");
        let text = |key: &str| reply["error"][key].as_str().unwrap_or_default().to_owned();
        (text("class"), text("code"), text("message"))
    }

    fn run(&self, name: &str, battle: &Value) -> Value {
        let setup = self.file(name, battle);
        let report = self.sim("run", &[&setup, "--full"])["report"].clone();
        assert_eq!(report["problems"], json!([]), "every ship in {name} is read");
        report
    }

    fn code(&self, held: &str) -> Value {
        self.session.ok(&["simulator", "setup", held])
    }
}

fn number(value: &Value) -> f64 {
    value.as_f64().unwrap_or_else(|| panic!("{value} is a number"))
}

fn gaps(setup: &Value) -> Value {
    [0, 1].iter().flat_map(|side: &usize| setup["sides"][side]["gaps"].as_array().cloned().unwrap_or_default()).collect()
}

fn wins(report: &Value) -> [f64; 2] {
    [0, 1].map(|side: usize| number(&report["wins"][side]))
}

fn classes(report: &Value, side: usize) -> &Vec<Value> {
    report["sides"][side]["classes"].as_array().expect("a side lists its classes")
}

fn admirals(report: &Value, side: usize) -> Vec<Vec<i64>> {
    let skills = |hour: &Value| hour["sides"][side]["skills"].as_array().unwrap().iter().map(|skill| skill.as_i64().unwrap()).collect();
    report["hours"].as_array().unwrap().iter().map(skills).collect()
}

fn stat(class: &Value, key: &str) -> i64 {
    class["stats"].as_array().unwrap().iter().find(|line| line["key"] == key).and_then(|line| line["value"].as_i64()).unwrap_or_else(|| panic!("{key} is listed: {class:#}"))
}

fn versus(own: &[(usize, u32)], rival: &[(usize, u32)]) -> Value {
    navy::battle([navy::fleet(OWN, LINE, TO_THE_END, own), navy::fleet(RIVAL, LINE, TO_THE_END, rival)], FIGHT)
}

#[test]
fn a_stronger_fleet_wins_clearly_the_same_way_twice_and_loses_what_its_sunk_ships_cost() {
    let bench = Bench::new("sim-run");
    let battle = versus(&[(BATTLESHIP, 4), (CRUISER, 2), (DESTROYER, 10)], &[(BATTLESHIP, 1), (DESTROYER, 4), (SUBMARINE, 2), (CARRIER, 1)]);
    let report = bench.run("lopsided", &battle);
    let [own, rival] = wins(&report);
    assert!(own > 0.9 && rival < 0.05, "four battleships beat one: {own} against {rival}");
    assert_eq!(bench.run("lopsided", &battle), report, "the same battle gives the same report");
    assert_eq!(report["finished"], true);
    for (side, held) in [0, 1].map(|side: usize| (side, &report["sides"][side])) {
        let sunk: f64 = classes(&report, side).iter().map(|class| number(&class["meanSunk"]) * number(&class["cost"])).sum();
        let lost = number(&held["meanLost"]);
        assert!((lost - sunk).abs() <= sunk.max(1.0) * 0.01, "side {side} lost {lost} of production and its sunk ships cost {sunk}");
        let count: u64 = classes(&report, side).iter().map(|class| class["count"].as_u64().unwrap()).sum();
        assert_eq!(count, [16, 8][side], "every ship of side {side} is in the battle");
    }
    assert!(number(&report["sides"][1]["meanLost"]) > number(&report["sides"][0]["meanLost"]), "the weaker fleet loses more");
}

#[test]
fn the_same_fleet_on_both_sides_is_a_fair_fight() {
    let bench = Bench::new("sim-mirror");
    let fleet = [(BATTLESHIP, 2), (CRUISER, 2), (DESTROYER, 6)];
    let report = bench.run("mirror", &versus(&fleet, &fleet));
    let [own, rival] = wins(&report);
    assert!((own - rival).abs() < 0.05, "neither side is favoured: {own} against {rival} over {} battles", report["battles"]);
    let lost = [0, 1].map(|side: usize| number(&report["sides"][side]["meanLost"]));
    assert!((lost[0] - lost[1]).abs() < lost[0].max(lost[1]) * 0.05, "both sides lose alike: {lost:?}");
}

#[test]
fn every_game_setting_typed_back_as_it_is_shown_changes_nothing() {
    let bench = Bench::new("sim-settings");
    let mut battle = versus(&[(BATTLESHIP, 2), (DESTROYER, 4)], &[(BATTLESHIP, 2), (DESTROYER, 3)]);
    let plain = bench.run("plain", &battle);
    let settings = plain["settings"].as_array().unwrap();
    assert!(!settings.is_empty(), "the settings used are listed");
    battle["edits"] = settings.iter().map(|setting| json!({ "Setting": setting })).collect();
    let typed = bench.run("typed", &battle);
    assert_eq!([&typed["wins"], &typed["meanHours"], &typed["sides"]], [&plain["wins"], &plain["meanHours"], &plain["sides"]]);
}

#[test]
fn damage_from_planes_counts_for_the_carrier_and_the_side_that_sent_them() {
    let bench = Bench::new("sim-planes");
    let mut battle = versus(&[(CARRIER, 2), (DESTROYER, 4)], &[(CRUISER, 6)]);
    battle["sides"][0]["nations"][0]["planes"] = json!([{ "name": "Kite", "planes": 60, "fighter": false, "carrier": true, "strike_attack": 20 * SCALE, "strike_targeting": 20 * SCALE, "air_attack": 0, "air_defence": 10 * SCALE, "agility": 30 * SCALE, "speed": 300 * SCALE }]);
    let report = bench.run("planes", &battle);
    let aircraft = 4;
    let carriers = classes(&report, 0).iter().find(|class| class["role"] == "Carrier").expect("the carriers fight");
    assert!(number(&carriers["dealt"][aircraft]) > 0.0, "the carriers' planes hit: {carriers:#}");
    for (side, cause) in (0..2).flat_map(|side: usize| (0..6).map(move |cause: usize| (side, cause))) {
        let received: f64 = classes(&report, 1 - side).iter().map(|class| number(&class["received"][cause])).sum();
        let dealt = number(&report["sides"][side]["dealt"][cause]);
        assert!((dealt - received).abs() <= received * 0.001 + 0.001, "side {side} dealt {dealt} by cause {cause} and the other side took {received}");
    }
}

#[test]
fn advisors_and_country_spirits_count_from_a_start_and_from_a_recording() {
    let bench = Bench::new("sim-spirits");
    let nation = |named: &str| bench.sim("setup", &[named])["held"]["Battle"]["sides"][0]["nations"][0].clone();
    let spirit = |hits: i64| json!({ "naval_hit_chance": hits, "naval_defense_factor": 5_000 });
    let (start, recorded) = (nation("ZZA:1936 vs ZZB:1936"), nation("battle 0"));
    assert!(start["ideas"].as_array().unwrap().contains(&json!(navy::HARBOUR_MASTER)), "the advisor the country starts with comes along: {}", start["ideas"]);
    assert_eq!(start["bonuses"], json!({ navy::SEA_SPIRIT: spirit(15_000) }), "the country's spirit has its starting strength");
    let trained = json!({ navy::SEA_SPIRIT: spirit(20_000), navy::HARBOUR_MASTER: { "naval_damage_factor": 25_000 } });
    assert_eq!(recorded["bonuses"], trained, "the spirit and the advisor are as strong as they were in the recording");
    assert_eq!(recorded["ideas"], json!([]), "the advisor counts once");
    let designs = recorded["designs"].as_array().unwrap();
    let apart = |name: &str| designs.iter().find(|design| design["name"] == name).unwrap_or_else(|| panic!("{name} is recorded: {designs:#?}"))["apart"].clone();
    assert_eq!([apart("Anvil"), apart("Picket")], [json!({ "build_cost_ic": 20_000 }), json!(null)], "a design keeps the bonuses it was drawn up with");
    let report = bench.sim("run", &["ZZA:1936 vs ZZB:1936"])["report"].clone();
    let terms = classes(&report, 0)[0]["terms"].as_array().unwrap();
    let from = |bonus: &str, source: &str| terms.iter().filter(|term| term["key"] == bonus).flat_map(|term| term["sources"].as_array().unwrap()).find(|held| held[1] == source).map(|held| held[2].clone());
    assert_eq!(from("naval_damage_factor", navy::HARBOUR_MASTER), Some(json!(11_000)), "the advisor's trait counts in battle: {terms:#?}");
    assert_eq!(from("naval_hit_chance", navy::SEA_SPIRIT), Some(json!(15_000)), "the country's spirit counts in battle: {terms:#?}");
}

#[test]
fn what_a_sea_does_to_every_ship_counts_for_each_of_them() {
    let bench = Bench::new("sim-sea");
    let report = bench.run("sea", &versus(&[(BATTLESHIP, 1), (DESTROYER, 1)], &[(CRUISER, 1)]));
    for class in classes(&report, 0) {
        let terms = class["terms"].as_array().unwrap();
        let detection = terms.iter().find(|term| term["key"] == "naval_detection").unwrap_or_else(|| panic!("the sea changes detection: {terms:#?}"));
        assert!(detection["sources"].as_array().unwrap().iter().any(|held| held[1] == "zz_deeps" && held[2] == -3_000), "{}: {detection:#}", class["name"]);
    }
}

#[test]
fn crews_learn_while_they_fight() {
    let bench = Bench::new("sim-learning");
    let mut battle = versus(&[(BATTLESHIP, 4), (DESTROYER, 8)], &[(BATTLESHIP, 4), (DESTROYER, 8)]);
    let lead = |name: &str, battle: &Value| {
        let [own, rival] = wins(&bench.run(name, battle));
        own - rival
    };
    let even = lead("even", &battle);
    battle["sides"][0]["nations"][0]["bonuses"] = json!({ "own_bonuses": { "experience_gain_navy_unit_factor": 12 * SCALE } });
    let quick = lead("quick", &battle);
    assert!(quick > even + 0.1, "crews that learn faster win more often: {quick} against {even}");
}

#[test]
fn a_fleet_short_of_crew_hits_less_often() {
    let bench = Bench::new("sim-crew");
    let fleet = [(BATTLESHIP, 4), (DESTROYER, 8)];
    let mut battle = versus(&fleet, &fleet);
    for group in battle["sides"][0]["nations"][0]["forces"][0]["ships"].as_array_mut().unwrap() {
        group["crew"] = json!(SCALE / 10);
    }
    let [short, manned] = wins(&bench.run("short", &battle));
    assert!(manned > short + 0.1, "ships with a tenth of their crew win less often: {short} against {manned}");
}

#[test]
fn an_admiral_who_levels_up_in_a_long_battle_makes_the_fleet_fight_better() {
    let bench = Bench::new("sim-admiral");
    let mut battle = versus(&[(BATTLESHIP, 4), (DESTROYER, 8)], &[(BATTLESHIP, 4), (DESTROYER, 8)]);
    for side in 0..2 {
        battle["sides"][side]["commander"] = json!({ "name": "Marsk", "level": 1, "attack": 1, "defence": 1, "maneuvering": 1, "coordination": 1, "traits": [] });
    }
    let fought = |name: &str, battle: &Value| {
        let report = bench.run(name, battle);
        let [own, rival] = wins(&report);
        (own - rival, admirals(&report, 0).iter().position(|skills| skills.iter().sum::<i64>() > 4))
    };
    let (even, _) = fought("even", &battle);
    battle["sides"][0]["commander"]["experience"] = json!(189 * SCALE);
    let (near, sooner) = fought("near", &battle);
    let mut novice = battle["sides"][0]["commander"].clone();
    novice["experience"] = json!(0);
    battle["sides"][0]["nations"][0]["forces"][0]["admiral"] = novice;
    let (_, later) = fought("away", &battle);
    assert!(near > even, "an admiral close to the next level reaches it sooner: {near} against {even}");
    assert!(sooner.is_some() && later.is_none_or(|later| Some(later) > sooner), "a fleet teaches its own admiral: {later:?} against {sooner:?}");
}

#[test]
fn a_ships_armour_follows_its_own_admiral_and_not_the_battles_commander() {
    let bench = Bench::new("sim-armour");
    let admiral = |level: i32, defence: i32| json!({ "name": format!("Level {level}"), "level": level, "attack": 0, "defence": defence, "maneuvering": 0, "coordination": 0 });
    let struck = |name: &str, own: Value| {
        let mut battle = versus(&[(BATTLESHIP, 3)], &[(DESTROYER, 1)]);
        let rival = &mut battle["sides"][1];
        rival["commander"] = admiral(3, 3);
        let nation = &mut rival["nations"][0];
        nation["bonuses"] = json!({ "own_bonuses": { "naval_defense_factor": SCALE / 25 } });
        let mut line = nation["forces"][0].clone();
        line["ships"] = json!([{ "design": BATTLESHIP, "count": 6 }]);
        line["admiral"] = own;
        nation["forces"].as_array_mut().unwrap().push(line);
        let report = bench.run(name, &battle);
        let line = classes(&report, 1).iter().find(|class| class["role"] == "Capital").expect("the battleships fight");
        (0..2).map(|guns: usize| number(&line["received"][guns])).sum::<f64>()
    };
    let [led, apart] = [struck("led", admiral(3, 3)), struck("apart", admiral(1, 0))];
    assert!(led > 0.0 && apart > led * 1.15, "the commander's defence skill only thickens the armour of the commander's own fleet: {apart} against {led}");
}

#[test]
fn an_admiral_new_to_the_fleet_or_with_too_many_task_forces_gives_nothing() {
    let bench = Bench::new("sim-resting");
    let lead = |name: &str, change: &dyn Fn(&mut Value)| {
        let mut battle = versus(&[(BATTLESHIP, 4), (DESTROYER, 8)], &[(BATTLESHIP, 4), (DESTROYER, 8)]);
        let mut admiral = json!({ "name": "Marsk", "level": 1, "attack": 3, "defence": 3, "maneuvering": 3, "coordination": 3 });
        change(&mut admiral);
        battle["sides"][0]["commander"] = admiral;
        let [own, rival] = wins(&bench.run(name, &battle));
        own - rival
    };
    let heeded = lead("heeded", &|_| ());
    let resting = lead("resting", &|admiral| admiral["rests"] = json!(360));
    let crowded = lead("crowded", &|admiral| admiral["fleet_task_forces"] = json!(40));
    let alone = lead("alone", &|admiral| *admiral = json!({ "name": "", "attack": 0, "defence": 0, "maneuvering": 0, "coordination": 0 }));
    assert!(heeded > alone + 0.05, "a skilled admiral helps: {heeded} against {alone}");
    assert!((resting - alone).abs() < 0.03 && (crowded - alone).abs() < 0.03, "neither helps: {resting} resting, {crowded} over the limit, {alone} without an admiral");
}

#[test]
fn an_admiral_new_to_the_fleet_or_over_the_limit_still_holds_the_enemy_and_brings_more_ships_at_once() {
    let bench = Bench::new("sim-grip");
    let mut battle = navy::battle([navy::fleet(OWN, "Patrol", TO_THE_END, &[(CRUISER, 12)]), navy::fleet(RIVAL, LINE, "Low", &[(CRUISER, 3)])], FIGHT);
    let mut fought = |name: &str, traits: Value| {
        battle["sides"][0]["commander"] = json!({ "name": "Grapp", "level": 1, "attack": 1, "defence": 1, "maneuvering": 1, "coordination": 1, "traits": traits, "rests": 9_000, "fleet_task_forces": 40 });
        let hours = bench.run(name, &battle)["hours"].clone();
        let standing = |hour: &Value, side: usize, wanted: &str| hour["sides"][side]["tokens"].as_array().unwrap().iter().filter(|token| token["standing"] == wanted).count();
        let hours = hours.as_array().unwrap();
        (standing(&hours[0], 0, "arriving"), hours.iter().any(|hour| standing(hour, 1, "escaping") > 0))
    };
    let (plain, held) = (fought("plain", json!([])), fought("held", json!(["zz_iron_grip"])));
    assert!(plain.0 > 0 && held.0 == 0, "ships still on the way in the first hour: {} without the trait, {} with it", plain.0, held.0);
    assert!(plain.1 && !held.1, "the outnumbered enemy breaks off, unless this admiral holds it");
}

#[test]
fn an_admiral_new_to_the_fleet_helps_the_hunt_from_the_hour_they_count() {
    let bench = Bench::new("sim-resting-hunt");
    let mut battle = navy::battle([navy::fleet(OWN, "Patrol", TO_THE_END, &[(CRUISER, 2)]), navy::fleet(RIVAL, "Patrol", "Low", &[(DESTROYER, 1)])], HUNT);
    let mut hours = |rests: u32| {
        battle["sides"][0]["commander"] = json!({ "name": "Falke", "level": 1, "attack": 1, "defence": 1, "maneuvering": 1, "coordination": 1, "traits": ["zz_keen_watch"], "rests": rests });
        number(&bench.run(&format!("rests-{rests}"), &battle)["meeting"]["meanHours"])
    };
    let [now, soon, never] = [0, 6, 9_000].map(&mut hours);
    assert!(now < soon && soon < never, "the fleet finds the enemy later the longer its admiral does not count: {now}, {soon}, {never}");
}

#[test]
fn the_highest_level_admiral_there_commands_from_the_hour_that_fleet_joins() {
    let bench = Bench::new("sim-commander");
    let mut battle = versus(&[(BATTLESHIP, 2)], &[(BATTLESHIP, 2)]);
    let admiral = |level: i32| json!({ "name": format!("Level {level}"), "level": level, "attack": level, "defence": 1, "maneuvering": 1, "coordination": 1 });
    battle["sides"][0]["commander"] = admiral(2);
    let forces = battle["sides"][0]["nations"][0]["forces"].as_array_mut().unwrap();
    let mut joining = forces[0].clone();
    joining["ships"] = json!([{ "design": CRUISER, "count": 1 }]);
    joining["arrives"] = json!(6);
    joining["admiral"] = admiral(1);
    forces.push(joining);
    let attack = |name: &str, battle: &Value| admirals(&bench.run(name, battle), 0).iter().take(12).map(|skills| skills[0]).collect::<Vec<_>>();
    assert_eq!(attack("lower", &battle), [2; 12], "a lower-level admiral who joins does not take command");
    battle["sides"][0]["nations"][0]["forces"][1]["admiral"] = admiral(4);
    let told = attack("higher", &battle);
    assert!(told.starts_with(&[2; 5]) && told.ends_with(&[4; 4]), "a higher-level admiral takes command on joining: {told:?}");
    battle["sides"][0]["nations"][0]["convoys"] = json!([{ "count": 20 }]);
    battle["sides"][0]["nations"][0]["forces"][0]["arrives"] = json!(1);
    battle["sides"][0]["commander"]["traits"] = json!(["zz_sharp_eye"]);
    let late = bench.run("late", &battle)["sides"][0]["command"].clone();
    let sources = late.as_array().unwrap().iter().filter(|term| term["key"] == "positioning").flat_map(|term| term["sources"].as_array().unwrap());
    assert!(sources.clone().any(|source| source[1] == "zz_sharp_eye"), "an escort that joins its convoys an hour later still lists what its admiral adds: {late:#}");
}

#[test]
fn medals_headquarters_and_support_ships_each_make_a_fleet_fight_better() {
    let bench = Bench::new("sim-aided");
    let lead = |name: &str, change: &dyn Fn(&mut Value)| {
        let mut battle = versus(&[(BATTLESHIP, 4)], &[(BATTLESHIP, 4)]);
        change(&mut battle["sides"][0]["nations"][0]);
        let report = bench.run(name, &battle);
        let [own, rival] = wins(&report);
        (own - rival, report)
    };
    let tenders = |count: u32| {
        move |nation: &mut Value| {
            nation["designs"].as_array_mut().unwrap().push(navy::tender());
            let design = nation["designs"].as_array().unwrap().len() - 1;
            nation["forces"][0]["ships"].as_array_mut().unwrap().push(json!({ "design": design, "count": count }));
        }
    };
    let (even, _) = lead("even", &|_| ());
    let (decorated, _) = lead("decorated", &|nation| nation["forces"][0]["ships"][0]["medals"] = json!([navy::MEDAL]));
    let (prized, _) = lead("prized", &|nation| {
        nation["forces"][0]["ships"][0]["medals"] = json!([navy::MEDAL]);
        nation["bonuses"] = json!({ "own_bonuses": { "unit_medal_effectiveness": -25_000 } });
    });
    let (remembered, _) = lead("remembered", &|nation| nation["forces"][0]["ships"][0]["medal_bonuses"] = json!({ "naval_damage_factor": 52_500 }));
    let admiral = |level: i32| json!([{ "attack": 1, "defence": 1, "maneuvering": 1, "coordination": level }]);
    let (directed, report) = lead("directed", &|nation| nation["headquarters"] = admiral(3));
    let (unskilled, _) = lead("unskilled", &|nation| nation["headquarters"] = admiral(1));
    let ((one, _), (four, _)) = (lead("one", &tenders(1)), lead("four", &tenders(4)));
    assert!(decorated > even + 0.2, "a medal counts for the ships that hold it: {decorated} against {even}");
    assert!(prized < decorated && prized == remembered, "a medal is worth less in a country that cheapens medals, and what a recorded ship's medals gave counts as it was: {prized} and {remembered} against {decorated}");
    assert!(directed > even + 0.2 && (unskilled - even).abs() < 0.05, "a headquarters gives what its admiral's skills give: {directed} and {unskilled} against {even}");
    let terms = classes(&report, 0)[0]["terms"].as_array().unwrap();
    assert!(terms.iter().flat_map(|term| term["sources"].as_array().unwrap()).any(|held| held[0] == "headquarters" && held[2] == 70_000), "the headquarters is listed: {terms:#?}");
    assert!(one > even && four > one + 0.05, "support ships help as far as they meet the fleet's need: {one} with one and {four} with four against {even}");
}

#[test]
fn a_task_force_ordered_out_turns_to_flee_at_that_hour_and_no_other_does() {
    let bench = Bench::new("sim-ordered");
    let mut battle = versus(&[(BATTLESHIP, 2)], &[(BATTLESHIP, 2)]);
    let forces = battle["sides"][0]["nations"][0]["forces"].as_array_mut().unwrap();
    let mut leaving = forces[0].clone();
    leaving["ships"] = json!([{ "design": CRUISER, "count": 2 }]);
    leaving["ordered_out"] = json!(3);
    forces.push(leaving);
    let hours = bench.run("ordered", &battle)["hours"].clone();
    let standing = |at: usize, class: usize| -> Vec<String> {
        let ships = hours[at]["sides"][0]["tokens"].as_array().unwrap().iter().filter(|token| token["class"] == class);
        ships.map(|token| token["standing"].as_str().unwrap().to_owned()).collect()
    };
    assert_eq!([standing(2, 0), standing(2, 1)], [["waiting"], ["waiting"]], "nobody leaves before the order");
    assert!(standing(4, 1) == ["escaping"] && !standing(4, 0).contains(&"escaping".to_owned()), "only the force that was ordered out flees: {:?} and {:?}", standing(4, 1), standing(4, 0));
}

#[test]
fn a_side_that_disengages_flees_at_once_and_its_ships_on_the_way_go_home() {
    let bench = Bench::new("sim-disengage");
    let mut battle = versus(&[(BATTLESHIP, 2)], &[(BATTLESHIP, 2)]);
    let forces = battle["sides"][0]["nations"][0]["forces"].as_array_mut().unwrap();
    let mut coming = forces[0].clone();
    coming["ships"] = json!([{ "design": CRUISER, "count": 2 }]);
    coming["arrives"] = json!(1);
    coming["lines_up"] = json!(9);
    forces.push(coming);
    battle["sides"][0]["disengages"] = json!([3]);
    let hours = bench.run("disengage", &battle)["hours"].clone();
    let standing = |at: usize, side: usize| -> Vec<String> {
        let tokens = hours[at]["sides"][side]["tokens"].as_array().unwrap();
        tokens.iter().map(|token| format!("{} {}", token["class"], token["standing"].as_str().unwrap())).collect()
    };
    assert!(standing(3, 0).contains(&"1 arriving".to_owned()) && !standing(3, 0).contains(&"0 escaping".to_owned()), "until then they fight and arrive: {:?}", standing(3, 0));
    let told = standing(4, 0);
    assert!(told.iter().all(|ship| ["0 escaping", "0 sunk", "1 escaped"].contains(&ship.as_str())) && told.contains(&"1 escaped".to_owned()), "then every ship flees or goes home: {told:?}");
    assert!(!standing(4, 1).iter().any(|ship| ship.contains("escaping")), "the other side stays: {:?}", standing(4, 1));
}

#[test]
fn ships_recover_until_they_engage_and_tire_when_their_course_leads_away() {
    let bench = Bench::new("sim-tiring");
    let order = |name: &str, (at, class): (usize, usize), change: &dyn Fn(&mut Value)| {
        let mut battle = versus(&[(BATTLESHIP, 2)], &[(BATTLESHIP, 4)]);
        let nation = &mut battle["sides"][0]["nations"][0];
        let mut late = nation["forces"][0].clone();
        late["mission"] = json!("Patrol");
        late["ships"] = json!([{ "design": CRUISER, "count": 1, "organisation": SCALE / 2 }]);
        late["arrives"] = json!(12);
        nation["forces"].as_array_mut().unwrap().push(late);
        change(&mut battle);
        let hours = bench.run(name, &battle)["hours"].clone();
        let ships = hours[at]["sides"][0]["tokens"].as_array().unwrap();
        number(&ships.iter().find(|token| token["class"] == class).unwrap_or_else(|| panic!("class {class} is in the battle at hour {at}: {ships:#?}"))["organisation"])
    };
    let (fresh, late) = ((2, 0), (13, 1));
    let staying = order("staying", fresh, &|_| ());
    let leaving = order("leaving", fresh, &|battle| battle["sides"][0]["nations"][0]["forces"][0]["leaving"] = json!(true));
    let wearing = order("wearing", fresh, &|battle| battle["sides"][0]["nations"][0]["bonuses"] = json!({ "own_bonuses": { "naval_attrition": 9 * SCALE } }));
    assert_eq!(staying, 1.0, "a fresh fleet stays fresh until it engages");
    assert!(leaving < 1.0 && wearing < 1.0, "sailing away and rough water tire it: {leaving}, {wearing}");
    let arriving = |name: &str, dominance: i64| order(name, late, &|battle| battle["conditions"]["dominance"] = json!(dominance));
    let (contested, ours) = (arriving("contested", SCALE / 2), arriving("ours", SCALE));
    assert!(contested > 0.5 && ours > contested, "a tired ship recovers on its way, faster in waters its side controls: {contested}, {ours}");
}

#[test]
fn small_wings_strike_together_and_bad_weather_spoils_their_aim() {
    let bench = Bench::new("sim-strikes");
    let struck = |name: &str, wings: usize, weather: Value, aboard: Option<&str>| {
        let mut battle = versus(&[(CARRIER, 2), (DESTROYER, 4)], &[(CRUISER, 40)]);
        let wing = json!({ "name": "Kite", "aboard": aboard, "planes": 60 / wings, "fighter": false, "carrier": true, "equipment": "zz_kite_1", "strike_attack": 20 * SCALE, "strike_targeting": 20 * SCALE, "air_attack": 0, "air_defence": 10 * SCALE, "agility": 30 * SCALE, "speed": 300 * SCALE });
        battle["sides"][0]["nations"][0]["planes"] = json!(vec![wing; wings]);
        battle["conditions"].as_object_mut().unwrap().extend(weather.as_object().unwrap().clone());
        number(&bench.run(name, &battle)["sides"][0]["dealt"][4])
    };
    let (clear, rain) = (json!({}), json!({ "weather": "HeavyRain" }));
    let [whole, split, soaked] = [("whole", 1, &clear), ("split", 6, &clear), ("soaked", 1, &rain)].map(|(name, wings, weather)| struck(name, wings, weather.clone(), None));
    assert!(whole > 0.0 && (split / whole - 1.0).abs() < 0.25, "six wings of ten planes hit as hard as one of sixty: {split} against {whole}");
    assert!(soaked < whole * 0.6, "heavy rain spoils their aim: {soaked} against {whole}");
    let caught = struck("caught", 1, json!({ "weather_changes": [[0, "HeavyRain"]] }), None);
    assert!((caught / soaked - 1.0).abs() < 0.1, "rain that comes later is as bad from then on: {caught} against {soaked}");
    let crowded = struck("crowded", 1, clear, Some("Perch 1"));
    assert!(crowded < whole * 0.9, "planes put on one carrier crowd it: {crowded} against {whole}");
}

#[test]
fn wings_in_groups_of_their_own_each_pick_a_target() {
    let bench = Bench::new("sim-groups");
    let struck = |name: &str, flights: [u32; 3]| {
        let mut battle = versus(&[(CARRIER, 2), (DESTROYER, 4)], &[(CRUISER, 40)]);
        let wing = |flight: u32| json!({ "name": "Kite", "planes": 20, "fighter": false, "carrier": true, "flight": flight, "equipment": "zz_kite_1", "strike_attack": 400 * SCALE, "strike_targeting": 40 * SCALE, "air_attack": 0, "air_defence": 10 * SCALE, "agility": 30 * SCALE, "speed": 300 * SCALE });
        battle["sides"][0]["nations"][0]["planes"] = json!(flights.map(wing));
        number(&bench.run(name, &battle)["sides"][0]["dealt"][4])
    };
    let [together, apart] = [struck("together", [0, 0, 0]), struck("apart", [0, 1, 2])];
    assert!(together > 0.0 && apart > together * 1.5, "one group spends all its bombs on one ship, three groups on three: {apart} against {together}");
}

#[test]
fn doctrines_and_spirits_that_improve_a_kind_of_ship_change_its_stats_and_price() {
    let bench = Bench::new("sim-improved");
    let mut battle = versus(&[(BATTLESHIP, 2), (DESTROYER, 4)], &[(BATTLESHIP, 2), (DESTROYER, 4)]);
    battle["sides"][0]["nations"][0]["ideas"] = json!(["zz_bold_captains"]);
    battle["sides"][0]["nations"][0]["doctrine"] = json!({ "grand": "zz_long_watch", "tracks": { "zz_gunline_track": { "subdoctrine": "zz_broadside_school", "rewards": 0 } } });
    battle["sides"][0]["nations"][0]["technologies"].as_array_mut().unwrap().push(json!(navy::DEEP_PLANT));
    let report = bench.run("improved", &battle);
    let of = |side: usize, name: &str| classes(&report, side).iter().find(|class| class["name"] == name).unwrap_or_else(|| panic!("{name} fights"));
    let gained = |name: &str, key: &str| stat(of(0, name), key) as f64 / stat(of(1, name), key) as f64;
    assert_eq!([gained("Anvil", "hg_attack"), gained("Picket", "lg_attack")], [1.5, 1.5], "the doctrine and the spirit each improve the ships they name");
    assert_eq!(gained("Anvil", "max_strength"), 1.25, "a share more strength counts on top of what the hull has");
    assert_eq!([gained("Anvil", "lg_attack"), gained("Picket", "naval_speed"), gained("Picket", "max_strength")], [1.0; 3], "and nothing else");
    assert_eq!(number(&of(0, "Anvil")["cost"]) / number(&of(1, "Anvil")["cost"]), 1.25, "a dearer ship costs more to lose");
}

#[test]
fn a_spirit_and_a_doctrine_each_improve_the_planes_they_name() {
    let bench = Bench::new("sim-sky-hunters");
    let planes = bench.sim("catalogue", &["--fields", "planes"])["planes"].clone();
    let kite = &planes.as_array().unwrap().iter().find(|plane| plane["item"]["key"] == "zz_kite_1").expect("the kite is one of the planes")["group"];
    let struck = |name: &str, spirits: Value, doctrine: Value| {
        let mut battle = versus(&[(CARRIER, 2), (DESTROYER, 4)], &[(CRUISER, 40)]);
        let nation = &mut battle["sides"][0]["nations"][0];
        nation["ideas"] = spirits;
        nation["doctrine"] = doctrine;
        nation["planes"] = json!([kite]);
        nation["planes"][0]["planes"] = json!(60);
        number(&bench.run(name, &battle)["sides"][0]["dealt"][4])
    };
    let school = json!({ "grand": "zz_long_watch", "tracks": { "zz_gunline_track": { "subdoctrine": "zz_broadside_school", "rewards": 0 } } });
    let plain = struck("plain", json!([]), json!({}));
    for (name, spirits, doctrine) in [("spirit", json!(["zz_sky_hunters"]), json!({})), ("doctrine", json!([]), school)] {
        let gained = struck(name, spirits, doctrine) / plain;
        assert!((gained - 1.5).abs() < 0.1, "the {name} gives the planes half as much attack again: {gained}");
    }
}

#[test]
fn a_spirit_aimed_at_one_country_counts_only_against_that_country() {
    let bench = Bench::new("sim-aimed");
    let lead = |name: &str, spirit: Option<&str>, target: Option<&str>| {
        let mut battle = versus(&[(BATTLESHIP, 4)], &[(BATTLESHIP, 4)]);
        let nation = &mut battle["sides"][0]["nations"][0];
        nation["ideas"] = json!(spirit.into_iter().collect::<Vec<_>>());
        if let Some(target) = target {
            nation["targets"] = json!({ "ZZA.ZZ_DREADED_RIVAL": target });
        }
        let [own, rival] = wins(&bench.run(name, &battle));
        own - rival
    };
    let even = lead("unafraid", None, None);
    let feared = [("feared", Some("zz_old_fear"), None), ("sworn", Some("zz_new_fear"), Some(RIVAL)), ("assumed", Some("zz_new_fear"), None)];
    let feared = feared.map(|(name, spirit, target)| lead(name, spirit, target));
    assert!(feared.iter().all(|held| *held < even - 0.4), "guns that are weaker against this enemy lose to it: {feared:?} against {even}");
    let elsewhere = lead("elsewhere", Some("zz_new_fear"), Some("ZZC"));
    assert_eq!(elsewhere, even, "a fear of someone else changes nothing here");
}

#[test]
fn a_side_that_controls_the_sea_saves_some_of_its_ships_from_sinking() {
    let bench = Bench::new("sim-saved");
    let fought = |name: &str, dominance: i64| {
        let mut battle = versus(&[(BATTLESHIP, 2)], &[(BATTLESHIP, 4)]);
        battle["conditions"]["dominance"] = json!(dominance);
        bench.run(name, &battle)
    };
    let [contested, ours] = [("contested", SCALE / 2), ("ours", SCALE)].map(|(name, dominance)| fought(name, dominance));
    let [lost, kept] = [&contested, &ours].map(|report| number(&classes(report, 0)[0]["meanSunk"]));
    assert!((kept / lost - 0.57).abs() < 0.1, "43% of the ships that would sink are saved: {kept} sunk against {lost}");
    let saved = |report: &Value| report["sinkings"].as_array().unwrap().iter().filter(|held| held["rescued"] == true).count();
    assert_eq!(saved(&contested), 0, "nobody is saved where nobody controls the sea");
}

#[test]
fn a_sea_that_slows_a_kind_of_ship_does_not_slow_the_hunt() {
    let hunt = |name: &'static str, layers: Vec<synthetic_game::Mod>| {
        let patrol = navy::fleet(OWN, "Patrol", TO_THE_END, &[(DESTROYER, 2)]);
        let escort = navy::fleet(RIVAL, "ConvoyEscort", TO_THE_END, &[(CRUISER, 2)]);
        Bench::with(name, layers).run("hunt", &navy::battle([patrol, escort], HUNT))["meeting"].clone()
    };
    let (calm, rough) = (hunt("sim-calm", Vec::new()), hunt("sim-rough", vec![navy::rough_sea_mod()]));
    assert_eq!(rough["spotting"], calm["spotting"], "the game counts a fleet's own speed while it hunts");
}

#[test]
fn carrier_bonuses_strengthen_strikes_from_carriers_only_and_fighters_over_the_region_stop_them() {
    let bench = Bench::new("sim-aboard");
    let through = |name: &str, carrier: bool, bonus: Option<&str>, share: i64| {
        let mut battle = versus(&[(CARRIER, 2), (DESTROYER, 4)], &[(CRUISER, 40)]);
        let nation = &mut battle["sides"][0]["nations"][0];
        nation["planes"] = json!([{ "name": "Kite", "planes": 60, "fighter": false, "carrier": carrier, "getting_through": share, "strike_attack": 20 * SCALE, "strike_targeting": 20 * SCALE, "air_attack": 0, "air_defence": 10 * SCALE, "agility": 30 * SCALE, "speed": 300 * SCALE }]);
        if let Some(bonus) = bonus {
            nation["bonuses"] = json!({ "own_bonuses": { bonus: SCALE } });
        }
        number(&bench.run(name, &battle)["sides"][0]["dealt"][4])
    };
    let struck = |name: &str, carrier: bool, bonus: Option<&str>| through(name, carrier, bonus, SCALE);
    let [plain, harder, surer] = [None, Some("navy_carrier_air_attack_factor"), Some("navy_carrier_air_targetting_factor")].map(|bonus| struck("deck", true, bonus));
    assert!(plain > 0.0 && harder > plain * 1.2 && surer > plain * 1.2, "planes from a carrier hit harder and more often: {plain}, {harder}, {surer}");
    let stopped = through("stopped", true, None, SCALE / 10);
    assert!(stopped < plain * 0.2, "fighters over the region stop most of a strike: {stopped} against {plain}");
    let [ashore, unmoved] = [None, Some("navy_carrier_air_attack_factor")].map(|bonus| struck("land", false, bonus));
    assert!(ashore > 0.0 && ashore == unmoved, "planes from land are as they were: {ashore}, {unmoved}");
}

#[test]
fn a_wing_from_land_joins_whole_while_a_place_is_free_and_seldom_finds_a_battle_in_the_dark() {
    let bench = Bench::new("sim-ashore");
    let struck = |name: &str, planes: &[u32], wing: Value, dark: bool| {
        let mut battle = versus(&[(CARRIER, 2), (DESTROYER, 4)], &[(CRUISER, 40)]);
        let made = |planes: &u32| {
            let mut made = json!({ "name": "Kite", "planes": planes, "fighter": false, "carrier": false, "strike_attack": SCALE, "strike_targeting": 20 * SCALE, "air_attack": 0, "air_defence": 10 * SCALE, "agility": 30 * SCALE, "speed": 300 * SCALE });
            made.as_object_mut().unwrap().extend(wing.as_object().unwrap().clone());
            made
        };
        battle["sides"][0]["nations"][0]["planes"] = planes.iter().map(made).collect();
        battle["conditions"]["sunrise"] = json!(0);
        battle["conditions"]["sunset"] = json!(if dark { 0 } else { 24 });
        number(&bench.run(name, &battle)["sides"][0]["dealt"][4])
    };
    let [whole, halves] = [("whole", &[2000][..]), ("halves", &[1000, 1000])].map(|(name, planes)| struck(name, planes, json!({}), false));
    assert!(halves > 0.0 && whole > halves * 1.5, "the first wing takes every free place and brings all its planes, so the second stays out: {whole} against {halves}");
    let [blind, radar] = [0, -SCALE].map(|penalty| struck("dark", &[2000], json!({ "night_penalty": penalty }), true));
    assert!(blind < radar * 0.5, "in the dark only a wing with radar finds the battle: {blind} against {radar}");
    let [large, small] = [350, 35].map(|planes| {
        let [plain, led] = [Value::Null, json!("zz_steady_hand")].map(|ace| struck("led", &[planes], json!({ "ace": ace }), false));
        led / plain
    });
    assert!(large > 1.0 && small > large * 1.3, "an ace steadies a small wing more than a large one: {small} against {large}");
    let [spent, able] = [SCALE / 1_000, SCALE].map(|let_in| {
        let mut battle = versus(&[(CARRIER, 2), (DESTROYER, 4)], &[(CRUISER, 40)]);
        battle["sides"][0]["nations"][0]["planes"] = json!([{ "name": "Kite", "planes": 2000, "fighter": false, "carrier": false, "getting_through": SCALE / 1_000, "let_in": let_in, "strike_attack": SCALE / 2, "strike_targeting": 20 * SCALE, "air_attack": 0, "air_defence": SCALE, "agility": SCALE, "speed": SCALE }]);
        battle["conditions"]["sunrise"] = json!(0);
        battle["conditions"]["sunset"] = json!(24);
        number(&bench.run("spent", &battle)["sides"][0]["meanPlanesLost"])
    });
    assert!(spent == 0.0 && able > 0.0, "a wing that fighters leave nothing of does not fly into the guns: {spent} against {able}");
    let [never, late, brief, all] = [json!({ "joins": 9_999 }), json!({ "joins": 5 }), json!({ "joins": 0, "leaves": 5 }), json!({ "joins": 0 })].map(|told| struck("told", &[2000], told, false));
    assert!(never == 0.0 && late > 0.0 && brief > 0.0 && all > late * 1.1 && all > brief * 1.1, "a recorded wing attacks from the hour it joined until it stood down: {never}, {late}, {brief}, {all}");
    let [kept, freed] = [json!(9_999), json!(5)].map(|leaves| {
        let mut battle = versus(&[(CARRIER, 2), (DESTROYER, 4)], &[(CRUISER, 40)]);
        let wing = |attack: i64, joins: Value, leaves: Value| json!({ "name": "Kite", "planes": 2000, "fighter": false, "carrier": false, "joins": joins, "leaves": leaves, "strike_attack": attack, "strike_targeting": 20 * SCALE, "air_attack": 0, "air_defence": 10 * SCALE, "agility": 30 * SCALE, "speed": 300 * SCALE });
        battle["sides"][0]["nations"][0]["planes"] = json!([wing(SCALE / 100, json!(0), leaves), wing(SCALE, Value::Null, Value::Null)]);
        battle["conditions"]["sunrise"] = json!(0);
        battle["conditions"]["sunset"] = json!(24);
        number(&bench.run("freed", &battle)["sides"][0]["dealt"][4])
    });
    assert!(freed > kept * 10.0, "places are given out again for every strike, so a wing gets in once the one before it has gone home: {freed} against {kept}");
    let [ashore, home] = [Value::Null, json!("Perch 1")].map(|ship| struck("home", &[350], json!({ "aboard": ship }), false));
    assert!(home > ashore * 1.2, "a wing whose own carrier is in the battle hits as hard as from its deck: {home} against {ashore}");
}

#[test]
fn planes_strike_in_the_order_they_entered_the_battle_so_carriers_there_from_the_start_go_first() {
    let bench = Bench::new("sim-turns");
    let mut battle = versus(&[(CARRIER, 2), (DESTROYER, 4)], &[(CRUISER, 1)]);
    let wing = |name: &str, planes: u32, carrier: bool, joins: Value| json!({ "name": name, "planes": planes, "fighter": false, "carrier": carrier, "joins": joins, "strike_attack": 200 * SCALE, "strike_targeting": 20 * SCALE, "air_attack": 0, "air_defence": 10 * SCALE, "agility": 30 * SCALE, "speed": 300 * SCALE });
    let (shore, deck) = (|joins: Value| wing("Shore", 350, false, joins), wing("Deck", 60, true, Value::Null));
    for (name, planes) in [("told", json!([deck, shore(json!(-7))])), ("untold", json!([shore(Value::Null), deck]))] {
        battle["sides"][0]["nations"][0]["planes"] = planes;
        let report = bench.run(name, &battle);
        let carriers = classes(&report, 0).iter().find(|class| class["name"] == "Perch").unwrap();
        let [own, all] = [&carriers["dealt"][4], &report["sides"][0]["dealt"][4]].map(number);
        assert!(all > 0.0 && own > all * 0.8, "{name}: the carriers' planes sink the lone cruiser before the wing from land gets there: {own} of {all}");
    }
}

#[test]
fn a_raid_that_does_damage_can_make_a_flying_ace_of_one_of_its_pilots() {
    let bench = Bench::new("sim-earned");
    let struck = |name: &str, chance: i64| {
        let mut battle = versus(&[(CARRIER, 2), (DESTROYER, 4)], &[(CRUISER, 40)]);
        battle["sides"][0]["nations"][0]["planes"] = json!([{ "name": "Kite", "planes": 35, "fighter": false, "carrier": false, "strike_attack": 20 * SCALE, "strike_targeting": 20 * SCALE, "air_attack": 0, "air_defence": 10 * SCALE, "agility": 30 * SCALE, "speed": 300 * SCALE }]);
        battle["edits"] = json!([{ "Setting": { "section": "NAir", "key": "ACE_EARN_CHANCE_BASE", "values": [chance] } }]);
        number(&bench.run(name, &battle)["sides"][0]["dealt"][4])
    };
    let [never, always] = [struck("never", -SCALE), struck("always", SCALE)];
    assert!(never > 0.0 && always > never * 1.2, "after the first raid that hits, an ace leads the wing: {always} against {never}");
}

#[test]
fn at_a_place_on_the_map_an_hour_can_be_partly_dark() {
    let bench = Bench::with("sim-dusk", vec![navy::long_dusk_mod()]);
    let struck = |name: &str, sky: Value| {
        let mut battle = versus(&[(CARRIER, 2), (DESTROYER, 4)], &[(CRUISER, 40)]);
        battle["sides"][0]["nations"][0]["planes"] = json!([{ "name": "Kite", "planes": 200, "fighter": false, "carrier": false, "strike_attack": SCALE, "strike_targeting": 20 * SCALE, "air_attack": 0, "air_defence": 10 * SCALE, "agility": 30 * SCALE, "speed": 300 * SCALE, "night_penalty": -SCALE / 2 }]);
        battle["conditions"].as_object_mut().unwrap().extend(sky.as_object().unwrap().clone());
        number(&bench.run(name, &battle)["sides"][0]["dealt"][4])
    };
    let day = struck("day", json!({ "sunrise": 0, "sunset": 24 }));
    let night = struck("night", json!({ "sunrise": 0, "sunset": 0 }));
    let dusk = struck("dusk", json!({ "place": [0, 0], "game_hour": 7 }));
    assert!(night < dusk * 0.8 && dusk < day * 0.95, "planes find the battle more often at dusk than at night, and less often than by day: {night}, {dusk}, {day}");
}

#[test]
fn each_hour_of_the_typical_battle_counts_only_what_is_there() {
    let bench = Bench::new("sim-hours");
    let mut battle = versus(&[(BATTLESHIP, 2), (DESTROYER, 4)], &[(BATTLESHIP, 2), (DESTROYER, 4)]);
    battle["sides"][1]["nations"][0]["convoys"] = json!([{ "count": 5 }, { "count": 2, "arrives": 3 }]);
    battle["conditions"]["attacker"] = json!("Own");
    let nation = &mut battle["sides"][0]["nations"][0];
    let mut late = nation["forces"][0].clone();
    late["ships"] = json!([{ "design": CARRIER, "count": 1 }]);
    late["arrives"] = json!(6);
    late["stance"] = json!(0);
    nation["forces"].as_array_mut().unwrap().push(late);
    nation["planes"] = json!([{ "name": "Kite", "planes": 40, "fighter": false, "carrier": true, "strike_attack": SCALE, "strike_targeting": SCALE, "air_attack": 0, "air_defence": SCALE, "agility": SCALE, "speed": SCALE }]);
    let hours = bench.run("hours", &battle)["hours"].clone();
    let hours = hours.as_array().unwrap();
    let standing = |hour: &Value, side: usize, wanted: &str| hour["sides"][side]["tokens"].as_array().unwrap().iter().any(|token| token["standing"] == wanted);
    let guns = |hour: &Value| number(&hour["sides"][0]["firepower"]["heavyGuns"]);
    assert!(!standing(&hours[0], 0, "engaged") && guns(&hours[0]) == 0.0, "ships waiting to engage add no guns: {:#}", hours[0]);
    assert!(hours.iter().any(|hour| standing(hour, 0, "engaged") && guns(hour) > 0.0), "engaged ships do");
    let planes = |hour: &Value| hour["sides"][0]["planes"][0]["full"].as_u64().unwrap();
    assert!(planes(&hours[0]) == 0 && hours.iter().any(|hour| planes(hour) == 40), "planes show once their carrier has arrived");
    let grounded = |name: &str, mut careful: Value| {
        careful["conditions"]["attacker"] = json!("Own");
        let nation = &mut careful["sides"][0]["nations"][0];
        nation["planes"] = battle["sides"][0]["nations"][0]["planes"].clone();
        nation["forces"][0]["stance"] = json!(0);
        nation["bonuses"] = json!({ "own_bonuses": { "sortie_efficiency": -SCALE / 10 } });
        let careful = bench.run(name, &careful)["hours"].clone();
        careful.as_array().unwrap().iter().filter(|hour| planes(hour) > 0).map(|hour| hour["sides"][0]["planes"][0]["grounded"] == true).collect::<Vec<_>>()
    };
    let screened = grounded("screened", versus(&[(BATTLESHIP, 2), (CARRIER, 1), (DESTROYER, 12)], &[(BATTLESHIP, 2), (DESTROYER, 12)]));
    assert!(screened[0] && screened.contains(&false), "a cautious carrier keeps most planes aboard until the first hours are over: {screened:?}");
    let bare = grounded("bare", versus(&[(BATTLESHIP, 2), (CARRIER, 1)], &[(BATTLESHIP, 2)]));
    let first = screened.iter().position(|grounded| !grounded).unwrap_or(usize::MAX);
    assert!(bare.len() > first && !bare.contains(&false), "only what the screen adds lets most of them fly afterwards: {bare:?}");
    let [full, over] = [navy::ROOM_OVER_THE_ENEMY, navy::ROOM_OVER_THE_ENEMY + 1].map(|count| {
        let mut sky = versus(&[(CARRIER, 1), (DESTROYER, 4)], &[(BATTLESHIP, 2), (DESTROYER, 4)]);
        sky["sides"][0]["nations"][0]["planes"] = battle["sides"][0]["nations"][0]["planes"].clone();
        sky["sides"][0]["nations"][0]["planes"][0]["planes"] = json!(count);
        bench.run("crowded", &sky)["hours"][0]["sides"][0]["crowded"] == true
    });
    assert!(!full && over, "one plane more than the enemy fleet leaves room for is too many: {full} and {over}");
    let mut decks = versus(&[(CARRIER, 1), (DESTROYER, 2)], &[(DESTROYER, 2)]);
    let nation = &mut decks["sides"][0]["nations"][0];
    let mut second = nation["forces"][0].clone();
    second["arrives"] = json!(6);
    nation["forces"].as_array_mut().unwrap().push(second);
    nation["planes"] = battle["sides"][0]["nations"][0]["planes"].clone();
    nation["planes"][0]["aboard"] = json!("Perch 2");
    let decks = bench.run("decks", &decks)["hours"].clone();
    assert!(planes(&decks[0]) == 0 && decks.as_array().unwrap().iter().any(|hour| planes(hour) > 0), "planes fly from the carrier they were given, though another task force has one of the same design");
    let convoys = |hour: &Value| hour["sides"][1]["tokens"].as_array().unwrap().iter().filter(|token| token["class"].is_null()).map(|token| token["count"].as_u64().unwrap()).sum::<u64>();
    let there: Vec<u64> = hours.iter().map(convoys).collect();
    assert!(there.starts_with(&[5, 5, 5]) && there.ends_with(&[7]) && there.iter().all(|count| [5, 7].contains(count)), "every convoy is accounted for from the hour it joins, whatever becomes of it: {there:?}");
}

#[test]
fn whoever_attacks_first_has_the_edge_between_identical_fleets() {
    let bench = Bench::new("sim-attacker");
    let fleet = [(BATTLESHIP, 2), (CRUISER, 2), (DESTROYER, 6)];
    let lead = |attacker: &str| {
        let mut battle = versus(&fleet, &fleet);
        battle["conditions"]["attacker"] = json!(attacker);
        let [own, rival] = wins(&bench.run(attacker, &battle));
        own - rival
    };
    let (attacking, defending) = (lead("Own"), lead("Enemy"));
    assert!(attacking > 0.0 && defending < 0.0, "attacking helps whichever side does it: {attacking} when yours does, {defending} when the enemy does");
}

#[test]
fn a_mod_that_doubles_gun_damage_changes_the_battle_and_its_new_gun_is_offered() {
    let (plain, modded) = (Bench::new("sim-plain"), Bench::with("sim-modded", vec![navy::gun_mod()]));
    let battle = versus(&[(BATTLESHIP, 3)], &[(BATTLESHIP, 3)]);
    let [before, after] = [&plain, &modded].map(|bench| bench.run("guns", &battle));
    let guns = [&before, &after].map(|report| stat(&classes(report, 0)[0], "hg_attack"));
    assert_eq!(guns[1], guns[0] * 2, "the mod's gun hits twice as hard");
    let hours = [&before, &after].map(|report| number(&report["meanHours"]));
    assert!(hours[1] < hours[0] * 0.8, "harder guns end the battle sooner: {hours:?}");
    let modules = |bench: &Bench| bench.sim("catalogue", &["--fields", "modules"])["modules"].clone();
    assert!(modules(&plain)[TWIN_GUN].is_null() && modules(&plain)[LONG_GUN]["item"]["name"] == "Long Gun", "without the mod only the game's guns are offered");
    let offered = modules(&modded);
    assert_eq!(offered[TWIN_GUN]["item"]["name"], "Twin Gun", "{offered:#}");
    assert_eq!(offered[TWIN_GUN]["year"], 1936);
}

#[test]
fn without_the_recordings_mods_its_ships_still_fight_and_starting_navies_say_what_is_missing() {
    let bench = Bench::with("sim-unmodded", vec![navy::gun_mod()]);
    let navy = |tag: &str| bench.sim("setup", &[tag])["held"]["Fleet"]["nations"][0]["forces"][0]["ships"].as_array().unwrap().len();
    assert_eq!(navy("ZZA:1936"), 2, "with the mod installed the starting navy is read");
    std::fs::remove_dir_all(bench.world.game.mod_folder(navy::GUN_MOD)).unwrap();
    let report = bench.run("modded", &versus(&[(BATTLESHIP, 3)], &[(BATTLESHIP, 3)]));
    assert_eq!(stat(&classes(&report, 0)[0], "hg_attack"), 94 * SCALE, "the recording still carries its mod's gun");
    let (_, refused, message) = bench.refusal(&bench.args("setup", &["ZZA:1936"]));
    assert_eq!(refused, "simulator.navy");
    assert!(message.contains("mods of this recording are not installed"), "{message}");
    let chosen = Page::new(&bench).choose_recorded();
    assert!(!shows(&chosen, COULD_NOT_READ) && shows(&chosen, "Zed Van"), "the page still opens and loads the recorded battle: {chosen:?}");
}

#[test]
fn raiders_look_out_for_convoys_once_an_hour_however_many_countries_sail_them() {
    let bench = Bench::new("sim-many-convoys");
    let hours = |name: &str, countries: usize| {
        let mut battle = navy::battle([navy::fleet(OWN, "ConvoyRaiding", TO_THE_END, &[(SUBMARINE, 2)]), navy::fleet(RIVAL, "ConvoyEscort", TO_THE_END, &[(DESTROYER, 1)])], HUNT);
        let nations = battle["sides"][1]["nations"].as_array_mut().unwrap();
        nations[0]["convoys"] = json!([{ "count": 30 }]);
        let mut ally = nations[0].clone();
        ally["forces"] = json!([]);
        nations.extend(std::iter::repeat_n(ally, countries - 1));
        battle["edits"] = json!([{ "Setting": { "section": "NNavy", "key": "BASE_SPOTTING_EFFECT_FOR_INITIAL_CONVOY_SPOTTING", "values": [1_000 * SCALE] } }]);
        number(&bench.run(name, &battle)["meeting"]["meanHours"])
    };
    let [one, five] = [hours("one", 1), hours("five", 5)];
    assert!((one - five).abs() < 0.8, "a convoy is found no sooner when more countries have some: {five} against {one}");
}

#[test]
fn raiders_close_in_faster_on_troops_and_faster_still_on_an_invasion_and_catch_all_of_them() {
    let bench = Bench::new("sim-cargo");
    let hunt = |cargo: &str| {
        let mut battle = navy::battle([navy::fleet(OWN, "ConvoyRaiding", TO_THE_END, &[(SUBMARINE, 2)]), navy::fleet(RIVAL, "ConvoyEscort", TO_THE_END, &[(DESTROYER, 1)])], HUNT);
        battle["sides"][1]["nations"][0]["convoys"] = json!([{ "count": 30, "cargo": cargo }]);
        let report = bench.run(cargo, &battle);
        let hourly = report["meeting"]["spotting"][0].as_array().unwrap().iter().find(|part| part[0] == "hourly").map(|part| number(&part[1])).unwrap();
        let convoys = |hour: &Value| hour["sides"][1]["tokens"].as_array().unwrap().iter().filter(|token| token["class"].is_null()).map(|token| token["count"].as_u64().unwrap()).sum::<u64>();
        let caught = report["hours"].as_array().unwrap().iter().map(convoys).max().unwrap();
        (hourly, number(&report["meeting"]["meanHours"]), caught)
    };
    let [trade, troops, invasion] = ["Trade", "Troops", "Invasion"].map(hunt);
    assert!(trade.0 < troops.0 && troops.0 < invasion.0, "each is easier to follow than the last: {trade:?}, {troops:?}, {invasion:?}");
    assert!(invasion.1 < trade.1, "so an invasion is found sooner than trade: {invasion:?} against {trade:?}");
    assert!(trade.2 < 30 && [troops.2, invasion.2] == [30; 2], "a raider meets part of a trade route but every ship carrying troops: {trade:?}, {troops:?}, {invasion:?}");
}

#[test]
fn convoys_taken_away_again_leave_nothing_to_hunt() {
    let bench = Bench::new("sim-no-convoys");
    let mut battle = navy::battle([navy::fleet(OWN, "ConvoyRaiding", TO_THE_END, &[(SUBMARINE, 2)]), navy::fleet(RIVAL, "ConvoyEscort", TO_THE_END, &[(DESTROYER, 1)])], HUNT);
    let mut spotted = |name: &str, convoys: Value| {
        battle["sides"][1]["nations"][0]["convoys"] = convoys;
        bench.run(name, &battle)["meeting"]["spotting"][0].clone()
    };
    assert_ne!(spotted("some", json!([{ "count": 30 }])), json!([]), "raiders look for convoys");
    assert_eq!(spotted("none", json!([{ "count": 0 }])), json!([]), "there is nothing to find without any");
}

#[test]
fn a_weak_patrol_on_low_risk_declines_and_on_always_engage_fights() {
    let bench = Bench::new("sim-risk");
    let meeting = |risk: &str| {
        let patrol = navy::fleet(OWN, "Patrol", risk, &[(DESTROYER, 1)]);
        let escort = navy::fleet(RIVAL, "ConvoyEscort", TO_THE_END, &[(BATTLESHIP, 3), (DESTROYER, 6)]);
        bench.run(risk, &navy::battle([patrol, escort], HUNT))["meeting"].clone()
    };
    let shy = meeting("Low");
    assert_eq!(number(&shy["met"]), 0.0, "a lone destroyer on low risk leaves the battleships alone: {shy:#}");
    assert!(number(&shy["declined"][0]) > 0.9, "it finds them and declines: {shy:#}");
    let bold = meeting(TO_THE_END);
    assert!(number(&bold["met"]) > 0.9, "told to always engage, it attacks: {bold:#}");
    assert!(number(&bold["attacked"][0]) > 0.9, "the patrol is the attacker: {bold:#}");
}

#[test]
fn the_search_keeps_to_its_limits_and_its_best_fleet_is_no_worse_than_the_start() {
    let bench = Bench::new("sim-search");
    let start = versus(&[(BATTLESHIP, 2), (DESTROYER, 2)], &[(BATTLESHIP, 2), (DESTROYER, 8)]);
    let setup = bench.file("start", &start);
    let before = wins(&bench.run("start", &start))[0];
    let production = 13_000;
    let found = bench.sim("search", &[&setup, "--change", "numbers", "--goal", "win-chance", "--most", &format!("production={production}"), "--most", "experience=0", "--fleets", "150"]);
    let best = found["best"].as_array().unwrap();
    assert!(!best.is_empty(), "the search finds a fleet at least as good: {found:#}");
    let nation = |setup: &Value| setup["Battle"]["sides"][0]["nations"][0].clone();
    let held = bench.code(&setup)["held"].clone();
    for fleet in best {
        assert!(number(&fleet["score"]["cost"]) <= f64::from(production), "the fleet is within its production: {fleet:#}");
        assert_eq!(fleet["experience"], 0, "changing numbers costs no experience");
        let changed = nation(&bench.code(fleet["code"].as_str().unwrap())["held"]);
        for kept in ["designs", "technologies", "doctrine", "ideas", "planes"] {
            assert_eq!(changed[kept], nation(&held)[kept], "only numbers change, not {kept}");
        }
        for (force, was) in changed["forces"].as_array().unwrap().iter().zip(nation(&held)["forces"].as_array().unwrap()) {
            assert_eq!([&force["mission"], &force["risk"], &force["stance"]], [&was["mission"], &was["risk"], &was["stance"]], "orders are kept");
        }
    }
    let after = wins(&bench.sim("run", &[best[0]["code"].as_str().unwrap()])["report"])[0];
    assert!(after + 0.02 >= before, "fought again, the best fleet wins {after} and the start {before}");

    let few = bench.sim("search", &[&setup, "--change", "numbers", "--fleets", "2"]);
    assert_eq!(few["tried"], 2, "it tries as many fleets as it was asked to");
    assert!(few["battles"].as_u64().unwrap() >= 400 + 2 * 40, "the battles counted are the ones fought: {}", few["battles"]);

    let mut led = start;
    led["sides"][0]["commander"] = json!({ "name": "Aldo Marsk", "level": 5, "attack": 5, "defence": 5, "maneuvering": 5, "coordination": 5 });
    led["sides"][0]["admirals"] = json!([led["sides"][0]["commander"], { "name": "Junior", "level": 1, "attack": 1, "defence": 1, "maneuvering": 1, "coordination": 1 }]);
    let mut second = led["sides"][0]["nations"][0]["forces"][0].clone();
    second["admiral"] = json!({ "name": "Falke", "level": 4, "attack": 4, "defence": 4, "maneuvering": 4, "coordination": 4 });
    led["sides"][0]["nations"][0]["forces"].as_array_mut().unwrap().push(second);
    let promoted = bench.sim("search", &[&bench.file("led", &led), "--change", "admiral,numbers", "--goal", "cheapest-win", "--most", "admiral=2", "--fleets", "100"]);
    for fleet in promoted["best"].as_array().unwrap() {
        let side = bench.code(fleet["code"].as_str().unwrap())["held"]["Battle"]["sides"][0].clone();
        for admiral in [&side["commander"], &side["nations"][0]["forces"][1]["admiral"]] {
            assert!(admiral["level"].as_i64().unwrap() <= 2, "no admiral is above the limit: {admiral:#}");
        }
    }

    let refit = bench.sim("search", &[&setup, "--change", "designs", "--most", "experience=7", "--fleets", "150"]);
    for fleet in refit["best"].as_array().unwrap() {
        assert!(fleet["experience"].as_i64().unwrap() <= 7 * SCALE, "refits stay within the experience: {fleet:#}");
        let changed = nation(&bench.code(fleet["code"].as_str().unwrap())["held"]);
        let (mut added, mut swapped, mut removed) = (0, 0, 0);
        for (now, was) in changed["designs"].as_array().unwrap().iter().zip(nation(&held)["designs"].as_array().unwrap()).filter(|(now, _)| [json!("Anvil"), json!("Picket")].contains(&now["name"])) {
            let (now, was) = (now["modules"].as_object().unwrap(), was["modules"].as_object().unwrap());
            added += now.keys().filter(|slot| !was.contains_key(*slot)).count() as i64;
            removed += was.keys().filter(|slot| !now.contains_key(*slot)).count() as i64;
            swapped += now.iter().filter(|(slot, module)| was.get(*slot).is_some_and(|before| before != *module)).count() as i64;
        }
        assert_eq!(fleet["experience"], (added * 4 + swapped * 3 + removed) * SCALE, "adding, replacing and removing each cost what the game asks: {fleet:#}");
        let counts = |nation: &Value| nation["forces"][0]["ships"].as_array().unwrap().iter().map(|group| group["count"].clone()).collect::<Vec<_>>();
        assert_eq!(counts(&changed), counts(&nation(&held)), "only designs change, not numbers");
    }
}

#[test]
fn a_search_that_fits_new_parts_also_researches_them() {
    let bench = Bench::with("sim-study", vec![navy::gun_mod()]);
    let mut start = versus(&[(BATTLESHIP, 3)], &[(BATTLESHIP, 3)]);
    start["sides"][0]["nations"][0]["technologies"] = json!([]);
    start["sides"][0]["nations"][0]["designs"][BATTLESHIP]["modules"]["zz_main_slot"] = json!("zz_short_gun");
    let found = bench.sim("search", &[&bench.file("start", &start), "--change", "designs,research", "--goal", "win-chance", "--most", "production=1000000", "--most", "year=1940", "--fleets", "150"]);
    let best = found["best"].as_array().unwrap();
    let gun = |nation: &Value| nation["designs"][BATTLESHIP]["modules"]["zz_main_slot"].clone();
    let nations: Vec<Value> = best.iter().map(|fleet| bench.code(fleet["code"].as_str().unwrap())["held"]["Battle"]["sides"][0]["nations"][0].clone()).collect();
    assert!(nations.iter().any(|nation| gun(nation) != "zz_short_gun"), "a heavier gun is found: {found:#}");
    for nation in nations.iter().filter(|nation| gun(nation) != "zz_short_gun") {
        let needed = if gun(nation) == TWIN_GUN { "zz_twin_mounts" } else { "zz_shipwrights" };
        assert!(nation["technologies"].as_array().unwrap().contains(&json!(needed)), "{needed} is researched for {}", gun(nation));
    }
}

#[test]
fn codes_carry_a_battle_a_fleet_and_a_design_and_a_bad_code_says_why_it_is_refused() {
    let bench = Bench::new("sim-codes");
    let battle = versus(&[(BATTLESHIP, 1)], &[(DESTROYER, 3)]);
    let shared = [
        ("battle", json!({ "Battle": battle })),
        ("fleet", json!({ "Fleet": navy::fleet(OWN, LINE, "High", &[(CRUISER, 2)]) })),
        ("design", json!({ "Design": navy::designs()[BATTLESHIP] })),
    ];
    let [battle, ..] = shared.map(|(name, held)| {
        let made = bench.code(&bench.file(name, &held));
        let read = bench.code(made["code"].as_str().unwrap());
        assert_eq!(read, made, "a {name} reads back from its code as it was");
        made
    });
    assert_eq!(battle["held"]["Battle"]["sides"][0]["nations"][0]["designs"][BATTLESHIP]["modules"]["zz_main_slot"], LONG_GUN);

    let code = battle["code"].as_str().unwrap();
    let middle = code.len() / 2;
    let swapped = if &code[middle..=middle] == "A" { "B" } else { "A" };
    let damaged = format!("{}{swapped}{}", &code[..middle], &code[middle + 1..]);
    let (class, refused, message) = bench.refusal(&["simulator".into(), "setup".into(), damaged]);
    assert_eq!((class.as_str(), refused.as_str()), ("usage", "simulator.setup"));
    assert!(message.contains("missing or changed"), "{message}");

    let mut lost = versus(&[(BATTLESHIP, 1)], &[(DESTROYER, 3)]);
    lost["sides"][0]["nations"][0]["designs"][BATTLESHIP]["modules"]["zz_main_slot"] = json!("zz_vanished_gun");
    let code = bench.code(&bench.file("lost", &lost))["code"].as_str().unwrap().to_owned();
    let (class, refused, message) = bench.refusal(&bench.args("run", &[&code]));
    assert_eq!((class.as_str(), refused.as_str()), ("usage", "simulator.missing"));
    assert!(message.contains("zz_vanished_gun"), "{message}");

    let mut lost = versus(&[(BATTLESHIP, 1)], &[(DESTROYER, 3)]);
    lost["sides"][0]["nations"][0]["doctrine"] = json!({ "grand": "zz_vanished_doctrine", "tracks": {} });
    lost["sides"][1]["nations"][0]["ideas"] = json!(["zz_vanished_spirit"]);
    let (_, refused, message) = bench.refusal(&bench.args("run", &[&bench.file("bonuses", &lost)]));
    assert_eq!(refused, "simulator.missing");
    assert!(message.contains("zz_vanished_doctrine") && message.contains("zz_vanished_spirit"), "{message}");

    let fleet = bench.code(&bench.file("own", &json!({ "Fleet": navy::fleet(OWN, LINE, "High", &[(CRUISER, 2)]) })))["code"].as_str().unwrap().to_owned();
    let matched = bench.sim("setup", &[&format!("{fleet} vs ZZB:1936")])["held"]["Battle"]["sides"].clone();
    assert_eq!([&matched[0]["nations"][0]["tag"], &matched[1]["nations"][0]["tag"]], [OWN, RIVAL], "a fleet code can take either side");
}

#[test]
fn a_command_that_cannot_do_what_is_asked_says_which_part_it_cannot_use() {
    let bench = Bench::new("sim-refused");
    let refuse = |args: &[&str], wanted: &str| {
        let (_, code, message) = bench.refusal(&args.iter().chain(&["--data", &*bench.profile]).map(|arg| (*arg).to_owned()).collect::<Vec<_>>());
        assert_eq!(code, wanted, "{args:?}: {message}");
        assert!(!message.is_empty(), "{args:?} says why");
    };
    let recording = bench.world.recording.to_string_lossy();
    let even = bench.file("even", &versus(&[(DESTROYER, 1)], &[(DESTROYER, 1)]));
    let empty = bench.file("empty", &versus(&[], &[(DESTROYER, 1)]));
    refuse(&["simulator", "setup", "ZZX:1936", "--recording", &recording], "simulator.navy");
    refuse(&["simulator", "setup", "battle 9", "--recording", &recording], "simulator.battle");
    refuse(&["simulator", "setup", "battle 0", "--recording", &recording, "--hour", "1900.1.1"], "hour.outside");
    refuse(&["simulator", "search", &even, "--recording", &recording, "--against", "Zed Nobody"], "simulator.setup");
    refuse(&["simulator", "search", &empty, "--recording", &recording, "--side", "own"], "simulator.noShips");
    refuse(&["simulator", "catalogue", "--recording", &format!("{recording}.gone")], "recording.notFound");
    refuse(&["simulator", "catalogue", "--hour", "5"], "args.missing");
    refuse(&["simulator", "catalogue", "--fields", "boats"], "args.invalid");
    refuse(&["simulator", "run", &even, "--battles", "0"], "args.invalid");
    refuse(&["simulator", "search", &even, "--change", "weather"], "args.invalid");
    refuse(&["simulator", "catalogue"], "simulator.unread");
    let unset = bench.session.folder.join("unset").to_string_lossy().into_owned();
    let (class, code, _) = bench.refusal(&["simulator", "catalogue", "--data", &unset].map(str::to_owned));
    assert_eq!((class.as_str(), code.as_str()), ("unavailable", "simulator.noGame"));
}

struct Page<'a> {
    bench: &'a Bench,
    folder: PathBuf,
}

impl<'a> Page<'a> {
    fn new(bench: &'a Bench) -> Self {
        let folder = bench.session.folder.join("page");
        std::fs::create_dir_all(folder.join("elsewhere")).unwrap();
        Self { bench, folder }
    }

    fn snapshot(&self, name: &str) -> Value {
        json!({ "snapshot": self.folder.join(format!("{name}.json")).to_string_lossy() })
    }

    fn read(&self, name: &str) -> Value {
        serde_json::from_slice(&std::fs::read(self.folder.join(format!("{name}.json"))).unwrap()).unwrap()
    }

    fn notices(&self, name: &str) -> Vec<String> {
        self.read(name)["app"]["notices"].as_array().unwrap().iter().map(|notice| notice["text"].as_str().unwrap().to_owned()).collect()
    }

    fn seen(&self, name: &str) -> Vec<String> {
        assert_eq!(self.notices(name), Vec::<String>::new(), "nothing is refused by {name}");
        self.labels(name)
    }

    fn labels(&self, name: &str) -> Vec<String> {
        self.read(name)["accessibility"].as_array().unwrap().iter().flat_map(|node| [&node["label"], &node["value"]]).filter_map(Value::as_str).map(str::to_owned).collect()
    }

    fn choose_recorded(&self) -> Vec<String> {
        let choice = format!("{OWN_NAME} against {RIVAL_NAME}, Quarter Sea");
        let mut steps = vec![press(RECORDED_BATTLES), until(&choice)];
        steps.extend(pressed(&choice));
        steps.extend(pressed(&on(OWN_NAME, Panel::Forces)));
        self.play(steps);
        self.labels("end")
    }

    fn play(&self, steps: Vec<Value>) {
        let mut script = vec![json!({ "scratch": self.folder.to_string_lossy() }), json!("settle"), frames(2), press(NAVAL_SIMULATOR), until(SHARE)];
        script.extend(settled());
        script.extend(steps);
        script.push(self.snapshot("end"));
        let path = self.folder.join("script.json");
        std::fs::write(&path, serde_json::to_vec(&script).unwrap()).unwrap();
        let elsewhere = self.folder.join("elsewhere");
        let world = &self.bench.world;
        let mut command = Command::new(battleplan());
        command.arg("--headless").arg("--data").arg(self.folder.join("data")).arg("--script").arg(&path).arg("--snapshot").arg(self.folder.join("last.json"));
        command.args(["--size", "1600x1000", "--scale", &common::one_pixel_per_point()]);
        command.arg("--recording").arg(&world.recording).arg("--game").arg(&world.game.game_dir).arg("--user").arg(&world.game.user_dir);
        for (name, _) in platform::redirect(&elsewhere, &elsewhere) {
            command.env(name, &elsewhere);
        }
        command.env("BATTLEPLAN_BUNDLED_FONTS", "1");
        command.env("BATTLEPLAN_TEST_SHADER_CACHE", std::env::temp_dir().join("battleplan-test-shaders"));
        command.env("BATTLEPLAN_HEADLESS_NO_DRAW", "1");
        let out = command.output().expect("the program starts");
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success() && !said.contains(PANIC), "the page's script plays to its end: {said}");
    }
}

fn frames(count: u32) -> Value {
    json!({ "frames": { "count": count, "dt": 1.0 / 60.0 } })
}

fn press(label: &str) -> Value {
    json!({ "press": label })
}

fn until(label: &str) -> Value {
    json!({ "until": { "label": label, "frames": 6000 } })
}

fn settled() -> Vec<Value> {
    vec![frames(2), json!("settle"), frames(2), json!("settle"), frames(2)]
}

fn pressed(label: &str) -> Vec<Value> {
    std::iter::once(press(label)).chain(settled()).collect()
}

fn typed(field: &str, text: &str) -> Vec<Value> {
    vec![press(field), frames(1), json!({ "key": { "name": "A", "ctrl": true } }), json!({ "text": text }), frames(2)]
}

fn on(side: &str, panel: Panel) -> String {
    format!("{side} {}", panel.label())
}

fn both_sides() -> Vec<String> {
    [OWN_NAME, RIVAL_NAME].iter().flat_map(|side| Panel::ALL.map(|(panel, _)| on(side, panel))).collect()
}

fn pasted(code: &str) -> Vec<Value> {
    [pressed(SHARE), typed(PASTE_CODE, code), pressed(USE_CODE)].concat()
}

fn figures(seen: &[String]) -> Vec<&String> {
    seen.iter().filter(|text| text.contains(" of ") || text.ends_with('%')).collect()
}

fn shows(seen: &[String], wanted: &str) -> bool {
    seen.iter().any(|text| text == wanted)
}

#[test]
fn with_a_recording_open_the_page_starts_with_two_starting_navies_already_fighting() {
    let bench = Bench::new("sim-start");
    let page = Page::new(&bench);
    page.play(Vec::new());
    let seen = page.seen("end");
    for panel in both_sides() {
        assert!(shows(&seen, &panel), "both sides have a starting navy, with {panel}: {seen:?}");
    }
    assert!(!figures(&seen).is_empty(), "they have already fought: {seen:?}");
    assert!(shows(&seen, PLAY) && !shows(&seen, NOT_DRAWN), "a typical battle can be played in the game's battle window: {seen:?}");
    assert!(seen.iter().any(|text| text.lines().filter(|line| line.ends_with(" Anvil")).count() == 2), "the window shows each side's battleships: {seen:?}");
    let row = |wanted: &str| seen.iter().find_map(|text| text.lines().position(|line| line == wanted)).unwrap_or_else(|| panic!("the window has a row of {wanted}: {seen:?}"));
    assert!(row("5 Picket") < row("1 Picket 2"), "ships of the kind the game lists last stand first: {seen:?}");
    let report = bench.sim("run", &["ZZA:1936 vs ZZB:1936"])["report"].clone();
    let ships = [0, 1].map(|side: usize| classes(&report, side).iter().map(|class| (class["name"].as_str().unwrap(), class["count"].as_u64().unwrap())).collect::<Vec<_>>());
    assert_eq!(ships, [vec![("Anvil", 3), ("Picket", 8)], vec![("Anvil", 2), ("Picket", 5), ("Picket 2", 1)]], "the starting navies come from the game's history");
}

#[test]
fn every_ship_and_plane_in_the_battle_window_faces_the_enemy_until_it_leaves() {
    use content_reader_layers::ResolveOptions;
    use content_reader_layers::content::{GatherOptions, ResolvedContent, gather};
    use viewer_game_windows::facts::{Art, Asked, Facts, View, Window};
    use viewer_window_host::Composition;
    use viewer_window_host::naval_battle::{Column, Figures, Hover, Planes, Ships, Shown, Side};

    const FRAME: usize = 20;

    let folder = std::env::temp_dir().join(format!("battleplan-sim-facing-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let game = navy::world(&folder, "sim-facing", Vec::new()).game;
    let (game_dir, user_dir, cache_dir) = (game.game_dir.clone(), game.user_dir.clone(), game.cache_dir.clone());
    let layers = gather(&GatherOptions { game_dir: game_dir.clone(), user_dir: user_dir.clone(), cache_dir: cache_dir.clone(), dlc_order: None }).unwrap().layers;
    let art = Art {
        source_id: "facing".into(),
        revision: "1".into(),
        content: std::sync::Arc::new(ResolvedContent { layers: layers.clone(), stats: Default::default(), changed: Vec::new(), notes: Vec::new() }),
        layers,
        resolve: ResolveOptions { game_dir, user_dir, cache_dir },
        visual_revision: String::new(),
        language: "l_english".into(),
        decode: Default::default(),
        warnings: Vec::new(),
    };
    let said = |what: &str| Hover { text: format!("about {what}"), delayed: format!("more about {what}") };
    let ships = |kind: &str, leaving: bool| Ships { column: Column::Battle, sprite: format!("zz_{kind}"), count: 1, strength: 100, organisation: 100, escape: None, leaving, pride: kind == "battleship", unknown: kind == "carrier", flag: None, title: kind.into(), hover: said(kind) };
    let side = |crowded: bool| Side {
        admiral: None,
        flag: None,
        figures: Figures::default(),
        crowded,
        ships: vec![ships("battleship", false), ships("destroyer", false), ships("carrier", false), ships("submarine", true)],
        planes: vec![Planes { icons: vec!["GFX_navalcombat_ship_icon_zz_cruiser".into()], flying: 1, full: 1, grounded: true, flag: None, title: "planes".into(), hover: said("planes") }],
    };
    let composed = |weather: Vec<String>, sides: [Side; 2]| {
        let weather = weather.into_iter().map(|name| (name.clone(), said(&name))).collect();
        let hovers = vec![("header_container/carrier_penalty_attacker".into(), said("the deck"))];
        let shown = Shown { title: "Facing".into(), terrain: "zz_deeps".into(), night: false, weather, balance: 50, sides, hovers, pride: said("the pride"), fleeing: false, tags: Vec::new() };
        let asked = Asked { kind: "naval battle".into(), subject: String::new(), source_id: "facing".into(), revision: "1".into(), branch: 0, hour: 0 };
        let facts = Facts::new(asked, None, shown, Vec::new());
        let (view, cancel) = (View { scale: 1.0, ..View::default() }, std::sync::atomic::AtomicBool::new(false));
        viewer_game_windows::naval_battle::NAVAL_BATTLE.compose(&Default::default(), &art, &facts, &view, &cancel).unwrap_or_else(|why| panic!("the window is laid out: {why}"))
    };
    let icons = |window: &Composition| -> Vec<(f32, f32, f32)> {
        window.batch.quads.iter().filter_map(|quad| quad.exact.as_ref()).filter_map(|exact| Some((exact.corners[0][0], exact.native.as_ref()?))).filter(|(_, picture)| picture.path.ends_with("icon")).map(|(x, picture)| (x, picture.constants[FRAME], picture.constants[FRAME + 2])).collect()
    };
    let window = composed(Vec::new(), [side(true), side(false)]);
    let middle = window.logical_size[0] as f32 / 2.0;
    let drawn = icons(&window);
    let rightward = |left: bool| {
        let held: Vec<bool> = drawn.iter().filter(|(x, from, next)| (*x < middle) == left && (next - from - 0.5).abs() < 0.01).map(|(_, from, _)| *from > 0.25).collect();
        (held.iter().filter(|right| **right).count(), held.len())
    };
    assert_eq!(rightward(true), (4, 5), "on the left all but the one leaving face right: {middle} {drawn:?}");
    assert_eq!(rightward(false), (1, 5), "on the right only the one leaving faces right: {drawn:?}");
    let told = |window: &Composition, what: &str| {
        let regions = window.regions.iter().filter(|region| region.tooltip.as_ref().is_some_and(|tip| tip.title == format!("about {what}") && tip.body.as_ref() == Some(&format!("more about {what}"))));
        regions.map(|region| (region.rect[0] < middle, viewer_window_host::naval_battle::beside_window(&region.path))).collect::<std::collections::BTreeSet<_>>()
    };
    let both = std::collections::BTreeSet::from([(true, true), (false, true)]);
    for what in ["battleship", "destroyer", "carrier", "submarine", "planes"] {
        assert_eq!(told(&window, what), both, "on both sides the row of the {what} says what it is, beside the window: {:?}", window.regions);
    }
    assert!(told(&window, "the deck").iter().all(|(_, beside)| !beside) && !told(&window, "the deck").is_empty(), "what is above the ships is told at the pointer");
    assert!(window.lights.iter().any(|light| viewer_window_host::naval_battle::disengages(&light.path)), "Disengage lights up under the pointer");
    let shades = |name: &str| window.batch.quads.iter().filter(|quad| quad.exact.as_ref().and_then(|exact| exact.native.as_ref()).is_some_and(|picture| picture.path.ends_with(name))).map(|quad| quad.color).collect::<Vec<_>>();
    assert_eq!([shades("carrier_penalty_attacker"), shades("carrier_penalty_defender")].concat(), [[1.0; 4], [1.0, 1.0, 1.0, 0.5]], "the planes warning is faint until too many planes are up");
    assert_eq!(shades("icon").iter().filter(|shade| **shade != [1.0; 4]).count(), 2, "each side's pride of the fleet, and no other ship, has its own colour: {:?}", shades("icon"));
    let empty = || Side { ships: Vec::new(), planes: Vec::new(), ..side(false) };
    let stormy = composed(vec!["weather_rain_heavy".into()], [empty(), empty()]);
    assert_eq!(told(&stormy, "weather_rain_heavy").len(), 1, "the weather's picture says what it does");
    let badges = icons(&stormy);
    assert!(badges.len() == 1 && badges[0].1 > 0.25, "heavy rain shows its own picture from the row of weather pictures: {badges:?}");
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn the_battle_window_tells_about_what_is_pointed_at_and_disengage_orders_the_fleet_out() {
    let bench = Bench::new("sim-pointing");
    let page = Page::new(&bench);
    let battle = versus(&[(BATTLESHIP, 2), (DESTROYER, 4)], &[(BATTLESHIP, 2), (DESTROYER, 4)]);
    let shared = bench.code(&bench.file("battle", &json!({ "Battle": battle })))["code"].as_str().unwrap().to_owned();
    let mut steps = pasted(&shared);
    steps.push(page.snapshot("window"));
    page.play(steps.clone());
    let named = |name: &str, wanted: &dyn Fn(&str) -> bool| {
        let held = page.read(name)["accessibility"].as_array().unwrap().iter().find(|node| node["label"].as_str().is_some_and(wanted)).cloned();
        held.unwrap_or_else(|| panic!("{name} shows it: {:?}", page.labels(name)))
    };
    let window = |name: &str| named(name, &|label| label.contains("4 Picket\n2 Anvil"));
    let bounds: Vec<f64> = window("window")["bounds"].as_array().unwrap().iter().map(number).collect();
    let point = |x: f64, y: f64| [bounds[0] + x, bounds[1] + y];
    let button = point(f64::from(navy::DISENGAGE_AT) + 1.0, 1.0);
    let mut led = battle;
    let admiral = |name: &str, level: i32| json!({ "name": name, "level": level, "attack": 1, "defence": 1, "maneuvering": 1, "coordination": 1, "traits": ["zz_sharp_eye"] });
    let mut second = led["sides"][0]["nations"][0]["forces"][0].clone();
    second["admiral"] = admiral("Falke", 3);
    led["sides"][0]["nations"][0]["forces"].as_array_mut().unwrap().push(second);
    led["sides"][0]["commander"] = admiral("Marsk", 1);
    led["sides"][0]["nations"][0]["designs"][DESTROYER]["built_as"] = json!("zz_leader");
    led["sides"][1]["commander"] = admiral("Igel", 2);
    led["sides"][1]["commander"]["rests"] = json!(360);
    let mut ally = led["sides"][0]["nations"][0].clone();
    (ally["forces"], ally["convoys"]) = (json!([]), json!([{ "count": 3 }]));
    led["sides"][1]["nations"][0]["convoys"] = json!([{ "count": 5 }]);
    led["sides"][1]["nations"].as_array_mut().unwrap().push(ally);
    steps.extend(pasted(bench.code(&bench.file("led", &json!({ "Battle": led })))["code"].as_str().unwrap()));
    for (name, x) in [("portrait", navy::PORTRAIT_AT), ("positioning", navy::POSITIONING_AT[0]), ("rival positioning", navy::POSITIONING_AT[1])] {
        let [x, y] = point(f64::from(x) + 1.0, 1.0);
        steps.push(json!({ "move": { "x": x, "y": y } }));
        steps.extend(settled());
        steps.push(page.snapshot(name));
    }
    steps.extend(pasted(&shared));
    for (name, [x, y]) in [("battleships", point(101.0, 91.0)), ("destroyers", point(201.0, 91.0)), ("disengage", button), ("away", [2.0, 2.0])] {
        steps.push(json!({ "move": { "x": x, "y": y } }));
        steps.extend(settled());
        steps.push(page.snapshot(name));
    }
    steps.push(json!({ "click": { "x": button[0], "y": button[1] } }));
    steps.extend(settled());
    steps.extend(pressed(&on(OWN_NAME, Panel::Forces)));
    steps.extend(pressed("Condition"));
    page.play(steps);
    let told = |name: &str| window(name)["value"].as_str().map(str::to_owned);
    for (name, wanted) in [("battleships", "Anvil"), ("destroyers", "Picket"), ("disengage", "Break Off")] {
        assert!(told(name).is_some_and(|tip| tip.contains(wanted)), "{name} say what they are: {:?} in {bounds:?}", told(name));
    }
    assert_eq!(told("away"), None, "nothing is told once the pointer has left");
    let tip = |name: &str| page.read(name)["accessibility"].as_array().unwrap().iter().find(|node| node["label"].as_str().is_some_and(|label| label.contains("Anvil") && label.contains("Picket"))).and_then(|node| node["value"].as_str()).unwrap_or_default().to_owned();
    let [portrait, positioning, rival] = ["portrait", "positioning", "rival positioning"].map(tip);
    assert!(portrait.contains("Falke") && positioning.contains("Falke") && !positioning.contains("Marsk"), "the admiral who commands is named, with what they add: {portrait:?} {positioning:?}");
    let seen = page.seen("portrait");
    let rows = |wanted: &str| seen.iter().any(|text| text.contains("Anvil") && text.lines().any(|line| line == wanted));
    assert!(rows("5 Convoys") && rows("3 Convoys"), "each country's convoys have a row of their own, under their flag: {seen:?}");
    let capitals = seen.iter().position(|text| text == "Capital Ships").map(|at| seen[at + 1].as_str());
    assert_eq!(capitals, Some("12"), "small ships built as a capital class count as capital ships: {seen:?}");
    assert!(!rival.is_empty() && !rival.contains("Igel"), "an admiral who does not count yet adds nothing: {rival:?}");
    let order = named("end", &|label| label == "Disengage After");
    assert_eq!(order["value"], "0", "the fleet leaves in the hour that was on the screen: {order}");
}

#[test]
fn the_page_fights_edits_undoes_saves_and_shares_a_battle_and_keeps_it_through_a_restart() {
    let bench = Bench::new("sim-page");
    let page = Page::new(&bench);
    let forces = on(OWN_NAME, Panel::Forces);
    let code = |name: &str, battle: Value| bench.code(&bench.file(name, &json!({ "Battle": battle })))["code"].as_str().unwrap().to_owned();
    let mut steps = pasted(&code("first", versus(&[(BATTLESHIP, 2), (DESTROYER, 4)], &[(BATTLESHIP, 2), (DESTROYER, 4)])));
    steps.push(page.snapshot("opened"));
    steps.extend(pressed(&forces));
    steps.push(page.snapshot("editing"));
    steps.extend(pressed(&format!("{INCREASE} Anvil Count")));
    steps.extend(pressed(&forces));
    steps.push(page.snapshot("more"));
    steps.extend(pressed(UNDO));
    steps.push(page.snapshot("undone"));
    steps.extend(pressed(SAVED));
    steps.extend(typed(BATTLE_NAME, SAVED_NAME));
    steps.extend(pressed(SAVE));
    steps.push(json!({ "key": { "name": "Escape" } }));
    steps.extend(settled());
    let places: Vec<String> = both_sides().into_iter().chain(Tab::ALL.iter().rev().map(|(_, label)| (*label).to_owned())).collect();
    for place in &places {
        steps.extend(pressed(place));
        steps.push(page.snapshot(place));
    }
    page.play(steps);

    let opened = page.seen("opened");
    for panel in both_sides() {
        assert!(shows(&opened, &panel), "both sides show, with {panel}: {opened:?}");
    }
    assert!(!figures(&opened).is_empty(), "the battle's results show: {opened:?}");
    let (editing, more, undone) = (page.seen("editing"), page.seen("more"), page.seen("undone"));
    assert!(shows(&editing, "Anvil Count"), "the ships of the side can be changed: {editing:?}");
    assert_ne!(figures(&more), figures(&opened), "another battleship changes the results");
    assert_eq!(figures(&undone), figures(&opened), "undo brings the first results back");
    for place in &places {
        page.seen(place);
    }
    page.seen("end");

    let mut steps = pressed(SAVED);
    steps.push(page.snapshot("restarted"));
    steps.push(json!({ "key": { "name": "Escape" } }));
    steps.extend(settled());
    steps.push(page.snapshot("reopened"));
    steps.extend(pasted(&code("second", versus(&[(CRUISER, 5)], &[(SUBMARINE, 3)]))));
    steps.extend(pressed(&forces));
    steps.push(page.snapshot("pasted"));
    steps.extend(pressed(SHARE));
    steps.extend(pressed(COPY_BATTLE));
    steps.push(page.snapshot("copied"));
    page.play(steps);
    let restarted = page.seen("restarted");
    assert!(restarted.iter().any(|text| text.contains(SAVED_NAME)), "the saved battle is still there after a restart: {restarted:?}");
    assert_eq!(figures(&page.seen("reopened")), figures(&opened), "the battle that was on screen is fought again as it was");
    let pasted = page.seen("pasted");
    assert!(shows(&pasted, "Rover Count") && !shows(&pasted, "Anvil Count"), "the pasted battle replaces the one on screen: {pasted:?}");
    let said = page.notices("copied");
    assert!(said.len() == 1 && said[0].starts_with("Copied"), "copying the battle says so and nothing else: {said:?}");
}

#[test]
fn an_ally_without_an_admiral_does_not_fight_under_the_host() {
    let bench = Bench::with("sim-ally", vec![navy::no_admiral_mod()]);
    let page = Page::new(&bench);
    let mut battle = versus(&[(BATTLESHIP, 2)], &[(BATTLESHIP, 2)]);
    battle["sides"][0]["commander"] = json!({ "name": "Marsk", "level": 3, "attack": 3, "defence": 3, "maneuvering": 3, "coordination": 3 });
    let code = bench.code(&bench.file("battle", &json!({ "Battle": battle })))["code"].as_str().unwrap().to_owned();
    let choose = format!("{CHANGE_FLEET}: {OWN_NAME}");
    let joined = on(&format!("{OWN_NAME} +1"), Panel::Forces);
    page.play([pasted(&code), pressed(&choose), pressed(ADD_ALLY), pressed(STARTING_NAVIES), pressed(RIVAL_NAME), pressed(&joined), pressed(RIVAL_NAME), pressed("Condition")].concat());
    let seen = page.read("end");
    let led = seen["accessibility"].as_array().unwrap().iter().find(|node| node["label"] == "Task Force Admiral").map(|node| node["value"].clone());
    assert_eq!(led, Some(json!("No Admiral")), "the ally's ships have no admiral, not the host's: {:?}", page.labels("end"));
}

#[test]
fn the_page_sends_patrols_out_and_a_search_finds_a_fleet_to_use() {
    let bench = Bench::new("sim-page-search");
    let page = Page::new(&bench);
    let fleet = [(BATTLESHIP, 2), (DESTROYER, 4)];
    let mut whole = versus(&fleet, &fleet);
    whole["sides"][0]["gaps"] = json!(["Zed Gap"]);
    let start = bench.code(&bench.file("start", &json!({ "Battle": whole })))["code"].as_str().unwrap().to_owned();
    let best = format!("{USE_FLEET} 1");
    let mut tired = versus(&fleet, &fleet);
    tired["sides"][1]["nations"][0]["forces"][0]["fuel"] = json!(SCALE / 2);
    let weary = bench.code(&bench.file("weary", &json!({ "Battle": tired })))["code"].as_str().unwrap().to_owned();
    let place = |tab: Tab| Tab::ALL.iter().find(|(held, _)| *held == tab).unwrap().1;
    let steps = [
        pasted(&start),
        pressed(WHOLE_ENCOUNTER),
        vec![page.snapshot("ashore")],
        pressed(SEND_PATROLS),
        vec![page.snapshot("met")],
        pressed(START_IN_BATTLE),
        vec![page.snapshot("before")],
        pressed(place(Tab::Search)),
        typed(FLEETS_TO_TRY, "100"),
        vec![json!({ "key": { "name": "Enter" } })],
        settled(),
        pressed(FIND),
        vec![until(&best), page.snapshot("found")],
        pressed(RIVAL_NAME),
        pressed(&best),
        pressed(place(Tab::Battle)),
        vec![page.snapshot("used")],
        pressed(COMPARE_THIS),
        pasted(&weary),
        pressed(place(Tab::Search)),
        vec![page.snapshot("cleared")],
        pressed(place(Tab::Battle)),
        pressed(COMPARE_THIS),
        pressed(place(Tab::Compare)),
    ];
    page.play(steps.concat());
    let [ashore, met, before, found, used, cleared, compared] = ["ashore", "met", "before", "found", "used", "cleared", "end"].map(|name| page.seen(name));
    let ships = |seen: &[String]| seen.iter().filter(|text| text.ends_with(" ships")).cloned().collect::<Vec<_>>();
    assert_eq!(ships(&used).last(), ships(&before).last(), "the fleet found is used for the side that was searched, whichever side is picked now");
    assert!(!shows(&cleared, &best), "another battle clears what was found for the last one: {cleared:?}");
    let fuel = format!("Enemy: {RIVAL} Line: Fuel");
    assert!(shows(&compared, &fuel) && !shows(&compared, ALIKE), "a difference in fuel is listed: {compared:?}");
    assert!(shows(&ashore, SOME_LEFT_OUT), "that something was left out of a fleet is said also when the fleets never meet: {ashore:?}");
    assert!(shows(&ashore, NOBODY_LOOKING), "two strike forces wait in port and the page says so: {ashore:?}");
    assert!(!shows(&met, NOBODY_LOOKING) && !figures(&met).is_empty(), "patrols find each other and fight: {met:?}");
    assert!(shows(&found, &best), "the search offers a fleet: {found:?}");
    assert_ne!(figures(&used), figures(&before), "the chosen fleet is the one now fighting");
}

#[test]
fn a_recorded_battle_can_be_chosen_and_fought_again() {
    let bench = Bench::new("sim-recorded");
    let listed = bench.sim("catalogue", &["--fields", "recorded"])["recorded"].clone();
    let battles = listed["battles"].as_array().unwrap();
    assert_eq!(battles.len(), 2, "{listed:#}");
    assert_eq!((&battles[0]["sides"], &battles[0]["ships"]), (&json!([[OWN], [RIVAL]]), &json!(navy::BATTLE_SHIPS)));
    assert_eq!((battles[0]["startHour"].as_i64(), battles[0]["endHour"].as_i64()), (Some(navy::BATTLE_FROM.into()), Some(navy::BATTLE_TO.into())));
    assert_eq!(battles[0]["sunk"], json!(navy::SUNK_AT_THE_END), "a ship that sank in the last hour is counted");
    let setup = bench.sim("setup", &["battle 0"])["held"]["Battle"].clone();
    for side in setup["sides"].as_array().unwrap() {
        assert_eq!(side["nations"][0]["technologies"], json!(["zz_shipwrights"]), "a technology once finished counts, even where an older recording puts it back in research");
    }
    assert_eq!(setup["conditions"]["attacker"], "Own", "the recorded attacker attacks");
    let admiral = &setup["sides"][0]["commander"];
    assert!(admiral["name"] == navy::ADMIRAL_NAME && admiral["portrait"].as_str().is_some_and(|art| art.ends_with(&format!("/0/{}", navy::ADMIRAL_PORTRAIT))), "the recorded admiral commands, with a portrait the page can draw: {admiral:#}");
    let [rain, clears] = navy::RAIN_AFTER;
    assert_eq!((&setup["conditions"]["weather"], &setup["conditions"]["weather_changes"]), (&json!("Clear"), &json!([[rain, "HeavyRain"], [clears, "Clear"]])), "the weather changes when it did");
    let forces = setup["sides"][0]["nations"][0]["forces"].as_array().unwrap();
    let joins: Vec<_> = forces.iter().map(|force| (force["arrives"].as_i64().unwrap(), force["lines_up"].as_i64().unwrap(), force["ships"].as_array().unwrap().iter().map(|group| group["count"].as_u64().unwrap()).sum::<u64>())).collect();
    assert_eq!(joins, [(0, 0, 2), (navy::SEEN_AFTER.into(), navy::LINES_UP.into(), 1)], "a ship that joined later joins at the hour it did and lines up as long: {forces:#?}");
    assert!(forces.iter().flat_map(|force| force["ships"].as_array().unwrap()).all(|group| group["experience"] == navy::RECORDED_EXPERIENCE), "crews are as experienced as they were: {forces:#?}");
    assert!(forces.iter().flat_map(|force| force["ships"].as_array().unwrap()).all(|group| group["crew"] == navy::RECORDED_CREW), "ships are as short of crew as they were: {forces:#?}");
    assert_eq!(forces[0]["fuel"], navy::RECORDED_FUEL, "a task force on no mission is as short of fuel as its ships were in the battle: {forces:#?}");
    let report = bench.sim("run", &["battle 0"])["report"].clone();
    assert_eq!(report["problems"], gaps(&setup), "nothing is missing but what the recording does not hold");
    let ships = [0, 1].map(|side: usize| classes(&report, side).iter().map(|class| (class["name"].as_str().unwrap(), class["count"].as_u64().unwrap())).collect::<Vec<_>>());
    assert_eq!(ships, [vec![("Anvil", 1), ("Picket", 1), ("Picket 2", 1)], vec![("Anvil", 1), ("Picket", 1)]], "the recorded ships fight with their recorded designs");
    let types: Vec<_> = classes(&report, 0).iter().map(|class| class["sprite"].as_str().unwrap()).collect();
    assert_eq!(types, ["zz_battleship", "zz_destroyer", "zz_leader"], "a refitted ship is still what it was built as");
    assert_eq!((&setup["sides"][0]["disengages"], &setup["sides"][1]["disengages"]), (&Value::Null, &json!([navy::RIVAL_DISENGAGES + 1])), "a side whose waiting ships all flee at once, none of them any farther, was told to disengage after that hour's fight");
    let damage: Vec<_> = forces.iter().flat_map(|force| force["ships"].as_array().unwrap()).map(|group| &group["damage"]).filter(|damage| **damage != json!({})).collect();
    assert_eq!(damage, [&json!({ (navy::PART): navy::PART_HITS })], "a ship that was already damaged starts with the parts that were hit, and one hit later starts whole");
    let medals: Vec<_> = forces.iter().flat_map(|force| force["ships"].as_array().unwrap()).filter_map(|group| Some((&group["names"], group.get("medal_bonuses")?))).collect();
    let decorated = json!({ "naval_damage_factor": navy::RECORDED_MEDAL });
    assert_eq!(medals, [(&json!(["Zed Wren"]), &decorated), (&json!(["Zed Finch"]), &decorated)], "ships keep what their medals gave them, also one that joined later");
    assert_eq!(admiral["rests"], navy::ADMIRAL_RESTS, "an admiral new to the fleet gives nothing until the hour they did: {admiral:#}");
    assert!(wins(&report).iter().sum::<f64>() > 0.0, "the battle is fought: {:#}", report["wins"]);

    let page = Page::new(&bench);
    page.choose_recorded();
    let chosen = page.seen("end");
    assert!(shows(&chosen, "Zed Van"), "the recorded task force is on the page: {chosen:?}");
}

#[test]
fn a_recorded_raid_keeps_the_convoys_country_and_the_carriers_planes() {
    let bench = Bench::new("sim-raid");
    let setup = bench.sim("setup", &["battle 1"])["held"]["Battle"].clone();
    let convoy = &setup["sides"][1];
    let owner = &convoy["nations"][0];
    let there = json!([{ "count": navy::RAID_CONVOYS - 1, "arrives": 0 }, { "count": 1, "arrives": 1 }]);
    assert_eq!((&owner["convoys"], &owner["tag"]), (&there, &json!(OWN)), "convoys without an escort still have their country and the hour they joined: {convoy:#}");
    let wings = setup["sides"][0]["nations"][0]["planes"].as_array().unwrap();
    let [aboard, ashore] = [true, false].map(|carrier| wings.iter().filter(|wing| wing["carrier"] == carrier).collect::<Vec<_>>());
    assert!(aboard.iter().all(|wing| wing["aboard"] == navy::RAIDER_NAME), "each wing is on the carrier it flew from: {wings:#?}");
    let order: Vec<_> = aboard.iter().map(|wing| wing["identity"].as_u64().unwrap()).collect();
    assert_eq!(order, navy::WINGS_IN_ORDER, "wings strike in the order the battle held them, and one it never held stays on deck");
    assert_eq!(aboard.iter().map(|wing| &wing["flight"]).collect::<Vec<_>>(), [0, 1, 2], "wings the battle held apart strike apart: {wings:#?}");
    let struck = ashore.iter().find(|wing| wing["identity"] == navy::ASHORE).expect("the wing from land strikes too");
    let through = struck["getting_through"].as_i64().unwrap_or(SCALE);
    assert!((through - SCALE / 2).abs() < SCALE / 100, "half of the strike from land gets past the fighters: {ashore:#?}");
    let met: Vec<_> = struck["intercepted"].as_array().unwrap().iter().map(|held| [&held["hour"], &held["disruption"], &held["free"]]).collect();
    assert_eq!(met, [[&json!(navy::RAID_STRIKE), &json!(navy::STOPS_HALF), &json!(navy::LEFT_TO_SEND)]], "a strike loses what the fighters stopped in its own hour, by the planes left once the targets before it on the wing's list had theirs: {struck:#}");
    assert_eq!(struck["planes"], navy::WING_PLANES + navy::SHOT_DOWN, "the planes lost in its first strike were still there when it struck: {struck:#}");
    let planes = bench.sim("catalogue", &["--fields", "planes"])["planes"].clone();
    let kite = &planes.as_array().unwrap().iter().find(|plane| plane["item"]["key"] == "zz_kite_1").expect("the kite is one of the planes")["group"];
    let improved = |stat: &str| wings.iter().map(|wing| wing[stat].as_i64().unwrap() - kite[stat].as_i64().unwrap()).collect::<BTreeSet<_>>();
    let gained = kite["strike_attack"].as_i64().unwrap() * navy::KITE_IMPROVED / SCALE;
    assert_eq!([improved("strike_attack"), improved("strike_targeting")], [BTreeSet::from([gained]), BTreeSet::from([0])], "recorded planes keep what their designer and country gave them: {wings:#?}");
    let report = bench.sim("run", &["battle 1"])["report"].clone();
    assert_eq!(report["problems"], gaps(&setup), "nothing is missing but what the recording does not hold");
    assert!(number(&report["sides"][0]["dealt"][4]) > 0.0, "the recorded planes strike: {:#}", report["sides"][0]["dealt"]);
}
