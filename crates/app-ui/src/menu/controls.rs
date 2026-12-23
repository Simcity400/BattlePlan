use chrome_controls::access::{self, Range};
use chrome_controls::{Availability, Toggle, focus, scene};
use egui::{Id, Response, Sense};
use scene_style::{ColourRole, TypeRole};
use taffy::prelude::*;

use super::build::{Marks, Menu, centred, column, fixed, grow, pad, row, sq};
use super::{Kind, Lines, Live, Look};
use crate::components::{self as kit_ui, Kind as ButtonKind, MenuItem, PopoverHeadingActions, PopoverHeadingOutcome, Size as ButtonSize};
use crate::icons::Icon;

pub const CLEAR_SEARCH: &str = "Clear Search";
pub const KEY_NONE: &str = "No Key";

pub struct Flip {
    pub response: Response,
    pub to: Option<bool>,
}

pub struct Search {
    pub field: Response,
    pub cleared: bool,
}

pub(crate) const DECREASE: &str = "Decrease";
pub const INCREASE: &str = "Increase";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FieldExtras<'a> {
    pub icon: Option<Icon>,
    pub unit: Option<&'a str>,
    pub refused: bool,
}

pub struct Steps<'a> {
    pub low: f64,
    pub high: f64,
    pub step: f64,
    pub text: &'a dyn Fn(f64) -> String,
}

#[derive(Clone, Copy, Debug)]
pub struct Segments<'a> {
    pub name: &'a str,
    pub labels: &'a [&'a str],
    pub tips: &'a [&'a str],
    pub selected: Option<usize>,
    pub full: bool,
    pub held: &'a [usize],
    pub wrap: bool,
    pub icons: &'a [Icon],
}

impl<'a> Segments<'a> {
    pub const fn new(name: &'a str, labels: &'a [&'a str], selected: Option<usize>) -> Self {
        Self { name, labels, tips: &[], selected, full: false, held: &[], wrap: false, icons: &[] }
    }

    pub const fn wrap(self) -> Self {
        Self { wrap: true, ..self }
    }

    pub const fn icons(self, icons: &'a [Icon]) -> Self {
        Self { icons, ..self }
    }

    pub const fn full(self) -> Self {
        Self { full: true, ..self }
    }

    pub const fn tips(self, tips: &'a [&'a str]) -> Self {
        Self { tips, ..self }
    }

    pub const fn held(self, held: &'a [usize]) -> Self {
        Self { held, ..self }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Height {
    Row,
    Tight,
    Form,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct RowState<'a> {
    pub selected: bool,
    pub danger: bool,
    pub check: bool,
    pub availability: Availability<'a>,
}

impl RowState<'_> {
    pub fn choice(selected: bool) -> Self {
        Self { selected, check: true, ..Self::default() }
    }

    pub(crate) fn label_role(self) -> TypeRole {
        scene::row_font(self.selected)
    }
}

fn sense(availability: Availability<'_>, open: Sense) -> Sense {
    if availability.open() { open } else { Sense::hover() }
}

pub(super) fn feedback(ui: &egui::Ui, kit: &kit_ui::Kit, nodes: &mut [super::Node], prev: &super::Laid) {
    let motion = &kit.tokens.motion;
    let snap = kit.reduced || motion.hover.duration_ms == 0 || motion.hover_out.duration_ms == 0;
    let dt = ui.input(|i| i.stable_dt);
    let [rise, fall] = [motion.hover, motion.hover_out].map(|motion| if snap { 1.0 } else { dt / motion.seconds() });
    let mut moving = false;
    for node in nodes {
        let live = match &mut node.kind {
            Kind::Hit { look: Look::Bare, .. } => continue,
            Kind::Hit { live, .. } | Kind::Switch { live, .. } | Kind::Thumb { live, .. } => live,
            _ => continue,
        };
        let was = match prev.get(node.key).map(|item| &item.kind) {
            Some(Kind::Hit { live, .. } | Kind::Switch { live, .. } | Kind::Thumb { live, .. }) => *live,
            _ => Live::default(),
        };
        let target: f32 = if live.hovered && !live.dim { 1.0 } else { 0.0 };
        live.hover_phase = if live.dim || live.pressed || snap {
            target
        } else if live.hovered != was.hovered {
            was.hover_phase
        } else {
            target.clamp(was.hover_phase - fall, was.hover_phase + rise)
        };
        moving |= live.hover_phase != target;
    }
    if moving {
        ui.ctx().request_repaint();
    }
}

impl Menu<'_> {
    pub fn toward(&self, key: Id, on: bool, motion: scene_style::Motion) -> f32 {
        super::toward(self.ui.ctx(), key, on, motion, self.kit.reduced || self.scope.just_opened)
    }

    fn held_tip(&mut self, response: Response, availability: Availability<'_>) -> Response {
        match availability.reason().filter(|why| !why.is_empty()) {
            Some(why) => kit_ui::on_hover_tooltip(response, &self.kit, why, false),
            None => response,
        }
    }

    pub fn switch(&mut self, id: Id, value: impl Into<Toggle>, label: &str, availability: Availability<'_>) -> Flip {
        let value = value.into();
        let size = self.kit.switch();
        let (mut response, shown) = self.hit(id, Look::Bare, sense(availability, Sense::click()), fixed(size.width, size.height), |m, response| {
            let shown = if response.clicked() { Toggle::from(value.flipped()) } else { value };
            let live = Live::from_response(response, !availability.open());
            let position = match shown {
                Toggle::Unknown => f32::midpoint(0.0, 1.0),
                Toggle::On | Toggle::Off => m.toward(id.with("knob"), shown == Toggle::On, m.kit.tokens.motion.control),
            };
            m.add(fixed(size.width, size.height), Kind::Switch { value: shown, position, live });
            shown
        });
        let to = (response.clicked() && availability.open()).then(|| value.flipped());
        if to.is_some() {
            response.mark_changed();
        }
        access::toggle(&response, label, shown, availability);
        let response = self.held_tip(response, availability);
        Flip { response, to }
    }

    pub fn range(&mut self, id: Id, value: &mut f64, steps: &Steps<'_>, label: &str, availability: Availability<'_>) -> Response {
        self.range_sized(id, value, steps, label, availability, false, true)
    }

    pub(crate) fn range_wide(&mut self, id: Id, value: &mut f64, steps: &Steps<'_>, label: &str, availability: Availability<'_>) -> Response {
        self.range_sized(id, value, steps, label, availability, true, true)
    }

    pub(crate) fn range_full(&mut self, id: Id, value: &mut f64, steps: &Steps<'_>, label: &str, availability: Availability<'_>) -> Response {
        self.range_sized(id, value, steps, label, availability, true, false)
    }

    pub(crate) fn range_typed(&mut self, id: Id, value: &mut f64, steps: &Steps<'_>, label: &str, unit: &str, availability: Availability<'_>) -> Response {
        let (low, high, step) = (steps.low, steps.high, steps.step.max(f64::EPSILON));
        let before = *value;
        let mut response = self.range_sized(id, value, steps, label, availability, false, false);
        let mut entered = *value;
        self.number_field(id, &mut entered, steps, label, unit, |v| (low + ((v - low) / step).round() * step).clamp(low, high));
        if availability.open() {
            *value = entered;
        }
        if (*value - before).abs() > f64::EPSILON {
            response.mark_changed();
        }
        response
    }

    pub(crate) fn stepper(&mut self, id: Id, value: &mut f64, steps: &Steps<'_>, label: &str, unit: &str) -> Response {
        let (low, high, step) = (steps.low, steps.high, steps.step.max(f64::EPSILON));
        let snap = |v: f64| (low + ((v - low) / step).round() * step).clamp(low, high);
        let before = *value;
        let held = |can: bool| if can { Availability::Open } else { Availability::Held("") };
        if self.icon_button(id.with("less"), Icon::Minus, &format!("{DECREASE} {label}"), false, held(*value > low)).clicked() {
            *value = snap(*value - step);
        }
        let mut response = self.number_field(id, value, steps, label, unit, |v| v.clamp(low, high));
        if self.icon_button(id.with("more"), Icon::Plus, &format!("{INCREASE} {label}"), false, held(*value < high)).clicked() {
            *value = snap(*value + step);
        }
        if (*value - before).abs() > f64::EPSILON {
            response.mark_changed();
        }
        response
    }

