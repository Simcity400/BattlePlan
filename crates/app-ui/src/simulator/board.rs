use app_base::ui_types::Stage;
use app_state::simulator::SimulatorEvent;
use egui::{Id, Sense, WidgetInfo, WidgetType};
use naval_setup::catalogue::{Catalogue, Role};
use naval_setup::report::{Cause, ClassReport, Meeting, Report};
use naval_setup::setup::{Attacker, Group, Mission, Nation, Opening, Setup, TaskForce, Weather};
use naval_setup::wording;
use scene_style::{ColourRole, SpaceRole, TypeRole};
use taffy::prelude::*;

use super::{Desk, parts};
use crate::components::{self as kit_ui, Availability, Kind, Size};
use crate::icons::Icon;
use crate::menu::build::{Segments, Steps};
use crate::menu::{Kind as Mark, Look, Menu, build};

pub const ADD_SHIPS: &str = "Give both sides ships to see how a battle goes.";
pub const FIGHTING: &str = "Fighting the first battles…";
pub const NEVER_MET: &str = "The fleets never met in the days you gave them. Try more days, bolder orders or more ships on patrol.";
pub const NOBODY_LOOKING: &str = "Nobody is looking for the enemy. Strike forces wait in port until a patrol finds something.";
pub const NOBODY_AT_SEA: &str = "There is nobody at sea to find. Strike forces wait in port until their own patrol finds something.";
pub const SEND_PATROLS: &str = "Send Patrols Out";
pub const SOME_LEFT_OUT: &str = "Something Was Left Out";
pub const PLAY: &str = "Play The Battle";
pub const PAUSE: &str = "Pause";
pub const NOT_DRAWN: &str = "The Battle Window Could Not Be Drawn";
pub const COMPARE_THIS: &str = "Add To Compare";
pub const START_IN_BATTLE: &str = "Start In Battle";
pub const WHOLE_ENCOUNTER: &str = "Whole Encounter";

pub fn overview(m: &mut Menu<'_>, desk: &mut Desk<'_>, width: f32) {
    let gap = m.kit.c.simulator_gap;
    conditions(m, desk);
    m.space(gap);
    if let Some(why) = &desk.sim.run().failed {
        let shown = chrome_controls::status::failure(super::COULD_NOT_FIGHT, super::RETRY, why);
        let pressed = parts::card(m, |m| parts::padded(m, |m| m.status(Id::new("simulator not fought"), &shown)));
        if pressed == Some(kit_ui::Press::Action) {
            desk.send(SimulatorEvent::Run);
        }
        return;
    }
    let Some(report) = desk.report() else {
        parts::card(m, |m| parts::empty(m, if desk.sim.ready() { FIGHTING } else { ADD_SHIPS }));
        return;
    };
    if let Some(meeting) = report.meeting.as_ref().filter(|meeting| meeting.met <= 0.0) {
        unmet(m, desk, report, meeting);
        return;
    }
    outcome(m, desk, report);
    m.space(gap);
    watch(m, desk, report, width);
    m.space(gap);
    results(m, report);
    m.space(gap);
    reasons(m, desk, report);
    m.space(gap);
    losses(m, desk, report);
}

pub fn summary(m: &mut Menu<'_>, desk: &mut Desk<'_>) {
    match desk.report() {
        Some(report) => parts::card(m, |m| {
            parts::padded(m, |m| chances(m, desk, report));
        }),
        None => parts::card(m, |m| parts::empty(m, ADD_SHIPS)),
    }
}

