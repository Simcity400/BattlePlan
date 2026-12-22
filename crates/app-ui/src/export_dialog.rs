use std::collections::BTreeMap;
use std::path::Path;
use std::time::Instant;

use app_state::app::App;
use app_state::export::{ExportConfig, ExportEvent, Exporting, Job, Laid, LoopFormat, MAP_TILE, Output, Phase, Preview, Progress, Shape, Target};
use app_state::layout::ViewRef;
use egui::{Id, Sense, Vec2, WidgetInfo, WidgetType};
use scene_style::{Theme, TypeRole};
use taffy::prelude::*;

use crate::chrome::Act;
use crate::components::calendar::{self, CalendarBounds};
use crate::components::{self as kit_ui, Availability, Kind as ButtonKind, Kit, PopoverAlign, Size as ButtonSize};
use crate::icons::Icon;
use crate::menu::build::{self, FieldExtras, Height, Menu, Segments};
use crate::menu::modal::{Modal, modal};
use crate::menu::toast::{Outcome as ToastOutcome, Toast, toast};
use crate::menu::{Kind, Look};

mod adding;
mod brush;
mod camera;
mod editor;
mod finish;
mod panel;
mod presets;
mod tile;
mod timeline;

pub const EXPORT: &str = "Export";
pub const EXPORT_WIDGET: &str = "Export Widget";
pub const OUTPUT: &str = "Output";
pub const SHAPE: &str = "Shape";
pub const VIDEO: &str = "Video";
pub const LOOP: &str = "Loop";
pub const PICTURE: &str = "Picture";
pub const SETTINGS_PANE: &str = "Settings";
pub const PANES: &str = "Show";
pub const CLOSE: &str = "Close";
pub const CANCEL: &str = "Cancel";
pub const CANCEL_EXPORT: &str = "Cancel Export";
pub const HIDE: &str = "Keep Working";
pub const ANOTHER: &str = "Export Another";
pub const CHANGE: &str = "Change Settings";
pub const RETRY: &str = "Try Again";
pub const DETAILS: &str = "Details";
pub const SAVE_PARTIAL: &str = "Save The Finished Part";
pub const EXPORTING: &str = "Exporting";
pub const SAVING: &str = "Saving The Finished Part";
pub const MISSING: &str = "—";
pub const SMALL_TEXT: &str = "Small Text";
pub const SMALL_TEXT_REASON: &str = "The widgets share so little room that their text is smaller than on screen.";
pub const MAP_AUDIO_UNAVAILABLE: &str = "Map Audio Unavailable";
pub const NO_AUDIO_SOURCE: &str = "No Audio Source";
pub const CROP_MAP_ONLY: &str = "Crop Is Map Only";
pub const TOO_LONG: &str = "Over The File Size Limit";
pub const MIXED: &str = "Two Campaigns In One Export";
pub const FOLLOW_REASON: &str = "The camera has nothing to keep in view yet. Choose it in the map’s settings.";

pub use app_base::export_meta::{crumbs, file_name, job_of};
pub use app_base::ui_types::ExportShown as Shown;
pub use app_state::export::{clock, read_clock};
pub use widget_core::format::grouped;

fn export(event: ExportEvent) -> Act {
    Act::app(app_state::app::AppEvent::Export(event))
}

fn pressed(ctx: &egui::Context) -> Vec<(egui::Key, bool)> {
    ctx.input(|input| {
        let keys = input.events.iter().filter_map(|event| match event {
            egui::Event::Key { key, pressed: true, modifiers, .. } => Some((*key, modifiers.shift)),
            _ => None,
        });
        keys.collect()
    })
}

fn dialog_id() -> Id {
    Id::new("export dialog")
}

fn range_id() -> Id {
    Id::new("export range")
}

