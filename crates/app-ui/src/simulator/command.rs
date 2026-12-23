use egui::Id;
use naval_setup::setup::{Commander, Headquarters};
use naval_setup::wording;
use scene_style::SpaceRole;

use super::{Desk, forces, parts};
use crate::components::{Availability, Kind, Size};
use crate::icons::Icon;
use crate::menu::{Kind as Mark, Menu, build};

pub(crate) const NO_ADMIRAL: &str = "No Admiral";
const UNNAMED_ADMIRAL: &str = "Unnamed Admiral";
pub(crate) const ADD_HEADQUARTERS: &str = "Add Headquarters";
pub(crate) const NO_HEADQUARTERS: &str = "An admiral at a headquarters helps every ship of this country in range.";
pub(crate) const NONE_LISTED: &str = "Choose a fleet with its own admirals, or set the skills below.";

pub fn edit(m: &mut Menu<'_>, desk: &mut Desk<'_>, side: usize, width: f32) {
    let c = m.kit.c;
    let id = Id::new(("simulator admiral", side));
    let held = desk.setup.sides[side].commander.clone();
    parts::padded(m, |m| roster(m, desk, side, &held, id));
    crate::settings_page::hairline(m, true);
    parts::section(m, "Skills", "");
    parts::padded(m, |m| {
        parts::wrapped(m, m.kit.space(SpaceRole::Xl), |m| {
            let mut skill = |m: &mut Menu<'_>, name: &str, value: i32, span: wording::Span, set: fn(&mut Commander, i32)| {
                if let Some(to) = parts::stepped(m, id.with(name), name, name, f64::from(value), span) {
                    desk.change(Some(id.with(name)), |setup| {
                        let admiral = &mut setup.sides[side].commander;
                        set(admiral, to as i32);
                        if admiral.name.is_empty() {
                            UNNAMED_ADMIRAL.clone_into(&mut admiral.name);
                        }
                    });
                }
            };
            skill(m, "Level", held.level, wording::LEVEL, |admiral, to| admiral.level = to);
            skill(m, "Attack", held.attack, wording::SKILL, |admiral, to| admiral.attack = to);
            skill(m, "Defence", held.defence, wording::SKILL, |admiral, to| admiral.defence = to);
            skill(m, "Maneuvering", held.maneuvering, wording::SKILL, |admiral, to| admiral.maneuvering = to);
            skill(m, "Coordination", held.coordination, wording::SKILL, |admiral, to| admiral.coordination = to);
            skill(m, "Experience", wording::whole(held.experience) as i32, wording::ADMIRAL_EXPERIENCE, |admiral, to| admiral.experience = wording::of_whole(f64::from(to)));
        });
    });
    crate::settings_page::hairline(m, true);
    headquarters(m, desk, side, id.with("headquarters"));
    crate::settings_page::hairline(m, true);
    parts::section(m, "Traits", &wording::count(held.traits.len() as u32));
    let mut wanted = String::new();
    parts::padded(m, |m| wanted = parts::searched(m, id.with("find"), "Search Traits"));
    let mut traits: Vec<_> = desk
        .catalogue
        .traits
        .iter()
        .map(|known| (held.traits.contains(&known.key), known))
        .filter(|(_, known)| wanted.is_empty() || known.name.to_lowercase().contains(&wanted))
        .collect();
    traits.sort_by_key(|(on, _)| !on);
    parts::grid(m, width, c.simulator_choice_min_width, traits, |m, (on, known)| {
        if let Some(to) = parts::choice(m, id.with(("trait", known.key.as_str())), known, Icon::Star, on) {
            let key = known.key.clone();
            desk.change(None, |setup| {
                let traits = &mut setup.sides[side].commander.traits;
                if to {
                    traits.push(key);
                } else {
                    traits.retain(|held| *held != key);
                }
            });
        }
    });
}

