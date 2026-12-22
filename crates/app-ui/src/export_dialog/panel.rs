use app_base::export_plan::{self, Estimate, speed_for};
use app_state::export::{ExportConfig, ExportEvent, HOURS_A_DAY, InterfaceScale, Job, LoopFormat, MAP_TILE, Output, PixelSize, Quality, Seam, Shape};
use app_state::layout::TimeMode;
use egui::{Id, Sense, WidgetInfo, WidgetType};
use scene_style::TypeRole;
use taffy::prelude::*;
use video_export::schedule::ScheduleSummary;

use super::{Form, MISSING, chip, clock, export, group, hair, link, number, row, trimmed};
use crate::chrome::Act;
use crate::components::calendar::{self, End, Picked};
use crate::components::{Availability, PopoverAlign};
use crate::icons::Icon;
use crate::menu::Look;
use crate::menu::build::{self, FieldExtras, Marks, Menu, RowState, Segments};

pub const IN_FRAME: &str = "In This Export";
pub const WIDGET: &str = "Widget";
pub const WIDGETS: &str = "Widgets";
pub const TIME: &str = "Time";
pub const FROM: &str = "From";
pub const TO: &str = "To";
pub const DATE: &str = "Date";
pub const WHOLE_HISTORY: &str = "Whole History";
pub const FROM_THIS_DATE: &str = "Start At This Date";
pub const TO_THIS_DATE: &str = "End At This Date";
pub const SPEED: &str = "Speed";
pub const DAYS_A_SECOND: &str = "days/s";
pub const HOURS_A_SECOND: &str = "hours/s";
pub const LENGTH: &str = "Length";
pub const EVEN_STEPS: &str = "Round To";
pub const REPEAT: &str = "Repeat";
pub const JUMP_TIP: &str = "The camera returns to its first framing; the date jumps back";
pub const BACK_AND_FORTH_TIP: &str = "Plays forward, then back to the start";
pub const QUALITY: &str = "Quality";
pub const RESOLUTION: &str = "Resolution";
pub const WIDTH: &str = "Width";
pub const HEIGHT: &str = "Height";
pub const MATCH_VIEW: &str = "Match The View";
pub const CUSTOM: &str = "Custom";
pub const FRAME_SIZE: &str = "Frame Size";
pub const FORMAT: &str = "Format";
pub const FRAME_RATE: &str = "Frame Rate";
pub const SIZE_LIMIT: &str = "File Size Limit";
pub const NO_LIMIT: &str = "None";
pub const ESTIMATE: &str = "Fits As";
pub const SHORTEN: &str = "Shorten";
pub const PLAY_FASTER: &str = "Play Faster";
pub const AUTO: &str = "Auto";
pub const ON_SCREEN: &str = "On Screen";
pub const TEXT_SIZE: &str = "All Text Size";
pub const DATE_STAMP: &str = "Date";
pub const HEADER_TITLE: &str = "Widget Titles";
pub const HEADER_COUNTRY: &str = "Widget Countries";
pub const HEADER_PATH: &str = "Drill-Down Path";
pub const HEADER_TOTAL: &str = "Widget Totals";
pub const SKIP_GAPS: &str = "Skip Recording Gaps";
pub const GAP_NOTICE: &str = "Gap Notice Length";
pub const SECONDS: &str = "s";
pub const FOLLOW_PINNED: &str = "Play Pinned Widgets";
pub const PINNED: &str = "Some widgets are pinned to one date. On, they follow the video instead.";
pub const LIMITS: [f64; 2] = app_state::export::SIZE_LIMITS;

pub(super) fn panel(m: &mut Menu<'_>, f: &Form<'_>, acts: &mut Vec<Act>) {
    let config = f.job.config;
    let mut edits = Vec::new();
    let mut edit = |next: ExportConfig| {
        if next != config {
            edits.push(next);
        }
    };
    if f.narrow {
        super::formats(m, f, &mut edit);
    }
    super::editor::small_text(m, f, acts);
    contents(m, f, acts);
    if config.output.moving() { time(m, f, &mut edit) } else { moment(m, f, &mut edit) }
    quality(m, f, &mut edit);
    on_screen(m, f, &mut edit);
    acts.extend(edits.into_iter().map(|next| export(ExportEvent::Edit(next))));
}