pub(crate) fn refused_title(why: &str) -> &'static str {
    match why {
        app_base::export_meta::NO_MAP_AUDIO => MAP_AUDIO_UNAVAILABLE,
        app_base::export_meta::NO_AUDIO_SOURCE => NO_AUDIO_SOURCE,
        _ => CROP_MAP_ONLY,
    }
}

struct HeldBack {
    title: &'static str,
    reason: String,
}

fn held_back(f: &Form<'_>) -> Option<HeldBack> {
    let mixed = f.app.campaigns().shown_role().and_then(|shown| f.job.source_role(shown).err());
    let camera = camera::needed(&f.job.framed.camera).filter(|_| f.job.map());
    mixed
        .map(|reason| HeldBack { title: MIXED, reason: reason.to_owned() })
        .or_else(|| panel::held_reason(f).map(|reason| HeldBack { title: TOO_LONG, reason }))
        .or_else(|| camera.map(|needed| HeldBack { title: needed.title, reason: FOLLOW_REASON.to_owned() }))
}

struct Form<'a> {
    app: &'a App,
    job: &'a Job,
    shown: &'a Shown<'a>,
    theme: &'a Theme,
    unavailable: &'a BTreeMap<ViewRef, String>,
    laid: Laid,
    relaid: bool,
    crumbs: Vec<String>,
    bounds: CalendarBounds,
    playhead: Option<i32>,
    narrow: bool,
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

pub(crate) fn chip_text(progress: &Progress) -> String {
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
    let pad = -m.kit.button(ButtonSize::Small).pad_x;
    m.boxed(Style { margin: taffy::Rect { left: length(pad), right: length(pad), top: length(0.0), bottom: length(0.0) }, ..build::row(0.0) }, |m| m.link(id, label).clicked())
}

impl Form<'_> {
    fn shown_hour(&self) -> i32 {
        let drawn = matches!(self.app.export().state(), Exporting::Configuring { preview: Preview::Shown, .. }).then_some(self.shown.preview).flatten();
        drawn.map_or_else(|| self.job.preview_hour(), |image| image.hour)
    }

    fn resizable(&self, id: app_state::layout::PlacementId) -> bool {
        self.laid.widgets.len() + usize::from(self.laid.map.is_some()) > 1 && !(id == MAP_TILE && self.laid.map.is_some_and(|map| self.laid.widgets.iter().all(|(_, rect)| rect.x + rect.w <= map.x + map.w && rect.y + rect.h <= map.y + map.h)))
    }
}

fn group<R>(m: &mut Menu<'_>, title: Option<&str>, f: impl FnOnce(&mut Menu<'_>) -> R) -> R {
    let c = m.kit.c;
    m.boxed(build::column(c.menu_item_gap), |m| {
        if let Some(title) = title {
            m.boxed(Style { padding: build::pad(m.kit.row().pad_x, 0.0), ..build::row(0.0) }, |m| m.text(title, TypeRole::BodyStrong, c.overlay_ink));
        }
        crate::settings_page::group(m, f)
    })
}

fn row<R>(m: &mut Menu<'_>, title: &str, f: impl FnOnce(&mut Menu<'_>) -> R) -> R {
    m.setting_row(title, Height::Form, f)
}

fn chip(m: &mut Menu<'_>, id: Id, text: &str, spoken: &str, align: PopoverAlign, body: impl FnOnce(&mut Menu<'_>, &mut dyn FnMut())) {
    chip_warned(m, id, text, spoken, (align, None), body);
}

