use egui::{Id, Response};
use naval_setup::catalogue::{Line, Named};
use naval_setup::wording::{self, Span};
use scene_style::{ColourRole, SpaceRole, TypeRole};
use taffy::prelude::*;
use widget_core::Art;

use crate::components::{self as kit_ui, Availability};
use crate::menu::build::{Marks, Steps};
use crate::menu::{Kind as Mark, Menu, build};

pub fn card<R>(m: &mut Menu<'_>, add: impl FnOnce(&mut Menu<'_>) -> R) -> R {
    crate::settings_page::group(m, add)
}

pub fn head(m: &mut Menu<'_>, title: &str, actions: impl FnOnce(&mut Menu<'_>)) {
    let c = m.kit.c;
    let style = Style { size: taffy::Size { width: auto(), height: length(c.simulator_head_height) }, padding: build::pad(c.settings_row_pad_x, 0.0), ..build::row(c.button_gap) };
    m.boxed(style, |m| {
        m.label(title, c.heading_font, c.overlay_ink, false);
        actions(m);
    });
}

pub fn padded<R>(m: &mut Menu<'_>, add: impl FnOnce(&mut Menu<'_>) -> R) -> R {
    let c = m.kit.c;
    m.boxed(Style { padding: build::pad(c.settings_row_pad_x, c.simulator_gap), ..build::column(c.simulator_gap) }, add)
}

pub fn line<R>(m: &mut Menu<'_>, first: bool, label: &str, control: impl FnOnce(&mut Menu<'_>) -> R) -> R {
    if !first {
        crate::settings_page::hairline(m, true);
    }
    m.setting_row(label, build::Height::Row, control)
}

pub fn noted_line<R>(m: &mut Menu<'_>, first: bool, label: &str, note: &str, control: impl FnOnce(&mut Menu<'_>) -> R) -> R {
    if !first {
        crate::settings_page::hairline(m, true);
    }
    let c = m.kit.c;
    let metrics = m.kit.row();
    let style = Style { min_size: taffy::Size { width: auto(), height: length(metrics.height) }, padding: build::pad(metrics.pad_x, metrics.pad_y), ..build::row(metrics.gap) };
    m.boxed(style, |m| {
        m.boxed(build::grow(build::column(m.kit.menu.compact_pad)), |m| {
            m.label(label, metrics.label, c.overlay_ink, false);
            if !note.is_empty() {
                m.lines(note, TypeRole::Label, c.overlay_quiet_ink, wording::SHORT_NOTE);
            }
        });
        m.boxed(Style { flex_shrink: 0.0, ..build::row(c.button_gap) }, control)
    })
}

pub fn caption(m: &mut Menu<'_>, text: &str) {
    let c = m.kit.c;
    m.boxed(Style { padding: build::pad(c.settings_row_pad_x, m.kit.space(SpaceRole::Sm)), ..build::row(0.0) }, |m| m.group(text));
}

pub fn rail(m: &Menu<'_>) -> f32 {
    m.kit.frame.rail_width + m.kit.frame.rail_gap
}

pub fn columns(m: &mut Menu<'_>, add: impl FnOnce(&mut Menu<'_>)) {
    let gap = (m.kit.c.simulator_gap - rail(m)).max(0.0);
    m.boxed(Style { align_items: AlignItems::FLEX_START, ..build::row(gap) }, add);
}

pub fn railed_column<R>(m: &mut Menu<'_>, id: Id, width: f32, height: f32, add: impl FnOnce(&mut Menu<'_>) -> R) -> R {
    let outer = width + rail(m);
    m.boxed(Style { size: taffy::Size { width: length(outer), height: length(height) }, flex_shrink: 0.0, ..build::column(0.0) }, |m| railed(m, id, height, add))
}

pub fn quiet(m: &mut Menu<'_>, text: &str) {
    let ink = m.kit.c.quiet_ink;
    m.text(text, TypeRole::Label, ink);
}

pub fn quiet_label(m: &mut Menu<'_>, text: &str) {
    let ink = m.kit.c.quiet_ink;
    m.label(text, TypeRole::Label, ink, false);
}

pub fn empty(m: &mut Menu<'_>, text: &str) {
    padded(m, |m| m.note(text));
}

pub fn spinner(m: &mut Menu<'_>) {
    let size = m.kit.menu.icon;
    let reduced = m.kit.reduced;
    m.add(build::fixed(size, size), Mark::Spinner { reduced });
}

pub fn dropped(m: &mut Menu<'_>, id: Id, trigger: &Response, label: &str, add: impl FnOnce(&mut Menu<'_>)) {
    let ctx = m.ctx();
    if trigger.clicked() {
        kit_ui::popover_toggle(&ctx, id, Some(trigger.id));
    }
    if !kit_ui::popover_is_open(&ctx, id) {
        return;
    }
    let c = m.kit.c;
    let config = kit_ui::PopoverConfig::new(id, kit_ui::AnchorRect::of(trigger.rect), label).align(kit_ui::PopoverAlign::End).width(c.simulator_side_width).opener(kit_ui::popover_opener(&ctx, id));
    let out = crate::menu::popover(&ctx, &m.kit, config, |m| m.column(m.kit.c.menu_item_gap, add));
    m.scope.child(&ctx, &out);
    if out.closed {
        kit_ui::popover_close(&ctx, id, true);
    }
}

fn two_places(value: f64) -> f64 {
    (value * wording::PERCENT.high).round() / wording::PERCENT.high
}