fn contents(m: &mut Menu<'_>, f: &Form<'_>, acts: &mut Vec<Act>) {
    let c = m.kit.c;
    let ctx = m.ctx();
    let map = f.laid.map.map(|_| MAP_TILE);
    let ids: Vec<_> = map.into_iter().chain(f.laid.widgets.iter().map(|(id, _)| *id)).collect();
    let mut pointed = None;
    let folds = ids.len() > c.export_list_open_count as usize;
    group(m, Some(IN_FRAME), |m| {
        let shown = !folds || fold(m, ids.len());
        for (at, id) in ids.iter().enumerate().filter(|_| shown) {
            if at > 0 || folds {
                hair(m, true);
            }
            let title = super::editor::tile_title(f, *id);
            let icon = f.job.framed.board.tile(*id).map_or(Icon::Map, |tile| crate::catalogue::icon(&tile.placement.view));
            let style = Style { min_size: Size { width: auto(), height: length(c.export_row_min_height) }, padding: super::adding::row_pad(m), align_items: AlignItems::CENTER, ..build::row(c.menu_row_gap) };
            let edited = f.job.framed.board.tile(*id).is_some_and(app_state::export::Tile::edited);
            let (response, ()) = m.menu_row(Id::new(("export content", id.0)), &RowState::default(), style, |m, _| {
                m.icon(icon, m.kit.menu.icon, c.overlay_quiet_ink, false);
                m.boxed(build::grow(build::row(c.menu_item_gap)), |m| {
                    m.label(&title, m.kit.row().label, c.overlay_ink, false);
                    if edited {
                        m.edited_dot();
                    }
                });
                m.icon(Icon::ChevronRight, c.chevron_icon_size, c.overlay_quiet_ink, false);
            });
            response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, format!("{title} Settings")));
            if response.hovered() || response.has_focus() {
                pointed = Some(*id);
            }
            if response.clicked() {
                acts.push(export(ExportEvent::Select(Some(*id))));
            }
        }
    });
    ctx.data_mut(|data| match pointed {
        Some(id) => {
            data.insert_temp(super::editor::pointed_key(), id);
        }
        None => data.remove::<app_state::layout::PlacementId>(super::editor::pointed_key()),
    });
}

fn fold(m: &mut Menu<'_>, tiles: usize) -> bool {
    let id = Id::new("export contents fold");
    let ctx = m.ctx();
    let open = ctx.data(|data| data.get_temp::<bool>(id)).unwrap_or_default();
    let label = widget_core::format::counted(tiles, WIDGET, WIDGETS);
    let (row, ()) = m.disclosure(id, &label, open, build::Height::Form, |_| {});
    if row.clicked() {
        ctx.data_mut(|data| data.insert_temp(id, !open));
        ctx.request_repaint();
    }
    open
}

fn moment(m: &mut Menu<'_>, f: &Form<'_>, edit: &mut dyn FnMut(ExportConfig)) {
    let c = m.kit.c;
    let config = f.job.config;
    let range = super::range_id();
    let anchor = range.with("at");
    let at = config.at.floor() as i32;
    group(m, Some(TIME), |m| {
        row(m, DATE, |m| {
            let open = calendar::is_open(&m.ctx(), range);
            if calendar::trigger(m, anchor, DATE, &widget_core::date::format_date_time(at), Some(c.export_date_width), open).clicked() {
                calendar::open_one(&m.ctx(), range, anchor, Some(at), &f.bounds);
            }
        });
        if let Some(Picked::One(hour)) = calendar::calendar_in(m, range, &f.bounds, f.playhead, calendar::APPLY) {
            edit(ExportConfig { at: f64::from(hour), ..config });
        }
    });
}

