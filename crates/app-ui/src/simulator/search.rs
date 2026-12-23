use app_state::simulator::{Hunt, SimulatorEvent};
use egui::Id;
use naval_setup::search::{Found, Goal, Limits, Progress};
use naval_setup::wording;
use scene_style::{SpaceRole, TypeRole};
use taffy::prelude::*;

use super::{Desk, parts};
use crate::components::{self as kit_ui, Availability, Kind, Size};
use crate::icons::Icon;
use crate::menu::build::Segments;
use crate::menu::{Kind as Mark, Menu, build};

pub const FIND: &str = "Start Search";
pub(crate) const STOP_SEARCH: &str = "Stop";
pub const FLEETS_TO_TRY: &str = "Fleets To Try";
pub const USE_FLEET: &str = "Use Fleet";
pub(crate) const ADD_ENEMY: &str = "Add Another Enemy";
pub const NOTHING_YET: &str = "Pick a goal and press Start Search. Every fleet it tries is fought against the enemy.";
pub(crate) const NONE_BETTER: &str = "Nothing beat your fleet yet.";
pub(crate) const YOURS: &str = "Yours";
pub(crate) const NO_FLEET: &str = "Give this side ships that can fight first.";
pub(crate) const COULD_NOT_SEARCH: &str = "The Search Stopped";

pub fn tab(m: &mut Menu<'_>, desk: &mut Desk<'_>, size: egui::Vec2) {
    let c = m.kit.c;
    let side = c.simulator_side_width + c.simulator_field_width - c.simulator_gap;
    parts::columns(m, |m| {
        parts::railed_column(m, Id::new("simulator search settings"), side, size.y, |m| settings(m, desk, side));
        let width = (size.x - side - parts::between(m) - parts::rail(m)).max(0.0);
        parts::railed_column(m, Id::new("simulator search results"), width, size.y, |m| results(m, desk, egui::vec2(width, size.y)));
    });
}

fn hunted(desk: &mut Desk<'_>, change: impl FnOnce(&mut Hunt)) {
    let mut hunt = desk.sim.hunt().clone();
    change(&mut hunt);
    desk.send(SimulatorEvent::Hunt(Box::new(hunt)));
}

