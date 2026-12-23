use app_base::ui_types::Stage;
use app_state::simulator::SimulatorEvent;
use egui::{Id, Sense, WidgetInfo, WidgetType};
use naval_setup::catalogue::{Catalogue, Role};
use naval_setup::report::{Cause, ClassReport, Meeting, Report, Standing};
use naval_setup::setup::{Attacker, Group, Mission, Nation, Opening, Setup, TaskForce, Weather};
use naval_setup::wording;
use scene_style::{SpaceRole, TypeRole};
use std::collections::BTreeSet;
use taffy::prelude::*;

use super::{Desk, parts};
use crate::components::{self as kit_ui, Availability, Kind, Size};
use crate::icons::Icon;
use crate::menu::build::{Segments, Steps};
use crate::menu::{Kind as Mark, Look, Menu, build};

pub(crate) const ADD_SHIPS: &str = "Give both sides ships to see how a battle goes.";
pub(crate) const FIGHTING: &str = "Fighting the first battles…";
pub(crate) const NEVER_MET: &str = "The fleets never met in the days you gave them. Try more days, bolder orders or more ships on patrol.";
pub(crate) const UNMET: &str = "The Fleets Never Met";
pub const NOBODY_LOOKING: &str = "Nobody is looking for the enemy. Strike forces wait in port until a patrol finds something.";
pub(crate) const NOBODY_AT_SEA: &str = "There is nobody at sea to find. Strike forces wait in port until their own patrol finds something.";
pub const SEND_PATROLS: &str = "Send Patrols Out";
pub(crate) const SOME_LEFT_OUT: &str = "Something Was Left Out";
pub const PLAY: &str = "Play The Battle";
pub const PAUSE: &str = "Pause";
pub const NOT_DRAWN: &str = "The Battle Window Could Not Be Drawn";
pub const COMPARE_THIS: &str = "Add To Compare";
pub const START_IN_BATTLE: &str = "Start In Battle";
pub const WHOLE_ENCOUNTER: &str = "Whole Encounter";

pub fn overview(m: &mut Menu<'_>, desk: &mut Desk<'_>, size: egui::Vec2) {
    let gap = m.kit.c.simulator_gap;
    if let Some(why) = &desk.sim.run().failed {
        let shown = chrome_controls::status::failure(super::COULD_NOT_FIGHT, super::RETRY, why);
        let pressed = parts::card(m, |m| parts::padded(m, |m| m.status(Id::new("simulator not fought"), &shown)));
        if pressed == Some(kit_ui::Press::Action) {
            desk.send(SimulatorEvent::Run);
        }
        return;
    }
    let Some(report) = desk.report() else {
        parts::waiting(m, desk.sim.ready(), if desk.sim.ready() { FIGHTING } else { ADD_SHIPS }, size.y);
        return;
    };
    if let Some(meeting) = report.meeting.as_ref().filter(|meeting| meeting.met <= 0.0) {
        unmet(m, desk, report, meeting, size.y);
        return;
    }
    score(m, desk);
    m.space(gap);
    if !report.problems.is_empty() {
        let problems = report.problems.join("\n");
        let shown = kit_ui::Status::new(kit_ui::StatusTone::Warning, SOME_LEFT_OUT).reason(&problems);
        parts::card(m, |m| parts::padded(m, |m| m.status(Id::new("simulator left out"), &shown)));
        m.space(gap);
    }
    watch(m, desk, report, size);
    m.space(gap);
    let wide = size.x >= m.kit.c.simulator_pair_below;
    parts::pair(m, wide, |m, right| {
        if right {
            decided(m, desk, report);
            m.space(gap);
            positioning(m, desk, report);
        } else {
            results(m, desk, report);
            m.space(gap);
            weapons(m, desk, report);
        }
    });
}

