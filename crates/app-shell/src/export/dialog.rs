use app_state::app::{App, AppEvent};
use app_state::export::{ExportConfig, ExportEvent, Exporting, Fps, Framing, Job, Output, Phase, Preview, Quality, Target, PRESETS};
use egui::Id;
use scene_style::TypeRole;

use crate::chrome::Act;
use crate::components::{self as kit_ui, Kind, Kit, Size};

pub const EXPORT_PAGE: &str = "Export";
pub const TITLE_VIDEO: &str = "Export video";
pub const TITLE_PICTURE: &str = "Export picture";
pub const VIDEO: &str = "Video";
pub const PICTURE: &str = "Picture";
pub const PREVIEW: &str = "Preview";
pub const START: &str = "Export…";
pub const CLOSE: &str = "Close";
pub const CANCEL: &str = "Cancel export";
pub const RETRY: &str = "Try again";
pub const REVEAL: &str = "Show in folder";
pub const FROM: &str = "From";
pub const TO: &str = "To";
pub const AT: &str = "Date";
pub const SPEED: &str = "Game hours per second";
pub const SKIP_GAPS: &str = "Skip recording gaps";
pub const FULL_PAGE: &str = "Full page";
pub const VIEWPORT: &str = "Viewport";
pub const MISSING: &str = "—";

#[derive(Default)]
pub struct Shown<'a> {
    pub preview: Option<(egui::TextureId, [u32; 2])>,
    pub counts: Option<(u64, f64)>,
    pub encoder: Option<&'a str>,
}

fn export(event: ExportEvent) -> Act {
    Act::App(Box::new(AppEvent::Export(event)))
}

fn subject(job: &Job) -> String {
    match &job.target {
        Target::Map => "Map".to_owned(),
        Target::Page(page) => format!("Page {}", page.0),
        Target::Widget(page, placement) => format!("Widget {} on page {}", placement.0, page.0),
    }
}

fn dated(hour: i32) -> String {
    widget_core::date::format_date_time(hour)
}

fn date_field(ui: &mut egui::Ui, kit: &Kit, label: &str, hour: i32, key: Id) -> Option<i32> {
    let held = ui.data(|data| data.get_temp::<(i32, String)>(key)).filter(|(at, _)| *at == hour);
    let mut text = held.map_or_else(|| dated(hour), |(_, text)| text);
    let response = kit_ui::field(ui, kit, &mut text, label, key.with("field"));
    ui.data_mut(|data| data.insert_temp(key, (hour, text.clone())));
    (response.lost_focus() || ui.input(|input| input.key_pressed(egui::Key::Enter))).then(|| crate::components::calendar::parse_date_input(&text, 1).ok()).flatten()
}

