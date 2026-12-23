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

pub(crate) const CHANGE_FLEET: &str = "Choose A Fleet";
pub(crate) const ADD_ALLY: &str = "Add An Ally";
pub(crate) const TYPICAL: &str = "Typical Enemies";
pub(crate) const NO_FLEET: &str = "No Fleet";

pub(super) const fn icon(panel: Panel) -> Icon {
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
    let Some(nation) = held.nations.get(desk.sim.view().nation[side]) else { return "None".to_owned() };
    let several = |count: usize, one: &str, many: &str| if count == 0 { "None".to_owned() } else { format!("{} {}", wording::count(count as u32), if count == 1 { one } else { many }) };
    match panel {
        Panel::Forces => several(held.nations.iter().map(|nation| nation.forces.len()).sum(), "Task Force", "Task Forces"),
        Panel::Designs => several(nation.designs.len(), "Design", "Designs"),
        Panel::Research => {
            let known = desk.catalogue.technologies.iter().filter(|held| nation.technologies.contains(&held.item.key)).count();
            format!("{known} Of {} Researched", desk.catalogue.technologies.len())
        }
        Panel::Doctrine => nation
            .doctrine
            .grand
            .as_ref()
            .and_then(|key| desk.catalogue.grand_doctrines.iter().find(|held| held.item.key == *key))
            .map_or_else(|| "None".to_owned(), |held| held.item.name.clone()),
        Panel::Admiral => held.commander.title().map_or_else(|| "None".to_owned(), |title| format!("{title} · Level {}", held.commander.level)),
        Panel::Spirits => several(nation.bonuses.len() + desk.catalogue.spirits.iter().filter(|held| nation.ideas.contains(&held.item.key) && !nation.bonuses.contains_key(&held.item.key)).count(), "Active", "Active"),
        Panel::Planes => {
            let planes: i32 = held.nations.iter().flat_map(|nation| &nation.planes).map(|group| group.planes).sum();
            several(usize::try_from(planes).unwrap_or(0), "Plane", "Planes")
        }
        Panel::Situation => several(held.convoys as usize, "Convoy", "Convoys"),
    }
}

fn emblem<'a>(desk: &Desk<'a>, side: usize, panel: Panel) -> Option<&'a str> {
    let held = &desk.setup.sides[side];
    let nation = held.nations.get(desk.sim.view().nation[side])?;
    let hulls = || nation.designs.iter().filter_map(|design| desk.catalogue.hull(&design.hull));
    let ship = |wanted: &[Role]| wanted.iter().find_map(|role| hulls().find(|hull| hull.role == *role && hull.item.icon.is_some())).and_then(|hull| hull.item.icon.as_deref());
    match panel {
        Panel::Forces => ship(&[Role::Capital, Role::Carrier, Role::Screen, Role::Submarine]),
        Panel::Designs => ship(&[Role::Carrier, Role::Screen, Role::Capital, Role::Submarine]),
        Panel::Doctrine => {
            let key = nation.doctrine.grand.as_ref()?;
            desk.catalogue.grand_doctrines.iter().find(|held| held.item.key == *key)?.item.icon.as_deref()
        }
        Panel::Admiral => held.commander.portrait.as_deref(),
        Panel::Spirits => desk.catalogue.spirits.iter().find(|held| nation.holds(&held.item.key) && held.item.icon.is_some())?.item.icon.as_deref(),
        Panel::Planes => {
            desk.catalogue.plane(nation.planes.first()?)?.item.icon.as_deref()
        }
        Panel::Research => desk.catalogue.technologies.iter().rev().find(|held| held.item.icon.is_some() && nation.technologies.contains(&held.item.key))?.item.icon.as_deref(),
        Panel::Situation => None,
    }
}

pub fn panel(m: &mut Menu<'_>, desk: &mut Desk<'_>, side: usize) {
    let c = m.kit.c;
    let number = u8::from(side == 1);
    parts::card(m, |m| {
        fleet(m, desk, side);
        crate::settings_page::hairline(m, true);
        roster(m, desk, side);
        let shown = desk.sim.view().panel;
        for (panel, label) in Panel::ALL {
            crate::settings_page::hairline(m, true);
            let current = shown == Some((number, panel));
            let style = Style { min_size: taffy::Size { width: auto(), height: length(c.simulator_side_row_height) }, padding: build::pad(c.simulator_scrub_pad, 0.0), ..build::row(c.simulator_scrub_pad) };
            let text = summary(desk, side, panel);
            let art = parts::art(emblem(desk, side, panel), label);
            let id = Id::new(("simulator panel", side, label));
            let response = m.nav_row(id, current, Availability::Open, style, |m| {
                parts::tile(m, art, icon(panel));
                m.boxed(build::grow(build::column(0.0)), |m| {
                    m.label(label, TypeRole::BodyStrong, c.overlay_ink, false);
                    parts::quiet_label(m, &text);
                });
                m.icon(Icon::ChevronRight, c.nav_chevron_size, c.quiet_ink, false);
            });
            chrome_controls::access::choice(&response, &format!("{} {label}", desk.names[side]), current, Availability::Open);
            if response.clicked() {
                desk.send(SimulatorEvent::Panel(if current { None } else { Some((number, panel)) }));
            }
        }
    });
    if shown_losses(desk) {
        m.space(c.simulator_gap);
        super::board::losses(m, desk, side);
    }
}

