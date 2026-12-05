use std::time::Instant;

use app_state::app::{App, AppEvent};
use app_state::export::{Crop, ExportConfig, ExportEvent, Exporting, Fps, Framing, Job, Output, Phase, Preview, Quality, Target, CUT_SECONDS, PRESETS};
use app_state::layout::TimeMode;
use egui::Id;
use scene_style::TypeRole;
use video_export::schedule::ScheduleSummary;

use crate::chrome::Act;
use crate::components::{self as kit_ui, Kind, Kit, Size};

pub const EXPORT_PAGE: &str = "Export";
pub const EXPORT_MAP: &str = "Export";
pub const EXPORT_WIDGET: &str = "Export Widget…";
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
pub const DURATION: &str = "Video length in seconds";
pub const SKIP_GAPS: &str = "Skip recording gaps";
pub const CUT_CARD: &str = "Seconds each cut card is shown";
pub const FULL_PAGE: &str = "Full page";
pub const VIEWPORT: &str = "Viewport";
pub const FULL_HISTORY: &str = "Whole history";
pub const FROM_NOW: &str = "Start at the current hour";
pub const MATCH_VIEW: &str = "Match the view";
pub const WIDTH: &str = "Width";
pub const HEIGHT: &str = "Height";
pub const DATE_STAMP: &str = "Corner date stamp";
pub const MAP_AUDIO: &str = "Include map audio (game and mod audio)";
pub const FOLLOW_PINNED: &str = "Follow time for this export";
pub const PINNED_WIDGET: &str = "This widget is pinned to a fixed hour and won’t advance unless it follows time.";
pub const PINNED_PAGE: &str = "One or more widgets on this page are pinned to a fixed hour.";
pub const ADJUST_CROP: &str = "Adjust crop";
pub const OUTPUT_FRAME: &str = "View the output frame";
pub const FIT_ASPECT: &str = "Fit aspect";
pub const RESET_CROP: &str = "Reset crop";
pub const FULL_SCALE: &str = "100%";
pub const FIT_PREVIEW: &str = "Fit preview";
pub const SNAP: &str = "Snap to";
pub const MISSING: &str = "—";
pub const SMALL_SCALE: f32 = 0.55;
const DECIMALS: usize = 2;
const SECONDS_A_MINUTE: f64 = 60.0;

#[derive(Default)]
pub struct Shown<'a> {
    pub preview: Option<(egui::TextureId, [u32; 2])>,
    pub counts: Option<(u64, f64)>,
    pub encoder: Option<&'a str>,
    pub summary: Option<&'a ScheduleSummary>,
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

fn quiet(ui: &mut egui::Ui, kit: &Kit, text: impl Into<String>) {
    ui.label(kit.text(text, TypeRole::Body, kit.c.overlay_quiet_ink));
}

fn said(ui: &mut egui::Ui, kit: &Kit, text: impl Into<String>) {
    ui.label(kit.text(text, TypeRole::Body, kit.c.overlay_ink));
}

fn date_field(ui: &mut egui::Ui, kit: &Kit, label: &str, hour: i32, key: Id) -> Option<i32> {
    let held = ui.data(|data| data.get_temp::<(i32, String)>(key)).filter(|(at, _)| *at == hour);
    let mut text = held.map_or_else(|| dated(hour), |(_, text)| text);
    let response = kit_ui::field(ui, kit, &mut text, label, key.with("field"));
    ui.data_mut(|data| data.insert_temp(key, (hour, text.clone())));
    (response.lost_focus() || ui.input(|input| input.key_pressed(egui::Key::Enter))).then(|| crate::components::calendar::parse_date_input(&text, 1).ok()).flatten()
}

