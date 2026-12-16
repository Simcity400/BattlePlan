use std::path::Path;
use std::time::Instant;

use app_base::export_plan::speed_for;
use app_state::app::{App, AppEvent};
use app_state::export::{CUT_SECONDS, Crop, ExportConfig, ExportEvent, Exporting, Framing, Job, Output, Phase, Preview, Progress, Quality, Shape, Target};
use app_state::layout::TimeMode;
use egui::{Id, Sense, Vec2, WidgetInfo, WidgetType};
use scene_style::TypeRole;
use taffy::prelude::*;
use video_export::schedule::ScheduleSummary;

use crate::chrome::Act;
use crate::components::calendar::{self, CalendarBounds, End, Picked};
use crate::components::{Kind as ButtonKind, Kit, Size as ButtonSize};
use crate::icons::Icon;
use crate::components::Availability;
use crate::menu::build::{self, Height, Menu, Segments};
use crate::menu::modal::{Modal, modal};
use crate::menu::toast::{Outcome as ToastOutcome, Toast, toast};
use crate::menu::{Kind, Look};

mod creator;

pub const EXPORT: &str = "Export";
pub const EXPORT_PAGE: &str = "Export";
pub const EXPORT_MAP: &str = "Export";
pub const EXPORT_WIDGET: &str = "Export Widget…";
pub use app_base::export_meta::{TITLE_PICTURE, TITLE_VIDEO};
pub const VIDEO: &str = "Video";
pub const OUTPUT: &str = "Output";
pub const PICTURE: &str = "Picture";
pub const LOOP: &str = "Loop";
pub const PREVIEW: &str = "Preview";
pub const SETTINGS_PANE: &str = "Settings";
pub const PANES: &str = "Show";
pub const RENDERING_PREVIEW: &str = "Rendering Preview";
pub const START: &str = "Export…";
pub const CLOSE: &str = "Close";
pub const CANCEL: &str = "Cancel";
pub const CANCEL_EXPORT: &str = "Cancel Export";
pub const RETRY: &str = "Try Again";
pub const DETAILS: &str = "Details";
pub const REVEAL: &str = "Show In Folder";
pub const SAVE_PARTIAL: &str = "Save The Finished Part";
pub const SIZE: &str = "Size";
pub const RESOLUTION: &str = "Resolution";
pub const FRAMING: &str = "Framing";
pub const TIME: &str = "Time";
pub const SPEED_GROUP: &str = "Speed";
pub const QUALITY: &str = "Quality";
pub const FRAME_RATE: &str = "Frame Rate";
pub const OPTIONS: &str = "Options";
pub const FROM: &str = "From";
pub const TO: &str = "To";
pub const AT: &str = "Date";
pub const SPEED: &str = "Game Hours Per Second";
pub const DURATION: &str = "Video Length";
pub const LENGTH: &str = "Length";
pub const SKIP_GAPS: &str = "Skip Recording Gaps";
pub const CUT_CARD: &str = "Seconds Each Cut Card Is Shown";
pub const FULL_PAGE: &str = "Full Page";
pub const VIEWPORT: &str = "Viewport";
pub const FULL_HISTORY: &str = "Whole History";
pub const FROM_NOW: &str = "From The Playhead";
pub const MATCH_VIEW: &str = "Match The View";
pub const CUSTOM: &str = "Custom";
pub const WIDTH: &str = "Width";
pub const HEIGHT: &str = "Height";
pub const DATE_STAMP: &str = "Corner Date Stamp";
pub const HEADER: &str = "Header";
pub const HEADER_TITLE: &str = "Title";
pub const HEADER_COUNTRY: &str = "Country";
pub const HEADER_PATH: &str = "Path";
pub const HEADER_TOTAL: &str = "Total";
pub const MAP_AUDIO: &str = "Include Map Audio";
pub const FOLLOW_PINNED: &str = "Follow Time For This Export";
pub const PINNED_WIDGET: &str = "This widget is pinned to a fixed hour and won’t advance unless it follows time.";
pub const PINNED_PAGE: &str = "One or more widgets on this page are pinned to a fixed hour.";
pub const ADJUST_CROP: &str = "Adjust Crop";
pub const OUTPUT_FRAME: &str = "View The Output Frame";
pub const FIT_ASPECT: &str = "Fit Aspect";
pub const RESET_CROP: &str = "Reset Crop";
pub const SNAP: &str = "Snap To";
pub const EXPORTING: &str = "Exporting";
pub const SAVING: &str = "Saving The Finished Part";
pub const MISSING: &str = "—";
pub const PREVIEW_UNAVAILABLE: &str = "Preview Unavailable";
pub const EXPORT_FAILED: &str = "Export Failed";
pub const EXPORT_CANCELLED: &str = "Export Cancelled";
pub const PINNED_TIME: &str = "Pinned Time";
pub const SMALL_TEXT: &str = "Small Text";
pub const SMALL_TEXT_REASON: &str = "The whole page is scaled down to fit this size.";
pub const USE_VIEWPORT: &str = "Use Viewport";
pub const EXPORTED_WITH_WARNINGS: &str = "Exported With Warnings";
pub const MAP_AUDIO_UNAVAILABLE: &str = "Map Audio Unavailable";
pub const NO_AUDIO_SOURCE: &str = "No Audio Source";
pub const CROP_MAP_ONLY: &str = "Crop Is Map Only";

pub use app_base::ui_types::ExportShown as Shown;

fn export(event: ExportEvent) -> Act {
    Act::App(Box::new(AppEvent::Export(event)))
}

pub use app_base::export_meta::{crumbs, file_name, job_of};

pub use app_state::export::{clock, read_clock};
pub use widget_core::format::grouped;

pub fn refused_title(why: &str) -> &'static str {
    match why {
        app_base::export_meta::NO_MAP_AUDIO => MAP_AUDIO_UNAVAILABLE,
        app_base::export_meta::NO_AUDIO_SOURCE => NO_AUDIO_SOURCE,
        _ => CROP_MAP_ONLY,
    }
}

pub fn page_scale(app: &App, job: &Job) -> Option<f32> {
    let Target::Page(page) = &job.target else { return None };
    if job.config.framing != Framing::FullPage {
        return None;
    }
    let placements = app.pages().placements_of(page)?;
    let arrangement = app_state::layout::arranged(placements, job.config.width, app_base::export_meta::grid(), |placement| app.pages().catalogue().least_rows(&placement.view));
    (arrangement.height > job.config.height as f32).then(|| job.config.height as f32 / arrangement.height)
}

fn pinned(app: &App, job: &Job) -> Option<&'static str> {
    let placements: Vec<&app_state::layout::Placement> = match &job.target {
        Target::Map => return None,
        Target::Page(page) => app_state::export::page_widgets(app.pages().placements_of(page)?, &job.framed.layout.widgets, job.config.shape),
        Target::Widget(page, id) => job.widget(app.pages().placements_of(page)?, *id).into_iter().collect(),
    };
    placements.iter().any(|placement| matches!(placement.time, TimeMode::Pin(_))).then_some(if matches!(job.target, Target::Widget(..)) { PINNED_WIDGET } else { PINNED_PAGE })
}

fn remaining(ctx: &egui::Context, token: &app_state::machine::Token, frame: u32, frames: u32) -> Option<String> {
    let key = Id::new(("export started", format!("{token:?}")));
    let started = ctx.data_mut(|data| *data.get_temp_mut_or_insert_with(key, Instant::now));
    if frame == 0 || frame >= frames {
        return None;
    }
    let left = started.elapsed().as_secs_f64() * f64::from(frames - frame) / f64::from(frame);
    Some(app_state::export::time_left(left))
}

pub fn progress_text(progress: &Progress) -> (&'static str, String) {
    let phase = match progress.phase {
        Phase::Preparing => "Preparing",
        Phase::Rendering => "Rendering",
        Phase::Finalising => "Finishing",
    };
    (phase, format!("{} of {} frames", grouped(u64::from(progress.frame)), grouped(u64::from(progress.frames))))
}

pub fn fraction(progress: &Progress) -> Option<f32> {
    (progress.phase == Phase::Rendering && progress.frames > 0).then(|| (f64::from(progress.frame) / f64::from(progress.frames)).clamp(0.0, 1.0) as f32)
}

