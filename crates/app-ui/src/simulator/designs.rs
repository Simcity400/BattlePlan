use app_state::simulator::SimulatorEvent;
use egui::Id;
use naval_setup::catalogue::{Hull, Slot};
use naval_setup::setup::{Design, Edit, Maker, Reach};
use naval_setup::wording;
use scene_style::{SpaceRole, TypeRole};
use taffy::prelude::*;

use super::{Desk, forces, parts};
use crate::components::Availability;
use crate::icons::Icon;
use crate::menu::{Kind as Mark, Menu, build};

pub(crate) const NEW_DESIGN: &str = "New Design";
pub const DUPLICATE: &str = "Duplicate";
pub(crate) const NOT_FITTED: &str = "Empty";
pub(crate) const NO_DESIGNER: &str = "No Designer";

type Place = (usize, usize, usize);

fn changed(desk: &mut Desk<'_>, (side, at, design): Place, step: Option<Id>, change: impl FnOnce(&mut Design)) {
    desk.change(step, |setup| {
        if let Some(held) = forces::nation(setup, side, at).and_then(|nation| nation.designs.get_mut(design)) {
            change(held);
        }
    });
}

pub fn edit(m: &mut Menu<'_>, desk: &mut Desk<'_>, side: usize, width: f32) {
    let Some(at) = forces::nations(m, desk, side) else { return };
    let c = m.kit.c;
    let designs = &desk.setup.sides[side].nations[at].designs;
    let shown = desk.sim.view().design[side];
    let wide = width - c.simulator_list_width > c.simulator_list_width + c.simulator_list_width;
    let list = |m: &mut Menu<'_>, desk: &mut Desk<'_>| {
        let number = u8::from(side == 1);
        for (design, held) in designs.iter().enumerate() {
            let hull = desk.catalogue.hull(&held.hull);
            let current = design == shown;
            let style = Style { min_size: taffy::Size { width: auto(), height: length(c.simulator_row_height) }, padding: build::pad(c.settings_row_pad_x, 0.0), ..build::row(m.kit.menu.gap) };
            let response = m.nav_row(Id::new(("simulator design", side, at, design)), current, Availability::Open, style, |m| {
                parts::picture(m, hull.and_then(|hull| hull.item.icon.as_deref()), &held.name, c.simulator_small_ship_width, c.simulator_small_ship_height);
                m.boxed(build::grow(build::column(0.0)), |m| {
                    m.label(&held.name, if current { TypeRole::BodyStrong } else { TypeRole::Body }, c.overlay_ink, false);
                    parts::quiet_label(m, hull.map_or("", |hull| hull.item.name.as_str()));
                });
            });
            chrome_controls::access::choice(&response, &held.name, current, Availability::Open);
            if response.clicked() {
                desk.send(SimulatorEvent::Design { side: number, at: design });
            }
        }
        new(m, desk, side, at);
    };
    if !wide {
        list(m, desk);
        crate::settings_page::hairline(m, true);
        if let Some(design) = designs.get(shown) {
            one(m, desk, (side, at, shown), design, width);
        }
        return;
    }
    m.boxed(Style { align_items: AlignItems::STRETCH, ..build::row(0.0) }, |m| {
        m.boxed(Style { size: taffy::Size { width: length(c.simulator_list_width), height: auto() }, flex_shrink: 0.0, ..build::column(0.0) }, |m| list(m, desk));
        crate::settings_page::hairline(m, false);
        m.boxed(build::grow(build::column(0.0)), |m| {
            if let Some(design) = designs.get(shown) {
                one(m, desk, (side, at, shown), design, width - c.simulator_list_width);
            }
        });
    });
}