fn time(m: &mut Menu<'_>, f: &Form<'_>, edit: &mut dyn FnMut(ExportConfig)) {
    let c = m.kit.c;
    let (job, config) = (f.job, f.job.config);
    let range = super::range_id();
    group(m, Some(TIME), |m| {
        let open = calendar::is_open(&m.ctx(), range);
        for (end, name, hour) in [(End::From, FROM, config.from), (End::To, TO, config.to)] {
            let anchor = range.with(name);
            row(m, name, |m| {
                if calendar::trigger(m, anchor, name, &widget_core::date::format_date_time(hour), Some(c.export_date_width), open).clicked() {
                    calendar::open_range(&m.ctx(), range, anchor, config.from, config.to, end, &f.bounds);
                }
            });
            hair(m, true);
        }
        if let Some(Picked::Range(from, to)) = calendar::calendar_in(m, range, &f.bounds, f.playhead, calendar::APPLY) {
            edit(ExportConfig { from, to, ..config });
        }
        speed(m, f, edit);
        if matches!(config.output, Output::Loop(_)) {
            hair(m, true);
            let seams = [Seam::StartEqualsEnd, Seam::PingPong];
            row(m, REPEAT, |m| {
                let labels = seams.map(Seam::label);
                if let Some(at) = m.segments(Id::new("export loop seam"), &Segments::new(REPEAT, &labels, seams.iter().position(|held| *held == config.seam)).tips(&[JUMP_TIP, BACK_AND_FORTH_TIP])) {
                    edit(ExportConfig { seam: seams[at], ..config });
                }
            });
        }
        hair(m, true);
        m.boxed(Style { padding: super::adding::row_pad(m), ..build::column(c.menu_item_gap) }, |m| {
            m.wrapped(&recorded(f), TypeRole::Label, c.overlay_quiet_ink);
            let apart = m.kit.button(crate::components::Size::Small).pad_x + c.menu_item_gap;
            m.boxed(Style { flex_wrap: FlexWrap::Wrap, ..build::row(apart + apart) }, |m| {
                if (config.from, config.to) != (job.extent.first, job.extent.last) && link(m, Id::new("export whole history"), WHOLE_HISTORY) {
                    edit(ExportConfig { from: job.extent.first, to: job.extent.last, ..config });
                }
                let at = job.preview_hour();
                if at > config.from && at < config.to && link(m, Id::new("export from now"), FROM_THIS_DATE) {
                    edit(ExportConfig { from: at, ..config });
                }
                if at > config.from && at < config.to && link(m, Id::new("export to now"), TO_THIS_DATE) {
                    edit(ExportConfig { to: at, ..config });
                }
            });
        });
    });
}

fn recorded(f: &Form<'_>) -> String {
    let span = app_state::export::span_text(i64::from(f.job.config.to) - i64::from(f.job.config.from));
    match f.shown.summary {
        None => span,
        Some(summary) if summary.gap_count == 0 => format!("{span} · no gaps"),
        Some(summary) => {
            let missing = app_state::export::span_text(i64::try_from(summary.missing_hours).unwrap_or(i64::MAX));
            format!("{span} · {} missing in {}", missing, widget_core::format::counted(summary.gap_count as usize, "gap", "gaps"))
        }
    }
}

pub(super) fn speed_text(hours_per_second: f64) -> (String, &'static str) {
    if hours_per_second >= HOURS_A_DAY { (trimmed(hours_per_second / HOURS_A_DAY), DAYS_A_SECOND) } else { (trimmed(hours_per_second), HOURS_A_SECOND) }
}

fn speed(m: &mut Menu<'_>, f: &Form<'_>, edit: &mut dyn FnMut(ExportConfig)) {
    let c = m.kit.c;
    let config = f.job.config;
    row(m, LENGTH, |m| {
        let shown = f.shown.summary.map_or_else(|| MISSING.to_owned(), |summary| clock(summary.output_seconds));
        if let (Some(seconds), Some(summary)) = (number(m, Id::new("export duration"), LENGTH, shown, c.export_number_width, None).as_deref().and_then(app_state::export::read_clock), f.shown.summary)
            && let Some(speed) = speed_for(seconds, &config, summary)
        {
            edit(ExportConfig { hours_per_second: speed, ..config });
        }
    });
    hair(m, true);
    let (shown, unit) = speed_text(config.hours_per_second);
    row(m, SPEED, |m| {
        let typed = number(m, Id::new("export speed"), SPEED, shown, c.export_date_width, Some(unit));
        if let Some(speed) = typed.and_then(|text| app_state::export::read_speed(&text, unit == DAYS_A_SECOND)) {
            edit(ExportConfig { hours_per_second: speed, ..config });
        }
    });
    let even = f.shown.summary.map(|summary| &summary.cadence).and_then(|cadence| cadence.suggested_hours_per_second).filter(|even| *even != config.hours_per_second);
    if let Some(even) = even {
        let (shown, unit) = speed_text(even);
        m.boxed(Style { padding: super::adding::row_pad(m), justify_content: JustifyContent::FLEX_END, ..build::row(0.0) }, |m| {
            if link(m, Id::new("export snap"), &format!("{EVEN_STEPS} {shown} {unit}")) {
                edit(ExportConfig { hours_per_second: even, ..config });
            }
        });
    }
}

