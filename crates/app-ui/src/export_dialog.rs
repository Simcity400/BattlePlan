use std::path::Path;
use std::time::Instant;

use app_state::app::{App, AppEvent};
use app_state::export::{CUT_SECONDS, Crop, ExportConfig, ExportEvent, Exporting, Fps, Framing, Job, Output, Phase, Preview, Progress, Quality, Shape, Target};
use app_state::layout::TimeMode;
use egui::{Id, Sense, Vec2, WidgetInfo, WidgetType};
use scene_style::TypeRole;
use taffy::prelude::*;
use video_export::schedule::ScheduleSummary;

use crate::chrome::Act;
use crate::components::calendar::{self, CalendarBounds, End, Picked};
use crate::components::{AnchorRect, CloseReason, Kind as ButtonKind, Kit, PopoverAlign, PopoverConfig, Size as ButtonSize};
use crate::icons::Icon;
use crate::menu::build::{self, Menu};
use crate::menu::modal::{Modal, modal};
use crate::menu::toast::{Outcome as ToastOutcome, Toast, toast};
use crate::menu::{Kind, Look};

pub const EXPORT: &str = "Export";
pub const EXPORT_PAGE: &str = "Export";
pub const EXPORT_MAP: &str = "Export";
pub const EXPORT_WIDGET: &str = "Export Widget…";
pub use app_base::export_meta::{TITLE_PICTURE, TITLE_VIDEO};
pub const VIDEO: &str = "Video";
pub const PICTURE: &str = "Picture";
pub const LOOP: &str = "Loop";
pub const PREVIEW: &str = "Preview";
pub const START: &str = "Export…";
pub const CLOSE: &str = "Close";
pub const CANCEL: &str = "Cancel";
pub const CANCEL_EXPORT: &str = "Cancel Export";
pub const RETRY: &str = "Try Again";
pub const DETAILS: &str = "Details";
pub const REVEAL: &str = "Show In Folder";
pub const SAVE_PARTIAL: &str = "Save The Finished Part";
pub const SIZE: &str = "Size";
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
pub const SMALL_SCALE: f32 = 0.55;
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
const SECONDS_A_MINUTE: f64 = 60.0;

pub use app_base::ui_types::ExportShown as Shown;

fn export(event: ExportEvent) -> Act {
    Act::App(Box::new(AppEvent::Export(event)))
}

pub use app_base::export_meta::{crumbs, file_name, job_of};

pub fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (at, ch) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

pub fn clock(seconds: f64) -> String {
    let whole = seconds.max(0.0).round() as u64;
    format!("{}:{:02}", whole / 60, whole % 60)
}

pub fn read_clock(text: &str) -> Option<f64> {
    let text = text.trim();
    let seconds = match text.split_once(':') {
        Some((minutes, seconds)) => minutes.trim().parse::<f64>().ok()? * SECONDS_A_MINUTE + seconds.trim().parse::<f64>().ok()?,
        None => text.parse::<f64>().ok()?,
    };
    (seconds.is_finite() && seconds > 0.0).then_some(seconds)
}

pub fn refused_title(why: &str) -> &'static str {
    match why {
        app_base::export_meta::NO_MAP_AUDIO => MAP_AUDIO_UNAVAILABLE,
        app_base::export_meta::NO_AUDIO_SOURCE => NO_AUDIO_SOURCE,
        _ => CROP_MAP_ONLY,
    }
}

pub fn small_text_percent(scale: f32) -> String {
    format!("{}%", (scale * 100.0).round())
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
    let arrangement = app_state::layout::arranged(placements, job.config.width, app_base::export_meta::grid());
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

fn remaining(ctx: &egui::Context, token: &app_state::machine::Token, frame: u32, frames: u32) -> Option<String> {
    let key = Id::new(("export started", format!("{token:?}")));
    let started = ctx.data_mut(|data| *data.get_temp_mut_or_insert_with(key, Instant::now));
    if frame == 0 || frame >= frames {
        return None;
    }
    let left = started.elapsed().as_secs_f64() * f64::from(frames - frame) / f64::from(frame);
    Some(if left >= SECONDS_A_MINUTE { format!("about {} min left", (left / SECONDS_A_MINUTE).ceil()) } else { format!("about {} s left", left.ceil()) })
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
        Phase::Rendering if progress.frames > 0 => format!("{EXPORTING} {}%", (f64::from(progress.frame) * 100.0 / f64::from(progress.frames)).floor()),
        _ => EXPORTING.to_owned(),
    }
}