pub fn chip_text(progress: &Progress) -> String {
    match progress.phase {
        Phase::Rendering if progress.frames > 0 => format!("{EXPORTING} {}", widget_core::format::percent_text(app_state::export::done_percent(progress.frame, progress.frames))),
        _ => EXPORTING.to_owned(),
    }
}

fn hair(m: &mut Menu<'_>, across: bool) {
    let stroke = m.kit.c.control_stroke;
    let size = if across { Size { width: auto(), height: length(stroke) } } else { Size { width: length(stroke), height: auto() } };
    m.add(Style { size, flex_shrink: 0.0, align_self: Some(AlignSelf::STRETCH), ..Default::default() }, Kind::Rule);
}

fn link(m: &mut Menu<'_>, id: Id, label: &str) -> bool {
    m.link(id, label).clicked()
}

fn group<R>(m: &mut Menu<'_>, title: &str, f: impl FnOnce(&mut Menu<'_>) -> R) -> R {
    let c = m.kit.c;
    m.boxed(build::column(c.menu_item_gap), |m| {
        m.boxed(Style { padding: build::pad(m.kit.menu.pad_x, 0.0), ..build::row(0.0) }, |m| m.text(title, TypeRole::BodyStrong, c.overlay_ink));
        crate::settings_page::group(m, f)
    })
}

fn row<R>(m: &mut Menu<'_>, title: &str, sub: Option<&str>, f: impl FnOnce(&mut Menu<'_>) -> R) -> R {
    m.setting_row_sub(title, sub, Height::Form, f)
}

fn covered_id() -> Id {
    Id::new("export fields covered")
}

fn number(m: &mut Menu<'_>, id: Id, name: &str, shown: String, width: f32) -> Option<String> {
    if m.ctx().data(|data| data.get_temp::<bool>(covered_id())).unwrap_or(false) {
        let (c, field) = (m.kit.c, m.kit.field());
        let style = Style { size: Size { width: length(width), height: length(field.height) }, padding: build::pad(field.pad_x, 0.0), align_items: AlignItems::CENTER, ..build::row(0.0) };
        let held = m.field_face(id.with("field"), false, style, |m| m.label(&shown, c.field_font, c.overlay_ink, false));
        held.widget_info(|| WidgetInfo::labeled(WidgetType::TextEdit, false, name));
        return None;
    }
    let held = m.ctx().data(|data| data.get_temp::<(String, String)>(id)).filter(|(at, _)| *at == shown);
    let mut text = held.map_or_else(|| shown.clone(), |(_, text)| text);
    let response = m.boxed(Style { size: Size { width: length(width), height: auto() }, ..build::row(0.0) }, |m| m.field(id.with("field"), &mut text, name, "", None));
    m.ctx().data_mut(|data| data.insert_temp(id, (shown.clone(), text.clone())));
    (response.lost_focus() && text.trim() != shown).then(|| text.trim().to_owned())
}

struct Form<'a> {
    app: &'a App,
    job: &'a Job,
    shown: &'a Shown<'a>,
    bounds: CalendarBounds,
    playhead: Option<i32>,
}

