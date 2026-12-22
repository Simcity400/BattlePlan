use app_state::simulator::{Compared, SimulatorEvent};
use egui::Id;
use naval_setup::wording;
use scene_style::TypeRole;
use taffy::prelude::*;

use super::{Desk, parts};
use crate::components::{Availability, Kind, Size};
use crate::icons::Icon;
use crate::menu::{Menu, build};

pub const NOTHING: &str = "Add battles here from the Battle tab to see them side by side. Change something, add it again, and only the differences are listed.";
pub const OPEN_THIS: &str = "Open";
pub const ALIKE: &str = "These battles are set up the same way.";

pub fn tab(m: &mut Menu<'_>, desk: &mut Desk<'_>, size: egui::Vec2) {
    let c = m.kit.c;
    let compared = desk.sim.compared();
    parts::railed_column(m, Id::new("simulator compare"), size.x, size.y, |m| {
        parts::card(m, |m| {
            parts::head(m, "Battles Side By Side", |m| {
                let ready = desk.sim.run().report.is_some() && !desk.sim.stale() && !desk.sim.running();
                if m.button_as(Id::new("simulator compare add"), Kind::Primary, Size::Small, Some(Icon::Plus), "Add This Battle", ready).clicked() {
                    desk.send(SimulatorEvent::Compare);
                }
            });
            if compared.is_empty() {
                crate::settings_page::hairline(m, true);
                parts::empty(m, NOTHING);
                return;
            }
            let label = c.simulator_list_width;
            let column = share(m, size.x, compared.len());
            row(m, "", label, |m| {
                for (at, held) in compared.iter().enumerate() {
                    m.boxed(Style { size: taffy::Size { width: length(column), height: auto() }, flex_shrink: 1.0, ..build::row(m.kit.menu.gap) }, |m| {
                        m.label(&held.name, c.heading_font, c.overlay_ink, false);
                        if m.button_as(Id::new(("simulator compare open", at)), Kind::Quiet, Size::Small, None, OPEN_THIS, true).clicked() {
                            desk.send(SimulatorEvent::UseCompared(at));
                        }
                        if m.icon_button(Id::new(("simulator compare remove", at)), Icon::Close, &format!("Remove {}", held.name), false, Availability::Open).clicked() {
                            desk.send(SimulatorEvent::Uncompare(at));
                        }
                    });
                }
            });
            for (name, values) in figures(desk, compared) {
                let best = values.iter().map(|(_, rank)| *rank).fold(f64::MIN, f64::max);
                let differ = values.iter().any(|(_, rank)| (rank - best).abs() > f64::EPSILON);
                row(m, &name, label, |m| {
                    for (text, rank) in &values {
                        let top = differ && (rank - best).abs() <= f64::EPSILON;
                        m.boxed(Style { size: taffy::Size { width: length(column), height: auto() }, flex_shrink: 1.0, ..build::row(0.0) }, |m| {
                            m.text(text, if top { TypeRole::DataStrong } else { TypeRole::Data }, if top { c.positive_ink } else { c.overlay_ink });
                        });
                    }
                });
            }
        });
        if compared.len() > 1 {
            m.space(c.simulator_gap);
            differences(m, desk, compared, size.x);
        }
    });
}

fn share(m: &Menu<'_>, width: f32, count: usize) -> f32 {
    let c = m.kit.c;
    ((width - c.settings_row_pad_x - c.settings_row_pad_x - c.simulator_list_width) / count as f32 - c.simulator_gap).max(0.0)
}

fn row(m: &mut Menu<'_>, name: &str, label: f32, add: impl FnOnce(&mut Menu<'_>)) {
    let c = m.kit.c;
    crate::settings_page::hairline(m, true);
    let style = Style { min_size: taffy::Size { width: auto(), height: length(c.simulator_editor_row_height) }, padding: build::pad(c.settings_row_pad_x, 0.0), ..build::row(c.simulator_gap) };
    m.boxed(style, |m| {
        m.boxed(Style { size: taffy::Size { width: length(label), height: auto() }, flex_shrink: 0.0, ..build::row(0.0) }, |m| parts::quiet_label(m, name));
        add(m);
    });
}

type Values = Vec<(String, f64)>;

fn figures(desk: &Desk<'_>, compared: &[Compared]) -> Vec<(String, Values)> {
    let each = |value: &dyn Fn(&Compared) -> (String, f64)| compared.iter().map(value).collect::<Values>();
    let named = |held: &Compared, side: usize| wording::side_name(&held.setup.sides[side], Some(desk.catalogue));
    let mut out = vec![
        ("Fleets".to_owned(), each(&|held| (format!("{} / {}", named(held, 0), named(held, 1)), 0.0))),
        ("Your Win Chance".to_owned(), each(&|held| (wording::percent(held.report.wins[0]), held.report.wins[0]))),
        ("Your Production Lost".to_owned(), each(&|held| (wording::amount(held.report.sides[0].mean_lost), -held.report.sides[0].mean_lost))),
        ("Enemy Production Lost".to_owned(), each(&|held| (wording::amount(held.report.sides[1].mean_lost), held.report.sides[1].mean_lost))),
        ("Production Trade".to_owned(), each(&|held| (wording::trade(held.report.trade(0)), held.report.trade(0).unwrap_or(f64::MAX)))),
        ("Your Ships Sunk".to_owned(), each(&|held| (wording::number(held.report.sides[0].mean_sunk, 1), -held.report.sides[0].mean_sunk))),
        ("Enemy Ships Sunk".to_owned(), each(&|held| (wording::number(held.report.sides[1].mean_sunk, 1), held.report.sides[1].mean_sunk))),
    ];
    if compared.iter().any(|held| held.report.sides.iter().any(|side| side.mean_planes_lost > 0.0)) {
        out.push(("Your Planes Lost".to_owned(), each(&|held| (wording::number(held.report.sides[0].mean_planes_lost, 1), -held.report.sides[0].mean_planes_lost))));
    }
    out.push(("Your Production".to_owned(), each(&|held| (wording::amount(held.report.sides[0].cost), 0.0))));
    out.push(("Battle Length".to_owned(), each(&|held| (wording::lasting(held.report.mean_hours), 0.0))));
    out
}

fn differences(m: &mut Menu<'_>, desk: &Desk<'_>, compared: &[Compared], width: f32) {
    let c = m.kit.c;
    let setups: Vec<&naval_setup::setup::Setup> = compared.iter().map(|held| &*held.setup).collect();
    let rows = naval_setup::compare::differences(&setups, desk.catalogue);
    parts::card(m, |m| {
        parts::head(m, "What Is Different", |_| {});
        if rows.is_empty() {
            crate::settings_page::hairline(m, true);
            parts::empty(m, ALIKE);
            return;
        }
        let label = c.simulator_list_width;
        let column = share(m, width, compared.len());
        for (name, values) in rows {
            row(m, &name, label, |m| {
                for value in values {
                    m.boxed(Style { size: taffy::Size { width: length(column), height: auto() }, flex_shrink: 1.0, ..build::row(0.0) }, |m| m.label(&value, TypeRole::Body, c.overlay_ink, false));
                }
            });
        }
    });
}