fn conditions(m: &mut Menu<'_>, desk: &mut Desk<'_>) {
    let c = m.kit.c;
    let id = Id::new("simulator conditions");
    let held = desk.setup.conditions.clone();
    parts::card(m, |m| {
        parts::padded(m, |m| {
            let wrap = Style { flex_wrap: FlexWrap::Wrap, gap: taffy::Size { width: length(c.simulator_gap), height: length(m.kit.space(SpaceRole::Sm)) }, ..build::row(c.simulator_gap) };
            m.boxed(wrap, |m| {
                let terrains: Vec<(String, String)> = desk.catalogue.terrains.iter().map(|held| (held.key.clone(), held.name.clone())).collect();
                let width = c.simulator_bar_track_width;
                if let Some(terrain) = m.select(id.with("sea"), "Sea", &held.terrain, &terrains, width) {
                    desk.change(None, |setup| setup.conditions.terrain = terrain);
                }
                let weathers = Weather::ALL.map(|weather| (weather, weather.name().to_owned()));
                if let Some(weather) = m.select(id.with("weather"), "Weather", &held.weather, &weathers, width) {
                    desk.change(None, |setup| setup.conditions.weather = weather);
                }
                let hours: Vec<(u8, String)> = (0..=wording::CLOCK.high as u8).map(|hour| (hour, wording::clock(f64::from(hour)))).collect();
                if let Some(hour) = m.select(id.with("hour"), "Start Hour", &held.start_hour, &hours, c.simulator_field_width) {
                    desk.change(None, |setup| setup.conditions.start_hour = hour);
                }
                let openings = [Opening::InBattle, Opening::Hunting];
                let selected = openings.iter().position(|opening| *opening == held.opening);
                if let Some(at) = m.segments(id.with("opening"), &Segments::new("Begin With", &[START_IN_BATTLE, WHOLE_ENCOUNTER], selected)) {
                    desk.change(None, |setup| setup.conditions.opening = openings[at]);
                }
                let trigger = m.icon_button(id.with("more"), Icon::Sliders, "More Conditions", false, Availability::Open);
                parts::dropped(m, id.with("popover"), &trigger, "More Conditions", |m| m.column(m.kit.space(SpaceRole::Sm), |m| more(m, desk, id)));
            });
        });
    });
}

fn more(m: &mut Menu<'_>, desk: &mut Desk<'_>, id: Id) {
    let held = desk.setup.conditions.clone();
    let mut hour = |m: &mut Menu<'_>, name: &str, value: u8, set: fn(&mut naval_setup::setup::Conditions, u8)| {
        m.labelled(name, |m| {
            if let Some(to) = parts::stepper(m, id.with(name), name, f64::from(value), wording::CLOCK, "h") {
                desk.change(Some(id.with(name)), |setup| set(&mut setup.conditions, to as u8));
            }
        });
    };
    hour(m, "Sunrise", held.sunrise, |held, to| held.sunrise = to);
    hour(m, "Sunset", held.sunset, |held, to| held.sunset = to);
    m.labelled("Arctic Water", |m| {
        if let Some(to) = m.switch(id.with("arctic"), held.arctic_water, "Arctic Water", Availability::Open).to {
            desk.change(None, |setup| setup.conditions.arctic_water = to);
        }
    });
    if held.opening == Opening::InBattle {
        m.labelled("Attacker", |m| {
            let options = Attacker::ALL.map(|attacker| (attacker, wording::attacker(attacker, [&desk.names[0], &desk.names[1]])));
            if let Some(attacker) = m.select(id.with("attacker"), "Attacker", &held.attacker, &options, m.kit.c.simulator_select_width) {
                desk.change(None, |setup| setup.conditions.attacker = attacker);
            }
        });
    }
    if held.opening == Opening::Hunting {
        m.labelled("Days To Search", |m| {
            if let Some(to) = parts::stepper(m, id.with("days"), "Days To Search", f64::from(held.search_days), wording::SEARCH_DAYS, "d") {
                desk.change(Some(id.with("days")), |setup| setup.conditions.search_days = to as u16);
            }
        });
    }
}

