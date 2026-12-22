use app_state::simulator::{Panel, SimulatorEvent};
use egui::Id;
use naval_setup::catalogue::Role;
use naval_setup::setup::Side;
use naval_setup::wording;
use scene_style::{SpaceRole, TypeRole};
use taffy::prelude::*;

use super::{Desk, parts};
use crate::components::{Availability, MenuItem};
use crate::icons::Icon;
use crate::menu::{Menu, build};

pub const CHANGE_FLEET: &str = "Choose A Fleet";
pub const ADD_ALLY: &str = "Add An Ally";
pub const TYPICAL: &str = "Typical Enemies";
pub const NO_FLEET: &str = "No Fleet";

const fn icon(panel: Panel) -> Icon {
    match panel {
        Panel::Forces => Icon::Ship,
        Panel::Designs => Icon::Edit,
        Panel::Research => Icon::Flask,
        Panel::Doctrine => Icon::Medal,
        Panel::Admiral => Icon::Person,
        Panel::Spirits => Icon::Flag,
        Panel::Planes => Icon::Plane,
        Panel::Situation => Icon::Eye,
    }
}

pub fn ships(side: &Side) -> u32 {
    side.nations.iter().flat_map(|nation| &nation.forces).flat_map(|force| &force.ships).map(|group| group.count).sum()
}

fn role_count(desk: &Desk<'_>, side: usize, role: Role) -> u32 {
    desk.setup.sides[side]
        .nations
        .iter()
        .flat_map(|nation| nation.forces.iter().flat_map(move |force| force.ships.iter().map(move |group| (nation, group))))
        .filter(|(nation, group)| {
            nation.designs.get(group.design).and_then(|design| desk.catalogue.hull(&design.hull)).is_some_and(|hull| hull.role == role)
        })
        .map(|(_, group)| group.count)
        .sum()
}

fn summary(desk: &Desk<'_>, side: usize, panel: Panel) -> String {
    let held = &desk.setup.sides[side];
    let nation = held.nations.get(desk.sim.view().nation[side]);
    match panel {
        Panel::Forces => format!("{} ships", wording::count(ships(held))),
        Panel::Designs => nation.map_or_else(String::new, |nation| nation.designs.len().to_string()),
        Panel::Research => nation.map_or_else(String::new, |nation| {
            let known = desk.catalogue.technologies.iter().filter(|held| nation.technologies.contains(&held.item.key)).count();
            format!("{known} of {}", desk.catalogue.technologies.len())
        }),
        Panel::Doctrine => nation
            .and_then(|nation| nation.doctrine.grand.as_ref())
            .and_then(|key| desk.catalogue.grand_doctrines.iter().find(|held| held.item.key == *key))
            .map_or_else(|| "None".to_owned(), |held| held.item.name.clone()),
        Panel::Admiral => if held.commander.name.is_empty() { "None".to_owned() } else { held.commander.name.clone() },
        Panel::Spirits => nation.map_or_else(String::new, |nation| (nation.bonuses.len() + desk.catalogue.spirits.iter().filter(|held| nation.ideas.contains(&held.item.key) && !nation.bonuses.contains_key(&held.item.key)).count()).to_string()),
        Panel::Planes => format!("{} planes", held.nations.iter().flat_map(|nation| &nation.planes).map(|group| group.planes).sum::<i32>()),
        Panel::Situation => if held.convoys > 0 { format!("{} convoys", wording::count(held.convoys)) } else { String::new() },
    }
}

pub fn panel(m: &mut Menu<'_>, desk: &mut Desk<'_>, side: usize) {
    let c = m.kit.c;
    let number = u8::from(side == 1);
    parts::card(m, |m| {
        fleet(m, desk, side);
        let shown = desk.sim.view().panel;
        for (panel, label) in Panel::ALL {
            crate::settings_page::hairline(m, true);
            let current = shown == Some((number, panel));
            let style = Style { min_size: taffy::Size { width: auto(), height: length(c.simulator_row_height) }, padding: build::pad(c.settings_row_pad_x, 0.0), ..build::row(m.kit.menu.gap) };
            let text = summary(desk, side, panel);
            let id = Id::new(("simulator panel", side, label));
            let response = m.nav_row(id, current, Availability::Open, style, |m| {
                m.icon(icon(panel), m.kit.menu.icon, if current { c.overlay_ink } else { c.quiet_ink }, false);
                m.text(label, if current { TypeRole::BodyStrong } else { TypeRole::Body }, c.overlay_ink);
                m.boxed(Style { justify_content: JustifyContent::FLEX_END, min_size: taffy::Size { width: length(0.0), height: auto() }, ..build::grow(build::row(0.0)) }, |m| parts::quiet(m, &text));
            });
            chrome_controls::access::choice(&response, &format!("{} {label}", desk.names[side]), current, Availability::Open);
            if response.clicked() {
                desk.send(SimulatorEvent::Panel(if current { None } else { Some((number, panel)) }));
            }
        }
    });
    roles(m, desk, side);
}