fn number_field(ui: &mut egui::Ui, kit: &Kit, label: &str, value: f64, decimals: usize, key: Id) -> Option<f64> {
    let shown = format!("{value:.decimals$}");
    let held = ui.data(|data| data.get_temp::<(String, String)>(key)).filter(|(at, _)| *at == shown);
    let mut text = held.map_or_else(|| shown.clone(), |(_, text)| text);
    let response = kit_ui::field(ui, kit, &mut text, label, key.with("field"));
    ui.data_mut(|data| data.insert_temp(key, (shown.clone(), text.clone())));
    if !response.lost_focus() || text.trim() == shown {
        return None;
    }
    text.trim().parse::<f64>().ok().filter(|parsed| parsed.is_finite())
}

fn labelled_switch(ui: &mut egui::Ui, kit: &Kit, on: bool, label: &str) -> Option<bool> {
    let mut next = on;
    let changed = ui
        .horizontal(|ui| {
            let changed = kit_ui::switch(ui, kit, &mut next, label).changed();
            quiet(ui, kit, label);
            changed
        })
        .inner;
    changed.then_some(next)
}

pub fn speed_for(seconds: f64, config: &ExportConfig, summary: &ScheduleSummary) -> Option<f64> {
    let (hours, cards) = if config.skip_gaps { (summary.recorded_hours as f64, summary.gap_count as f64 * config.cut_card_seconds) } else { (f64::from(config.to - config.from), 0.0) };
    let playing = seconds - cards;
    (playing > 0.0 && hours > 0.0).then(|| hours / playing).filter(|speed| speed.is_finite())
}

pub fn page_scale(app: &App, job: &Job) -> Option<f32> {
    let Target::Page(page) = &job.target else { return None };
    if job.config.framing != Framing::FullPage {
        return None;
    }
    let placements = app.pages().placements_of(page)?;
    let arrangement = app_state::layout::arranged(placements, job.config.width, super::grid());
    (arrangement.height > job.config.height as f32).then(|| job.config.height as f32 / arrangement.height)
}

fn pinned(app: &App, job: &Job) -> Option<&'static str> {
    let placements: Vec<&app_state::layout::Placement> = match &job.target {
        Target::Map => return None,
        Target::Page(page) => app.pages().placements_of(page)?.iter().collect(),
        Target::Widget(page, id) => app.pages().placements_of(page)?.iter().filter(|placement| placement.id == *id).collect(),
    };
    placements.iter().any(|placement| matches!(placement.time, TimeMode::Pin(_))).then_some(if matches!(job.target, Target::Widget(..)) { PINNED_WIDGET } else { PINNED_PAGE })
}

fn size(ui: &mut egui::Ui, kit: &Kit, job: &Job, viewport: Option<[u32; 2]>, edit: &mut dyn FnMut(ExportConfig)) {
    let config = job.config;
    kit_ui::group(ui, kit, "Size");
    ui.horizontal_wrapped(|ui| {
        for (name, [width, height]) in PRESETS {
            if kit_ui::row(ui, kit, [config.width, config.height] == [width, height], name).clicked() {
                edit(ExportConfig { width, height, ..config });
            }
        }
        if let Some(view) = viewport {
            let [width, height] = app_state::export::within(view, [app_state::export::LONG_SIDE, app_state::export::SHORT_SIDE]);
            if kit_ui::row(ui, kit, [config.width, config.height] == [width, height], MATCH_VIEW).clicked() {
                edit(ExportConfig { width, height, ..config });
            }
        }
    });
    if let Some(width) = number_field(ui, kit, WIDTH, f64::from(config.width), 0, Id::new("export width")) {
        edit(ExportConfig { width: app_state::export::even(width), ..config });
    }
    if let Some(height) = number_field(ui, kit, HEIGHT, f64::from(config.height), 0, Id::new("export height")) {
        edit(ExportConfig { height: app_state::export::even(height), ..config });
    }
}