fn aground(desk: &Desk<'_>, meeting: &Meeting) -> &'static str {
    let searches = |held: &TaskForce| !held.ships.is_empty() && matches!(held.mission, Mission::Patrol | Mission::ConvoyRaiding);
    if !desk.setup.sides.iter().flat_map(|side| &side.nations).flat_map(|nation| &nation.forces).any(searches) {
        NOBODY_LOOKING
    } else if meeting.spotting.iter().all(Vec::is_empty) {
        NOBODY_AT_SEA
    } else {
        NEVER_MET
    }
}

fn send_patrols(setup: &mut Setup, catalogue: &Catalogue) {
    for side in &mut setup.sides {
        let forces = || side.nations.iter().flat_map(|nation| &nation.forces).filter(|force| !force.ships.is_empty());
        if forces().any(|force| force.mission != Mission::StrikeForce) {
            continue;
        }
        let size = |nation: &Nation, force: &TaskForce| {
            let heavy = |group: &&Group| {
                let hull = nation.designs.get(group.design).and_then(|design| catalogue.hull(&design.hull));
                hull.is_some_and(|hull| matches!(hull.role, Role::Capital | Role::Carrier))
            };
            let ships = |held: &mut dyn Iterator<Item = &Group>| held.map(|group| group.count).sum::<u32>();
            (ships(&mut force.ships.iter().filter(heavy)), ships(&mut force.ships.iter()))
        };
        let placed = side.nations.iter().enumerate().flat_map(|(at, nation)| nation.forces.iter().enumerate().map(move |(force, held)| (nation, held, at, force)));
        let smallest = placed.filter(|(_, held, ..)| !held.ships.is_empty()).min_by_key(|(nation, held, ..)| size(nation, held)).map(|(_, _, at, force)| (at, force));
        if let Some((at, force)) = smallest {
            side.nations[at].forces[force].mission = Mission::Patrol;
        }
    }
}

fn unmet(m: &mut Menu<'_>, desk: &mut Desk<'_>, report: &Report, meeting: &Meeting) {
    let c = m.kit.c;
    let message = aground(desk, meeting);
    parts::card(m, |m| {
        parts::padded(m, |m| {
            m.note(message);
            if message == NEVER_MET {
                return;
            }
            m.row(c.button_gap, |m| {
                if m.button_as(Id::new("simulator send patrols"), Kind::Secondary, Size::Small, Some(Icon::Ship), SEND_PATROLS, true).clicked() {
                    let catalogue = desk.catalogue;
                    desk.change(None, |setup| send_patrols(setup, catalogue));
                }
            });
        });
    });
    if message != NEVER_MET {
        return;
    }
    m.space(c.simulator_gap);
    parts::card(m, |m| {
        if !report.reasons.is_empty() {
            told(m, desk, report);
            crate::settings_page::hairline(m, true);
        }
        breakdown(m, desk, "Spotting", [0, 1].map(|side: usize| &meeting.spotting[side][..]), wording::spotting, false);
    });
}

fn told(m: &mut Menu<'_>, desk: &Desk<'_>, report: &Report) {
    let names = [desk.names[0].as_str(), desk.names[1].as_str()];
    let ink = m.kit.c.overlay_ink;
    parts::padded(m, |m| {
        for reason in &report.reasons {
            m.wrapped(&wording::reason(reason, names, report), TypeRole::Body, ink);
        }
    });
}

fn chances(m: &mut Menu<'_>, desk: &mut Desk<'_>, report: &Report) {
    let c = m.kit.c;
    if let Some(meeting) = report.meeting.as_ref().filter(|meeting| meeting.met <= 0.0) {
        m.note(aground(desk, meeting));
        return;
    }
    let ink = if desk.sim.stale() { c.quiet_ink } else { c.overlay_ink };
    m.row(c.simulator_gap, |m| {
        m.boxed(build::grow(build::column(0.0)), |m| {
            m.text(&wording::percent(report.wins[0]), TypeRole::FigureTotal, ink);
            parts::quiet_label(m, &format!("{} wins", desk.names[0]));
        });
        m.boxed(Style { align_items: AlignItems::CENTER, ..build::grow(build::column(0.0)) }, |m| {
            m.text(&wording::percent(report.draws), TypeRole::FigureLarge, c.quiet_ink);
            parts::quiet(m, if report.meeting.is_some() { "Draw Or No Battle" } else { "Draw" });
        });
        m.boxed(Style { align_items: AlignItems::FLEX_END, ..build::grow(build::column(0.0)) }, |m| {
            m.text(&wording::percent(report.wins[1]), TypeRole::FigureTotal, ink);
            parts::quiet(m, &format!("{} wins", desk.names[1]));
        });
    });
    let (own, rival) = (parts::side_mark(m, 0), parts::side_mark(m, 1));
    parts::stacked(m, &[(report.wins[0], own), (report.draws, c.shell_track), (report.wins[1], rival)], c.simulator_win_bar_height);
}

fn outcome(m: &mut Menu<'_>, desk: &mut Desk<'_>, report: &Report) {
    parts::card(m, |m| {
        parts::padded(m, |m| {
            chances(m, desk, report);
            if let Some(problem) = report.problems.first() {
                let shown = kit_ui::Status::new(kit_ui::StatusTone::Warning, SOME_LEFT_OUT).reason(problem);
                m.status(Id::new("simulator left out"), &shown);
            }
            m.row(m.kit.c.button_gap, |m| {
                parts::quiet_label(m, &battle_length(report));
                if m.button_as(Id::new("simulator compare this"), Kind::Quiet, Size::Small, Some(Icon::Plus), COMPARE_THIS, !desk.sim.stale() && !desk.sim.running()).clicked() {
                    desk.send(SimulatorEvent::Compare);
                }
            });
        });
    });
}

fn results(m: &mut Menu<'_>, report: &Report) {
    parts::card(m, |m| {
        parts::head(m, "Results", |_| {});
        for row in figures(report) {
            crate::settings_page::hairline(m, true);
            figure(m, &row);
        }
    });
}

fn battle_length(report: &Report) -> String {
    let lasts = format!("A battle lasts {} on average.", wording::lasting(report.mean_hours));
    match &report.meeting {
        Some(meeting) => format!("The fleets met in {} of searches, after {} on average. {lasts}", wording::percent(meeting.met), wording::lasting(meeting.mean_hours)),
        None => lasts,
    }
}

struct Figure {
    label: &'static str,
    values: [String; 2],
    better: Option<usize>,
}

fn lower(values: [f64; 2]) -> Option<usize> {
    match values[0].total_cmp(&values[1]) {
        std::cmp::Ordering::Less => Some(0),
        std::cmp::Ordering::Equal => None,
        std::cmp::Ordering::Greater => Some(1),
    }
}

fn figures(report: &Report) -> Vec<Figure> {
    let sides = &report.sides;
    let each = |value: fn(&naval_setup::report::SideReport) -> f64| [value(&sides[0]), value(&sides[1])];
    let mut out = Vec::new();
    let lost = each(|side| side.mean_lost);
    out.push(Figure { label: "Production Lost", values: [0, 1].map(|at: usize| format!("{} of {}", wording::amount(lost[at]), wording::amount(sides[at].cost))), better: lower(lost) });
    let sunk = each(|side| side.mean_sunk);
    out.push(Figure { label: "Ships Sunk", values: sunk.map(|value| wording::number(value, 1)), better: lower(sunk) });
    if sides.iter().any(|side| side.mean_convoys_sunk > 0.0) {
        let convoys = each(|side| side.mean_convoys_sunk);
        out.push(Figure { label: "Convoys Sunk", values: convoys.map(|value| wording::number(value, 1)), better: lower(convoys) });
    }
    if sides.iter().any(|side| side.mean_planes_lost > 0.0) {
        let planes = each(|side| side.mean_planes_lost);
        out.push(Figure { label: "Planes Lost", values: planes.map(|value| wording::number(value, 1)), better: lower(planes) });
    }
    out.push(Figure { label: "Production Trade", values: [0, 1].map(|at: usize| wording::trade(report.trade(at))), better: lower([-report.trade(0).unwrap_or(f64::MAX), -report.trade(1).unwrap_or(f64::MAX)]) });
    let position = each(|side| side.first_positioning);
    out.push(Figure { label: "Positioning At The Start", values: position.map(wording::percent), better: lower(position.map(|value| -value)) });
    let screening = each(|side| side.least_screening);
    out.push(Figure { label: "Screening At Its Worst", values: screening.map(wording::percent), better: lower(screening.map(|value| -value)) });
    if let Some(meeting) = &report.meeting {
        out.push(Figure { label: "Attacked First", values: meeting.attacked.map(wording::percent), better: None });
        out.push(Figure { label: "Declined To Attack", values: meeting.declined.map(wording::percent), better: None });
    }
    out
}

fn figure(m: &mut Menu<'_>, held: &Figure) {
    let c = m.kit.c;
    let style = Style { min_size: taffy::Size { width: auto(), height: length(m.kit.row().tight) }, padding: build::pad(c.settings_row_pad_x, 0.0), ..build::row(c.simulator_gap) };
    m.boxed(style, |m| {
        let value = |m: &mut Menu<'_>, side: usize, end: bool| {
            let ink = if held.better == Some(side) { c.overlay_ink } else { c.quiet_ink };
            let role = if held.better == Some(side) { TypeRole::DataStrong } else { TypeRole::Data };
            let style = Style { justify_content: if end { JustifyContent::FLEX_END } else { JustifyContent::FLEX_START }, ..build::grow(build::row(0.0)) };
            m.boxed(style, |m| m.text(&held.values[side], role, ink));
        };
        value(m, 0, false);
        parts::quiet(m, held.label);
        value(m, 1, true);
    });
}

