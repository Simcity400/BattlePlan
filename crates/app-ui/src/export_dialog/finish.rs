use app_state::export::{ExportEvent, Exporting, Job, Output};
use egui::{Id, Vec2};
use scene_style::TypeRole;
use taffy::prelude::*;

use super::{Form, clock, export, group, hair, row};
use crate::chrome::Act;
use crate::components::{Kind as ButtonKind, Size as ButtonSize, Status, StatusTone};
use crate::icons::Icon;
use crate::menu::build::{self, Menu};

pub const EXPORTING_TITLE: &str = "Exporting";
pub const EXPORTED: &str = "Exported";
pub const FAILED: &str = "Export Failed";
pub const CANCELLED: &str = "Export Cancelled";
pub const OPEN: &str = "Open";
pub const COPY_FILE: &str = "Copy File";
pub const SHOW_IN_FOLDER: &str = "Show In Folder";
pub const FILE: &str = "File";
pub const FILE_SIZE: &str = "File Size";
pub const FRAME: &str = "Frame Size";
pub const LENGTH: &str = "Length";
pub const FORMAT: &str = "Format";
pub const DATES: &str = "Dates";
pub const WITH_WARNINGS: &str = "Exported With Warnings";
pub const NOT_SAVED: &str = "No file was saved. Details says why. Your settings are kept, so you can change them or try again.";
pub const PART_KEPT: &str = "The export stopped early. You can save the part that finished, change the settings or try again.";
pub const STOPPED: &str = "No file was saved. Your settings are kept.";
pub const COPIED_TIP: &str = "Paste it into Discord, a folder or an email";

fn format(job: &Job) -> &'static str {
    match job.config.output {
        Output::Video => "MP4 Video",
        Output::Loop(kind) => kind.label(),
        Output::Picture => "PNG Picture",
    }
}

fn fact(m: &mut Menu<'_>, first: &mut bool, label: &str, value: &str) {
    if !std::mem::take(first) {
        hair(m, true);
    }
    let c = m.kit.c;
    row(m, label, |m| {
        let end = Style { justify_content: JustifyContent::FLEX_END, ..build::grow(build::row(0.0)) };
        m.boxed(end, |m| m.lines(value, TypeRole::BodyStrong, c.overlay_ink, 1));
    });
}

pub(super) fn pane(m: &mut Menu<'_>, f: &Form<'_>, room: Vec2, acts: &mut Vec<Act>) -> super::editor::Scene {
    let c = m.kit.c;
    let state = f.app.export().state();
    let picture = Vec2::new((room.x - c.export_result_width - c.control_stroke).max(1.0), room.y);
    m.boxed(Style { size: Size { width: auto(), height: length(room.y) }, align_items: AlignItems::STRETCH, ..build::row(0.0) }, |m| {
        let pads = Vec2::splat(c.export_preview_pad + c.export_preview_pad);
        let scene = super::editor::still(m, f, picture - pads);
        hair(m, false);
        let card = Style { size: Size { width: length(c.export_result_width), height: auto() }, flex_shrink: 0.0, padding: build::pad(c.export_preview_pad, c.export_preview_pad), justify_content: JustifyContent::CENTER, ..build::column(c.export_group_gap) };
        m.boxed(card, |m| {
            let (title, icon) = match state {
                Exporting::Done { .. } => (EXPORTED, Some((Icon::Check, c.positive_ink))),
                Exporting::Failed { .. } => (FAILED, Some((Icon::Alert, c.negative_ink))),
                Exporting::Cancelled { .. } => (CANCELLED, None),
                _ => (EXPORTING_TITLE, None),
            };
            m.boxed(Style { align_items: AlignItems::CENTER, ..build::row(c.popover_gap) }, |m| {
                match icon {
                    Some((icon, ink)) => m.icon(icon, m.kit.menu.icon, ink, false),
                    None if f.app.export().running() => super::editor::spinner(m),
                    None => {}
                }
                m.text(title, c.heading_font, c.overlay_ink);
            });
            facts(m, f, state);
            match state {
                Exporting::Done { warnings, .. } => done(m, warnings, acts),
                Exporting::Failed { partial: Some(_), .. } => m.wrapped(PART_KEPT, TypeRole::Body, c.overlay_quiet_ink),
                Exporting::Failed { .. } => m.wrapped(NOT_SAVED, TypeRole::Body, c.overlay_quiet_ink),
                Exporting::Cancelled { .. } => m.wrapped(STOPPED, TypeRole::Body, c.overlay_quiet_ink),
                _ => {}
            }
        });
        scene
    })
}

fn facts(m: &mut Menu<'_>, f: &Form<'_>, state: &Exporting) {
    let job = f.job;
    group(m, None, |m| {
        let mut first = true;
        if let Exporting::Done { output, bytes, .. } = state {
            if let Some(name) = output.file_name() {
                fact(m, &mut first, FILE, &name.to_string_lossy());
            }
            if let Some(bytes) = bytes {
                fact(m, &mut first, FILE_SIZE, &app_state::export::megabytes_estimate(*bytes as f64 / video_export::size_plan::MB));
            }
        }
        fact(m, &mut first, FORMAT, format(job));
        let [width, height] = match state {
            Exporting::Done { size: Some(size), .. } => *size,
            _ => job.size(),
        };
        fact(m, &mut first, FRAME, &format!("{width} × {height}"));
        if job.config.output.moving() {
            if let Some((_, seconds)) = f.shown.counts {
                fact(m, &mut first, LENGTH, &clock(seconds));
            }
            fact(m, &mut first, DATES, &widget_core::date::format_date_range(job.config.from, job.config.to));
        } else {
            fact(m, &mut first, DATES, &widget_core::date::format_date_time(job.config.first_hour()));
        }
    });
}

fn done(m: &mut Menu<'_>, warnings: &[String], acts: &mut Vec<Act>) {
    let c = m.kit.c;
    m.boxed(Style { flex_wrap: FlexWrap::Wrap, ..build::row(c.button_gap) }, |m| {
        if m.button_as(Id::new("export open"), ButtonKind::Primary, ButtonSize::Regular, None, OPEN, true).clicked() {
            acts.push(export(ExportEvent::OpenFile));
        }
        let copy = m.button_as(Id::new("export copy"), ButtonKind::Secondary, ButtonSize::Regular, Some(Icon::Copy), COPY_FILE, true);
        let copy = crate::components::on_hover_tooltip(copy, &m.kit, COPIED_TIP, false);
        if copy.clicked() {
            acts.push(export(ExportEvent::CopyFile));
        }
        if m.button_as(Id::new("export reveal"), ButtonKind::Secondary, ButtonSize::Regular, Some(Icon::Folder), SHOW_IN_FOLDER, true).clicked() {
            acts.push(export(ExportEvent::Reveal));
        }
    });
    if warnings.is_empty() {
        return;
    }
    let count = warnings.len().to_string();
    let technical = warnings.join("\n");
    let shown = Status::new(StatusTone::Warning, WITH_WARNINGS).quantity(&count).details(&technical);
    let press = m.status(Id::new("export warnings"), &shown);
    acts.extend(crate::components::status_act(press, &shown, || None));
}
