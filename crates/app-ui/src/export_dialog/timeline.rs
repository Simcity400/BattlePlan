use app_state::export::{CameraMode, ExportConfig, ExportEvent};
use egui::{Id, Sense, Vec2};
use taffy::prelude::*;

use super::{Form, export};
use crate::chrome::Act;
use crate::components::calendar::{self, CalendarBounds, Picked};
use crate::components::{Availability, Kit};
use crate::frame::Timeline;
use crate::frame::input::{SHOW_PLAYHEAD, ZOOM_IN, ZOOM_OUT};
use crate::frame::line::{self, Extent};
use crate::frame::track::{self, Geometry, Line, LineLook, Zoom};
use crate::icons::Icon;
use crate::menu::build::{self, Menu};
use crate::menu::{Kind, Look, egui_rect, from_egui};

pub const PLAY: &str = "Play";
pub const PAUSE: &str = "Pause";
pub const PREVIEW_DATE: &str = "Preview Date";
pub const START: &str = "Start";
pub const END: &str = "End";
const TRIM: &str = "export trim held";

fn playing(m: &mut Menu<'_>, f: &Form<'_>, ready: bool, acts: &mut Vec<Act>) -> bool {
    let config = f.job.config;
    let preview = f.job.preview_hour();
    let key = Id::new("export timeline playing");
    let ctx = m.ctx();
    let held: Option<f64> = ctx.data(|data| data.get_temp(key));
    let (icon, label) = if held.is_some() { (Icon::Pause, PAUSE) } else { (Icon::Play, PLAY) };
    let toggle = m.icon_toggle(Id::new("export timeline play"), icon, label, held.is_some(), Availability::Open);
    let now = ctx.input(|input| input.time);
    let since = match (toggle.clicked(), held) {
        (true, Some(_)) => None,
        (true, None) => {
            if preview >= config.to {
                acts.push(export(ExportEvent::Seek(config.from)));
            }
            Some(now)
        }
        (false, held) => held,
    };
    let Some(since) = since.filter(|_| toggle.clicked() || preview < config.to) else {
        ctx.data_mut(|data| data.remove::<f64>(key));
        return false;
    };
    if ready && !toggle.clicked() {
        let step = ((now - since) * config.hours_per_second).round().max(1.0) as i32;
        acts.push(export(ExportEvent::Seek(preview.saturating_add(step).min(config.to))));
    }
    ctx.data_mut(|data| data.insert_temp(key, if ready { now } else { since }));
    ctx.request_repaint();
    true
}

fn stepped(response: &egui::Response, (low, high): (i32, i32), at: i32) -> Option<i32> {
    let ctx = &response.ctx;
    let day = app_state::export::HOURS_A_DAY as i32;
    let asked = chrome_controls::access::stepped(ctx, response.id).map_or(at, |by| at.saturating_add(by));
    let keys = if response.has_focus() {
        ctx.memory_mut(|memory| memory.set_focus_lock_filter(response.id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() }));
        super::pressed(ctx)
    } else {
        Vec::new()
    };
    let to = keys.into_iter().fold(asked, |at, (key, _)| match key {
        egui::Key::ArrowRight | egui::Key::ArrowUp => at.saturating_add(1),
        egui::Key::ArrowLeft | egui::Key::ArrowDown => at.saturating_sub(1),
        egui::Key::PageUp => at.saturating_add(day),
        egui::Key::PageDown => at.saturating_sub(day),
        egui::Key::Home => low,
        egui::Key::End => high,
        _ => at,
    });
    Some(to.clamp(low, high)).filter(|to| *to != at)
}

fn spoken(response: &egui::Response, label: &str, value: i32, (low, high): (i32, i32)) {
    let shown = widget_core::date::format_date_time(value);
    let range = chrome_controls::access::Range { value: f64::from(value), low: f64::from(low), high: f64::from(high), step: 1.0 };
    chrome_controls::access::adjustable(response, label, range, &shown, Availability::Open);
}

fn held(ctx: &egui::Context) -> Option<(bool, i32)> {
    ctx.data(|data| data.get_temp(Id::new(TRIM)))
}

fn line_of(ctx: &egui::Context, kit: &Kit, f: &Form<'_>, playing: bool) -> Timeline {
    let (job, config) = (f.job, f.job.config);
    let (first, last) = (f64::from(job.extent.first), f64::from(job.extent.last));
    let position = f64::from(job.preview_hour());
    let trim = config.output.moving().then(|| match held(ctx) {
        Some((true, hour)) => (config.from, hour),
        Some((false, hour)) => (hour, config.to),
        None => (config.from, config.to),
    });
    let scripted = job.map() && job.framed.camera.mode == CameraMode::Scripted;
    let role = |kind| match kind {
        app_base::ui_types::BandKind::Front => kit.c.primary_band,
        app_base::ui_types::BandKind::Held => kit.c.warning_ink,
    };
    Timeline {
        extent: Extent { first, last },
        position,
        drawn: position,
        gaps: crate::chrome::timeline_gaps(f.bounds.gaps.iter().copied(), (first, last)),
        loads: crate::chrome::timeline_loads(f.bounds.loads.iter().copied()),
        enabled: last > first,
        playing,
        dim: 0.0,
        key: scene_marks::Key::of(("export timeline", job.branch, i64::from(job.extent.first), i64::from(job.extent.last))).0,
        clock: true,
        trim: trim.map(|(from, to)| (f64::from(from), f64::from(to))),
        bands: f.shown.bands.iter().map(|band| (f64::from(band.first), f64::from(band.last), role(band.kind))).collect(),
        framings: job.framed.camera.framings.iter().filter(|_| scripted).map(|framing| (f64::from(framing.hour), framing.hour == job.preview_hour())).collect(),
    }
}