fn quality(m: &mut Menu<'_>, f: &Form<'_>, edit: &mut dyn FnMut(ExportConfig)) {
    let c = m.kit.c;
    let (job, config) = (f.job, f.job.config);
    let estimate = estimate_of(f).and_then(Result::ok);
    group(m, Some(QUALITY), |m| {
        row(m, RESOLUTION, |m| size_choice(m, f, estimate.as_ref(), edit));
        if config.shape == Shape::View && !(config.size_limit.is_some() && config.auto_size) {
            hair(m, true);
            row(m, FRAME_SIZE, |m| {
                let width = number(m, Id::new("export width"), WIDTH, config.width.to_string(), c.export_number_width, None);
                m.text("×", TypeRole::Body, c.overlay_quiet_ink);
                let height = number(m, Id::new("export height"), HEIGHT, config.height.to_string(), c.export_number_width, None);
                if let Some(width) = width.and_then(|text| text.parse::<f64>().ok()) {
                    edit(ExportConfig { width: app_state::export::even(width), ..config });
                }
                if let Some(height) = height.and_then(|text| text.parse::<f64>().ok()) {
                    edit(ExportConfig { height: app_state::export::even(height), ..config });
                }
            });
        }
        if let Output::Loop(format) = config.output {
            hair(m, true);
            let formats = [LoopFormat::Gif, LoopFormat::Webp];
            row(m, FORMAT, |m| {
                if let Some(at) = m.segments(Id::new("export loop format"), &Segments::new(FORMAT, &formats.map(LoopFormat::label), formats.iter().position(|held| *held == format))) {
                    edit(ExportConfig { output: Output::Loop(formats[at]), ..config });
                }
            });
        }
        if !config.output.moving() {
            return;
        }
        hair(m, true);
        row(m, FRAME_RATE, |m| frame_rate(m, job, edit));
        hair(m, true);
        m.setting_row_sub(QUALITY, f.shown.encoder, build::Height::Form, |m| {
            let qualities = [Quality::Standard, Quality::High, Quality::Max];
            if let Some(at) = m.segments(Id::new("export quality"), &Segments::new(QUALITY, &["Standard", "High", "Maximum"], qualities.iter().position(|quality| *quality == config.quality))) {
                edit(ExportConfig { quality: qualities[at], ..config });
            }
        });
        hair(m, true);
        size_limit(m, f, edit);
    });
}

