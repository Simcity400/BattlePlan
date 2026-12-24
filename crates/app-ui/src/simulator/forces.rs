use app_state::simulator::SimulatorEvent;
use egui::Id;
use naval_setup::SCALE;
use naval_setup::setup::{Boldness, Commander, Group, Mission, Nation, RepairPriority, Setup, TaskForce};
use naval_setup::wording;
use scene_style::{SpaceRole, TypeRole};
use taffy::prelude::*;

use super::command::NO_ADMIRAL;
use super::{Desk, parts};
use crate::components::{Availability, Kind, Size};
use crate::icons::Icon;
use crate::menu::build::Segments;
use crate::menu::{Menu, build};

pub(crate) const DISENGAGE: &str = "Disengage";
pub(crate) const ADD_FORCE: &str = "Add Task Force";
pub(crate) const ADD_SHIPS: &str = "Add Ships";
pub(crate) const ADD_MEDAL: &str = "Add Medal";
pub(crate) const REMOVE_COUNTRY: &str = "Remove Country";
pub const NO_COUNTRY: &str = "Choose a fleet for this side first, from the arrow beside its name.";
pub const NO_DESIGNS: &str = "This country has no ship designs yet. Add one under Ship Designs.";

pub fn nations(m: &mut Menu<'_>, desk: &mut Desk<'_>, side: usize) -> Option<usize> {
    let held = &desk.setup.sides[side].nations;
    if held.is_empty() {
        parts::empty(m, NO_COUNTRY);
        return None;
    }
    let at = desk.sim.view().nation[side];
    if held.len() > 1 {
        let names: Vec<String> = held.iter().map(|nation| desk.country(&nation.tag).to_owned()).collect();
        let labels: Vec<&str> = names.iter().map(String::as_str).collect();
        let number = u8::from(side == 1);
        parts::padded(m, |m| {
            m.row(m.kit.c.button_gap, |m| {
                if let Some(at) = m.segments(Id::new(("simulator nations", side)), &Segments::new("Country", &labels, Some(at)).wrap()) {
                    desk.send(SimulatorEvent::Nation { side: number, at });
                }
                m.filler();
                if m.button_as(Id::new(("simulator remove nation", side)), Kind::Quiet, Size::Small, Some(Icon::Minus), REMOVE_COUNTRY, true).clicked() {
                    desk.change(None, |setup| {
                        setup.sides[side].nations.remove(at);
                    });
                }
            });
        });
        crate::settings_page::hairline(m, true);
    }
    Some(at)
}

pub fn nation(setup: &mut Setup, side: usize, at: usize) -> Option<&mut Nation> {
    setup.sides[side].nations.get_mut(at)
}

fn disengages(m: &mut Menu<'_>, desk: &mut Desk<'_>, side: usize) {
    let id = Id::new(("simulator disengages", side));
    let first = desk.setup.sides[side].disengages.first().copied();
    m.labelled_noted(DISENGAGE, "Every ship of this side turns to flee, and ships still on their way go home.", |m| {
        if let Some(to) = m.switch(id, first.is_some(), DISENGAGE, Availability::Open).to {
            desk.change(None, |setup| setup.sides[side].disengages = to.then_some(0).into_iter().collect());
        }
    });
    if let Some(hours) = first {
        m.labelled("Disengage After", |m| {
            if let Some(to) = parts::slider(m, id.with("after"), "Disengage After", f64::from(hours), wording::HOURS_AWAY, "h") {
                desk.change(Some(id.with("after")), |setup| setup.sides[side].disengages = vec![to as u32]);
            }
        });
    }
}