fn range(ui: &mut egui::Ui, kit: &Kit, job: &Job, shown: &Shown<'_>, edit: &mut dyn FnMut(ExportConfig)) {
    let config = job.config;
    if let Some(from) = date_field(ui, kit, FROM, config.from, Id::new("export from")) {
        edit(ExportConfig { from, ..config });
    }
    if let Some(to) = date_field(ui, kit, TO, config.to, Id::new("export to")) {
        edit(ExportConfig { to, ..config });
    }
    ui.horizontal_wrapped(|ui| {
        if kit_ui::button(ui, kit, Kind::Quiet, Size::Small, FULL_HISTORY).clicked() {
            edit(ExportConfig { from: job.extent.first, to: job.extent.last, ..config });
        }
        if job.framed.hour < config.to && kit_ui::button(ui, kit, Kind::Quiet, Size::Small, FROM_NOW).clicked() {
            edit(ExportConfig { from: job.framed.hour, ..config });
        }
    });
    if let Some(summary) = shown.summary {
        quiet(ui, kit, format!("{} recorded hours · {} missing · {} gaps", summary.recorded_hours, summary.missing_hours, summary.gap_count));
    }
    if let Some(hours_per_second) = number_field(ui, kit, SPEED, config.hours_per_second, DECIMALS, Id::new("export speed")) {
        edit(ExportConfig { hours_per_second, ..config });
    }
    if let Some(summary) = shown.summary
        && let Some(seconds) = number_field(ui, kit, DURATION, summary.output_seconds, DECIMALS, Id::new("export duration"))
        && let Some(hours_per_second) = speed_for(seconds, &config, summary)
    {
        edit(ExportConfig { hours_per_second, ..config });
    }
    if let Some(summary) = shown.summary {
        let cadence = &summary.cadence;
        ui.horizontal_wrapped(|ui| {
            let per = if cadence.hours_per_frame >= 1.0 { format!("{:.2} hours a frame", cadence.hours_per_frame) } else if cadence.hours_per_frame > 0.0 { format!("{:.2} frames an hour", 1.0 / cadence.hours_per_frame) } else { MISSING.to_owned() };
            quiet(ui, kit, per);
            if let Some(suggested) = cadence.suggested_hours_per_second
                && kit_ui::button(ui, kit, Kind::Quiet, Size::Small, &format!("{SNAP} {suggested} h/s")).clicked()
            {
                edit(ExportConfig { hours_per_second: suggested, ..config });
            }
        });
    }
    ui.horizontal(|ui| {
        for (fps, name) in [(Fps::Thirty, "30 fps"), (Fps::Sixty, "60 fps")] {
            if kit_ui::row(ui, kit, config.fps == fps, name).clicked() {
                edit(ExportConfig { fps, ..config });
            }
        }
        for (quality, name) in [(Quality::Standard, "Standard"), (Quality::High, "High"), (Quality::Max, "Maximum")] {
            if kit_ui::row(ui, kit, config.quality == quality, name).clicked() {
                edit(ExportConfig { quality, ..config });
            }
        }
    });
    if let Some(skip_gaps) = labelled_switch(ui, kit, config.skip_gaps, SKIP_GAPS) {
        edit(ExportConfig { skip_gaps, ..config });
    }
    if config.skip_gaps
        && let Some(seconds) = number_field(ui, kit, CUT_CARD, config.cut_card_seconds, DECIMALS, Id::new("export cut card"))
    {
        edit(ExportConfig { cut_card_seconds: seconds.clamp(*CUT_SECONDS.start(), *CUT_SECONDS.end()), ..config });
    }
}