fn on_screen(m: &mut Menu<'_>, f: &Form<'_>, edit: &mut dyn FnMut(ExportConfig)) {
    let c = m.kit.c;
    let (job, config) = (f.job, f.job.config);
    let widgets = job.placements();
    group(m, Some(ON_SCREEN), |m| {
        let steps: Vec<InterfaceScale> = std::iter::once(InterfaceScale::Auto).chain(app_state::export::INTERFACE_STEPS.map(InterfaceScale::Percent)).collect();
        let options: Vec<(InterfaceScale, String)> = steps.into_iter().filter(|step| app_state::export::interface_held(job.size(), *step, job.map()).is_none()).map(|step| (step, step.label())).collect();
        row(m, TEXT_SIZE, |m| {
            if let Some(next) = m.select(Id::new("export interface"), TEXT_SIZE, &config.interface, &options, c.export_number_width) {
                edit(ExportConfig { interface: next, ..config });
            }
        });
        let mut switch = |m: &mut Menu<'_>, id: &str, label: &str, on: bool, next: ExportConfig| {
            hair(m, true);
            if row(m, label, |m| m.switch(Id::new(id), on, label, Availability::Open)).to.is_some() {
                edit(next);
            }
        };
        switch(m, "export date stamp", DATE_STAMP, config.date_stamp, ExportConfig { date_stamp: !config.date_stamp, ..config });
        if !widgets.is_empty() {
            let h = config.header;
            let header = |header| ExportConfig { header, ..config };
            switch(m, "export header title", HEADER_TITLE, h.title, header(app_state::export::Header { title: !h.title, ..h }));
            switch(m, "export header country", HEADER_COUNTRY, h.country, header(app_state::export::Header { country: !h.country, ..h }));
            switch(m, "export header total", HEADER_TOTAL, h.total, header(app_state::export::Header { total: !h.total, ..h }));
            if job.framed.drill.is_some() {
                switch(m, "export header path", HEADER_PATH, h.path, header(app_state::export::Header { path: !h.path, ..h }));
            }
        }
        if widgets.iter().any(|placement| matches!(placement.time, TimeMode::Pin(_))) && config.output.moving() {
            hair(m, true);
            let flip = row(m, FOLLOW_PINNED, |m| m.switch(Id::new("export follow"), config.follow_pinned, FOLLOW_PINNED, Availability::Open));
            m.ctx().accesskit_node_builder(flip.response.id, |node| node.set_description(PINNED));
            let _ = crate::components::reason_tip(flip.response, &m.kit, PINNED);
            if let Some(follow) = flip.to {
                edit(ExportConfig { follow_pinned: follow, ..config });
            }
        }
        if !config.output.moving() || f.shown.summary.is_none_or(|summary| summary.gap_count == 0) {
            return;
        }
        hair(m, true);
        if let Some(skip) = row(m, SKIP_GAPS, |m| m.switch(Id::new("export skip gaps"), config.skip_gaps, SKIP_GAPS, Availability::Open)).to {
            edit(ExportConfig { skip_gaps: skip, ..config });
        }
        if config.skip_gaps {
            hair(m, true);
            let held = row(m, GAP_NOTICE, |m| number(m, Id::new("export cut card"), GAP_NOTICE, trimmed(config.cut_card_seconds), c.export_number_width, Some(SECONDS)));
            if let Some(seconds) = held.and_then(|text| text.trim_end_matches('s').trim().parse::<f64>().ok()).filter(|seconds| seconds.is_finite()) {
                let range = app_state::export::CUT_SECONDS;
                edit(ExportConfig { cut_card_seconds: seconds.clamp(*range.start(), *range.end()), ..config });
            }
        }
    });
}

pub(super) fn summary(f: &Form<'_>) -> String {
    let config = f.job.config;
    let size = format!("{} × {}", config.width, config.height);
    let weighed = |summary: &ScheduleSummary| {
        let bytes = video_export::size_plan::uncapped_bytes(export_plan::quality(config.quality), f.job.size(), config.fps.per_second(), summary.output_seconds, export_plan::audio_bps(&config));
        let bytes = config.size_limit.map_or(bytes, |limit| bytes.min(limit * video_export::size_plan::MB * video_export::size_plan::HEADROOM));
        format!(" · About {}", app_state::export::megabytes_estimate(bytes / video_export::size_plan::MB))
    };
    match (config.output, f.shown.summary) {
        (Output::Picture, _) => format!("PNG Picture · {size}"),
        (Output::Video, Some(summary)) => format!("MP4 Video · {} · {size}{}", clock(summary.output_seconds), weighed(summary)),
        (Output::Loop(format), Some(summary)) => format!("{} Loop · {} · {size}", format.label(), clock(summary.output_seconds)),
        (_, None) => size,
    }
}

fn sizes_of(job: &Job) -> Vec<(String, PixelSize)> {
    let config = job.config;
    let named = |size: PixelSize| format!("{} × {}", size[0], size[1]);
    match (config.output, config.shape) {
        (_, Shape::View) => {
            let view = job.framed.viewport.map(|view| app_state::export::within(view, [app_state::export::LONG_SIDE, app_state::export::SHORT_SIDE]));
            view.into_iter().map(|size| (format!("{} · {}", MATCH_VIEW, named(size)), size)).collect()
        }
        (Output::Loop(_), shape) => shape.loop_sizes().iter().map(|size| (named(*size), *size)).collect(),
        (_, shape) => shape.sizes().iter().map(|(name, size)| (if *name == named(*size) { named(*size) } else { format!("{name} · {}", named(*size)) }, *size)).collect(),
    }
}

