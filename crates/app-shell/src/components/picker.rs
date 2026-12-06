use std::borrow::Cow;
use std::collections::BTreeMap;
use std::f32::consts::PI;
use std::sync::Arc;

use egui::{Color32, CornerRadius, Id, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, WidgetType};
use scene_style::{ColourRole, TypeRole};
use widget_core::icons::{Part, grid, stroke_width};

use crate::components::{self as kit_ui, Kit, PopoverScope};
use crate::icons::{self, Icon};

const WANTED_ART_KEY: &str = "battleplan picker wanted art";
const FLAG_REASONS_KEY: &str = "battleplan picker flag reasons";
const COUNTRIES_STATUS_KEY: &str = "battleplan picker countries status";
const HEADER_FLAG_KEY: &str = "battleplan header flag size";

#[derive(Clone, Copy, Debug)]
pub enum FlagLook<'a> {
    Loaded(egui::TextureId),
    Shield(crate::shield_flag::Shield),
    Pending,
    Missing { tag: &'a str, reason: Option<&'a str> },
}

#[derive(Clone)]
pub struct PickerEntry<'a> {
    pub key: &'a str,
    pub name: Option<&'a str>,
    pub name_missing: Option<&'a str>,
    pub tag: Option<&'a str>,
    pub accessible: Cow<'a, str>,
    pub search: String,
    pub art: Option<&'a Arc<str>>,
    pub leading_icon: Option<Icon>,
    pub selected: bool,
    pub is_unset: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PickerAction {
    Unset,
    Choose(String),
    Retry,
}

pub struct PickerConfig<'a> {
    pub id: Id,
    pub search_label: &'a str,
    pub search_placeholder: &'a str,
    pub max_height: f32,
    pub multi: bool,
    pub loading: bool,
    pub error: Option<&'a str>,
    pub empty_message: &'a str,
    pub no_match: &'a dyn Fn(&str) -> String,
    pub gone: &'a [String],
    pub autofocus_search: bool,
    pub retry: bool,
    pub head: Option<&'a str>,
}

pub struct ChosenCountry<'a> {
    pub tag: &'a str,
    pub name: Option<&'a str>,
    pub subtitle: Option<&'a str>,
    pub art: Option<&'a Arc<str>>,
    pub present: bool,
}

pub struct HeaderTrigger<'a> {
    pub id: Id,
    pub open: bool,
    pub disabled: bool,
    pub accessible_label: &'a str,
    pub title: &'a str,
    pub missing_note: Option<&'a str>,
    pub tooltip: Option<&'a str>,
    pub flag: Option<FlagLook<'a>>,
    pub leading_icon: Option<Icon>,
    pub container_width: f32,
}

#[derive(Clone, Debug, Default)]
struct PickerSession {
    query: String,
    active: Option<usize>,
    list_focused: bool,
    scroll_top: f32,
    scroll_target: Option<f32>,
    reveal_selected: bool,
    last_frame: u64,
}

#[derive(Clone, Debug, Default)]
struct WantedArt {
    frame: u64,
    handles: Vec<(Arc<str>, scene_marks::ArtSize)>,
}

#[derive(Clone, Debug, Default)]
struct CountriesStatus {
    pending: bool,
    error: Option<String>,
}

pub fn record_wanted_art(ctx: &egui::Context, handles: impl IntoIterator<Item = Arc<str>>, size: Vec2) {
    let frame = ctx.cumulative_frame_nr();
    let size = kit_ui::pixels(size, ctx.pixels_per_point());
    ctx.data_mut(|data| {
        let mut held = data.get_temp::<WantedArt>(Id::new(WANTED_ART_KEY)).unwrap_or_default();
        if held.frame != frame {
            held.handles.clear();
            held.frame = frame;
        }
        for handle in handles {
            if !held.handles.iter().any(|(held, at)| *held == handle && *at == size) {
                held.handles.push((handle, size));
            }
        }
        data.insert_temp(Id::new(WANTED_ART_KEY), held);
    });
}

pub fn header_flag_size(ctx: &egui::Context, kit: &Kit) -> Vec2 {
    ctx.data(|data| data.get_temp::<Vec2>(Id::new(HEADER_FLAG_KEY))).unwrap_or(Vec2::new(kit.c.header_flag_width, kit.c.header_flag_height))
}

pub fn wanted_art(ctx: &egui::Context) -> Vec<(Arc<str>, scene_marks::ArtSize)> {
    let frame = ctx.cumulative_frame_nr();
    ctx.data(|data| {
        data.get_temp::<WantedArt>(Id::new(WANTED_ART_KEY))
            .filter(|held| held.frame.saturating_add(1) >= frame)
            .map(|held| held.handles)
            .unwrap_or_default()
    })
}

pub fn store_flag_reasons(ctx: &egui::Context, reasons: BTreeMap<Arc<str>, String>) {
    ctx.data_mut(|data| data.insert_temp(Id::new(FLAG_REASONS_KEY), reasons));
}

pub fn flag_reason(ctx: &egui::Context, handle: &str) -> Option<String> {
    ctx.data(|data| data.get_temp::<BTreeMap<Arc<str>, String>>(Id::new(FLAG_REASONS_KEY)).and_then(|map| map.get(handle).cloned()))
}

pub fn store_countries_status(ctx: &egui::Context, pending: bool, error: Option<String>) {
    ctx.data_mut(|data| data.insert_temp(Id::new(COUNTRIES_STATUS_KEY), CountriesStatus { pending, error }));
}

pub fn countries_status(ctx: &egui::Context) -> (bool, Option<String>) {
    ctx.data(|data| data.get_temp::<CountriesStatus>(Id::new(COUNTRIES_STATUS_KEY)).map_or((false, None), |status| (status.pending, status.error)))
}

pub fn resolve_flag<'a>(ctx: &egui::Context, art: Option<&Arc<str>>, tag: &'a str, flags: &kit_ui::ArtTextures, size: Vec2, reason_buf: &'a mut Option<String>) -> FlagLook<'a> {
    match art {
        Some(handle) => match flags.get(&kit_ui::art_key(handle, size, ctx.pixels_per_point())) {
            Some(&texture) => FlagLook::Loaded(texture),
            None => {
                *reason_buf = flag_reason(ctx, handle);
                match reason_buf.as_deref() {
                    Some(why) => FlagLook::Missing { tag, reason: Some(why) },
                    None => FlagLook::Pending,
                }
            }
        },
        None => FlagLook::Missing { tag, reason: Some(crate::header::NO_FLAG) },
    }
}