fn form(m: &mut Menu<'_>, f: &Form<'_>, acts: &mut Vec<Act>) {
    let c = m.kit.c;
    let job = f.job;
    let config = job.config;
    let covered = calendar::is_open(&m.ctx(), Id::new("export range")) || creator::chip_open(&m.ctx());
    m.ctx().data_mut(|data| data.insert_temp(covered_id(), covered));
    let mut edits = Vec::new();
    let mut edit = |next: ExportConfig| {
        if next != config {
            edits.push(next);
        }
    };
    m.boxed(build::column(c.export_group_gap), |m| {
        let outputs = [(VIDEO, Output::Video), (LOOP, Output::Loop(app_state::export::LoopFormat::Gif)), (PICTURE, Output::Picture)];
        let labels = outputs.map(|(label, _)| label);
        let selected = outputs.iter().position(|(_, output)| std::mem::discriminant(output) == std::mem::discriminant(&config.output));
        if let Some(at) = m.segments(Id::new("export output"), &Segments::new(OUTPUT, &labels, selected).full()) {
            edit(ExportConfig { output: outputs[at].1, ..config });
        }
        let page = matches!(job.target, Target::Page(_));
        let small = page_scale(f.app, job).filter(|scale| *scale < c.export_small_scale_ratio);
        let estimate = creator::estimate_of(f).and_then(Result::ok);
        group(m, SIZE, |m| {
            creator::tiles(m, job, &mut edit);
            hair(m, true);
            row(m, RESOLUTION, None, |m| creator::size_choice(m, f, estimate.as_ref(), &mut edit));
            let custom = config.shape == Shape::View && !(config.size_limit.is_some() && config.auto_size);
            if custom {
                hair(m, true);
                row(m, WIDTH, None, |m| {
                    let width = number(m, Id::new("export width"), WIDTH, config.width.to_string(), c.export_number_width);
                    m.text("×", TypeRole::Body, c.overlay_quiet_ink);
                    let height = number(m, Id::new("export height"), HEIGHT, config.height.to_string(), c.export_number_width);
                    if let Some(width) = width.and_then(|text| text.parse::<f64>().ok()) {
                        edit(ExportConfig { width: app_state::export::even(width), ..config });
                    }
                    if let Some(height) = height.and_then(|text| text.parse::<f64>().ok()) {
                        edit(ExportConfig { height: app_state::export::even(height), ..config });
                    }
                });
            }
            if page && config.shape.widget_limit().is_some() {
                hair(m, true);
                creator::widgets_row(m, f, acts);
            } else if page {
                hair(m, true);
                row(m, FRAMING, None, |m| {
                    let shown = match config.framing {
                        Framing::FullPage => Some(0),
                        Framing::Viewport => Some(1),
                        Framing::Portrait => None,
                    };
                    if let Some(at) = m.segments(Id::new("export framing"), &Segments::new(FRAMING, &[FULL_PAGE, VIEWPORT], shown)) {
                        edit(ExportConfig { framing: if at == 0 { Framing::FullPage } else { Framing::Viewport }, ..config });
                    }
                });
            }
            if let Some(scale) = small {
                let percent = app_state::export::scale_percent(scale);
                let shown = crate::components::Status::new(crate::components::StatusTone::Warning, SMALL_TEXT).quantity(&percent).action(USE_VIEWPORT).reason(SMALL_TEXT_REASON);
                if m.status(Id::new("export small text"), &shown) == Some(crate::components::Press::Action) {
                    edit(ExportConfig { framing: Framing::Viewport, ..config });
                }
            }
            hair(m, true);
            creator::advanced(m, f, acts, &mut edit);
        });
        if matches!(job.target, Target::Map) {
            creator::camera_group(m, f, acts);
            creator::layout_group(m, f, acts);
        }
        creator::loop_group(m, job, &mut edit);
        let range_id = Id::new("export range");
        let open = calendar::is_open(&m.ctx(), range_id);
        match config.output {
            Output::Picture => group(m, TIME, |m| {
                let anchor = range_id.with("at");
                let at = config.at.floor() as i32;
                row(m, AT, None, |m| {
                    if calendar::trigger(m, anchor, AT, &widget_core::date::format_date_time(at), Some(c.export_date_width), open).clicked() {
                        calendar::open_one(&m.ctx(), range_id, anchor, Some(at), &f.bounds);
                    }
                });
                if let Some(Picked::One(hour)) = calendar::calendar_in(m, range_id, &f.bounds, f.playhead, calendar::APPLY) {
                    edit(ExportConfig { at: f64::from(hour), ..config });
                }
            }),
            Output::Video | Output::Loop(_) => {
                group(m, TIME, |m| {
                    for (end, name, hour) in [(End::From, FROM, config.from), (End::To, TO, config.to)] {
                        let anchor = range_id.with(name);
                        if end == End::To {
                            hair(m, true);
                        }
                        row(m, name, None, |m| {
                            if calendar::trigger(m, anchor, name, &widget_core::date::format_date_time(hour), Some(c.export_date_width), open).clicked() {
                                calendar::open_range(&m.ctx(), range_id, anchor, config.from, config.to, end, &f.bounds);
                            }
                        });
                    }
                    hair(m, true);
                    m.boxed(Style { padding: build::pad(m.kit.menu.pad_x, m.kit.menu.pad_y), ..build::column(c.menu_item_gap) }, |m| {
                        let note = f.shown.summary.map_or_else(
                            || MISSING.to_owned(),
                            |summary| match summary.gap_count {
                                0 => format!("{} recorded hours · no gaps", grouped(summary.recorded_hours)),
                                1 => format!("{} recorded hours · 1 gap of {} hours", grouped(summary.recorded_hours), grouped(summary.missing_hours)),
                                gaps => format!("{} recorded hours · {gaps} gaps, {} hours", grouped(summary.recorded_hours), grouped(summary.missing_hours)),
                            },
                        );
                        m.wrapped(&note, TypeRole::Label, c.overlay_quiet_ink);
                        m.boxed(build::row(c.menu_item_gap), |m| {
                            if link(m, Id::new("export whole history"), FULL_HISTORY) {
                                edit(ExportConfig { from: job.extent.first, to: job.extent.last, ..config });
                            }
                            if job.framed.hour < config.to && link(m, Id::new("export from now"), FROM_NOW) {
                                edit(ExportConfig { from: job.framed.hour, ..config });
                            }
                        });
                    });
                    if let Some(Picked::Range(from, to)) = calendar::calendar_in(m, range_id, &f.bounds, f.playhead, calendar::APPLY) {
                        edit(ExportConfig { from, to, ..config });
                    }
                });
                group(m, SPEED_GROUP, |m| {
                    let cadence = f.shown.summary.map(|summary| &summary.cadence);
                    let per = cadence.map_or_else(
                        || MISSING.to_owned(),
                        |cadence| {
                            if cadence.hours_per_frame >= 1.0 {
                                format!("{} hours a frame", trimmed(cadence.hours_per_frame))
                            } else if cadence.hours_per_frame > 0.0 {
                                format!("{} frames an hour", trimmed(1.0 / cadence.hours_per_frame))
                            } else {
                                MISSING.to_owned()
                            }
                        },
                    );
                    row(m, SPEED, None, |m| {
                        if let Some(speed) = number(m, Id::new("export speed"), SPEED, trimmed(config.hours_per_second), c.export_number_width).and_then(|text| text.parse::<f64>().ok()).filter(|speed| speed.is_finite()) {
                            edit(ExportConfig { hours_per_second: speed, ..config });
                        }
                    });
                    m.boxed(Style { padding: taffy::Rect { left: length(m.kit.menu.pad_x), right: length(m.kit.menu.pad_x), top: length(0.0), bottom: length(m.kit.menu.pad_y) }, ..build::row(c.menu_item_gap) }, |m| {
                        m.text(&per, TypeRole::Label, c.overlay_quiet_ink);
                        if let Some(suggested) = cadence.and_then(|cadence| cadence.suggested_hours_per_second) {
                            m.text("·", TypeRole::Label, c.overlay_quiet_ink);
                            if link(m, Id::new("export snap"), &format!("{SNAP} {}", trimmed(suggested))) {
                                edit(ExportConfig { hours_per_second: suggested, ..config });
                            }
                        }
                    });
                    hair(m, true);
                    row(m, if matches!(config.output, Output::Loop(_)) { LENGTH } else { DURATION }, None, |m| {
                        let shown = f.shown.summary.map_or_else(|| MISSING.to_owned(), |summary| clock(summary.output_seconds));
                        if let (Some(seconds), Some(summary)) = (number(m, Id::new("export duration"), DURATION, shown, c.export_number_width).as_deref().and_then(read_clock), f.shown.summary)
                            && let Some(speed) = speed_for(seconds, &config, summary)
                        {
                            edit(ExportConfig { hours_per_second: speed, ..config });
                        }
                    });
                });
                group(m, QUALITY, |m| {
                    row(m, FRAME_RATE, None, |m| creator::frame_rate(m, job, &mut edit));
                    hair(m, true);
                    row(m, QUALITY, f.shown.encoder, |m| {
                        let qualities = [Quality::Standard, Quality::High, Quality::Max];
                        let shown = qualities.iter().position(|quality| *quality == config.quality);
                        if let Some(at) = m.segments(Id::new("export quality"), &Segments::new(QUALITY, &["Standard", "High", "Maximum"], shown)) {
                            edit(ExportConfig { quality: qualities[at], ..config });
                        }
                    });
                });
            }
        }
        let map = matches!(job.target, Target::Map);
        let pinned = pinned(f.app, job);
        group(m, OPTIONS, |m| {
            let mut first = true;
            let mut next = |m: &mut Menu<'_>| {
                if !std::mem::take(&mut first) {
                    hair(m, true);
                }
            };
            let video = config.output == Output::Video;
            if video {
                next(m);
                if let Some(skip) = row(m, SKIP_GAPS, None, |m| m.switch(Id::new("export skip gaps"), config.skip_gaps, SKIP_GAPS, Availability::Open)).to {
                    edit(ExportConfig { skip_gaps: skip, ..config });
                }
                if config.skip_gaps {
                    next(m);
                    let held = row(m, CUT_CARD, None, |m| number(m, Id::new("export cut card"), CUT_CARD, trimmed(config.cut_card_seconds), c.export_number_width));
                    if let Some(seconds) = held.and_then(|text| text.parse::<f64>().ok()).filter(|seconds| seconds.is_finite()) {
                        edit(ExportConfig { cut_card_seconds: seconds.clamp(*CUT_SECONDS.start(), *CUT_SECONDS.end()), ..config });
                    }
                }
            }
            next(m);
            if let Some(stamp) = row(m, DATE_STAMP, None, |m| m.switch(Id::new("export date stamp"), config.date_stamp, DATE_STAMP, Availability::Open)).to {
                edit(ExportConfig { date_stamp: stamp, ..config });
            }
            if !map {
                next(m);
                let h = config.header;
                let toggles: [(&str, bool, fn(&mut app_state::export::Header)); 4] = [
                    (HEADER_TITLE, h.title, |h| h.title = !h.title),
                    (HEADER_COUNTRY, h.country, |h| h.country = !h.country),
                    (HEADER_PATH, h.path, |h| h.path = !h.path),
                    (HEADER_TOTAL, h.total, |h| h.total = !h.total),
                ];
                let flipped = row(m, HEADER, None, |m| {
                    let mut flipped = None;
                    for (at, (label, on, _)) in toggles.iter().enumerate() {
                        let kind = if *on { crate::components::Kind::Secondary } else { crate::components::Kind::Quiet };
                        let button = m.button_as(Id::new(("export header", at)), kind, crate::components::Size::Small, None, label, true);
                        button.widget_info(|| {
                            let mut info = WidgetInfo::labeled(WidgetType::Checkbox, true, *label);
                            info.selected = Some(*on);
                            info
                        });
                        if button.clicked() {
                            flipped = Some(at);
                        }
                    }
                    flipped
                });
                if let Some(at) = flipped {
                    let mut header = h;
                    (toggles[at].2)(&mut header);
                    edit(ExportConfig { header, ..config });
                }
            }
            if map && video {
                next(m);
                row(m, MAP_AUDIO, None, |m| m.switch(Id::new("export audio"), false, MAP_AUDIO, Availability::Held(app_base::export_meta::NO_MAP_AUDIO)));
            }
            if let Some(note) = pinned {
                next(m);
                let flip = row(m, FOLLOW_PINNED, Some(PINNED_TIME), |m| m.switch(Id::new("export follow"), config.follow_pinned, FOLLOW_PINNED, Availability::Open));
                m.ctx().accesskit_node_builder(flip.response.id, |node| node.set_description(note));
                let _ = crate::components::reason_tip(flip.response, &m.kit, note);
                if let Some(follow) = flip.to {
                    edit(ExportConfig { follow_pinned: follow, ..config });
                }
            }
        });
        if let Some(why) = app_base::export_meta::refused(job) {
            m.status(Id::new("export refused"), &crate::components::Status::failed(refused_title(why)).reason(why));
        } else if let Some(why) = creator::held_reason(f) {
            m.status(Id::new("export held"), &crate::components::Status::failed(creator::SIZE_LIMIT).reason(&why));
        }
        if let Exporting::Done { warnings, .. } = f.app.export().state()
            && !warnings.is_empty()
        {
            let count = warnings.len().to_string();
            let technical = warnings.join("\n");
            let shown = crate::components::Status::new(crate::components::StatusTone::Warning, EXPORTED_WITH_WARNINGS).quantity(&count).details(&technical);
            let press = m.status(Id::new("export warnings"), &shown);
            acts.extend(crate::components::status_act(press, &shown, || None));
        }
    });
    acts.extend(edits.into_iter().map(|next| export(ExportEvent::Edit(next))));
}