    fn number_field(&mut self, id: Id, value: &mut f64, steps: &Steps<'_>, label: &str, unit: &str, entered: impl Fn(f64) -> f64) -> Response {
        let typed = |v: f64| format!("{}", entered(v));
        let field_id = id.with("typed");
        let ctx = self.ctx();
        let mut text = ctx.data(|data| data.get_temp::<String>(field_id)).unwrap_or_else(|| typed(*value));
        let metrics = self.kit.field();
        let digits = [typed(steps.low), typed(steps.high)].iter().map(|shown| self.width(shown, TypeRole::Data)).fold(0.0, f32::max);
        let width = digits + self.width(unit, TypeRole::Data) + metrics.pad_x + metrics.pad_x + self.kit.menu.gap;
        let field = self.boxed(Style { size: Size { width: length(width.ceil()), height: auto() }, flex_shrink: 0.0, ..row(0.0) }, |m| m.field_with(field_id, &mut text, label, "", FieldExtras { icon: None, unit: Some(unit), refused: false }));
        if field.has_focus() {
            ctx.data_mut(|data| data.insert_temp(field_id, text.clone()));
        } else {
            ctx.data_mut(|data| data.remove::<String>(field_id));
        }
        let escaped = ctx.input(|input| input.key_pressed(egui::Key::Escape));
        if field.lost_focus() && !escaped
            && let Ok(wanted) = text.trim().trim_end_matches(unit).trim().parse::<f64>()
            && wanted.is_finite()
        {
            *value = entered(wanted);
        }
        field
    }

    fn range_sized(&mut self, id: Id, value: &mut f64, steps: &Steps<'_>, label: &str, availability: Availability<'_>, wide: bool, readout: bool) -> Response {
        let metrics = self.kit.slider();
        let (low, high, step) = (steps.low, steps.high, steps.step.max(f64::EPSILON));
        let span = (high - low).max(f64::EPSILON);
        let before = *value;
        let open = availability.open();
        let style = Style { size: Size { width: if wide { auto() } else { length(metrics.width) }, height: length(metrics.height) }, min_size: Size { width: length(metrics.thumb + metrics.thumb), height: auto() }, flex_grow: if wide { 1.0 } else { 0.0 }, flex_shrink: 1.0, ..Default::default() };
        let (mut response, ()) = self.hit(id, Look::Bare, sense(availability, Sense::click_and_drag()), style, |m, response| {
            let snap = |v: f64| (low + ((v - low) / step).round() * step).clamp(low, high);
            if open {
                if (response.dragged() || response.clicked())
                    && let Some(at) = response.interact_pointer_pos()
                {
                    let rect = response.rect;
                    let fraction = f64::from(((at.x - rect.left() - f32::midpoint(metrics.thumb, 0.0)) / (rect.width() - metrics.thumb).max(1.0)).clamp(0.0, 1.0));
                    *value = snap(low + fraction * span);
                    response.request_focus();
                }
                if response.has_focus() {
                    response.ctx.memory_mut(|memory| memory.set_focus_lock_filter(response.id, egui::EventFilter { horizontal_arrows: true, ..Default::default() }));
                    let keys = response.ctx.input(|input| (input.key_pressed(egui::Key::ArrowLeft) || input.key_pressed(egui::Key::ArrowDown), input.key_pressed(egui::Key::ArrowRight) || input.key_pressed(egui::Key::ArrowUp), input.key_pressed(egui::Key::Home), input.key_pressed(egui::Key::End)));
                    match keys {
                        (true, ..) => *value = snap(*value - step),
                        (_, true, ..) => *value = snap(*value + step),
                        (.., true, _) => *value = low,
                        (.., true) => *value = high,
                        _ => {}
                    }
                }
                if let Some(stepped) = access::stepped(&response.ctx, response.id) {
                    *value = snap(*value + f64::from(stepped) * step);
                }
            }
            let live = Live::from_response(response, !open);
            m.add(grow(Style { size: Size { width: auto(), height: length(metrics.height) }, ..Default::default() }), Kind::Thumb { at: ((*value - low) / span) as f32, live });
        });
        if (*value - before).abs() > f64::EPSILON {
            response.mark_changed();
        }
        let text = (steps.text)(*value);
        access::adjustable(&response, label, Range { value: *value, low, high, step }, &text, availability);
        if readout && !text.is_empty() {
            let widest = [(steps.text)(low), (steps.text)(high)].iter().map(|shown| self.width(shown, TypeRole::Data)).fold(metrics.readout, f32::max);
            let ink = self.kit.c.quiet_ink;
            let slot = Style { min_size: Size { width: length(widest), height: auto() }, justify_content: JustifyContent::FLEX_END, flex_shrink: 0.0, ..row(0.0) };
            self.boxed(slot, |m| m.text(&text, TypeRole::Data, ink));
        }
        self.held_tip(response, availability)
    }

    pub(crate) fn segments_fit_row(&self, room: f32, label: &str, labels: &[&str]) -> bool {
        let face = self.kit.segment();
        let row = self.kit.row();
        let options = labels.iter().map(|text| self.width(text, self.kit.c.tab_font) + face.pad_x + face.pad_x).sum::<f32>();
        let track = face.track_pad + face.track_pad + face.gap * labels.len().saturating_sub(1) as f32;
        self.width(label, row.label) + row.gap + options + track <= room
    }

    pub fn segments(&mut self, id: Id, segments: &Segments<'_>) -> Option<usize> {
        if segments.name.is_empty() {
            return self.segment_track(id, segments);
        }
        self.named(id.with("group"), egui::accesskit::Role::RadioGroup, segments.name, |m| m.segment_track(id, segments))
    }

    fn segment_slide(&self, id: Id, to: usize) -> Option<(egui::Rect, Kind)> {
        if self.kit.reduced || self.scope.just_opened {
            return None;
        }
        let track = id.with("track");
        let Kind::SegmentTrack { selected: Some(was) } = *self.prev_kind(track)? else { return None };
        let slider = id.with("slider");
        let origin = self.prev_rect(track)?.min.to_vec2();
        let relative = |key| self.prev_rect(key).map(|r| r.translate(-origin));
        let (from, started) = if was == to {
            let Kind::SlidingSegment { from, started } = *self.prev_kind(slider)? else { return None };
            (from, started)
        } else {
            let from = relative(slider).or_else(|| relative(id.with(was)))?;
            (from, self.ui.input(|i| i.time))
        };
        let target = relative(id.with(to))?;
        if from.top() != target.top() || from.height() != target.height() {
            return None;
        }
        let t = super::eased(self.ui.ctx(), &self.kit, self.kit.tokens.motion.control, started);
        (t < 1.0).then(|| (from.lerp_towards(&target, t), Kind::SlidingSegment { from, started }))
    }