pub fn flag_tile(ui: &mut Ui, kit: &Kit, rect: Rect, radius: CornerRadius, look: FlagLook<'_>, highlight: bool) {
    let c = &kit.c;
    match look {
        FlagLook::Loaded(texture) => {
            ui.painter().add(egui::epaint::RectShape::filled(rect, radius, Color32::WHITE).with_texture(texture, Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0))));
            if highlight {
                ui.painter().rect_filled(rect, radius, kit.faded(ColourRole::FillInkLight, c.flag_highlight_opacity));
            }
            ui.painter().rect_stroke(rect, radius, Stroke::new(c.control_stroke, kit.faded(c.overlay_ink, c.flag_border_opacity)), StrokeKind::Inside);
        }
        FlagLook::Shield(shield) => crate::shield_flag::paint(ui.painter(), rect, shield),
        FlagLook::Pending => {
            ui.painter().rect_stroke(rect, radius, Stroke::new(c.control_stroke, kit.faded(c.overlay_ink, c.flag_highlight_opacity)), StrokeKind::Inside);
        }
        FlagLook::Missing { tag, .. } => {
            ui.painter().rect_filled(rect, radius, kit.ink(ColourRole::MissingFill));
            let clipped = ui.painter().with_clip_rect(rect);
            let hatch = Stroke::new(c.picker_hatch_stroke, kit.ink(ColourRole::MissingHatch));
            let span = rect.width() + rect.height();
            let mut offset = -rect.height();
            while offset <= span {
                let p0 = egui::pos2(rect.left() + offset, rect.top());
                let p1 = egui::pos2(rect.left() + offset + rect.height(), rect.bottom());
                clipped.line_segment([p0, p1], hatch);
                offset += c.picker_hatch_pitch;
            }
            if !tag.is_empty() {
                let role = if rect.height() > c.flag_large_tag_min_height { TypeRole::LabelStrong } else { TypeRole::Micro };
                let tag_ink = kit.ink(c.group_ink);
                let mut format = crate::style::text_format(&kit.tokens, role, tag_ink);
                if rect.height() > c.flag_large_tag_min_height {
                    format.extra_letter_spacing = c.picker_tag_tracking;
                }
                let galley = ui.painter().layout_job(egui::text::LayoutJob::single_section(tag.to_owned(), format));
                if galley.size().x <= rect.width() && galley.size().y <= rect.height() {
                    clipped.galley(egui::Align2::CENTER_CENTER.anchor_size(rect.center(), galley.size()).min, galley, tag_ink);
                }
            }
            if highlight {
                ui.painter().rect_filled(rect, radius, kit.faded(ColourRole::FillInkLight, c.flag_highlight_opacity));
            }
            ui.painter().rect_stroke(rect, radius, Stroke::new(c.control_stroke, kit.ink(c.control_line)), StrokeKind::Inside);
        }
    }
}

pub fn paint_rotated_chevron(painter: &egui::Painter, rect: Rect, open_t: f32, color: Color32) {
    let angle = open_t.clamp(0.0, 1.0) * PI;
    let (sin, cos) = angle.sin_cos();
    let center = rect.center();
    let g = grid();
    let sx = rect.width() / g;
    let sy = rect.height() / g;
    let unit = sx.min(sy);
    let stroke = Stroke::new(stroke_width() * unit, color);
    let rotate = |x: f32, y: f32| {
        let px = rect.min.x + x * sx - center.x;
        let py = rect.min.y + y * sy - center.y;
        Pos2::new(center.x + px * cos - py * sin, center.y + px * sin + py * cos)
    };
    for part in Icon::ChevronDown.parts() {
        if let Part::Polyline(pts) = part
            && matches!(pts.as_slice(), [_, _, ..])
        {
            let mapped: Vec<Pos2> = pts.iter().map(|&(x, y)| rotate(x, y)).collect();
            painter.add(Shape::line(mapped, stroke));
        }
    }
}