pub fn edit(m: &mut Menu<'_>, desk: &mut Desk<'_>, side: usize, width: f32) {
    let Some(at) = nations(m, desk, side) else { return };
    parts::padded(m, |m| disengages(m, desk, side));
    crate::settings_page::hairline(m, true);
    let held = &desk.setup.sides[side].nations[at];
    for (force, task_force) in held.forces.iter().enumerate() {
        if force > 0 {
            crate::settings_page::hairline(m, true);
        }
        one(m, desk, (side, at, force), task_force, width);
    }
    crate::settings_page::hairline(m, true);
    parts::padded(m, |m| {
        m.row(m.kit.c.button_gap, |m| {
            if m.button_as(Id::new(("simulator add force", side)), Kind::Secondary, Size::Small, Some(Icon::Plus), ADD_FORCE, true).clicked() {
                desk.change(None, |setup| {
                    if let Some(nation) = nation(setup, side, at) {
                        nation.forces.push(fresh(nation.forces.len()));
                    }
                });
            }
        });
    });
}

fn fresh(count: usize) -> TaskForce {
    TaskForce {
        name: format!("Task Force {}", count + 1),
        mission: Mission::default(),
        risk: Boldness::default(),
        stance: Default::default(),
        fuel: SCALE,
        supply: SCALE,
        arrives: 0,
        admiral: None,
        lines_up: None,
        leaving: false,
        ordered_out: None,
        identity: None,
        repair: RepairPriority::default(),
        efficiency: SCALE,
        ships: Vec::new(),
    }
}

type Place = (usize, usize, usize);

fn changed(desk: &mut Desk<'_>, (side, at, force): Place, step: Option<Id>, change: impl FnOnce(&mut TaskForce)) {
    desk.change(step, |setup| {
        if let Some(held) = nation(setup, side, at).and_then(|nation| nation.forces.get_mut(force)) {
            change(held);
        }
    });
}

fn one(m: &mut Menu<'_>, desk: &mut Desk<'_>, place: Place, held: &TaskForce, width: f32) {
    let c = m.kit.c;
    let id = Id::new(("simulator force", place));
    let open_id = id.with("open");
    let ctx = m.ctx();
    let open = ctx.data(|data| data.get_temp::<bool>(open_id)).unwrap_or_default();
    parts::padded(m, |m| {
        m.row(c.button_gap, |m| {
            let name_id = id.with("name");
            let mut name = ctx.data(|data| data.get_temp::<String>(name_id)).unwrap_or_else(|| held.name.clone());
            let field = m.title_field(name_id.with("field"), &mut name, "Task Force Name", "Task Force Name");
            if field.has_focus() {
                ctx.data_mut(|data| data.insert_temp(name_id, name.clone()));
            } else {
                ctx.data_mut(|data| data.remove::<String>(name_id));
            }
            if field.lost_focus() && name != held.name && !name.trim().is_empty() {
                changed(desk, place, None, |force| force.name = name.trim().to_owned());
            }
            if m.disclosure_button(open_id.with("button"), "Condition", open).clicked() {
                ctx.data_mut(|data| data.insert_temp(open_id, !open));
            }
            if m.icon_button(id.with("remove"), Icon::Trash, &format!("Remove {}", held.name), true, Availability::Open).clicked() {
                desk.change(None, |setup| {
                    if let Some(nation) = nation(setup, place.0, place.1) {
                        nation.forces.remove(place.2);
                    }
                });
            }
        });
        orders(m, desk, place, held, id);
        if open {
            state(m, desk, place, held, id);
        }
        for (group, ships) in held.ships.iter().enumerate() {
            ship(m, desk, place, (group, ships), width);
        }
        add(m, desk, place, id);
    });
}

fn orders(m: &mut Menu<'_>, desk: &mut Desk<'_>, place: Place, held: &TaskForce, id: Id) {
    let c = m.kit.c;
    let wrap = Style { flex_wrap: FlexWrap::Wrap, gap: taffy::Size { width: length(c.simulator_gap), height: length(m.kit.space(SpaceRole::Sm)) }, ..build::row(c.simulator_gap) };
    m.boxed(wrap, |m| {
        parts::field(m, "Mission", |m| {
            let missions = Mission::ALL.map(|mission| (mission, mission.name().to_owned()));
            if let Some(to) = parts::select(m, id.with("mission"), "Mission", &held.mission, &missions) {
                changed(desk, place, None, |force| force.mission = to);
            }
        });
        parts::field(m, "Engagement Risk", |m| {
            let risks = Boldness::ALL.map(|risk| (risk, risk.name().to_owned()));
            if let Some(to) = parts::select(m, id.with("risk"), "Engagement Risk", &held.risk, &risks) {
                changed(desk, place, None, |force| force.risk = to);
            }
        });
        parts::field(m, "Carrier Planes", |m| {
            let stances: Vec<(u8, String)> = wording::STANCES.iter().zip(0_u8..).map(|(name, at)| (at, (*name).to_owned())).collect();
            if let Some(to) = parts::select(m, id.with("stance"), "Carrier Planes", &held.stance, &stances) {
                changed(desk, place, None, |force| force.stance = to);
            }
        });
    });
}

