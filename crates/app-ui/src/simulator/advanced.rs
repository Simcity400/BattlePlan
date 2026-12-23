use egui::Id;
use naval_setup::report::{ClassReport, Report, Setting, Term};
use naval_setup::setup::{Edit, Reach};
use naval_setup::wording;
use scene_style::{SpaceRole, TypeRole};
use taffy::prelude::*;

use super::{Desk, parts};
use crate::components::{Availability, Kind, Size};
use crate::icons::Icon;
use crate::menu::build::{FieldExtras, Segments};
use crate::menu::{Menu, build};

pub(crate) const RESET_ALL: &str = "Reset All";
pub const RESET: &str = "Reset";
pub(crate) const NO_MATCH: &str = "No matching numbers.";
pub(crate) const NOT_FOUGHT: &str = "Run a battle first. Every number it used appears here.";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shown {
    Ships,
    Settings,
}

pub fn tab(m: &mut Menu<'_>, desk: &mut Desk<'_>, size: egui::Vec2) {
    let c = m.kit.c;
    let id = Id::new("simulator advanced");
    let ctx = m.ctx();
    let Some(report) = desk.report() else {
        parts::card(m, |m| parts::nothing(m, Icon::Sliders, "Every Number", NOT_FOUGHT, size.y, |_| {}));
        return;
    };
    let shown = ctx.data(|data| data.get_temp::<Shown>(id)).unwrap_or(Shown::Ships);
    let mut wanted = String::new();
    parts::card(m, |m| {
        parts::padded(m, |m| {
            m.row(c.button_gap, |m| {
                let selected = usize::from(shown == Shown::Settings);
                if let Some(at) = parts::segments(m, id.with("kind"), &Segments::new("Numbers", &["Ships", "Game Settings"], Some(selected))) {
                    ctx.data_mut(|data| data.insert_temp(id, if at == 0 { Shown::Ships } else { Shown::Settings }));
                }
                m.boxed(build::grow(build::column(0.0)), |m| wanted = parts::searched(m, id.with("find"), "Search Numbers"));
                let changed = desk.setup.edits.len();
                parts::quiet(m, &format!("{changed} {}", if changed == 1 { "value changed" } else { "values changed" }));
                if m.button_as(id.with("reset"), Kind::Quiet, Size::Small, Some(Icon::Undo), RESET_ALL, changed > 0).clicked() {
                    desk.change(None, |setup| setup.edits.clear());
                }
            });
        });
    });
    m.space(c.simulator_gap);
    let above = c.simulator_head_height + c.simulator_gap + c.simulator_gap;
    let height = (size.y - above).max(0.0);
    match shown {
        Shown::Ships => ships(m, desk, report, &wanted, size.x, height),
        Shown::Settings => settings(m, desk, report, &wanted, egui::vec2(size.x, height)),
    }
}

fn matches(desk: &Desk<'_>, key: &str, wanted: &str) -> bool {
    wanted.is_empty() || key.to_lowercase().contains(wanted) || desk.catalogue.label(key).to_lowercase().contains(wanted)
}