fn hair(m: &mut Menu<'_>, across: bool) {
    let stroke = m.kit.c.control_stroke;
    let size = if across { Size { width: auto(), height: length(stroke) } } else { Size { width: length(stroke), height: auto() } };
    m.add(Style { size, flex_shrink: 0.0, align_self: Some(AlignSelf::STRETCH), ..Default::default() }, Kind::Rule);
}

fn link(m: &mut Menu<'_>, id: Id, label: &str) -> bool {
    let c = m.kit.c;
    let style = Style { size: Size { width: auto(), height: length(c.button_small_height) }, padding: build::pad(c.button_small_pad_x, 0.0), align_items: AlignItems::CENTER, ..build::row(0.0) };
    let (response, ()) = m.hit(id, Look::Ghost { danger: false }, Sense::click(), style, |m, _| m.text(label, TypeRole::LabelStrong, scene_style::ColourRole::AccentInk));
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
    response.clicked()
}

fn group<R>(m: &mut Menu<'_>, title: &str, f: impl FnOnce(&mut Menu<'_>) -> R) -> R {
    let c = m.kit.c;
    m.boxed(build::column(c.menu_item_gap), |m| {
        m.boxed(Style { padding: build::pad(c.menu_item_gap, 0.0), ..build::row(0.0) }, |m| m.text(title, TypeRole::Label, c.group_ink));
        let radius = m.kit.tokens.radius.get(c.control_radius);
        let at = m.add(build::column(0.0), Kind::Fill { role: c.menu_control_band, radius, opacity: 1.0 });
        m.inside(at, f)
    })
}

fn row<R>(m: &mut Menu<'_>, title: &str, sub: Option<&str>, f: impl FnOnce(&mut Menu<'_>) -> R) -> R {
    let c = m.kit.c;
    let style = Style { min_size: Size { width: auto(), height: length(c.export_row_min_height) }, padding: build::pad(c.menu_row_pad_x, c.menu_row_pad_y), ..build::row(c.menu_row_gap) };
    m.boxed(style, |m| {
        m.boxed(build::grow(build::column(c.menu_item_gap)), |m| {
            m.label(title, TypeRole::Body, c.row_ink, false);
            if let Some(sub) = sub {
                m.label(sub, TypeRole::Label, c.overlay_quiet_ink, false);
            }
        });
        f(m)
    })
}

fn rows(m: &mut Menu<'_>, count: usize, mut each: impl FnMut(&mut Menu<'_>, usize)) {
    for at in 0..count {
        if at > 0 {
            hair(m, true);
        }
        each(m, at);
    }
}

fn covered_id() -> Id {
    Id::new("export fields covered")
}

fn number(m: &mut Menu<'_>, id: Id, name: &str, shown: String, width: f32) -> Option<String> {
    if m.ctx().data(|data| data.get_temp::<bool>(covered_id())).unwrap_or(false) {
        let c = m.kit.c;
        let style = Style { size: Size { width: length(width), height: length(c.field_height) }, padding: build::pad(c.field_pad_x, 0.0), align_items: AlignItems::CENTER, ..build::row(0.0) };
        let (held, ()) = m.hit(id.with("field"), Look::Field, Sense::hover(), style, |m, _| m.label(&shown, c.field_font, c.overlay_ink, false));
        held.widget_info(|| WidgetInfo::labeled(WidgetType::TextEdit, false, name));
        return None;
    }
    let held = m.ctx().data(|data| data.get_temp::<(String, String)>(id)).filter(|(at, _)| *at == shown);
    let mut text = held.map_or_else(|| shown.clone(), |(_, text)| text);
    let response = m.boxed(Style { size: Size { width: length(width), height: auto() }, ..build::row(0.0) }, |m| m.field(id.with("field"), &mut text, name, "", None));
    m.ctx().data_mut(|data| data.insert_temp(id, (shown.clone(), text.clone())));
    (response.lost_focus() && text.trim() != shown).then(|| text.trim().to_owned())
}

fn preset_label(config: &ExportConfig, viewport: Option<[u32; 2]>) -> String {
    let size = [config.width, config.height];
    let name = Shape::ALL.iter().flat_map(|shape| shape.sizes()).find(|(_, at)| *at == size).map(|(name, _)| *name).or_else(|| viewport.filter(|view| *view == size).map(|_| MATCH_VIEW)).unwrap_or(CUSTOM);
    format!("{name} · {} × {}", config.width, config.height)
}

