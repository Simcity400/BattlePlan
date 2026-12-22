use egui::Id;
use naval_setup::setup::Commander;
use naval_setup::wording;
use scene_style::SpaceRole;

use super::{Desk, parts};
use crate::icons::Icon;
use crate::menu::{Kind as Mark, Menu, build};

pub const NO_ADMIRAL: &str = "No Admiral";
pub const NONE_LISTED: &str = "Choose a fleet with its own admirals, or set the skills below.";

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
                parts::field(m, name, |m| {
                    m.row(m.kit.menu.gap, |m| {
                        if let Some(to) = parts::stepper(m, id.with(name), name, f64::from(value), span, "") {
                            desk.change(Some(id.with(name)), |setup| set(&mut setup.sides[side].commander, to as i32));
                        }
                    });
                });
            };
            skill(m, "Level", held.level, wording::LEVEL, |admiral, to| admiral.level = to);
            skill(m, "Attack", held.attack, wording::SKILL, |admiral, to| admiral.attack = to);
            skill(m, "Defence", held.defence, wording::SKILL, |admiral, to| admiral.defence = to);
            skill(m, "Maneuvering", held.maneuvering, wording::SKILL, |admiral, to| admiral.maneuvering = to);
            skill(m, "Coordination", held.coordination, wording::SKILL, |admiral, to| admiral.coordination = to);
        });
    });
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
                    traits.insert(key);
                } else {
                    traits.remove(&key);
                }
            });
        }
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
            let current = admirals.iter().position(|admiral| admiral.name == held.name);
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