fn ships(m: &mut Menu<'_>, desk: &mut Desk<'_>, report: &Report, wanted: &str, width: f32, height: f32) {
    let c = m.kit.c;
    let id = Id::new("simulator advanced class");
    let ctx = m.ctx();
    let classes: Vec<(usize, usize)> = (0..2).flat_map(|side| (0..report.sides[side].classes.len()).map(move |at| (side, at))).collect();
    let chosen = ctx.data(|data| data.get_temp::<(usize, usize)>(id)).filter(|held| classes.contains(held)).or_else(|| classes.first().copied());
    let Some((side, at)) = chosen else {
        parts::card(m, |m| parts::empty(m, NOT_FOUGHT));
        return;
    };
    parts::columns(m, |m| {
        parts::railed_column(m, id.with("list"), c.simulator_list_width, height, |m| {
            parts::card(m, |m| {
                for held in classes {
                    let class = &report.sides[held.0].classes[held.1];
                    let current = held == (side, at);
                    let style = Style { min_size: taffy::Size { width: auto(), height: length(c.simulator_row_height) }, padding: build::pad(c.settings_row_pad_x, 0.0), ..build::row(m.kit.menu.gap) };
                    let response = m.nav_row(id.with(held), current, Availability::Open, style, |m| {
                        parts::dot(m, held.0);
                        parts::picture(m, super::board::hull_icon(desk, held.0, class), &class.name, c.simulator_small_ship_width, c.simulator_small_ship_height);
                        m.boxed(build::grow(build::column(0.0)), |m| {
                            m.label(&class.name, if current { TypeRole::BodyStrong } else { TypeRole::Body }, c.overlay_ink, false);
                            parts::quiet_label(m, &desk.names[held.0]);
                        });
                    });
                    chrome_controls::access::choice(&response, &class.name, current, Availability::Open);
                    if response.clicked() {
                        ctx.data_mut(|data| data.insert_temp(id, held));
                    }
                }
            });
        });
        let room = (width - c.simulator_list_width - parts::between(m) - parts::rail(m)).max(0.0);
        parts::railed_column(m, id.with(("values", side, at)), room, height, |m| class(m, desk, side, &report.sides[side].classes[at], wanted, room));
    });
}

fn class(m: &mut Menu<'_>, desk: &mut Desk<'_>, side: usize, held: &ClassReport, wanted: &str, width: f32) {
    let c = m.kit.c;
    let tag = desk.setup.sides[side].nations.get(held.nation).map_or_else(String::new, |nation| nation.tag.clone());
    let reach = Reach::Design(u8::from(side == 1), tag, held.name.clone());
    let lines: Vec<_> = held.stats.iter().filter(|line| matches(desk, &line.key, wanted)).collect();
    parts::widget(m, Icon::Ship, &format!("{} · Stats", held.name), |m| parts::quiet(m, "With design, research, doctrine and designer"), |m| {
        if lines.is_empty() {
            parts::empty(m, NO_MATCH);
            return;
        }
        parts::grid(m, width, c.simulator_choice_min_width, lines, |m, line| {
            let place = Edit::Stat { reach: reach.clone(), name: line.key.clone(), value: line.value };
            value(m, desk, desk.catalogue.label(&line.key), line.value, line.edited, &place, |value| Edit::Stat { reach: reach.clone(), name: line.key.clone(), value }, &[]);
        });
    });
    m.space(c.simulator_gap);
    let terms: Vec<_> = held.terms.iter().filter(|term| matches(desk, &term.key, wanted)).collect();
    parts::widget(m, Icon::Star, &format!("{} · Bonuses", held.name), |_| {}, |m| {
        if terms.is_empty() {
            parts::empty(m, NO_MATCH);
            return;
        }
        parts::grid(m, width, c.simulator_slot_min_width, terms, |m, term| {
            let place = Edit::Factor { reach: reach.clone(), name: term.key.clone(), value: term.value };
            let sources = sources(desk, term);
            value(m, desk, desk.catalogue.label(&term.key), term.value, term.edited, &place, |value| Edit::Factor { reach: reach.clone(), name: term.key.clone(), value }, &sources);
        });
    });
}

fn sources(desk: &Desk<'_>, term: &Term) -> Vec<(String, String)> {
    term.sources
        .iter()
        .map(|(origin, key, value)| (format!("{} · {}", origin.name(), desk.catalogue.named(key)), wording::signed(*value)))
        .collect()
}

#[expect(clippy::too_many_arguments, reason = "one number row: its name, value, state, edit and sources")]
fn value(m: &mut Menu<'_>, desk: &mut Desk<'_>, label: &str, value: i64, edited: bool, place: &Edit, edit: impl Fn(i64) -> Edit, sources: &[(String, String)]) {
    let c = m.kit.c;
    let id = Id::new(("simulator value", format!("{:?}", std::mem::discriminant(place)), label, match place {
        Edit::Setting { .. } => String::new(),
        Edit::Factor { reach, .. } | Edit::Stat { reach, .. } => format!("{reach:?}"),
    }));
    let style = Style { padding: build::pad(m.kit.space(SpaceRole::Md), m.kit.space(SpaceRole::Xs)), ..build::column(m.kit.menu.compact_pad) };
    m.boxed(style, |m| {
        m.row(c.button_gap, |m| {
            if m.edited_label(id.with("reset"), label, TypeRole::Body, c.overlay_ink, edited.then_some(RESET)) {
                desk.change(None, |setup| setup.unedit(place));
            }
            if let Some(to) = typed(m, id, label, value) {
                desk.change(None, |setup| setup.edit(edit(to)));
            }
        });
        for (name, value) in sources {
            m.row(c.button_gap, |m| {
                parts::quiet_label(m, name);
                m.text(value, TypeRole::LabelFigure, c.quiet_ink);
            });
        }
    });
}