pub fn header_trigger(ui: &mut Ui, kit: &Kit, trigger: HeaderTrigger<'_>) -> Response {
    let c = &kit.c;
    let compact_flag = Vec2::new(c.header_flag_compact_width, c.header_flag_compact_height);
    let full_bar = c.header_flag_width > compact_flag.x;
    let compact = trigger.container_width <= c.header_narrow_below && trigger.flag.is_some();
    let flag_size = if compact && full_bar {
        compact_flag
    } else {
        Vec2::new(c.header_flag_width, c.header_flag_height)
    };
    if trigger.flag.is_some() {
        ui.ctx().data_mut(|data| data.insert_temp(Id::new(HEADER_FLAG_KEY), flag_size));
    }
    let show_text = !(compact && full_bar);
    let show_chevron = show_text && !trigger.disabled;
    let height = if full_bar {
        c.header_trigger_height
    } else {
        (flag_size.y + c.header_trigger_compact_pad_y).max(c.button_small_height)
    };
    let title_role = if full_bar { TypeRole::Title } else { c.button_font };
    let pad_left = c.header_trigger_pad_left;
    let pad_right = if compact && full_bar { c.header_trigger_pad_left } else { c.header_trigger_pad_right };
    let gap = if full_bar { c.header_trigger_gap } else { c.header_gap };
    let chevron_size = c.header_trigger_chevron_size;
    let title_ink = kit.ink(c.overlay_ink);
    let quiet_ink = kit.ink(c.quiet_ink);
    let title_galley = show_text.then(|| ui.painter().layout_job(egui::text::LayoutJob::single_section(trigger.title.to_owned(), crate::style::text_format(&kit.tokens, title_role, title_ink))));
    let note_galley = if show_text {
        trigger.missing_note.map(|note| ui.painter().layout_no_wrap(note.to_owned(), kit.font(TypeRole::Label), quiet_ink))
    } else {
        None
    };
    let lead_w = if trigger.flag.is_some() {
        flag_size.x
    } else if trigger.leading_icon.is_some() {
        c.menu_icon_size
    } else {
        0.0
    };
    let mut width = pad_left + pad_right + lead_w;
    if let Some(galley) = &title_galley {
        if lead_w > 0.0 {
            width += gap;
        }
        width += galley.size().x;
        if let Some(note) = &note_galley {
            width += c.header_gap + note.size().x;
        }
    }
    if show_chevron {
        width += gap + chevron_size;
    }
    let max_width = ui.available_width().max(pad_left + pad_right + lead_w);
    let width = width.min(max_width);
    let sense = if trigger.disabled { Sense::hover() } else { Sense::click() };
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let response = ui.interact(rect, trigger.id, sense);
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(WidgetType::Button, !trigger.disabled, trigger.accessible_label);
        info.selected = trigger.open.then_some(true);
        info
    });
    let lit = !trigger.disabled && (response.hovered() || response.has_focus() || trigger.open);
    let plate_radius = kit.radius(c.control_radius);
    if lit {
        ui.painter().rect_filled(rect, plate_radius, kit.ink(c.row_hover_band));
    }
    if !trigger.disabled && response.has_focus() {
        ui.painter().rect_stroke(rect, plate_radius, Stroke::new(c.focus_stroke, kit.ink(c.focus_line)), StrokeKind::Outside);
    }
    let text_center_y = if full_bar { rect.center().y - c.header_trigger_text_lift } else { rect.center().y };
    let mut x = rect.left() + pad_left;
    if let Some(look) = trigger.flag {
        let flag_rect = Rect::from_min_size(egui::pos2(x, rect.center().y - f32::midpoint(flag_size.y, 0.0)), flag_size);
        match look {
            FlagLook::Loaded(texture) if full_bar && !compact => {
                ui.painter().add(egui::epaint::RectShape::filled(flag_rect, CornerRadius::ZERO, Color32::WHITE).with_texture(texture, Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0))));
            }
            look => {
                let flag_radius = if full_bar && !compact { CornerRadius::ZERO } else { Kit::corner(c.flag_radius) };
                flag_tile(ui, kit, flag_rect, flag_radius, look, lit);
            }
        }
        x = flag_rect.right() + gap;
    } else if let Some(icon) = trigger.leading_icon {
        let icon_size = c.menu_icon_size;
        let icon_rect = Rect::from_center_size(egui::pos2(x + f32::midpoint(icon_size, 0.0), text_center_y), Vec2::splat(icon_size));
        icons::paint(ui.painter(), icon_rect, icon, quiet_ink);
        x = icon_rect.right() + gap;
    }
    if show_text {
        let right_reserve = pad_right + if show_chevron { gap + chevron_size } else { 0.0 };
        let avail_text = (rect.right() - right_reserve - x).max(c.picker_text_min_width);
        let note_w = note_galley.as_ref().map_or(0.0, |g| c.header_gap + g.size().x);
        let title_max = (avail_text - note_w).max(c.picker_text_min_width);
        let mut job = egui::text::LayoutJob::single_section(trigger.title.to_owned(), crate::style::text_format(&kit.tokens, title_role, title_ink));
        job.wrap.max_width = title_max;
        job.wrap.max_rows = 1;
        job.wrap.overflow_character = Some('…');
        let galley = ui.painter().layout_job(job);
        let drawn_w = galley.size().x;
        let title_pos = egui::pos2(x, text_center_y - f32::midpoint(galley.size().y, 0.0));
        ui.painter().galley(title_pos, galley, title_ink);
        x += drawn_w;
        if let Some(note) = note_galley
            && x + c.header_gap + note.size().x <= rect.right() - right_reserve + 1.0
        {
            x += c.header_gap;
            ui.painter().galley(egui::pos2(x, text_center_y - f32::midpoint(note.size().y, 0.0)), note, quiet_ink);
        }
    }
    if show_chevron {
        let duration = if kit.reduced {
            0.0
        } else {
            scene_style::Motion { duration_ms: c.header_chevron_ms, easing: scene_style::Easing::None }.seconds()
        };
        let open_t = ui.ctx().animate_bool_with_time(trigger.id.with("chevron"), trigger.open, duration);
        let chevron_rect = Rect::from_center_size(egui::pos2(rect.right() - pad_right - f32::midpoint(chevron_size, 0.0), text_center_y), Vec2::splat(chevron_size));
        paint_rotated_chevron(ui.painter(), chevron_rect, open_t, quiet_ink);
    }
    if let Some(tip) = trigger.tooltip.filter(|t| !t.is_empty()) {
        kit_ui::on_hover_tooltip(response, kit, tip, false)
    } else if !show_text {
        kit_ui::on_hover_tooltip(response, kit, trigger.title, false)
    } else {
        response
    }
}

pub fn move_index(key: egui::Key, current: Option<usize>, count: usize, page: usize) -> Option<usize> {
    if count == 0 {
        return None;
    }
    match key {
        egui::Key::ArrowDown => Some(match current {
            Some(at) => (at + 1) % count,
            None => 0,
        }),
        egui::Key::ArrowUp => Some(match current {
            Some(at) => (at + count - 1) % count,
            None => count - 1,
        }),
        egui::Key::Home => Some(0),
        egui::Key::End => Some(count - 1),
        egui::Key::PageDown => Some(current.map_or(0, |at| (at + page.max(1)).min(count - 1))),
        egui::Key::PageUp => Some(current.map_or(0, |at| at.saturating_sub(page.max(1)))),
        _ => None,
    }
}

pub fn reveal_scroll(index: usize, scroll_top: f32, viewport_height: f32, row_height: f32) -> f32 {
    let top = index as f32 * row_height;
    let bottom = top + row_height;
    if top < scroll_top {
        top
    } else if bottom > scroll_top + viewport_height {
        (bottom - viewport_height).max(0.0)
    } else {
        scroll_top
    }
}

fn search_field(ui: &mut Ui, kit: &Kit, query: &mut String, placeholder: &str, label: &str, id: Id) -> (Response, bool) {
    let c = &kit.c;
    let width = ui.available_width().max(c.picker_search_min_width);
    let focused = ui.memory(|memory| memory.has_focus(id));
    let mut cleared = false;
    let stroke = if focused {
        Stroke::new(c.focus_stroke, kit.ink(c.focus_line))
    } else {
        Stroke::new(c.control_stroke, kit.ink(c.control_line))
    };
    let radius = kit.radius(c.chip_radius);
    let response = egui::Frame::new()
        .inner_margin(Kit::insets(c.picker_search_inset, c.picker_search_inset, c.picker_search_inset, c.picker_search_margin_bottom))
        .show(ui, |ui| {
            let box_w = (width - c.picker_search_inset - c.picker_search_inset).max(c.picker_search_min_width);
            let (outer_rect, _) = ui.allocate_exact_size(Vec2::new(box_w, c.picker_search_height), Sense::hover());
            ui.painter().rect_filled(outer_rect, radius, kit.ink(c.button_band));
            ui.painter().rect_stroke(outer_rect, radius, stroke, StrokeKind::Inside);
            let icon_rect = Rect::from_center_size(egui::pos2(outer_rect.left() + c.picker_search_icon_inset + f32::midpoint(c.picker_icon_size, 0.0), outer_rect.center().y), Vec2::splat(c.picker_icon_size));
            icons::paint(ui.painter(), icon_rect, Icon::Search, kit.ink(c.overlay_quiet_ink));
            let has_text = !query.is_empty();
            let right_pad = if has_text { c.picker_clear_size + c.picker_pad } else { c.picker_pad };
            let edit_rect = Rect::from_min_max(
                egui::pos2(outer_rect.left() + c.picker_search_text_inset, outer_rect.top()),
                egui::pos2((outer_rect.right() - right_pad).max(outer_rect.left() + c.picker_search_text_inset + c.picker_text_min_width), outer_rect.bottom()),
            );
            let resp = ui
                .scope_builder(egui::UiBuilder::new().max_rect(edit_rect), |ui| {
                    ui.add_sized(
                        edit_rect.size(),
                        egui::TextEdit::singleline(query)
                            .id(id)
                            .frame(egui::Frame::NONE)
                            .hint_text(kit.text(placeholder, TypeRole::Body, c.overlay_quiet_ink))
                            .font(kit.font(TypeRole::Body))
                            .text_color(kit.ink(c.overlay_ink))
                            .vertical_align(egui::Align::Center),
                    )
                })
                .inner;
            resp.widget_info(|| WidgetInfo::labeled(WidgetType::TextEdit, true, label));
            if has_text {
                let clear_rect = Rect::from_center_size(egui::pos2(outer_rect.right() - c.popover_compact_pad - f32::midpoint(c.picker_clear_size, 0.0), outer_rect.center().y), Vec2::splat(c.picker_clear_size));
                let clear_resp = ui.interact(clear_rect, id.with("clear"), Sense::click());
                clear_resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Clear Search"));
                if clear_resp.hovered() {
                    ui.painter().rect_filled(clear_rect, radius, kit.ink(c.row_hover_band));
                }
                let x_ink = if clear_resp.hovered() { kit.ink(c.overlay_ink) } else { kit.ink(c.overlay_quiet_ink) };
                icons::paint(ui.painter(), Rect::from_center_size(clear_rect.center(), Vec2::splat(c.popover_small_icon_size)), Icon::Close, x_ink);
                if clear_resp.clicked() {
                    query.clear();
                    resp.request_focus();
                    cleared = true;
                }
            }
            resp
        })
        .inner;
    (response, cleared)
}