pub(super) fn timeline(m: &mut Menu<'_>, f: &Form<'_>, width: f32, ready: bool, acts: &mut Vec<Act>) {
    let c = m.kit.c;
    let ctx = m.ctx();
    let key = Id::new("export timeline zoom");
    let preview = f.job.preview_hour();
    let (mut zoom, was): (Zoom, i32) = ctx.data(|data| data.get_temp(key)).filter(|_| !m.scope.just_opened).unwrap_or((Zoom::default(), preview));
    let style = Style { size: Size { width: length(width), height: length(c.line_height) }, align_items: AlignItems::CENTER, flex_shrink: 0.0, ..build::row(c.menu_item_gap) };
    m.boxed(style, |m| {
        let playing = f.job.config.output.moving() && playing(m, f, ready, acts);
        let line = line_of(&ctx, &m.kit, f, playing);
        if preview != was {
            zoom.reveal(&line, line.position);
        }
        if zoom.ease(&line, &c, f64::from(ctx.input(|input| input.stable_dt)), m.kit.reduced) {
            ctx.request_repaint();
        }
        let track = build::grow(Style { size: Size { width: auto(), height: length(c.line_height) }, ..Default::default() });
        m.hit(Id::new("export timeline"), Look::Bare, Sense::drag(), track, |m, response| tracked(m, f, line.clone(), &mut zoom, response, acts));
        zooming(m, &line, &mut zoom);
    });
    ctx.data_mut(|data| data.insert_temp(key, (zoom, preview)));
}

fn zooming(m: &mut Menu<'_>, line: &Timeline, zoom: &mut Zoom) {
    let c = m.kit.c;
    let size = chrome_controls::metrics::zoom(&c);
    let style = Style { align_items: AlignItems::CENTER, flex_shrink: 0.0, ..build::column(0.0) };
    m.boxed(style, |m| {
        if m.icon_button_sized(Id::new("export timeline zoom in"), Icon::ZoomIn, ZOOM_IN, size, false, Availability::Open).clicked() {
            zoom.step(line, f64::from(c.line_zoom_in_ratio), None);
        }
        let label = Style { min_size: Size { width: length(c.line_zoom_label_min_width), height: auto() }, justify_content: JustifyContent::CENTER, ..build::row(0.0) };
        m.boxed(label, |m| m.text(&line::span_label(zoom.view(line).span()), c.side_tally_font, c.overlay_quiet_ink));
        if m.icon_button_sized(Id::new("export timeline zoom out"), Icon::ZoomOut, ZOOM_OUT, size, false, Availability::Open).clicked() {
            zoom.step(line, f64::from(c.line_zoom_out_ratio), None);
        }
    });
}