fn size_choice(m: &mut Menu<'_>, f: &Form<'_>, estimate: Option<&Estimate>, edit: &mut dyn FnMut(ExportConfig)) {
    let job = f.job;
    let config = job.config;
    let limited = config.size_limit.is_some();
    let sizes = sizes_of(job);
    let current = [config.width, config.height];
    let text = if limited && config.auto_size {
        estimate.map_or_else(|| AUTO.to_owned(), |estimate| format!("{AUTO} · {} × {}", estimate.size()[0], estimate.size()[1]))
    } else {
        sizes.iter().find(|(_, size)| *size == current).map_or_else(|| format!("{} · {} × {}", CUSTOM, config.width, config.height), |(label, _)| label.clone())
    };
    let options: Vec<(Option<PixelSize>, String)> = limited.then(|| (None, AUTO.to_owned())).into_iter().chain(sizes.iter().map(|(label, size)| (Some(*size), label.clone()))).collect();
    let chosen = if limited && config.auto_size { None } else { Some(current) };
    let width = m.kit.c.settings_select_width;
    if let Some(next) = m.select_marked(Id::new("export size"), RESOLUTION, &chosen, &options, width, &Marks { shown: Some(&text), ..Default::default() }) {
        edit(match next {
            None => ExportConfig { auto_size: true, ..config },
            Some(size) => ExportConfig { width: size[0], height: size[1], auto_size: false, ..config },
        });
    }
}

pub(super) enum Unsized {
    Estimating,
    Refused(String),
}

impl Unsized {
    fn why(&self) -> &str {
        match self {
            Unsized::Estimating => export_plan::ESTIMATING,
            Unsized::Refused(why) => why,
        }
    }
}

pub(super) fn estimate_of(f: &Form<'_>) -> Option<Result<Estimate, Unsized>> {
    let config = f.job.config;
    config.size_limit?;
    let summary = f.shown.summary?;
    let need = f.shown.need?;
    let frames = u32::try_from(summary.total_frames).unwrap_or(u32::MAX);
    Some(need.as_ref().map_err(|why| Unsized::Refused(why.clone())).and_then(|need| export_plan::estimate(&config, summary.output_seconds, frames, need).ok_or(Unsized::Estimating)))
}

fn size_limit(m: &mut Menu<'_>, f: &Form<'_>, edit: &mut dyn FnMut(ExportConfig)) {
    let c = m.kit.c;
    let config = f.job.config;
    let text = config.size_limit.map_or_else(|| NO_LIMIT.to_owned(), app_state::export::megabytes_label);
    row(m, SIZE_LIMIT, |m| {
        chip(m, Id::new("export limit"), &text, SIZE_LIMIT, PopoverAlign::End, |pm, close| {
            pm.caption(SIZE_LIMIT);
            let set = |limit: Option<f64>| {
                let video = config.output == Output::Video;
                ExportConfig { size_limit: limit, auto_size: limit.is_some(), auto_fps: limit.is_some() && video, ..config }
            };
            if pm.choice(Id::new("export limit none"), NO_LIMIT, config.size_limit.is_none()).clicked() {
                edit(set(None));
                close();
            }
            for limit in LIMITS {
                if pm.choice(Id::new(("export limit", limit as u32)), &app_state::export::megabytes_label(limit), config.size_limit == Some(limit)).clicked() {
                    edit(set(Some(limit)));
                    close();
                }
            }
            pm.rule();
            let custom = config.size_limit.filter(|limit| !LIMITS.contains(limit));
            let key = Id::new("export limit custom");
            let mut typed = pm.ctx().data(|data| data.get_temp::<String>(key)).unwrap_or_else(|| custom.map(|limit| limit.to_string()).unwrap_or_default());
            let bad = !typed.trim().is_empty() && app_state::export::parse_size_limit(&typed).is_err();
            let response = pm.field_with(key.with("field"), &mut typed, CUSTOM, CUSTOM, FieldExtras { icon: None, unit: Some("MB"), refused: bad });
            let response = if bad { crate::components::on_hover_tooltip(response, &pm.kit, app_state::export::SIZE_LIMIT_INVALID, false) } else { response };
            pm.ctx().data_mut(|data| data.insert_temp(key, typed.clone()));
            if response.lost_focus() && pm.ctx().input(|input| input.key_pressed(egui::Key::Enter))
                && let Ok(limit) = app_state::export::parse_size_limit(&typed)
            {
                edit(set(Some(limit)));
                close();
            }
        });
    });
    if config.size_limit.is_none() {
        return;
    }
    hair(m, true);
    let estimate = estimate_of(f);
    row(m, ESTIMATE, |m| match &estimate {
        None => m.text(export_plan::ESTIMATING, TypeRole::Label, c.shell_faint_ink),
        Some(Err(why)) => {
            let (response, ()) = m.hit(Id::new("export estimate refused"), Look::Bare, Sense::hover(), build::row(0.0), |m, _| m.text(MISSING, TypeRole::Label, c.negative_ink));
            crate::components::on_hover_tooltip(response, &m.kit, why.why(), false);
        }
        Some(Ok(estimate)) => {
            let ink = match (estimate.too_long(), estimate.level()) {
                (true, _) => c.negative_ink,
                (_, video_export::size_plan::Level::Good) => c.positive_ink,
                (_, video_export::size_plan::Level::Fair) => c.warning_ink,
                (_, video_export::size_plan::Level::Low) => c.negative_ink,
            };
            let (response, ()) = m.hit(Id::new("export estimate"), Look::Bare, Sense::hover(), build::row(0.0), |m, _| m.crossfade(Id::new("export estimate text"), &estimate.label(), TypeRole::LabelStrong, ink));
            crate::components::on_hover_tooltip(response, &m.kit, &estimate.hover(), false);
        }
    });
    let Some(Ok(estimate)) = estimate else { return };
    if !estimate.wants_levers() {
        return;
    }
    let need = f.shown.need.and_then(|need| need.as_ref().ok());
    m.boxed(Style { padding: super::adding::row_pad(m), justify_content: JustifyContent::FLEX_END, ..build::row(c.menu_item_gap) }, |m| {
        if let Some(shortened) = need.and_then(|need| estimate.shorten(&config, need)) {
            let tip = export_plan::shorten_hover(shortened.to, shortened.seconds());
            let id = Id::new("export shorten");
            if link(m, id, SHORTEN) {
                edit(shortened);
            }
            if let Some(rect) = m.prev_rect(id) {
                let response = m.ui.interact(rect, id.with("tip"), Sense::hover());
                crate::components::on_hover_tooltip(response, &m.kit, &tip, false);
            }
        }
        if let Some(speed) = need.and_then(|need| estimate.faster(&config, need)) {
            let seconds = f64::from(config.to - config.from) / speed;
            let tip = export_plan::faster_hover(speed, seconds);
            let id = Id::new("export faster");
            if link(m, id, PLAY_FASTER) {
                edit(ExportConfig { hours_per_second: speed, speed_kept: true, ..config });
            }
            if let Some(rect) = m.prev_rect(id) {
                let response = m.ui.interact(rect, id.with("tip"), Sense::hover());
                crate::components::on_hover_tooltip(response, &m.kit, &tip, false);
            }
        }
    });
}