fn admiral(m: &mut Menu<'_>, desk: &mut Desk<'_>, place: Place, held: &TaskForce, id: Id) {
    let admirals = &desk.setup.sides[place.0].admirals;
    let mut options: Vec<(Option<Commander>, String)> = vec![(None, wording::SIDE_ADMIRAL.to_owned()), (Some(Commander::default()), NO_ADMIRAL.to_owned())];
    options.extend(admirals.iter().map(|admiral| (Some(admiral.clone()), format!("{} · {}", admiral.name, admiral.level))));
    if let Some(admiral) = held.admiral.as_ref().filter(|_| options.iter().all(|(known, _)| *known != held.admiral)) {
        options.push((held.admiral.clone(), format!("{} · {}", admiral.title().unwrap_or(NO_ADMIRAL), admiral.level)));
    }
    m.labelled_noted("Admiral", "The highest-level admiral here commands the battle.", |m| {
        if let Some(to) = parts::select(m, id.with("admiral"), "Task Force Admiral", &held.admiral, &options) {
            changed(desk, place, None, |force| force.admiral = to);
        }
    });
}

fn state(m: &mut Menu<'_>, desk: &mut Desk<'_>, place: Place, held: &TaskForce, id: Id) {
    admiral(m, desk, place, held, id);
    let mut share = |m: &mut Menu<'_>, name: &str, value: i64, set: fn(&mut TaskForce, i64)| {
        m.labelled(name, |m| {
            if let Some(to) = parts::percent(m, id.with(name), name, value) {
                changed(desk, place, Some(id.with(name)), |force| set(force, to));
            }
        });
    };
    share(m, "Fuel", held.fuel, |force, to| force.fuel = to);
    share(m, "Supply", held.supply, |force, to| force.supply = to);
    share(m, "Mission Efficiency", held.efficiency, |force, to| force.efficiency = to);
    m.labelled_noted("Hours Away", "How long this force takes to reach the battle.", |m| {
        if let Some(to) = parts::slider(m, id.with("away"), "Hours Away", f64::from(held.arrives), wording::HOURS_AWAY, "h") {
            changed(desk, place, Some(id.with("away")), |force| force.arrives = to as i32);
        }
    });
    if held.lines_up.is_some() {
        let options = [(true, wording::RECORDED.to_owned()), (false, wording::GAME_RULES.to_owned())];
        m.labelled_noted("Lines Up", "How long its ships take to form up once they have arrived.", |m| {
            if let Some(false) = parts::select(m, id.with("lines up"), "Lines Up", &true, &options) {
                changed(desk, place, None, |force| force.lines_up = None);
            }
        });
    }
    let mut order = |m: &mut Menu<'_>, name: &str, note: &str, on: bool, set: fn(&mut TaskForce, bool)| {
        m.labelled_noted(name, note, |m| {
            if let Some(to) = m.switch(id.with(name), on, name, Availability::Open).to {
                changed(desk, place, None, |force| set(force, to));
            }
        });
    };
    order(m, "Leaving The Region", "Sailing for another region, which costs organisation every hour.", held.leaving, |force, to| force.leaving = to);
    order(m, "Ordered Out", "Its ships turn to flee at an hour you choose, not when the game’s rules say so.", held.ordered_out.is_some(), |force, to| force.ordered_out = to.then_some(0));
    if let Some(hours) = held.ordered_out {
        m.labelled("Ordered Out After", |m| {
            if let Some(to) = parts::slider(m, id.with("ordered out after"), "Ordered Out After", f64::from(hours), wording::HOURS_AWAY, "h") {
                changed(desk, place, Some(id.with("ordered out after")), |force| force.ordered_out = Some(to as u32));
            }
        });
    }
    m.labelled("Repair Priority", |m| {
        let levels = RepairPriority::ALL.map(|level| (level, format!("{level:?}")));
        if let Some(to) = parts::select(m, id.with("repair"), "Repair Priority", &held.repair, &levels) {
            changed(desk, place, None, |force| force.repair = to);
        }
    });
}