    fn segment_track(&mut self, id: Id, segments: &Segments<'_>) -> Option<usize> {
        let c = self.kit.c;
        let face = self.kit.segment();
        let Segments { labels, tips, selected, full, held, wrap, icons, .. } = *segments;
        let mut chosen = None;
        let track = Style { padding: pad(face.track_pad, face.track_pad), align_self: Some(if full { AlignSelf::STRETCH } else { AlignSelf::FLEX_START }), flex_wrap: if wrap { FlexWrap::Wrap } else { FlexWrap::NoWrap }, gap: Size { width: length(face.gap), height: length(face.gap) }, ..row(face.gap) };
        let track_key = id.with("track");
        let at = self.keyed(track_key, track, Kind::SegmentTrack { selected });
        let slid = selected.and_then(|to| self.segment_slide(id, to));
        let moving = slid.is_some();
        let mut ids = Vec::new();
        self.inside(at, |m| {
            if let Some((rect, slider)) = slid {
                let position = Style { position: Position::Absolute, inset: taffy::Rect { left: length(rect.left()), right: auto(), top: length(rect.top()), bottom: auto() }, size: sq(rect.width(), rect.height()), ..Default::default() };
                m.keyed(id.with("slider"), position, slider);
            }
            for (index, label) in labels.iter().enumerate() {
                let on = selected == Some(index);
                let tip = tips.get(index).copied().filter(|tip| !tip.is_empty());
                let availability = if held.contains(&index) { Availability::Held(tip.unwrap_or("")) } else { Availability::Open };
                let icon = icons.get(index).copied();
                let width = if icon.is_some() { length(c.catalogue_switch_width) } else { auto() };
                let base = centred(Style { size: Size { width, height: length(face.face) }, padding: pad(if icon.is_some() { 0.0 } else { face.pad_x }, 0.0), ..row(0.0) });
                let style = match (full, wrap) {
                    (true, true) => Style { flex_grow: 1.0, ..base },
                    (true, false) => grow(base),
                    _ => base,
                };
                let (response, ()) = m.hit(id.with(index), Look::Segment { selected: on, sliding: moving }, sense(availability, Sense::click()), style, |m, response| {
                    let ink = scene::segment_ink(&c, on, Live::from_response(response, !availability.open()).scene());
                    match icon {
                        Some(icon) => m.icon(icon, c.catalogue_switch_glyph_size, ink, !availability.open()),
                        None => {
                            m.add(Style { flex_shrink: 0.0, ..Default::default() }, Kind::Text { text: (*label).to_owned(), role: c.tab_font, ink, lines: Lines::One, dim: !availability.open() });
                        }
                    }
                });
                access::choice(&response, label, on, availability);
                let response = match tip {
                    Some(tip) => kit_ui::on_hover_tooltip(response, &m.kit, tip, false),
                    None => response,
                };
                if availability.open() {
                    ids.push((index, response.id));
                }
                if response.clicked() && availability.open() && !on {
                    chosen = Some(index);
                }
            }
        });
        let open: Vec<Id> = ids.iter().map(|(_, id)| *id).collect();
        let current = selected.and_then(|at| ids.iter().position(|(index, _)| *index == at));
        if let Some(next) = chrome_controls::segmented::roving(&self.ctx(), &open, current) {
            chosen = Some(ids[next].0);
        }
        chosen
    }

    pub fn select<T: PartialEq + Clone>(&mut self, id: Id, label: &str, current: &T, options: &[(T, String)], width: f32) -> Option<T> {
        self.select_marked(id, label, current, options, width, &Marks::default())
    }

    pub fn select_marked<T: PartialEq + Clone>(&mut self, id: Id, label: &str, current: &T, options: &[(T, String)], width: f32, marks: &Marks<'_>) -> Option<T> {
        let c = self.kit.c;
        let shown = marks.shown.map_or_else(|| options.iter().find(|(value, _)| value == current).map_or("", |(_, name)| name.as_str()), |shown| shown).to_owned();
        let ctx = self.ctx();
        let open = kit_ui::popover_is_open(&ctx, id);
        let trigger = self.select_trigger(id.with("trigger"), label, &shown, Some(width), open);
        if trigger.clicked() {
            kit_ui::popover_toggle(&ctx, id, Some(trigger.id));
        }
        if !kit_ui::popover_is_open(&ctx, id) {
            return None;
        }
        let mut chosen = None;
        let config = kit_ui::PopoverConfig::new(id, kit_ui::AnchorRect::of(trigger.rect), label).align(kit_ui::PopoverAlign::End).min_width(trigger.rect.width().max(c.widget_menu_min_width)).max_height(c.picker_height).opener(kit_ui::popover_opener(&ctx, id));
        let out = super::popover(&ctx, &self.kit, config, |m| {
            let query_id = id.with("find");
            let mut query = ctx.data(|data| data.get_temp::<String>(query_id)).unwrap_or_default();
            let mut typing = false;
            if let Some(name) = marks.find {
                let field = m.search_field(query_id.with("field"), &mut query, name).field;
                m.scope.autofocus(&field);
                typing = field.has_focus();
                ctx.data_mut(|data| data.insert_temp(query_id, query.clone()));
                m.space(c.picker_search_margin_bottom);
            }
            let wanted = query.trim().to_lowercase();
            let mut ids = Vec::new();
            let mut matched = false;
            for (at, (value, name)) in options.iter().enumerate() {
                if !wanted.is_empty() && !name.to_lowercase().contains(&wanted) {
                    continue;
                }
                matched = true;
                let warn = marks.warn.iter().find(|(held, _)| *held == at).map(|(_, why)| *why);
                let availability = marks.held.iter().find(|(held, _)| *held == at).map_or(Availability::Open, |(_, why)| Availability::Held(why));
                let response = m.choice_row(id.with(("option", at)), name, value == current, warn, availability);
                if value == current {
                    m.scope.autofocus(&response);
                }
                if availability.open() {
                    ids.push(response.id);
                }
                if response.clicked() && availability.open() {
                    if value != current {
                        chosen = Some(value.clone());
                    }
                    m.scope.close();
                }
                if wanted.is_empty() && marks.rules.contains(&at) {
                    m.rule();
                }
            }
            if !matched && !wanted.is_empty() {
                m.note(kit_ui::picker::NO_MATCHING_CHOICES);
            }
            if !typing || ctx.input(|input| input.key_pressed(egui::Key::ArrowDown) || input.key_pressed(egui::Key::ArrowUp)) {
                kit_ui::menu_keys(&ctx, &ids);
            }
        });
        self.scope.child(&ctx, &out);
        if out.closed {
            ctx.data_mut(|data| data.remove::<String>(id.with("find")));
            kit_ui::popover_close(&ctx, id, true);
        }
        chosen
    }

    pub(crate) fn select_trigger(&mut self, id: Id, label: &str, shown: &str, width: Option<f32>, open: bool) -> Response {
        self.select_trigger_warned(id, label, shown, width, open, None)
    }

    pub(crate) fn select_trigger_warned(&mut self, id: Id, label: &str, shown: &str, width: Option<f32>, open: bool, warn: Option<&str>) -> Response {
        self.select_face(id, label, shown, width, open, (warn, None))
    }

    pub(crate) fn select_flag(&mut self, id: Id, label: &str, shown: &str, flag: Option<&widget_core::Art>, open: bool) -> Response {
        self.select_face(id, label, shown, None, open, (None, flag))
    }

    fn select_face(&mut self, id: Id, label: &str, shown: &str, width: Option<f32>, open: bool, (warn, flag): (Option<&str>, Option<&widget_core::Art>)) -> Response {
        let c = self.kit.c;
        let button = self.kit.button(ButtonSize::Small);
        let glyph = self.kit.icon_button().glyph;
        let style = Style { size: Size { width: auto(), height: length(button.height) }, min_size: Size { width: length(width.unwrap_or(0.0)), height: auto() }, padding: pad(button.pad_x, 0.0), flex_shrink: 1.0, ..row(c.edit_button_gap) };
        let (trigger, ()) = self.hit(id, Look::Button(ButtonKind::Secondary), Sense::click(), style, |m, _| {
            if let Some(art) = flag {
                m.flag(art.clone(), c.picker_row_flag_width, c.picker_row_flag_height);
            }
            m.label(shown, c.button_font, c.button_ink, false);
            if warn.is_some() {
                m.icon(Icon::Alert, glyph, c.warning_ink, false);
            }
            m.icon(Icon::ChevronDown, glyph, c.quiet_ink, false);
        });
        self.light(id, open);
        access::combo(&trigger, label, shown, open, Availability::Open);
        match warn {
            Some(why) => {
                self.ctx().accesskit_node_builder(trigger.id, |node| node.set_description(why));
                kit_ui::on_hover_tooltip(trigger, &self.kit, why, false)
            }
            None => self.reveal_label(trigger),
        }
    }