fn settings(m: &mut Menu<'_>, desk: &mut Desk<'_>, width: f32) {
    let id = Id::new("simulator hunt");
    let hunt = desk.sim.hunt().clone();
    let c = m.kit.c;
    let searching = desk.sim.searching().token.is_some();
    parts::widget(m, Icon::Target, "Goal", |_| {}, |m| {
        parts::padded(m, |m| {
            let goals = Goal::ALL.map(|goal| (goal, goal.name().to_owned()));
            if let Some(goal) = m.select(id.with("goal"), "Goal", &hunt.goal, &goals, width - c.settings_row_pad_x - c.settings_row_pad_x) {
                hunted(desk, |hunt| hunt.goal = goal);
            }
            parts::field(m, "Improve", |m| {
                let labels = [desk.names[0].clone(), desk.names[1].clone()];
                if let Some(at) = m.segments(id.with("side"), &Segments::new("Improve", &[&labels[0], &labels[1]], Some(usize::from(hunt.side))).full()) {
                    hunted(desk, |hunt| hunt.side = u8::from(at == 1));
                }
            });
            m.labelled(FLEETS_TO_TRY, |m| {
                if let Some(to) = parts::stepper(m, id.with("fleets"), FLEETS_TO_TRY, f64::from(hunt.fleets), wording::FLEETS, "") {
                    hunted(desk, |hunt| hunt.fleets = to as u32);
                }
            });
            if searching {
                if m.button_as(id.with("stop"), Kind::Secondary, Size::Regular, None, STOP_SEARCH, true).clicked() {
                    desk.send(SimulatorEvent::Stop);
                }
            } else if m.button_as(id.with("find"), Kind::Primary, Size::Regular, Some(Icon::Search), FIND, desk.sim.ready()).clicked() {
                desk.send(SimulatorEvent::Search);
            }
        });
    });
    m.space(c.simulator_gap);
    parts::widget(m, Icon::Edit, "It May Change", |_| {}, |m| {
        type Lock = (&'static str, bool, fn(&mut Hunt, bool));
        let locks: [Lock; 7] = [
            ("Ship Numbers", hunt.free.numbers, |hunt, to| hunt.free.numbers = to),
            ("Ship Designs", hunt.free.designs, |hunt, to| hunt.free.designs = to),
            ("Orders", hunt.free.orders, |hunt, to| hunt.free.orders = to),
            ("Doctrine", hunt.free.doctrine, |hunt, to| hunt.free.doctrine = to),
            ("Research", hunt.free.research, |hunt, to| hunt.free.research = to),
            ("Admiral", hunt.free.admiral, |hunt, to| hunt.free.admiral = to),
            ("Navy Spirits", hunt.free.spirits, |hunt, to| hunt.free.spirits = to),
        ];
        parts::grid(m, width, f32::midpoint(width, 0.0) - c.settings_row_pad_x - c.simulator_gap, locks, |m, (label, on, set)| {
            if let Some(to) = parts::check(m, id.with(("free", label)), label, on) {
                hunted(desk, |hunt| set(hunt, to));
            }
        });
    });
    m.space(c.simulator_gap);
    parts::widget(m, Icon::Lock, "Limits", |_| {}, |m| {
        type Limit = (&'static str, f64, wording::Span, fn(&mut Limits, f64));
        let years = wording::Span { low: f64::from(desk.catalogue.years.first().copied().unwrap_or(hunt.limits.year)), high: f64::from(latest(desk).max(hunt.limits.year)), step: wording::YEAR_STEP };
        let limits: [Limit; 5] = [
            ("Production", wording::whole(hunt.limits.production), wording::PRODUCTION, |limits, to| limits.production = wording::of_whole(to)),
            ("Research Up To", f64::from(hunt.limits.year), years, |limits, to| limits.year = to as i32),
            ("Navy Experience", wording::whole(hunt.limits.navy_experience), wording::EXPERIENCE, |limits, to| limits.navy_experience = wording::of_whole(to)),
            ("Mastery Rewards", f64::from(hunt.limits.rewards), wording::DAMAGE, |limits, to| limits.rewards = to as u8),
            ("Admiral Level", f64::from(hunt.limits.admiral_level), wording::LEVEL, |limits, to| limits.admiral_level = to as i32),
        ];
        for (at, (label, value, span, set)) in limits.into_iter().enumerate() {
            parts::line(m, at == 0, label, |m| {
                if let Some(to) = parts::stepper(m, id.with(("limit", label)), label, value, span, "") {
                    hunted(desk, |hunt| set(&mut hunt.limits, to));
                }
            });
        }
    });
    m.space(c.simulator_gap);
    enemies(m, desk, &hunt, id, width);
}

fn latest(desk: &Desk<'_>) -> i32 {
    desk.catalogue.technologies.iter().filter_map(|held| held.year).max().unwrap_or(desk.setup.conditions.year)
}

fn enemies(m: &mut Menu<'_>, desk: &mut Desk<'_>, hunt: &Hunt, id: Id, width: f32) {
    let c = m.kit.c;
    parts::widget(m, Icon::Swords, "Tested Against", |_| {}, |m| {
        let screen = desk.names[1 - usize::from(hunt.side.min(1))].clone();
        parts::line(m, true, &screen, |m| parts::quiet(m, "On Screen"));
        for (at, (name, _)) in hunt.enemies.iter().enumerate() {
            parts::line(m, false, name, |m| {
                if m.icon_button(id.with(("remove enemy", at)), Icon::Close, &format!("Remove {name}"), false, Availability::Open).clicked() {
                    hunted(desk, |hunt| {
                        hunt.enemies.remove(at);
                    });
                }
            });
        }
        let options: Vec<(Option<usize>, String)> = desk.catalogue.enemies.iter().enumerate().map(|(at, (name, _))| (Some(at), name.clone())).collect();
        if options.is_empty() {
            return;
        }
        crate::settings_page::hairline(m, true);
        let marks = build::Marks { shown: Some(ADD_ENEMY), ..Default::default() };
        parts::padded(m, |m| {
            m.row(0.0, |m| {
                if let Some(Some(at)) = m.select_marked(id.with("add enemy"), ADD_ENEMY, &None, &options, width - c.settings_row_pad_x - c.settings_row_pad_x, &marks) {
                    let enemy = desk.catalogue.enemies[at].clone();
                    hunted(desk, |hunt| hunt.enemies.push(enemy));
                }
            });
        });
    });
}

fn results(m: &mut Menu<'_>, desk: &mut Desk<'_>, size: egui::Vec2) {
    let c = m.kit.c;
    let width = size.x;
    let searching = desk.sim.searching();
    if let Some(why) = &searching.failed {
        let shown = chrome_controls::status::failure(COULD_NOT_SEARCH, super::RETRY, why);
        let pressed = parts::card(m, |m| parts::padded(m, |m| m.status(Id::new("simulator not searched"), &shown)));
        if pressed == Some(kit_ui::Press::Action) {
            desk.send(SimulatorEvent::Search);
        }
        return;
    }
    let running = searching.token.is_some();
    let (Some(progress), Some(request)) = (searching.progress.as_deref(), searching.request.as_deref()) else {
        parts::card(m, |m| {
            if running {
                parts::waiting(m, true, "Fighting your own fleet first…", size.y);
            } else {
                parts::nothing(m, Icon::Search, "Find A Better Fleet", NOTHING_YET, size.y, |_| {});
            }
        });
        return;
    };
    let title = format!("{} · Fleets Tried", wording::side_name(&request.setup.sides[usize::from(request.side.min(1))], Some(desk.catalogue)));
    parts::widget(m, Icon::Target, &title, |m| {
        if running {
            parts::spinner(m);
        }
        parts::quiet(m, &format!("{} of {} fleets · {} battles", wording::count(progress.tried), wording::count(progress.planned), wording::amount(progress.battles as f64)));
    }, |m| {
        if progress.yours.is_none() && progress.done {
            parts::empty(m, NO_FLEET);
            return;
        }
        plot(m, progress, width);
    });
    m.space(c.simulator_gap);
    if progress.best.is_empty() {
        parts::card(m, |m| parts::empty(m, NONE_BETTER));
    }
    for (at, found) in progress.best.iter().enumerate() {
        fleet(m, desk, request, (at, found), progress);
        m.space(c.simulator_gap);
    }
}

fn plot(m: &mut Menu<'_>, progress: &Progress, width: f32) {
    let c = m.kit.c;
    let yours = progress.yours;
    let most = |value: fn(&naval_setup::search::Point) -> f64, own: f64| progress.points.iter().map(value).fold(own, f64::max).max(1.0);
    let worst = most(|point| point.lost, yours.map_or(0.0, |score| score.lost));
    let across = wording::rounded_up(worst.min(wording::usual(progress.points.iter().map(|point| point.lost)).max(yours.map_or(1.0, |score| score.lost))));
    let up = wording::rounded_up(most(|point| point.enemy_lost, yours.map_or(0.0, |score| score.enemy_lost)));
    let height = c.simulator_plot_height;
    let axis = c.simulator_axis_width;
    let label = m.kit.space(SpaceRole::Lg);
    parts::padded(m, |m| {
        m.row(m.kit.space(SpaceRole::Lg), |m| {
            let key = |m: &mut Menu<'_>, kind: Mark, text: &str| {
                m.row(m.kit.space(SpaceRole::Xs), |m| {
                    m.add(build::fixed(c.simulator_key_size, c.simulator_key_size), kind);
                    parts::quiet(m, text);
                });
            };
            key(m, Mark::Fill { role: c.simulator_own_mark, radius: c.simulator_key_size, opacity: 1.0 }, "Best Trades");
            key(m, Mark::Fill { role: c.quiet_ink, radius: c.simulator_key_size, opacity: 1.0 }, "Others");
            key(m, Mark::Plate { fill: None, line: Some((c.overlay_ink, 1.0)), width: c.focus_stroke, radius: c.simulator_key_size }, YOURS);
            m.filler();
        });
        parts::quiet(m, "Enemy Production Lost");
        let room = (width - c.settings_row_pad_x - c.settings_row_pad_x - axis).max(0.0);
        let steps = || (0..=wording::AXIS_STEPS).map(|step| f64::from(step) / f64::from(wording::AXIS_STEPS));
        m.boxed(Style { align_items: AlignItems::FLEX_START, ..build::row(0.0) }, |m| {
            m.boxed(Style { size: build::sq(axis, height), flex_shrink: 0.0, ..Default::default() }, |m| {
                for share in steps() {
                    let y = (1.0 - share as f32) * (height - label);
                    let style = Style { position: Position::Absolute, inset: taffy::Rect { left: length(0.0), right: auto(), top: length(y), bottom: auto() }, size: build::sq(axis - m.kit.space(SpaceRole::Md), label), justify_content: JustifyContent::FLEX_END, ..build::row(0.0) };
                    m.boxed(style, |m| parts::quiet(m, &wording::amount(up * share)));
                }
            });
            m.boxed(build::column(m.kit.space(SpaceRole::Xs)), |m| {
                m.boxed(Style { size: build::sq(room, height), flex_shrink: 0.0, ..Default::default() }, |m| {
                    for share in steps() {
                        let at = share as f32;
                        let line = |left, top, w, h| Style { position: Position::Absolute, inset: taffy::Rect { left: length(left), right: auto(), top: length(top), bottom: auto() }, size: build::sq(w, h), ..Default::default() };
                        let hair = m.kit.hairline();
                        m.add(line(0.0, at * (height - hair), room, hair), Mark::Fill { role: c.divider_line, radius: 0.0, opacity: 1.0 });
                        m.add(line(at * (room - hair), 0.0, hair, height), Mark::Fill { role: c.divider_line, radius: 0.0, opacity: 1.0 });
                    }
                    let dot = |m: &mut Menu<'_>, lost: f64, enemy: f64, size: f32, kind: Mark| {
                        let x = (lost / across).min(1.0) as f32 * (room - size);
                        let y = (1.0 - (enemy / up) as f32) * (height - size);
                        m.add(Style { position: Position::Absolute, inset: taffy::Rect { left: length(x), right: auto(), top: length(y), bottom: auto() }, size: build::sq(size, size), ..Default::default() }, kind);
                    };
                    for point in progress.points.iter().filter(|point| !point.best) {
                        dot(m, point.lost, point.enemy_lost, c.simulator_dot_size, Mark::Fill { role: c.quiet_ink, radius: c.simulator_dot_size, opacity: point.win.clamp(f64::from(c.disabled_opacity), 1.0) as f32 });
                    }
                    for point in progress.points.iter().filter(|point| point.best) {
                        dot(m, point.lost, point.enemy_lost, c.simulator_key_size, Mark::Fill { role: c.simulator_own_mark, radius: c.simulator_key_size, opacity: 1.0 });
                    }
                    if let Some(yours) = yours {
                        dot(m, yours.lost, yours.enemy_lost, c.simulator_mark_size, Mark::Plate { fill: None, line: Some((c.overlay_ink, 1.0)), width: c.focus_stroke, radius: c.simulator_mark_size });
                    }
                });
                m.row(0.0, |m| {
                    for (step, share) in steps().enumerate() {
                        if step > 0 {
                            m.filler();
                        }
                        let beyond = if share >= 1.0 && worst > across { "+" } else { "" };
                        parts::quiet(m, &format!("{}{beyond}", wording::amount(across * share)));
                    }
                });
            });
        });
        m.boxed(Style { justify_content: JustifyContent::CENTER, ..build::row(0.0) }, |m| parts::quiet(m, "Your Production Lost"));
    });
}