fn picker_row(ui: &mut Ui, kit: &Kit, picker_id: Id, entry: &PickerEntry<'_>, flags: &kit_ui::ArtTextures, active: bool, sole: bool) -> Response {
    let c = &kit.c;
    let width = ui.available_width().max(c.popover_min_size);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, c.picker_row_height), Sense::hover());
    let row_id = Id::new(("picker row", picker_id, entry.key));
    let response = ui.interact(rect, row_id, Sense::click());
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(WidgetType::Button, true, entry.accessible.as_ref());
        info.selected = entry.selected.then_some(true);
        info
    });
    let radius = kit.radius(c.chip_radius);
    let hovered = response.hovered();
    let focused = response.has_focus();
    let highlighted = hovered || focused || active || sole;
    let fill = if entry.selected {
        kit.ink(c.row_selected_band)
    } else if highlighted {
        kit.ink(c.row_hover_band)
    } else {
        Color32::TRANSPARENT
    };
    if fill != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, radius, fill);
    }
    if active || focused {
        ui.painter().rect_stroke(rect, radius, Stroke::new(c.focus_stroke, kit.ink(c.focus_line)), StrokeKind::Inside);
    } else if sole {
        ui.painter().rect_stroke(rect, radius, Stroke::new(c.control_stroke, kit.ink(c.guide_line)), StrokeKind::Inside);
    }

    let mut left = rect.left() + c.picker_row_pad_x;
    let flag_size = Vec2::new(c.picker_row_flag_width, c.picker_row_flag_height);
    let show_flag = entry.tag.is_some() || entry.art.is_some();
    if show_flag {
        let flag_rect = Rect::from_min_size(egui::pos2(left, rect.center().y - f32::midpoint(flag_size.y, 0.0)), flag_size);
        let mut reason_buf = None;
        let look = resolve_flag(ui.ctx(), entry.art, entry.tag.unwrap_or(""), flags, flag_size, &mut reason_buf);
        flag_tile(ui, kit, flag_rect, Kit::corner(c.flag_radius), look, false);
        left = flag_rect.right() + c.picker_row_gap;
    } else if let Some(icon) = entry.leading_icon {
        let slot_center = egui::pos2(left + f32::midpoint(flag_size.x, 0.0), rect.center().y);
        let icon_rect = Rect::from_center_size(slot_center, Vec2::splat(c.picker_icon_size));
        let icon_ink = if entry.selected || highlighted { kit.ink(c.overlay_ink) } else { kit.ink(c.overlay_quiet_ink) };
        icons::paint(ui.painter(), icon_rect, icon, icon_ink);
        left += flag_size.x + c.picker_row_gap;
    }

    let mut right = rect.right() - c.picker_row_pad_x;
    if entry.selected {
        let check_rect = Rect::from_center_size(egui::pos2(right - f32::midpoint(c.picker_icon_size, 0.0), rect.center().y), Vec2::splat(c.picker_icon_size));
        icons::paint(ui.painter(), check_rect, Icon::Check, kit.ink(c.primary_band));
        right = check_rect.left() - c.picker_row_gap;
    }

    let tag_ink = if entry.selected || highlighted { kit.ink(c.overlay_ink) } else { kit.ink(c.overlay_quiet_ink) };
    if let (Some(_), Some(tag)) = (entry.name, entry.tag) {
        let mut tag_format = crate::style::text_format(&kit.tokens, TypeRole::LabelStrong, tag_ink);
        tag_format.extra_letter_spacing = c.picker_tag_tracking;
        let tag_galley = ui.painter().layout_job(egui::text::LayoutJob::single_section(tag.to_owned(), tag_format));
        let tag_x = right - tag_galley.size().x;
        ui.painter().galley(egui::pos2(tag_x, rect.center().y - f32::midpoint(tag_galley.size().y, 0.0)), tag_galley, tag_ink);
        right = tag_x - c.picker_row_gap;
    }

    let text_max = (right - left).max(c.picker_text_min_width);
    let primary_ink = kit.ink(c.row_ink);
    match entry.name {
        Some(name) => {
            let mut job = egui::text::LayoutJob::single_section(name.to_owned(), crate::style::text_format(&kit.tokens, TypeRole::Body, primary_ink));
            job.wrap.max_width = text_max;
            job.wrap.max_rows = 1;
            job.wrap.overflow_character = Some('…');
            let galley = ui.painter().layout_job(job);
            let truncated = galley.text().ends_with('…');
            ui.painter().galley(egui::pos2(left, rect.center().y - f32::midpoint(galley.size().y, 0.0)), galley, primary_ink);
            if truncated {
                kit_ui::on_hover_tooltip(response, kit, name, false)
            } else {
                response
            }
        }
        None => {
            if let Some(why) = entry.name_missing {
                crate::missing::met("Country Names", why, None);
            }
            let fallback = entry.tag.unwrap_or(entry.key);
            let code_galley = ui.painter().layout_no_wrap(fallback.to_owned(), kit.font(TypeRole::BodyStrong), primary_ink);
            ui.painter().galley(egui::pos2(left, rect.center().y - f32::midpoint(code_galley.size().y, 0.0)), code_galley, primary_ink);
            response
        }
    }
}