fn settings(ui: &mut egui::Ui, kit: &Kit, job: &Job, acts: &mut Vec<Act>) {
    let config = job.config;
    let edit = |acts: &mut Vec<Act>, next: ExportConfig| {
        if next != config {
            acts.push(export(ExportEvent::Edit(next)));
        }
    };
    kit_ui::tabs(ui, kit, |ui| {
        if kit_ui::tab(ui, kit, config.output == Output::Video, VIDEO).clicked() {
            edit(acts, ExportConfig { output: Output::Video, ..config });
        }
        if kit_ui::tab(ui, kit, config.output == Output::Picture, PICTURE).clicked() {
            edit(acts, ExportConfig { output: Output::Picture, ..config });
        }
    });
    kit_ui::group(ui, kit, "Size");
    ui.horizontal_wrapped(|ui| {
        for (name, [width, height]) in PRESETS {
            if kit_ui::row(ui, kit, [config.width, config.height] == [width, height], name).clicked() {
                edit(acts, ExportConfig { width, height, ..config });
            }
        }
    });
    if matches!(job.target, Target::Page(_)) {
        ui.horizontal(|ui| {
            for (framing, name) in [(Framing::FullPage, FULL_PAGE), (Framing::Viewport, VIEWPORT)] {
                if kit_ui::row(ui, kit, config.framing == framing, name).clicked() {
                    edit(acts, ExportConfig { framing, ..config });
                }
            }
        });
    }
    match config.output {
        Output::Picture => {
            if let Some(hour) = date_field(ui, kit, AT, config.at.floor() as i32, Id::new("export at")) {
                edit(acts, ExportConfig { at: f64::from(hour), ..config });
            }
        }
        Output::Video => {
            ui.horizontal(|ui| {
                if let Some(from) = date_field(ui, kit, FROM, config.from, Id::new("export from")) {
                    edit(acts, ExportConfig { from, ..config });
                }
                if let Some(to) = date_field(ui, kit, TO, config.to, Id::new("export to")) {
                    edit(acts, ExportConfig { to, ..config });
                }
            });
            ui.horizontal(|ui| {
                let key = Id::new("export speed");
                let mut text = ui.data(|data| data.get_temp::<String>(key)).unwrap_or_else(|| format!("{}", config.hours_per_second));
                let response = kit_ui::field(ui, kit, &mut text, SPEED, key.with("field"));
                ui.data_mut(|data| data.insert_temp(key, text.clone()));
                if response.lost_focus()
                    && let Ok(hours_per_second) = text.trim().parse::<f64>()
                {
                    edit(acts, ExportConfig { hours_per_second, ..config });
                }
                for (fps, name) in [(Fps::Thirty, "30 fps"), (Fps::Sixty, "60 fps")] {
                    if kit_ui::row(ui, kit, config.fps == fps, name).clicked() {
                        edit(acts, ExportConfig { fps, ..config });
                    }
                }
            });
            ui.horizontal(|ui| {
                for (quality, name) in [(Quality::Standard, "Standard"), (Quality::High, "High"), (Quality::Max, "Maximum")] {
                    if kit_ui::row(ui, kit, config.quality == quality, name).clicked() {
                        edit(acts, ExportConfig { quality, ..config });
                    }
                }
                let mut skip = config.skip_gaps;
                if kit_ui::switch(ui, kit, &mut skip, SKIP_GAPS).changed() {
                    edit(acts, ExportConfig { skip_gaps: skip, ..config });
                }
            });
        }
    }
}

fn counts(kit: &Kit, shown: &Shown<'_>) -> egui::RichText {
    let text = match shown.counts {
        Some((frames, seconds)) => format!("{frames} frames · {seconds:.1} s"),
        None => format!("Frames {MISSING}"),
    };
    kit.text(text, TypeRole::Body, kit.c.overlay_quiet_ink)
}