pub fn conditions(m: &mut Menu<'_>, desk: &mut Desk<'_>) {
    let c = m.kit.c;
    let id = Id::new("simulator conditions");
    let held = desk.setup.conditions.clone();
    let hours: Vec<(u8, String)> = (0..=wording::CLOCK.high as u8).map(|hour| (hour, wording::clock(f64::from(hour)))).collect();
    parts::card(m, |m| {
        m.boxed(Style { padding: build::pad(c.settings_row_pad_x, m.kit.space(SpaceRole::Md)), ..build::column(0.0) }, |m| {
            parts::wrapped(m, m.kit.space(SpaceRole::Md), |m| {
                parts::field(m, "Start From", |m| {
                    let openings = [Opening::InBattle, Opening::Hunting];
                    let selected = openings.iter().position(|opening| *opening == held.opening);
                    if let Some(at) = parts::segments(m, id.with("opening"), &Segments::new("Start From", &[START_IN_BATTLE, WHOLE_ENCOUNTER], selected)) {
                        desk.change(None, |setup| setup.conditions.opening = openings[at]);
                    }
                });
                parts::field(m, "Sea", |m| {
                    let terrains: Vec<(String, String)> = desk.catalogue.terrains.iter().map(|held| (held.key.clone(), held.name.clone())).collect();
                    if let Some(terrain) = m.select(id.with("sea"), "Sea", &held.terrain, &terrains, c.simulator_condition_width) {
                        desk.change(None, |setup| setup.conditions.terrain = terrain);
                    }
                });
                parts::field(m, "Weather", |m| {
                    let changing = !held.weather_changes.is_empty();
                    let recorded = changing.then(|| (None, wording::RECORDED.to_owned()));
                    let weathers: Vec<_> = recorded.into_iter().chain(Weather::ALL.map(|weather| (Some(weather), weather.name().to_owned()))).collect();
                    let now = (!changing).then_some(held.weather);
                    if let Some(Some(weather)) = m.select(id.with("weather"), "Weather", &now, &weathers, c.simulator_condition_width) {
                        desk.change(None, |setup| {
                            setup.conditions.weather = weather;
                            setup.conditions.weather_changes.clear();
                        });
                    }
                });
                parts::field(m, "Water", |m| {
                    let waters = [(false, "Normal".to_owned()), (true, "Arctic".to_owned())];
                    if let Some(arctic) = m.select(id.with("arctic"), "Water", &held.arctic_water, &waters, c.simulator_condition_short_width) {
                        desk.change(None, |setup| setup.conditions.arctic_water = arctic);
                    }
                });
                let mut hour = |m: &mut Menu<'_>, name: &str, value: u8, set: fn(&mut naval_setup::setup::Conditions, u8)| {
                    parts::field(m, name, |m| {
                        if let Some(to) = m.select(id.with(name), name, &value, &hours, c.simulator_condition_short_width) {
                            desk.change(None, |setup| set(&mut setup.conditions, to));
                        }
                    });
                };
                hour(m, "Battle Starts", held.start_hour, |held, to| {
                    held.game_hour = held.game_hour.map(|hour| hour + i32::from(to) - i32::from(held.start_hour));
                    held.start_hour = to;
                });
                hour(m, "Sunrise", held.sunrise, |held, to| held.sunrise = to);
                hour(m, "Sunset", held.sunset, |held, to| held.sunset = to);
                match held.opening {
                    Opening::InBattle => parts::field(m, "Attacker", |m| {
                        let options = Attacker::ALL.map(|attacker| (attacker, wording::attacker(attacker, [&desk.names[0], &desk.names[1]])));
                        if let Some(attacker) = m.select(id.with("attacker"), "Attacker", &held.attacker, &options, c.simulator_condition_width) {
                            desk.change(None, |setup| setup.conditions.attacker = attacker);
                        }
                    }),
                    Opening::Hunting => {
                        if let Some(to) = parts::stepped(m, id.with("days"), "Days To Search", "Days To Search", f64::from(held.search_days), wording::SEARCH_DAYS) {
                            desk.change(Some(id.with("days")), |setup| setup.conditions.search_days = to as u16);
                        }
                    }
                }
            });
        });
    });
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