fn chip_warned(m: &mut Menu<'_>, id: Id, text: &str, spoken: &str, (align, warn): (PopoverAlign, Option<&str>), body: impl FnOnce(&mut Menu<'_>, &mut dyn FnMut())) {
    let c = m.kit.c;
    let ctx = m.ctx();
    let open = kit_ui::popover_is_open(&ctx, id);
    let trigger = m.select_trigger_warned(id.with("trigger"), spoken, text, None, open, warn);
    if trigger.clicked() {
        kit_ui::popover_toggle(&ctx, id, Some(trigger.id));
    }
    if !kit_ui::popover_is_open(&ctx, id) {
        return;
    }
    let config = kit_ui::PopoverConfig::new(id, kit_ui::AnchorRect::of(trigger.rect), spoken).align(align).max_height(c.picker_height).width(trigger.rect.width().max(c.country_menu_width)).opener(kit_ui::popover_opener(&ctx, id));
    let out = crate::menu::popover(&ctx, &m.kit, config, |pm| {
        let mut close = false;
        body(pm, &mut || close = true);
        if close {
            pm.scope.close();
        }
    });
    if out.closed {
        kit_ui::popover_close(&ctx, id, true);
    }
}

fn covered_id() -> Id {
    Id::new("export fields covered")
}

fn number(m: &mut Menu<'_>, id: Id, name: &str, shown: String, width: f32, unit: Option<&str>) -> Option<String> {
    if m.ctx().data(|data| data.get_temp::<bool>(covered_id())).unwrap_or(false) {
        let (c, field) = (m.kit.c, m.kit.field());
        let style = Style { size: Size { width: length(width), height: length(field.height) }, padding: build::pad(field.pad_x, 0.0), align_items: AlignItems::CENTER, ..build::row(0.0) };
        let held = m.field_face(id.with("field"), false, style, |m| {
            m.boxed(build::grow(build::row(0.0)), |m| m.label(&shown, c.field_font, c.overlay_ink, false));
            if let Some(unit) = unit {
                m.text(unit, c.speed_unit_font, c.overlay_quiet_ink);
            }
        });
        held.widget_info(|| WidgetInfo::labeled(WidgetType::TextEdit, false, name));
        return None;
    }
    let held = m.ctx().data(|data| data.get_temp::<(String, String)>(id)).filter(|(at, _)| *at == shown);
    let mut text = held.map_or_else(|| shown.clone(), |(_, text)| text);
    let response = m.boxed(Style { size: Size { width: length(width), height: auto() }, ..build::row(0.0) }, |m| m.field_with(id.with("field"), &mut text, name, "", FieldExtras { icon: None, unit, refused: false }));
    m.ctx().data_mut(|data| data.insert_temp(id, (shown.clone(), text.clone())));
    (response.lost_focus() && text.trim() != shown).then(|| text.trim().to_owned())
}

fn trimmed(value: f64) -> String {
    let shown = format!("{value:.2}");
    shown.trim_end_matches('0').trim_end_matches('.').to_owned()
}

pub fn shaped(job: &Job, shape: Shape) -> ExportConfig {
    let config = job.config;
    let size = match (config.output, shape) {
        (_, Shape::View) => [config.width, config.height],
        (Output::Loop(_), shape) => shape.usual_size(true, [config.width, config.height]),
        (_, shape) => shape.usual_size(false, [config.width, config.height]),
    };
    let crop = app_state::export::Crop::fit(job.source(), size);
    ExportConfig { shape, width: size[0], height: size[1], crop: if config.crop.is_full() { config.crop } else { crop }, ..config }
}

fn outputs(m: &mut Menu<'_>, job: &Job, full: bool, edit: &mut dyn FnMut(ExportConfig)) {
    let config = job.config;
    let outputs = [(VIDEO, Output::Video), (LOOP, Output::Loop(LoopFormat::Gif)), (PICTURE, Output::Picture)];
    let labels = outputs.map(|(label, _)| label);
    let selected = outputs.iter().position(|(_, output)| std::mem::discriminant(output) == std::mem::discriminant(&config.output));
    let segments = Segments::new(OUTPUT, &labels, selected);
    if let Some(at) = m.segments(Id::new("export output"), &if full { segments.full() } else { segments }) {
        edit(ExportConfig { output: outputs[at].1, ..config });
    }
}