pub fn picker(ui: &mut Ui, kit: &Kit, scope: &mut PopoverScope, config: PickerConfig<'_>, entries: &[PickerEntry<'_>], flags: &kit_ui::ArtTextures) -> Option<PickerAction> {
    let c = &kit.c;
    let row_height = c.picker_row_height;
    let frame_nr = ui.ctx().cumulative_frame_nr();
    let session_key = config.id.with("picker session");
    let search_id = config.id.with("search");
    let list_id = config.id.with("listbox");
    let mut state = ui.ctx().data(|data| data.get_temp::<PickerSession>(session_key)).unwrap_or_default();
    let fresh = scope.just_opened || state.last_frame.saturating_add(1) < frame_nr;
    if fresh {
        state = PickerSession {
            query: String::new(),
            active: None,
            list_focused: false,
            scroll_top: 0.0,
            scroll_target: None,
            reveal_selected: !config.multi,
            last_frame: frame_nr,
        };
    }
    state.last_frame = frame_nr;

    let before_query = state.query.clone();
    let (search_resp, cleared) = search_field(ui, kit, &mut state.query, config.search_placeholder, config.search_label, search_id);
    if config.autofocus_search {
        scope.autofocus(&search_resp);
    }
    if state.query != before_query || cleared {
        state.active = None;
        state.list_focused = false;
        state.scroll_target = Some(0.0);
        state.reveal_selected = false;
    }

    let needle = state.query.trim().to_lowercase();
    let filtered: Vec<&PickerEntry<'_>> = if needle.is_empty() {
        entries.iter().collect()
    } else {
        entries.iter().filter(|entry| !entry.is_unset && entry.search.contains(&needle)).collect()
    };

    if state.reveal_selected && needle.is_empty() && !filtered.is_empty() {
        state.reveal_selected = false;
        if let Some(at) = filtered.iter().position(|entry| entry.selected) {
            let offset = (at as f32 * row_height - f32::midpoint(config.max_height - row_height, 0.0)).max(0.0);
            state.scroll_target = Some(offset);
        }
    }
    if let Some(at) = state.active
        && at >= filtered.len()
    {
        state.active = (!filtered.is_empty()).then_some(filtered.len() - 1);
    }

    let sole = (!needle.is_empty() && filtered.len() == 1).then_some(0);
    let search_focused = ui.memory(|memory| memory.has_focus(search_id));
    let search_entered = search_resp.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
    let mut picked = None;
    let action_of = |entry: &PickerEntry<'_>| if entry.is_unset { PickerAction::Unset } else { PickerAction::Choose(entry.key.to_owned()) };

    if search_entered
        && let Some(idx) = sole
    {
        picked = Some(action_of(filtered[idx]));
    } else if search_focused {
        state.list_focused = false;
        ui.memory_mut(|memory| memory.set_focus_lock_filter(search_id, egui::EventFilter { vertical_arrows: true, ..Default::default() }));
        if !filtered.is_empty() && ui.input(|input| input.key_pressed(egui::Key::ArrowDown)) {
            state.list_focused = true;
            state.active = Some(0);
            state.scroll_target = Some(reveal_scroll(0, state.scroll_top, config.max_height, row_height));
            let first_row_id = Id::new(("picker row", config.id, filtered[0].key));
            ui.memory_mut(|memory| {
                memory.request_focus(first_row_id);
                memory.set_focus_lock_filter(first_row_id, egui::EventFilter { vertical_arrows: true, ..Default::default() });
            });
        } else if let Some(idx) = sole
            && ui.input(|input| input.key_pressed(egui::Key::Enter))
        {
            picked = Some(action_of(filtered[idx]));
        }
    } else if !filtered.is_empty() {
        let focused_id = ui.memory(|memory| memory.focused());
        let focused_row = focused_id.and_then(|fid| filtered.iter().position(|entry| Id::new(("picker row", config.id, entry.key)) == fid));
        if let Some(idx) = focused_row {
            state.list_focused = true;
            state.active = Some(idx);
        }
        if state.list_focused {
            let lock_id = focused_id.unwrap_or(list_id);
            ui.memory_mut(|memory| memory.set_focus_lock_filter(lock_id, egui::EventFilter { vertical_arrows: true, ..Default::default() }));
            let page_step = (config.max_height / row_height).floor().max(1.0) as usize;
            let nav_key = ui.input(|input| {
                [egui::Key::ArrowDown, egui::Key::ArrowUp, egui::Key::Home, egui::Key::End, egui::Key::PageDown, egui::Key::PageUp]
                    .into_iter()
                    .find(|&key| input.key_pressed(key))
            });
            if let Some(key) = nav_key
                && let Some(next) = move_index(key, state.active, filtered.len(), page_step)
            {
                state.active = Some(next);
                state.scroll_target = Some(reveal_scroll(next, state.scroll_top, config.max_height, row_height));
                let next_id = Id::new(("picker row", config.id, filtered[next].key));
                ui.memory_mut(|memory| {
                    memory.request_focus(next_id);
                    memory.set_focus_lock_filter(next_id, egui::EventFilter { vertical_arrows: true, ..Default::default() });
                });
            } else if ui.input(|input| input.key_pressed(egui::Key::Enter) || input.key_pressed(egui::Key::Space))
                && let Some(at) = state.active.filter(|&i| i < filtered.len())
            {
                picked = Some(action_of(filtered[at]));
            }
        }
    }

    for note in config.gone {
        ui.add(egui::Label::new(kit.text(note, TypeRole::Label, c.overlay_quiet_ink)).wrap());
    }
    if let Some(why) = config.error {
        ui.add_space(c.popover_compact_pad);
        ui.add(egui::Label::new(kit.text(why, TypeRole::Label, c.negative_ink)).wrap());
        if config.retry && kit_ui::button(ui, kit, kit_ui::Kind::Secondary, kit_ui::Size::Small, crate::chrome::TRY_AGAIN).clicked() {
            picked = Some(PickerAction::Retry);
        }
    }
    if config.loading {
        ui.add_space(c.picker_empty_pad_y);
        ui.vertical_centered(|ui| {
            ui.label(kit.text(crate::header::LOADING_COUNTRIES, TypeRole::Label, c.overlay_quiet_ink));
        });
        ui.add_space(c.picker_empty_pad_y);
    } else if filtered.is_empty() && config.error.is_none() {
        ui.add_space(c.picker_empty_pad_y);
        let msg = if state.query.trim().is_empty() { config.empty_message.to_owned() } else { (config.no_match)(state.query.trim()) };
        ui.vertical_centered(|ui| {
            ui.add(egui::Label::new(kit.text(msg, TypeRole::Label, c.overlay_quiet_ink)).wrap());
        });
        ui.add_space(c.picker_empty_pad_y);
    } else if !filtered.is_empty() {
        let lead = if config.head.is_some() { filtered.iter().take_while(|entry| entry.is_unset).count() } else { 0 };
        if let Some(head) = config.head {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (idx, entry) in filtered.iter().enumerate().take(lead) {
                let row = picker_row(ui, kit, config.id, entry, flags, state.list_focused && state.active == Some(idx), !state.list_focused && sole == Some(idx));
                if row.clicked() {
                    picked = Some(action_of(entry));
                }
            }
            ui.add_space(c.menu_separator_pad_y);
            kit_ui::group(ui, kit, head);
        }
        let mut scroll = egui::ScrollArea::vertical().id_salt(list_id).max_height(config.max_height).auto_shrink([false, true]);
        if let Some(target) = state.scroll_target.take() {
            scroll = scroll.vertical_scroll_offset((target - lead as f32 * row_height).max(0.0));
        }
        let overscan = c.picker_overscan_rows_count as usize;
        let scroll_out = scroll.show_rows(ui, row_height, filtered.len() - lead, |ui, range| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let range = range.start + lead..range.end + lead;
            let overscan_start = range.start.saturating_sub(overscan).max(lead);
            let overscan_end = (range.end + overscan).min(filtered.len());
            record_wanted_art(ui.ctx(), filtered[overscan_start..overscan_end].iter().filter_map(|entry| entry.art.cloned()), Vec2::new(c.picker_row_flag_width, c.picker_row_flag_height));
            for idx in range {
                let entry = filtered[idx];
                let is_active = state.list_focused && state.active == Some(idx);
                let is_sole = !state.list_focused && sole == Some(idx);
                let row = picker_row(ui, kit, config.id, entry, flags, is_active, is_sole);
                if row.clicked() {
                    picked = Some(action_of(entry));
                }
            }
        });
        state.scroll_top = scroll_out.state.offset.y + lead as f32 * row_height;
    }

    ui.ctx().data_mut(|data| data.insert_temp(session_key, state));
    picked
}