fn new(m: &mut Menu<'_>, desk: &mut Desk<'_>, side: usize, at: usize) {
    let nation = &desk.setup.sides[side].nations[at];
    let hulls: Vec<(Option<String>, String)> = desk
        .catalogue
        .hulls
        .iter()
        .filter(|hull| hull.technology.as_ref().is_none_or(|key| nation.technologies.contains(key)))
        .map(|hull| (Some(hull.item.key.clone()), hull.item.name.clone()))
        .collect();
    let width = m.kit.c.simulator_select_width;
    let marks = build::Marks { shown: Some(NEW_DESIGN), find: Some("Search Hulls"), ..Default::default() };
    parts::padded(m, |m| {
        m.row(0.0, |m| {
            if let Some(Some(key)) = m.select_marked(Id::new(("simulator new design", side, at)), NEW_DESIGN, &None, &hulls, width, &marks)
                && let Some(hull) = desk.catalogue.hull(&key)
            {
                let design = Design { name: nation.unused_name(&hull.item.name), ..hull.default.clone() };
                let next = nation.designs.len();
                desk.change(None, |setup| {
                    if let Some(nation) = forces::nation(setup, side, at) {
                        nation.designs.push(design);
                    }
                });
                desk.send(SimulatorEvent::Design { side: u8::from(side == 1), at: next });
            }
        });
    });
}

fn one(m: &mut Menu<'_>, desk: &mut Desk<'_>, place: Place, held: &Design, width: f32) {
    let c = m.kit.c;
    let id = Id::new(("simulator design editor", place));
    let hull = desk.catalogue.hull(&held.hull);
    parts::padded(m, |m| {
        title(m, desk, place, held, id);
        if let Some(hull) = hull {
            m.row(m.kit.space(SpaceRole::Xl), |m| {
                parts::picture(m, hull.item.icon.as_deref(), &hull.item.name, c.simulator_big_ship_width, c.simulator_big_ship_height);
                parts::field(m, "Hull", |m| hulls(m, desk, place, held, id));
                if hull.classes.len() > 1 {
                    parts::field(m, "Built As", |m| class(m, desk, place, (held, hull), id));
                }
                m.filler();
            });
        }
    });
    let Some(hull) = hull else {
        parts::empty(m, "This hull is not in your game or mods.");
        return;
    };
    crate::settings_page::hairline(m, true);
    parts::section(m, "Modules", "");
    parts::grid(m, width, c.simulator_slot_min_width, &hull.slots, |m, slot| module(m, desk, place, (held, hull, slot), id));
    for key in &hull.upgrades {
        let Some(upgrade) = desk.catalogue.upgrades.get(key) else { continue };
        let level = held.upgrades.get(key).copied().unwrap_or(0);
        parts::line(m, false, &upgrade.item.name, |m| {
            let span = wording::Span { low: 0.0, high: f64::from(upgrade.most), step: 1.0 };
            if let Some(to) = parts::stepper(m, id.with(("upgrade", key.as_str())), &upgrade.item.name, f64::from(level), span, "") {
                changed(desk, place, None, |design| {
                    design.upgrades.insert(key.clone(), to as u8);
                });
            }
        });
    }
    for (stat, value) in &held.apart {
        let label = format!("{} Bonus", desk.catalogue.label(stat));
        parts::noted_line(m, false, &label, "This design was drawn up with it.", |m| {
            if let Some(to) = super::advanced::typed(m, id.with(("apart", stat.as_str())), &label, *value) {
                changed(desk, place, None, |design| {
                    design.apart.insert(stat.clone(), to);
                });
            }
            if m.icon_button(id.with(("apart", stat.as_str(), "remove")), Icon::Close, &format!("Remove {label}"), false, Availability::Open).clicked() {
                changed(desk, place, None, |design| {
                    design.apart.remove(stat);
                });
            }
        });
    }
    designer(m, desk, place, (held, hull), id, width);
    stats(m, desk, place, held, width);
}