fn ship(m: &mut Menu<'_>, desk: &mut Desk<'_>, place: Place, (at, held): (usize, &Group), width: f32) {
    let c = m.kit.c;
    let id = Id::new(("simulator ships", place, at));
    let design = desk.setup.sides[place.0].nations[place.1].designs.get(held.design);
    let hull = design.and_then(|design| desk.catalogue.hull(&design.hull));
    let open_id = id.with("open");
    let ctx = m.ctx();
    let open = ctx.data(|data| data.get_temp::<bool>(open_id)).unwrap_or_default();
    let group = |desk: &mut Desk<'_>, step: Option<Id>, change: &dyn Fn(&mut Group)| {
        changed(desk, place, step, |force| {
            if let Some(group) = force.ships.get_mut(at) {
                change(group);
            }
        });
    };
    crate::settings_page::hairline(m, true);
    m.boxed(Style { min_size: taffy::Size { width: auto(), height: length(c.simulator_editor_row_height) }, ..build::row(c.simulator_scrub_pad) }, |m| {
        if width >= c.simulator_pair_below - c.simulator_side_width {
            parts::picture(m, hull.and_then(|hull| hull.item.icon.as_deref()), "ship", c.simulator_ship_width, c.simulator_ship_height);
        }
        let name = design.map_or("No Design", |design| design.name.as_str());
        m.boxed(build::grow(build::column(0.0)), |m| {
            m.label(name, TypeRole::Body, c.overlay_ink, false);
            parts::quiet_label(m, hull.map_or("", |hull| hull.item.name.as_str()));
        });
        if let Some(to) = parts::stepper(m, id.with("count"), &format!("{name} Count"), f64::from(held.count), wording::SHIPS, "") {
            group(desk, Some(id.with("count")), &|group| group.count = to as u32);
        }
        if m.icon_toggle(open_id.with("button"), Icon::Sliders, &format!("Condition Of {name}"), open, Availability::Open).clicked() {
            ctx.data_mut(|data| data.insert_temp(open_id, !open));
        }
        if m.icon_button(id.with("remove"), Icon::Trash, &format!("Remove {name}"), true, Availability::Open).clicked() {
            changed(desk, place, None, |force| {
                force.ships.remove(at);
            });
        }
    });
    if !open {
        return;
    }
    let mut share = |m: &mut Menu<'_>, name: &str, value: i64, set: fn(&mut Group, i64)| {
        m.labelled_part(name, |m| {
            if let Some(to) = parts::percent(m, id.with(name), name, value) {
                group(desk, Some(id.with(name)), &|group| set(group, to));
            }
        });
    };
    share(m, "Strength", held.strength, |group, to| group.strength = to);
    share(m, "Organisation", held.organisation, |group, to| group.organisation = to);
    share(m, "Crew", held.crew, |group, to| group.crew = to);
    share(m, "Crew Experience", held.experience, |group, to| group.experience = to);
    m.labelled_part("Pride Of The Fleet", |m| {
        if let Some(to) = m.switch(id.with("pride"), held.pride, "Pride Of The Fleet", Availability::Open).to {
            group(desk, None, &|group| group.pride = to);
        }
    });
    for medal in &held.medals {
        let name = desk.catalogue.named(medal).to_owned();
        m.labelled_part(&name, |m| {
            if m.icon_button(id.with(("medal", medal.as_str())), Icon::Close, &format!("Remove {name}"), false, Availability::Open).clicked() {
                group(desk, None, &|group| {
                    group.medals.remove(medal);
                });
            }
        });
    }
    for (name, value) in &held.medal_bonuses {
        let label = format!("Medals: {}", desk.catalogue.label(name));
        m.labelled_part(&label, |m| {
            let id = id.with(("medal bonus", name.as_str()));
            if let Some(to) = super::advanced::typed(m, id, &label, *value) {
                group(desk, None, &|group| {
                    group.medal_bonuses.insert(name.clone(), to);
                });
            }
            if m.icon_button(id.with("remove"), Icon::Close, &format!("Remove {label}"), false, Availability::Open).clicked() {
                group(desk, None, &|group| {
                    group.medal_bonuses.remove(name);
                });
            }
        });
    }
    let medals: Vec<(Option<String>, String)> =
        desk.catalogue.medals.iter().filter(|medal| !held.medals.contains(&medal.key)).map(|medal| (Some(medal.key.clone()), medal.name.clone())).collect();
    if !medals.is_empty() {
        let marks = build::Marks { shown: Some(ADD_MEDAL), find: Some("Search Medals"), ..Default::default() };
        m.labelled_part("Medals", |m| {
            if let Some(Some(medal)) = m.select_marked(id.with("medals"), ADD_MEDAL, &None, &medals, c.simulator_select_width, &marks) {
                group(desk, None, &|group| {
                    group.medals.insert(medal.clone());
                });
            }
        });
    }
    for part in design.map(|design| damageable(desk, design)).unwrap_or_default() {
        let hits = held.damage.get(&part.key).copied().unwrap_or(0);
        m.labelled_part(&part.name, |m| {
            if let Some(to) = parts::stepper(m, id.with(("part", part.key.as_str())), &part.name, f64::from(hits), wording::DAMAGE, "") {
                group(desk, None, &|group| {
                    if to as u32 == 0 {
                        group.damage.remove(&part.key);
                    } else {
                        group.damage.insert(part.key.clone(), to as u32);
                    }
                });
            }
        });
    }
}