fn unmet(m: &mut Menu<'_>, desk: &mut Desk<'_>, report: &Report, meeting: &Meeting, height: f32) {
    let gap = m.kit.c.simulator_gap;
    let message = aground(desk, meeting);
    if message != NEVER_MET {
        parts::card(m, |m| {
            parts::nothing(m, Icon::Eye, UNMET, message, height, |m| {
                if m.button_as(Id::new("simulator send patrols"), Kind::Primary, Size::Regular, Some(Icon::Ship), SEND_PATROLS, true).clicked() {
                    let catalogue = desk.catalogue;
                    desk.change(None, |setup| send_patrols(setup, catalogue));
                }
            });
        });
        return;
    }
    parts::widget(m, Icon::Eye, UNMET, |_| {}, |m| parts::empty(m, message));
    m.space(gap);
    if !report.reasons.is_empty() {
        decided(m, desk, report);
        m.space(gap);
    }
    spotting(m, desk, meeting);
}

fn spotting(m: &mut Menu<'_>, desk: &Desk<'_>, meeting: &Meeting) {
    parts::widget(m, Icon::Eye, "Spotting", |_| {}, |m| breakdown(m, desk, [0, 1].map(|side: usize| &meeting.spotting[side][..]), wording::spotting, false));
}

fn decided(m: &mut Menu<'_>, desk: &Desk<'_>, report: &Report) {
    let names = [desk.names[0].as_str(), desk.names[1].as_str()];
    let c = m.kit.c;
    parts::widget(m, Icon::Info, "What Decided It", |_| {}, |m| {
        if report.reasons.is_empty() {
            parts::empty(m, "Nothing stood out. The two fleets are evenly matched.");
        }
        for (at, reason) in report.reasons.iter().enumerate() {
            if at > 0 {
                crate::settings_page::hairline(m, true);
            }
            let style = Style { align_items: AlignItems::FLEX_START, padding: build::pad(c.settings_row_pad_x, c.simulator_scrub_pad), ..build::row(c.simulator_scrub_pad) };
            m.boxed(style, |m| {
                m.boxed(Style { size: taffy::Size { width: auto(), height: length(m.kit.space(SpaceRole::Xl)) }, flex_shrink: 0.0, ..build::row(0.0) }, |m| parts::dot(m, usize::from(reason.side())));
                m.boxed(build::grow(build::column(0.0)), |m| m.wrapped(&wording::reason(reason, names, report), TypeRole::Body, c.overlay_ink));
            });
        }
    });
}

pub fn score(m: &mut Menu<'_>, desk: &mut Desk<'_>) {
    let c = m.kit.c;
    let Some(report) = desk.report() else {
        parts::card(m, |m| parts::empty(m, ADD_SHIPS));
        return;
    };
    parts::card(m, |m| {
        m.boxed(Style { padding: build::pad(c.settings_row_pad_x, m.kit.space(SpaceRole::Lg)), ..build::column(m.kit.space(SpaceRole::Md)) }, |m| {
            if let Some(meeting) = report.meeting.as_ref().filter(|meeting| meeting.met <= 0.0) {
                m.note(aground(desk, meeting));
                return;
            }
            let ink = if desk.sim.stale() { c.quiet_ink } else { c.overlay_ink };
            let figure = |m: &mut Menu<'_>, side: usize| {
                let end = side == 1;
                m.boxed(Style { flex_direction: if end { FlexDirection::RowReverse } else { FlexDirection::Row }, align_items: AlignItems::BASELINE, ..build::grow(build::row(m.kit.space(SpaceRole::Md))) }, |m| {
                    m.text(&wording::percent(report.wins[side]), TypeRole::FigureHero, ink);
                    parts::quiet(m, &format!("{} wins", desk.names[side]));
                });
            };
            m.boxed(Style { align_items: AlignItems::BASELINE, ..build::row(c.simulator_gap) }, |m| {
                figure(m, 0);
                m.boxed(Style { align_items: AlignItems::BASELINE, flex_shrink: 0.0, ..build::row(m.kit.space(SpaceRole::Xs)) }, |m| {
                    m.text(&wording::percent(report.draws), TypeRole::FigureLarge, c.quiet_ink);
                    parts::quiet(m, if report.meeting.is_some() { "Draw Or No Battle" } else { "Draw" });
                });
                figure(m, 1);
            });
            let (own, rival) = (parts::side_mark(m, 0), parts::side_mark(m, 1));
            parts::stacked(m, &[(report.wins[0], own), (report.draws, c.shell_track), (report.wins[1], rival)], c.simulator_win_bar_height);
            m.row(c.button_gap, |m| {
                parts::quiet_label(m, &battle_length(report));
                m.filler();
                if m.button_as(Id::new("simulator compare this"), Kind::Quiet, Size::Small, Some(Icon::Plus), COMPARE_THIS, !desk.sim.stale() && !desk.sim.running()).clicked() {
                    desk.send(SimulatorEvent::Compare);
                }
            });
        });
    });
}