fn title(m: &mut Menu<'_>, desk: &mut Desk<'_>, place: Place, held: &Design, id: Id) {
    let ctx = m.ctx();
    m.row(m.kit.c.button_gap, |m| {
        let name_id = id.with("name");
        let mut name = ctx.data(|data| data.get_temp::<String>(name_id)).unwrap_or_else(|| held.name.clone());
        let field = m.title_field(name_id.with("field"), &mut name, "Design Name", "Design Name");
        if field.has_focus() {
            ctx.data_mut(|data| data.insert_temp(name_id, name.clone()));
        } else {
            ctx.data_mut(|data| data.remove::<String>(name_id));
        }
        if field.lost_focus() && name != held.name && !name.trim().is_empty() {
            let nation = &desk.setup.sides[place.0].nations[place.1];
            let new = nation.unused_name(name.trim());
            let reach = |name: &str| Reach::Design(u8::from(place.0 == 1), nation.tag.clone(), name.to_owned());
            let (old, renamed) = (reach(&held.name), reach(&new));
            desk.change(None, |setup| {
                for held in setup.edits.iter_mut().filter_map(Edit::reach_mut).filter(|held| **held == old) {
                    held.clone_from(&renamed);
                }
                if let Some(design) = forces::nation(setup, place.0, place.1).and_then(|nation| nation.designs.get_mut(place.2)) {
                    design.name = new;
                }
            });
        }
        let side = u8::from(place.0 == 1);
        if m.icon_button(id.with("share"), Icon::Upload, "Copy Design Code", false, Availability::Open).clicked() {
            desk.send(SimulatorEvent::ShareDesign { side, at: place.2 });
        }
        if m.icon_button(id.with("copy"), Icon::Copy, DUPLICATE, false, Availability::Open).clicked() {
            let nation = &desk.setup.sides[place.0].nations[place.1];
            let next = nation.designs.len();
            let copy = Design { name: nation.unused_name(&held.name), ..held.clone() };
            desk.change(None, |setup| {
                if let Some(nation) = forces::nation(setup, place.0, place.1) {
                    nation.designs.push(copy);
                }
            });
            desk.send(SimulatorEvent::Design { side, at: next });
        }
        if m.icon_button(id.with("delete"), Icon::Trash, &format!("Delete {}", held.name), true, Availability::Open).clicked() {
            desk.change(None, |setup| setup.remove_design(place.0, place.1, place.2));
        }
    });
}

fn hulls(m: &mut Menu<'_>, desk: &mut Desk<'_>, place: Place, held: &Design, id: Id) {
    let researched = &desk.setup.sides[place.0].nations[place.1].technologies;
    let options: Vec<(String, String)> = desk
        .catalogue
        .hulls
        .iter()
        .filter(|hull| hull.item.key == held.hull || hull.technology.as_ref().is_none_or(|key| researched.contains(key)))
        .map(|hull| (hull.item.key.clone(), hull.item.name.clone()))
        .collect();
    if let Some(key) = parts::select(m, id.with("hull"), "Hull", &held.hull, &options)
        && let Some(hull) = desk.catalogue.hull(&key)
    {
        let next = refitted(held, hull);
        changed(desk, place, None, |design| *design = next);
    }
}

fn class(m: &mut Menu<'_>, desk: &mut Desk<'_>, place: Place, (held, hull): (&Design, &Hull), id: Id) {
    let mut options = vec![(None, "What Its Modules Make It".to_owned())];
    options.extend(hull.classes.iter().map(|class| (Some(class.key.clone()), class.name.clone())));
    if let Some(to) = parts::select(m, id.with("built as"), "Built As", &held.built_as, &options) {
        changed(desk, place, None, |design| design.built_as = to);
    }
}

fn refitted(held: &Design, hull: &Hull) -> Design {
    let mut next = Design { name: held.name.clone(), ..hull.default.clone() };
    for (slot, module) in &held.modules {
        if hull.slots.iter().any(|open| open.key == *slot && open.modules.contains(module)) {
            next.modules.insert(slot.clone(), module.clone());
        }
    }
    next.maker.clone_from(&held.maker);
    next
}