fn hour_shown(m: &Menu<'_>, desk: &mut Desk<'_>, report: &Report) -> usize {
    let last = report.hours.len().saturating_sub(1);
    let ctx = m.ctx();
    let playing_id = Id::new("simulator playing");
    let shown = desk.sim.view().hour.unwrap_or(0).min(last);
    let Some(since) = ctx.data(|data| data.get_temp::<f64>(playing_id)) else { return shown };
    let now = ctx.input(|input| input.time);
    let pace = f64::from(m.kit.tokens.motion.overlay_in.seconds()).max(f64::EPSILON);
    if now - since >= pace {
        if shown >= last {
            ctx.data_mut(|data| data.remove::<f64>(playing_id));
        } else {
            ctx.data_mut(|data| data.insert_temp(playing_id, now));
            desk.send(SimulatorEvent::Hour(Some(shown + 1)));
        }
    }
    ctx.request_repaint();
    shown
}

fn watch(m: &mut Menu<'_>, desk: &mut Desk<'_>, report: &Report, width: f32) {
    let c = m.kit.c;
    if report.hours.is_empty() {
        return;
    }
    let at = hour_shown(m, desk, report);
    let hour = &report.hours[at];
    let last = report.hours.len() - 1;
    parts::card(m, |m| {
        parts::head(m, "A Typical Battle", |m| {
            m.icon(if hour.night { Icon::Moon } else { Icon::Sun }, m.kit.menu.icon, c.quiet_ink, false);
            parts::quiet(m, &format!("{} · {} in", wording::clock(f64::from(hour.clock)), wording::lasting(f64::from(hour.hour))));
        });
        crate::settings_page::hairline(m, true);
        parts::padded(m, |m| {
            m.row(c.simulator_gap, |m| {
                let playing_id = Id::new("simulator playing");
                let ctx = m.ctx();
                let playing = ctx.data(|data| data.get_temp::<f64>(playing_id)).is_some();
                let (icon, label) = if playing { (Icon::Pause, PAUSE) } else { (Icon::Play, PLAY) };
                if m.icon_button(Id::new("simulator play"), icon, label, false, Availability::Open).clicked() {
                    if playing {
                        ctx.data_mut(|data| data.remove::<f64>(playing_id));
                    } else {
                        let now = ctx.input(|input| input.time);
                        ctx.data_mut(|data| data.insert_temp(playing_id, now));
                        if at >= last {
                            desk.send(SimulatorEvent::Hour(Some(0)));
                        }
                    }
                }
                let mut value = at as f64;
                let text = |value: f64| wording::lasting(value);
                let steps = Steps { low: 0.0, high: last as f64, step: 1.0, text: &text };
                m.range_wide(Id::new("simulator hour"), &mut value, &steps, "Hour Of The Battle", Availability::Open);
                if value as usize != at {
                    desk.send(SimulatorEvent::Hour(Some(value as usize)));
                }
            });
        });
        crate::settings_page::hairline(m, true);
        stage(m, desk, width);
        sinkings(m, report, hour.hour);
    });
}