fn results(m: &mut Menu<'_>, desk: &Desk<'_>, report: &Report) {
    parts::widget(m, Icon::List, "Results", |_| {}, |m| {
        parts::versus(m, &desk.names);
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

fn watch(m: &mut Menu<'_>, desk: &mut Desk<'_>, report: &Report, size: egui::Vec2) {
    if report.hours.is_empty() {
        return;
    }
    let at = hour_shown(m, desk, report);
    parts::card(m, |m| {
        stage(m, desk, report, at, size);
        crate::settings_page::hairline(m, true);
        transport(m, desk, report, at);
        sinkings(m, report, report.hours[at].hour);
    });
}

fn transport(m: &mut Menu<'_>, desk: &mut Desk<'_>, report: &Report, at: usize) {
    let c = m.kit.c;
    let hour = &report.hours[at];
    let last = report.hours.len() - 1;
    m.boxed(Style { padding: build::pad(c.settings_row_pad_x, c.simulator_scrub_pad), ..build::row(m.kit.space(SpaceRole::Lg)) }, |m| {
        let playing_id = Id::new("simulator playing");
        let ctx = m.ctx();
        let playing = ctx.data(|data| data.get_temp::<f64>(playing_id)).is_some();
        let (icon, label) = if playing { (Icon::Pause, PAUSE) } else { (Icon::Play, PLAY) };
        if m.play_button(Id::new("simulator play"), icon, label).clicked() {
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
        m.boxed(build::grow(build::column(0.0)), |m| scrub(m, desk, report, at));
        m.boxed(Style { size: taffy::Size { width: length(c.simulator_clock_width), height: auto() }, flex_shrink: 0.0, ..build::row(m.kit.space(SpaceRole::Md)) }, |m| {
            m.icon(if hour.night { Icon::Moon } else { Icon::Sun }, m.kit.menu.icon, c.quiet_ink, false);
            m.boxed(build::column(0.0), |m| {
                m.text(&wording::clock(f64::from(hour.clock)), TypeRole::DataStrong, c.overlay_ink);
                parts::quiet(m, &format!("{} in", wording::lasting(f64::from(hour.hour))));
            });
        });
    });
}

fn scrub(m: &mut Menu<'_>, desk: &mut Desk<'_>, report: &Report, at: usize) {
    let c = m.kit.c;
    let last = (report.hours.len() - 1).max(1) as f32;
    let first = report.hours[0].hour;
    let place = |hour: i32| ((hour - first) as f32 / last).clamp(0.0, 1.0);
    let thumb = m.kit.slider().thumb;
    let ends = f32::midpoint(thumb, 0.0);
    let track = Id::new("simulator hour");
    let long = m.prev_rect(track).map_or(0.0, |rect| (rect.width() - thumb).max(0.0));
    let lane = |height: f32| Style { size: taffy::Size { width: auto(), height: length(height) }, ..Default::default() };
    let pin = |at: f32, width: f32, height: f32| Style { position: Position::Absolute, inset: taffy::Rect { left: length(ends + at * long - f32::midpoint(width, 0.0)), right: auto(), top: length(0.0), bottom: auto() }, size: build::sq(width, height), ..Default::default() };
    m.boxed(lane(c.simulator_sink_height), |m| {
        for sinking in &report.sinkings {
            let role = parts::side_mark(m, usize::from(sinking.side));
            m.add(pin(place(sinking.hour), c.simulator_sink_width, c.simulator_sink_height), Mark::Fill { role, radius: 0.0, opacity: 1.0 });
        }
    });
    let mut value = at as f64;
    let text = |value: f64| wording::lasting(value);
    let steps = Steps { low: 0.0, high: f64::from(last), step: 1.0, text: &text };
    m.row(0.0, |m| m.range_full(track, &mut value, &steps, "Hour Of The Battle", Availability::Open));
    if value as usize != at {
        desk.send(SimulatorEvent::Hour(Some(value as usize)));
    }
    m.boxed(lane(m.kit.space(SpaceRole::Lg)), |m| {
        for hour in wording::ticks(report.hours.len() - 1) {
            let style = Style { justify_content: JustifyContent::CENTER, ..pin(hour as f32 / last, c.simulator_figure_width, m.kit.space(SpaceRole::Lg)) };
            m.boxed(Style { display: Display::Flex, flex_direction: FlexDirection::Row, ..style }, |m| parts::quiet(m, &wording::lasting(hour as f64)));
        }
    });
}

fn disengage(desk: &mut Desk<'_>, report: &Report, at: usize) {
    let hour = report.hours[at].hour.unsigned_abs();
    let sights = &report.hours[at].sides[0].watch.ships;
    let here = report.sides[0].roll.ships.iter().zip(sights).filter(|(_, sight)| matches!(sight.standing, Some(Standing::Arriving | Standing::Waiting | Standing::Engaged)));
    let fighting: BTreeSet<(usize, usize)> = here.filter_map(|(ship, _)| Some((ship.nation, ship.force?))).collect();
    desk.change(None, |setup| {
        for (nation, force) in fighting {
            if let Some(force) = setup.sides[0].nations.get_mut(nation).and_then(|nation| nation.forces.get_mut(force)) {
                force.ordered_out = Some(force.ordered_out.map_or(hour, |ordered| ordered.min(hour)));
            }
        }
    });
}

fn stage(m: &mut Menu<'_>, desk: &mut Desk<'_>, report: &Report, at: usize, room: egui::Vec2) {
    let c = m.kit.c;
    let (size, said, tip, disengages) = match desk.stage {
        Stage::Setting => {
            m.boxed(Style { align_items: AlignItems::CENTER, justify_content: JustifyContent::CENTER, size: taffy::Size { width: auto(), height: length((room.y - c.simulator_stage_reserve_height).max(0.0)) }, ..build::column(0.0) }, parts::spinner);
            return;
        }
        Stage::Failed(why) => {
            let shown = chrome_controls::status::failure(NOT_DRAWN, super::RETRY, why);
            if parts::padded(m, |m| m.status(Id::new("simulator window not drawn"), &shown)) == Some(kit_ui::Press::Action) {
                desk.send(SimulatorEvent::Run);
            }
            return;
        }
        Stage::Shown { size, said, tip, disengages } => (*size, said, tip, *disengages),
    };
    let tall = ((room.y - c.simulator_stage_reserve_height) / size[1]).max(c.simulator_stage_least_ratio / m.ctx().pixels_per_point());
    let scale = (room.x / size[0]).min(tall).min(1.0);
    m.boxed(Style { justify_content: JustifyContent::CENTER, ..build::row(0.0) }, |m| {
        let (response, ()) = m.hit(super::stage(), Look::Bare, Sense::click(), build::fixed(size[0] * scale, size[1] * scale), |_, _| {});
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, said));
        m.ctx().accesskit_node_builder(response.id, |node| {
            node.set_label(said.as_str());
            match tip {
                Some(tip) => node.set_value(tip.as_str()),
                None => node.clear_value(),
            }
        });
        if response.clicked() && disengages {
            disengage(desk, report, at);
        }
    });
}

pub fn hull_icon<'a>(desk: &Desk<'a>, side: usize, class: &ClassReport) -> Option<&'a str> {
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

fn positioning(m: &mut Menu<'_>, desk: &Desk<'_>, report: &Report) {
    parts::widget(m, Icon::Target, "Positioning At The Start", |_| {}, |m| breakdown(m, desk, [0, 1].map(|side: usize| &report.sides[side].positioning[..]), wording::part, true));
    if let Some(meeting) = &report.meeting {
        m.space(m.kit.c.simulator_gap);
        spotting(m, desk, meeting);
    }
}

fn breakdown(m: &mut Menu<'_>, desk: &Desk<'_>, sides: [&[(String, f64)]; 2], name: fn(&str) -> &'static str, signed: bool) {
    let c = m.kit.c;
    parts::padded(m, |m| {
        m.boxed(Style { align_items: AlignItems::FLEX_START, ..build::row(m.kit.space(SpaceRole::Xxxl)) }, |m| {
            for (side, held) in sides.into_iter().enumerate() {
                m.boxed(build::grow(build::column(m.kit.space(SpaceRole::Hair))), |m| {
                    m.label(&desk.names[side], TypeRole::BodyStrong, c.overlay_ink, false);
                    for (key, value) in held {
                        m.row(c.button_gap, |m| {
                            m.boxed(build::grow(build::column(0.0)), |m| m.wrapped(name(key), TypeRole::Label, c.quiet_ink));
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

fn weapons(m: &mut Menu<'_>, desk: &Desk<'_>, report: &Report) {
    let c = m.kit.c;
    let most = report.sides.iter().flat_map(|side| side.dealt).fold(0.0_f64, f64::max);
    parts::widget(m, Icon::Swords, "Damage Dealt", |_| {}, |m| {
        if most <= 0.0 {
            parts::empty(m, "Neither side landed a hit.");
            return;
        }
        parts::versus(m, &desk.names);
        crate::settings_page::hairline(m, true);
        parts::padded(m, |m| {
            for (at, cause) in Cause::ALL.into_iter().enumerate() {
                if report.sides.iter().all(|side| side.dealt[at] <= 0.0) {
                    continue;
                }
                m.boxed(build::column(m.kit.space(SpaceRole::Xs)), |m| {
                    m.row(c.simulator_gap, |m| {
                        let values = [0, 1].map(|side: usize| wording::amount(report.sides[side].dealt[at]));
                        m.text(&values[0], TypeRole::DataStrong, c.overlay_ink);
                        m.filler();
                        parts::quiet(m, cause.name());
                        m.filler();
                        m.text(&values[1], TypeRole::DataStrong, c.overlay_ink);
                    });
                    m.row(m.kit.space(SpaceRole::Xs), |m| {
                        for side in 0..2_usize {
                            let role = parts::side_mark(m, side);
                            m.boxed(build::grow(build::column(0.0)), |m| parts::reaching(m, report.sides[side].dealt[at] / most, role, side == 0));
                        }
                    });
                });
            }
        });
    });
}

pub fn losses(m: &mut Menu<'_>, desk: &Desk<'_>, side: usize) {
    let c = m.kit.c;
    let Some(report) = desk.report() else { return };
    let held = &report.sides[side];
    let mut classes: Vec<&ClassReport> = held.classes.iter().collect();
    classes.sort_by(|a, b| b.cost.total_cmp(&a.cost));
    let count = classes.iter().map(|class| class.count).sum::<u32>();
    parts::widget(m, Icon::Ship, "Ships Lost", |m| {
        m.text(&wording::number(held.mean_sunk, 1), TypeRole::DataStrong, c.overlay_ink);
        parts::quiet(m, &format!("of {}", wording::count(count)));
    }, |m| {
        for (at, class) in classes.into_iter().enumerate() {
            if at > 0 {
                crate::settings_page::hairline(m, true);
            }
            let share = class.mean_sunk / f64::from(class.count.max(1));
            let style = Style { min_size: taffy::Size { width: auto(), height: length(c.simulator_loss_row_height) }, padding: build::pad(c.simulator_scrub_pad, 0.0), ..build::row(c.simulator_scrub_pad) };
            m.boxed(style, |m| {
                parts::picture(m, hull_icon(desk, side, class), &class.name, c.simulator_small_ship_width, c.simulator_small_ship_height);
                m.boxed(build::grow(build::column(m.kit.space(SpaceRole::Xs))), |m| {
                    m.row(m.kit.space(SpaceRole::Xs), |m| {
                        m.label(&class.name, TypeRole::Body, c.overlay_ink, false);
                        m.text(&wording::number(class.mean_sunk, 1), TypeRole::DataStrong, c.overlay_ink);
                        parts::quiet(m, &format!("of {}", wording::count(class.count)));
                    });
                    parts::meter(m, share, c.negative_ink);
                });
            });
        }
    });
}