fn trimmed(value: f64) -> String {
    let shown = format!("{value:.2}");
    shown.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn cropped(m: &mut Menu<'_>, job: &Job, response: &egui::Response, acts: &mut Vec<Act>) {
    let kit = m.kit.clone();
    let rect = response.rect;
    let key = Id::new("export crop drag");
    let held: Option<(Crop, bool)> = m.ctx().data(|data| data.get_temp(key));
    let output = [job.config.width, job.config.height];
    let mut crop = held.map_or(job.config.crop, |(crop, _)| crop);
    let at = |crop: Crop| egui::Rect::from_min_size(rect.min + egui::vec2(crop.x * rect.width(), crop.y * rect.height()), egui::vec2(crop.width * rect.width(), crop.height * rect.height()));
    let handle = egui::Rect::from_center_size(at(crop).max, egui::Vec2::splat(kit.c.export_crop_handle_hit));
    if response.drag_started() {
        let resizing = response.interact_pointer_pos().is_some_and(|pointer| handle.contains(pointer));
        m.ctx().data_mut(|data| data.insert_temp(key, (crop, resizing)));
    }
    if response.dragged()
        && let Some((_, resizing)) = held
    {
        let delta = response.drag_delta() / rect.size();
        crop = if resizing {
            let aspect = output[0] as f32 / output[1].max(1) as f32 * rect.height() / rect.width();
            let height = crop.height + delta.y;
            Crop { width: height * aspect, height, ..crop }
        } else {
            Crop { x: crop.x + delta.x, y: crop.y + delta.y, ..crop }
        }
        .normalized();
        m.ctx().data_mut(|data| data.insert_temp(key, (crop, resizing)));
    }
    if response.drag_stopped() {
        m.ctx().data_mut(|data| data.remove::<(Crop, bool)>(key));
        if crop != job.config.crop {
            acts.push(export(ExportEvent::Edit(ExportConfig { crop, ..job.config })));
        }
    }
    let painter = m.ui.painter_at(rect);
    let ink = kit.ink(kit.c.primary_band);
    painter.rect_stroke(at(crop), kit.radius(kit.c.control_radius), egui::Stroke::new(kit.c.control_stroke, ink), egui::StrokeKind::Inside);
    painter.rect_filled(egui::Rect::from_center_size(at(crop).max, egui::Vec2::splat(kit.c.export_crop_handle_size)), kit.radius(kit.c.round_radius), ink);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Panes {
    Beside,
    Turns,
}

impl Panes {
    fn of(preview_width: f32, least: f32) -> Self {
        if preview_width >= least { Panes::Beside } else { Panes::Turns }
    }
}

fn fit(room: Vec2, size: [u32; 2]) -> Vec2 {
    let aspect = size[0].max(1) as f32 / size[1].max(1) as f32;
    let width = room.x.min(room.y * aspect).max(0.0);
    Vec2::new(width, width / aspect)
}

fn preview_pane(m: &mut Menu<'_>, f: &Form<'_>, preview: Option<&Preview>, room: Vec2, acts: &mut Vec<Act>) {
    let (job, shown) = (f.job, f.shown);
    let c = m.kit.c;
    let map = matches!(job.target, Target::Map);
    let pane = Style { padding: build::pad(c.export_preview_pad, c.export_preview_pad), justify_content: JustifyContent::CENTER, align_items: AlignItems::CENTER, ..build::grow(build::column(c.popover_gap)) };
    let at = m.add(pane, Kind::Fill { role: c.overlay_ground, radius: 0.0, opacity: 1.0 });
    m.inside(at, |m| {
        let tools = map && preview.is_some() && job.framed.camera.mode != app_state::export::CameraMode::Follow;
        if tools {
            m.boxed(build::row(c.menu_item_gap), |m| {
                let whole = matches!(preview, Some(Preview::Whole | Preview::RenderingWhole(_)));
                if m.button_as(Id::new("export crop mode"), ButtonKind::Quiet, ButtonSize::Small, None, if whole { OUTPUT_FRAME } else { ADJUST_CROP }, true).clicked() {
                    acts.push(export(if whole { ExportEvent::Preview } else { ExportEvent::PreviewWhole }));
                }
                if m.button_as(Id::new("export fit aspect"), ButtonKind::Quiet, ButtonSize::Small, None, FIT_ASPECT, true).clicked() {
                    let crop = Crop::fit(job.source(), [job.config.width, job.config.height]);
                    if crop != job.config.crop {
                        acts.push(export(ExportEvent::Edit(ExportConfig { crop, ..job.config })));
                    }
                }
                if !job.config.crop.is_full() && m.button_as(Id::new("export reset crop"), ButtonKind::Quiet, ButtonSize::Small, None, RESET_CROP, true).clicked() {
                    acts.push(export(ExportEvent::Edit(ExportConfig { crop: Crop::FULL, ..job.config })));
                }
            });
        }
        let whole = matches!(preview, Some(Preview::Whole));
        let size = match (whole, shown.preview) {
            (true, Some(image)) => image.size,
            _ => [job.config.width, job.config.height],
        };
        let button = m.kit.button(crate::components::Size::Small).height;
        let tools_room = if tools { button + c.popover_gap } else { 0.0 };
        let timeline_room = if job.config.output == Output::Picture { 0.0 } else { button + c.popover_gap };
        let frame = fit(room - Vec2::new(0.0, tools_room + timeline_room + c.popover_gap + button), size);
        let radius = 0.0;
        let sense = if whole || map { Sense::click_and_drag() } else { Sense::hover() };
        let image = shown.preview.filter(|drawn| whole || u64::from(drawn.size[0]) * u64::from(size[1]) == u64::from(drawn.size[1]) * u64::from(size[0]));
        let (response, ()) = m.hit(Id::new("export preview frame"), Look::Bare, sense, Style { flex_direction: FlexDirection::Column, ..build::fixed(frame.x, frame.y) }, |m, _| {
            if image.is_none() {
                m.add(Style { flex_grow: 1.0, ..Default::default() }, Kind::Hatch { radius });
            }
            creator::reset_button(m, job, whole, acts);
        });
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Image, true, PREVIEW));
        let rendering = matches!(preview, Some(Preview::Stale | Preview::Rendering(_) | Preview::RenderingWhole(_)));
        if let Some(image) = image {
            let tint = if preview.is_some() && !rendering { egui::Color32::WHITE } else { egui::Color32::WHITE.gamma_multiply(c.disabled_opacity) };
            m.ui.painter().image(image.texture, response.rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), tint);
        }
        if whole {
            cropped(m, job, &response, acts);
        } else if map && preview.is_some() {
            creator::gestures(m, (job, f.app.keymap()), &creator::Pane { frame: response.rect, size }, &response, acts);
        }
        creator::timeline(m, f, frame.x, matches!(preview, Some(Preview::Shown)), acts);
        let framing = match (job.target.clone(), job.config.framing) {
            (Target::Page(_), Framing::FullPage) => format!(" · {FULL_PAGE}"),
            (Target::Page(_), _) => format!(" · {VIEWPORT}"),
            _ => String::new(),
        };
        let displayed = image.filter(|_| !rendering).map_or_else(|| job.preview_hour(), |image| image.hour);
        let hour = widget_core::date::format_date_time(displayed);
        let caption = preview_caption(&hour, job.config.width, job.config.height, &framing);
        let needed = creator::needed(&job.framed.camera).filter(|_| map);
        let state = match (&needed, preview) {
            (Some(needed), _) => needed.title.to_owned(),
            (None, Some(Preview::Failed(_))) => PREVIEW_UNAVAILABLE.to_owned(),
            (None, _) if rendering => format!("{RENDERING_PREVIEW} · {hour}"),
            (None, _) => caption.clone(),
        };
        m.ctx().accesskit_node_builder(response.id, |node| node.set_description(state));
        if let Some(needed) = needed {
            let shown = crate::components::Status::new(crate::components::StatusTone::Warning, needed.title).action(needed.action);
            if m.status(Id::new("export needs"), &shown) == Some(crate::components::Press::Action) {
                creator::open_selector(&m.ctx(), &needed);
            }
            return;
        }
        if let Some(Preview::Failed(why)) = preview {
            let shown = chrome_controls::status::failure(PREVIEW_UNAVAILABLE, RETRY, why);
            let press = m.status(Id::new("export preview failed"), &shown);
            acts.extend(crate::components::status_act(press, &shown, || Some(export(ExportEvent::Preview))));
            return;
        }
        if rendering {
            let busy = crate::components::Status::new(crate::components::StatusTone::Busy, RENDERING_PREVIEW).quantity(&hour);
            let _ = m.status(Id::new("export preview rendering"), &busy);
            return;
        }
        m.text(&caption, TypeRole::Label, c.overlay_quiet_ink);
    });
}