pub(super) fn held_reason(f: &Form<'_>) -> Option<String> {
    match estimate_of(f)? {
        Ok(estimate) if estimate.too_long() => Some(estimate.too_long_reason()),
        Ok(_) => None,
        Err(Unsized::Estimating) => None,
        Err(Unsized::Refused(why)) => Some(why),
    }
}

fn frame_rate(m: &mut Menu<'_>, job: &Job, edit: &mut dyn FnMut(ExportConfig)) {
    let config = job.config;
    match config.output {
        Output::Loop(_) => {
            let labels = app_state::export::LOOP_FPS.map(|fps| fps.to_string());
            let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
            if let Some(at) = m.segments(Id::new("export loop fps"), &Segments::new(FRAME_RATE, &refs, app_state::export::LOOP_FPS.iter().position(|fps| *fps == config.loop_fps))) {
                edit(ExportConfig { loop_fps: app_state::export::LOOP_FPS[at], ..config });
            }
        }
        _ => {
            let limited = config.size_limit.is_some();
            let rates = app_state::export::Fps::ALL.map(|fps| fps.per_second().to_string());
            let labels: Vec<&str> = limited.then_some(AUTO).into_iter().chain(rates.iter().map(String::as_str)).collect();
            let offset = usize::from(limited);
            let selected = if limited && config.auto_fps { Some(0) } else { app_state::export::Fps::ALL.iter().position(|fps| *fps == config.fps).map(|at| at + offset) };
            if let Some(at) = m.segments(Id::new("export fps"), &Segments::new(FRAME_RATE, &labels, selected)) {
                if limited && at == 0 {
                    edit(ExportConfig { auto_fps: true, ..config });
                } else {
                    edit(ExportConfig { fps: app_state::export::Fps::ALL[at - offset], auto_fps: false, ..config });
                }
            }
        }
    }
}