pub fn chosen_list(ui: &mut Ui, kit: &Kit, salt: Id, chosen: &[ChosenCountry<'_>], flags: &kit_ui::ArtTextures) -> Option<String> {
    if chosen.is_empty() {
        return None;
    }
    record_wanted_art(ui.ctx(), chosen.iter().filter_map(|item| item.art.cloned()), Vec2::new(kit.c.picker_chosen_flag_width, kit.c.picker_chosen_flag_height));
    let mut removed = None;
    ui.spacing_mut().item_spacing.y = kit.c.menu_item_gap;
    for item in chosen {
        if chosen_row(ui, kit, salt, item, flags) {
            removed = Some(item.tag.to_owned());
        }
    }
    removed
}

fn chosen_row(ui: &mut Ui, kit: &Kit, salt: Id, item: &ChosenCountry<'_>, flags: &kit_ui::ArtTextures) -> bool {
    let c = &kit.c;
    let width = ui.available_width().max(c.popover_min_size);
    let (rect, row_resp) = ui.allocate_exact_size(Vec2::new(width, c.picker_chosen_row_height), Sense::hover());
    let radius = kit.radius(c.chip_radius);
    if row_resp.hovered() {
        ui.painter().rect_filled(rect, radius, kit.ink(c.row_hover_band));
    }
    let flag_size = Vec2::new(c.picker_chosen_flag_width, c.picker_chosen_flag_height);
    let flag_rect = Rect::from_min_size(egui::pos2(rect.left() + c.picker_chosen_pad_x, rect.center().y - f32::midpoint(flag_size.y, 0.0)), flag_size);
    let mut reason_buf = None;
    let look = if item.present {
        resolve_flag(ui.ctx(), item.art, item.tag, flags, flag_size, &mut reason_buf)
    } else {
        FlagLook::Missing { tag: item.tag, reason: item.subtitle }
    };
    flag_tile(ui, kit, flag_rect, Kit::corner(c.flag_radius), look, false);

    let remove_size = c.picker_remove_size;
    let remove_rect = Rect::from_center_size(egui::pos2(rect.right() - c.menu_item_gap - f32::midpoint(remove_size, 0.0), rect.center().y), Vec2::splat(remove_size));
    let remove_id = Id::new(("chosen remove", salt, item.tag));
    let remove_resp = ui.interact(remove_rect, remove_id, Sense::click());
    let shown_name = item.name.unwrap_or(item.tag);
    remove_resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, format!("Remove {shown_name}")));
    if remove_resp.hovered() || remove_resp.has_focus() {
        ui.painter().rect_filled(remove_rect, radius, kit.ink(c.button_press_band));
    }
    if remove_resp.has_focus() {
        ui.painter().rect_stroke(remove_rect, radius, Stroke::new(c.focus_stroke, kit.ink(c.focus_line)), StrokeKind::Outside);
    }
    let close_ink = if remove_resp.hovered() || remove_resp.has_focus() { kit.ink(c.overlay_ink) } else { kit.ink(c.overlay_quiet_ink) };
    icons::paint(ui.painter(), Rect::from_center_size(remove_rect.center(), Vec2::splat(c.popover_small_icon_size)), Icon::Close, close_ink);

    let text_left = flag_rect.right() + c.picker_chosen_gap;
    let text_max = (remove_rect.left() - c.picker_chosen_pad_x - text_left).max(c.picker_text_min_width);
    let primary_ink = kit.ink(c.row_ink);
    let sub_ink = kit.ink(c.overlay_quiet_ink);
    let mut name_job = egui::text::LayoutJob::single_section(shown_name.to_owned(), crate::style::text_format(&kit.tokens, TypeRole::Body, primary_ink));
    name_job.wrap.max_width = text_max;
    name_job.wrap.max_rows = 1;
    name_job.wrap.overflow_character = Some('…');
    let name_galley = ui.painter().layout_job(name_job);
    let sub_text = item.subtitle.unwrap_or(item.tag);
    let mut sub_job = egui::text::LayoutJob::single_section(sub_text.to_owned(), crate::style::text_format(&kit.tokens, TypeRole::Micro, sub_ink));
    sub_job.wrap.max_width = text_max;
    sub_job.wrap.max_rows = 1;
    sub_job.wrap.overflow_character = Some('…');
    let sub_galley = ui.painter().layout_job(sub_job);
    let total_h = name_galley.size().y + sub_galley.size().y;
    let y = rect.center().y - f32::midpoint(total_h, 0.0);
    let name_h = name_galley.size().y;
    ui.painter().galley(egui::pos2(text_left, y), name_galley, primary_ink);
    ui.painter().galley(egui::pos2(text_left, y + name_h), sub_galley, sub_ink);
    remove_resp.clicked()
}

pub fn country_entry<'a>(country: &'a crate::header::Country, selected: bool) -> PickerEntry<'a> {
    let name = country.display_name();
    let search = match name {
        Some(name) => format!("{} {}", name.to_lowercase(), country.tag.to_lowercase()),
        None => country.tag.to_lowercase(),
    };
    PickerEntry {
        key: &country.tag,
        name,
        name_missing: country.name_missing.as_deref(),
        tag: Some(&country.tag),
        accessible: Cow::Owned(country.label()),
        search,
        art: country.art.as_ref(),
        leading_icon: None,
        selected,
        is_unset: false,
    }
}