fn stage(m: &mut Menu<'_>, desk: &mut Desk<'_>, width: f32) {
    let (size, said) = match desk.stage {
        Stage::Setting => return parts::padded(m, parts::spinner),
        Stage::Failed(why) => {
            let shown = chrome_controls::status::failure(NOT_DRAWN, super::RETRY, why);
            if parts::padded(m, |m| m.status(Id::new("simulator window not drawn"), &shown)) == Some(kit_ui::Press::Action) {
                desk.send(SimulatorEvent::Run);
            }
            return;
        }
        Stage::Shown { size, said } => (*size, said),
    };
    let scale = (width / size[0]).min(1.0);
    m.boxed(Style { justify_content: JustifyContent::CENTER, ..build::row(0.0) }, |m| {
        let (response, ()) = m.hit(super::stage(), Look::Bare, Sense::hover(), build::fixed(size[0] * scale, size[1] * scale), |_, _| {});
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, said));
    });
}

fn hull_icon<'a>(desk: &Desk<'a>, side: usize, class: &ClassReport) -> Option<&'a str> {
    let design = desk.setup.sides[side].nations.get(class.nation)?.designs.get(class.design)?;
    desk.catalogue.hull(&design.hull)?.item.icon.as_deref()
}

fn sinkings(m: &mut Menu<'_>, report: &Report, until: i32) {
    let c = m.kit.c;
    let shown: Vec<_> = report.sinkings.iter().filter(|sinking| sinking.hour < until).rev().take(wording::EASILY_READ).collect();
    if shown.is_empty() {
        return;
    }
    crate::settings_page::hairline(m, true);
    parts::padded(m, |m| {
        for sinking in shown {
            m.row(m.kit.space(SpaceRole::Sm), |m| {
                let mark = parts::side_mark(m, usize::from(sinking.side));
                m.add(build::fixed(c.simulator_dot_size, c.simulator_dot_size), Mark::Fill { role: mark, radius: c.simulator_dot_size, opacity: 1.0 });
                let by = sinking.by.as_ref().map_or_else(String::new, |by| format!(" from {by}"));
                m.label(&format!("{} sunk by {}{by}", sinking.ship, sinking.cause.name().to_lowercase()), TypeRole::Body, c.overlay_ink, false);
                parts::quiet(m, &wording::lasting(f64::from(sinking.hour)));
            });
        }
    });
}

