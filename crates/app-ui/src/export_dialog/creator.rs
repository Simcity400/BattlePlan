use app_base::export_plan::{self, Estimate};
use app_state::export::{CameraMode, CameraSpec, Corner, ExportConfig, ExportEvent, FollowTarget, Gesture, InterfaceScale, Job, LayoutSpec, LoopFormat, Output, Placed, Seam, Shape, Target, Template, UnitRef};
use app_state::export::{FramePoint, PixelSize};
use app_state::layout::{PageId, PlacementId};
use egui::{Id, Sense};
use scene_style::{ColourRole, TypeRole};
use taffy::prelude::*;

use super::{export, group, hair, link, row, Form};
use crate::chrome::Act;
use crate::components::picker::{self, PickerAction, PickerConfig, PickerEntry};
use crate::components::{self as kit_ui, Availability, Kind as ButtonKind, Size as ButtonSize};
use crate::icons::Icon;
use crate::menu::build::{self, FieldExtras, Height, Marks, Menu, RowState, Segments};
use crate::menu::{Kind, Look};

fn mark_side(m: &Menu<'_>) -> f32 {
    m.kit.button(ButtonSize::Small).height
}

pub const CAMERA: &str = "Camera";
pub const FIXED: &str = "Fixed";
pub const SCRIPTED: &str = "Scripted Move";
pub const FOLLOW: &str = "Follow";
pub const FRONT: &str = "Front";
pub const TERRITORY: &str = "Territory";
pub const UNIT: &str = "Unit";
pub const COUNTRY: &str = "Country";
pub const CHOOSE_COUNTRY: &str = "Choose A Country";
pub(crate) const CHOOSE_UNIT: &str = "Choose A Unit";
pub(crate) const NO_COUNTRY_TO_FOLLOW: &str = "No Country To Follow";
pub(crate) const NO_UNIT_TO_FOLLOW: &str = "No Unit To Follow";
pub const FIND_COUNTRY: &str = "Find A Country";
pub(crate) const FIND_UNIT: &str = "Find A Unit";
pub(crate) const FRAME_THIS_DATE: &str = "Frame This Date";
pub(crate) const SCRIPTED_TIP: &str = "Frame the map at dates you choose; the camera moves between them";
pub const LAYOUT: &str = "Layout";
pub const WIDGET: &str = "Widget";
pub(crate) const CORNER: &str = "Corner";
pub(crate) const WIDGETS: &str = "Widgets";
pub(crate) const LOOP: &str = "Loop";
pub const FORMAT: &str = "Format";
pub(crate) const SEAM: &str = "Seam";
pub(crate) const START_EQUALS_END: &str = "Start Equals End";
pub(crate) const PING_PONG: &str = "Ping-Pong";
pub(crate) const START_EQUALS_END_TIP: &str = "The camera returns to its first framing; the date jumps back";
pub(crate) const PING_PONG_TIP: &str = "Plays forward, then back to the start";
pub(crate) const ADVANCED: &str = "Advanced";
pub const INTERFACE_SCALE: &str = "Interface Scale";
pub const SIZE_LIMIT: &str = "Size Limit";
pub(crate) const NO_LIMIT: &str = "None";
pub(crate) const ESTIMATE: &str = "Estimate";
pub(crate) const SHORTEN: &str = "Shorten";
pub(crate) const PLAY_FASTER: &str = "Play Faster";
pub const AUTO: &str = "Auto";
pub(crate) const RESET_FRAMING: &str = "Reset Framing";
pub(crate) const CHOOSE_WIDGET: &str = "Choose A Widget";
pub use app_state::export::SIZE_LIMITS as LIMITS;
pub const ARMIES: &str = "Armies";
pub const DIVISIONS: &str = "Divisions";

const CHIPS: &[&str] = &["export limit", "export country", "export unit", "export slot 0", "export slot 1", "export widgets", "export size"];

