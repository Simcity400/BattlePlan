use app_state::session::{Notice, Recording};
use scene_style::TypeRole;
use taffy::prelude::*;
use widget_core::date::format_date_time;

use crate::icons::Icon;
use crate::menu::{Kind, Menu, build};
use crate::missing::RECORDING_GAP;
use crate::settings_page::{Height, HISTORY_SHOWN, lined, settings_row};
use widget_core::format::counted;

pub const COMPLETE: &str = "Complete";
pub const DAMAGED: &str = "Damaged";
pub const STOPPED_EARLY: &str = "Stopped Early";
pub(crate) const DAMAGED_ROW: &str = "Damaged Or Modified";
pub const COVERAGE: &str = "Coverage";
pub(crate) const RECORDED_THROUGHOUT: &str = "Recorded Throughout";
pub(crate) const NO_RECORDED_GAPS: &str = "No Recorded Gaps";
pub(crate) const NO_RECORDED_TIME: &str = "No Recorded Time";
pub(crate) const GAME_VERSION: &str = "Game Version";
pub(crate) const EVENTS_INCOMPLETE: &str = "Events Incomplete";
pub(crate) const EVENT_LOSSES: &str = "Event Losses";
pub(crate) const GAME_VERSION_NOTES: &str = "Game Version Notes";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Coverage {
    pub branch: u64,
    pub title: String,
    pub summary: String,
    pub gaps: Vec<String>,
    pub shown: bool,
}

fn damaged(recording: &Recording) -> Option<&str> {
    recording.notices.iter().find_map(|notice| match notice {
        Notice::Damaged { detail, .. } => Some(detail.as_str()),
        _ => None,
    })
}

fn partial(recording: &Recording) -> Option<&str> {
    recording.notices.iter().find_map(|notice| match notice {
        Notice::Partial { detail } => Some(detail.as_str()),
        _ => None,
    })
}

fn build(recording: &Recording) -> Option<&str> {
    recording.notices.iter().find_map(|notice| match notice {
        Notice::UnrecognisedBuild { version } => Some(version.as_str()),
        _ => None,
    })
}

pub fn losses(recording: &Recording) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for notice in &recording.notices {
        if let Notice::EventLoss { after, hour } = notice {
            let line = format!("{} – {}", format_date_time(*after), format_date_time(*hour));
            if !out.contains(&line) {
                out.push(line);
            }
        }
    }
    out
}

pub(crate) fn build_notes(recording: &Recording) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    for notice in &recording.notices {
        if let Notice::UnrecognisedBuild { version } = notice
            && !out.contains(&version.as_str())
        {
            out.push(version);
        }
    }
    out
}

fn list(m: &mut Menu<'_>, label: &str, items: &[impl AsRef<str>]) {
    let c = m.kit.c;
    let id = egui::Id::new(("diagnostics list", label.to_owned()));
    m.named(id, egui::accesskit::Role::List, label, |m| {
        m.column(0.0, |m| {
            for line in items {
                m.said(line.as_ref(), TypeRole::Label, c.quiet_ink, egui::accesskit::Role::ListItem);
            }
        });
    });
}

pub use widget_core::date::missing_time;

pub fn status(recording: &Recording) -> String {
    let gaps: usize = recording.branches.iter().map(|branch| branch.gaps.len()).sum();
    if damaged(recording).is_some() {
        DAMAGED.to_owned()
    } else if partial(recording).is_some() {
        STOPPED_EARLY.to_owned()
    } else if gaps > 0 {
        counted(gaps, "gap", "gaps")
    } else if !losses(recording).is_empty() {
        EVENTS_INCOMPLETE.to_owned()
    } else {
        COMPLETE.to_owned()
    }
}

pub fn span(recording: &Recording) -> String {
    let first = recording.branches.iter().map(|branch| branch.extent.first).min();
    let last = recording.branches.iter().map(|branch| branch.extent.last).max();
    match first.zip(last) {
        Some((first, last)) => format!("{} – {}", format_date_time(first), format_date_time(last)),
        None => NO_RECORDED_TIME.to_owned(),
    }
}

