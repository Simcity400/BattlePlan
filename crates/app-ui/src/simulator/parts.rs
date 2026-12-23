use egui::{Id, Response};
use naval_setup::catalogue::{Line, Named};
use naval_setup::wording::{self, Span};
use scene_style::{ColourRole, SpaceRole, TypeRole};
use taffy::prelude::*;
use widget_core::Art;

use crate::components::{self as kit_ui, Availability};
use crate::icons::Icon;
use crate::menu::build::{Marks, Steps};
use crate::menu::{Kind as Mark, Look, Menu, build};

pub fn card<R>(m: &mut Menu<'_>, add: impl FnOnce(&mut Menu<'_>) -> R) -> R {
    crate::settings_page::group(m, add)
}

pub fn widget<R>(m: &mut Menu<'_>, icon: Icon, title: &str, actions: impl FnOnce(&mut Menu<'_>), body: impl FnOnce(&mut Menu<'_>) -> R) -> R {
    let c = m.kit.c;
    card(m, |m| {
        let style = Style { size: taffy::Size { width: auto(), height: length(c.simulator_head_height) }, padding: build::pad(c.settings_row_pad_x, 0.0), flex_shrink: 0.0, ..build::row(c.button_gap) };
        m.boxed(style, |m| {
            m.icon(icon, m.kit.menu.icon, c.quiet_ink, false);
            m.label(title, c.heading_font, c.overlay_ink, false);
            actions(m);
        });
        crate::settings_page::hairline(m, true);
        body(m)
    })
}

pub fn pair(m: &mut Menu<'_>, wide: bool, mut add: impl FnMut(&mut Menu<'_>, bool)) {
    let gap = m.kit.c.simulator_gap;
    if !wide {
        add(m, false);
        m.space(gap);
        add(m, true);
        return;
    }
    m.boxed(Style { align_items: AlignItems::FLEX_START, ..build::row(gap) }, |m| {
        for right in [false, true] {
            m.boxed(build::grow(build::column(0.0)), |m| add(m, right));
        }
    });
}

pub fn waiting(m: &mut Menu<'_>, working: bool, text: &str, height: f32) {
    let style = Style { align_items: AlignItems::CENTER, justify_content: JustifyContent::CENTER, size: taffy::Size { width: auto(), height: length(height) }, ..build::column(m.kit.space(SpaceRole::Md)) };
    m.boxed(style, |m| {
        if working {
            spinner(m);
        }
        quiet(m, text);
    });
}

pub fn dot(m: &mut Menu<'_>, side: usize) {
    let size = m.kit.c.simulator_dot_size;
    let role = side_mark(m, side);
    m.add(Style { flex_shrink: 0.0, ..build::fixed(size, size) }, Mark::Fill { role, radius: size, opacity: 1.0 });
}

pub fn versus(m: &mut Menu<'_>, names: &[String; 2]) {
    let c = m.kit.c;
    m.boxed(Style { padding: build::pad(c.settings_row_pad_x, m.kit.space(SpaceRole::Md)), ..build::row(m.kit.space(SpaceRole::Sm)) }, |m| {
        dot(m, 0);
        m.label(&names[0], TypeRole::LabelStrong, c.overlay_ink, false);
        m.filler();
        m.boxed(Style { justify_content: JustifyContent::FLEX_END, min_size: taffy::Size { width: length(0.0), height: auto() }, ..build::row(0.0) }, |m| m.text(&names[1], TypeRole::LabelStrong, c.overlay_ink));
        dot(m, 1);
    });
}

pub fn reaching(m: &mut Menu<'_>, share: f64, role: ColourRole, leftward: bool) {
    let c = m.kit.c;
    let height = c.simulator_roster_bar_height;
    let radius = m.kit.tokens.radius.get(scene_style::RadiusRole::Mark);
    let track = m.add(Style { size: taffy::Size { width: auto(), height: length(height) }, justify_content: if leftward { JustifyContent::FLEX_END } else { JustifyContent::FLEX_START }, ..build::row(0.0) }, Mark::Fill { role: c.shell_track, radius, opacity: 1.0 });
    m.inside(track, |m| {
        if share > 0.0 {
            m.add(Style { size: taffy::Size { width: taffy::prelude::percent(share.clamp(0.0, 1.0) as f32), height: length(height) }, ..Default::default() }, Mark::Fill { role, radius, opacity: 1.0 });
        }
    });
}

pub fn columns_of(width: f32, least: f32, gap: f32) -> usize {
    (((width + gap) / (least + gap)).floor() as usize).max(1)
}