pub fn typed(m: &mut Menu<'_>, id: Id, label: &str, value: i64) -> Option<i64> {
    let ctx = m.ctx();
    let field_id = id.with("field");
    let shown = wording::fixed(value);
    let mut text = ctx.data(|data| data.get_temp::<String>(field_id)).unwrap_or_else(|| shown.clone());
    let refused = wording::parsed(&text).is_none();
    let width = m.kit.c.simulator_field_width;
    let field = m.boxed(Style { size: taffy::Size { width: length(width), height: auto() }, flex_shrink: 0.0, ..build::row(0.0) }, |m| m.field_with(field_id.with("text"), &mut text, label, "", FieldExtras { icon: None, unit: None, refused }));
    if field.has_focus() {
        ctx.data_mut(|data| data.insert_temp(field_id, text.clone()));
    } else {
        ctx.data_mut(|data| data.remove::<String>(field_id));
    }
    let escaped = ctx.input(|input| input.key_pressed(egui::Key::Escape));
    if !field.lost_focus() || escaped || text == shown {
        return None;
    }
    wording::parsed(&text).filter(|to| *to != value)
}

fn settings(m: &mut Menu<'_>, desk: &mut Desk<'_>, report: &Report, wanted: &str, size: egui::Vec2) {
    let c = m.kit.c;
    let id = Id::new("simulator settings");
    let held: Vec<&Setting> = report.settings.iter().filter(|setting| wanted.is_empty() || setting.key.to_lowercase().contains(wanted) || wording::setting(&setting.key).to_lowercase().contains(wanted)).collect();
    let columns = parts::columns_of(size.x, c.simulator_pair_below, c.simulator_gap);
    parts::card(m, |m| {
        let row_height = c.simulator_row_height;
        m.list(id, held.len().div_ceil(columns), row_height, size.y, |m, row| {
            let style = Style { size: taffy::Size { width: auto(), height: length(row_height) }, padding: build::pad(c.settings_row_pad_x, 0.0), ..build::row(m.kit.space(SpaceRole::Xxl)) };
            m.boxed(style, |m| {
                for at in 0..columns {
                    m.boxed(build::grow(build::row(c.button_gap)), |m| {
                        if let Some(held) = held.get(row * columns + at) {
                            setting(m, desk, held, id);
                        }
                    });
                }
            });
        });
        if held.is_empty() {
            parts::empty(m, NO_MATCH);
        }
    });
}

fn setting(m: &mut Menu<'_>, desk: &mut Desk<'_>, held: &Setting, id: Id) {
    let c = m.kit.c;
    let edited = desk.setup.edits.iter().find_map(|edit| match edit {
        Edit::Setting { section, key, values } if *section == held.section && *key == held.key => Some(values.clone()),
        _ => None,
    });
    let values = edited.clone().unwrap_or_else(|| held.values.clone());
    let place = Edit::Setting { section: held.section.clone(), key: held.key.clone(), values: Vec::new() };
    if m.edited_label(id.with(("reset", held.key.as_str())), &wording::setting(&held.key), TypeRole::Body, c.overlay_ink, edited.is_some().then_some(RESET)) {
        desk.change(None, |setup| setup.unedit(&place));
    }
    for (at, value) in values.iter().enumerate() {
        if let Some(to) = typed(m, id.with((held.section.as_str(), held.key.as_str(), at)), &held.key, *value) {
            let mut values = values.clone();
            values[at] = to;
            desk.change(None, |setup| setup.edit(Edit::Setting { section: held.section.clone(), key: held.key.clone(), values }));
        }
    }
}