fn settings(ui: &mut egui::Ui, kit: &Kit, app: &App, job: &Job, shown: &Shown<'_>, acts: &mut Vec<Act>) {
    let config = job.config;
    let mut edit = |next: ExportConfig| {
        if next != config {
            acts.push(export(ExportEvent::Edit(next)));
        }
    };
    kit_ui::tabs(ui, kit, |ui| {
        if kit_ui::tab(ui, kit, config.output == Output::Video, VIDEO).clicked() {
            edit(ExportConfig { output: Output::Video, ..config });
        }
        if kit_ui::tab(ui, kit, config.output == Output::Picture, PICTURE).clicked() {
            edit(ExportConfig { output: Output::Picture, ..config });
        }
    });
    size(ui, kit, job, job.framed.viewport, &mut edit);
    if matches!(job.target, Target::Page(_)) {
        ui.horizontal(|ui| {
            for (framing, name) in [(Framing::FullPage, FULL_PAGE), (Framing::Viewport, VIEWPORT)] {
                if kit_ui::row(ui, kit, config.framing == framing, name).clicked() {
                    edit(ExportConfig { framing, ..config });
                }
            }
        });
        if let Some(scale) = page_scale(app, job).filter(|scale| *scale < SMALL_SCALE) {
            said(ui, kit, format!("This page scales to {}% to fit the frame, so its text is small. Look at the 100% preview, or choose Viewport or a larger size.", (scale * 100.0).round()));
        }
    }
    match config.output {
        Output::Picture => {
            if let Some(hour) = date_field(ui, kit, AT, config.at.floor() as i32, Id::new("export at")) {
                edit(ExportConfig { at: f64::from(hour), ..config });
            }
        }
        Output::Video => range(ui, kit, job, shown, &mut edit),
    }
    kit_ui::group(ui, kit, "Overlays and audio");
    if let Some(date_stamp) = labelled_switch(ui, kit, config.date_stamp, DATE_STAMP) {
        edit(ExportConfig { date_stamp, ..config });
    }
    if matches!(job.target, Target::Map)
        && config.output == Output::Video
        && let Some(audio) = labelled_switch(ui, kit, config.audio, MAP_AUDIO)
    {
        edit(ExportConfig { audio, ..config });
    }
    if let Some(warning) = pinned(app, job) {
        said(ui, kit, warning);
        if let Some(follow_pinned) = labelled_switch(ui, kit, config.follow_pinned, FOLLOW_PINNED) {
            edit(ExportConfig { follow_pinned, ..config });
        }
    }
    if let Some(why) = super::refused(job) {
        said(ui, kit, why);
    }
}

fn cropped(ui: &mut egui::Ui, kit: &Kit, job: &Job, texture: egui::TextureId, size: [u32; 2], acts: &mut Vec<Act>) {
    let width = ui.available_width().min(kit.c.catalogue_max_width);
    let height = width * size[1] as f32 / size[0].max(1) as f32;
    let image = ui.add(egui::Image::new(egui::load::SizedTexture::new(texture, egui::vec2(width, height))).sense(egui::Sense::drag()));
    let frame = image.rect;
    let key = Id::new("export crop drag");
    let held: Option<(Crop, bool)> = ui.data(|data| data.get_temp(key));
    let output = [job.config.width, job.config.height];
    let mut crop = held.map_or(job.config.crop, |(crop, _)| crop);
    let at = |crop: Crop| egui::Rect::from_min_size(frame.min + egui::vec2(crop.x * frame.width(), crop.y * frame.height()), egui::vec2(crop.width * frame.width(), crop.height * frame.height()));
    let handle = egui::Rect::from_center_size(at(crop).max, egui::Vec2::splat(kit.c.field_height));
    if image.drag_started() {
        let resizing = image.interact_pointer_pos().is_some_and(|pointer| handle.contains(pointer));
        ui.data_mut(|data| data.insert_temp(key, (crop, resizing)));
    }
    if image.dragged()
        && let Some((_, resizing)) = held
    {
        let delta = image.drag_delta() / frame.size();
        crop = if resizing {
            let aspect = output[0] as f32 / output[1].max(1) as f32 * frame.height() / frame.width();
            let height = crop.height + delta.y;
            Crop { width: height * aspect, height, ..crop }
        } else {
            Crop { x: crop.x + delta.x, y: crop.y + delta.y, ..crop }
        }
        .normalized();
        ui.data_mut(|data| data.insert_temp(key, (crop, resizing)));
    }
    if image.drag_stopped() {
        ui.data_mut(|data| data.remove::<(Crop, bool)>(key));
        if crop != job.config.crop {
            acts.push(export(ExportEvent::Edit(ExportConfig { crop, ..job.config })));
        }
    }
    let painter = ui.painter_at(frame);
    let ink = kit.ink(kit.c.primary_band);
    painter.rect_stroke(at(crop), kit.radius(kit.c.control_radius), egui::Stroke::new(kit.c.control_stroke, ink), egui::StrokeKind::Inside);
    painter.rect_filled(egui::Rect::from_center_size(at(crop).max, egui::Vec2::splat(kit.c.switch_knob_size)), kit.radius(kit.c.round_radius), ink);
}