fn reasons(m: &mut Menu<'_>, desk: &Desk<'_>, report: &Report) {
    if report.reasons.is_empty() {
        return;
    }
    parts::card(m, |m| {
        parts::head(m, "Why It Goes This Way", |_| {});
        crate::settings_page::hairline(m, true);
        told(m, desk, report);
        crate::settings_page::hairline(m, true);
        parts::padded(m, |m| weapons(m, report));
        crate::settings_page::hairline(m, true);
        breakdown(m, desk, "Positioning At The Start", [0, 1].map(|side: usize| &report.sides[side].positioning[..]), wording::part, true);
        if let Some(meeting) = &report.meeting {
            crate::settings_page::hairline(m, true);
            breakdown(m, desk, "Spotting", [0, 1].map(|side: usize| &meeting.spotting[side][..]), wording::spotting, false);
        }
    });
}

fn breakdown(m: &mut Menu<'_>, desk: &Desk<'_>, title: &str, sides: [&[(String, f64)]; 2], name: fn(&str) -> &'static str, signed: bool) {
    let c = m.kit.c;
    parts::padded(m, |m| {
        parts::quiet(m, title);
        m.boxed(Style { align_items: AlignItems::FLEX_START, ..build::row(m.kit.space(SpaceRole::Lg)) }, |m| {
            for (side, held) in sides.into_iter().enumerate() {
                m.boxed(build::grow(build::column(m.kit.space(SpaceRole::Hair))), |m| {
                    m.label(&desk.names[side], TypeRole::BodyStrong, c.overlay_ink, false);
                    for (key, value) in held {
                        m.row(c.button_gap, |m| {
                            parts::quiet_label(m, name(key));
                            let text = if signed && key != "base" { wording::signed_percent(*value) } else { wording::percent(*value) };
                            m.text(&text, TypeRole::LabelFigure, c.overlay_ink);
                        });
                    }
                    if held.is_empty() && !signed {
                        parts::quiet(m, "Not Searching");
                    }
                });
            }
        });
    });
}