fn shown_losses(desk: &Desk<'_>) -> bool {
    desk.sim.view().panel.is_none() && desk.report().is_some_and(|report| report.meeting.as_ref().is_none_or(|meeting| meeting.met > 0.0))
}

fn roster(m: &mut Menu<'_>, desk: &Desk<'_>, side: usize) {
    let c = m.kit.c;
    let held: Vec<(u8, Role, u32)> = (0_u8..).zip([Role::Carrier, Role::Capital, Role::Screen, Role::Submarine]).map(|(series, role)| (series, role, role_count(desk, side, role))).filter(|(.., count)| *count > 0).collect();
    let total = wording::count(ships(&desk.setup.sides[side]));
    m.named(Id::new(("simulator roster", side)), egui::accesskit::Role::Group, &format!("{}, {total} ships", desk.names[side]), |m| m.boxed(Style { padding: build::pad(c.simulator_scrub_pad, m.kit.space(SpaceRole::Lg)), ..build::column(m.kit.space(SpaceRole::Md)) }, |m| {
        m.boxed(Style { align_items: AlignItems::BASELINE, ..build::row(m.kit.space(SpaceRole::Sm)) }, |m| {
            m.text(&total, TypeRole::FigureTotal, c.overlay_ink);
            parts::quiet(m, "Ships");
            m.filler();
            if let Some(report) = desk.report() {
                m.text(&wording::amount(report.sides[side].cost), TypeRole::DataStrong, c.overlay_ink);
                parts::quiet(m, "Production");
            }
        });
        if held.is_empty() {
            return;
        }
        let height = c.simulator_roster_bar_height;
        let radius = m.kit.tokens.radius.get(scene_style::RadiusRole::Mark);
        m.boxed(Style { size: taffy::Size { width: auto(), height: length(height) }, ..build::row(m.kit.hairline()) }, |m| {
            for (series, _, count) in &held {
                let style = Style { flex_grow: *count as f32, flex_basis: length(0.0), min_size: taffy::Size { width: length(radius), height: auto() }, size: taffy::Size { width: auto(), height: length(height) }, ..Default::default() };
                m.add(style, crate::menu::Kind::Swatch { sample: parts::paint(*series).into(), radius });
            }
        });
        let half = f32::midpoint(c.simulator_side_width - c.simulator_scrub_pad - c.simulator_scrub_pad, 0.0);
        parts::wrapped(m, 0.0, |m| {
            for (series, role, count) in &held {
                m.boxed(Style { flex_shrink: 0.0, size: taffy::Size { width: length(half), height: auto() }, ..build::row(m.kit.space(SpaceRole::Xs)) }, |m| {
                    parts::key(m, *series);
                    parts::quiet(m, role.plural());
                    m.text(&wording::count(*count), TypeRole::DataStrong, c.overlay_ink);
                });
            }
        });
    }));
}

fn fleet(m: &mut Menu<'_>, desk: &mut Desk<'_>, side: usize) {
    let c = m.kit.c;
    let id = Id::new(("simulator fleet", side));
    let style = Style { size: taffy::Size { width: auto(), height: length(c.simulator_toolbar_height) }, padding: build::pad(c.simulator_scrub_pad, 0.0), ..build::row(c.simulator_scrub_pad) };
    let empty = desk.setup.sides[side].nations.is_empty();
    let name = if empty { NO_FLEET } else { desk.names[side].as_str() }.to_owned();
    let flags: Vec<_> = desk.setup.sides[side].nations.iter().take(desk.names.len()).filter_map(|nation| desk.catalogue.countries.iter().find(|held| held.tag == nation.tag)).filter_map(|held| parts::art(held.flag.as_deref(), &held.tag)).collect();
    let trigger = m.nav_row(id.with("trigger"), false, Availability::Open, style, |m| {
        for flag in flags {
            m.flag(flag, c.simulator_head_flag_width, c.simulator_head_flag_height);
        }
        m.boxed(build::grow(build::column(0.0)), |m| {
            m.label(&name, c.heading_font, c.overlay_ink, false);
            parts::quiet_label(m, if side == 0 { "Your Fleet" } else { "Enemy Fleet" });
        });
        m.icon(Icon::ChevronDown, m.kit.menu.icon, c.quiet_ink, false);
    });
    chrome_controls::access::button(&trigger, &format!("{CHANGE_FLEET}: {name}"), Availability::Open);
    let width = m.kit.c.simulator_side_width;
    parts::dropped(m, id, &trigger, (CHANGE_FLEET, width), |m| choose(m, desk, side, id));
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
    for gap in &recorded.fleet_gaps {
        m.note(gap);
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