fn headquarters(m: &mut Menu<'_>, desk: &mut Desk<'_>, side: usize, id: Id) {
    let at = desk.sim.view().nation[side];
    let Some(nation) = desk.setup.sides[side].nations.get(at) else { return };
    let held = nation.headquarters.clone();
    parts::section(m, "Naval Headquarters", desk.country(&nation.tag));
    parts::padded(m, |m| {
        if held.is_empty() {
            m.note(NO_HEADQUARTERS);
        }
        for (row, post) in held.iter().enumerate() {
            let id = id.with(row);
            parts::wrapped(m, m.kit.space(SpaceRole::Xl), |m| {
                let mut skill = |m: &mut Menu<'_>, name: &str, value: i32, set: fn(&mut Headquarters, i32)| {
                    if let Some(to) = parts::stepped(m, id.with(name), name, &format!("Headquarters {} {name}", row + 1), f64::from(value), wording::SKILL) {
                        desk.change(Some(id.with(name)), |setup| {
                            if let Some(post) = forces::nation(setup, side, at).and_then(|nation| nation.headquarters.get_mut(row)) {
                                set(post, to as i32);
                            }
                        });
                    }
                };
                skill(m, "Attack", post.attack, |post, to| post.attack = to);
                skill(m, "Defence", post.defence, |post, to| post.defence = to);
                skill(m, "Maneuvering", post.maneuvering, |post, to| post.maneuvering = to);
                skill(m, "Coordination", post.coordination, |post, to| post.coordination = to);
                if m.icon_button(id.with("remove"), Icon::Trash, &format!("Remove Headquarters {}", row + 1), true, Availability::Open).clicked() {
                    desk.change(None, |setup| {
                        if let Some(nation) = forces::nation(setup, side, at) {
                            nation.headquarters.remove(row);
                        }
                    });
                }
            });
        }
        m.row(m.kit.c.button_gap, |m| {
            if m.button_as(id.with("add"), Kind::Secondary, Size::Small, Some(Icon::Plus), ADD_HEADQUARTERS, true).clicked() {
                desk.change(None, |setup| {
                    if let Some(nation) = forces::nation(setup, side, at) {
                        nation.headquarters.push(Headquarters { attack: 1, defence: 1, maneuvering: 1, coordination: 1 });
                    }
                });
            }
        });
    });
}

fn roster(m: &mut Menu<'_>, desk: &mut Desk<'_>, side: usize, held: &Commander, id: Id) {
    let c = m.kit.c;
    m.row(c.simulator_gap, |m| {
        match parts::art(held.portrait.as_deref(), &held.name) {
            Some(art) => m.art(art, c.simulator_portrait_width, c.simulator_portrait_height, m.kit.tokens.radius.get(c.chip_radius)),
            None => {
                m.add(build::fixed(c.simulator_portrait_width, c.simulator_portrait_height), Mark::Hatch { radius: m.kit.tokens.radius.get(c.chip_radius) });
            }
        }
        m.boxed(build::grow(build::column(m.kit.menu.gap)), |m| {
            let name = if held.name.is_empty() { NO_ADMIRAL } else { held.name.as_str() };
            m.label(name, c.heading_font, c.overlay_ink, false);
            if !held.name.is_empty() {
                parts::quiet(m, &format!("Level {}", held.level));
            }
            let admirals = &desk.setup.sides[side].admirals;
            if admirals.is_empty() {
                m.note(NONE_LISTED);
                return;
            }
            let mut options: Vec<(Option<usize>, String)> = vec![(None, NO_ADMIRAL.to_owned())];
            options.extend(admirals.iter().enumerate().map(|(at, admiral)| (Some(at), format!("{} · {}", admiral.name, admiral.level))));
            let mut current = admirals.iter().position(|admiral| admiral.name == held.name);
            if current.is_none() && !held.name.is_empty() {
                current = Some(admirals.len());
                options.push((current, held.name.clone()));
            }
            m.row(0.0, |m| {
                if let Some(to) = parts::select(m, id.with("choose"), "Admiral", &current, &options) {
                    desk.change(None, |setup| {
                        let side = &mut setup.sides[side];
                        side.commander = to.and_then(|at| side.admirals.get(at)).cloned().unwrap_or_default();
                    });
                }
            });
        });
    });
}