pub fn grid<T>(m: &mut Menu<'_>, width: f32, least: f32, items: impl IntoIterator<Item = T>, mut each: impl FnMut(&mut Menu<'_>, T)) {
    let c = m.kit.c;
    let gap = c.simulator_gap;
    let room = (width - c.settings_row_pad_x - c.settings_row_pad_x).max(0.0);
    let columns = columns_of(room, least, gap);
    let cell = ((room - gap * columns.saturating_sub(1) as f32) / columns as f32).floor();
    let style = Style { flex_wrap: FlexWrap::Wrap, align_items: AlignItems::STRETCH, gap: build::sq_gap(gap), padding: build::pad(c.settings_row_pad_x, gap), ..build::row(gap) };
    m.boxed(style, |m| {
        for item in items {
            m.boxed(Style { size: taffy::Size { width: length(cell), height: auto() }, flex_shrink: 0.0, ..build::column(0.0) }, |m| each(m, item));
        }
    });
}

pub fn choice(m: &mut Menu<'_>, id: Id, item: &Named, icon: Icon, on: bool) -> Option<bool> {
    let c = m.kit.c;
    let told = told(item);
    let style = Style { min_size: taffy::Size { width: auto(), height: length(c.simulator_choice_height) }, padding: build::pad(m.kit.space(SpaceRole::Md), m.kit.space(SpaceRole::Sm)), ..build::grow(build::row(c.simulator_scrub_pad)) };
    let (response, ()) = m.hit(id, Look::Card { selected: on }, egui::Sense::click(), style, |m, _| {
        tile(m, art(item.icon.as_deref(), &item.name), icon);
        m.boxed(build::grow(build::column(0.0)), |m| {
            m.label(&item.name, if on { TypeRole::BodyStrong } else { TypeRole::Body }, c.overlay_ink, false);
            if !told.is_empty() {
                quiet_label(m, &told.replace('\n', " · "));
            }
        });
        let size = m.kit.menu.icon;
        if on {
            m.icon(Icon::Check, size, c.guide_line, false);
        }
    });
    chrome_controls::access::pressed(&response, &item.name, on, Availability::Open);
    let clicked = response.clicked();
    if !told.is_empty() {
        kit_ui::on_hover_tooltip(response, &m.kit, &told, false);
    }
    clicked.then_some(!on)
}

pub fn check(m: &mut Menu<'_>, id: Id, label: &str, on: bool) -> Option<bool> {
    let c = m.kit.c;
    let style = Style { min_size: taffy::Size { width: auto(), height: length(c.simulator_check_height) }, padding: build::pad(c.simulator_scrub_pad, 0.0), ..build::grow(build::row(m.kit.menu.gap)) };
    let (response, ()) = m.hit(id, Look::Card { selected: on }, egui::Sense::click(), style, |m, _| {
        m.label(label, if on { TypeRole::BodyStrong } else { TypeRole::Body }, if on { c.overlay_ink } else { c.quiet_ink }, false);
        if on {
            m.icon(Icon::Check, m.kit.menu.icon, c.guide_line, false);
        }
    });
    chrome_controls::access::pressed(&response, label, on, Availability::Open);
    response.clicked().then_some(!on)
}

pub fn nothing(m: &mut Menu<'_>, icon: Icon, title: &str, text: &str, height: f32, action: impl FnOnce(&mut Menu<'_>)) {
    let c = m.kit.c;
    let style = Style { align_items: AlignItems::CENTER, justify_content: JustifyContent::CENTER, size: taffy::Size { width: auto(), height: length(height) }, ..build::column(m.kit.space(SpaceRole::Lg)) };
    m.boxed(style, |m| {
        m.icon(icon, c.simulator_empty_icon_size, c.quiet_ink, false);
        m.text(title, c.heading_font, c.overlay_ink);
        m.text(text, TypeRole::Body, c.quiet_ink);
        action(m);
    });
}

pub fn field<R>(m: &mut Menu<'_>, label: &str, add: impl FnOnce(&mut Menu<'_>) -> R) -> R {
    let gap = m.kit.space(SpaceRole::Xs);
    m.boxed(Style { flex_shrink: 0.0, ..build::column(gap) }, |m| {
        quiet(m, label);
        add(m)
    })
}

pub fn wrapped<R>(m: &mut Menu<'_>, gap: f32, add: impl FnOnce(&mut Menu<'_>) -> R) -> R {
    let between = m.kit.space(SpaceRole::Md);
    m.boxed(Style { flex_wrap: FlexWrap::Wrap, gap: taffy::Size { width: length(gap), height: length(between) }, ..build::row(gap) }, add)
}

pub fn tile(m: &mut Menu<'_>, art: Option<Art>, icon: Icon) {
    let c = m.kit.c;
    let radius = m.kit.tokens.radius.get(c.chip_radius);
    let (width, height, inset) = (c.simulator_tile_width, c.simulator_tile_height, c.simulator_tile_inset);
    let at = m.add(build::centred(Style { flex_shrink: 0.0, ..build::fixed(width, height) }), Mark::Fill { role: c.tab_track_band, radius, opacity: 1.0 });
    m.inside(at, |m| match art {
        Some(art) => m.inline_art(art, width - inset - inset, height - inset - inset),
        None => m.icon(icon, m.kit.menu.icon, c.quiet_ink, false),
    });
}