fn chip(m: &mut Menu<'_>, id: Id, text: &str, spoken: &str, warn: Option<&str>, listed: bool, body: impl FnOnce(&mut Menu<'_>, &mut dyn FnMut())) {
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
    let config = kit_ui::PopoverConfig::new(id, kit_ui::AnchorRect::of(trigger.rect), spoken).align(kit_ui::PopoverAlign::End).max_height(c.picker_height).opener(kit_ui::popover_opener(&ctx, id));
    let config = if listed { config.width(trigger.rect.width().max(c.country_menu_width)) } else { config.min_width(trigger.rect.width().max(c.widget_menu_min_width)) };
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

pub(super) struct Needed {
    pub title: &'static str,
    pub action: &'static str,
    chip: &'static str,
}

pub(super) fn needed(camera: &CameraSpec) -> Option<Needed> {
    camera.refusal()?;
    Some(match camera.follow {
        FollowTarget::Unit if camera.unit.is_none() => Needed { title: NO_UNIT_TO_FOLLOW, action: CHOOSE_UNIT, chip: "export unit" },
        _ => Needed { title: NO_COUNTRY_TO_FOLLOW, action: CHOOSE_COUNTRY, chip: "export country" },
    })
}

pub(super) fn open_selector(ctx: &egui::Context, needed: &Needed) {
    let id = Id::new(needed.chip);
    kit_ui::popover_open(ctx, id, Some(id.with("trigger")));
}

pub(crate) fn chip_open(ctx: &egui::Context) -> bool {
    CHIPS.iter().any(|name| kit_ui::popover_is_open(ctx, Id::new(name)))
}

fn glyph(m: &mut Menu<'_>, aspect: f32, ink: ColourRole) {
    let c = m.kit.c;
    let box_side = mark_side(m);
    let (w, h) = if aspect >= 1.0 { (box_side, box_side / aspect) } else { (box_side * aspect, box_side) };
    m.boxed(Style { size: build::sq(box_side, box_side), justify_content: JustifyContent::CENTER, align_items: AlignItems::CENTER, ..Default::default() }, |m| {
        m.add(Style { size: Size { width: length(w.round()), height: length(h.round()) }, ..Default::default() }, Kind::Plate { fill: None, line: Some((ink, 1.0)), width: c.control_stroke, radius: 0.0 });
    });
}

pub(super) fn tiles(m: &mut Menu<'_>, job: &Job, edit: &mut dyn FnMut(ExportConfig)) {
    let c = m.kit.c;
    let config = job.config;
    m.boxed(Style { padding: build::pad(c.menu_row_pad_x, c.menu_row_pad_y), ..build::row(c.menu_item_gap + c.menu_item_gap) }, |m| {
        for shape in Shape::ALL {
            let chosen = config.shape == shape;
            let aspect = shape.aspect(job.framed.viewport).unwrap_or_else(wide);
            let style = Style { flex_grow: 1.0, flex_basis: length(0.0), size: Size { width: auto(), height: length(c.export_row_min_height + mark_side(m) * c.export_tile_glyph_ratio) }, justify_content: JustifyContent::CENTER, align_items: AlignItems::CENTER, ..build::column(c.menu_item_gap) };
            let (response, ()) = m.hit(Id::new(("export shape", shape.label())), Look::Card { selected: chosen }, Sense::click(), style, |m, _| {
                glyph(m, aspect, if chosen { c.tab_selected_ink } else { c.overlay_quiet_ink });
                m.text(shape.label(), TypeRole::LabelStrong, if chosen { c.overlay_ink } else { c.overlay_quiet_ink });
            });
            response.widget_info(|| {
                let mut info = egui::WidgetInfo::labeled(egui::WidgetType::RadioButton, true, shape.label());
                info.selected = Some(chosen);
                info
            });
            if response.clicked() && !chosen {
                edit(shaped(job, shape));
            }
        }
    });
}

pub fn shaped(job: &Job, shape: Shape) -> ExportConfig {
    let config = job.config;
    let size = match (config.output, shape) {
        (Output::Loop(_), Shape::View) | (_, Shape::View) => job.framed.viewport.map(|view| app_state::export::within(view, [app_state::export::LONG_SIDE, app_state::export::SHORT_SIDE])).unwrap_or([config.width, config.height]),
        (Output::Loop(_), shape) => shape.loop_sizes().first().copied().unwrap_or([config.width, config.height]),
        (_, shape) => shape.sizes().iter().map(|(_, size)| *size).find(|size| size[0].min(size[1]) == app_state::export::DEFAULT_SIZE[1]).or_else(|| shape.sizes().first().map(|(_, size)| *size)).unwrap_or([config.width, config.height]),
    };
    let crop = app_state::export::Crop::fit(job.source(), size);
    ExportConfig { shape, width: size[0], height: size[1], crop: if config.crop.is_full() { config.crop } else { crop }, ..config }
}

pub(super) fn sizes_of(job: &Job) -> Vec<(String, PixelSize)> {
    let config = job.config;
    let named = |size: PixelSize| format!("{} × {}", size[0], size[1]);
    match (config.output, config.shape) {
        (_, Shape::View) => {
            let view = job.framed.viewport.map(|view| app_state::export::within(view, [app_state::export::LONG_SIDE, app_state::export::SHORT_SIDE]));
            view.into_iter().map(|size| (format!("{} · {}", super::MATCH_VIEW, named(size)), size)).collect()
        }
        (Output::Loop(_), shape) => shape.loop_sizes().iter().map(|size| (named(*size), *size)).collect(),
        (_, shape) => shape.sizes().iter().map(|(name, size)| (if *name == named(*size) { named(*size) } else { format!("{name} · {}", named(*size)) }, *size)).collect(),
    }
}

pub(super) fn size_choice(m: &mut Menu<'_>, f: &Form<'_>, estimate: Option<&Estimate>, edit: &mut dyn FnMut(ExportConfig)) {
    let job = f.job;
    let config = job.config;
    let limited = config.size_limit.is_some();
    let sizes = sizes_of(job);
    let current = [config.width, config.height];
    let text = if limited && config.auto_size {
        estimate.map_or_else(|| AUTO.to_owned(), |estimate| format!("{AUTO} · {} × {}", estimate.size()[0], estimate.size()[1]))
    } else {
        sizes.iter().find(|(_, size)| *size == current).map_or_else(|| format!("{} · {} × {}", super::CUSTOM, config.width, config.height), |(label, _)| label.clone())
    };
    let options: Vec<(Option<PixelSize>, String)> = limited.then(|| (None, AUTO.to_owned())).into_iter().chain(sizes.iter().map(|(label, size)| (Some(*size), label.clone()))).collect();
    let chosen = if limited && config.auto_size { None } else { Some(current) };
    let width = m.kit.c.settings_select_width;
    if let Some(next) = m.select_marked(Id::new("export size"), super::RESOLUTION, &chosen, &options, width, &Marks { shown: Some(&text), ..Default::default() }) {
        edit(match next {
            None => ExportConfig { auto_size: true, ..config },
            Some(size) => ExportConfig { width: size[0], height: size[1], auto_size: false, ..config },
        });
    }
}

pub(super) fn widgets_row(m: &mut Menu<'_>, f: &Form<'_>, acts: &mut Vec<Act>) {
    let job = f.job;
    let Target::Page(page) = &job.target else { return };
    let Some((most, why)) = job.config.shape.widget_limit() else { return };
    let placements = f.app.pages().placements_of(page).unwrap_or_default();
    let order: Vec<PlacementId> = crate_order(placements);
    let chosen: Vec<PlacementId> = if job.framed.layout.widgets.is_empty() { order.iter().copied().take(app_state::export::DEFAULT_WIDGETS).collect() } else { job.framed.layout.widgets.clone() };
    let names: Vec<(PlacementId, String)> = order.iter().filter_map(|id| placements.iter().find(|placement| placement.id == *id).map(|placement| (*id, f.app.pages().title(placement).into_owned()))).collect();
    let text = names.iter().filter(|(id, _)| chosen.contains(id)).map(|(_, name)| name.as_str()).collect::<Vec<_>>().join(", ");
    row(m, WIDGETS, None, |m| {
        chip(m, Id::new("export widgets"), &text, WIDGETS, None, false, |pm, _| {
            let listed = names.iter().filter(|(id, _)| chosen.contains(id)).chain(names.iter().filter(|(id, _)| !chosen.contains(id)));
            for (id, name) in listed {
                let on = chosen.contains(id);
                let held = !on && chosen.len() >= most;
                let response = pm.choice_row(Id::new(("export widget pick", id.0)), name, on, None, if held { Availability::Held(why) } else { Availability::Open });
                if response.clicked() && !held
                    && let Ok(next) = app_state::export::toggle_widget(&chosen, &order, *id, job.config.shape)
                {
                    acts.push(export(ExportEvent::Widgets(next)));
                }
            }
        });
    });
}

fn crate_order(placements: &[app_state::layout::Placement]) -> Vec<PlacementId> {
    app_state::export::page_widgets(placements, &[], Shape::Wide).into_iter().map(|placement| placement.id).collect()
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

pub(super) fn advanced(m: &mut Menu<'_>, f: &Form<'_>, acts: &mut Vec<Act>, edit: &mut dyn FnMut(ExportConfig)) {
    let c = m.kit.c;
    let job = f.job;
    let config = job.config;
    let open = f.app.export().advanced();
    let summary = app_state::export::advanced_summary(&config);
    let shown = summary.filter(|_| !open);
    let (response, ()) = m.boxed(Style { padding: build::pad(c.menu_row_pad_x, 0.0), ..build::row(0.0) }, |m| {
        m.disclosure(Id::new("export advanced"), ADVANCED, open, Height::Form, |m| {
            if let Some(summary) = &shown {
                m.crossfade(Id::new("export advanced summary"), summary, TypeRole::Label, c.overlay_quiet_ink);
            }
        })
    });
    if response.clicked() {
        acts.push(export(ExportEvent::Advanced(!open)));
    }
    if !open {
        return;
    }
    hair(m, true);
    let map = matches!(job.target, Target::Map);
    let size = [config.width, config.height];
    let steps = std::iter::once(InterfaceScale::Auto).chain(app_state::export::INTERFACE_STEPS.map(InterfaceScale::Percent)).collect::<Vec<_>>();
    let labels: Vec<String> = steps.iter().map(|step| step.label()).collect();
    let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
    let held: Vec<usize> = steps.iter().enumerate().filter(|(_, step)| app_state::export::interface_held(size, **step, map).is_some()).map(|(at, _)| at).collect();
    let tips: Vec<&str> = steps.iter().map(|step| if app_state::export::interface_held(size, *step, map).is_some() { app_state::export::MAP_INTERFACE_HELD } else { "" }).collect();
    row(m, INTERFACE_SCALE, None, |m| {
        if let Some(at) = m.segments(Id::new("export interface"), &Segments::new(INTERFACE_SCALE, &refs, steps.iter().position(|step| *step == config.interface)).tips(&tips).held(&held)) {
            edit(ExportConfig { interface: steps[at], ..config });
        }
    });
    if config.output == Output::Picture {
        return;
    }
    hair(m, true);
    let text = config.size_limit.map_or_else(|| NO_LIMIT.to_owned(), app_state::export::megabytes_label);
    row(m, SIZE_LIMIT, None, |m| {
        chip(m, Id::new("export limit"), &text, SIZE_LIMIT, None, false, |pm, close| {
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
            let response = pm.field_with(key.with("field"), &mut typed, super::CUSTOM, super::CUSTOM, FieldExtras { icon: None, unit: Some("MB"), refused: bad });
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
    row(m, ESTIMATE, None, |m| match &estimate {
        None => m.text(export_plan::ESTIMATING, TypeRole::Label, c.shell_faint_ink),
        Some(Err(why)) => {
            let (response, ()) = m.hit(Id::new("export estimate refused"), Look::Bare, Sense::hover(), build::row(0.0), |m, _| m.text(super::MISSING, TypeRole::Label, c.negative_ink));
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
    m.boxed(Style { padding: build::pad(c.menu_row_pad_x, c.menu_row_pad_y), justify_content: JustifyContent::FLEX_END, ..build::row(c.menu_item_gap) }, |m| {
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

fn framing_place(job: &Job) -> Option<app_state::map::Place> {
    let camera = &job.framed.camera;
    let hour = job.preview_hour();
    job.framed.pending.or_else(|| camera.framings.iter().find(|framing| framing.hour == hour).map(|framing| framing.place)).or_else(|| {
        let framings: Vec<video_export::camera::Framing> = camera.framings.iter().map(|framing| video_export::camera::Framing { hour: framing.hour, view: video_export::camera::View { x: framing.place.x, z: framing.place.z, height: framing.place.height } }).collect();
        video_export::camera::scripted(&framings, f64::from(hour)).map(|view| app_state::map::Place { x: view.x, z: view.z, height: view.height })
    }).or(job.framed.place)
}

pub(super) fn camera_group(m: &mut Menu<'_>, f: &Form<'_>, acts: &mut Vec<Act>) {
    let c = m.kit.c;
    let job = f.job;
    let camera = (*job.framed.camera).clone();
    let config = job.config;
    let send = |acts: &mut Vec<Act>, next: CameraSpec| acts.push(export(ExportEvent::Camera(next)));
    group(m, CAMERA, |m| {
        let modes = [CameraMode::Fixed, CameraMode::Scripted, CameraMode::Follow];
        m.boxed(Style { padding: build::pad(c.menu_row_pad_x, c.menu_row_pad_y), ..build::column(0.0) }, |m| {
            if let Some(at) = m.segments(Id::new("export camera mode"), &Segments::new(CAMERA, &[FIXED, SCRIPTED, FOLLOW], modes.iter().position(|mode| *mode == camera.mode)).tips(&["", SCRIPTED_TIP, ""]).full()) {
                send(acts, CameraSpec { mode: modes[at], ..camera.clone() });
            }
        });
        match camera.mode {
            CameraMode::Fixed => {}
            CameraMode::Scripted => {
                let preview = job.preview_hour();
                for (at, framing) in camera.framings.iter().enumerate() {
                    hair(m, true);
                    let chosen = framing.hour == preview;
                    let moment = super::clock(f64::from(framing.hour - config.from) / config.hours_per_second.max(f64::MIN_POSITIVE));
                    let style = Style { min_size: Size { width: auto(), height: length(c.export_row_min_height) }, padding: build::pad(c.menu_row_pad_x, c.menu_row_pad_y), align_items: AlignItems::CENTER, ..build::row(c.menu_row_gap) };
                    let id = Id::new(("export framing", framing.hour));
                    let (response, removed) = m.menu_row(id, &RowState { selected: chosen, ..RowState::default() }, style, |m, response| {
                        m.text(&(at + 1).to_string(), TypeRole::LabelFigure, c.overlay_quiet_ink);
                        let thumb = f.shown.thumbs.iter().find(|(held, _)| held == framing).map(|(_, texture)| *texture);
                        let (frame, ()) = m.hit(id.with("thumb"), Look::Bare, Sense::hover(), build::fixed(c.export_thumb_width, c.export_thumb_height), |m, _| {
                            if thumb.is_none() {
                                m.add(Style { flex_grow: 1.0, ..Default::default() }, Kind::Hatch { radius: 0.0 });
                            }
                        });
                        if let Some(texture) = thumb {
                            m.ui.painter().image(texture, frame.rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
                        }
                        m.boxed(build::grow(build::column(0.0)), |m| {
                            m.text(&widget_core::date::format_date_time(framing.hour), TypeRole::Figure, c.overlay_ink);
                            m.text(&moment, TypeRole::Label, c.overlay_quiet_ink);
                        });
                        (response.hovered() || chosen) && m.icon_button(id.with("remove"), Icon::Close, "Remove This Framing", false, Availability::Open).clicked()
                    });
                    if removed {
                        let mut next = camera.clone();
                        next.framings.retain(|held| held.hour != framing.hour);
                        send(acts, next);
                    } else if response.clicked() {
                        acts.push(export(ExportEvent::Seek(framing.hour)));
                    }
                    if chosen && response.has_focus() {
                        let (up, down, delete) = m.ctx().input(|input| (input.key_pressed(egui::Key::ArrowUp), input.key_pressed(egui::Key::ArrowDown), input.key_pressed(egui::Key::Delete)));
                        let neighbour = if up { at.checked_sub(1) } else if down { Some(at + 1) } else { None };
                        if let Some(next) = neighbour.and_then(|at| camera.framings.get(at)) {
                            acts.push(export(ExportEvent::Seek(next.hour)));
                        }
                        if delete {
                            let mut next = camera.clone();
                            next.framings.retain(|held| held.hour != framing.hour);
                            send(acts, next);
                        }
                    }
                }
                hair(m, true);
                let taken = camera.framings.iter().any(|framing| framing.hour == preview);
                let date = widget_core::date::date_parts(preview).map_or_else(|| widget_core::date::format_date_time(preview), |parts| parts.full);
                let tip = if taken { format!("{date} already has a framing") } else { format!("Adds the preview's framing at {date}") };
                m.boxed(Style { padding: build::pad(c.menu_row_pad_x, c.menu_row_pad_y), ..build::row(0.0) }, |m| {
                    let response = m.button_held(Id::new("export frame this date"), ButtonKind::Quiet, ButtonSize::Small, Some(Icon::Plus), FRAME_THIS_DATE, if taken { Availability::Held(&tip) } else { Availability::Open });
                    let response = if taken { response } else { crate::components::on_hover_tooltip(response, &m.kit, &tip, false) };
                    if response.clicked() && !taken
                        && let Some(place) = framing_place(job)
                    {
                        let mut next = camera.clone();
                        next.add_framing(app_state::export::KeyFraming { hour: preview, place });
                        send(acts, next);
                    }
                });
            }
            CameraMode::Follow => {
                hair(m, true);
                let targets = [FollowTarget::Front, FollowTarget::Territory, FollowTarget::Unit];
                row(m, FOLLOW, None, |m| {
                    if let Some(at) = m.segments(Id::new("export follow target"), &Segments::new(FOLLOW, &[FRONT, TERRITORY, UNIT], targets.iter().position(|target| *target == camera.follow))) {
                        send(acts, CameraSpec { follow: targets[at], ..camera.clone() });
                    }
                });
                hair(m, true);
                let chosen = f.shown.countries.iter().find(|country| match camera.country_slot {
                    Some(slot) => country.slot == slot,
                    None => Some(&country.tag) == camera.country.as_ref(),
                });
                let text = chosen.map_or_else(|| camera.country.clone().unwrap_or_else(|| CHOOSE_COUNTRY.to_owned()), crate::header::Country::title);
                row(m, COUNTRY, None, |m| {
                    chip(m, Id::new("export country"), &text, COUNTRY, None, true, |pm, close| {
                        let entries: Vec<PickerEntry<'_>> = f.shown.countries.iter().filter_map(|country| picker::country_entry(country, chosen.is_some_and(|held| held.tag == country.tag))).collect();
                        let countries = PickerConfig { no_match: picker::NO_MATCHING_COUNTRIES, ..config_of(Id::new("export country picker"), FIND_COUNTRY, &pm.kit) };
                        let action = picker::picker(pm, countries, &entries);
                        if let Some(PickerAction::Choose(tag)) = action
                            && let Some(country) = f.shown.countries.iter().find(|country| country.tag == tag)
                        {
                            let mut next = camera.clone();
                            next.choose_country(Some(country.tag.clone()), Some(country.slot));
                            send(acts, next);
                            close();
                        }
                    });
                });
                if camera.follow == FollowTarget::Unit {
                    hair(m, true);
                    unit_row(m, f, &camera, acts);
                }
            }
        }
    });
}

fn config_of<'a>(id: Id, find: &'a str, kit: &crate::components::Kit) -> PickerConfig<'a> {
    let c = kit.c;
    PickerConfig {
        id,
        search_label: find,
        max_height: c.picker_row_height * c.picker_shown_rows_count as f32,
        multi: false,
        loading: None,
        error: None,
        empty_message: super::MISSING,
        no_match: picker::NO_MATCHING_CHOICES,
        gone: &[],
        autofocus_search: true,
        retry: false,
        head: None,
    }
}

fn unit_key(unit: UnitRef) -> String {
    match unit {
        UnitRef::Army(id) => format!("army:{id}"),
        UnitRef::Division(id) => format!("division:{id}"),
    }
}

fn unit_row(m: &mut Menu<'_>, f: &Form<'_>, camera: &CameraSpec, acts: &mut Vec<Act>) {
    let units = f.shown.units;
    let chosen = camera.unit.and_then(|unit| units.and_then(|units| units.iter().find(|choice| choice.unit == unit)));
    let text = match (camera.unit, chosen) {
        (None, _) => CHOOSE_UNIT.to_owned(),
        (Some(_), Some(choice)) => choice.name.clone(),
        (Some(unit), None) => unit_key(unit),
    };
    let warn = chosen.and_then(|choice| choice.ended.as_deref());
    row(m, UNIT, None, |m| {
        chip(m, Id::new("export unit"), &text, UNIT, warn, true, |pm, close| {
            let all = units.unwrap_or_default();
            let keys: Vec<String> = all.iter().map(|choice| unit_key(choice.unit)).collect();
            let notes: Vec<Option<String>> = all.iter().map(|choice| choice.ended.clone().or_else(|| choice.commander.clone())).collect();
            let order: Vec<usize> = (0..all.len()).filter(|&at| Some(all[at].unit) == camera.unit).chain((0..all.len()).filter(|&at| Some(all[at].unit) != camera.unit && matches!(all[at].unit, UnitRef::Army(_)))).chain((0..all.len()).filter(|&at| Some(all[at].unit) != camera.unit && matches!(all[at].unit, UnitRef::Division(_)))).collect();
            let entries: Vec<PickerEntry<'_>> = order
                .iter()
                .map(|&at| PickerEntry {
                    key: &keys[at],
                    name: Some(&all[at].name),
                    name_missing: None,
                    tag: None,
                    accessible: std::borrow::Cow::Borrowed(&all[at].name),
                    search: format!("{} {}", all[at].name.to_lowercase(), all[at].commander.as_deref().unwrap_or_default().to_lowercase()),
                    art: None,
                    swatch: None,
                    leading_icon: Some(if matches!(all[at].unit, UnitRef::Army(_)) { Icon::Grid } else { Icon::Flag }),
                    note: notes[at].as_deref(),
                    selected: Some(all[at].unit) == camera.unit,
                    ordinal: None,
                    is_unset: false,
                    ruled: false,
                })
                .collect();
            let armies = all.iter().filter(|choice| matches!(choice.unit, UnitRef::Army(_))).count();
            let head = format!("{ARMIES} {armies} · {DIVISIONS} {}", all.len() - armies);
            let mut config = config_of(Id::new("export unit picker"), FIND_UNIT, &pm.kit);
            config.loading = units.is_none().then_some("Loading Units");
            config.head = Some((&head, &[]));
            if let Some(PickerAction::Choose(key)) = picker::picker(pm, config, &entries)
                && let Some(choice) = all.iter().find(|choice| unit_key(choice.unit) == key)
            {
                acts.push(export(ExportEvent::Camera(CameraSpec { unit: Some(choice.unit), ..camera.clone() })));
                close();
            }
        });
    });
}

fn template_glyph(m: &mut Menu<'_>, template: Template, shape: Shape, ink: ColourRole) {
    let c = m.kit.c;
    let side = mark_side(m);
    let aspect = shape.aspect(None).unwrap_or_else(wide);
    let long = side * c.export_template_glyph_ratio;
    let (w, h) = if aspect >= 1.0 { (long, long / aspect) } else { (side * aspect, side) };
    let least = c.export_template_min_side;
    let size = [w.round().max(least) as u32, h.round().max(least) as u32];
    let regions = app_state::export::regions(&LayoutSpec { template, ..LayoutSpec::default() }, shape, size);
    let plate = |m: &mut Menu<'_>, rect: app_state::layout::Rect, fill: bool| {
        let style = Style { position: Position::Absolute, inset: taffy::Rect { left: length(rect.x), right: auto(), top: length(rect.y), bottom: auto() }, size: Size { width: length(rect.w.max(1.0)), height: length(rect.h.max(1.0)) }, ..Default::default() };
        m.add(style, if fill { Kind::Fill { role: ink, radius: 0.0, opacity: c.export_template_fill_opacity } } else { Kind::Plate { fill: None, line: Some((ink, 1.0)), width: c.control_stroke, radius: 0.0 } });
    };
    m.boxed(Style { size: Size { width: length(size[0] as f32), height: length(size[1] as f32) }, ..Default::default() }, |m| {
        plate(m, regions.map, false);
        for widget in regions.widgets.iter().flatten() {
            plate(m, *widget, true);
        }
    });
}

pub(super) fn layout_group(m: &mut Menu<'_>, f: &Form<'_>, acts: &mut Vec<Act>) {
    let c = m.kit.c;
    let job = f.job;
    let layout = (*job.framed.layout).clone();
    let shape = job.config.shape;
    let send = |acts: &mut Vec<Act>, next: LayoutSpec| acts.push(export(ExportEvent::Layout(next)));
    group(m, LAYOUT, |m| {
        m.boxed(Style { padding: build::pad(c.menu_row_pad_x, c.menu_row_pad_y), flex_wrap: FlexWrap::Wrap, ..build::row(c.menu_item_gap) }, |m| {
            for template in Template::ALL {
                let chosen = layout.template == template;
                let style = Style { flex_grow: 1.0, flex_basis: length(0.0), min_size: Size { width: length(c.export_number_width), height: length(c.export_row_min_height + mark_side(m)) }, justify_content: JustifyContent::CENTER, align_items: AlignItems::CENTER, ..build::column(c.menu_item_gap) };
                let label = template.label(shape);
                let (response, ()) = m.hit(Id::new(("export template", label)), Look::Card { selected: chosen }, Sense::click(), style, |m, _| {
                    template_glyph(m, template, shape, if chosen { c.tab_selected_ink } else { c.overlay_quiet_ink });
                    m.text(label, TypeRole::Label, if chosen { c.overlay_ink } else { c.overlay_quiet_ink });
                });
                response.widget_info(|| {
                    let mut info = egui::WidgetInfo::labeled(egui::WidgetType::RadioButton, true, label);
                    info.selected = Some(chosen);
                    info
                });
                if response.clicked() && !chosen {
                    let mut next = layout.with_template(template);
                    let defaults = default_slots(f, template.slots());
                    if next.slots.iter().take(template.slots()).flatten().count() < template.slots() {
                        next.slots = defaults;
                    }
                    send(acts, next);
                }
            }
        });
        let pages = f.app.pages().document().pages.clone();
        for slot in 0..layout.template.slots() {
            hair(m, true);
            let held = layout.slots.get(slot).cloned().flatten();
            let name = held.as_ref().and_then(|(page, id)| f.app.pages().placements_of(page).and_then(|placements| placements.iter().find(|placement| placement.id == *id)).map(|placement| f.app.pages().title(placement).into_owned())).unwrap_or_else(|| CHOOSE_WIDGET.to_owned());
            let label = if layout.template.slots() > 1 { format!("{WIDGET} {}", slot + 1) } else { WIDGET.to_owned() };
            row(m, &label, None, |m| {
                chip(m, Id::new(format!("export slot {slot}")), &name, &label, None, false, |pm, close| {
                    for page in &pages {
                        let Some(layout_of) = page.layouts.first() else { continue };
                        let placements: Vec<&app_state::layout::Placement> = layout_of.placements.iter().filter(|placement| placement.view != app_base::catalogue::map_view()).collect();
                        if placements.is_empty() {
                            continue;
                        }
                        pm.caption(f.app.pages().label(page));
                        for placement in placements {
                            let on = held.as_ref() == Some(&(page.id.clone(), placement.id));
                            if pm.choice(Id::new(("export slot pick", slot, page.id.0.as_str(), placement.id.0)), &f.app.pages().title(placement), on).clicked() {
                                let mut next = layout.clone();
                                if next.slots.len() <= slot {
                                    next.slots.resize(slot + 1, None);
                                }
                                next.slots[slot] = Some((page.id.clone(), placement.id));
                                send(acts, next);
                                close();
                            }
                        }
                    }
                });
            });
        }
        if layout.template == Template::Corner {
            hair(m, true);
            row(m, CORNER, None, |m| {
                let mark = mark_side(m);
                m.boxed(Style { size: build::sq(mark * c.export_corner_grid_ratio, mark * c.export_corner_grid_ratio), flex_wrap: FlexWrap::Wrap, ..build::row(c.control_stroke) }, |m| {
                    for corner in [Corner::TopLeft, Corner::TopRight, Corner::BottomLeft, Corner::BottomRight] {
                        let chosen = layout.corner == corner;
                        let side = mark * c.export_corner_cell_ratio - c.control_stroke;
                        let said = corner_label(corner);
                        let response = m.segment_face(Id::new(("export corner", corner as u8)), chosen, said, Style { size: build::sq(side, side), ..Default::default() }, |_| {});
                        if response.clicked() && !chosen {
                            send(acts, LayoutSpec { corner, placed: Vec::new(), ..layout.clone() });
                        }
                    }
                });
            });
        }
    });
}

fn default_slots(f: &Form<'_>, count: usize) -> Vec<Option<(PageId, PlacementId)>> {
    let pages = f.app.pages();
    let shown = pages.document().shown.clone();
    let placements = pages.placements_of(&shown).unwrap_or_default();
    crate_order(placements).into_iter().filter(|id| placements.iter().find(|placement| placement.id == *id).is_some_and(|placement| placement.view != app_base::catalogue::map_view())).take(count).map(|id| Some((shown.clone(), id))).collect()
}

pub(super) fn loop_group(m: &mut Menu<'_>, job: &Job, edit: &mut dyn FnMut(ExportConfig)) {
    let config = job.config;
    let Output::Loop(format) = config.output else { return };
    group(m, LOOP, |m| {
        let formats = [LoopFormat::Gif, LoopFormat::Webp];
        row(m, FORMAT, None, |m| {
            if let Some(at) = m.segments(Id::new("export loop format"), &Segments::new(FORMAT, &["GIF", "WebP"], formats.iter().position(|held| *held == format))) {
                edit(ExportConfig { output: Output::Loop(formats[at]), ..config });
            }
        });
        hair(m, true);
        let seams = [Seam::StartEqualsEnd, Seam::PingPong];
        row(m, SEAM, None, |m| {
            if let Some(at) = m.segments(Id::new("export loop seam"), &Segments::new(SEAM, &[START_EQUALS_END, PING_PONG], seams.iter().position(|held| *held == config.seam)).tips(&[START_EQUALS_END_TIP, PING_PONG_TIP])) {
                edit(ExportConfig { seam: seams[at], ..config });
            }
        });
    });
}

pub(super) fn frame_rate(m: &mut Menu<'_>, job: &Job, edit: &mut dyn FnMut(ExportConfig)) {
    let config = job.config;
    match config.output {
        Output::Loop(_) => {
            let labels = app_state::export::LOOP_FPS.map(|fps| fps.to_string());
            let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
            if let Some(at) = m.segments(Id::new("export loop fps"), &Segments::new(super::FRAME_RATE, &refs, app_state::export::LOOP_FPS.iter().position(|fps| *fps == config.loop_fps))) {
                edit(ExportConfig { loop_fps: app_state::export::LOOP_FPS[at], ..config });
            }
        }
        _ => {
            let limited = config.size_limit.is_some();
            let rates = app_state::export::Fps::ALL.map(|fps| fps.per_second().to_string());
            let labels: Vec<&str> = limited.then_some(AUTO).into_iter().chain(rates.iter().map(String::as_str)).collect();
            let offset = usize::from(limited);
            let selected = if limited && config.auto_fps { Some(0) } else { app_state::export::Fps::ALL.iter().position(|fps| *fps == config.fps).map(|at| at + offset) };
            if let Some(at) = m.segments(Id::new("export fps"), &Segments::new(super::FRAME_RATE, &labels, selected)) {
                if limited && at == 0 {
                    edit(ExportConfig { auto_fps: true, ..config });
                } else {
                    edit(ExportConfig { fps: app_state::export::Fps::ALL[at - offset], auto_fps: false, ..config });
                }
            }
        }
    }
}

pub struct Pane {
    pub frame: egui::Rect,
    pub size: PixelSize,
}

fn to_frame(pane: &Pane, at: egui::Pos2) -> FramePoint {
    let scale = pane.size[0] as f32 / pane.frame.width().max(1.0);
    [(at.x - pane.frame.min.x) * scale, (at.y - pane.frame.min.y) * scale]
}

pub(super) fn gestures(m: &mut Menu<'_>, (job, keymap): (&Job, &app_state::keys::Keymap), pane: &Pane, response: &egui::Response, acts: &mut Vec<Act>) {
    if !matches!(job.target, Target::Map) {
        return;
    }
    let regions = app_state::export::regions(&job.framed.layout, job.config.shape, pane.size);
    let in_map = |at: FramePoint| at[0] >= regions.map.x && at[1] >= regions.map.y && at[0] <= regions.map.x + regions.map.w && at[1] <= regions.map.y + regions.map.h;
    let ctx = m.ctx();
    let local = |at: FramePoint| [at[0] - regions.map.x, at[1] - regions.map.y];
    let region = [regions.map.w.round().max(1.0) as u32, regions.map.h.round().max(1.0) as u32];
    let from = match job.framed.camera.mode {
        CameraMode::Scripted => framing_place(job),
        _ => job.framed.place,
    };
    let Some(from) = from else { return };
    if widgets(m, job, pane, &regions, response, acts) {
        return;
    }
    if response.double_clicked() {
        acts.push(export(ExportEvent::ResetFraming));
        return;
    }
    let follow = job.framed.camera.mode == CameraMode::Follow;
    if let Some(pointer) = response.hover_pos().map(|at| to_frame(pane, at)).filter(|at| in_map(*at)) {
        let lines = ctx.input(|input| input.raw.events.iter().filter_map(|event| match event {
            egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta, .. } => Some(delta.y),
            egui::Event::MouseWheel { delta, .. } => Some(delta.y / app_state::export::WHEEL_PIXELS_PER_LINE),
            _ => None,
        }).sum::<f32>());
        let key = Id::new("export wheel lines");
        let held = ctx.data(|data| data.get_temp::<f32>(key)).unwrap_or(0.0) + lines;
        let notches = held.trunc() as i32;
        ctx.data_mut(|data| data.insert_temp(key, held - held.trunc()));
        if notches != 0 {
            acts.push(export(ExportEvent::Reframe(Gesture { from, drag: None, notches, at: local(pointer), frame: region })));
        }
    }
    let pressed = |action: app_state::keys::Action| i32::from(response.has_focus() && ctx.input(|input| input.events.iter().any(|event| app_base::input::pressed(event, keymap.chords(action)))));
    let centre = [f32::midpoint(region[0] as f32, 0.0), f32::midpoint(region[1] as f32, 0.0)];
    let step = pressed(app_state::keys::Action::ZoomIn) - pressed(app_state::keys::Action::ZoomOut);
    if step != 0 {
        acts.push(export(ExportEvent::Reframe(Gesture { from, drag: None, notches: step, at: centre, frame: region })));
    }
    if follow {
        return;
    }
    let across = pressed(app_state::keys::Action::PanLeft) - pressed(app_state::keys::Action::PanRight);
    let down = pressed(app_state::keys::Action::PanUp) - pressed(app_state::keys::Action::PanDown);
    if across != 0 || down != 0 {
        let ratio = m.kit.c.export_pan_key_ratio;
        let to = [centre[0] + across as f32 * region[0] as f32 * ratio, centre[1] + down as f32 * region[1] as f32 * ratio];
        acts.push(export(ExportEvent::Reframe(Gesture { from, drag: Some((centre, to)), notches: 0, at: to, frame: region })));
    }
    if response.drag_stopped()
        && let (Some(start), Some(end)) = (ctx.data(|data| data.get_temp::<egui::Pos2>(Id::new("export pan start"))), response.interact_pointer_pos())
    {
        ctx.data_mut(|data| data.remove::<egui::Pos2>(Id::new("export pan start")));
        let (a, b) = (to_frame(pane, start), to_frame(pane, end));
        if in_map(a) {
            acts.push(export(ExportEvent::Reframe(Gesture { from, drag: Some((local(a), local(b))), notches: 0, at: local(b), frame: region })));
        }
    }
    if response.drag_started()
        && let Some(start) = response.interact_pointer_pos()
    {
        ctx.data_mut(|data| data.insert_temp(Id::new("export pan start"), start));
    }
    if response.dragged() {
        let painter = m.ui.painter_at(pane.frame);
        if let (Some(start), Some(now)) = (ctx.data(|data| data.get_temp::<egui::Pos2>(Id::new("export pan start"))), response.interact_pointer_pos()) {
            let kit = &m.kit;
            painter.arrow(start, now - start, egui::Stroke::new(kit.c.control_stroke, kit.ink(kit.c.primary_band)));
        }
    }
}

fn widgets(m: &mut Menu<'_>, job: &Job, pane: &Pane, regions: &app_state::export::Regions, response: &egui::Response, acts: &mut Vec<Act>) -> bool {
    let layout = &job.framed.layout;
    let ctx = m.ctx();
    let kit = m.kit.clone();
    let scale = pane.frame.width() / pane.size[0].max(1) as f32;
    let screen = |rect: app_state::layout::Rect| egui::Rect::from_min_size(pane.frame.min + egui::vec2(rect.x * scale, rect.y * scale), egui::vec2(rect.w * scale, rect.h * scale));
    let key = Id::new("export widget drag");
    let held: Option<(usize, bool, Placed)> = ctx.data(|data| data.get_temp(key));
    let handle_side = kit.icon_button().glyph;
    let painter = m.ui.painter_at(pane.frame);
    let ink = kit.ink(kit.c.primary_band);
    let mut owned = held.is_some();
    for (slot, rect) in regions.widgets.iter().enumerate() {
        let Some(rect) = rect else { continue };
        let placed = match held {
            Some((at, _, placed)) if at == slot => placed,
            _ => Placed::of(*rect, pane.size),
        };
        let shown = screen(placed.rect(pane.size));
        let handle = egui::Rect::from_center_size(shown.max, egui::Vec2::splat(handle_side));
        let pointer = response.hover_pos();
        let over = pointer.is_some_and(|at| shown.contains(at) || handle.contains(at));
        if over || held.is_some_and(|(at, ..)| at == slot) {
            painter.rect_stroke(shown, 0.0, egui::Stroke::new(kit.c.control_stroke, ink), egui::StrokeKind::Inside);
            painter.rect_filled(handle.shrink(handle_side * kit.c.export_handle_inset_ratio), 0.0, ink);
            ctx.set_cursor_icon(if pointer.is_some_and(|at| handle.contains(at)) { egui::CursorIcon::ResizeNwSe } else { egui::CursorIcon::Move });
            owned = true;
        }
        if response.drag_started() && over && held.is_none() {
            let resizing = pointer.is_some_and(|at| handle.contains(at));
            ctx.data_mut(|data| data.insert_temp(key, (slot, resizing, placed)));
        }
        if let Some((at, resizing, start)) = held.filter(|(at, ..)| *at == slot) {
            let delta = response.drag_delta() / pane.frame.size();
            let next = if resizing { start.resized([delta.x, delta.y]) } else { start.moved([delta.x, delta.y]) };
            if response.dragged() {
                ctx.data_mut(|data| data.insert_temp(key, (at, resizing, next)));
            }
            if response.drag_stopped() {
                ctx.data_mut(|data| data.remove::<(usize, bool, Placed)>(key));
                acts.push(export(ExportEvent::Layout(layout.place(at, next))));
            }
        }
    }
    owned
}

pub(super) fn reset_button(m: &mut Menu<'_>, job: &Job, whole: bool, acts: &mut Vec<Act>) {
    let c = m.kit.c;
    let shown = matches!(job.target, Target::Map) && job.framing_changed() && !whole;
    let motion = &m.kit.tokens.motion;
    let opacity = m.ctx().animate_bool_with_time(Id::new("export reset framing fade"), shown, if shown { motion.overlay_in.seconds() } else { motion.overlay_out.seconds() });
    if opacity <= 0.0 {
        return;
    }
    let style = Style { position: Position::Absolute, inset: taffy::Rect { left: auto(), right: length(c.popover_gap), top: length(c.popover_gap), bottom: auto() }, ..build::row(0.0) };
    m.boxed(style, |m| {
        let response = m.icon_button(Id::new("export reset framing"), Icon::Undo, RESET_FRAMING, false, Availability::Open);
        let response = crate::components::on_hover_tooltip(response, &m.kit, RESET_FRAMING, false);
        if response.clicked() && shown {
            acts.push(export(ExportEvent::ResetFraming));
        }
    });
}

pub const PLAY: &str = "Play";
pub const PAUSE: &str = "Pause";

pub(super) fn timeline(m: &mut Menu<'_>, f: &Form<'_>, width: f32, ready: bool, acts: &mut Vec<Act>) {
    let c = m.kit.c;
    let job = f.job;
    let config = job.config;
    if config.output == Output::Picture {
        return;
    }
    let (from, to) = (config.from, config.to);
    let span = (to - from).max(1) as f32;
    let preview = job.preview_hour();
    let year = |hour: i32| widget_core::date::date_parts(hour).map_or_else(String::new, |parts| parts.year);
    m.boxed(Style { size: Size { width: length(width), height: auto() }, align_items: AlignItems::CENTER, ..build::row(c.menu_item_gap + c.menu_item_gap) }, |m| {
        let mut at = f64::from(preview);
        let playing_key = Id::new("export timeline playing");
        let playing: Option<f64> = m.ctx().data(|data| data.get_temp(playing_key));
        let toggle = m.icon_toggle(Id::new("export timeline play"), if playing.is_some() { Icon::Pause } else { Icon::Play }, if playing.is_some() { PAUSE } else { PLAY }, playing.is_some(), Availability::Open);
        let now = m.ctx().input(|input| input.time);
        let playing = match (toggle.clicked(), playing) {
            (true, Some(_)) => None,
            (true, None) => Some(now),
            (false, held) => held,
        };
        if let Some(since) = playing {
            if preview >= to {
                m.ctx().data_mut(|data| data.remove::<f64>(playing_key));
            } else {
                if ready {
                    let step = ((now - since) * config.hours_per_second).round().max(1.0) as i32;
                    acts.push(export(ExportEvent::Seek((preview + step).min(to))));
                    m.ctx().data_mut(|data| data.insert_temp(playing_key, now));
                } else {
                    m.ctx().data_mut(|data| data.insert_temp(playing_key, since));
                }
                m.ctx().request_repaint();
            }
        } else {
            m.ctx().data_mut(|data| data.remove::<f64>(playing_key));
        }
        let widest = m.width(&format!("{} · 24:00", widget_core::date::WIDEST_DAY), TypeRole::LabelFigure);
        m.boxed(Style { size: Size { width: length(widest), height: auto() }, flex_shrink: 0.0, ..build::row(0.0) }, |m| m.text(&widget_core::date::format_date_time(at.round() as i32), TypeRole::LabelFigure, c.overlay_ink));
        m.add(Style { size: Size { width: length(c.control_stroke), height: length(c.menu_icon_size) }, flex_shrink: 0.0, ..Default::default() }, Kind::Rule);
        m.text(&year(from), TypeRole::Label, c.overlay_quiet_ink);
        let no_text = |_: f64| String::new();
        let steps = build::Steps { low: f64::from(from), high: f64::from(to), step: 1.0, text: &no_text };
        let response = m.range_wide(Id::new("export timeline"), &mut at, &steps, "Preview Date", Availability::Open);
        let rect = response.rect;
        let x = |hour: i32| rect.min.x + (hour - from) as f32 / span * rect.width();
        let painter = m.ui.painter_at(rect);
        let mid = rect.center().y;
        let mark = mark_side(m);
        for band in f.shown.bands {
            let area = egui::Rect::from_min_max(egui::pos2(x(band.first.max(from)), mid - f32::midpoint(c.export_band_height, 0.0)), egui::pos2(x(band.last.min(to)).max(x(band.first.max(from)) + 1.0), mid + f32::midpoint(c.export_band_height, 0.0)));
            let role = match band.kind {
                app_base::ui_types::BandKind::Front => c.primary_band,
                app_base::ui_types::BandKind::Held => c.warning_ink,
            };
            painter.rect_filled(area, 0.0, m.kit.ink(role).gamma_multiply(c.export_band_opacity));
            if response.hover_pos().is_some_and(|pointer| pointer.x >= area.min.x && pointer.x <= area.max.x) {
                crate::components::on_hover_tooltip(response.clone(), &m.kit, &band.said, false);
            }
        }
        let diamond = mark * c.export_diamond_ratio;
        for framing in &job.framed.camera.framings {
            if job.framed.camera.mode != CameraMode::Scripted || framing.hour < from || framing.hour > to {
                continue;
            }
            let centre = egui::pos2(x(framing.hour), mid);
            let chosen = framing.hour == preview;
            let points = vec![centre + egui::vec2(0.0, -diamond), centre + egui::vec2(diamond, 0.0), centre + egui::vec2(0.0, diamond), centre + egui::vec2(-diamond, 0.0)];
            let fill = if chosen { m.kit.ink(c.primary_band) } else { m.kit.ink(c.overlay_ground) };
            painter.add(egui::Shape::convex_polygon(points, fill, egui::Stroke::new(c.control_stroke, m.kit.ink(c.primary_band))));
        }
        if response.changed() || response.drag_stopped() {
            let hour = at.round() as i32;
            let snapped = if job.framed.camera.mode == CameraMode::Scripted {
                job.framed.camera.framings.iter().map(|framing| framing.hour).find(|held| (x(*held) - x(hour)).abs() <= diamond * c.export_snap_ratio).unwrap_or(hour)
            } else {
                hour
            };
            if snapped != preview {
                acts.push(export(ExportEvent::Seek(snapped)));
            }
        }
        m.text(&year(to), TypeRole::Label, c.overlay_quiet_ink);
    });
}

fn corner_label(corner: Corner) -> &'static str {
    match corner {
        Corner::TopLeft => "Top Left",
        Corner::TopRight => "Top Right",
        Corner::BottomLeft => "Bottom Left",
        Corner::BottomRight => "Bottom Right",
    }
}

fn wide() -> f32 {
    Shape::Wide.aspect(None).unwrap_or(1.0)
}
