use egui::Id;
use naval_setup::SCALE;
use naval_setup::catalogue::Role;
use naval_setup::setup::{AirGroup, Cargo, Convoys, Nation};
use naval_setup::wording;

use super::{Desk, forces, parts};
use crate::components::Availability;
use crate::icons::Icon;
use crate::menu::{Menu, build};

pub(crate) const ADD_PLANES: &str = "Add Planes";
const CARGO: &str = "Cargo";
pub(crate) const NO_PLANES: &str = "No planes. Carrier planes fly from this country’s carriers; land-based planes join from outside.";

fn changed(desk: &mut Desk<'_>, (side, at): (usize, usize), step: Option<Id>, change: impl FnOnce(&mut Nation)) {
    desk.change(step, |setup| {
        if let Some(nation) = forces::nation(setup, side, at) {
            change(nation);
        }
    });
}

fn role(group: &AirGroup) -> &'static str {
    wording::wing(group.carrier, group.patrol, group.fighter)
}

fn carriers(desk: &Desk<'_>, nation: &Nation) -> Vec<String> {
    let deck = |design: usize| nation.designs.get(design).and_then(|design| desk.catalogue.role(design)) == Some(Role::Carrier);
    let groups = nation.forces.iter().enumerate().flat_map(|(force, held)| held.ships.iter().enumerate().map(move |(at, group)| (force, at, group.design)));
    groups.filter(|&(.., design)| deck(design)).flat_map(|(force, at, _)| nation.ship_names(force, at)).collect()
}

pub fn planes(m: &mut Menu<'_>, desk: &mut Desk<'_>, side: usize) {
    let Some(at) = forces::nations(m, desk, side) else { return };
    let place = (side, at);
    let c = m.kit.c;
    let id = Id::new(("simulator planes", side, at));
    let held = &desk.setup.sides[side].nations[at].planes;
    if held.is_empty() {
        parts::empty(m, NO_PLANES);
    }
    let ctx = m.ctx();
    for (row, group) in held.iter().enumerate() {
        let id = id.with(row);
        let open_id = id.with("open");
        let open = ctx.data(|data| data.get_temp::<bool>(open_id)).unwrap_or_default();
        let art = desk.catalogue.plane(group).and_then(|plane| parts::art(plane.item.icon.as_deref(), &group.name));
        let flown = group.aboard.as_ref().map_or_else(|| role(group).to_owned(), |ship| format!("{} · {ship}", role(group)));
        parts::pictured_line(m, row == 0, (art, Icon::Plane), &group.name, &flown, |m| {
            if let Some(to) = parts::stepper(m, id.with("count"), &format!("{} Count", group.name), f64::from(group.planes), wording::PLANES, "") {
                changed(desk, place, Some(id.with("count")), |nation| nation.planes[row].planes = to as i32);
            }
            if m.icon_toggle(open_id.with("button"), Icon::Sliders, &format!("Stats Of {}", group.name), open, Availability::Open).clicked() {
                ctx.data_mut(|data| data.insert_temp(open_id, !open));
            }
            if m.icon_button(id.with("remove"), Icon::Trash, &format!("Remove {}", group.name), true, Availability::Open).clicked() {
                changed(desk, place, None, |nation| {
                    nation.planes.remove(row);
                });
            }
        });
        if open {
            parts::padded(m, |m| stats(m, desk, place, row, group, id));
        }
    }
    crate::settings_page::hairline(m, true);
    let options: Vec<(Option<usize>, String)> = desk.catalogue.planes.iter().enumerate().map(|(at, plane)| (Some(at), format!("{} · {}", plane.item.name, role(&plane.group)))).collect();
    let marks = build::Marks { shown: Some(ADD_PLANES), find: Some("Search Planes"), ..Default::default() };
    parts::padded(m, |m| {
        m.row(c.button_gap, |m| {
            if let Some(Some(chosen)) = m.select_marked(id.with("add"), ADD_PLANES, &None, &options, c.simulator_select_width, &marks) {
                let plane = &desk.catalogue.planes[chosen];
                let group = AirGroup { name: plane.item.name.clone(), planes: wording::PLANES.step as i32, ..plane.group.clone() };
                changed(desk, place, None, |nation| nation.planes.push(group));
            }
        });
    });
}