pub fn draw(ctx: &egui::Context, kit: &Kit, app: &App, shown: &Shown<'_>, acts: &mut Vec<Act>) {
    let state = app.export().state();
    if matches!(state, Exporting::Idle) {
        return;
    }
    let title = match state {
        Exporting::Configuring { job, .. } | Exporting::Running { job, .. } | Exporting::Done { job, .. } | Exporting::Failed { job, .. } | Exporting::Saving { job, .. } | Exporting::Cancelled { job } => match job.config.output {
            Output::Video => TITLE_VIDEO,
            Output::Picture => TITLE_PICTURE,
        },
        Exporting::Idle => return,
    };
    kit_ui::modal(ctx, kit, "export", |ui| {
        kit_ui::heading(ui, kit, title);
        match state {
            Exporting::Idle => {}
            Exporting::Configuring { job, preview, picking } => {
                ui.label(kit.text(subject(job), TypeRole::Body, kit.c.overlay_quiet_ink));
                settings(ui, kit, job, acts);
                if job.config.output == Output::Video
                    && let Some(encoder) = shown.encoder
                {
                    ui.label(kit.text(encoder.to_owned(), TypeRole::Body, kit.c.overlay_ink));
                }
                if let Preview::Failed(why) = preview {
                    ui.label(kit.text(why.to_owned(), TypeRole::Body, kit.c.overlay_ink));
                }
                if let (Preview::Shown, Some((texture, size))) = (preview, shown.preview) {
                    let width = ui.available_width().min(kit.c.catalogue_max_width);
                    let height = width * size[1] as f32 / size[0].max(1) as f32;
                    ui.image(egui::load::SizedTexture::new(texture, egui::vec2(width, height)));
                }
                ui.label(counts(kit, shown));
                let destination = job.destination.as_ref().map_or_else(|| MISSING.to_owned(), |path| path.display().to_string());
                ui.label(kit.text(format!("Save to {destination}"), TypeRole::Body, kit.c.overlay_quiet_ink));
                ui.horizontal(|ui| {
                    if kit_ui::button(ui, kit, Kind::Primary, Size::Regular, START).clicked() && picking.is_none() {
                        acts.push(export(ExportEvent::Start));
                    }
                    if kit_ui::button(ui, kit, Kind::Secondary, Size::Regular, PREVIEW).clicked() && !matches!(preview, Preview::Rendering(_)) {
                        acts.push(export(ExportEvent::Preview));
                    }
                    if kit_ui::button(ui, kit, Kind::Quiet, Size::Regular, CLOSE).clicked() {
                        acts.push(export(ExportEvent::Dismiss));
                    }
                });
            }
            Exporting::Running { progress, job, .. } => {
                let phase = match progress.phase {
                    Phase::Preparing => "Preparing",
                    Phase::Rendering => "Rendering",
                    Phase::Finalising => "Finishing",
                };
                ui.label(kit.text(subject(job), TypeRole::Body, kit.c.overlay_quiet_ink));
                ui.label(kit.text(format!("{phase} · frame {} of {} · {}", progress.frame, progress.frames, dated(progress.hour)), TypeRole::Body, kit.c.overlay_quiet_ink));
                if progress.frames > 0 {
                    ui.add(egui::ProgressBar::new(progress.frame as f32 / progress.frames as f32));
                }
                if kit_ui::button(ui, kit, Kind::Danger, Size::Regular, CANCEL).clicked() {
                    acts.push(export(ExportEvent::Cancel));
                }
            }
            Exporting::Saving { .. } => {
                ui.label(kit.text("Saving the finished part", TypeRole::Body, kit.c.overlay_quiet_ink));
            }
            Exporting::Done { output, warnings, .. } => {
                ui.label(kit.text(format!("Saved {}", output.display()), TypeRole::Body, kit.c.overlay_quiet_ink));
                for warning in warnings {
                    ui.label(kit.text(warning.to_owned(), TypeRole::Body, kit.c.overlay_ink));
                }
                ui.horizontal(|ui| {
                    if kit_ui::button(ui, kit, Kind::Primary, Size::Regular, REVEAL).clicked() {
                        acts.push(export(ExportEvent::Reveal));
                    }
                    if kit_ui::button(ui, kit, Kind::Quiet, Size::Regular, CLOSE).clicked() {
                        acts.push(export(ExportEvent::Dismiss));
                    }
                });
            }
            Exporting::Failed { why, partial, .. } => {
                ui.label(kit.text(why.to_owned(), TypeRole::Body, kit.c.overlay_ink));
                ui.horizontal(|ui| {
                    if kit_ui::button(ui, kit, Kind::Primary, Size::Regular, RETRY).clicked() {
                        acts.push(export(ExportEvent::Retry));
                    }
                    if let Some(through) = partial
                        && kit_ui::button(ui, kit, Kind::Secondary, Size::Regular, &format!("Save partial through {}", dated(*through))).clicked()
                    {
                        acts.push(export(ExportEvent::SavePartial));
                    }
                    if kit_ui::button(ui, kit, Kind::Quiet, Size::Regular, CLOSE).clicked() {
                        acts.push(export(ExportEvent::Dismiss));
                    }
                });
            }
            Exporting::Cancelled { .. } => {
                ui.label(kit.text(super::CANCELLED, TypeRole::Body, kit.c.overlay_quiet_ink));
                ui.horizontal(|ui| {
                    if kit_ui::button(ui, kit, Kind::Primary, Size::Regular, RETRY).clicked() {
                        acts.push(export(ExportEvent::Retry));
                    }
                    if kit_ui::button(ui, kit, Kind::Quiet, Size::Regular, CLOSE).clicked() {
                        acts.push(export(ExportEvent::Dismiss));
                    }
                });
            }
        }
    });
}