fn roles(m: &mut Menu<'_>, desk: &Desk<'_>, side: usize) {
    let c = m.kit.c;
    let text: Vec<String> = [Role::Carrier, Role::Capital, Role::Screen, Role::Submarine]
        .into_iter()
        .map(|role| (role, role_count(desk, side, role)))
        .filter(|(_, count)| *count > 0)
        .map(|(role, count)| format!("{} {}", wording::count(count), role.plural().to_lowercase()))
        .collect();
    m.boxed(Style { padding: build::pad(c.settings_row_pad_x, c.simulator_gap), ..build::column(m.kit.space(SpaceRole::Xs)) }, |m| {
        for line in &text {
            parts::quiet(m, line);
        }
    });
}

fn fleet(m: &mut Menu<'_>, desk: &mut Desk<'_>, side: usize) {
    let c = m.kit.c;
    let id = Id::new(("simulator fleet", side));
    let style = Style { size: taffy::Size { width: auto(), height: length(c.simulator_head_height) }, padding: build::pad(c.settings_row_pad_x, 0.0), ..build::row(c.button_gap) };
    m.boxed(style, |m| {
        let mark = parts::side_mark(m, side);
        m.add(build::fixed(c.simulator_dot_size, c.simulator_dot_size), crate::menu::Kind::Fill { role: mark, radius: c.simulator_dot_size, opacity: 1.0 });
        for nation in desk.setup.sides[side].nations.iter().take(desk.names.len()) {
            if let Some(flag) = desk.catalogue.countries.iter().find(|held| held.tag == nation.tag).and_then(|held| parts::art(held.flag.as_deref(), &held.tag)) {
                m.flag(flag, c.simulator_flag_width, c.simulator_flag_height);
            }
        }
        let name = if desk.setup.sides[side].nations.is_empty() { NO_FLEET } else { desk.names[side].as_str() }.to_owned();
        m.label(&name, c.heading_font, c.overlay_ink, false);
        let trigger = m.icon_button(id.with("trigger"), Icon::ChevronDown, &format!("{CHANGE_FLEET}: {name}"), false, Availability::Open);
        parts::dropped(m, id, &trigger, CHANGE_FLEET, |m| choose(m, desk, side, id));
    });
}

fn recorded_fleets(m: &mut Menu<'_>, desk: &mut Desk<'_>, side: usize, id: Id, ally: bool) {
    desk.list();
    let Some(recorded) = desk.sim.recorded() else {
        parts::spinner(m);
        return;
    };
    let ctx = m.ctx();
    let chosen_id = id.with("chosen");
    let mut chosen = ctx.data(|data| data.get_temp::<Vec<u64>>(chosen_id)).unwrap_or_default();
    let wanted = parts::searched(m, id.with("find fleets"), "Search Task Forces");
    let held: Vec<_> = recorded.fleets.iter().filter(|held| wanted.is_empty() || held.name.to_lowercase().contains(&wanted) || held.country.to_lowercase().contains(&wanted)).collect();
    if held.is_empty() {
        m.note("No task forces at this hour.");
    }
    let row_height = m.kit.c.simulator_row_height;
    let most = f32::midpoint(m.kit.c.picker_height, 0.0);
    m.list(id.with("fleets"), held.len(), row_height, most, |m, at| {
        let fleet = held[at];
        let on = chosen.contains(&fleet.id);
        let style = Style { size: taffy::Size { width: auto(), height: length(row_height) }, padding: build::pad(m.kit.menu.pad_x, 0.0), ..build::row(m.kit.menu.gap) };
        let (response, ()) = m.menu_row(id.with(("fleet", fleet.id)), &build::RowState::choice(on), style, |m, _| {
            m.boxed(build::grow(build::column(0.0)), |m| {
                m.label(&fleet.name, TypeRole::Body, m.kit.c.overlay_ink, false);
                let region = fleet.region.as_deref().unwrap_or("In Port");
                parts::quiet_label(m, &format!("{} · {} ships · {region}", fleet.country, wording::count(fleet.ships)));
            });
        });
        chrome_controls::access::option(&response, &fleet.name, on, Availability::Open);
        if response.clicked() {
            if on {
                chosen.retain(|held| *held != fleet.id);
            } else {
                chosen.push(fleet.id);
            }
        }
    });
    let label = format!("Use {} {}", chosen.len(), if chosen.len() == 1 { "Task Force" } else { "Task Forces" });
    if m.button_as(id.with("use fleets"), crate::components::Kind::Primary, crate::components::Size::Small, None, &label, !chosen.is_empty()).clicked() {
        let at = ally.then_some(desk.setup.sides[side].nations.len());
        desk.send(SimulatorEvent::TakeFleets { side: u8::from(side == 1), at, ids: std::mem::take(&mut chosen) });
        m.scope.close();
    }
    ctx.data_mut(|data| data.insert_temp(chosen_id, chosen));
}