pub fn key(m: &mut Menu<'_>, series: u8) {
    let size = m.kit.c.simulator_key_size;
    m.swatch(paint(series).into(), size, m.kit.tokens.radius.get(scene_style::RadiusRole::Mark));
}

pub const fn paint(series: u8) -> widget_core::model::Paint {
    widget_core::model::Paint::Series(series)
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

pub(crate) fn noted_line<R>(m: &mut Menu<'_>, first: bool, label: &str, note: &str, control: impl FnOnce(&mut Menu<'_>) -> R) -> R {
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

pub fn section(m: &mut Menu<'_>, title: &str, note: &str) {
    let c = m.kit.c;
    let style = Style { padding: taffy::Rect { left: length(c.settings_row_pad_x), right: length(c.settings_row_pad_x), top: length(m.kit.space(SpaceRole::Lg)), bottom: length(0.0) }, ..build::row(m.kit.menu.gap) };
    m.boxed(style, |m| {
        m.text(title, TypeRole::BodyStrong, c.overlay_ink);
        quiet(m, note);
    });
}

pub(crate) fn effect_grid(m: &mut Menu<'_>, lines: &[Line], width: f32) {
    let least = m.kit.c.simulator_stat_min_width;
    grid(m, width, least, lines, |m, held| effects(m, std::slice::from_ref(held), 1));
}

pub(crate) fn pictured_line<R>(m: &mut Menu<'_>, first: bool, (art, icon): (Option<Art>, Icon), label: &str, note: &str, control: impl FnOnce(&mut Menu<'_>) -> R) -> R {
    if !first {
        crate::settings_page::hairline(m, true);
    }
    let c = m.kit.c;
    let style = Style { min_size: taffy::Size { width: auto(), height: length(c.simulator_choice_height) }, padding: build::pad(c.settings_row_pad_x, 0.0), ..build::row(c.simulator_scrub_pad) };
    m.boxed(style, |m| {
        tile(m, art, icon);
        m.boxed(build::grow(build::column(0.0)), |m| {
            m.label(label, TypeRole::BodyStrong, c.overlay_ink, false);
            if !note.is_empty() {
                quiet_label(m, note);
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
    let gap = m.kit.space(SpaceRole::Xs);
    m.boxed(Style { align_items: AlignItems::FLEX_START, ..build::row(gap) }, add);
}

pub fn between(m: &Menu<'_>) -> f32 {
    rail(m) + m.kit.space(SpaceRole::Xs)
}

pub fn segments(m: &mut Menu<'_>, id: Id, segments: &build::Segments<'_>) -> Option<usize> {
    let height = m.kit.button(kit_ui::Size::Small).height;
    m.boxed(Style { size: taffy::Size { width: auto(), height: length(height) }, justify_content: JustifyContent::CENTER, flex_shrink: 0.0, ..build::column(0.0) }, |m| m.segments(id, segments))
}

pub(crate) fn railed_column<R>(m: &mut Menu<'_>, id: Id, width: f32, height: f32, add: impl FnOnce(&mut Menu<'_>) -> R) -> R {
    let outer = width + rail(m);
    m.boxed(Style { size: taffy::Size { width: length(outer), height: length(height) }, flex_shrink: 0.0, ..build::column(0.0) }, |m| railed(m, id, height, add))
}

pub fn quiet(m: &mut Menu<'_>, text: &str) {
    let ink = m.kit.c.quiet_ink;
    m.text(text, TypeRole::Label, ink);
}

pub(crate) fn quiet_label(m: &mut Menu<'_>, text: &str) {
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

pub fn dropped(m: &mut Menu<'_>, id: Id, trigger: &Response, (label, width): (&str, f32), add: impl FnOnce(&mut Menu<'_>)) {
    let ctx = m.ctx();
    if trigger.clicked() {
        kit_ui::popover_toggle(&ctx, id, Some(trigger.id));
    }
    if !kit_ui::popover_is_open(&ctx, id) {
        return;
    }
    let config = kit_ui::PopoverConfig::new(id, kit_ui::AnchorRect::of(trigger.rect), label).align(kit_ui::PopoverAlign::End).width(width).opener(kit_ui::popover_opener(&ctx, id));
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

pub fn stepped(m: &mut Menu<'_>, id: Id, name: &str, label: &str, value: f64, span: Span) -> Option<f64> {
    field(m, name, |m| m.row(m.kit.menu.gap, |m| stepper(m, id, label, value, span, "")))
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
    let mut out: Vec<(&str, Vec<&str>)> = Vec::new();
    for line in &item.detail {
        match out.last_mut() {
            Some((label, values)) if *label == line.label => values.push(&line.value),
            _ => out.push((&line.label, vec![&line.value])),
        }
    }
    out.into_iter().map(|(label, values)| format!("{label} {}", values.join(", "))).collect::<Vec<_>>().join("\n")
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

pub(crate) fn side_mark(m: &Menu<'_>, side: usize) -> ColourRole {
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