fn shapes(m: &mut Menu<'_>, job: &Job, full: bool, edit: &mut dyn FnMut(ExportConfig)) {
    let shapes = [Shape::Wide, Shape::Tall, Shape::Square, Shape::View];
    let labels = shapes.map(Shape::label);
    let segments = Segments::new(SHAPE, &labels, shapes.iter().position(|shape| *shape == job.config.shape));
    if let Some(at) = m.segments(Id::new("export shape"), &if full { segments.full() } else { segments }) {
        edit(shaped(job, shapes[at]));
    }
}

fn formats(m: &mut Menu<'_>, f: &Form<'_>, edit: &mut dyn FnMut(ExportConfig)) {
    outputs(m, f.job, true, edit);
    shapes(m, f.job, true, edit);
}

fn head(m: &mut Menu<'_>, f: &Form<'_>, configuring: bool, acts: &mut Vec<Act>) -> bool {
    let c = m.kit.c;
    let gap = c.menu_item_gap + c.menu_item_gap;
    let style = Style { size: Size { width: auto(), height: length(c.export_head_height) }, padding: taffy::Rect { left: length(c.export_preview_pad), right: length(gap), top: length(0.0), bottom: length(0.0) }, align_items: AlignItems::CENTER, flex_shrink: 0.0, ..build::row(gap) };
    let mut edits = Vec::new();
    let closed = m.boxed(style, |m| {
        m.text(EXPORT, TypeRole::Body, c.overlay_quiet_ink);
        for (at, crumb) in f.crumbs.iter().enumerate() {
            m.icon(Icon::ChevronRight, c.chevron_icon_size, c.overlay_quiet_ink, false);
            let last = at + 1 == f.crumbs.len();
            m.text(crumb, if last { TypeRole::BodyStrong } else { TypeRole::Body }, if last { c.overlay_ink } else { c.overlay_quiet_ink });
        }
        if configuring {
            m.space_x(gap);
            presets::button(m, f, acts);
        }
        m.filler();
        if configuring && !f.narrow {
            let mut edit = |next: ExportConfig| edits.push(next);
            let middle = Style { flex_shrink: 0.0, ..build::column(0.0) };
            m.boxed(middle.clone(), |m| outputs(m, f.job, false, &mut edit));
            m.boxed(middle, |m| shapes(m, f.job, false, &mut edit));
        }
        m.icon_button(Id::new("export close"), Icon::Close, CLOSE, false, Availability::Open).clicked()
    });
    acts.extend(edits.into_iter().filter(|next| *next != f.job.config).map(|next| export(ExportEvent::Edit(next))));
    closed
}

fn bar(m: &mut Menu<'_>, fraction: f32) {
    let c = m.kit.c;
    m.boxed(Style { size: Size { width: auto(), height: length(c.export_progress_height) }, ..Default::default() }, |m| {
        m.span(0.0, 1.0, c.export_progress_height, c.shell_track, true);
        m.span(0.0, fraction, c.export_progress_height, c.primary_band, true);
    });
}