fn preview_caption(hour: &str, width: u32, height: u32, framing: &str) -> String {
    format!("{PREVIEW} · {hour} · {width} × {height}{framing}")
}

fn head(m: &mut Menu<'_>, crumbs: &[String]) -> bool {
    let c = m.kit.c;
    let style = Style { size: Size { width: auto(), height: length(c.export_head_height) }, padding: taffy::Rect { left: length(c.export_preview_pad), right: length(m.kit.menu.compact_pad + m.kit.menu.compact_pad), top: length(0.0), bottom: length(0.0) }, ..build::row(c.menu_item_gap + c.menu_item_gap) };
    m.boxed(style, |m| {
        m.text(EXPORT, TypeRole::Body, c.overlay_quiet_ink);
        for (at, crumb) in crumbs.iter().enumerate() {
            m.icon(Icon::ChevronRight, c.chevron_icon_size, c.overlay_quiet_ink, false);
            m.text(crumb, if at + 1 == crumbs.len() { TypeRole::BodyStrong } else { TypeRole::Body }, if at + 1 == crumbs.len() { c.overlay_ink } else { c.overlay_quiet_ink });
        }
        m.filler();
        m.icon_button(Id::new("export close"), Icon::Close, CLOSE, false, Availability::Open).clicked()
    })
}

fn summary(job: &Job, shown: &Shown<'_>) -> String {
    let config = job.config;
    let sized = |summary: &ScheduleSummary| match config.output {
        Output::Video => {
            let size = [config.width, config.height];
            let bytes = video_export::size_plan::uncapped_bytes(app_base::export_plan::quality(config.quality), size, config.fps.per_second(), summary.output_seconds, app_base::export_plan::audio_bps(&config));
            let bytes = config.size_limit.map_or(bytes, |limit| bytes.min(limit * video_export::size_plan::MB * video_export::size_plan::HEADROOM));
            format!(" · {}", app_state::export::megabytes_estimate(bytes / video_export::size_plan::MB))
        }
        _ => String::new(),
    };
    match (job.config.output, shown.summary) {
        (Output::Video | Output::Loop(_), Some(summary)) => format!("{} Frames · {}{}", grouped(summary.total_frames), clock(summary.output_seconds), sized(summary)),
        (Output::Picture, _) => format!("{PICTURE} · {} × {}", job.config.width, job.config.height),
        (Output::Video | Output::Loop(_), None) => match shown.counts {
            Some((frames, seconds)) => format!("{} Frames · {}", grouped(frames), clock(seconds)),
            None => MISSING.to_owned(),
        },
    }
}

fn bar(m: &mut Menu<'_>, fraction: f32) {
    let c = m.kit.c;
    m.boxed(Style { size: Size { width: auto(), height: length(c.export_progress_height) }, ..Default::default() }, |m| {
        m.span(0.0, 1.0, c.export_progress_height, c.tab_track_band, true);
        m.span(0.0, fraction, c.export_progress_height, c.primary_band, true);
    });
}

fn foot(m: &mut Menu<'_>, app: &App, shown: &Shown<'_>, held: Option<String>, acts: &mut Vec<Act>) {
    let c = m.kit.c;
    let state = app.export().state();
    let style = Style { size: Size { width: auto(), height: length(c.export_foot_height) }, padding: taffy::Rect { left: length(c.export_preview_pad), right: length(m.kit.menu.popover_pad), top: length(0.0), bottom: length(0.0) }, ..build::row(c.popover_gap) };
    let ctx = m.ctx();
    m.boxed(style, |m| match state {
        Exporting::Idle => {}
        Exporting::Configuring { job, picking, .. } => {
            m.label(&summary(job, shown), TypeRole::Label, c.overlay_quiet_ink, false);
            if let Some(needed) = creator::needed(&job.framed.camera).filter(|_| matches!(job.target, Target::Map)) {
                m.label(needed.title, TypeRole::Label, c.warning_ink, false);
            }
            if m.button_as(Id::new("export cancel"), ButtonKind::Secondary, ButtonSize::Regular, None, CANCEL, true).clicked() {
                acts.push(export(ExportEvent::Dismiss));
            }
            let ready = picking.is_none() && held.is_none();
            let start = m.button_as(Id::new("export start"), ButtonKind::Primary, ButtonSize::Regular, None, START, ready);
            let start = match &held {
                Some(why) => crate::components::on_hover_tooltip(start, &m.kit, why, false),
                None => start,
            };
            if start.clicked() && ready {
                acts.push(export(ExportEvent::Start));
            }
        }
        Exporting::Running { progress, token, .. } => {
            let (phase, done) = progress_text(progress);
            let left = remaining(&ctx, token, progress.frame, progress.frames).map(|left| format!(" · {left}")).unwrap_or_default();
            m.boxed(build::grow(build::column(c.menu_item_gap + c.menu_item_gap)), |m| {
                m.boxed(build::row(c.popover_gap), |m| {
                    m.text(phase, TypeRole::LabelStrong, c.overlay_ink);
                    m.label(&format!("{done}{left}"), TypeRole::Label, c.overlay_quiet_ink, false);
                });
                bar(m, if progress.frames > 0 { progress.frame as f32 / progress.frames as f32 } else { 0.0 });
            });
            if m.button_as(Id::new("export cancel running"), ButtonKind::Secondary, ButtonSize::Regular, None, CANCEL_EXPORT, true).clicked() {
                acts.push(export(ExportEvent::Cancel));
            }
        }
        Exporting::Saving { .. } => {
            m.label(SAVING, TypeRole::LabelStrong, c.overlay_ink, false);
        }
        Exporting::Done { job, output, .. } => {
            m.icon(Icon::Check, m.kit.menu.icon, c.positive_ink, false);
            let name = output.file_name().map_or_else(|| output.display().to_string(), |name| name.to_string_lossy().into_owned());
            m.label(&format!("Saved {name}"), TypeRole::BodyStrong, c.overlay_ink, false);
            let _ = job;
            if m.button_as(Id::new("export reveal"), ButtonKind::Secondary, ButtonSize::Regular, None, REVEAL, true).clicked() {
                acts.push(export(ExportEvent::Reveal));
            }
            if m.button_as(Id::new("export done close"), ButtonKind::Primary, ButtonSize::Regular, None, CLOSE, true).clicked() {
                acts.push(export(ExportEvent::Dismiss));
            }
        }
        Exporting::Failed { why, partial, .. } => {
            let shown = chrome_controls::status::failure(EXPORT_FAILED, RETRY, why);
            m.icon(Icon::Alert, m.kit.menu.icon, c.negative_ink, false);
            let (title, ()) = m.hit(Id::new("export failed title"), Look::Bare, Sense::hover() | Sense::focusable_noninteractive(), build::grow(build::row(0.0)), |m, _| m.label(EXPORT_FAILED, TypeRole::BodyStrong, c.overlay_ink, false));
            title.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, EXPORT_FAILED));
            if let Some(reason) = shown.reason {
                m.ctx().accesskit_node_builder(title.id, |node| node.set_description(reason));
                crate::components::reason_tip(title, &m.kit, reason);
            }
            if shown.details.is_some() && m.button_as(Id::new("export details button"), ButtonKind::Quiet, ButtonSize::Regular, None, DETAILS, true).clicked() {
                acts.extend(crate::components::status_act(Some(crate::components::Press::Details), &shown, || None));
            }
            if let Some(through) = partial
                && m.button_as(Id::new("export partial"), ButtonKind::Secondary, ButtonSize::Regular, None, &format!("{SAVE_PARTIAL} ({})", widget_core::date::format_date_time(*through)), true).clicked()
            {
                acts.push(export(ExportEvent::SavePartial));
            }
            if m.button_as(Id::new("export failed close"), ButtonKind::Secondary, ButtonSize::Regular, None, CLOSE, true).clicked() {
                acts.push(export(ExportEvent::Dismiss));
            }
            if m.button_as(Id::new("export retry"), ButtonKind::Primary, ButtonSize::Regular, None, RETRY, true).clicked() {
                acts.push(export(ExportEvent::Retry));
            }
        }
        Exporting::Cancelled { .. } => {
            m.label(EXPORT_CANCELLED, TypeRole::BodyStrong, c.overlay_ink, false);
            if m.button_as(Id::new("export cancelled close"), ButtonKind::Secondary, ButtonSize::Regular, None, CLOSE, true).clicked() {
                acts.push(export(ExportEvent::Dismiss));
            }
            if m.button_as(Id::new("export cancelled retry"), ButtonKind::Primary, ButtonSize::Regular, None, RETRY, true).clicked() {
                acts.push(export(ExportEvent::Retry));
            }
        }
    });
}