    pub(crate) fn menu_row<R>(&mut self, id: Id, state: &RowState<'_>, style: Style, f: impl FnOnce(&mut Self, &Response) -> R) -> (Response, R) {
        let RowState { selected, danger, check, availability } = *state;
        let (response, inner) = self.hit(id, Look::Row { checked: selected, danger }, sense(availability, Sense::click()), style, |m, response| {
            let inner = f(m, response);
            if check {
                m.check(selected);
            }
            inner
        });
        let response = if availability.reason().is_some_and(|why| !why.is_empty()) { self.held_tip(response, availability) } else { self.reveal_label(response) };
        (response, inner)
    }

    pub fn check(&mut self, shown: bool) {
        let c = self.kit.c;
        if shown {
            self.icon(Icon::Check, self.kit.menu.icon, c.shell_tint_ink, false);
        } else {
            self.add(fixed(self.kit.menu.icon, self.kit.menu.icon), Kind::Box);
        }
    }

    pub(crate) fn choice_row(&mut self, id: Id, label: &str, chosen: bool, warn: Option<&str>, availability: Availability<'_>) -> Response {
        let c = self.kit.c;
        let style = Style { min_size: Size { width: auto(), height: length(self.kit.menu.row_height) }, padding: pad(self.kit.menu.pad_x, self.kit.menu.pad_y), ..row(self.kit.menu.gap) };
        let state = RowState { availability, ..RowState::choice(chosen) };
        let (response, ()) = self.menu_row(id, &state, style, |m, _| {
            m.label(label, state.label_role(), c.row_ink, !availability.open());
            if warn.is_some() {
                let dot = c.calendar_dot_size;
                m.add(centred(fixed(dot, dot)), Kind::Shape { fill: Some(c.warning_ink), line: None, radius: f32::midpoint(dot, 0.0), corners: scene_marks::Corners::ROUND });
            }
        });
        access::option(&response, label, chosen, availability);
        match warn {
            Some(why) => {
                self.ctx().accesskit_node_builder(response.id, |node| node.set_description(why));
                kit_ui::on_hover_tooltip(response, &self.kit, why, false)
            }
            None => response,
        }
    }

    pub fn choice(&mut self, id: Id, label: &str, checked: bool) -> Response {
        self.choice_row(id, label, checked, None, Availability::Open)
    }

    pub fn item(&mut self, item: &MenuItem<'_>) -> Response {
        let id = self.auto_id();
        self.item_as(id, item)
    }

    pub(crate) fn item_as(&mut self, id: Id, item: &MenuItem<'_>) -> Response {
        let spacing = self.kit.menu;
        let c = self.kit.c;
        let (shown, held) = match item.hint.filter(|hint| !hint.is_empty()) {
            Some(why) if item.disabled => (None, Some(why)),
            hint => (hint, None),
        };
        let availability = if item.disabled { Availability::Held(held.unwrap_or("")) } else { Availability::Open };
        let style = Style { min_size: Size { width: auto(), height: length(spacing.row_height) }, padding: pad(spacing.pad_x, spacing.pad_y), ..row(spacing.gap) };
        let state = RowState { selected: item.checked, danger: item.danger, check: item.checkable || item.checked, availability };
        let (response, ()) = self.menu_row(id, &state, style, |m, _| {
            let ink = if item.danger { c.negative_ink } else { c.overlay_quiet_ink };
            match (&item.flag, item.icon) {
                (Some(flag), _) => m.flag(flag.clone(), c.picker_row_flag_width, c.picker_row_flag_height),
                (_, Some(icon)) => m.icon(icon, spacing.icon, ink, item.disabled),
                (_, None) if item.reserve_icon_slot => {
                    m.add(fixed(spacing.icon, spacing.icon), Kind::Box);
                }
                (_, None) => {}
            }
            let title = if item.danger { c.negative_ink } else { c.row_ink };
            m.label(item.label, state.label_role(), title, item.disabled);
            if let Some(hint) = shown {
                m.text(hint, TypeRole::Label, c.overlay_quiet_ink);
            }
            if let Some(key) = item.key.filter(|_| !item.disabled) {
                m.keycaps(key, chrome_controls::Density::Menu, &[]);
            }
        });
        access::option(&response, item.label, item.checked, availability);
        let spoken = item.key.filter(|_| !item.disabled).map(|key| key.to_string()).or_else(|| shown.map(str::to_owned));
        if let Some(shortcut) = spoken {
            self.ctx().accesskit_node_builder(response.id, |node| node.set_keyboard_shortcut(shortcut));
        }
        response
    }

    pub(crate) fn keycaps(&mut self, chord: app_state::keys::Chord, density: chrome_controls::Density, matched: &[bool]) {
        let c = self.kit.c;
        let caps = chrome_controls::metrics::keycap(&c, density);
        self.boxed(Style { flex_shrink: 0.0, ..row(caps.gap) }, |m| {
            for (at, part) in chord.parts().iter().enumerate() {
                let face = Style { size: Size { width: auto(), height: length(caps.height) }, min_size: Size { width: length(caps.min_width), height: length(caps.height) }, padding: pad(caps.pad_x, 0.0), flex_shrink: 0.0, ..centred(row(0.0)) };
                let held = m.add(face, Kind::Keycap { lit: false, opacity: 1.0 });
                let ink = chrome_controls::keycap::ink(&c, matched.get(at).copied().unwrap_or(false));
                m.inside(held, |m| m.text(part, chrome_controls::keycap::font(&c, density, part), ink));
            }
        });
    }

    pub(crate) fn key_group(&mut self, id: Id, chord: app_state::keys::Chord, name: &str, matched: &[bool], opacity: f32) -> Response {
        let c = self.kit.c;
        let caps = chrome_controls::metrics::keycap(&c, chrome_controls::Density::Regular);
        let (response, ()) = self.hit(id, Look::KeyGroup, Sense::click(), Style { flex_shrink: 0.0, ..row(caps.gap) }, |m, response| {
            let lit = response.hovered() || focus::ring(response);
            for (at, part) in chord.parts().iter().enumerate() {
                let face = Style { size: Size { width: auto(), height: length(caps.height) }, min_size: Size { width: length(caps.min_width), height: length(caps.height) }, padding: pad(caps.pad_x, 0.0), flex_shrink: 0.0, ..centred(row(0.0)) };
                let held = m.add(face, Kind::Keycap { lit, opacity });
                let ink = chrome_controls::keycap::ink(&c, matched.get(at).copied().unwrap_or(false));
                m.inside(held, |m| m.fading(part, chrome_controls::keycap::font(&c, chrome_controls::Density::Regular, part), ink, opacity));
            }
        });
        access::button(&response, name, Availability::Open);
        response
    }