fn presets(job: &Job) -> Vec<(String, [u32; 2])> {
    let mut all: Vec<(String, [u32; 2])> = job.config.shape.sizes().iter().map(|(name, size)| (format!("{name} · {} × {}", size[0], size[1]), *size)).collect();
    if let Some(view) = job.framed.viewport.filter(|_| job.config.shape == Shape::View) {
        let size = app_state::export::within(view, [app_state::export::LONG_SIDE, app_state::export::SHORT_SIDE]);
        all.push((format!("{MATCH_VIEW} · {} × {}", size[0], size[1]), size));
    }
    all
}

fn size_menu(m: &mut Menu<'_>, job: &Job, edit: &mut dyn FnMut(ExportConfig)) {
    let c = m.kit.c;
    let config = job.config;
    let id = Id::new("export size preset");
    let open_key = id.with("open");
    let ctx = m.ctx();
    let open = ctx.data(|data| data.get_temp::<bool>(open_key)).unwrap_or(false);
    let text = preset_label(&config, job.framed.viewport.map(|view| app_state::export::within(view, [app_state::export::LONG_SIDE, app_state::export::SHORT_SIDE])));
    let style = Style { size: Size { width: auto(), height: length(c.field_height) }, padding: build::pad(c.field_pad_x, 0.0), ..build::row(c.menu_row_gap) };
    let (response, ()) = m.hit(id, Look::Field, Sense::click(), style, |m, _| {
        m.text(&text, c.field_font, c.overlay_ink);
        m.icon(Icon::ChevronDown, c.chevron_icon_size, c.overlay_quiet_ink, false);
    });
    m.light(id, open);
    let spoken = format!("{SIZE}: {text}");
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, spoken.as_str()));
    let mut open = open ^ response.clicked();
    if open {
        let kit = m.kit.clone();
        let config_menu = PopoverConfig::new(id.with("menu"), AnchorRect::of(response.rect), SIZE).align(PopoverAlign::End).opener(Some(response.id));
        let out = crate::menu::popover(&ctx, &kit, config_menu, |pm| {
            for (at, (label, size)) in presets(job).into_iter().enumerate() {
                if pm.choice(id.with(("preset", at)), &label, [config.width, config.height] == size).clicked() {
                    edit(ExportConfig { width: size[0], height: size[1], ..config });
                    pm.scope.close();
                }
            }
        });
        if ctx.input(|input| input.pointer.interact_pos().is_some_and(|at| out.rect.contains(at))) {
            m.scope.keep_open();
        }
        if out.close_reason == Some(CloseReason::Escape) {
            m.scope.consume_escape();
        }
        open = !out.closed;
    }
    ctx.data_mut(|data| data.insert_temp(open_key, open));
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
    let covered = calendar::is_open(&m.ctx(), Id::new("export range")) || m.ctx().data(|data| data.get_temp::<bool>(Id::new("export size preset").with("open"))).unwrap_or(false);
    m.ctx().data_mut(|data| data.insert_temp(covered_id(), covered));
    let mut edits = Vec::new();
    let mut edit = |next: ExportConfig| {
        if next != config {
            edits.push(next);
        }
    };
    m.boxed(build::column(c.export_group_gap), |m| {
        let outputs = [VIDEO, LOOP, PICTURE];
        let selected = match config.output {
            Output::Video => 0,
            Output::Loop(_) => 1,
            Output::Picture => 2,
        };
        if let Some(at) = m.segments(Id::new("export output"), &outputs, &[], Some(selected), true) {
            let output = match at {
                0 => Output::Video,
                1 => Output::Loop(app_state::export::LoopFormat::Gif),
                _ => Output::Picture,
            };
            edit(ExportConfig { output, ..config });
        }
        let page = matches!(job.target, Target::Page(_));
        let small = page_scale(f.app, job).filter(|scale| *scale < SMALL_SCALE);
        group(m, SIZE, |m| {
            let count = 2 + usize::from(page) + usize::from(small.is_some());
            rows(m, count, |m, at| match at {
                0 => row(m, SIZE, None, |m| size_menu(m, job, &mut edit)),
                1 => row(m, WIDTH, None, |m| {
                    let width = number(m, Id::new("export width"), WIDTH, config.width.to_string(), c.export_number_width);
                    m.text("×", TypeRole::Body, c.overlay_quiet_ink);
                    let height = number(m, Id::new("export height"), HEIGHT, config.height.to_string(), c.export_number_width);
                    if let Some(width) = width.and_then(|text| text.parse::<f64>().ok()) {
                        edit(ExportConfig { width: app_state::export::even(width), ..config });
                    }
                    if let Some(height) = height.and_then(|text| text.parse::<f64>().ok()) {
                        edit(ExportConfig { height: app_state::export::even(height), ..config });
                    }
                }),
                2 if page => row(m, FRAMING, None, |m| {
                    let shown = match config.framing {
                        Framing::FullPage => Some(0),
                        Framing::Viewport => Some(1),
                        Framing::Portrait => None,
                    };
                    if let Some(at) = m.segments(Id::new("export framing"), &[FULL_PAGE, VIEWPORT], &[], shown, false) {
                        edit(ExportConfig { framing: if at == 0 { Framing::FullPage } else { Framing::Viewport }, ..config });
                    }
                }),
                _ => {
                    if let Some(scale) = small {
                        let percent = small_text_percent(scale);
                        let shown = crate::components::Status::new(crate::components::StatusTone::Warning, SMALL_TEXT).quantity(&percent).action(USE_VIEWPORT).reason(SMALL_TEXT_REASON);
                        if m.status(Id::new("export small text"), &shown) == Some(crate::components::Press::Action) {
                            edit(ExportConfig { framing: Framing::Viewport, ..config });
                        }
                    }
                }
            });
        });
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
                    m.boxed(Style { padding: build::pad(c.menu_row_pad_x, c.menu_row_pad_y), ..build::column(c.menu_item_gap) }, |m| {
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
                    m.boxed(Style { padding: taffy::Rect { left: length(c.menu_row_pad_x), right: length(c.menu_row_pad_x), top: length(0.0), bottom: length(c.menu_row_pad_y) }, ..build::row(c.menu_item_gap) }, |m| {
                        m.text(&per, TypeRole::Label, c.overlay_quiet_ink);
                        if let Some(suggested) = cadence.and_then(|cadence| cadence.suggested_hours_per_second) {
                            m.text("·", TypeRole::Label, c.overlay_quiet_ink);
                            if link(m, Id::new("export snap"), &format!("{SNAP} {}", trimmed(suggested))) {
                                edit(ExportConfig { hours_per_second: suggested, ..config });
                            }
                        }
                    });
                    hair(m, true);
                    row(m, DURATION, None, |m| {
                        let shown = f.shown.summary.map_or_else(|| MISSING.to_owned(), |summary| clock(summary.output_seconds));
                        if let (Some(seconds), Some(summary)) = (number(m, Id::new("export duration"), DURATION, shown, c.export_number_width).as_deref().and_then(read_clock), f.shown.summary)
                            && let Some(speed) = speed_for(seconds, &config, summary)
                        {
                            edit(ExportConfig { hours_per_second: speed, ..config });
                        }
                    });
                });
                group(m, QUALITY, |m| {
                    row(m, FRAME_RATE, None, |m| {
                        let rates = Fps::ALL.map(|fps| fps.per_second().to_string());
                        let labels: Vec<&str> = rates.iter().map(String::as_str).collect();
                        if let Some(at) = m.segments(Id::new("export fps"), &labels, &[], Fps::ALL.iter().position(|fps| *fps == config.fps), false) {
                            edit(ExportConfig { fps: Fps::ALL[at], ..config });
                        }
                    });
                    hair(m, true);
                    row(m, QUALITY, f.shown.encoder, |m| {
                        let qualities = [Quality::Standard, Quality::High, Quality::Max];
                        let shown = qualities.iter().position(|quality| *quality == config.quality);
                        if let Some(at) = m.segments(Id::new("export quality"), &["Standard", "High", "Maximum"], &[], shown, false) {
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
                let mut skip = config.skip_gaps;
                if row(m, SKIP_GAPS, None, |m| m.switch(Id::new("export skip gaps"), &mut skip, SKIP_GAPS)).changed() {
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
            let mut stamp = config.date_stamp;
            if row(m, DATE_STAMP, None, |m| m.switch(Id::new("export date stamp"), &mut stamp, DATE_STAMP)).changed() {
                edit(ExportConfig { date_stamp: stamp, ..config });
            }
            if !map {
                next(m);
                let h = config.header;
                let toggles = [(HEADER_TITLE, h.title), (HEADER_COUNTRY, h.country), (HEADER_PATH, h.path), (HEADER_TOTAL, h.total)];
                let flipped = row(m, HEADER, None, |m| {
                    let mut flipped = None;
                    for (at, (label, on)) in toggles.iter().enumerate() {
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
                    match at {
                        0 => header.title = !header.title,
                        1 => header.country = !header.country,
                        2 => header.path = !header.path,
                        _ => header.total = !header.total,
                    }
                    edit(ExportConfig { header, ..config });
                }
            }
            if map && video {
                next(m);
                let held = row(m, MAP_AUDIO, None, |m| m.switch_held(Id::new("export audio"), MAP_AUDIO));
                m.ctx().accesskit_node_builder(held.id, |node| node.set_description(app_base::export_meta::NO_MAP_AUDIO));
                crate::components::on_hover_tooltip(held, &m.kit, app_base::export_meta::NO_MAP_AUDIO, false);
            }
            if let Some(note) = pinned {
                next(m);
                let mut follow = config.follow_pinned;
                let switch = row(m, FOLLOW_PINNED, Some(PINNED_TIME), |m| m.switch(Id::new("export follow"), &mut follow, FOLLOW_PINNED));
                m.ctx().accesskit_node_builder(switch.id, |node| node.set_description(note));
                if crate::components::reason_tip(switch, &m.kit, note).changed() {
                    edit(ExportConfig { follow_pinned: follow, ..config });
                }
            }
        });
        if let Some(why) = app_base::export_meta::refused(job) {
            m.status(Id::new("export refused"), &crate::components::Status::failed(refused_title(why)).reason(why));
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
    let handle = egui::Rect::from_center_size(at(crop).max, egui::Vec2::splat(kit.c.field_height));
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
    painter.rect_filled(egui::Rect::from_center_size(at(crop).max, egui::Vec2::splat(kit.c.switch_knob_size)), kit.radius(kit.c.round_radius), ink);
}

fn fit(room: Vec2, size: [u32; 2]) -> Vec2 {
    let aspect = size[0].max(1) as f32 / size[1].max(1) as f32;
    let width = room.x.min(room.y * aspect).max(0.0);
    Vec2::new(width, width / aspect)
}

fn preview_pane(m: &mut Menu<'_>, job: &Job, preview: Option<&Preview>, shown: &Shown<'_>, room: Vec2, acts: &mut Vec<Act>) {
    let c = m.kit.c;
    let map = matches!(job.target, Target::Map);
    let pane = Style { padding: build::pad(c.export_preview_pad, c.export_preview_pad), justify_content: JustifyContent::CENTER, align_items: AlignItems::CENTER, ..build::grow(build::column(c.popover_gap)) };
    let at = m.add(pane, Kind::Fill { role: c.overlay_ground, radius: 0.0, opacity: 1.0 });
    m.inside(at, |m| {
        let tools = map && preview.is_some();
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
            (true, Some((_, size))) => size,
            _ => [job.config.width, job.config.height],
        };
        let tools_room = if tools { c.button_small_height + c.popover_gap } else { 0.0 };
        let frame = fit(room - Vec2::new(0.0, tools_room + c.popover_gap + c.button_small_height), size);
        let radius = m.kit.tokens.radius.get(c.control_radius);
        let sense = if whole { Sense::drag() } else { Sense::hover() };
        let image = shown.preview.filter(|(_, drawn)| whole || u64::from(drawn[0]) * u64::from(size[1]) == u64::from(drawn[1]) * u64::from(size[0]));
        let (response, ()) = m.hit(Id::new("export preview frame"), Look::Bare, sense, Style { flex_direction: FlexDirection::Column, ..build::fixed(frame.x, frame.y) }, |m, _| {
            if image.is_none() {
                m.add(Style { flex_grow: 1.0, ..Default::default() }, Kind::Hatch { radius });
            }
        });
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Image, true, PREVIEW));
        if let Some((texture, _)) = image {
            let tint = if preview.is_some() { egui::Color32::WHITE } else { egui::Color32::WHITE.gamma_multiply(c.disabled_opacity) };
            m.ui.painter().image(texture, response.rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), tint);
        }
        if whole {
            cropped(m, job, &response, acts);
        }
        let framing = match (job.target.clone(), job.config.framing) {
            (Target::Page(_), Framing::FullPage) => format!(" · {FULL_PAGE}"),
            (Target::Page(_), _) => format!(" · {VIEWPORT}"),
            _ => String::new(),
        };
        if let Some(Preview::Failed(why)) = preview {
            let shown = chrome_controls::status::failure(PREVIEW_UNAVAILABLE, RETRY, why);
            let press = m.status(Id::new("export preview failed"), &shown);
            acts.extend(crate::components::status_act(press, &shown, || Some(export(ExportEvent::Preview))));
            return;
        }
        let caption = match preview {
            Some(Preview::Rendering(_) | Preview::RenderingWhole(_)) if shown.preview.is_none() => format!("{PREVIEW} · Rendering…"),
            _ => format!("{PREVIEW} · {} × {}{framing}", job.config.width, job.config.height),
        };
        m.text(&caption, TypeRole::Label, c.overlay_quiet_ink);
    });
}

fn head(m: &mut Menu<'_>, crumbs: &[String]) -> bool {
    let c = m.kit.c;
    let style = Style { size: Size { width: auto(), height: length(c.export_head_height) }, padding: taffy::Rect { left: length(c.export_preview_pad), right: length(c.popover_compact_pad + c.popover_compact_pad), top: length(0.0), bottom: length(0.0) }, ..build::row(c.menu_item_gap + c.menu_item_gap) };
    m.boxed(style, |m| {
        m.text(EXPORT, TypeRole::Body, c.overlay_quiet_ink);
        for (at, crumb) in crumbs.iter().enumerate() {
            m.icon(Icon::ChevronRight, c.chevron_icon_size, c.overlay_quiet_ink, false);
            m.text(crumb, if at + 1 == crumbs.len() { TypeRole::BodyStrong } else { TypeRole::Body }, if at + 1 == crumbs.len() { c.overlay_ink } else { c.overlay_quiet_ink });
        }
        m.filler();
        m.ghost(Id::new("export close"), Icon::Close, CLOSE, false, c.popover_action_size, c.menu_icon_size).clicked()
    })
}

fn summary(job: &Job, shown: &Shown<'_>) -> String {
    match (job.config.output, shown.summary) {
        (Output::Video | Output::Loop(_), Some(summary)) => format!("{} frames · {}", grouped(summary.total_frames), clock(summary.output_seconds)),
        (Output::Picture, _) => format!("{PICTURE} · {} × {}", job.config.width, job.config.height),
        (Output::Video | Output::Loop(_), None) => match shown.counts {
            Some((frames, seconds)) => format!("{} frames · {}", grouped(frames), clock(seconds)),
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

fn foot(m: &mut Menu<'_>, app: &App, shown: &Shown<'_>, acts: &mut Vec<Act>) {
    let c = m.kit.c;
    let state = app.export().state();
    let style = Style { size: Size { width: auto(), height: length(c.export_foot_height) }, padding: taffy::Rect { left: length(c.export_preview_pad), right: length(c.popover_pad), top: length(0.0), bottom: length(0.0) }, ..build::row(c.popover_gap) };
    let ctx = m.ctx();
    m.boxed(style, |m| match state {
        Exporting::Idle => {}
        Exporting::Configuring { job, picking, .. } => {
            m.label(&summary(job, shown), TypeRole::Label, c.overlay_quiet_ink, false);
            if m.button_as(Id::new("export cancel"), ButtonKind::Secondary, ButtonSize::Regular, None, CANCEL, true).clicked() {
                acts.push(export(ExportEvent::Dismiss));
            }
            if m.button_as(Id::new("export start"), ButtonKind::Primary, ButtonSize::Regular, None, START, picking.is_none()).clicked() && picking.is_none() {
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
            m.icon(Icon::Check, c.menu_icon_size, c.positive_ink, false);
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
            m.icon(Icon::Alert, c.menu_icon_size, c.negative_ink, false);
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
    let read = app.read_by(app_state::layout::Reads::Shown);
    let bounds = read.filter(|(branch, _)| branch.id == job.branch).map_or_else(|| CalendarBounds::from_extent(extent, &[]), |(branch, _)| CalendarBounds::from_branch(branch));
    let playhead = read.and_then(|(_, now)| now);
    let form_state = Form { app, job, shown, bounds, playhead };
    let body_height = (size.y - c.export_head_height - c.export_foot_height - c.control_stroke - c.control_stroke).max(0.0);
    let room = Vec2::new(size.x - c.export_form_width - c.control_stroke - c.export_preview_pad - c.export_preview_pad, body_height - c.export_preview_pad - c.export_preview_pad);
    let mut close = false;
    let out = modal(ctx, kit, &Modal { id: Id::new("export dialog"), label: &label, width: size.x, height: Some(size.y), radius: Some(c.overlay_radius) }, |m| {
        close = head(m, &crumbs);
        hair(m, true);
        m.boxed(Style { size: Size { width: auto(), height: length(body_height) }, align_items: AlignItems::STRETCH, ..build::row(0.0) }, |m| {
            preview_pane(m, job, preview, shown, room, acts);
            hair(m, false);
            m.boxed(Style { size: Size { width: length(c.export_form_width), height: length(body_height) }, ..build::column(0.0) }, |m| {
                m.scroll(Id::new("export form scroll"), body_height, |m| {
                    m.boxed(Style { padding: build::pad(c.popover_pad + c.menu_item_gap, c.popover_pad + c.menu_item_gap), ..build::column(0.0) }, |m| m.dimmed(running || !matches!(state, Exporting::Configuring { .. }), |m| form(m, &form_state, acts)));
                });
            });
        });
        hair(m, true);
        foot(m, app, shown, acts);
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
        assert_eq!(grouped(53_991), "53,991");
        assert_eq!(grouped(64_784), "64,784");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1_000_000), "1,000,000");
        assert_eq!(clock(900.0), "15:00");
        assert_eq!(clock(61.4), "1:01");
        assert_eq!(read_clock("15:00"), Some(900.0));
        assert_eq!(read_clock("90"), Some(90.0));
        assert_eq!(read_clock("0:00"), None);
        assert_eq!(read_clock("soon"), None);
        assert_eq!(trimmed(72.0), "72");
        assert_eq!(trimmed(1.25), "1.25");
    }

    #[test]
    fn match_the_view_is_the_widget_as_drawn_so_an_expanded_widget_exports_at_its_expanded_size() {
        use app_state::layout::{PageId, PlacementId};
        let spot = |placement: u32, size: Vec2| crate::arrange::Spot { placement: PlacementId(placement), title: "Army Size".into(), rect: egui::Rect::from_min_size(egui::pos2(244.0, 142.0), size), controls: Default::default(), table: None, drilled: None, held: Vec::new() };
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


    #[test]
    fn the_header_and_file_name_use_the_pages_label_never_its_id() {
        let pages = app_state::pages::Pages::new(crate::catalogue::build(), None);
        let page = pages.document().pages.iter().find(|page| page.id.0 != page.label).expect("a built-in page whose id differs from its label");
        let extent = playback_clock::Extent { first: 0, last: 500 };
        let job = Job { recording: app_state::session::RecordingId("r".into()), branch: 0, extent, target: Target::Page(page.id.clone()), config: ExportConfig::new(extent), destination: None, framed: app_state::export::Framed::default() };
        assert_eq!(crumbs(&pages, &job), vec![page.label.clone()]);
        assert_eq!(file_name(&pages, &job), format!("{}.mp4", page.label));
        let placement = page.layouts.iter().find(|layout| layout.id == page.current).and_then(|layout| layout.placements.first()).expect("a widget on the page");
        let widget = Job { target: Target::Widget(page.id.clone(), placement.id), ..job.clone() };
        let shown = crumbs(&pages, &widget);
        assert_eq!(shown.len(), 1, "{shown:?}: a widget's crumb goes from Export straight to its title");
        assert!(!shown.contains(&page.id.0), "{shown:?} names the raw id");
        assert!(file_name(&pages, &widget).starts_with(&format!("{} - ", page.label)));
        let drill = app_state::export::Drill { path: vec!["r:land".into()], title: "Land Spending".into() };
        let drilled = Job { framed: app_state::export::Framed { drill: Some(drill), ..widget.framed.clone() }, ..widget };
        assert_eq!(crumbs(&pages, &drilled), vec!["Land Spending".to_owned()], "a drilled widget's export is named by its drilled title");
        assert_eq!(file_name(&pages, &drilled), format!("{} - Land Spending.mp4", page.label));
        assert_eq!(crumbs(&pages, &Job { target: Target::Map, ..job }), vec![crate::catalogue::MAP_TITLE.to_owned()]);
    }
}
