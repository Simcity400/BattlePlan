use app_state::app::AppEvent;
use app_state::session::{CampaignEvent, Notice, Recording, Role};
use scene_style::TypeRole;
use widget_core::date::format_date_time;

use crate::chrome::Act;
use crate::components::{self as kit_ui, Kind, Kit, Size};
use crate::missing::RECORDING_GAP;

pub const COMPLETE: &str = "Complete";
pub const DAMAGED: &str = "Damaged";
pub const STOPPED_EARLY: &str = "Stopped early";
pub const DAMAGED_ROW: &str = "Damaged or modified";
pub const COVERAGE: &str = "Coverage";
pub const RECORDED_THROUGHOUT: &str = "Recorded throughout";
pub const NO_RECORDED_GAPS: &str = "No recorded gaps";
pub const NO_RECORDED_TIME: &str = "No recorded time";
pub const GAME_VERSION: &str = "Game Version";
pub const SHOWING: &str = "Showing";
pub const EVENTS_INCOMPLETE: &str = "Events Incomplete";
pub const EVENT_LOSSES: &str = "Event Losses";
pub const GAME_VERSION_NOTES: &str = "Game Version Notes";
pub const SHOW: &str = "Show";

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

pub fn build_notes(recording: &Recording) -> Vec<&str> {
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

fn list(ui: &mut egui::Ui, kit: &Kit, label: &str, items: &[impl AsRef<str>]) {
    let list = ui.vertical(|ui| {
        for line in items {
            let item = ui.label(kit.text(line.as_ref(), TypeRole::Label, kit.c.quiet_ink));
            ui.ctx().accesskit_node_builder(item.id, |node| node.set_role(egui::accesskit::Role::ListItem));
        }
    });
    ui.ctx().accesskit_node_builder(list.response.id, |node| {
        node.set_role(egui::accesskit::Role::List);
        node.set_label(label);
    });
}

fn counted(count: usize, one: &str, many: &str) -> String {
    if count == 1 { format!("1 {one}") } else { format!("{count} {many}") }
}

pub fn missing_time(hours: i64) -> String {
    if hours < 48 {
        if hours == 1 { "1 hour".to_owned() } else { format!("{hours} hours") }
    } else {
        format!("{} days", (hours + 12) / 24)
    }
}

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

pub fn rows(ui: &mut egui::Ui, kit: &Kit, (role, recording, shown): (Role, &Recording, u64), mut row: impl FnMut(&mut egui::Ui, &str, &mut dyn FnMut(&mut egui::Ui)), acts: &mut Vec<Act>) {
    let c = &kit.c;
    let title = recording.path.file_stem().map_or_else(|| recording.name.clone(), |stem| stem.to_string_lossy().into_owned());
    let folder = recording.path.parent().map(|folder| folder.display().to_string()).unwrap_or_default();
    let status = status(recording);
    row(ui, "diagnostics.recording", &mut |ui| {
        ui.horizontal(|ui| {
            crate::settings_page::row_label(ui, kit, &title, Some(&format!("{} · {folder}", span(recording))));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(kit.text(&status, TypeRole::Data, c.quiet_ink));
            });
        });
    });
    let (builds, lost) = (build_notes(recording), losses(recording));
    for (label, detail) in notes(recording) {
        row(ui, "diagnostics.recording_note", &mut |ui| {
            crate::settings_page::row_label(ui, kit, label, Some(&detail));
            match label {
                GAME_VERSION if builds.len() > 1 => list(ui, kit, GAME_VERSION_NOTES, &builds),
                EVENT_LOSSES => list(ui, kit, EVENT_LOSSES, &lost),
                _ => {}
            }
        });
    }
    for history in coverage(recording, shown) {
        row(ui, "diagnostics.coverage", &mut |ui| {
            ui.horizontal(|ui| {
                crate::settings_page::row_label(ui, kit, &history.title, Some(&history.summary));
                if recording.branches.len() > 1 {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if history.shown {
                            ui.label(kit.text(SHOWING, TypeRole::Label, c.quiet_ink));
                        } else {
                            let show = kit_ui::button(ui, kit, Kind::Quiet, Size::Small, SHOW);
                            show.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("{SHOW} {}", history.title)));
                            if show.clicked() {
                                acts.push(Act::app(AppEvent::Campaign(role, CampaignEvent::ChooseBranch(history.branch))));
                            }
                        }
                    });
                }
            });
            if !history.gaps.is_empty() {
                let list = ui.vertical(|ui| {
                    for gap in &history.gaps {
                        let item = ui.label(kit.text(gap, TypeRole::Label, c.quiet_ink));
                        ui.ctx().accesskit_node_builder(item.id, |node| node.set_role(egui::accesskit::Role::ListItem));
                    }
                });
                ui.ctx().accesskit_node_builder(list.response.id, |node| {
                    node.set_role(egui::accesskit::Role::List);
                    node.set_label(crate::chrome::RECORDING_GAPS);
                });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_state::session::{Branch, RecordingId};
    use playback_clock::Extent;

    fn branch(id: u64, main: bool, fork: Option<i32>, (first, last): (i32, i32), gaps: Vec<(i32, i32)>) -> Branch {
        Branch { id, extent: Extent { first, last }, gaps: gaps.into_iter().map(|(first, last)| Extent { first, last }).collect(), fork, joins: Vec::new(), main }
    }

    fn recording(branches: Vec<Branch>, notices: Vec<Notice>) -> Recording {
        Recording { id: RecordingId("a".into()), revision: "r".into(), path: "/recordings/north.battleplan".into(), name: "north".into(), player_slot: None, branches, notices }
    }

    #[test]
    fn recording_diagnostics_name_status_coverage_and_each_history_by_its_provenance() {
        let whole = recording(vec![branch(1, true, None, (0, 240), Vec::new())], Vec::new());
        assert_eq!(status(&whole), COMPLETE);
        assert_eq!(coverage(&whole, 1), [Coverage { branch: 1, title: COVERAGE.into(), summary: RECORDED_THROUGHOUT.into(), gaps: Vec::new(), shown: true }]);
        let gapped = recording(vec![branch(1, true, None, (0, 2400), vec![(10, 19), (100, 129)]), branch(2, false, Some(50), (50, 400), Vec::new())], Vec::new());
        assert_eq!(status(&gapped), "2 gaps");
        let histories = coverage(&gapped, 2);
        assert_eq!(histories.iter().map(|history| (history.title.as_str(), history.shown)).collect::<Vec<_>>(), [("Main History", false), (histories[1].title.as_str(), true)]);
        assert!(histories[1].title.starts_with("Left behind "), "a history left behind by a load is named by where it was left: {histories:?}");
        assert!(histories[0].summary.starts_with("40 hours missing in 2 gaps · from "), "{histories:?}");
        assert_eq!(histories[0].gaps.len(), 2);
        assert!(histories[0].gaps.iter().all(|gap| gap.starts_with(&format!("{RECORDING_GAP} · ")) && !gap.contains("because")), "a gap is named with its dates and no reason: {:?}", histories[0].gaps);
        let stopped = recording(vec![branch(1, true, None, (0, 24), Vec::new())], vec![Notice::Partial { detail: "The game closed".into() }, Notice::UnrecognisedBuild { version: "9.9".into() }]);
        assert_eq!(status(&stopped), STOPPED_EARLY);
        assert_eq!(notes(&stopped).iter().map(|(label, _)| *label).collect::<Vec<_>>(), [STOPPED_EARLY, GAME_VERSION]);
        let broken = recording(vec![branch(1, true, None, (0, 24), Vec::new())], vec![Notice::Damaged { parts: 2, detail: "2 parts unreadable".into() }]);
        assert_eq!((status(&broken).as_str(), coverage(&broken, 1)[0].summary.as_str()), (DAMAGED, NO_RECORDED_GAPS));
        assert_eq!(missing_time(1), "1 hour");
        assert_eq!(missing_time(72), "3 days");
        assert_eq!(span(&recording(Vec::new(), Vec::new())), NO_RECORDED_TIME);
    }

    #[test]
    fn event_losses_and_every_game_version_note_are_listed_by_date_and_name() {
        let lost = recording(vec![branch(1, true, None, (0, 240), Vec::new())], vec![Notice::EventLoss { after: 24, hour: 25 }, Notice::EventLoss { after: 100, hour: 101 }, Notice::EventLoss { after: 24, hour: 25 }]);
        assert_eq!(status(&lost), EVENTS_INCOMPLETE, "a recording whose only fault is lost events says so");
        assert_eq!(losses(&lost), [format!("{} – {}", format_date_time(24), format_date_time(25)), format!("{} – {}", format_date_time(100), format_date_time(101))], "each interval once, by its dates, with no reason");
        assert_eq!(notes(&lost).iter().map(|(label, detail)| (*label, detail.as_str())).collect::<Vec<_>>(), [(EVENT_LOSSES, "2 intervals")]);
        let gapped = recording(vec![branch(1, true, None, (0, 240), vec![(10, 19)])], vec![Notice::EventLoss { after: 24, hour: 25 }]);
        assert_eq!(status(&gapped), "1 gap", "a gap outranks lost events in the status");
        let builds = recording(vec![branch(1, true, None, (0, 24), Vec::new())], vec![Notice::UnrecognisedBuild { version: "9.9".into() }, Notice::UnrecognisedBuild { version: "checksum abc".into() }, Notice::UnrecognisedBuild { version: "9.9".into() }]);
        assert_eq!(build_notes(&builds), ["9.9", "checksum abc"], "every game version note is listed once");
        assert!(losses(&builds).is_empty());
    }
}