fn tracked(m: &mut Menu<'_>, f: &Form<'_>, line: Timeline, zoom: &mut Zoom, response: &egui::Response, acts: &mut Vec<Act>) {
    let (c, kit) = (m.kit.c, m.kit.clone());
    let (job, config) = (f.job, f.job.config);
    let ctx = m.ctx();
    let tl = from_egui(response.rect);
    let geometry = Geometry::of(&c, tl, zoom.view(&line), line.position, line.knob_width(&c));
    let preview = job.preview_hour();
    let within = if config.output.moving() { (config.from, config.to) } else { (job.extent.first, job.extent.last) };
    let mut look = LineLook { trimming: held(&ctx).map(|(end, _)| end), ..LineLook::default() };

    track::gaps(&mut m.ui, Id::new("export recording gap"), &kit, &line, tl, zoom);
    let chip = m.ui.interact(egui_rect(geometry.knob_rect(&c, tl)), response.id.with(SHOW_PLAYHEAD), Sense::click_and_drag());
    chrome_controls::access::button(&chip, SHOW_PLAYHEAD, Availability::Open);
    ctx.accesskit_node_builder(chip.id, |node| node.set_value(widget_core::date::format_date_time(preview)));
    look.hovered = chip.hovered();
    look.pressed = chip.is_pointer_button_down_on();
    look.ring = chrome_controls::focus::ring(&chip) || chrome_controls::focus::ring(response);

    let mut to = stepped(response, within, preview);
    for (source, chip) in [(response, false), (&chip, true)] {
        let pull = track::pull(&m.ui, &kit, zoom, &line, tl, source, chip);
        look.hover = pull.hover.or(look.hover);
        look.scrubbing |= pull.scrubbing;
        if let Some(target) = pull.target {
            let marks = line.framings.iter().map(|(hour, _)| (*hour, c.export_snap_ratio)).chain(line.loads.iter().map(|(hour, _)| (*hour, 1.0)));
            let near = marks.filter(|(hour, reach)| (geometry.scale.x(*hour) - geometry.scale.x(target)).abs() <= c.line_load_dot_size * reach).map(|(hour, _)| hour).next();
            to = Some((near.unwrap_or(target).floor() as i32).clamp(within.0, within.1)).filter(|hour| *hour != preview);
        }
    }
    spoken(response, PREVIEW_DATE, preview, within);

    let picker = Id::new("export preview date");
    let bounds = CalendarBounds { first: within.0, last: within.1, ..f.bounds.clone() };
    if chip.clicked() {
        if calendar::is_open(&ctx, picker) {
            calendar::close(&ctx, picker);
        } else {
            calendar::open_one(&ctx, picker, chip.id, Some(preview), &bounds);
        }
    }
    if let Some(Picked::One(hour)) = calendar::calendar_at(m, picker, chip.rect, &bounds, f.playhead, calendar::GO_TO_DATE) {
        to = Some(hour).filter(|hour| *hour != preview);
    }
    acts.extend(to.map(|hour| export(ExportEvent::Seek(hour))));

    if config.output.moving() && job.extent.first < job.extent.last {
        for end in [false, true] {
            trimming(m, f, (&line, geometry, tl), zoom, response.id, end, acts);
        }
    }
    track::loads(&m.ui, Id::new("export timeline load"), &kit, &line, tl, &geometry);
    for band in f.shown.bands {
        let (first, last) = (tl.x0 + geometry.scale.x(f64::from(band.first)), tl.x0 + geometry.scale.x(f64::from(band.last)));
        if response.hover_pos().is_some_and(|at| at.x >= first && at.x <= last) {
            crate::components::on_hover_tooltip(response.clone(), &kit, &band.said, false);
        }
    }
    let view = zoom.view(&line);
    m.add(Style { position: Position::Absolute, ..Default::default() }, Kind::Line(Box::new(Line { timeline: line, view, look })));
}

fn trimming(m: &Menu<'_>, f: &Form<'_>, (line, geometry, tl): (&Timeline, Geometry, scene_marks::Rect), zoom: &mut Zoom, id: Id, end: bool, acts: &mut Vec<Act>) {
    let (c, ctx) = (m.kit.c, m.ctx());
    let (job, config) = (f.job, f.job.config);
    let (label, set, range) = if end { (END, config.to, (config.from + 1, job.extent.last)) } else { (START, config.from, (job.extent.first, config.to - 1)) };
    let pulled = held(&ctx).filter(|(which, _)| *which == end).map(|(_, hour)| hour);
    let hour = pulled.unwrap_or(set);
    let grip = egui_rect(geometry.grip(&c, tl, f64::from(hour), end));
    let away = Vec2::new(if end { c.export_trim_width } else { -c.export_trim_width }, 0.0);
    let seen = zoom.view(line).shown(f64::from(hour)) || pulled.is_some();
    let rect = if seen { grip.union(grip.translate(away)) } else { egui::Rect::from_center_size(grip.center().clamp(egui_rect(tl).min, egui_rect(tl).max), Vec2::ZERO) };
    let handle = m.ui.interact(rect, id.with(label), if seen { Sense::click_and_drag() } else { Sense::focusable_noninteractive() });
    if handle.hovered() || handle.dragged() {
        ctx.set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
    }
    if handle.gained_focus() {
        zoom.reveal(line, f64::from(hour));
    }
    let commit = |hour: i32, acts: &mut Vec<Act>| {
        let next = if end { ExportConfig { to: hour, ..config } } else { ExportConfig { from: hour, ..config } };
        if next != config {
            acts.push(export(ExportEvent::Edit(next)));
        }
    };
    if let Some(at) = handle.interact_pointer_pos().filter(|_| handle.dragged()) {
        handle.request_focus();
        let hour = geometry.scale.hour(at.x - tl.x0).round().clamp(f64::from(range.0), f64::from(range.1));
        ctx.data_mut(|data| data.insert_temp(Id::new(TRIM), (end, hour as i32)));
        zoom.reveal(line, hour);
    }
    if handle.drag_stopped()
        && let Some(hour) = pulled
    {
        ctx.data_mut(|data| data.remove::<(bool, i32)>(Id::new(TRIM)));
        commit(hour, acts);
    }
    if let Some(to) = stepped(&handle, range, hour) {
        zoom.reveal(line, f64::from(to));
        commit(to, acts);
    }
    spoken(&handle, label, hour, range);
    let shown = widget_core::date::format_date_time(hour);
    crate::components::on_hover_tooltip(handle, &m.kit, &format!("{label} · {shown}"), true);
}