fn fleet(m: &mut Menu<'_>, desk: &mut Desk<'_>, request: &naval_setup::search::Request, (at, found): (usize, &Found), progress: &Progress) {
    let goal = request.goal;
    let c = m.kit.c;
    let id = Id::new(("simulator found", at));
    let yours = progress.yours;
    let mut used = false;
    parts::widget(m, Icon::Medal, &format!("Fleet {} · {}", at + 1, goal.figure(&found.score)), |m| {
        if let Some(yours) = yours {
            parts::quiet(m, &format!("{YOURS} {}", goal.figure(&yours)));
        }
        used = m.button_as(id.with("use"), if at == 0 { Kind::Primary } else { Kind::Secondary }, Size::Small, None, &format!("{USE_FLEET} {}", at + 1), true).clicked();
    }, |m| {
        parts::padded(m, |m| {
            composition(m, desk, &found.side);
            let figures = [
                ("Win Chance", wording::percent(found.score.win)),
                ("Production", wording::amount(found.score.cost)),
                ("Production Lost", wording::amount(found.score.lost)),
                ("Enemy Production Lost", wording::amount(found.score.enemy_lost)),
                ("Navy Experience", wording::fixed(found.experience)),
            ];
            let wrap = Style { flex_wrap: FlexWrap::Wrap, gap: taffy::Size { width: length(m.kit.space(SpaceRole::Xxl)), height: length(m.kit.menu.gap) }, ..build::row(0.0) };
            m.boxed(wrap, |m| {
                for (label, value) in figures {
                    m.boxed(build::column(0.0), |m| {
                        parts::quiet(m, label);
                        m.text(&value, TypeRole::DataStrong, c.overlay_ink);
                    });
                }
            });
            for (name, score) in found.against.iter().filter(|_| found.against.len() > 1) {
                m.row(c.simulator_gap, |m| {
                    parts::quiet_label(m, name);
                    m.text(&goal.figure(score), TypeRole::Data, c.overlay_ink);
                    parts::cell(m, c.simulator_field_width, &wording::percent(score.win), TypeRole::Data, c.quiet_ink);
                });
            }
            let open_id = id.with("changes");
            let ctx = m.ctx();
            let open = ctx.data(|data| data.get_temp::<bool>(open_id)).unwrap_or(at == 0);
            m.row(0.0, |m| {
                if m.disclosure_button(open_id.with("button"), &format!("{} Changes From Yours", found.changes.len()), open).clicked() {
                    ctx.data_mut(|data| data.insert_temp(open_id, !open));
                }
            });
            if open {
                for change in &found.changes {
                    m.row(c.simulator_gap, |m| {
                        m.boxed(build::grow(build::row(0.0)), |m| m.label(&change.what, TypeRole::Body, c.overlay_ink, false));
                        m.boxed(Style { justify_content: JustifyContent::FLEX_END, ..build::grow(build::row(0.0)) }, |m| parts::quiet(m, &change.before));
                        m.icon(Icon::ChevronRight, c.nav_chevron_size, c.quiet_ink, false);
                        m.boxed(build::grow(build::row(0.0)), |m| m.label(&change.after, TypeRole::BodyStrong, c.overlay_ink, false));
                    });
                }
            }
        });
    });
    if used {
        desk.send(SimulatorEvent::UseFound(at));
    }
}

fn composition(m: &mut Menu<'_>, desk: &Desk<'_>, side: &naval_setup::setup::Side) {
    let c = m.kit.c;
    let mut held: Vec<(&str, Option<&str>, u32)> = Vec::new();
    for nation in &side.nations {
        for group in nation.forces.iter().flat_map(|force| &force.ships).filter(|group| group.count > 0) {
            let Some(design) = nation.designs.get(group.design) else { continue };
            match held.iter_mut().find(|(name, ..)| *name == design.name) {
                Some((.., count)) => *count += group.count,
                None => held.push((&design.name, desk.catalogue.hull(&design.hull).and_then(|hull| hull.item.icon.as_deref()), group.count)),
            }
        }
    }
    parts::wrapped(m, m.kit.space(SpaceRole::Xl), |m| {
        for (name, icon, count) in held {
            m.boxed(Style { flex_shrink: 0.0, ..build::row(m.kit.menu.gap) }, |m| {
                parts::picture(m, icon, name, c.simulator_small_ship_width, c.simulator_small_ship_height);
                m.text(&wording::count(count), TypeRole::DataStrong, c.overlay_ink);
                parts::quiet(m, name);
            });
        }
    });
}