fn module(m: &mut Menu<'_>, desk: &mut Desk<'_>, place: Place, (held, _, slot): (&Design, &Hull, &Slot), id: Id) {
    let c = m.kit.c;
    let researched = &desk.setup.sides[place.0].nations[place.1].technologies;
    let fitted = held.modules.get(&slot.key);
    let mut options: Vec<(Option<String>, String)> = Vec::new();
    if !slot.required {
        options.push((None, NOT_FITTED.to_owned()));
    }
    for key in &slot.modules {
        let Some(module) = desk.catalogue.modules.get(key) else { continue };
        if fitted == Some(key) || module.technology.as_ref().is_none_or(|key| researched.contains(key)) {
            options.push((Some(key.clone()), module.item.name.clone()));
        }
    }
    let shown = fitted.and_then(|key| desk.catalogue.modules.get(key));
    let told = shown.map(|module| parts::told(&module.item).replace('\n', " · ")).unwrap_or_default();
    let radius = m.kit.tokens.radius.get(c.chip_radius);
    let at = m.add(Style { padding: build::pad(c.simulator_scrub_pad, c.simulator_scrub_pad), align_items: AlignItems::CENTER, ..build::grow(build::row(c.simulator_scrub_pad)) }, Mark::Plate { fill: None, line: Some((c.control_line, 1.0)), width: c.control_stroke, radius });
    m.inside(at, |m| {
        parts::tile(m, shown.and_then(|module| parts::art(module.item.icon.as_deref(), &module.item.name)), Icon::Plus);
        m.boxed(build::grow(build::column(m.kit.space(SpaceRole::Xs))), |m| {
            m.label(&slot.name, TypeRole::BodyStrong, c.overlay_ink, false);
            parts::quiet_label(m, if told.is_empty() { NOT_FITTED } else { &told });
        });
        if let Some(to) = parts::select(m, id.with(("slot", slot.key.as_str())), &slot.name, &fitted.cloned(), &options) {
            changed(desk, place, None, |design| {
                match to {
                    Some(module) => design.modules.insert(slot.key.clone(), module),
                    None => design.modules.remove(&slot.key),
                };
            });
        }
    });
}

fn designer(m: &mut Menu<'_>, desk: &mut Desk<'_>, place: Place, (held, hull): (&Design, &Hull), id: Id, width: f32) {
    let tag = &desk.setup.sides[place.0].nations[place.1].tag;
    let open: Vec<_> = desk
        .catalogue
        .designers
        .iter()
        .filter(|designer| designer.countries.is_empty() || designer.countries.contains(tag))
        .filter(|designer| designer.hulls.is_empty() || designer.hulls.iter().any(|key| *key == hull.item.key || Some(key) == hull.archetype.as_ref()))
        .collect();
    if open.is_empty() {
        return;
    }
    let mut options = vec![(None, NO_DESIGNER.to_owned())];
    options.extend(open.iter().map(|designer| (Some(designer.item.key.clone()), designer.item.name.clone())));
    let current = held.maker.as_ref().map(|maker| maker.organisation.clone());
    parts::line(m, false, "Designer", |m| {
        if let Some(to) = parts::select(m, id.with("designer"), "Designer", &current, &options) {
            changed(desk, place, None, |design| design.maker = to.map(|organisation| Maker { organisation, traits: Default::default() }));
        }
    });
    let Some(maker) = &held.maker else { return };
    let Some(designer) = open.iter().find(|designer| designer.item.key == maker.organisation) else { return };
    parts::grid(m, width, m.kit.c.simulator_choice_min_width, &designer.traits, |m, held| {
        let on = maker.traits.contains(&held.key);
        if let Some(to) = parts::choice(m, id.with(("trait", held.key.as_str())), held, Icon::Star, on) {
            changed(desk, place, None, |design| {
                if let Some(maker) = &mut design.maker {
                    if to {
                        maker.traits.insert(held.key.clone());
                    } else {
                        maker.traits.remove(&held.key);
                    }
                }
            });
        }
    });
}

fn stats(m: &mut Menu<'_>, desk: &Desk<'_>, place: Place, held: &Design, width: f32) {
    let c = m.kit.c;
    let Some(class) = desk.report().and_then(|report| report.sides[place.0].classes.iter().find(|class| class.nation == place.1 && class.design == place.2 && class.name == held.name)) else {
        return;
    };
    crate::settings_page::hairline(m, true);
    parts::section(m, "In Battle", "With research, doctrine and designer");
    parts::grid(m, width, c.simulator_stat_min_width, class.stats.iter().filter(|line| line.value != 0), |m, line| {
        m.row(m.kit.menu.gap, |m| {
            parts::quiet_label(m, desk.catalogue.label(&line.key));
            m.text(&wording::fixed(line.value), TypeRole::DataStrong, c.overlay_ink);
        });
    });
}