fn damageable(desk: &Desk<'_>, design: &naval_setup::setup::Design) -> Vec<naval_setup::catalogue::Named> {
    let hull = desk.catalogue.hull(&design.hull).into_iter().flat_map(|hull| &hull.parts);
    let modules = design.modules.values().filter_map(|module| desk.catalogue.modules.get(module)).flat_map(|module| &module.parts);
    let mut out: Vec<naval_setup::catalogue::Named> = Vec::new();
    for key in hull.chain(modules) {
        if let Some(part) = desk.catalogue.parts.iter().find(|part| part.key == *key).filter(|part| !out.iter().any(|held| held.key == part.key)) {
            out.push(part.clone());
        }
    }
    out
}

fn add(m: &mut Menu<'_>, desk: &mut Desk<'_>, place: Place, id: Id) {
    let designs = &desk.setup.sides[place.0].nations[place.1].designs;
    if designs.is_empty() {
        m.note(NO_DESIGNS);
        return;
    }
    let options: Vec<(Option<usize>, String)> = designs.iter().enumerate().map(|(at, design)| (Some(at), design.name.clone())).collect();
    let marks = build::Marks { shown: Some(ADD_SHIPS), find: (options.len() > wording::EASILY_READ).then_some("Search Designs"), ..Default::default() };
    let width = m.kit.c.simulator_select_width;
    m.row(m.kit.c.button_gap, |m| {
        if let Some(Some(design)) = m.select_marked(id.with("add"), ADD_SHIPS, &None, &options, width, &marks) {
            changed(desk, place, None, |force| match force.ships.iter_mut().find(|group| group.design == design) {
                Some(group) => group.count += 1,
                None => {
                    let experience = force.ships.first().map_or(naval_setup::setup::TRAINED, |group| group.experience);
                    force.ships.push(Group::fresh(design, 1, experience));
                }
            });
        }
    });
}