fn done_toast(ctx: &egui::Context, kit: &Kit, output: &Path, acts: &mut Vec<Act>) {
    let name = output.file_name().map_or_else(|| output.display().to_string(), |name| name.to_string_lossy().into_owned());
    let text = format!("Saved {name}");
    let shown = Toast { id: Id::new("export done toast"), icon: Icon::Check, tone: kit.c.positive_ink, text: &text, action: Some(REVEAL), countdown: None, lasts: true };
    match toast(ctx, kit, &shown) {
        ToastOutcome::Shown => {}
        ToastOutcome::Action => {
            acts.push(export(ExportEvent::Reveal));
            acts.push(export(ExportEvent::Dismiss));
        }
        ToastOutcome::Closed | ToastOutcome::Expired => acts.push(export(ExportEvent::Dismiss)),
    }
}

pub fn match_view(target: Option<&Target>, spots: &[crate::arrange::Spot], view: Vec2) -> Vec2 {
    match target {
        Some(Target::Widget(_, id)) => spots.iter().find(|spot| spot.placement == *id).map_or(view, |spot| spot.rect.size()),
        Some(Target::Page(_) | Target::Map) | None => view,
    }
}

pub fn draw(ctx: &egui::Context, kit: &Kit, app: &App, shown: &Shown<'_>, viewport: Option<[u32; 2]>, acts: &mut Vec<Act>) {
    let Some(job) = job_of(app) else { return };
    let state = app.export().state();
    if app.export().behind() {
        if let Exporting::Done { output, .. } = state {
            done_toast(ctx, kit, output, acts);
        }
        return;
    }
    let preview = match state {
        Exporting::Configuring { preview, .. } => {
            if let Some(view) = viewport.filter(|view| job.framed.viewport != Some(*view) && !view.contains(&0)) {
                acts.push(export(ExportEvent::Viewport(view)));
            }
            if *preview == Preview::Stale {
                acts.push(export(ExportEvent::Preview));
            }
            Some(preview)
        }
        _ => None,
    };
    let c = kit.c;
    let crumbs = crumbs(app.pages(), job);
    let label = format!("{EXPORT} {}", crumbs.join(" "));
    let size = crate::menu::modal::fitted(ctx, kit, Vec2::new(c.export_dialog_width, c.export_dialog_height));
    let running = matches!(state, Exporting::Running { .. } | Exporting::Saving { .. });
    let extent = job.extent;
    let reads = job.framed.reader.as_ref().map_or(app_state::layout::Reads::Shown, |reader| app_state::layout::Reads::Role(reader.role));
    let read = app.read_by(reads);
    let bounds = read.filter(|(branch, _)| branch.id == job.branch).map_or_else(|| CalendarBounds::from_extent(extent, &[]), |(branch, _)| CalendarBounds::from_branch(branch));
    let playhead = read.and_then(|(_, now)| now);
    let form_state = Form { app, job, shown, bounds, playhead };
    let body_height = (size.y - c.export_head_height - c.export_foot_height - c.control_stroke - c.control_stroke).max(0.0);
    let pads = c.export_preview_pad + c.export_preview_pad;
    let beside = Vec2::new(size.x - c.export_form_width - c.control_stroke - pads, body_height - pads);
    let panes = Panes::of(beside.x, c.export_preview_min_width);
    let pane_key = Id::new("export pane shown");
    let previewing = panes == Panes::Turns && ctx.data(|data| data.get_temp::<bool>(pane_key)).unwrap_or(false);
    let dimmed = running || !matches!(state, Exporting::Configuring { .. });
    let form_pane = |m: &mut Menu<'_>, width: Option<f32>, height: f32, acts: &mut Vec<Act>| {
        let grow = if width.is_some() { 0.0 } else { 1.0 };
        let width = width.map_or_else(auto, length);
        m.boxed(Style { size: Size { width, height: length(height) }, flex_grow: grow, ..build::column(0.0) }, |m| {
            m.scroll(Id::new("export form scroll"), height, |m| {
                m.boxed(Style { padding: build::pad(kit.menu.popover_pad + c.menu_item_gap, kit.menu.popover_pad + c.menu_item_gap), ..build::column(0.0) }, |m| m.dimmed(dimmed, |m| form(m, &form_state, acts)));
            });
        });
    };
    let mut close = false;
    let out = modal(ctx, kit, &Modal { id: Id::new("export dialog"), label: &label, width: size.x, height: Some(size.y), radius: Some(c.overlay_radius) }, |m| {
        close = head(m, &crumbs);
        hair(m, true);
        match panes {
            Panes::Beside => {
                m.boxed(Style { size: Size { width: auto(), height: length(body_height) }, align_items: AlignItems::STRETCH, ..build::row(0.0) }, |m| {
                    preview_pane(m, &form_state, preview, beside, acts);
                    hair(m, false);
                    form_pane(m, Some(c.export_form_width), body_height, acts);
                });
            }
            Panes::Turns => {
                let switch = Style { size: Size { width: auto(), height: length(c.export_head_height) }, padding: build::pad(c.export_preview_pad, 0.0), justify_content: JustifyContent::CENTER, align_items: AlignItems::STRETCH, ..build::column(0.0) };
                let chosen = m.boxed(switch, |m| m.segments(Id::new("export panes"), &Segments::new(PANES, &[SETTINGS_PANE, PREVIEW], Some(usize::from(previewing))).full()));
                if let Some(at) = chosen {
                    m.ctx().data_mut(|data| data.insert_temp(pane_key, at == 1));
                }
                hair(m, true);
                let height = (body_height - c.export_head_height - c.control_stroke).max(0.0);
                m.boxed(Style { size: Size { width: auto(), height: length(height) }, align_items: AlignItems::STRETCH, ..build::row(0.0) }, |m| {
                    if previewing {
                        preview_pane(m, &form_state, preview, Vec2::new(size.x - pads, height - pads), acts);
                    } else {
                        form_pane(m, None, height, acts);
                    }
                });
            }
        }
        hair(m, true);
        let mixed = app.campaigns().shown_role().and_then(|shown| job.source_role(app.pages(), shown).err());
        let held = mixed.map(str::to_owned).or_else(|| creator::held_reason(&form_state)).or_else(|| job.framed.camera.refusal().map(str::to_owned));
        foot(m, app, shown, held, acts);
    });
    if close || out.dismissed {
        crate::menu::modal::closed(ctx, Id::new("export dialog"));
        calendar::close(ctx, Id::new("export range"));
        acts.push(export(if running { ExportEvent::Hide } else { ExportEvent::Dismiss }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn figures_read_the_way_the_dialog_shows_them() {
        assert_eq!(grouped(53_991_u32), "53,991");
        assert_eq!(grouped(64_784_u32), "64,784");
        assert_eq!(grouped(999_u32), "999");
        assert_eq!(grouped(1_000_000_u32), "1,000,000");
        assert_eq!(clock(900.0), "15:00");
        assert_eq!(clock(61.4), "1:01");
        assert_eq!(read_clock("15:00"), Some(900.0));
        assert_eq!(read_clock("90"), Some(90.0));
        assert_eq!(read_clock("0:00"), None);
        assert_eq!(read_clock("soon"), None);
        assert_eq!(trimmed(72.0), "72");
        assert_eq!(trimmed(1.25), "1.25");
        use app_state::export::{LoopFormat, Seam};
        use video_export::schedule::{Gap, GapKind, ScheduleRequest, Span, build_schedule};
        let config = ExportConfig { output: Output::Loop(LoopFormat::Gif), seam: Seam::PingPong, loop_fps: 10, ..ExportConfig::new(playback_clock::Extent { first: 0, last: 46 }) };
        let forward = build_schedule(
            &[Span { first: 0, last: 20 }, Span { first: 26, last: 46 }],
            &[Gap { first: 21, last: 25, kind: GapKind::Recording }],
            &ScheduleRequest { from_hour: 0, to_hour: 46, fps: 10, hours_per_second: 20.0, skip_gaps: true, cut_card_seconds: 1.0 },
        ).unwrap();
        assert_eq!(speed_for(6.2, &config, &forward.summary), Some(10.0), "the return trip repeats the cut card and skips the two endpoints");
    }

    #[test]
    fn match_the_view_is_the_widget_as_drawn_so_an_expanded_widget_exports_at_its_expanded_size() {
        use app_state::layout::{PageId, PlacementId};
        let spot = |placement: u32, size: Vec2| crate::arrange::Spot { placement: PlacementId(placement), title: "Army Size".into(), rect: egui::Rect::from_min_size(egui::pos2(244.0, 142.0), size), controls: Default::default(), table: None, drilled: None, held: Vec::new(), drawn_view: None, sibling: None };
        let view = Vec2::new(1380.0, 882.0);
        let widget = Target::Widget(PageId("army".into()), PlacementId(3));
        let tile = [spot(2, Vec2::new(300.0, 200.0)), spot(3, Vec2::new(442.0, 268.0))];
        assert_eq!(match_view(Some(&widget), &tile, view), Vec2::new(442.0, 268.0), "a restored widget matches its tile");
        let expanded = [spot(3, Vec2::new(1356.0, 858.0))];
        assert_eq!(match_view(Some(&widget), &expanded, view), Vec2::new(1356.0, 858.0), "an expanded widget matches the area it fills");
        assert_eq!(match_view(Some(&Target::Page(PageId("army".into()))), &expanded, view), view, "a page matches the view, whatever is expanded");
        assert_eq!(match_view(Some(&Target::Map), &expanded, view), view);
        assert_eq!(match_view(Some(&widget), &[], view), view, "a widget not drawn falls back to the view");
    }


    type Node = (String, Option<egui::Pos2>, egui::accesskit::Role, Option<String>);

    fn exporting_app() -> App {
        let mut app = crate::chrome::tests::listed_app(&["alpha"], &["alpha"]);
        assert!(app.step(AppEvent::ExportOf(Target::Map)).applied(), "the export opens");
        app
    }

    #[test]
    fn follow_time_is_offered_only_for_pins_in_the_selected_widgets() {
        use app_state::frame::FramesEvent;
        use app_state::layout::Change;
        let mut app = crate::chrome::tests::listed_app(&["alpha"], &["alpha"]);
        let page = app.pages().shown().clone();
        let widgets = app.pages().placements();
        let (fixed, moving) = (widgets[0].id, widgets[1].id);
        assert!(app.step(AppEvent::Frames(FramesEvent::Set(fixed, Change::Time(TimeMode::Pin(3))))).applied());
        app.step(AppEvent::ExportOf(Target::Page(page)));
        let Exporting::Configuring { mut job, .. } = app.export().state().clone() else { panic!() };
        job.config.shape = Shape::Tall;
        job.framed.layout.widgets = vec![fixed];
        assert_eq!(pinned(&app, &job), Some(PINNED_PAGE));
        job.framed.layout.widgets = vec![moving];
        assert_eq!(pinned(&app, &job), None);
        job.target = Target::Widget(app.pages().shown().clone(), moving);
        assert_eq!(pinned(&app, &job), None);
        let drawn = app_state::layout::Placement { time: TimeMode::Pin(9), ..app.pages().placements().iter().find(|placement| placement.id == moving).expect("the moving widget").clone() };
        job.framed.drill = Some(app_state::export::Drill { path: vec!["h:9".into()], title: "9 Jan".into(), drawn: Some(drawn) });
        assert_eq!(pinned(&app, &job), Some(PINNED_WIDGET), "a drill drawn by another view at a pinned hour is what the export draws, so it warns");
    }

    fn drawn(ctx: &egui::Context, kit: &Kit, app: &App, shown: &Shown<'_>, size: (f32, f32), events: Vec<egui::Event>) -> (Vec<Act>, Vec<Node>) {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size.0, size.1));
        let mut acts = Vec::new();
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| draw(ui.ctx(), kit, app, shown, None, &mut acts));
        out.textures_delta.clear();
        let nodes = out.platform_output.accesskit_update.map(|update| {
            update.nodes.iter().filter_map(|(_, node)| node.label().map(|label| (label.to_owned(), node.bounds().map(|at| egui::pos2(((at.x0 + at.x1) / 2.0) as f32, ((at.y0 + at.y1) / 2.0) as f32)), node.role(), node.description().map(str::to_owned)))).collect()
        });
        (acts, nodes.unwrap_or_default())
    }

    fn settled(ctx: &egui::Context, kit: &Kit, app: &App, size: (f32, f32)) -> Vec<Node> {
        for _ in 0..3 {
            drawn(ctx, kit, app, &Shown::default(), size, Vec::new());
        }
        drawn(ctx, kit, app, &Shown::default(), size, Vec::new()).1
    }

    #[test]
    fn a_narrow_dialog_shows_its_settings_and_its_preview_in_turn_and_its_footer_stays_in_reach() {
        let app = exporting_app();
        let shows = |nodes: &[Node], label: &str| nodes.iter().any(|(at, ..)| at == label);
        let preview_frame = |nodes: &[Node]| nodes.iter().any(|(at, _, role, _)| at == PREVIEW && *role == egui::accesskit::Role::Image);
        let in_reach = |nodes: &[Node], label: &str, size: (f32, f32)| nodes.iter().any(|(at, centre, ..)| at == label && centre.is_some_and(|centre| centre.x < size.0 && centre.y < size.1));
        let wide = (1920.0, 1080.0);
        let (styled, ctx) = crate::popovers::tests::kit_and_context();
        let kit = Kit::new(&styled.tokens, &styled.styles, true);
        let both = settled(&ctx, &kit, &app, wide);
        assert!(preview_frame(&both) && shows(&both, VIDEO), "a wide window shows the preview beside the settings");
        assert!(!shows(&both, SETTINGS_PANE), "with room for both there is nothing to switch");
        let narrow = (800.0, 600.0);
        let (styled, ctx) = crate::popovers::tests::kit_and_context();
        let kit = Kit::new(&styled.tokens, &styled.styles, true);
        let settings = settled(&ctx, &kit, &app, narrow);
        assert!(shows(&settings, SETTINGS_PANE) && shows(&settings, VIDEO) && !preview_frame(&settings), "a narrow window opens on the settings, with a switch to the preview");
        assert!(in_reach(&settings, START, narrow) && in_reach(&settings, CANCEL, narrow), "and its footer is in the window");
        let switch = settings.iter().find(|(at, _, role, _)| at == PREVIEW && *role != egui::accesskit::Role::Image).and_then(|(_, centre, ..)| *centre).expect("the Preview switch");
        let press = |pressed| egui::Event::PointerButton { pos: switch, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        drawn(&ctx, &kit, &app, &Shown::default(), narrow, vec![egui::Event::PointerMoved(switch), press(true)]);
        drawn(&ctx, &kit, &app, &Shown::default(), narrow, vec![press(false)]);
        let preview = settled(&ctx, &kit, &app, narrow);
        assert!(preview_frame(&preview) && !shows(&preview, VIDEO), "the switch shows the preview in the settings' place");
        assert!(in_reach(&preview, START, narrow) && in_reach(&preview, CANCEL, narrow), "with the same footer");
    }

    #[test]
    fn the_preview_tells_a_rendered_frame_and_its_hour_from_a_render_at_a_new_hour_and_from_a_missing_prerequisite() {
        let mut app = exporting_app();
        let (styled, ctx) = crate::popovers::tests::kit_and_context();
        let kit = Kit::new(&styled.tokens, &styled.styles, true);
        let size = (1920.0, 1080.0);
        let says = |nodes: &[Node], text: &str| nodes.iter().any(|(label, .., description)| label.contains(text) || description.as_deref().is_some_and(|description| description.contains(text)));
        let token = |effects: Vec<app_state::app::AppEffect>| effects.into_iter().find_map(|effect| match effect {
            app_state::app::AppEffect::Export(app_state::export::ExportEffect::RenderPreview { token, .. }) => Some(token),
            _ => None,
        }).expect("a preview is rendered");
        let hour = |app: &App| widget_core::date::format_date_time(job_of(app).expect("the job").preview_hour());
        let first = token(app.step(AppEvent::Export(ExportEvent::Preview)).effects());
        let rendering = settled(&ctx, &kit, &app, size);
        assert!(says(&rendering, RENDERING_PREVIEW), "a render in flight says so: {rendering:?}");
        app.step(AppEvent::Export(ExportEvent::PreviewShown { token: first }));
        let rendered = settled(&ctx, &kit, &app, size);
        assert!(says(&rendered, &format!("{PREVIEW} · {}", hour(&app))) && !says(&rendered, RENDERING_PREVIEW), "a rendered frame names its hour: {rendered:?}");
        let later = job_of(&app).expect("the job").preview_hour() + 24 * 30;
        app.step(AppEvent::Export(ExportEvent::Seek(later)));
        let next = token(app.step(AppEvent::Export(ExportEvent::Preview)).effects());
        let again = settled(&ctx, &kit, &app, size);
        let captioned = |nodes: &[Node]| nodes.iter().any(|(.., description)| description.as_deref().is_some_and(|description| description.starts_with(&format!("{PREVIEW} · "))));
        assert!(says(&again, RENDERING_PREVIEW) && says(&again, &hour(&app)) && !captioned(&again), "a render at a new hour names that hour and is pending, not the old frame's caption: {again:?}");
        app.step(AppEvent::Export(ExportEvent::PreviewShown { token: next }));
        let job = job_of(&app).expect("the job");
        let sampled = job.preview_hour() - 1;
        let image = app_base::ui_types::ExportPreview { texture: egui::TextureId::User(1), size: [job.config.width, job.config.height], hour: sampled };
        let shown = Shown { preview: Some(image), ..Shown::default() };
        let (_, rendered) = drawn(&ctx, &kit, &app, &shown, size, Vec::new());
        assert!(says(&rendered, &format!("{PREVIEW} · {}", widget_core::date::format_date_time(sampled))), "between samples the caption names the settled frame: {rendered:?}");
        let camera = app_state::export::CameraSpec { mode: app_state::export::CameraMode::Follow, country: None, country_slot: None, ..(*job_of(&app).expect("the job").framed.camera).clone() };
        app.step(AppEvent::Export(ExportEvent::Camera(camera)));
        let needs = settled(&ctx, &kit, &app, size);
        assert!(says(&needs, creator::NO_COUNTRY_TO_FOLLOW) && says(&needs, creator::CHOOSE_COUNTRY), "a missing prerequisite names itself and its action: {needs:?}");
        assert!(!says(&needs, RENDERING_PREVIEW), "and is not a render in flight");
    }

    #[test]
    fn the_header_and_file_name_use_the_pages_label_never_its_id() {
        let pages = app_state::pages::Pages::new(crate::catalogue::build(), None);
        let page = pages.document().pages.iter().find(|page| page.id.0 != pages.label(page)).expect("a built-in page whose id differs from its label");
        let label = pages.label(page).to_owned();
        let extent = playback_clock::Extent { first: 0, last: 500 };
        let job = Job { recording: app_state::session::RecordingId("r".into()), branch: 0, extent, target: Target::Page(page.id.clone()), config: ExportConfig::new(extent), destination: None, framed: app_state::export::Framed::default() };
        assert_eq!(crumbs(&pages, &job), vec![label.clone()]);
        assert_eq!(file_name(&pages, &job), format!("{label}.mp4"));
        let placement = page.layouts.iter().find(|layout| layout.id == page.current).and_then(|layout| layout.placements.first()).expect("a widget on the page");
        let widget = Job { target: Target::Widget(page.id.clone(), placement.id), ..job.clone() };
        let shown = crumbs(&pages, &widget);
        assert_eq!(shown.len(), 1, "{shown:?}: a widget's crumb goes from Export straight to its title");
        assert!(!shown.contains(&page.id.0), "{shown:?} names the raw id");
        assert!(file_name(&pages, &widget).starts_with(&format!("{label} - ")));
        let drill = app_state::export::Drill { path: vec!["r:land".into()], title: "Land Spending".into(), drawn: None };
        let drilled = Job { framed: app_state::export::Framed { drill: Some(drill), ..widget.framed.clone() }, ..widget };
        assert_eq!(crumbs(&pages, &drilled), vec!["Land Spending".to_owned()], "a drilled widget's export is named by its drilled title");
        assert_eq!(file_name(&pages, &drilled), format!("{label} - Land Spending.mp4"));
        assert_eq!(crumbs(&pages, &Job { target: Target::Map, ..job }), vec![crate::catalogue::MAP_TITLE.to_owned()]);
    }

    #[test]
    fn dragging_the_preview_scrubber_seeks_while_dragging_and_lands_on_the_last_hour() {
        let mut app = exporting_app();
        let (styled, ctx) = crate::popovers::tests::kit_and_context();
        let kit = Kit::new(&styled.tokens, &styled.styles, true);
        let size = (1920.0, 1080.0);
        let nodes = settled(&ctx, &kit, &app, size);
        let slider = nodes.iter().find(|(label, _, role, _)| label == "Preview Date" && *role == egui::accesskit::Role::Slider).and_then(|(_, centre, ..)| *centre).expect("the Preview Date slider");
        let start = egui::pos2(slider.x - 100.0, slider.y);
        let mid = egui::pos2(slider.x, slider.y);
        let end = egui::pos2(slider.x + 100.0, slider.y);
        let press = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        let sought = |acts: &[Act]| acts.iter().filter_map(|act| match act {
            Act::App(event) => match event.as_ref() {
                AppEvent::Export(ExportEvent::Seek(hour)) => Some(*hour),
                _ => None,
            },
            _ => None,
        }).collect::<Vec<_>>();
        let (acts_down, _) = drawn(&ctx, &kit, &app, &Shown::default(), size, vec![egui::Event::PointerMoved(start), press(start, true)]);
        for act in &acts_down {
            if let Act::App(event) = act {
                app.step((**event).clone());
            }
        }
        let (acts_mid, _) = drawn(&ctx, &kit, &app, &Shown::default(), size, vec![egui::Event::PointerMoved(mid)]);
        let mid_seeks = sought(&acts_mid);
        assert!(!mid_seeks.is_empty(), "dragging the preview slider must emit Seek while still dragging, not wait for release");
        for act in &acts_mid {
            if let Act::App(event) = act {
                app.step((**event).clone());
            }
        }
        let (acts_end, _) = drawn(&ctx, &kit, &app, &Shown::default(), size, vec![egui::Event::PointerMoved(end)]);
        let end_seeks = sought(&acts_end);
        assert!(!end_seeks.is_empty(), "continuing the drag must keep seeking to newer hours");
        assert!(end_seeks[0] > mid_seeks[0], "dragging forward must advance the preview hour: {} vs {}", end_seeks[0], mid_seeks[0]);
        for act in &acts_end {
            if let Act::App(event) = act {
                app.step((**event).clone());
            }
        }
        let expected = job_of(&app).expect("the job").preview_hour();
        let (acts_up, _) = drawn(&ctx, &kit, &app, &Shown::default(), size, vec![press(end, false)]);
        for act in &acts_up {
            if let Act::App(event) = act {
                app.step((**event).clone());
            }
        }
        assert_eq!(job_of(&app).expect("the job").preview_hour(), expected, "releasing the drag lands on the final hour");
    }
}