fn stats(m: &mut Menu<'_>, desk: &mut Desk<'_>, place: (usize, usize), row: usize, group: &AirGroup, id: Id) {
    if group.carrier {
        let decks = carriers(desk, &desk.setup.sides[place.0].nations[place.1]);
        let options: Vec<(Option<String>, String)> =
            std::iter::once((None, "Any Carrier".to_owned())).chain(decks.into_iter().map(|ship| (Some(ship.clone()), ship))).collect();
        m.labelled_part("Carrier", |m| {
            if let Some(ship) = parts::select(m, id.with("aboard"), "Carrier", &group.aboard, &options) {
                changed(desk, place, None, |nation| nation.planes[row].aboard = ship);
            }
        });
    }
    if !group.patrol {
        let aces = desk.catalogue.aces.iter().filter(|ace| ace.fighter == group.fighter).map(|ace| (Some(ace.item.key.clone()), ace.item.name.clone()));
        let options: Vec<(Option<String>, String)> = std::iter::once((None, "No Ace".to_owned())).chain(aces).collect();
        m.labelled_part("Ace", |m| {
            if let Some(ace) = parts::select(m, id.with("ace"), "Ace", &group.ace, &options) {
                changed(desk, place, None, |nation| nation.planes[row].ace = ace);
            }
        });
    }
    let mut stat = |m: &mut Menu<'_>, name: &str, value: i64, set: fn(&mut AirGroup, i64)| {
        m.labelled_part(name, |m| {
            if let Some(to) = parts::stepper(m, id.with(name), name, wording::whole(value), wording::PLANE_STAT, "") {
                changed(desk, place, Some(id.with(name)), |nation| set(&mut nation.planes[row], wording::of_whole(to)));
            }
        });
    };
    stat(m, "Naval Attack", group.strike_attack, |group, to| group.strike_attack = to);
    stat(m, "Naval Targeting", group.strike_targeting, |group, to| group.strike_targeting = to);
    stat(m, "Air Attack", group.air_attack, |group, to| group.air_attack = to);
    stat(m, "Air Defence", group.air_defence, |group, to| group.air_defence = to);
    stat(m, "Agility", group.agility, |group, to| group.agility = to);
    stat(m, "Speed", group.speed, |group, to| group.speed = to);
    stat(m, "Surface Detection", group.surface_detection, |group, to| group.surface_detection = to);
    stat(m, "Submarine Detection", group.submarine_detection, |group, to| group.submarine_detection = to);
    if !group.fighter && !group.carrier && !group.patrol {
        m.labelled_noted("Night Flying", "How much of the dark its radar makes up for in finding the battle.", |m| {
            if let Some(to) = parts::percent(m, id.with("night"), "Night Flying", -group.night_penalty) {
                changed(desk, place, Some(id.with("night")), |nation| nation.planes[row].night_penalty = -to);
            }
        });
        if group.joins.is_some() {
            let options = [(true, wording::RECORDED.to_owned()), (false, wording::FIRST_CHANCE.to_owned())];
            m.labelled_noted("Joins", "When this wing enters the battle, and when it stops attacking.", |m| {
                if let Some(false) = parts::select(m, id.with("joins"), "Joins", &true, &options) {
                    changed(desk, place, None, |nation| {
                        let group = &mut nation.planes[row];
                        (group.joins, group.leaves, group.let_in) = (None, None, None);
                        group.intercepted.clear();
                    });
                }
            });
        }
    }
    if !group.fighter {
        m.labelled_noted("Getting Through", "The share of a strike that enemy fighters over the region do not stop.", |m| {
            if let Some(to) = parts::percent(m, id.with("through"), "Getting Through", group.getting_through) {
                changed(desk, place, Some(id.with("through")), |nation| {
                    let group = &mut nation.planes[row];
                    (group.getting_through, group.let_in) = (to, None);
                    group.intercepted.clear();
                });
            }
        });
    }
}