fn foot(m: &mut Menu<'_>, f: &Form<'_>, held: Option<&HeldBack>, acts: &mut Vec<Act>) {
    let c = m.kit.c;
    let state = f.app.export().state();
    let style = Style { size: Size { width: auto(), height: length(c.export_foot_height) }, padding: build::pad(c.export_preview_pad, 0.0), align_items: AlignItems::CENTER, flex_shrink: 0.0, ..build::row(c.popover_gap) };
    let ctx = m.ctx();
    let press = |m: &mut Menu<'_>, id: &str, kind: ButtonKind, label: &str| m.button_as(Id::new(id), kind, ButtonSize::Regular, None, label, true).clicked();
    m.boxed(style, |m| match state {
        Exporting::Idle => {}
        Exporting::Configuring { picking, .. } => {
            m.text(&panel::summary(f), TypeRole::Label, c.overlay_quiet_ink);
            m.filler();
            if let Some(held) = held {
                let (title, ()) = m.hit(Id::new("export held"), Look::Bare, Sense::hover() | Sense::focusable_noninteractive(), build::row(c.menu_item_gap), |m, _| {
                    m.icon(Icon::Alert, m.kit.menu.icon, c.warning_mark, false);
                    m.text(held.title, TypeRole::LabelStrong, c.overlay_ink);
                });
                title.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, held.title));
                m.ctx().accesskit_node_builder(title.id, |node| node.set_description(held.reason.as_str()));
                kit_ui::reason_tip(title, &m.kit, &held.reason);
            }
            if press(m, "export cancel", ButtonKind::Secondary, CANCEL) {
                acts.push(export(ExportEvent::Dismiss));
            }
            let ready = picking.is_none() && held.is_none();
            let start = m.button_as(Id::new("export start"), ButtonKind::Primary, ButtonSize::Regular, None, EXPORT, ready);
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
            if press(m, "export hide", ButtonKind::Secondary, HIDE) {
                acts.push(export(ExportEvent::Hide));
            }
            if press(m, "export cancel running", ButtonKind::Secondary, CANCEL_EXPORT) {
                acts.push(export(ExportEvent::Cancel));
            }
        }
        Exporting::Saving { .. } => m.label(SAVING, TypeRole::LabelStrong, c.overlay_ink, false),
        Exporting::Done { .. } => {
            m.filler();
            if press(m, "export another", ButtonKind::Secondary, ANOTHER) {
                acts.push(export(ExportEvent::Another));
            }
            if press(m, "export done close", ButtonKind::Primary, CLOSE) {
                acts.push(export(ExportEvent::Dismiss));
            }
        }
        Exporting::Failed { why, partial, .. } => {
            let shown = chrome_controls::status::failure(finish::FAILED, RETRY, why);
            m.boxed(build::grow(build::row(0.0)), |m| {
                if let Some(reason) = shown.reason {
                    m.wrapped(reason, TypeRole::Label, c.overlay_ink);
                }
            });
            if shown.details.is_some() && press(m, "export details button", ButtonKind::Quiet, DETAILS) {
                acts.extend(kit_ui::status_act(Some(kit_ui::Press::Details), &shown, || None));
            }
            if let Some(through) = partial
                && press(m, "export partial", ButtonKind::Secondary, &format!("{SAVE_PARTIAL} ({})", widget_core::date::format_date_time(*through)))
            {
                acts.push(export(ExportEvent::SavePartial));
            }
            if press(m, "export failed change", ButtonKind::Secondary, CHANGE) {
                acts.push(export(ExportEvent::Another));
            }
            if press(m, "export retry", ButtonKind::Primary, RETRY) {
                acts.push(export(ExportEvent::Retry));
            }
        }
        Exporting::Cancelled { .. } => {
            m.filler();
            if press(m, "export cancelled change", ButtonKind::Secondary, CHANGE) {
                acts.push(export(ExportEvent::Another));
            }
            if press(m, "export cancelled retry", ButtonKind::Primary, RETRY) {
                acts.push(export(ExportEvent::Retry));
            }
        }
    });
}

fn done_toast(ctx: &egui::Context, kit: &Kit, output: &Path, acts: &mut Vec<Act>) {
    let name = output.file_name().map_or_else(|| output.display().to_string(), |name| name.to_string_lossy().into_owned());
    let text = format!("Saved {name}");
    let shown = Toast { id: Id::new("export done toast"), icon: Icon::Check, tone: kit.c.positive_ink, text: &text, action: Some(finish::SHOW_IN_FOLDER), countdown: None, lasts: true };
    match toast(ctx, kit, &shown) {
        ToastOutcome::Shown => {}
        ToastOutcome::Action => {
            acts.push(export(ExportEvent::Reveal));
            acts.push(export(ExportEvent::Dismiss));
        }
        ToastOutcome::Closed | ToastOutcome::Expired => acts.push(export(ExportEvent::Dismiss)),
    }
}