pub fn stepper(m: &mut Menu<'_>, id: Id, label: &str, value: f64, span: Span, unit: &str) -> Option<f64> {
    let before = two_places(value);
    let mut shown = before;
    let steps = Steps { low: span.low, high: span.high.max(before), step: span.step, text: &wording::typed };
    m.stepper(id, &mut shown, &steps, label, unit, Availability::Open);
    ((shown - before).abs() > f64::EPSILON).then_some(shown)
}

pub fn slider(m: &mut Menu<'_>, id: Id, label: &str, value: f64, span: Span, unit: &str) -> Option<f64> {
    let before = value;
    let mut shown = value;
    let steps = Steps { low: span.low, high: span.high.max(before), step: span.step, text: &wording::typed };
    m.range_typed(id, &mut shown, &steps, label, unit, Availability::Open);
    ((shown - before).abs() > f64::EPSILON).then_some(shown)
}

pub fn percent(m: &mut Menu<'_>, id: Id, label: &str, value: i64) -> Option<i64> {
    slider(m, id, label, wording::shares(value).round(), wording::PERCENT, "%").map(wording::of_shares)
}

pub fn select<T: PartialEq + Clone>(m: &mut Menu<'_>, id: Id, label: &str, current: &T, options: &[(T, String)]) -> Option<T> {
    let width = m.kit.c.simulator_select_width;
    let find = options.len() > wording::EASILY_READ + wording::EASILY_READ;
    m.select_marked(id, label, current, options, width, &Marks { find: find.then_some("Search"), ..Marks::default() })
}

pub fn art(handle: Option<&str>, name: &str) -> Option<Art> {
    handle.map(|handle| Art::new(handle, name))
}

pub fn picture(m: &mut Menu<'_>, handle: Option<&str>, name: &str, width: f32, height: f32) {
    match art(handle, name) {
        Some(art) => m.inline_art(art, width, height),
        None => {
            m.add(build::fixed(width, height), Mark::Box);
        }
    }
}

pub fn meter(m: &mut Menu<'_>, share: f64, role: ColourRole) {
    let c = m.kit.c;
    let height = c.simulator_meter_height;
    let radius = f32::midpoint(height, 0.0);
    let track = m.add(Style { size: taffy::Size { width: auto(), height: length(height) }, flex_shrink: 0.0, ..Default::default() }, Mark::Fill { role: c.shell_track, radius, opacity: 1.0 });
    m.inside(track, |m| {
        if share > 0.0 {
            m.add(Style { size: taffy::Size { width: taffy::prelude::percent(share.clamp(0.0, 1.0) as f32), height: length(height) }, ..Default::default() }, Mark::Fill { role, radius, opacity: 1.0 });
        }
    });
}

fn railed<R>(m: &mut Menu<'_>, id: Id, height: f32, add: impl FnOnce(&mut Menu<'_>) -> R) -> R {
    let rail = rail(m);
    m.scroll(id, height, |m| m.boxed(Style { padding: taffy::Rect { left: length(0.0), right: length(rail), top: length(0.0), bottom: length(0.0) }, ..build::column(0.0) }, add))
}

pub fn effects(m: &mut Menu<'_>, lines: &[Line], most: usize) {
    let c = m.kit.c;
    for held in lines.iter().take(most) {
        m.row(m.kit.space(SpaceRole::Sm), |m| {
            m.label(&held.label, TypeRole::Label, c.quiet_ink, false);
            let ink = match held.good {
                Some(true) => c.positive_ink,
                Some(false) => c.negative_ink,
                None => c.overlay_ink,
            };
            m.text(&held.value, TypeRole::LabelFigure, ink);
        });
    }
    if lines.len() > most {
        quiet(m, &format!("And {} more", lines.len() - most));
    }
}

pub fn told(item: &Named) -> String {
    item.detail.iter().map(|line| format!("{} {}", line.label, line.value)).collect::<Vec<_>>().join("\n")
}

pub fn searched(m: &mut Menu<'_>, id: Id, label: &str) -> String {
    let ctx = m.ctx();
    let mut text = ctx.data(|data| data.get_temp::<String>(id)).unwrap_or_default();
    let found = m.search(id.with("field"), &mut text, label, label, None);
    if found.cleared {
        text.clear();
    }
    ctx.data_mut(|data| data.insert_temp(id, text.clone()));
    text.trim().to_lowercase()
}

pub fn side_mark(m: &Menu<'_>, side: usize) -> ColourRole {
    if side == 0 { m.kit.c.simulator_own_mark } else { m.kit.c.simulator_rival_mark }
}

pub fn stacked(m: &mut Menu<'_>, shares: &[(f64, ColourRole)], height: f32) {
    let radius = f32::midpoint(height, 0.0);
    let gap = m.kit.hairline();
    m.boxed(Style { size: taffy::Size { width: auto(), height: length(height) }, ..build::row(gap) }, |m| {
        for &(share, role) in shares.iter().filter(|(share, _)| *share > 0.0) {
            m.add(Style { flex_grow: share as f32, flex_basis: length(0.0), size: taffy::Size { width: auto(), height: length(height) }, ..Default::default() }, Mark::Fill { role, radius, opacity: 1.0 });
        }
    });
}

pub fn cell(m: &mut Menu<'_>, width: f32, text: &str, role: TypeRole, ink: ColourRole) {
    m.boxed(Style { size: taffy::Size { width: length(width), height: auto() }, justify_content: JustifyContent::FLEX_END, flex_shrink: 0.0, ..build::row(0.0) }, |m| m.text(text, role, ink));
}