pub fn situation(m: &mut Menu<'_>, desk: &mut Desk<'_>, side: usize) {
    let id = Id::new(("simulator situation", side));
    let held = desk.setup.sides[side].clone();
    let conditions = desk.setup.conditions.clone();
    parts::section(m, "In The Battle", "");
    for (at, nation) in held.nations.iter().enumerate() {
        let none = [Convoys::default()];
        let groups = if nation.convoys.is_empty() { &none[..] } else { &nation.convoys[..] };
        for (row, group) in groups.iter().enumerate() {
            let name = wording::convoys(group);
            let name = if held.nations.len() > 1 { format!("{} {name}", desk.country(&nation.tag)) } else { name };
            let id = id.with(("convoys", at, row));
            parts::noted_line(m, (at, row) == (0, 0), &name, "Merchant ships in the fight.", |m| {
                if let Some(to) = parts::slider(m, id, &name, f64::from(group.count), wording::CONVOYS, "") {
                    desk.change(Some(id), |setup| {
                        let convoys = &mut setup.sides[side].nations[at].convoys;
                        if convoys.is_empty() {
                            convoys.push(Convoys::default());
                        }
                        convoys[row].count = to as u32;
                    });
                }
            });
        }
    }
    let own = |value: i64| if side == 0 { value } else { SCALE - value };
    parts::noted_line(m, held.nations.is_empty(), "Naval Dominance", "The side with more than half controls the region: its ships recover faster and some are saved from sinking.", |m| {
        if let Some(to) = parts::percent(m, id.with("dominance"), "Naval Dominance", own(conditions.dominance)) {
            desk.change(Some(id.with("dominance")), |setup| setup.conditions.dominance = own(to));
        }
    });
    crate::settings_page::hairline(m, true);
    parts::section(m, "While The Fleets Search", "These have no effect once a battle has begun");
    let mut first = true;
    let mut share = |m: &mut Menu<'_>, name: &str, note: &str, value: i64, set: &dyn Fn(&mut naval_setup::setup::Setup, i64)| {
        parts::noted_line(m, std::mem::take(&mut first), name, note, |m| {
            if let Some(to) = parts::percent(m, id.with(name), name, value) {
                desk.change(Some(id.with(name)), |setup| set(setup, to));
            }
        });
    };
    share(m, "Radar Cover", "Helps find the enemy.", held.radar, &|setup, to| setup.sides[side].radar = to);
    share(m, "Air Superiority", "This side’s hold on the sky over the region.", held.air_superiority, &|setup, to| setup.sides[side].air_superiority = to);
    share(m, "Mines Laid", "Damage enemy ships while they search.", held.mines, &|setup, to| setup.sides[side].mines = to);
    let toward = |value: i64| if side == 0 { value } else { -value };
    parts::noted_line(m, false, "Codebreaking Lead", "Above zero this side reads more of the enemy’s messages.", |m| {
        let value = wording::shares(toward(conditions.decryption)).round();
        if let Some(to) = parts::slider(m, id.with("codes"), "Codebreaking Lead", value, wording::LEAD, "%") {
            desk.change(Some(id.with("codes")), |setup| setup.conditions.decryption = toward(wording::of_shares(to)));
        }
    });
    for (at, nation) in held.nations.iter().enumerate() {
        let Some(cargo) = nation.merchants().next().map(|group| group.cargo) else { continue };
        let name = if held.nations.len() > 1 { format!("{} {CARGO}", desk.country(&nation.tag)) } else { CARGO.to_owned() };
        let options = Cargo::ALL.map(|cargo| (cargo, cargo.name().to_owned()));
        parts::noted_line(m, false, &name, "Raiders look for troops and invasions first, and close in on them much faster.", |m| {
            if let Some(cargo) = parts::select(m, id.with(("cargo", at)), &name, &cargo, &options) {
                desk.change(None, |setup| setup.sides[side].nations[at].convoys.iter_mut().for_each(|group| group.cargo = cargo));
            }
        });
    }
}