pub fn unset_entry<'a>(label: &'a str, icon: Icon, selected: bool) -> PickerEntry<'a> {
    PickerEntry {
        key: "__unset__",
        name: Some(label),
        name_missing: None,
        tag: None,
        accessible: Cow::Borrowed(label),
        search: label.to_lowercase(),
        art: None,
        leading_icon: Some(icon),
        selected,
        is_unset: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};

    fn test_kit() -> Kit {
        let scale = Scale::new(1.0).unwrap();
        let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), scale);
        let styles = FamilyStyles::at(scale);
        Kit::new(&tokens, &styles, true)
    }

    #[test]
    fn keyboard_navigation_wraps_jumps_and_pages_and_reveals_rows() {
        assert_eq!(move_index(egui::Key::ArrowDown, None, 5, 9), Some(0));
        assert_eq!(move_index(egui::Key::ArrowDown, Some(4), 5, 9), Some(0));
        assert_eq!(move_index(egui::Key::ArrowUp, None, 5, 9), Some(4));
        assert_eq!(move_index(egui::Key::ArrowUp, Some(0), 5, 9), Some(4));
        assert_eq!(move_index(egui::Key::Home, Some(3), 5, 9), Some(0));
        assert_eq!(move_index(egui::Key::End, Some(1), 5, 9), Some(4));
        assert_eq!(move_index(egui::Key::PageDown, Some(2), 20, 9), Some(11));
        assert_eq!(move_index(egui::Key::PageDown, Some(15), 20, 9), Some(19));
        assert_eq!(move_index(egui::Key::PageUp, Some(5), 20, 9), Some(0));
        assert_eq!(move_index(egui::Key::ArrowDown, Some(0), 0, 9), None);

        let row_height = test_kit().c.picker_row_height;
        assert_eq!(reveal_scroll(0, 100.0, 340.0, row_height), 0.0);
        assert_eq!(reveal_scroll(12, 0.0, 340.0, row_height), 12.0 * row_height + row_height - 340.0);
        assert_eq!(reveal_scroll(3, 0.0, 340.0, row_height), 0.0);
    }

    #[test]
    fn a_failed_country_read_offers_try_again_and_reports_it() {
        let kit = test_kit();
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        ctx.set_fonts(crate::style::fonts());
        ctx.set_global_style(crate::style::egui_style(&kit.tokens, &FamilyStyles::at(Scale::new(1.0).unwrap()), true));
        let entries = [unset_entry("Follow the Player", Icon::Globe, true)];
        let flags = BTreeMap::new();
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0));
        let why = "Couldn’t read the recording’s countries: the file is busy";
        let run = |events: Vec<egui::Event>, retry: bool| -> (Option<PickerAction>, Vec<(String, egui::accesskit::Rect)>) {
            let mut chosen = None;
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                let config = kit_ui::PopoverConfig::new(Id::new("failed picker"), kit_ui::AnchorRect::of(Rect::from_min_size(egui::pos2(16.0, 16.0), Vec2::new(120.0, 32.0))), "Choose Country").width(kit.c.header_picker_width);
                let _ = kit_ui::popover(ui.ctx(), &kit, config, |ui, scope, kit| {
                    chosen = picker(
                        ui,
                        kit,
                        scope,
                        PickerConfig {
                            id: Id::new("failed picker body"),
                            search_label: crate::header::FIND_COUNTRY,
                            search_placeholder: crate::header::SEARCH_COUNTRIES,
                            max_height: kit.c.picker_list_max_height,
                            multi: false,
                            loading: false,
                            error: Some(why),
                            empty_message: "No countries at this date.",
                            no_match: &|q| format!("{q} isn’t in this recording at this date."),
                            gone: &[],
                            autofocus_search: false,
                            head: None,
                            retry,
                        },
                        &entries,
                        &flags,
                    );
                });
            });
            out.textures_delta.clear();
            let nodes = out.platform_output.accesskit_update.map(|update| update.nodes.iter().filter_map(|(_, node)| Some((node.label().or(node.value())?.to_owned(), node.bounds()?))).collect()).unwrap_or_default();
            (chosen, nodes)
        };
        let (_, quiet) = run(Vec::new(), false);
        assert!(quiet.iter().any(|(label, _)| label == why), "the failure is said in full: {quiet:?}");
        assert!(!quiet.iter().any(|(label, _)| label == crate::chrome::TRY_AGAIN), "a picker that cannot retry offers no Try again");
        run(Vec::new(), true);
        let (_, shown) = run(Vec::new(), true);
        let (_, bounds) = shown.iter().find(|(label, _)| label == crate::chrome::TRY_AGAIN).expect("the failed read offers Try again");
        let at = egui::pos2(((bounds.x0 + bounds.x1) / 2.0) as f32, ((bounds.y0 + bounds.y1) / 2.0) as f32);
        let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        run(vec![egui::Event::PointerMoved(at), press(true)], true);
        let (chosen, _) = run(vec![press(false)], true);
        assert_eq!(chosen, Some(PickerAction::Retry), "Try again asks for the countries again");
    }

    #[test]
    fn picker_search_sole_match_and_arrow_down_choose_by_keyboard() {
        let kit = test_kit();
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::style::fonts());
        ctx.set_global_style(crate::style::egui_style(&kit.tokens, &FamilyStyles::at(Scale::new(1.0).unwrap()), true));
        let countries = [
            crate::header::Country { tag: "ZZB".into(), slot: 1, name: Some("Bexmark".into()), name_missing: None, art: None },
            crate::header::Country { tag: "ZZA".into(), slot: 2, name: Some("Zedland".into()), name_missing: None, art: None },
        ];
        let entries: Vec<PickerEntry<'_>> = std::iter::once(unset_entry("Follow the Player", Icon::Globe, true))
            .chain(countries.iter().map(|c| country_entry(c, false)))
            .collect();
        let flags = BTreeMap::new();
        let pop_id = Id::new("test_picker_pop");
        let anchor = kit_ui::AnchorRect::of(Rect::from_min_size(egui::pos2(16.0, 16.0), Vec2::new(120.0, 32.0)));
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))),
            ..Default::default()
        };
        let run_frame = |input: egui::RawInput| -> Option<PickerAction> {
            let mut chosen = None;
            let mut out = ctx.run_ui(input, |ui| {
                let config = kit_ui::PopoverConfig::new(pop_id, anchor, "Choose Country").width(kit.c.header_picker_width);
                let _ = kit_ui::popover(ui.ctx(), &kit, config, |ui, scope, kit| {
                    chosen = picker(
                        ui,
                        kit,
                        scope,
                        PickerConfig {
                            id: pop_id.with("body"),
                            search_label: crate::header::FIND_COUNTRY,
                            search_placeholder: crate::header::SEARCH_COUNTRIES,
                            max_height: kit.c.picker_list_max_height,
                            multi: false,
                            loading: false,
                            error: None,
                            empty_message: "No countries at this date.",
                            no_match: &|q| format!("{q} isn’t in this recording at this date."),
                            gone: &[],
                            autofocus_search: true,
                            head: None,
                            retry: false,
                        },
                        &entries,
                        &flags,
                    );
                });
            });
            out.textures_delta.clear();
            chosen
        };
        assert_eq!(run_frame(raw.clone()), None);
        assert_eq!(run_frame(raw.clone()), None);

        let mut type_ze = raw.clone();
        type_ze.events.push(egui::Event::Text("Ze".into()));
        assert_eq!(run_frame(type_ze), None);

        let mut enter = raw;
        enter.events.push(egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        assert_eq!(run_frame(enter), Some(PickerAction::Choose("ZZA".into())));
    }

    #[test]
    fn header_trigger_uses_full_and_compact_flag_geometry() {
        let kit = test_kit();
        let flag_full = Vec2::new(kit.c.header_flag_width, kit.c.header_flag_height);
        let flag_compact = Vec2::new(kit.c.header_flag_compact_width, kit.c.header_flag_compact_height);
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::style::fonts());
        let flag_id = egui::TextureId::Managed(7);
        let run = |container_width: f32| -> (Rect, Option<Rect>, usize) {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(container_width, 120.0))),
                ..Default::default()
            };
            let mut btn_rect = Rect::NOTHING;
            let mut out = ctx.run_ui(raw, |ui| {
                btn_rect = header_trigger(
                    ui,
                    &kit,
                    HeaderTrigger {
                        id: Id::new("hdr"),
                        open: false,
                        disabled: false,
                        accessible_label: "Header country: Zedland (ZZA)",
                        title: "Zedland",
                        missing_note: None,
                        tooltip: None,
                        flag: Some(FlagLook::Loaded(flag_id)),
                        leading_icon: None,
                        container_width,
                    },
                )
                .rect;
            });
            out.textures_delta.clear();
            let mut flag_rect = None;
            let mut text_count = 0usize;
            for clipped in &out.shapes {
                match &clipped.shape {
                    Shape::Rect(r) if r.fill_texture_id() == flag_id => flag_rect = Some(r.rect),
                    Shape::Text(_) => text_count += 1,
                    _ => {}
                }
            }
            (btn_rect, flag_rect, text_count)
        };
        let (wide_btn, wide_flag, wide_text) = run(1048.0);
        assert_eq!(wide_btn.height(), kit.c.header_trigger_height);
        assert_eq!(wide_flag.unwrap().size(), flag_full);
        assert!(wide_text > 0);

        let (_, narrow_flag, narrow_text) = run(600.0);
        assert_eq!(narrow_flag.unwrap().size(), flag_compact);
        assert_eq!(narrow_text, 0);
    }

    #[test]
    fn picker_virtualizes_1500_countries_and_draws_hatched_missing_art_for_unnamed() {
        let kit = test_kit();
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::style::fonts());
        ctx.set_global_style(crate::style::egui_style(&kit.tokens, &FamilyStyles::at(Scale::new(1.0).unwrap()), true));
        let countries: Vec<crate::header::Country> = (0..1_500)
            .map(|i| crate::header::Country {
                tag: format!("Z{i:02}"),
                slot: i as u32,
                name: (i > 0).then(|| format!("Country {i:04}")),
                name_missing: (i == 0).then(|| "No recorded name".into()),
                art: Some(Arc::from(format!("flag-chain/1/Z{i:02}"))),
            })
            .collect();
        let entries: Vec<PickerEntry<'_>> = countries.iter().map(|c| country_entry(c, false)).collect();
        let mut reasons = BTreeMap::new();
        reasons.insert(Arc::from("flag-chain/1/Z00"), crate::art::NO_GAME_FOLDER.to_owned());
        store_flag_reasons(&ctx, reasons);
        let flags = BTreeMap::new();
        let pop_id = Id::new("big_picker");
        let anchor = kit_ui::AnchorRect::of(Rect::from_min_size(egui::pos2(16.0, 16.0), Vec2::new(120.0, 32.0)));
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))),
            ..Default::default()
        };
        let run_frame = |input: egui::RawInput| {
            let mut out = ctx.run_ui(input, |ui| {
                let config = kit_ui::PopoverConfig::new(pop_id, anchor, "Choose Country").width(kit.c.header_picker_width);
                let _ = kit_ui::popover(ui.ctx(), &kit, config, |ui, scope, kit| {
                    let _ = picker(
                        ui,
                        kit,
                        scope,
                        PickerConfig {
                            id: pop_id.with("body"),
                            search_label: crate::header::FIND_COUNTRY,
                            search_placeholder: crate::header::SEARCH_COUNTRIES,
                            max_height: kit.c.picker_list_max_height,
                            multi: false,
                            loading: false,
                            error: None,
                            empty_message: "No countries at this date.",
                            no_match: &|q| format!("{q} isn’t in this recording at this date."),
                            gone: &[],
                            autofocus_search: true,
                            head: None,
                            retry: false,
                        },
                        &entries,
                        &flags,
                    );
                });
            });
            out.textures_delta.clear();
            out
        };
        let _ = run_frame(raw.clone());
        let out = run_frame(raw);
        let wanted = wanted_art(&ctx);
        assert!(!wanted.is_empty() && wanted.len() < 40, "virtual list requests only visible+overscan flags, got {}", wanted.len());
        let row = kit_ui::pixels(Vec2::new(kit.c.picker_row_flag_width, kit.c.picker_row_flag_height), ctx.pixels_per_point());
        assert!(wanted.iter().all(|(_, size)| *size == row), "each flag is asked for at its row's device size: {wanted:?}");
        let mut saw_not_recorded = false;
        let mut saw_hatch = false;
        fn scan(shape: &Shape, saw_not_recorded: &mut bool, saw_hatch: &mut bool, hatch_col: Color32) {
            match shape {
                Shape::Text(t) if t.galley.text().contains("not recorded") => *saw_not_recorded = true,
                Shape::LineSegment { stroke, .. } if stroke.color == hatch_col => *saw_hatch = true,
                Shape::Vec(v) => {
                    for s in v {
                        scan(s, saw_not_recorded, saw_hatch, hatch_col);
                    }
                }
                _ => {}
            }
        }
        let hatch_col = kit.ink(ColourRole::MissingHatch);
        for clipped in &out.shapes {
            scan(&clipped.shape, &mut saw_not_recorded, &mut saw_hatch, hatch_col);
        }
        assert!(!saw_not_recorded, "an unnamed country row shows its tag and no note");
        assert!(saw_hatch, "missing flag art draws diagonal hatch");
    }
}