pub(crate) fn match_view(target: Option<&Target>, spots: &[crate::arrange::Spot], view: Vec2) -> Vec2 {
    match target {
        Some(Target::Widget(_, id)) => spots.iter().find(|spot| spot.placement == *id).map_or(view, |spot| spot.rect.size()),
        Some(Target::Page(_) | Target::Map) | None => view,
    }
}

fn inspector(m: &mut Menu<'_>, f: &Form<'_>, acts: &mut Vec<Act>) {
    let c = m.kit.c;
    let covered = kit_ui::any_popover_except(&m.ctx(), Some(dialog_id())) || calendar::is_open(&m.ctx(), range_id());
    m.ctx().data_mut(|data| data.insert_temp(covered_id(), covered));
    let compact = m.kit.compact();
    let kit = std::mem::replace(&mut m.kit, compact);
    m.boxed(build::column(c.export_group_gap), |m| {
        let selected = f.app.export().selected();
        if selected == Some(MAP_TILE) && f.job.map() {
            tile::back(m, app_base::catalogue::MAP_TITLE, acts);
            camera::camera_group(m, f, acts);
        } else if let Some(tile) = selected.and_then(|id| f.job.framed.board.tile(id)) {
            tile::panel(m, f, tile, acts);
        } else {
            panel::panel(m, f, acts);
        }
        if let Some(why) = app_base::export_meta::refused(f.job) {
            m.status(Id::new("export refused"), &kit_ui::Status::failed(refused_title(why)).reason(why));
        }
    });
    m.kit = kit;
}

fn keys(m: &mut Menu<'_>, app: &App, acts: &mut Vec<Act>) {
    let ctx = m.ctx();
    if app.input().typing() || kit_ui::any_popover_except(&ctx, Some(dialog_id())) || calendar::is_open(&ctx, range_id()) {
        return;
    }
    let ctrl = egui::Modifiers::CTRL;
    let (undo, redo, escape) = ctx.input_mut(|input| {
        let redo = input.consume_key(ctrl | egui::Modifiers::SHIFT, egui::Key::Z) || input.consume_key(ctrl, egui::Key::Y);
        (input.consume_key(ctrl, egui::Key::Z), redo, input.key_pressed(egui::Key::Escape))
    });
    if redo {
        acts.push(export(ExportEvent::Redo));
    } else if undo {
        acts.push(export(ExportEvent::Undo));
    }
    if escape && app.export().selected().is_some() {
        m.scope.consume_escape();
        acts.push(export(ExportEvent::Select(None)));
    }
}