fn weapons(m: &mut Menu<'_>, report: &Report) {
    let c = m.kit.c;
    let most = report.sides.iter().flat_map(|side| side.dealt).fold(0.0_f64, f64::max);
    if most <= 0.0 {
        return;
    }
    parts::quiet(m, "Damage Dealt");
    for (at, cause) in Cause::ALL.into_iter().enumerate() {
        if report.sides.iter().all(|side| side.dealt[at] <= 0.0) {
            continue;
        }
        m.row(c.simulator_gap, |m| {
            for side in 0..2_usize {
                let value = report.sides[side].dealt[at];
                let mark: ColourRole = parts::side_mark(m, side);
                let bar = |m: &mut Menu<'_>| {
                    m.boxed(build::grow(build::column(0.0)), |m| parts::meter(m, value / most, mark));
                };
                let text = wording::amount(value);
                if side == 0 {
                    parts::cell(m, c.simulator_field_width, &text, TypeRole::Data, c.overlay_ink);
                    bar(m);
                    m.boxed(Style { size: taffy::Size { width: length(c.simulator_bar_track_width), height: auto() }, justify_content: JustifyContent::CENTER, ..build::row(0.0) }, |m| parts::quiet(m, cause.name()));
                } else {
                    bar(m);
                    m.boxed(Style { size: taffy::Size { width: length(c.simulator_field_width), height: auto() }, ..build::row(0.0) }, |m| m.text(&text, TypeRole::Data, c.overlay_ink));
                }
            }
        });
    }
}

fn losses(m: &mut Menu<'_>, desk: &Desk<'_>, report: &Report) {
    let c = m.kit.c;
    parts::card(m, |m| {
        parts::head(m, "Ships In The Battle", |m| {
            for label in ["Sunk", "Damage Dealt", "Production Each"] {
                parts::cell(m, c.simulator_bar_track_width, label, TypeRole::Label, c.quiet_ink);
            }
        });
        for side in 0..2_usize {
            for class in &report.sides[side].classes {
                crate::settings_page::hairline(m, true);
                let style = Style { min_size: taffy::Size { width: auto(), height: length(c.simulator_row_height) }, padding: build::pad(c.settings_row_pad_x, 0.0), ..build::row(c.button_gap) };
                m.boxed(style, |m| {
                    let mark = parts::side_mark(m, side);
                    m.add(build::fixed(c.simulator_dot_size, c.simulator_dot_size), Mark::Fill { role: mark, radius: c.simulator_dot_size, opacity: 1.0 });
                    parts::picture(m, hull_icon(desk, side, class), &class.name, c.simulator_ship_width, c.simulator_ship_height);
                    m.label(&class.name, TypeRole::Body, c.overlay_ink, false);
                    let sunk = format!("{} of {}", wording::number(class.mean_sunk, 1), class.count);
                    parts::cell(m, c.simulator_bar_track_width, &sunk, TypeRole::Data, c.overlay_ink);
                    parts::cell(m, c.simulator_bar_track_width, &wording::amount(class.dealt.iter().sum()), TypeRole::Data, c.overlay_ink);
                    parts::cell(m, c.simulator_bar_track_width, &wording::amount(class.cost), TypeRole::Data, c.quiet_ink);
                });
            }
        }
    });
}