pub fn coverage(recording: &Recording, shown: u64) -> Vec<Coverage> {
    let labels = crate::chrome::history_labels(&recording.branches);
    let several = recording.branches.len() > 1;
    let damaged = damaged(recording).is_some();
    recording
        .branches
        .iter()
        .map(|branch| {
            let missing: i64 = branch.gaps.iter().map(|gap| i64::from(gap.last) - i64::from(gap.first) + 1).sum();
            let mut summary = if !branch.gaps.is_empty() {
                format!("{} missing in {}", missing_time(missing), counted(branch.gaps.len(), "gap", "gaps"))
            } else if damaged {
                NO_RECORDED_GAPS.to_owned()
            } else {
                RECORDED_THROUGHOUT.to_owned()
            };
            if several {
                summary.push_str(&format!(" · from {}", format_date_time(branch.extent.first)));
            }
            Coverage {
                branch: branch.id,
                title: if several { labels.get(&branch.id).cloned().unwrap_or_else(|| branch.id.to_string()) } else { COVERAGE.to_owned() },
                summary,
                gaps: branch.gaps.iter().map(|gap| format!("{RECORDING_GAP} · {}–{}", format_date_time(gap.first), format_date_time(gap.last))).collect(),
                shown: branch.id == shown,
            }
        })
        .collect()
}

pub fn notes(recording: &Recording) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    if let Some(detail) = damaged(recording) {
        out.push((DAMAGED_ROW, detail.to_owned()));
    }
    if let Some(detail) = partial(recording) {
        out.push((STOPPED_EARLY, detail.to_owned()));
    }
    if let Some(version) = build(recording) {
        out.push((GAME_VERSION, format!("The game version {version} is new to this release of BattlePlan, so some details may be missing.")));
    }
    let lost = losses(recording);
    if !lost.is_empty() {
        out.push((EVENT_LOSSES, counted(lost.len(), "interval", "intervals")));
    }
    out
}

fn tag(m: &mut Menu<'_>, text: &str, good: bool) {
    let c = m.kit.c;
    let (ink, icon) = if good { (c.positive_ink, Icon::Check) } else { (c.warning_ink, Icon::Alert) };
    let radius = m.kit.tokens.radius.get(c.chip_radius);
    let button = m.kit.button(crate::components::Size::Small);
    let style = Style { size: taffy::Size { width: auto(), height: length(button.height) }, padding: build::pad(button.pad_x, 0.0), flex_shrink: 0.0, ..build::centred(build::row(c.edit_button_gap)) };
    let at = m.add(style, Kind::Fill { role: ink, radius, opacity: c.notice_opacity });
    m.inside(at, |m| {
        m.icon(icon, c.popover_small_icon_size, ink, false);
        m.text(text, TypeRole::Label, ink);
    });
}

pub fn rows(m: &mut Menu<'_>, recording: &Recording, shown: u64) {
    let c = m.kit.c;
    let title = recording.path.file_stem().map_or_else(|| recording.name.clone(), |stem| stem.to_string_lossy().into_owned());
    let status = status(recording);
    settings_row(m, "diagnostics.recording", true, Height::Row, |m| {
        m.row(m.kit.menu.gap, |m| {
            m.boxed(Style { min_size: taffy::Size { width: length(0.0), height: auto() }, ..build::grow(build::column(m.kit.menu.compact_pad)) }, |m| {
                m.label(&title, TypeRole::BodyStrong, c.overlay_ink, false);
                m.label(&span(recording), TypeRole::Label, c.quiet_ink, false);
            });
            tag(m, &status, status == COMPLETE);
        });
    });
    let (builds, lost) = (build_notes(recording), losses(recording));
    for (label, detail) in notes(recording) {
        settings_row(m, "diagnostics.recording_note", false, Height::Row, |m| {
            m.labelled(label, |m| {
                m.boxed(Style { max_size: taffy::Size { width: length(c.settings_hint_max_width), height: auto() }, min_size: taffy::Size { width: length(0.0), height: auto() }, flex_shrink: 1.0, ..build::column(0.0) }, |m| m.wrapped(&detail, TypeRole::Body, c.quiet_ink));
            });
            match label {
                GAME_VERSION if builds.len() > 1 => list(m, GAME_VERSION_NOTES, &builds),
                EVENT_LOSSES => list(m, EVENT_LOSSES, &lost),
                _ => {}
            }
        });
    }
    let histories = coverage(recording, shown);
    let labels = crate::chrome::history_labels(&recording.branches);
    if let Some(at) = histories.iter().position(|history| history.shown) {
        let name = labels.get(&shown).cloned().unwrap_or_else(|| histories[at].title.clone());
        lined(m, "diagnostics.history", false, Height::Row, HISTORY_SHOWN, |m| m.text(&format!("{name} · {} Of {}", at + 1, histories.len()), TypeRole::Body, c.quiet_ink));
        let history = &histories[at];
        if !history.gaps.is_empty() {
            settings_row(m, "diagnostics.coverage", false, Height::Row, |m| {
                m.labelled(COVERAGE, |m| m.text(&history.summary, TypeRole::Body, c.quiet_ink));
                list(m, crate::chrome::RECORDING_GAPS, &history.gaps);
            });
        }
    }
}