pub fn draw(ctx: &egui::Context, kit: &Kit, app: &App, shown: &Shown<'_>, viewport: Option<[u32; 2]>, unavailable: &BTreeMap<ViewRef, String>, acts: &mut Vec<Act>) {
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
    let size = crate::menu::modal::fitted(ctx, kit, ctx.content_rect().size() - Vec2::splat(c.export_edge + c.export_edge)).floor();
    let running = app.export().running();
    let reads = job.framed.reader.as_ref().map_or(app_state::layout::Reads::Shown, |reader| app_state::layout::Reads::Role(reader.role));
    let read = app.read_by(reads);
    let bounds = read.filter(|(branch, _)| branch.id == job.branch).map_or_else(|| CalendarBounds::from_extent(job.extent, &[]), |(branch, _)| CalendarBounds::from_branch(branch));
    let playhead = read.and_then(|(_, now)| now);
    let body = (size.y - c.export_head_height - c.export_foot_height - c.control_stroke - c.control_stroke).max(1.0);
    let pads = Vec2::splat(c.export_preview_pad + c.export_preview_pad);
    let beside = Vec2::new(size.x - c.export_form_width - c.control_stroke, body) - pads;
    let narrow = beside.x < c.export_preview_min_width;
    let (settings, mode) = (app.settings().value(), kit.tokens.mode);
    let theme = &crate::style::theme(settings, mode).unwrap_or_else(|_| crate::style::built_in(settings, mode));
    let laid = app_base::export_meta::laid(theme, app.pages().catalogue(), job);
    let drawn_key = Id::new("export laid when drawn");
    if matches!(preview, None | Some(Preview::Shown)) {
        ctx.data_mut(|data| data.insert_temp(drawn_key, std::sync::Arc::new(laid.clone())));
    }
    let relaid = ctx.data(|data| data.get_temp::<std::sync::Arc<Laid>>(drawn_key)).is_some_and(|drawn| *drawn != laid);
    let crumbs = crumbs(app.pages(), job);
    let label = format!("{EXPORT} {}", crumbs.join(" "));
    let f = Form { app, job, shown, theme, unavailable, laid, relaid, crumbs, bounds, playhead, narrow };
    let pane_key = Id::new("export pane shown");
    let previewing = narrow && ctx.data(|data| data.get_temp::<bool>(pane_key)).unwrap_or(true);
    let form = |m: &mut Menu<'_>, width: Option<f32>, height: f32, acts: &mut Vec<Act>| {
        let grow = if width.is_some() { 0.0 } else { 1.0 };
        m.boxed(Style { size: Size { width: width.map_or_else(auto, length), height: length(height) }, flex_grow: grow, flex_shrink: 0.0, ..build::column(0.0) }, |m| {
            m.scroll(Id::new(("export form scroll", f.app.export().selected().map(|id| id.0))), height, |m| {
                let pad = c.export_group_gap;
                m.boxed(Style { padding: build::pad(pad, pad), ..build::column(0.0) }, |m| inspector(m, &f, acts));
            });
        });
    };
    let mut close = false;
    let mut scene = None;
    let out = modal(ctx, kit, &Modal { id: dialog_id(), label: &label, width: size.x, height: Some(size.y), radius: Some(c.overlay_radius) }, |m| {
        if preview.is_some() {
            keys(m, app, acts);
        }
        close = head(m, &f, preview.is_some(), acts);
        hair(m, true);
        if preview.is_none() {
            scene = Some(finish::pane(m, &f, Vec2::new(size.x, body), acts));
        } else if narrow {
            let switch = Style { size: Size { width: auto(), height: length(c.export_head_height) }, padding: build::pad(c.export_preview_pad, 0.0), justify_content: JustifyContent::CENTER, align_items: AlignItems::STRETCH, ..build::column(0.0) };
            let chosen = m.boxed(switch, |m| m.segments(Id::new("export panes"), &Segments::new(PANES, &[editor::PREVIEW, SETTINGS_PANE], Some(usize::from(!previewing))).full()));
            if let Some(at) = chosen {
                m.ctx().data_mut(|data| data.insert_temp(pane_key, at == 0));
            }
            hair(m, true);
            let height = (body - c.export_head_height - c.control_stroke).max(1.0);
            m.boxed(Style { size: Size { width: auto(), height: length(height) }, align_items: AlignItems::STRETCH, ..build::row(0.0) }, |m| {
                if previewing {
                    scene = Some(editor::pane(m, &f, preview, Vec2::new(size.x, height) - pads, acts));
                } else {
                    form(m, None, height, acts);
                }
            });
        } else {
            m.boxed(Style { size: Size { width: auto(), height: length(body) }, align_items: AlignItems::STRETCH, ..build::row(0.0) }, |m| {
                scene = Some(editor::pane(m, &f, preview, beside, acts));
                hair(m, false);
                form(m, Some(c.export_form_width), body, acts);
            });
        }
        hair(m, true);
        foot(m, &f, held_back(&f).as_ref(), acts);
    });
    if let Some(scene) = &scene {
        editor::paint(ctx, kit, &f, scene);
    }
    if close || out.dismissed {
        crate::menu::modal::closed(ctx, dialog_id());
        calendar::close(ctx, range_id());
        acts.push(export(if running { ExportEvent::Hide } else { ExportEvent::Dismiss }));
    }
}