fn choose(m: &mut Menu<'_>, desk: &mut Desk<'_>, side: usize, id: Id) {
    let ctx = m.ctx();
    let number = u8::from(side == 1);
    let year_id = id.with("year");
    let years = &desk.catalogue.years;
    let year = ctx.data(|data| data.get_temp::<i32>(year_id)).filter(|year| years.contains(year)).or_else(|| years.first().copied()).unwrap_or(desk.setup.conditions.year);
    if years.len() > 1 {
        let labels: Vec<String> = years.iter().map(i32::to_string).collect();
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        let selected = years.iter().position(|held| *held == year);
        if let Some(at) = m.segments(id.with("years"), &build::Segments::new("Start Year", &labels, selected).full()) {
            ctx.data_mut(|data| data.insert_temp(year_id, years[at]));
        }
    }
    let ally_id = id.with("ally");
    let mut ally = ctx.data(|data| data.get_temp::<bool>(ally_id)).unwrap_or_default();
    if !desk.setup.sides[side].nations.is_empty() {
        m.row(m.kit.c.button_gap, |m| {
            m.label(ADD_ALLY, TypeRole::Body, m.kit.c.overlay_ink, false);
            if let Some(to) = m.switch(ally_id.with("switch"), ally, ADD_ALLY, Availability::Open).to {
                ally = to;
                ctx.data_mut(|data| data.insert_temp(ally_id, to));
            }
        });
    }
    if desk.playhead.is_some() {
        let from_id = id.with("recorded");
        let recorded = ctx.data(|data| data.get_temp::<bool>(from_id)).unwrap_or(true);
        if let Some(at) = m.segments(from_id.with("kind"), &build::Segments::new("Fleets From", &["This Recording", "Starting Navies"], Some(usize::from(!recorded))).full()) {
            ctx.data_mut(|data| data.insert_temp(from_id, at == 0));
        }
        if recorded {
            recorded_fleets(m, desk, side, id, ally);
            return;
        }
    }
    let wanted = parts::searched(m, id.with("find"), "Search Countries");
    let navies: Vec<_> = desk.catalogue.countries.iter().filter(|held| wanted.is_empty() || held.name.to_lowercase().contains(&wanted)).collect();
    let most = m.kit.c.picker_height;
    m.scroll(id.with("list"), most, |m| {
        if side == 1 && wanted.is_empty() && !desk.catalogue.enemies.is_empty() {
            m.caption(TYPICAL);
            for (at, (name, _)) in desk.catalogue.enemies.iter().enumerate() {
                if m.item_as(id.with(("enemy", at)), &MenuItem::new(name)).clicked() {
                    desk.send(SimulatorEvent::Enemy(at));
                    m.scope.close();
                }
            }
            m.caption("Starting Navies");
        }
        for country in navies {
            let flag = parts::art(country.flag.as_deref(), &country.tag);
            let item = MenuItem { flag, ..MenuItem::new(&country.name) };
            if m.item_as(id.with(("country", country.tag.as_str())), &item).clicked() {
                let at = ally.then_some(desk.setup.sides[side].nations.len());
                desk.send(SimulatorEvent::Country { side: number, at, tag: country.tag.clone(), year });
                m.scope.close();
            }
        }
    });
}