fn preview(ui: &mut egui::Ui, kit: &Kit, job: &Job, preview: &Preview, shown: &Shown<'_>, acts: &mut Vec<Act>) {
    let map = matches!(job.target, Target::Map);
    let full_key = Id::new("export preview at full scale");
    let mut full = ui.data(|data| data.get_temp::<bool>(full_key)).unwrap_or(false);
    ui.horizontal_wrapped(|ui| {
        if map {
            let whole = matches!(preview, Preview::Whole | Preview::RenderingWhole(_));
            if kit_ui::button(ui, kit, Kind::Quiet, Size::Small, if whole { OUTPUT_FRAME } else { ADJUST_CROP }).clicked() {
                acts.push(export(if whole { ExportEvent::Preview } else { ExportEvent::PreviewWhole }));
            }
            if kit_ui::button(ui, kit, Kind::Quiet, Size::Small, FIT_ASPECT).clicked() {
                let crop = Crop::fit(job.source(), [job.config.width, job.config.height]);
                if crop != job.config.crop {
                    acts.push(export(ExportEvent::Edit(ExportConfig { crop, ..job.config })));
                }
            }
            if !job.config.crop.is_full() && kit_ui::button(ui, kit, Kind::Quiet, Size::Small, RESET_CROP).clicked() {
                acts.push(export(ExportEvent::Edit(ExportConfig { crop: Crop::FULL, ..job.config })));
            }
        }
        if matches!(preview, Preview::Shown) && kit_ui::button(ui, kit, Kind::Quiet, Size::Small, if full { FIT_PREVIEW } else { FULL_SCALE }).clicked() {
            full = !full;
            ui.data_mut(|data| data.insert_temp(full_key, full));
        }
    });
    match (preview, shown.preview) {
        (Preview::Whole, Some((texture, size))) => cropped(ui, kit, job, texture, size, acts),
        (Preview::Shown, Some((texture, size))) if full => {
            egui::ScrollArea::both().max_height(kit.c.catalogue_max_width).show(ui, |ui| {
                ui.image(egui::load::SizedTexture::new(texture, egui::vec2(size[0] as f32, size[1] as f32) / ui.ctx().pixels_per_point()));
            });
        }
        (Preview::Shown, Some((texture, size))) => {
            let width = ui.available_width().min(kit.c.catalogue_max_width);
            let height = width * size[1] as f32 / size[0].max(1) as f32;
            ui.image(egui::load::SizedTexture::new(texture, egui::vec2(width, height)));
        }
        _ => {}
    }
}

fn counts(kit: &Kit, job: &Job, shown: &Shown<'_>) -> egui::RichText {
    let counted = match (job.config.output, shown.summary) {
        (Output::Video, Some(summary)) => Some((summary.total_frames, summary.output_seconds)),
        _ => shown.counts,
    };
    let text = match counted {
        Some((frames, seconds)) => format!("{frames} frames · {seconds:.1} s"),
        None => format!("Frames {MISSING}"),
    };
    kit.text(text, TypeRole::Body, kit.c.overlay_quiet_ink)
}