    pub fn key_field(&mut self, id: Id, held: &[String], placeholder: &str, refused: Option<&str>, opacity: f32) -> (Response, bool) {
        let c = self.kit.c;
        let caps = chrome_controls::metrics::keycap(&c, chrome_controls::Density::Regular);
        let field = self.kit.field();
        let style = Style { size: Size { width: length(caps.field_width), height: length(field.height) }, flex_shrink: 0.0, padding: pad(field.pad_x.min(caps.pad_x), 0.0), ..row(caps.gap) };
        let mut cleared = false;
        let (response, ()) = self.hit(id, Look::KeyField { refused: refused.is_some() }, Sense::click(), style, |m, _| {
            if refused.is_some() {
                m.icon(Icon::Alert, c.catalogue_clear_glyph_size, c.warning_ink, false);
            }
            if held.is_empty() {
                m.fading(placeholder, c.field_font, c.quiet_ink, opacity);
            } else {
                for part in held {
                    let face = Style { size: Size { width: auto(), height: length(caps.height) }, min_size: Size { width: length(caps.min_width), height: length(caps.height) }, padding: pad(caps.pad_x, 0.0), flex_shrink: 0.0, ..centred(row(0.0)) };
                    let at = m.add(face, Kind::Keycap { lit: false, opacity: 1.0 });
                    m.inside(at, |m| m.text(part, chrome_controls::keycap::font(&c, chrome_controls::Density::Regular, part), c.overlay_ink));
                }
                m.text("…", c.field_font, c.quiet_ink);
            }
            m.filler();
            let size = c.catalogue_clear_size;
            let (clear, ()) = m.hit(id.with("clear"), Look::Bare, Sense::click(), centred(fixed(size, size)), |m, response| {
                let ink = if response.hovered() { c.overlay_ink } else { c.overlay_quiet_ink };
                m.icon(Icon::Close, c.catalogue_clear_glyph_size, ink, false);
            });
            access::button(&clear, KEY_NONE, Availability::Open);
            cleared = clear.clicked();
        });
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, placeholder));
        if let Some(why) = refused {
            self.ctx().accesskit_node_builder(response.id, |node| node.set_description(why));
        }
        let response = match refused {
            Some(why) => kit_ui::on_hover_tooltip(response, &self.kit, why, false),
            None => response,
        };
        (response, cleared)
    }

    pub fn disclosure<R>(&mut self, id: Id, label: &str, expanded: bool, height: Height, trailing: impl FnOnce(&mut Self) -> R) -> (Response, R) {
        let c = self.kit.c;
        let metrics = self.kit.row();
        let min = match height {
            Height::Row | Height::Form => metrics.height,
            Height::Tight => { let pad = metrics.pad_y.min(self.kit.space(scene_style::SpaceRole::Xs)); metrics.tight - pad - pad }
        };
        let glyph = self.kit.icon_button().glyph;
        let inset = if self.kit.density == kit_ui::Density::Menu { metrics.pad_x } else { 0.0 };
        let style = Style { min_size: Size { width: auto(), height: length(min) }, padding: pad(inset, 0.0), flex_grow: 1.0, flex_shrink: 1.0, ..row(metrics.gap) };
        let (response, inner) = self.hit(id, Look::Row { checked: expanded && self.kit.density == kit_ui::Density::Menu, danger: false }, Sense::click(), style, |m, _| {
            m.boxed(Style { min_size: Size { width: length(0.0), height: auto() }, ..grow(row(0.0)) }, |m| m.label(label, metrics.label, c.overlay_ink, false));
            let inner = trailing(m);
            m.icon(if expanded { Icon::ChevronDown } else { Icon::ChevronRight }, glyph, c.quiet_ink, false);
            inner
        });
        access::disclosure(&response, label, expanded);
        (response, inner)
    }

    pub fn labelled<R>(&mut self, label: &str, control: impl FnOnce(&mut Self) -> R) -> R {
        let (role, ink) = (self.kit.row().label, self.kit.c.overlay_ink);
        self.labelled_as(label, role, ink, control)
    }

    pub(crate) fn labelled_part<R>(&mut self, label: &str, control: impl FnOnce(&mut Self) -> R) -> R {
        let ink = self.kit.c.quiet_ink;
        self.labelled_as(label, TypeRole::Body, ink, control)
    }

    fn labelled_as<R>(&mut self, label: &str, role: TypeRole, ink: ColourRole, control: impl FnOnce(&mut Self) -> R) -> R {
        self.lines_labelled(label, role, ink, None, control)
    }

    pub(crate) fn labelled_noted<R>(&mut self, label: &str, note: &str, control: impl FnOnce(&mut Self) -> R) -> R {
        let (role, ink) = (self.kit.row().label, self.kit.c.overlay_ink);
        self.lines_labelled(label, role, ink, Some(note), control)
    }

    pub fn labelled_lines<R>(&mut self, label: &str, sub: Option<&str>, control: impl FnOnce(&mut Self) -> R) -> R {
        let (role, ink) = (self.kit.row().label, self.kit.c.overlay_ink);
        self.lines_labelled(label, role, ink, sub, control)
    }

    fn lines_labelled<R>(&mut self, label: &str, role: TypeRole, ink: ColourRole, sub: Option<&str>, control: impl FnOnce(&mut Self) -> R) -> R {
        let c = self.kit.c;
        let gap = self.kit.row().gap;
        let lines = Style { flex_wrap: FlexWrap::Wrap, gap: Size { width: length(gap), height: length(self.kit.menu.compact_pad) }, ..row(gap) };
        self.boxed(lines, |m| {
            m.boxed(Style { flex_grow: 1.0, flex_shrink: 1.0, ..column(c.menu_item_gap) }, |m| {
                m.wrapped(label, role, ink);
                if let Some(sub) = sub {
                    m.wrapped(sub, TypeRole::Label, c.overlay_quiet_ink);
                }
            });
            let controls = Style {
                flex_grow: 1.0,
                flex_shrink: 1.0,
                min_size: Size { width: length(0.0), height: auto() },
                justify_content: JustifyContent::FLEX_END,
                ..row(c.button_gap)
            };
            m.boxed(controls, control)
        })
    }

    pub(crate) fn setting_row<R>(&mut self, label: &str, height: Height, control: impl FnOnce(&mut Self) -> R) -> R {
        let style = self.row_style(height);
        self.boxed(style, |m| m.labelled(label, control))
    }

    pub(crate) fn edited_dot(&mut self) {
        let c = self.kit.c;
        let dot = c.calendar_dot_size;
        self.add(centred(fixed(dot, dot)), Kind::Shape { fill: Some(c.guide_line), line: None, radius: f32::midpoint(dot, 0.0), corners: scene_marks::Corners::ROUND });
    }

    pub(crate) fn edited_label(&mut self, id: Id, label: &str, role: TypeRole, ink: ColourRole, edited: Option<&str>) -> bool {
        let c = self.kit.c;
        let mut used = false;
        self.boxed(Style { min_size: Size { width: length(0.0), height: auto() }, ..grow(row(c.button_gap)) }, |m| {
            if edited.is_some() {
                m.edited_dot();
            }
            m.boxed(Style { min_size: Size { width: length(0.0), height: auto() }, flex_shrink: 1.0, ..row(0.0) }, |m| m.label(label, role, ink, false));
            if let Some(tip) = edited {
                used = m.icon_button(id, Icon::Undo, tip, false, Availability::Open).clicked();
            }
        });
        used
    }

    pub(crate) fn setting_row_edited<R>(&mut self, id: Id, label: &str, edited: Option<&str>, control: impl FnOnce(&mut Self) -> R) -> (bool, R) {
        let c = self.kit.c;
        let style = self.row_style(Height::Row);
        let (role, ink, gap) = (self.kit.row().label, c.overlay_ink, self.kit.row().gap);
        self.boxed(style, |m| {
            m.row(gap, |m| {
                let used = m.edited_label(id, label, role, ink, edited);
                let control = m.boxed(Style { justify_content: JustifyContent::FLEX_END, flex_shrink: 0.0, ..row(c.button_gap) }, control);
                (used, control)
            })
        })
    }

    pub(crate) fn caption_edited(&mut self, id: Id, text: &str, edited: Option<&str>) -> bool {
        let c = self.kit.c;
        if edited.is_none() {
            self.caption(text);
            return false;
        }
        let style = Style { padding: taffy::Rect { left: length(c.menu_row_pad_x), right: length(c.menu_row_pad_x), top: length(c.menu_separator_pad_y), bottom: length(c.menu_item_gap) }, ..row(0.0) };
        self.boxed(style, |m| m.edited_label(id, text, c.group_font, c.group_ink, edited))
    }

    pub(crate) fn setting_row_sub<R>(&mut self, label: &str, sub: Option<&str>, height: Height, control: impl FnOnce(&mut Self) -> R) -> R {
        let ink = self.kit.c.overlay_ink;
        let style = self.row_style(height);
        let role = if height == Height::Form { TypeRole::Body } else { self.kit.row().label };
        self.boxed(style, |m| m.lines_labelled(label, role, ink, sub, control))
    }

    pub(crate) fn setting_row_with<L, R>(&mut self, id: Id, label: &str, part: bool, lead: impl FnOnce(&mut Self) -> L, control: impl FnOnce(&mut Self) -> R) -> (L, R) {
        let c = self.kit.c;
        let metrics = self.kit.row();
        let style = Style { min_size: Size { width: auto(), height: length(metrics.height) }, padding: pad(metrics.pad_x, 0.0), ..row(metrics.gap) };
        let (role, ink) = if part { (TypeRole::Body, c.quiet_ink) } else { (metrics.label, c.overlay_ink) };
        let at = self.keyed(id, style, Kind::Box);
        self.inside(at, |m| {
            let lead = lead(m);
            m.boxed(Style { min_size: Size { width: length(0.0), height: auto() }, ..grow(row(0.0)) }, |m| m.label(label, role, ink, false));
            let control = m.boxed(Style { justify_content: JustifyContent::FLEX_END, flex_shrink: 0.0, ..row(c.button_gap) }, control);
            (lead, control)
        })
    }

    pub(crate) fn row_style(&self, height: Height) -> Style {
        let metrics = self.kit.row();
        let (min, pad_y) = match height {
            Height::Row => (metrics.height, metrics.pad_y),
            Height::Tight => (metrics.tight, metrics.pad_y.min(self.kit.space(scene_style::SpaceRole::Xs))),
            Height::Form => (self.kit.c.export_row_min_height, self.kit.menu.pad_y),
        };
        Style { min_size: Size { width: auto(), height: length(min) }, padding: pad(metrics.pad_x, pad_y), justify_content: JustifyContent::CENTER, ..column(self.kit.menu.compact_pad) }
    }

    pub fn button(&mut self, kind: ButtonKind, size: ButtonSize, label: &str) -> Response {
        let id = self.auto_id();
        self.button_as(id, kind, size, None, label, true)
    }

    pub(crate) fn button_as(&mut self, id: Id, kind: ButtonKind, size: ButtonSize, icon: Option<Icon>, label: &str, enabled: bool) -> Response {
        self.button_held(id, kind, size, icon, label, Availability::held_if(!enabled, ""))
    }

    pub fn link(&mut self, id: Id, label: &str) -> Response {
        self.button_held(id, ButtonKind::Link, ButtonSize::Small, None, label, Availability::Open)
    }

    pub(crate) fn button_held(&mut self, id: Id, kind: ButtonKind, size: ButtonSize, icon: Option<Icon>, label: &str, availability: Availability<'_>) -> Response {
        let c = self.kit.c;
        let metrics = self.kit.button(size);
        let glyph = match size {
            ButtonSize::Regular => c.nav_action_glyph_size,
            ButtonSize::Small => self.kit.icon_button().glyph,
        };
        let open = availability.open();
        let style = centred(Style { size: Size { width: auto(), height: length(metrics.height) }, min_size: Size { width: length(metrics.height), height: auto() }, padding: pad(metrics.pad_x, 0.0), ..row(c.edit_button_gap) });
        let (response, ()) = self.hit(id, Look::Button(kind), sense(availability, Sense::click()), style, |m, response| {
            let ink = scene::button_ink(&c, kind, Live::from_response(response, !open).scene());
            if let Some(icon) = icon {
                m.icon(icon, glyph, if kind == ButtonKind::Secondary { c.quiet_ink } else { ink }, !open);
            }
            m.add(Style { min_size: Size { width: length(0.0), height: auto() }, ..Default::default() }, Kind::Text { text: label.to_owned(), role: c.button_font, ink, lines: Lines::One, dim: !open });
        });
        match kind {
            ButtonKind::Link => access::link(&response, label),
            _ => access::button(&response, label, availability),
        }
        if open { self.reveal_label(response) } else { self.held_tip(response, availability) }
    }

    pub(crate) fn play_button(&mut self, id: Id, icon: Icon, label: &str) -> Response {
        let c = self.kit.c;
        let size = c.simulator_play_size;
        let (response, ()) = self.hit(id, Look::Button(ButtonKind::Primary), Sense::click(), centred(fixed(size, size)), |m, response| {
            let ink = scene::button_ink(&c, ButtonKind::Primary, Live::from_response(response, false).scene());
            m.icon(icon, c.simulator_play_glyph_size, ink, false);
        });
        access::button(&response, label, Availability::Open);
        kit_ui::on_hover_tooltip(response, &self.kit, label, false)
    }

    pub fn pill(&mut self, id: Id, text: &str, label: &str, open: bool) -> Response {
        let c = self.kit.c;
        let style = centred(Style { size: Size { width: auto(), height: length(c.pill_height) }, flex_shrink: 0.0, padding: pad(c.pill_pad_x, 0.0), ..row(0.0) });
        let (response, ()) = self.hit(id, Look::Pill { open }, Sense::click(), style, |m, _| {
            m.crossfade(id.with("digits"), text, c.pill_font, c.overlay_quiet_ink);
        });
        access::button(&response, label, Availability::Open);
        response
    }

    pub fn icon_button(&mut self, id: Id, icon: Icon, label: &str, danger: bool, availability: Availability<'_>) -> Response {
        let size = self.kit.icon_button();
        self.icon_button_sized(id, icon, label, size, danger, availability)
    }

    pub(crate) fn status_icon(&mut self, id: Id, icon: Icon, label: &str) {
        let size = self.kit.icon_button();
        let sense = Sense::hover() | Sense::focusable_noninteractive();
        let (response, ()) = self.hit(id, Look::Bare, sense, centred(fixed(size.hit, size.hit)), |m, _| {
            m.icon(icon, size.glyph, m.kit.c.overlay_quiet_ink, false);
        });
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, label));
        kit_ui::reason_tip(response, &self.kit, label);
    }

    pub(crate) fn icon_button_cued(&mut self, id: Id, icon: Icon, label: &str, cue: Option<&str>) -> Response {
        let Some(cue) = cue else { return self.icon_button(id, icon, label, false, Availability::Open) };
        let size = self.kit.icon_button();
        let (response, ()) = self.hit(id, Look::Ghost { danger: false }, Sense::click(), centred(fixed(size.hit, size.hit)), |m, response| {
            let live = chrome_controls::scene::Live { hovered: response.hovered(), pressed: response.is_pointer_button_down_on(), ring: focus::ring(response), held: false, ..Default::default() };
            let ink = chrome_controls::scene::icon_ink(&m.kit.c, false, live);
            m.icon(icon, size.glyph, ink, false);
            let dot = m.kit.c.speed_dot_size;
            let corner = Style { position: Position::Absolute, inset: taffy::Rect { left: auto(), right: length(0.0), top: length(0.0), bottom: auto() }, size: sq(dot, dot), ..Default::default() };
            m.add(corner, Kind::Fill { role: m.kit.c.speed_dot_mark, radius: dot, opacity: 1.0 });
        });
        access::button(&response, label, Availability::Open);
        kit_ui::on_hover_tooltip(response, &self.kit, &format!("{label} · {cue}"), false)
    }

    pub(crate) fn icon_button_sized(&mut self, id: Id, icon: Icon, label: &str, size: chrome_controls::metrics::IconButton, danger: bool, availability: Availability<'_>) -> Response {
        let open = availability.open();
        let (response, ()) = self.hit(id, Look::Ghost { danger }, sense(availability, Sense::click()), centred(fixed(size.hit, size.hit)), |m, response| {
            let live = chrome_controls::scene::Live { hovered: response.hovered(), pressed: response.is_pointer_button_down_on(), ring: focus::ring(response), held: !open, ..Default::default() };
            let ink = chrome_controls::scene::icon_ink(&m.kit.c, danger, live);
            m.icon(icon, size.glyph, ink, !open);
        });
        access::button(&response, label, availability);
        let tip = availability.reason().filter(|why| !why.is_empty()).unwrap_or(label);
        kit_ui::on_hover_tooltip(response, &self.kit, tip, false)
    }

    pub(crate) fn colour_button(&mut self, id: Id, size: f32, colour: Option<scene_marks::Color>, label: &str) -> Response {
        let (response, ()) = self.hit(id, Look::Swatch { colour }, Sense::click(), fixed(size, size), |_, _| {});
        access::button(&response, label, Availability::Open);
        response
    }

    pub fn swatch(&mut self, sample: widget_core::tooltip::Swatch, size: f32, radius: f32) {
        self.add(fixed(size, size), Kind::Swatch { sample, radius });
    }

    pub fn samples(&mut self, colours: &[scene_marks::Color], height: f32) {
        self.add(Style { size: Size { width: auto(), height: length(height) }, ..Default::default() }, Kind::Samples { colours: colours.to_vec() });
    }

    pub fn heading(&mut self, title: &str, actions: PopoverHeadingActions<'_>) -> PopoverHeadingOutcome {
        self.heading_with(actions, |m| {
            let inset = taffy::Rect { left: length(m.kit.menu.pad_x), right: length(0.0), top: length(0.0), bottom: length(0.0) };
            m.boxed(grow(Style { padding: inset, ..row(0.0) }), |m| m.label(title, m.kit.c.heading_font, m.kit.c.overlay_ink, false));
        }).0
    }

    pub(crate) fn heading_with<R>(&mut self, actions: PopoverHeadingActions<'_>, title: impl FnOnce(&mut Self) -> R) -> (PopoverHeadingOutcome, R) {
        let c = self.kit.c;
        let mut out = PopoverHeadingOutcome::default();
        let base = self.auto_id();
        let inner = self.boxed(Style { size: Size { width: auto(), height: length(self.kit.menu.heading_height) }, ..row(c.menu_item_gap) }, |m| {
            let inner = title(m);
            if let Some(add) = actions.add {
                out.add = m.icon_button(base.with("add"), Icon::Plus, add, false, Availability::Open).clicked();
            }
            if let Some(export) = actions.export {
                out.export = m.icon_button(base.with("export"), Icon::Upload, export, false, Availability::Open).clicked();
            }
            if let Some(reset) = actions.reset {
                out.reset = m.icon_button(base.with("reset"), Icon::Undo, reset, false, Availability::Open).clicked();
            }
            if let Some(delete) = actions.delete {
                let response = m.icon_button(base.with("delete"), Icon::Trash, delete, true, Availability::Open);
                let wanted = Id::new(kit_ui::FOCUS_DELETE);
                if response.ctx.data(|data| data.get_temp::<bool>(wanted)).unwrap_or(false) {
                    if response.has_focus() {
                        response.ctx.data_mut(|data| data.remove::<bool>(wanted));
                    } else {
                        response.request_focus();
                    }
                }
                out.delete = response.clicked();
            }
            out.close = m.icon_button(base.with("close"), Icon::Close, actions.close, false, Availability::Open).clicked();
            inner
        });
        (out, inner)
    }

    pub fn field(&mut self, id: Id, text: &mut String, name: &str, placeholder: &str, icon: Option<Icon>) -> Response {
        self.field_with(id, text, name, placeholder, FieldExtras { icon, unit: None, refused: false })
    }

    pub(crate) fn field_with(&mut self, id: Id, text: &mut String, name: &str, placeholder: &str, extras: FieldExtras<'_>) -> Response {
        self.input(id, text, name, placeholder, extras, false)
    }

    pub(crate) fn title_field(&mut self, id: Id, text: &mut String, name: &str, placeholder: &str) -> Response {
        self.input(id, text, name, placeholder, FieldExtras::default(), true)
    }

    fn input(&mut self, id: Id, text: &mut String, name: &str, placeholder: &str, extras: FieldExtras<'_>, heading: bool) -> Response {
        let FieldExtras { icon, unit, refused } = extras;
        let c = self.kit.c;
        let metrics = self.kit.field();
        let hit = id.with("field");
        let style = Style { size: Size { width: auto(), height: length(metrics.height) }, min_size: Size { width: length(0.0), height: auto() }, padding: pad(metrics.pad_x, 0.0), flex_grow: 1.0, flex_shrink: 1.0, ..row(self.kit.menu.gap) };
        let look = if refused { Look::Refused } else if heading { Look::TitleField } else { Look::Field };
        let at = self.keyed(hit, style, Kind::Hit { id: hit, look, live: Live::default() });
        let band = (heading && !self.is_quiet()).then(|| self.interact(hit, Sense::CLICK).on_hover_cursor(egui::CursorIcon::Text));
        let font = self.kit.font(if heading { c.heading_font } else { c.field_font });
        let ink = self.kit.ink(c.overlay_ink);
        let slot = id.with("slot");
        let width = self.prev_rect(slot).map_or(0.0, |rect| rect.width());
        let edit = egui::TextEdit::singleline(text).id(id).frame(egui::Frame::NONE).font(font).text_color(ink).margin(egui::Margin::ZERO).vertical_align(egui::Align::Center).desired_width(width.max(0.0)).interactive(!self.is_quiet());
        let response = self.put_clipped(slot, edit);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, name));
        if band.as_ref().is_some_and(Response::clicked) {
            response.request_focus();
        }
        self.reveal(&response);
        self.set_live(at, Live { hovered: response.hovered() || band.is_some_and(|area| area.hovered()), focused: response.has_focus(), ..Live::default() });
        let empty = text.is_empty();
        let glyph = c.picker_icon_size;
        self.inside(at, |m| {
            if let Some(icon) = icon {
                m.icon(icon, glyph, c.overlay_quiet_ink, false);
            }
            let leaf = m.keyed(slot, grow(Style { size: Size { width: auto(), height: length(metrics.height) }, ..Default::default() }), Kind::Field { placeholder: placeholder.to_owned(), empty, heading });
            m.inside(leaf, |_| {});
            if heading {
                m.icon(Icon::Edit, glyph, c.overlay_quiet_ink, false);
            }
            if refused {
                m.icon(Icon::Alert, glyph, c.negative_ink, false);
            }
            if let Some(unit) = unit {
                m.text(unit, c.speed_unit_font, c.overlay_quiet_ink);
            }
        });
        response
    }

    pub fn search(&mut self, id: Id, text: &mut String, name: &str, placeholder: &str, hint: Option<app_state::keys::Chord>) -> Search {
        let look = Look::Search { holding: !text.is_empty() };
        self.search_control(id, text, name, placeholder, hint, look)
    }

    pub(crate) fn search_field(&mut self, id: Id, text: &mut String, name: &str) -> Search {
        self.search_control(id, text, name, name, None, Look::Field)
    }

    fn search_control(&mut self, id: Id, text: &mut String, name: &str, placeholder: &str, hint: Option<app_state::keys::Chord>, look: Look) -> Search {
        let c = self.kit.c;
        let hit = id.with("search");
        let holding = !text.is_empty();
        let style = Style { size: Size { width: auto(), height: length(c.catalogue_search_height) }, min_size: Size { width: length(0.0), height: auto() }, padding: pad(c.catalogue_search_pad_x, 0.0), flex_shrink: 0.0, ..row(c.catalogue_search_gap) };
        let at = self.keyed(hit, style, Kind::Hit { id: hit, look, live: Live::default() });
        let band = self.interact(hit, Sense::CLICK);
        let slot = id.with("slot");
        let width = self.prev_rect(slot).map_or(0.0, |rect| rect.width());
        let edit = egui::TextEdit::singleline(text).id(id).frame(egui::Frame::NONE).font(self.kit.font(c.field_font)).text_color(self.kit.ink(c.overlay_ink)).margin(egui::Margin::ZERO).vertical_align(egui::Align::Center).desired_width(width.max(0.0));
        let field = self.put_clipped(slot, edit);
        field.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, name));
        if let Some(hint) = hint {
            self.ctx().accesskit_node_builder(field.id, |node| node.set_keyboard_shortcut(hint.to_string()));
        }
        if band.clicked() {
            field.request_focus();
        }
        let focused = focus::ring(&field) || look == Look::Field && field.has_focus() && !text.is_empty();
        self.set_live(at, Live { hovered: band.hovered() || field.hovered(), pressed: band.is_pointer_button_down_on(), focused, ..Live::default() });
        let empty = text.is_empty();
        let mut cleared = false;
        self.hold_speech(|m| {
            m.inside(at, |m| {
                m.icon(Icon::Search, c.catalogue_search_icon_size, if field.has_focus() { c.shell_tint_ink } else { c.overlay_quiet_ink }, false);
                let leaf = m.keyed(slot, grow(Style { size: Size { width: auto(), height: length(c.catalogue_search_height) }, ..Default::default() }), Kind::Field { placeholder: placeholder.to_owned(), empty, heading: false });
                m.inside(leaf, |_| {});
                if holding {
                    let size = c.catalogue_clear_size;
                    let (clear, ()) = m.hit(id.with("clear"), Look::Bare, Sense::click(), centred(fixed(size, size)), |m, response| {
                        let ink = if response.hovered() || focus::ring(response) { c.overlay_ink } else { c.overlay_quiet_ink };
                        let at = m.add(Style { size: sq(size, size), ..centred(row(0.0)) }, Kind::Shape { fill: Some(c.row_selected_band), line: None, radius: f32::midpoint(size, 0.0), corners: scene_marks::Corners::ROUND });
                        m.inside(at, |m| m.icon(Icon::Close, c.catalogue_clear_glyph_size, ink, false));
                    });
                    access::button(&clear, CLEAR_SEARCH, Availability::Open);
                    cleared = clear.clicked();
                } else if let Some(hint) = hint {
                    m.keycaps(hint, chrome_controls::Density::Menu, &[]);
                }
            });
        });
        self.reveal(&field);
        if cleared {
            text.clear();
            field.request_focus();
        }
        Search { field, cleared }
    }

    pub(crate) fn title_toggle(&mut self, id: Id, label: &str, text: &str, open: bool, style: Style) -> Response {
        let c = self.kit.c;
        let glyph = self.kit.icon_button().glyph;
        let (response, ()) = self.hit(id, Look::Ghost { danger: false }, Sense::click(), style, |m, _| {
            m.text(text, TypeRole::BodyStrong, c.overlay_ink);
            m.icon(if open { Icon::ChevronUp } else { Icon::ChevronDown }, glyph, c.overlay_quiet_ink, false);
        });
        self.light(id, open);
        access::disclosure(&response, label, open);
        response
    }

    pub fn focus_ring(&mut self, response: &Response, radius: f32) {
        if focus::ring(response) {
            let inset = taffy::Rect { left: length(0.0), right: length(0.0), top: length(0.0), bottom: length(0.0) };
            self.add(Style { position: Position::Absolute, inset, ..Default::default() }, Kind::Focus { radius });
        }
    }

    pub(crate) fn icon_toggle(&mut self, id: Id, icon: Icon, label: &str, pressed: bool, availability: Availability<'_>) -> Response {
        let c = self.kit.c;
        let size = self.kit.icon_button();
        let open = availability.open();
        let (response, ()) = self.hit(id, Look::Nav { current: pressed }, sense(availability, Sense::click()), centred(fixed(size.hit, size.hit)), |m, response| {
            let ink = if open && (pressed || response.hovered() || focus::ring(response)) { c.overlay_ink } else { c.overlay_quiet_ink };
            m.icon(icon, size.glyph, ink, !open);
        });
        access::pressed(&response, label, pressed, availability);
        let tip = availability.reason().filter(|why| !why.is_empty()).unwrap_or(label);
        kit_ui::on_hover_tooltip(response, &self.kit, tip, false)
    }

    pub(crate) fn quiet_trigger(&mut self, id: Id, label: &str, shown: &str, role: TypeRole, open: bool, availability: Availability<'_>) -> Response {
        let c = self.kit.c;
        let button = self.kit.button(ButtonSize::Small);
        let glyph = self.kit.icon_button().glyph;
        let style = Style { size: Size { width: auto(), height: length(button.height) }, padding: pad(button.pad_x, 0.0), ..row(c.menu_item_gap) };
        let (trigger, ()) = self.hit(id, Look::Button(ButtonKind::Quiet), sense(availability, Sense::click()), style, |m, _| {
            m.text(shown, role, c.overlay_ink);
            m.icon(Icon::ChevronDown, glyph, c.overlay_quiet_ink, !availability.open());
        });
        self.light(id, open);
        access::combo(&trigger, label, shown, open, availability);
        trigger
    }

    pub(crate) fn disclosure_button(&mut self, id: Id, label: &str, open: bool) -> Response {
        let c = self.kit.c;
        let button = self.kit.button(ButtonSize::Small);
        let glyph = self.kit.icon_button().glyph;
        let style = centred(Style { size: Size { width: auto(), height: length(button.height) }, padding: pad(button.pad_x, 0.0), ..row(c.edit_button_gap) });
        let (response, ()) = self.hit(id, Look::Button(ButtonKind::Quiet), Sense::click(), style, |m, response| {
            let ink = scene::button_ink(&c, ButtonKind::Quiet, Live::from_response(response, false).scene());
            m.text(label, c.button_font, ink);
            m.icon(if open { Icon::ChevronUp } else { Icon::ChevronDown }, glyph, ink, false);
        });
        access::disclosure(&response, label, open);
        response
    }

    pub(crate) fn underline_tab(&mut self, id: Id, label: &str, current: bool, height: f32) -> Response {
        let c = self.kit.c;
        let radius = self.kit.tokens.radius.get(c.chip_radius);
        let (response, ()) = self.hit(id, Look::Bare, Sense::click(), Style { size: Size { width: auto(), height: length(height) }, ..centred(row(0.0)) }, |m, response| {
            m.text(label, if current { TypeRole::BodyStrong } else { TypeRole::Body }, if current { c.overlay_ink } else { c.quiet_ink });
            m.focus_ring(response, radius);
        });
        access::tab(&response, label, current);
        response
    }

    pub(crate) fn nav_row(&mut self, id: Id, current: bool, availability: Availability<'_>, style: Style, f: impl FnOnce(&mut Self)) -> Response {
        let (response, ()) = self.hit(id, Look::NavItem { current }, sense(availability, Sense::click()), style, |m, _| f(m));
        response
    }

    pub fn grip(&mut self, id: Id, label: &str, availability: Availability<'_>) -> Response {
        let spacing = self.kit.menu;
        let c = self.kit.c;
        let size = self.kit.icon_button();
        let (response, ()) = self.hit(id, Look::Ghost { danger: false }, sense(availability, Sense::click_and_drag()), centred(fixed(size.hit, size.hit)), |m, response| {
            let ink = if response.hovered() || focus::ring(response) { c.overlay_ink } else { c.overlay_quiet_ink };
            m.icon(Icon::Grip, spacing.icon, ink, !availability.open());
        });
        access::button(&response, label, availability);
        response
    }

    pub(crate) fn field_face(&mut self, id: Id, lit: bool, style: Style, f: impl FnOnce(&mut Self)) -> Response {
        let (response, ()) = self.hit(id, Look::Field, Sense::click(), style, |m, _| f(m));
        self.light(id, lit);
        response
    }

    pub fn ink_of(&self, role: ColourRole) -> egui::Color32 {
        self.kit.ink(role)
    }
}