fn remaining(ui: &egui::Ui, token: &app_state::machine::Token, frame: u32, frames: u32) -> Option<String> {
    let key = Id::new(("export started", format!("{token:?}")));
    let started = ui.data_mut(|data| *data.get_temp_mut_or_insert_with(key, Instant::now));
    if frame == 0 || frame >= frames {
        return None;
    }
    let left = started.elapsed().as_secs_f64() * f64::from(frames - frame) / f64::from(frame);
    Some(if left >= SECONDS_A_MINUTE { format!("about {} min left", (left / SECONDS_A_MINUTE).ceil()) } else { format!("about {} s left", left.ceil()) })
}

pub fn draw(ctx: &egui::Context, kit: &Kit, app: &App, shown: &Shown<'_>, viewport: Option<[u32; 2]>, acts: &mut Vec<Act>) {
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
    kit_ui::modal(ctx, kit, "export", |ui, kit| {
        kit_ui::heading(ui, kit, title);
        match state {
            Exporting::Idle => {}
            Exporting::Configuring { job, preview: shown_preview, picking } => {
                if let Some(view) = viewport.filter(|view| job.framed.viewport != Some(*view) && !view.contains(&0)) {
                    acts.push(export(ExportEvent::Viewport(view)));
                }
                egui::ScrollArea::vertical().show(ui, |ui| {
                    quiet(ui, kit, subject(job));
                    settings(ui, kit, app, job, shown, acts);
                    if job.config.output == Output::Video
                        && let Some(encoder) = shown.encoder
                    {
                        said(ui, kit, encoder);
                    }
                    if let Preview::Failed(why) = shown_preview {
                        said(ui, kit, why.as_str());
                    }
                    preview(ui, kit, job, shown_preview, shown, acts);
                });
                ui.label(counts(kit, job, shown));
                let destination = job.destination.as_ref().map_or_else(|| MISSING.to_owned(), |path| path.display().to_string());
                quiet(ui, kit, format!("Save to {destination}"));
                ui.horizontal(|ui| {
                    if kit_ui::button(ui, kit, Kind::Primary, Size::Regular, START).clicked() && picking.is_none() {
                        acts.push(export(ExportEvent::Start));
                    }
                    if kit_ui::button(ui, kit, Kind::Secondary, Size::Regular, PREVIEW).clicked() && !matches!(shown_preview, Preview::Rendering(_) | Preview::RenderingWhole(_)) {
                        acts.push(export(ExportEvent::Preview));
                    }
                    if kit_ui::button(ui, kit, Kind::Quiet, Size::Regular, CLOSE).clicked() {
                        acts.push(export(ExportEvent::Dismiss));
                    }
                });
            }
            Exporting::Running { progress, job, token } => {
                let phase = match progress.phase {
                    Phase::Preparing => "Preparing",
                    Phase::Rendering => "Rendering",
                    Phase::Finalising => "Finishing",
                };
                quiet(ui, kit, subject(job));
                let left = remaining(ui, token, progress.frame, progress.frames).map(|left| format!(" · {left}")).unwrap_or_default();
                quiet(ui, kit, format!("{phase} · frame {} of {} · {}{left}", progress.frame, progress.frames, dated(progress.hour)));
                if progress.frames > 0 {
                    ui.add(egui::ProgressBar::new(progress.frame as f32 / progress.frames as f32));
                }
                if kit_ui::button(ui, kit, Kind::Danger, Size::Regular, CANCEL).clicked() {
                    acts.push(export(ExportEvent::Cancel));
                }
            }
            Exporting::Saving { .. } => quiet(ui, kit, "Saving the finished part"),
            Exporting::Done { output, warnings, .. } => {
                quiet(ui, kit, format!("Saved {}", output.display()));
                for warning in warnings {
                    said(ui, kit, warning.as_str());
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
                said(ui, kit, why.as_str());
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
                quiet(ui, kit, super::CANCELLED);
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
