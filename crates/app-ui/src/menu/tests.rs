use std::sync::Arc;

use egui::Id;
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};

use super::layout::{Bounds, Text};
use super::*;
use crate::components::{AnchorRect, Kit, MenuItem, PopoverConfig, menu_keys};

struct Mono;

impl TextMeasure for Mono {
    fn shape(&self, text: &str, style: &scene_style::TypeStyle, max_width: Option<f32>) -> scene_marks::ShapedText {
        let width = text.chars().count() as f32 * style.size * 0.5;
        scene_marks::ShapedText { width: max_width.map_or(width, |most| width.min(most)), ascent: style.size * 0.8, descent: style.size * 0.2, ..Default::default() }
    }
}

fn kit() -> Kit {
    let scale = Scale::new(1.0).expect("a unit scale");
    Kit::new(&Tokens::resolve(Theme::built_in(Mode::Dark), scale), &FamilyStyles::at(scale), true).compact()
}

fn ctx() -> egui::Context {
    let ctx = egui::Context::default();
    measure_with(&ctx, Arc::new(Mono));
    ctx
}

fn input(time: f64, events: Vec<egui::Event>) -> egui::RawInput {
    egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0))), time: Some(time), events, ..Default::default() }
}

fn key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
}

const LABELS: [&str; 4] = ["First", "Second", "A Much Longer Third Entry", "Fourth"];

fn ids() -> Vec<Id> {
    (0..LABELS.len()).map(|at| Id::new(("test item", at))).collect()
}

fn show(ctx: &egui::Context, kit: &Kit, events: Vec<egui::Event>, time: f64, open: bool) -> (Vec<Sheet>, Vec<usize>) {
    let mut clicked = Vec::new();
    let mut out = ctx.run_ui(input(time, events), |ui| {
        let opener = ui.interact(egui::Rect::from_min_size(egui::pos2(40.0, 40.0), egui::vec2(80.0, 24.0)), Id::new("test opener"), egui::Sense::click());
        if open {
            let config = PopoverConfig::new(Id::new("test menu"), AnchorRect::of(opener.rect), "Test Menu").opener(Some(opener.id));
            let _ = popover(ui.ctx(), kit, config, |m| {
                for (at, label) in LABELS.iter().enumerate() {
                    if at == 2 {
                        m.separator();
                    }
                    if m.item_as(ids()[at], &MenuItem::new(label).checked(at == 1)).clicked() {
                        clicked.push(at);
                    }
                }
                menu_keys(&m.ctx(), &ids());
            });
        }
    });
    out.textures_delta.clear();
    (sheets(ctx), clicked)
}

#[test]
fn the_colour_picker_nudges_the_typed_colour_after_a_hex_edit() {
    let (ctx, kit) = (ctx(), kit());
    let picker = Id::new("colour picker");
    let mut colour = scene_style::Colour::opaque(scene_style::Srgb8::new(200, 30, 10));
    let mut step = |time, events| {
        let mut output = ctx.run_ui(input(time, events), |ui| {
            let anchor = AnchorRect::of(egui::Rect::from_min_size(egui::pos2(32.0, 32.0), egui::vec2(80.0, 24.0)));
            let config = PopoverConfig::new(picker, anchor, "Colour").width(kit.c.country_menu_width);
            popover(ui.ctx(), &kit, config, |m| {
                if let Some(edited) = crate::theme_editor::colour_picker(m, picker, Some(colour)) {
                    colour = edited;
                }
            });
        });
        output.textures_delta.clear();
        colour.srgb
    };
    step(0.0, Vec::new());
    step(0.1, Vec::new());
    ctx.memory_mut(|memory| memory.request_focus(picker.with("hex")));
    step(0.2, vec![key(egui::Key::A, egui::Modifiers::COMMAND), egui::Event::Text("#00FF00".into())]);
    assert_eq!(step(0.3, vec![key(egui::Key::Enter, egui::Modifiers::NONE)]), scene_style::Srgb8::new(0, 255, 0));
    ctx.memory_mut(|memory| memory.request_focus(picker.with("hue")));
    step(0.4, Vec::new());
    let nudged = step(0.5, vec![key(egui::Key::ArrowRight, egui::Modifiers::NONE)]);
    assert!(nudged.g == 255 && nudged.b > 0 && nudged.r == 0, "the hue should advance from green, got {nudged:?}");
}

#[test]
fn a_menu_fits_its_widest_row_and_stacks_rows_in_order_without_overlap() {
    let (ctx, kit) = (ctx(), kit());
    show(&ctx, &kit, Vec::new(), 0.0, true);
    let (shown, _) = show(&ctx, &kit, Vec::new(), 0.1, true);
    let sheet = shown.first().expect("the open menu is drawn as one sheet");
    let rows: Vec<_> = ids().into_iter().map(|id| sheet.laid.get(id).expect("every row is laid out").rect).collect();
    assert!(sheet.laid.size.0 >= kit.c.widget_menu_min_width, "a menu is never narrower than its minimum");
    let widest = Mono.width(LABELS[2], &kit.tokens.type_scale.get(scene_style::TypeRole::Body));
    assert!(sheet.laid.size.0 >= widest + kit.menu.pad_x * 2.0, "the menu fits its widest label: {} for {widest}", sheet.laid.size.0);
    for pair in rows.windows(2) {
        assert!(pair[1].y0 >= pair[0].y1 - 0.5, "rows stack downward without overlap: {pair:?}");
        assert!((pair[0].width() - pair[1].width()).abs() < 0.5, "rows share the menu's width");
    }
    assert!(rows[2].y0 - rows[1].y1 >= kit.hairline() + kit.c.menu_separator_pad_y, "the separator sits between the second and third rows");
    assert!(sheet.laid.size.1 >= rows[3].y1 + kit.menu.popover_pad - 0.5, "the plate holds its last row and its padding: {} for a last row ending at {}", sheet.laid.size.1, rows[3].y1);
    for placed in sheet.laid.items.iter().filter(|placed| matches!(placed.kind, Kind::Text { .. })) {
        let row = rows.iter().find(|row| placed.rect.x0 >= row.x0 && placed.rect.x1 <= row.x1 + 0.5 && placed.rect.y0 < row.y1 && placed.rect.y1 > row.y0).expect("each label sits in its row");
        assert!(placed.rect.y0 >= row.y0 - 0.5 && placed.rect.y1 <= row.y1 + 0.5, "a row's label stays inside its row: {:?} in {:?}", placed.rect, row);
    }
}

#[test]
fn hits_land_on_the_row_under_the_point_and_miss_the_padding_and_separator() {
    let (ctx, kit) = (ctx(), kit());
    show(&ctx, &kit, Vec::new(), 0.0, true);
    let (shown, _) = show(&ctx, &kit, Vec::new(), 0.1, true);
    let laid = &shown[0].laid;
    for id in ids() {
        let rect = laid.get(id).expect("a row").rect;
        let centre = rect.centre();
        assert_eq!(laid.hit(centre.x, centre.y), Some(id));
    }
    let (second, third) = (laid.get(ids()[1]).expect("row").rect, laid.get(ids()[2]).expect("row").rect);
    assert_eq!(laid.hit(second.centre().x, f32::midpoint(second.y1, third.y0)), None, "the separator's gap is not a row");
    assert_eq!(laid.hit(1.0, 1.0), None, "the plate's padding is not a row");
}

#[test]
fn a_click_on_a_row_reaches_the_caller_and_the_keyboard_walks_rows_in_order() {
    let (ctx, kit) = (ctx(), kit());
    show(&ctx, &kit, Vec::new(), 0.0, true);
    let (shown, _) = show(&ctx, &kit, Vec::new(), 0.1, true);
    let sheet = &shown[0];
    let third = sheet.laid.get(ids()[2]).expect("row").rect.translate(sheet.origin.0, sheet.origin.1).centre();
    let at = egui::pos2(third.x, third.y);
    let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    show(&ctx, &kit, vec![egui::Event::PointerMoved(at)], 0.2, true);
    show(&ctx, &kit, vec![press(true)], 0.3, true);
    let (_, clicked) = show(&ctx, &kit, vec![press(false)], 0.4, true);
    assert_eq!(clicked, vec![2], "clicking the third row's centre clicks the third row");
    ctx.memory_mut(|memory| memory.request_focus(ids()[0]));
    let mut seen = Vec::new();
    for time in [0.5, 0.6, 0.7, 0.8] {
        show(&ctx, &kit, vec![key(egui::Key::ArrowDown, egui::Modifiers::NONE)], time, true);
        let focused = ctx.memory(|memory| memory.focused());
        seen.push(ids().iter().position(|id| Some(*id) == focused));
    }
    assert_eq!(seen, vec![Some(1), Some(2), Some(3), Some(0)], "the arrow keys walk the rows top to bottom and wrap");
}

#[test]
fn escape_closes_the_menu_and_returns_focus_to_its_opener() {
    let (ctx, kit) = (ctx(), kit());
    ctx.memory_mut(|memory| memory.request_focus(Id::new("test opener")));
    show(&ctx, &kit, Vec::new(), 0.0, true);
    show(&ctx, &kit, Vec::new(), 0.1, true);
    show(&ctx, &kit, vec![key(egui::Key::ArrowDown, egui::Modifiers::NONE)], 0.2, true);
    assert!(ctx.memory(|memory| memory.focused()).is_some_and(|focused| ids().contains(&focused)), "the arrow keys move focus into the menu");
    show(&ctx, &kit, vec![key(egui::Key::Escape, egui::Modifiers::NONE)], 0.3, true);
    show(&ctx, &kit, Vec::new(), 0.4, false);
    assert_eq!(ctx.memory(|memory| memory.focused()), Some(Id::new("test opener")), "Escape hands focus back to the control that opened the menu");
}

#[test]
fn a_long_list_lays_out_only_its_shown_rows_and_clips_half_shown_ones() {
    let kit = kit();
    let text = Text { tokens: &kit.tokens, measure: &Mono };
    let row = kit.menu.picker_row_height;
    let list = Id::new("list");
    let mut nodes = vec![Node { key: Id::new("root"), parent: None, style: build::column(0.0), kind: Kind::Box }];
    let offset = row * 100.5;
    let view = row * 8.0;
    nodes.push(Node { key: list, parent: Some(0), style: taffy::Style { size: taffy::Size { width: taffy::prelude::auto(), height: taffy::prelude::length(view) }, overflow: taffy::Point { x: taffy::Overflow::Visible, y: taffy::Overflow::Scroll }, scrollbar_width: 0.0, ..build::column(0.0) }, kind: Kind::Scroll { id: list } });
    let (first, last) = (100usize, 110usize);
    let count = 1500usize;
    nodes.push(Node { key: Id::new("content"), parent: Some(1), style: taffy::Style { padding: taffy::Rect { left: taffy::prelude::length(0.0), right: taffy::prelude::length(0.0), top: taffy::prelude::length(first as f32 * row), bottom: taffy::prelude::length((count - last) as f32 * row) }, ..build::column(0.0) }, kind: Kind::Box });
    for at in first..last {
        nodes.push(Node { key: Id::new(("row", at)), parent: Some(2), style: build::fixed(kit.c.picker_width, row), kind: Kind::Hit { id: Id::new(("row", at)), look: Look::Row { checked: false, danger: false }, live: Live::default() } });
    }
    let laid = lay_out(&nodes, Bounds { width: None, min_width: 0.0, max: (2000.0, 2000.0) }, &text, &|id| if id == list { offset } else { 0.0 });
    let scrolled = laid.scroll(list).expect("the list scrolls");
    assert!((scrolled.content - count as f32 * row).abs() < 0.5, "the list's content is every row's height, though only a few rows are laid out");
    assert!((scrolled.offset - offset).abs() < 0.01);
    let half = laid.shown(Id::new(("row", 100))).expect("row 100 is laid out");
    assert!((half.height() - row * 0.5).abs() < 0.5, "the half-scrolled row shows its lower half: {half:?}");
    assert_eq!(laid.hit(10.0, scrolled.view.y0 + row * 0.25), Some(Id::new(("row", 100))));
    assert_eq!(laid.hit(10.0, scrolled.view.y1 + 1.0), None, "rows below the view are clipped away");
}

#[test]
fn a_menu_thumb_reaches_the_last_row_as_it_is_dragged() {
    let (ctx, kit) = (ctx(), kit());
    let list = Id::new("long menu");
    let row = kit.menu.row_height;
    let mut time = 0.0;
    let mut show = |events| {
        time += 0.1;
        let mut out = ctx.run_ui(input(time, events), |ui| {
            let anchor = egui::Rect::from_min_size(egui::pos2(40.0, 40.0), egui::vec2(80.0, 24.0));
            let config = PopoverConfig::new(Id::new("test menu"), AnchorRect::of(anchor), "Test Menu");
            let _ = popover(ui.ctx(), &kit, config, |m| {
                m.list(list, 1500, row, row * 8.0, |m, i| {
                    let item = m.item_as(list.with(i), &MenuItem::new("Entry"));
                    assert!(!item.clicked(), "dragging the rail never opens a row");
                });
            });
        });
        out.textures_delta.clear();
        sheets(&ctx).remove(0)
    };
    show(vec![]);
    let sheet = show(vec![]);
    let view = sheet.laid.scroll(list).unwrap().view.translate(sheet.origin.0, sheet.origin.1);
    let at = egui::pos2(view.x1 - kit.frame.rail_width * 0.5, view.y0 + kit.frame.rail_min_length * 0.5);
    let end = egui::pos2(at.x, view.y1);
    let press = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    show(vec![egui::Event::PointerMoved(at)]);
    let wheel = |dy| egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, dy), phase: egui::TouchPhase::Move, modifiers: egui::Modifiers::NONE };
    assert_eq!(show(vec![wheel(-120.0)]).laid.scroll(list).unwrap().offset, 120.0);
    assert_eq!(show(vec![wheel(120.0)]).laid.scroll(list).unwrap().offset, 0.0);
    show(vec![press(at, true)]);
    let dragged = show(vec![egui::Event::PointerMoved(end)]);
    assert!(dragged.laid.shown(list.with(1499usize)).is_some_and(|rect| rect.height() > 0.0), "the last row appears on the drag frame");
    show(vec![press(end, false)]);
}

#[test]
fn an_unwrapped_report_scrolls_sideways_inside_its_view_and_clips_what_lies_outside() {
    let kit = kit();
    let text = Text { tokens: &kit.tokens, measure: &Mono };
    let report = Id::new("report");
    let line = "x".repeat(400);
    let nodes = vec![
        Node { key: Id::new("root"), parent: None, style: taffy::Style { size: taffy::Size { width: taffy::prelude::length(300.0), height: taffy::prelude::auto() }, ..build::column(0.0) }, kind: Kind::Box },
        Node { key: report, parent: Some(0), style: taffy::Style { max_size: taffy::Size { width: taffy::prelude::auto(), height: taffy::prelude::length(200.0) }, overflow: taffy::Point { x: taffy::Overflow::Scroll, y: taffy::Overflow::Scroll }, scrollbar_width: 0.0, align_items: taffy::AlignItems::FLEX_START, ..build::column(0.0) }, kind: Kind::Scroll { id: report } },
        Node { key: Id::new("body"), parent: Some(1), style: taffy::Style { flex_shrink: 0.0, ..build::column(0.0) }, kind: Kind::Box },
        Node { key: Id::new("text"), parent: Some(2), style: taffy::Style::default(), kind: Kind::Mono { text: format!("{line}
short"), ink: kit.c.overlay_ink, wrap: false } },
    ];
    let across = |offset: f32| lay_out(&nodes, Bounds { width: Some(300.0), min_width: 0.0, max: (2000.0, 2000.0) }, &text, &|id| if id == super::layout::across_id(report) { offset } else { 0.0 });
    let still = across(0.0);
    let scrolled = still.scroll(report).expect("the report scrolls");
    assert!(scrolled.across > scrolled.view.width() + 100.0, "the long line is wider than the view: {scrolled:?}");
    let (id, rail) = still.rails(&kit.frame).next().expect("the report has a horizontal scrollbar");
    assert_eq!(id, super::layout::across_id(report));
    let drag = rail.grab(rail.thumb.centre());
    assert_eq!(drag.offset(scene_marks::Point::new(rail.track.x1, rail.track.y1)), scrolled.across - scrolled.view.width());
    let moved = across(120.0);
    let text_at = |laid: &super::Laid| laid.get(Id::new("text")).map(|placed| placed.rect.x0).unwrap();
    assert!((text_at(&still) - text_at(&moved) - 120.0).abs() < 0.01, "a sideways offset moves the text left by that much");
    assert_eq!(moved.scroll(report).map(|s| s.offset_across), Some(120.0));
    let clamped = across(1.0e6);
    assert!((clamped.scroll(report).unwrap().offset_across - (scrolled.across - scrolled.view.width())).abs() < 0.01, "and stops at the far edge");
    assert_eq!(moved.get(Id::new("text")).and_then(|placed| placed.clip), Some(scrolled.view), "what lies outside the view is clipped");
}

#[test]
fn a_menu_widens_to_its_longest_one_line_row_while_a_long_note_wraps_inside_it() {
    let kit = kit();
    let text = Text { tokens: &kit.tokens, measure: &Mono };
    let ink = kit.c.overlay_ink;
    let row = "Include Casualties From Unknown Attackers";
    let note = "A note long enough to run well past the width of any menu it sits in, so it has to wrap onto several lines.";
    let nodes = vec![
        Node { key: Id::new("root"), parent: None, style: build::column(0.0), kind: Kind::Box },
        Node { key: Id::new("row"), parent: Some(0), style: taffy::Style { flex_grow: 1.0, flex_shrink: 1.0, min_size: taffy::Size { width: taffy::prelude::length(0.0), height: taffy::prelude::auto() }, ..Default::default() }, kind: Kind::Text { text: row.to_owned(), role: scene_style::TypeRole::Body, ink, lines: Lines::One, dim: false } },
        Node { key: Id::new("note"), parent: Some(0), style: taffy::Style { flex_shrink: 1.0, min_size: taffy::Size { width: taffy::prelude::length(0.0), height: taffy::prelude::auto() }, ..Default::default() }, kind: Kind::Text { text: note.to_owned(), role: scene_style::TypeRole::Label, ink, lines: Lines::Wrap(usize::MAX), dim: false } },
    ];
    let min_width = kit.c.widget_menu_min_width;
    let laid = lay_out(&nodes, Bounds { width: None, min_width, max: (2000.0, 2000.0) }, &text, &|_| 0.0);
    let row_width = Mono.width(row, &kit.tokens.type_scale.get(scene_style::TypeRole::Body)).ceil();
    let note_width = Mono.width(note, &kit.tokens.type_scale.get(scene_style::TypeRole::Label)).ceil();
    assert!(row_width > min_width && note_width > row_width, "the row is wider than the minimum and the note wider still");
    assert!((laid.size.0 - row_width).abs() < 0.5, "the menu is as wide as its longest one-line row, not its note: {} for {row_width}", laid.size.0);
    let shown = laid.get(Id::new("note")).expect("the note is laid out").rect;
    assert!(shown.height() > kit.tokens.type_scale.get(scene_style::TypeRole::Label).line_height * 1.5, "the note wraps: {shown:?}");
}

fn hovered_tip(modal_open: bool) -> (egui::Rect, egui::Rect, egui::Rect) {
    let (ctx, kit) = (ctx(), kit());
    let ghost = Id::new("test ghost");
    let shape = Modal { id: Id::new("test modal"), label: "Test Modal", width: 600.0, height: Some(400.0), radius: Some(scene_style::RadiusRole::Overlay) };
    let menu = Id::new("test menu");
    let frame = |time: f64, events: Vec<egui::Event>| {
        let mut button = egui::Rect::NOTHING;
        ctx.run_ui(input(time, events), |ui| {
            let draw = |m: &mut Menu<'_>| m.icon_button(ghost, crate::icons::Icon::Plus, "Add Bars", false, chrome_controls::Availability::Open).rect;
            button = if modal_open {
                modal(ui.ctx(), &kit, &shape, draw).inner
            } else {
                let opener = egui::Rect::from_min_size(egui::pos2(40.0, 40.0), egui::vec2(80.0, 24.0));
                popover(ui.ctx(), &kit, PopoverConfig::new(menu, AnchorRect::of(opener), "Test Menu"), draw).inner
            };
        }).textures_delta.clear();
        button
    };
    frame(0.0, Vec::new());
    let mut button = frame(0.1, Vec::new());
    button = frame(0.2, vec![egui::Event::PointerMoved(button.center() - egui::vec2(1.0, 0.0))]);
    for time in [0.3, 0.4, 0.5] {
        button = frame(time, vec![egui::Event::PointerMoved(button.center())]);
    }
    let shown = ctx.memory(|memory| memory.area_rect(ghost.with("hover tip"))).expect("hovering the button shows its tooltip");
    let surface = ctx.memory(|memory| memory.area_rect(if modal_open { shape.id } else { menu })).expect("the surface is shown");
    (shown, button, surface)
}

#[test]
fn a_tooltip_inside_a_modal_sits_at_its_control_and_one_inside_a_menu_sits_beside_the_menu() {
    let (shown, button, modal) = hovered_tip(true);
    assert!(shown.intersects(modal) && shown.right() < modal.right(), "inside a modal the tooltip is not pushed beside the modal: {shown:?} for {modal:?}");
    assert!((shown.center().x - button.center().x).abs() < 1.0 && shown.top() >= button.bottom(), "it sits under its button: {shown:?} for {button:?}");
    let (shown, _, menu) = hovered_tip(false);
    assert!(!shown.intersects(menu) && shown.left() >= menu.right(), "inside a menu the tooltip sits beside the menu: {shown:?} for {menu:?}");
}

#[test]
fn a_field_under_an_overlay_keeps_only_the_band_the_overlay_leaves_whole_or_hides() {
    let field = egui::Rect::from_min_max(egui::pos2(100.0, 100.0), egui::pos2(300.0, 130.0));
    let at = |x0: f32, y0: f32, x1: f32, y1: f32| egui::Rect::from_min_max(egui::pos2(x0, y0), egui::pos2(x1, y1));
    let left = |cover| host::uncovered(field, field, cover);
    assert_eq!(left(at(400.0, 0.0, 500.0, 500.0)), field, "an overlay beside it leaves it whole");
    assert!(!left(at(0.0, 0.0, 1000.0, 1000.0)).is_positive(), "a modal's scrim hides it");
    assert_eq!(left(at(220.0, 50.0, 400.0, 300.0)), at(100.0, 100.0, 220.0, 130.0), "a menu over its right end leaves its left part");
    assert_eq!(left(at(0.0, 50.0, 140.0, 300.0)), at(140.0, 100.0, 300.0, 130.0), "a menu over its left end leaves its right part");
    assert_eq!(left(at(150.0, 50.0, 180.0, 300.0)), at(180.0, 100.0, 300.0, 130.0), "a menu across its middle leaves the larger side");
    assert_eq!(left(at(50.0, 120.0, 400.0, 300.0)), at(100.0, 100.0, 300.0, 120.0), "a menu over its lower edge leaves the band above");
    assert_eq!(left(at(250.0, 120.0, 400.0, 300.0)), at(100.0, 100.0, 250.0, 130.0), "a menu over one corner leaves the largest band clear of it");
    let after_one = left(at(220.0, 50.0, 400.0, 300.0));
    assert_eq!(host::uncovered(after_one, field, at(0.0, 50.0, 140.0, 300.0)), at(140.0, 100.0, 220.0, 130.0), "two menus each take their end");
}

#[test]
fn a_tooltip_with_no_minimum_width_fits_its_short_text_and_wraps_long_text_at_its_cap() {
    let kit = kit();
    let text = Text { tokens: &kit.tokens, measure: &Mono };
    let role = scene_style::TypeRole::Label;
    let laid_for = |words: &str| {
        let nodes = vec![
            Node { key: Id::new("root"), parent: None, style: build::column(0.0), kind: Kind::Box },
            Node { key: Id::new("cap"), parent: Some(0), style: taffy::Style { max_size: taffy::Size { width: taffy::prelude::length(200.0), height: taffy::prelude::auto() }, ..build::column(0.0) }, kind: Kind::Box },
            Node { key: Id::new("tip"), parent: Some(1), style: taffy::Style { flex_shrink: 1.0, min_size: taffy::Size { width: taffy::prelude::length(0.0), height: taffy::prelude::auto() }, ..Default::default() }, kind: Kind::Text { text: words.to_owned(), role, ink: kit.c.overlay_ink, lines: Lines::Wrap(usize::MAX), dim: false } },
        ];
        lay_out(&nodes, Bounds { width: None, min_width: 0.0, max: (2000.0, 2000.0) }, &text, &|_| 0.0).get(Id::new("tip")).expect("the tip is laid out").rect
    };
    let short = "Text Primary";
    let fits = laid_for(short);
    assert!((fits.width() - Mono.width(short, &kit.tokens.type_scale.get(role)).ceil()).abs() < 0.5, "a short tip is as wide as its words: {fits:?}");
    let long = laid_for("A tooltip long enough to run past the cap its surface sets, so it has to wrap.");
    assert!(long.width() <= 200.5 && long.height() > kit.tokens.type_scale.get(role).line_height * 1.5, "a long tip wraps at the cap: {long:?}");
}

#[test]
fn egui_text_under_a_menu_is_cut_back_to_its_uncovered_side_and_under_a_scrim_stays_darkened_beside_the_modal() {
    let (ctx, kit) = (ctx(), kit());
    let text_at = egui::pos2(60.0, 76.0);
    let frame = |modal_open: bool| {
        let mut out = ctx.run_ui(input(0.0, Vec::new()), |ui| {
            ui.painter().text(text_at, egui::Align2::LEFT_TOP, "typed under the overlay and running well past its right edge", egui::FontId::proportional(14.0), egui::Color32::WHITE);
            let anchor = AnchorRect::of(egui::Rect::from_min_size(egui::pos2(40.0, 40.0), egui::vec2(80.0, 24.0)));
            let _ = popover(ui.ctx(), &kit, PopoverConfig::new(Id::new("cover menu"), anchor, "Cover Menu"), |m| {
                m.item(&MenuItem::new("Over The Text"));
            });
            if modal_open {
                let _ = super::modal(ui.ctx(), &kit, &Modal { id: Id::new("cover modal"), label: "Cover Modal", width: 200.0, height: Some(120.0), radius: None }, |m| m.space(10.0));
            }
            super::host::cover(ui.ctx(), kit.ink(kit.c.scrim_light_band));
        });
        out.textures_delta.clear();
        let menu = sheets(&ctx).into_iter().find(|sheet| sheet.id == Id::new("cover menu")).map(|sheet| egui_rect(sheet.rect())).expect("the menu is shown");
        let text = out.shapes.into_iter().find(|clipped| matches!(clipped.shape, egui::Shape::Text(_))).expect("the text is painted");
        let opacity = match &text.shape {
            egui::Shape::Text(shape) => shape.opacity_factor,
            _ => unreachable!("found as text"),
        };
        (menu, text.clip_rect, text.shape.visual_bounding_rect(), opacity)
    };
    frame(false);
    let (menu, clip, bounds, opacity) = frame(false);
    assert!(bounds.intersects(menu), "the test text lies under the menu: {bounds:?} {menu:?}");
    assert!(!clip.intersect(menu).is_positive(), "the text is cut back clear of the menu: {clip:?} {menu:?}");
    assert!(clip.intersect(bounds).is_positive(), "the uncovered side of the text still shows: {clip:?}");
    assert_eq!(opacity, 1.0, "a menu has no scrim, so nothing beside it darkens");
    frame(true);
    let (_, clip, bounds, opacity) = frame(true);
    let modal = sheets(&ctx).into_iter().find(|sheet| sheet.id == Id::new("cover modal")).map(|sheet| egui_rect(sheet.rect())).expect("the modal is shown");
    assert!(clip.intersect(bounds).is_positive() && !clip.intersect(bounds).intersect(modal).is_positive(), "beside a modal the text stays, clear of the modal itself: {clip:?} {modal:?}");
    assert!(opacity < 1.0, "and darkens with the scrim over it: {opacity}");
}

#[test]
fn a_modal_sheet_lifts_with_the_modal_elevation_and_a_full_window_one_has_square_corners() {
    let (ctx, kit) = (ctx(), kit());
    let run = |radius| {
        ctx.run_ui(input(0.0, Vec::new()), |ui| {
            let _ = super::modal(ui.ctx(), &kit, &Modal { id: Id::new("lift modal"), label: "Lift", width: 300.0, height: Some(200.0), radius }, |m| m.space(10.0));
        })
        .textures_delta
        .clear();
        sheets(&ctx).into_iter().find(|sheet| sheet.id == Id::new("lift modal")).expect("the modal is shown")
    };
    let sheet = run(Some(kit.c.overlay_radius));
    assert_eq!(sheet.elevation, Some(kit.c.modal_elevation));
    assert!(sheet.scrim.is_some());
    assert_eq!(run(None).radius, None, "a full-window modal keeps square corners");
}

#[test]
fn a_modal_that_asks_for_the_whole_window_gets_it_and_a_popover_keeps_its_edges() {
    let (ctx, kit) = (ctx(), kit());
    let mut rects = Vec::new();
    for time in [0.0, 1.0] {
        let mut out = ctx.run_ui(input(time, Vec::new()), |ui| {
            let filled = modal(ui.ctx(), &kit, &Modal { id: Id::new("full modal"), label: "Full Modal", width: 1200.0, height: Some(800.0), radius: None }, |m| m.space(10.0));
            rects.push(filled.rect);
        });
        out.textures_delta.clear();
    }
    let last = rects.last().copied().expect("the modal was shown");
    assert_eq!((last.min.x, last.width()), (0.0, 1200.0), "a full-window modal meets both window edges: {last:?}");
    let (sheets, _) = show(&ctx, &kit, Vec::new(), 2.0, true);
    let menu = sheets.iter().find(|sheet| sheet.id == Id::new("test menu")).expect("the menu is a sheet");
    assert!(menu.laid.size.0 <= 1200.0 - kit.c.popover_edge - kit.c.popover_edge, "a sized-to-content popover still stays off the edges");
}

#[test]
fn a_hint_sits_right_aligned_on_its_label_line_at_every_menu_width_and_the_label_gives_way_first() {
    let (ctx, kit) = (ctx(), kit());
    let id = Id::new("hinted menu");
    let rows = [Id::new("rename"), Id::new("long")];
    for (at, width) in [kit.c.widget_menu_min_width, 200.0, 280.0].into_iter().enumerate() {
        let frame = |time: f64| {
            ctx.run_ui(input(time, Vec::new()), |ui| {
                let anchor = AnchorRect::of(egui::Rect::from_min_size(egui::pos2(40.0, 40.0), egui::vec2(80.0, 24.0)));
                let _ = popover(ui.ctx(), &kit, PopoverConfig::new(id, anchor, "Hinted").width(width), |m| {
                    m.item_as(rows[0], &MenuItem::new("Rename Page…").hint("F2"));
                    m.item_as(rows[1], &MenuItem::new("A Label Long Enough To Run Past Any Narrow Menu").hint("F2"));
                });
            })
            .textures_delta
            .clear();
            sheets(&ctx).into_iter().find(|sheet| sheet.id == id).expect("the menu is shown")
        };
        frame(at as f64);
        let sheet = frame(at as f64 + 0.1);
        for row in rows {
            let rect = sheet.laid.get(row).expect("the row").rect;
            let texts: Vec<(String, scene_marks::Rect)> = sheet.laid.items.iter().filter_map(|placed| match &placed.kind {
                Kind::Text { text, .. } if placed.rect.y0 >= rect.y0 - 0.5 && placed.rect.y1 <= rect.y1 + 0.5 && placed.rect.x0 >= rect.x0 - 0.5 => Some((text.clone(), placed.rect)),
                _ => None,
            }).collect();
            let hint = texts.iter().find(|(text, _)| text == "F2").map(|(_, rect)| *rect).unwrap_or_else(|| panic!("{width}: the hint is laid in its row: {texts:?}"));
            let label = texts.iter().find(|(text, _)| text != "F2").map(|(_, rect)| *rect).expect("the label");
            assert!((hint.centre().y - label.centre().y).abs() < 1.0, "{width}: the hint shares the label's line: {hint:?} {label:?}");
            assert!(label.x1 <= hint.x0 + 0.5 && rect.x1 - hint.x1 <= kit.menu.pad_x + 0.5, "{width}: the hint sits at the row's right end after the label: {label:?} {hint:?} in {rect:?}");
        }
    }
}

#[test]
fn a_checked_and_an_unchecked_choice_keep_their_hints_in_one_column() {
    let (ctx, kit) = (ctx(), kit());
    let id = Id::new("choice menu");
    let rows = [Id::new("on"), Id::new("off")];
    let frame = |time: f64| {
        ctx.run_ui(input(time, Vec::new()), |ui| {
            let anchor = AnchorRect::of(egui::Rect::from_min_size(egui::pos2(40.0, 40.0), egui::vec2(80.0, 24.0)));
            let _ = popover(ui.ctx(), &kit, PopoverConfig::new(id, anchor, "Choices").width(240.0), |m| {
                m.item_as(rows[0], &MenuItem::new("Fielded Manpower").hint("Men").checked(true));
                m.item_as(rows[1], &MenuItem::new("Equipment Value").hint("IC").checked(false));
            });
        })
        .textures_delta
        .clear();
        sheets(&ctx).into_iter().find(|sheet| sheet.id == id).expect("the menu is shown")
    };
    frame(0.0);
    let sheet = frame(0.1);
    let hint_right = |row: Id, hint: &str| {
        let rect = sheet.laid.get(row).expect("the row").rect;
        sheet.laid.items.iter().find_map(|placed| match &placed.kind {
            Kind::Text { text, .. } if text == hint && placed.rect.y0 >= rect.y0 - 0.5 && placed.rect.y1 <= rect.y1 + 0.5 => Some(placed.rect.x1),
            _ => None,
        }).expect("the hint is in its row")
    };
    assert!((hint_right(rows[0], "Men") - hint_right(rows[1], "IC")).abs() < 0.5, "an unchecked choice keeps the check slot, so its hint does not shift");
}

#[test]
fn a_track_drawn_in_a_row_lies_inside_that_row() {
    let (ctx, kit) = (ctx(), kit());
    let id = Id::new("tracks");
    let rows: Vec<Id> = (0..3).map(|at| Id::new(("track row", at))).collect();
    let frame = |time: f64| {
        ctx.run_ui(input(time, Vec::new()), |ui| {
            let anchor = AnchorRect::of(egui::Rect::from_min_size(egui::pos2(40.0, 40.0), egui::vec2(80.0, 24.0)));
            let _ = popover(ui.ctx(), &kit, PopoverConfig::new(id, anchor, "Tracks"), |m| {
                m.group("Tracks");
                for (at, row) in rows.iter().enumerate() {
                    let style = taffy::Style { size: taffy::Size { width: taffy::prelude::auto(), height: taffy::prelude::length(40.0) }, ..build::row(4.0) };
                    let _ = m.hit(*row, Look::Row { checked: false, danger: false }, egui::Sense::click(), style, |m, _| {
                        m.boxed(build::grow(build::column(0.0)), |m| m.label(&format!("Row {at}"), scene_style::TypeRole::Body, kit.c.row_ink, false));
                        m.boxed(build::fixed(200.0, 40.0), |m| m.span(0.0, 1.0, 4.0, kit.c.primary_band, true));
                    });
                }
            });
        })
        .textures_delta
        .clear();
        sheets(&ctx).into_iter().find(|sheet| sheet.id == id).expect("the menu is shown")
    };
    frame(0.0);
    let sheet = frame(0.1);
    let spans: Vec<scene_marks::Rect> = sheet.laid.items.iter().filter(|placed| matches!(placed.kind, Kind::Span { .. })).map(|placed| placed.rect).collect();
    assert_eq!(spans.len(), 3);
    for (row, span) in rows.iter().zip(&spans) {
        let rect = sheet.laid.get(*row).expect("the row").rect;
        assert!(span.y0 >= rect.y0 - 0.5 && span.y1 <= rect.y1 + 0.5, "the track lies in its row: {span:?} {rect:?}");
    }
}

#[test]
fn a_tooltip_shows_when_the_first_pointer_move_of_a_session_lands_on_its_control() {
    let (ctx, kit) = (ctx(), kit());
    let button = egui::Rect::from_min_size(egui::pos2(200.0, 200.0), egui::vec2(40.0, 24.0));
    let id = Id::new("first hover button");
    let frame = |time: f64, events: Vec<egui::Event>| {
        ctx.run_ui(input(time, events), |ui| {
            let response = ui.interact(button, id, egui::Sense::click());
            let _ = crate::components::on_hover_tooltip(response, &kit, "Map Speed 2 · 2 h/s", true);
        })
        .textures_delta
        .clear();
    };
    frame(0.0, Vec::new());
    frame(0.1, vec![egui::Event::PointerMoved(button.center())]);
    for time in [0.2, 0.4, 0.8, 1.2] {
        frame(time, Vec::new());
    }
    assert!(ctx.memory(|memory| memory.area_rect(id.with("hover tip"))).is_some(), "the very first move onto a control arms its tooltip");
}

#[test]
fn pressing_a_control_or_opening_its_popover_takes_its_tooltip_away_until_the_pointer_comes_back() {
    let (ctx, kit) = (ctx(), kit());
    let button = egui::Rect::from_min_size(egui::pos2(200.0, 200.0), egui::vec2(40.0, 24.0));
    let id = Id::new("opener button");
    let tip = id.with("hover tip");
    let frame = |time: f64, events: Vec<egui::Event>| {
        ctx.run_ui(input(time, events), |ui| {
            let response = ui.interact(button, id, egui::Sense::click());
            let _ = crate::components::on_hover_tooltip(response, &kit, "Map Settings", true);
        })
        .textures_delta
        .clear();
        crate::menu::sheets(&ctx).iter().any(|sheet| sheet.id == tip)
    };
    let press = |pressed: bool| egui::Event::PointerButton { pos: button.center(), button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    frame(0.0, Vec::new());
    assert!(frame(0.1, vec![egui::Event::PointerMoved(button.center())]), "hovering shows the tooltip");
    assert!(!frame(0.2, vec![press(true)]), "a press takes it away in the same frame");
    assert!(!frame(0.3, vec![press(false)]));
    assert!(!frame(0.4, vec![egui::Event::PointerMoved(button.center() + egui::vec2(2.0, 0.0))]), "and it stays away while the pointer stays");
    frame(0.5, vec![egui::Event::PointerMoved(egui::pos2(10.0, 10.0))]);
    assert!(frame(0.6, vec![egui::Event::PointerMoved(button.center())]), "coming back shows it again");
    frame(0.61, vec![press(true)]);
    frame(0.62, vec![press(false)]);
    ctx.run_ui(input(0.63, Vec::new()), |ui| {
        ui.interact(button, id, egui::Sense::click());
    }).textures_delta.clear();
    frame(0.64, Vec::new());
    assert!(frame(0.65, vec![egui::Event::PointerMoved(button.center())]), "a control reopened under the pointer forgets the previous press");
    crate::components::popover_open(&ctx, Id::new("opened by the button"), Some(id));
    assert!(!frame(0.7, Vec::new()), "a popover the control opened, by key or by click, hides its tooltip");
}

#[test]
fn a_modal_opened_by_keys_focuses_its_first_control_keeps_tab_inside_and_hands_focus_back_to_its_opener() {
    let (ctx, kit) = (ctx(), kit());
    let opener = Id::new("modal opener");
    let rows = [Id::new("modal first"), Id::new("modal second")];
    let mut time = 0.0;
    let mut frame = |events: Vec<egui::Event>, open: bool| {
        time += 0.1;
        crate::components::note_input(&ctx, &events);
        let mut out = ctx.run_ui(input(time, events), |ui| {
            ui.interact(egui::Rect::from_min_size(egui::pos2(40.0, 40.0), egui::vec2(80.0, 24.0)), opener, egui::Sense::click());
            if open {
                let _ = super::modal(ui.ctx(), &kit, &Modal { id: Id::new("focus modal"), label: "Focus Modal", width: 240.0, height: None, radius: None }, |m| {
                    m.item_as(rows[0], &MenuItem::new("First"));
                    m.item_as(rows[1], &MenuItem::new("Second"));
                });
            }
            super::modal::after_frame(ui.ctx());
        });
        out.textures_delta.clear();
        ctx.memory(|memory| memory.focused())
    };
    ctx.memory_mut(|memory| memory.request_focus(opener));
    frame(Vec::new(), false);
    assert_eq!(frame(vec![key(egui::Key::Enter, egui::Modifiers::NONE)], true), Some(rows[0]), "opened by a key, the modal puts focus on its first control");
    for _ in 0..4 {
        frame(vec![key(egui::Key::Tab, egui::Modifiers::NONE)], true);
        let held = frame(Vec::new(), true);
        assert!(held.is_some_and(|id| rows.contains(&id)), "tab stays on the modal's controls, wrapping past the last, and never rests on its backdrop: {held:?}");
    }
    frame(vec![key(egui::Key::Escape, egui::Modifiers::NONE)], true);
    for _ in 0..3 {
        assert_eq!(frame(Vec::new(), false), Some(opener), "once closed, focus is back on the control that opened it and stays there");
    }
}

#[derive(Clone, Copy, Debug)]
enum Opened {
    SpeedChip,
    MapGear,
    CountryChip,
    SettingsSelect,
    DialogSelect,
}

#[test]
fn an_open_popover_walks_tab_inside_closes_on_a_tab_from_outside_and_escape_hands_focus_back() {
    use crate::components::{PopoverAlign, PopoverScope, popover_is_open, popover_toggle};
    let kit = kit();
    let app = crate::chrome::tests::listed_app(&["alpha"], &["alpha"]);
    let (game, mods) = (crate::map_settings::GameSettings::default(), crate::map_mods::Mods::default());
    let inputs = crate::map_gear::Inputs { game: &game, countries: &[], mods: &mods, visual_notes: Vec::new() };
    let country = |tag: &str, slot: u32, name: &str| app_base::header::Country { selectable: true, tag: tag.to_owned(), slot, name: Some(name.to_owned()), name_missing: None, art: None, colour: None };
    let header = app_base::ui_types::HeaderShown {
        role: app_state::session::Role(0),
        chosen: None,
        gone: false,
        pending: false,
        error: None,
        flag: None,
        campaign_flag: None,
        shield: None,
        list: std::sync::Arc::from(vec![country("AAA", 1, "Avalon"), country("BBB", 2, "Brightmoor"), country("CCC", 3, "Coldwater")]),
    };
    let options = [(0u8, "First Choice".to_owned()), (1, "Second Choice".to_owned()), (2, "Third Choice".to_owned())];
    let chip = egui::Rect::from_min_size(egui::pos2(300.0, 40.0), egui::vec2(120.0, 28.0));
    let (before, behind) = (Id::new("control before"), Id::new("control behind"));
    let draw = |ui: &mut egui::Ui, opened: Opened, acts: &mut Vec<crate::chrome::Act>| -> (Id, Id) {
        let ctx = ui.ctx().clone();
        let anchor = AnchorRect::of(chip);
        let button = |opener: Id, popover: Id| {
            if ui.interact(chip, opener, egui::Sense::click()).clicked() {
                popover_toggle(&ctx, popover, Some(opener));
            }
            popover_is_open(&ctx, popover)
        };
        match opened {
            Opened::SpeedChip => {
                let (opener, popover) = (Id::new("speed chip"), Id::new("speed menu"));
                if button(opener, popover) {
                    crate::popovers::speed_popover(&ctx, &kit, app_state::playback::Speed::DEFAULT, "Page Speed", popover, anchor, PopoverAlign::Centre, acts);
                }
                (opener, popover)
            }
            Opened::MapGear => {
                let (opener, popover) = (Id::new("map gear"), crate::map_gear::popover_id());
                if button(opener, popover) {
                    crate::map_gear::popover(&ctx, &kit, &app, &inputs, popover, anchor, PopoverAlign::End, acts);
                }
                (opener, popover)
            }
            Opened::CountryChip => {
                let (opener, popover) = (Id::new("country chip"), crate::chrome::header_country_popover_id(header.role));
                button(opener, popover);
                crate::chrome::country_popover(&ctx, &kit, &header, chip, acts);
                (opener, popover)
            }
            Opened::SettingsSelect => {
                let id = Id::new("settings select");
                let page = Surface { id: Id::new("settings page"), label: "Settings", order: egui::Order::Middle, padding: egui::Vec2::ZERO, width: Some(320.0), min_width: 320.0, max_height: None, interactable: true, scrim: false, radius: None, material: scene_style::FloatingSurface::Dialog, elevation: None };
                let _ = super::surface(&ctx, &kit, &page, PopoverScope::opened(false, false), 1.0, |_| chip.min, |m| m.select(id, "Units", &0u8, &options, 200.0));
                (id.with("trigger"), id)
            }
            Opened::DialogSelect => {
                let id = Id::new("dialog select");
                let _ = super::modal(&ctx, &kit, &Modal { id: Id::new("export dialog"), label: "Export Video", width: 360.0, height: None, radius: None }, |m| m.select(id, "Format", &0u8, &options, 200.0));
                (id.with("trigger"), id)
            }
        }
    };
    for opened in [Opened::SpeedChip, Opened::MapGear, Opened::CountryChip, Opened::SettingsSelect, Opened::DialogSelect] {
        let ctx = ctx();
        let mut time = 0.0;
        let mut acts = Vec::new();
        let mut frame = |events: Vec<egui::Event>| {
            time += 0.1;
            crate::components::note_input(&ctx, &events);
            let mut ids = (Id::NULL, Id::NULL);
            let mut out = ctx.run_ui(input(time, events), |ui| {
                ui.interact(egui::Rect::from_min_size(egui::pos2(20.0, 40.0), egui::vec2(60.0, 28.0)), before, egui::Sense::click());
                ids = draw(ui, opened, &mut acts);
                ui.interact(egui::Rect::from_min_size(egui::pos2(900.0, 40.0), egui::vec2(60.0, 28.0)), behind, egui::Sense::click());
                super::modal::after_frame(ui.ctx());
            });
            out.textures_delta.clear();
            (ctx.memory(|memory| memory.focused()), ids)
        };
        let (_, (opener, popover)) = frame(Vec::new());
        let inside = |ctx: &egui::Context, focused: Option<Id>| focused.and_then(|id| ctx.read_response(id)).is_some_and(|response| response.layer_id.id == popover);
        ctx.memory_mut(|memory| memory.request_focus(opener));
        frame(Vec::new());
        frame(vec![key(egui::Key::Enter, egui::Modifiers::NONE)]);
        let (first, _) = frame(Vec::new());
        assert!(popover_is_open(&ctx, popover) && inside(&ctx, first), "{opened:?}: opened by a key, the popover holds the focus: {first:?}");
        let stops = ctx.viewport(|viewport| viewport.prev_pass.widgets.get_layer(egui::LayerId::new(egui::Order::Foreground, popover)).filter(|widget| widget.enabled && widget.sense.is_focusable()).count());
        assert!(stops > 1, "{opened:?}: the popover has controls to walk: {stops}");
        let mut walked = vec![first];
        for press in 1..=stops + 2 {
            frame(vec![key(egui::Key::Tab, egui::Modifiers::NONE)]);
            let (held, _) = frame(Vec::new());
            assert!(popover_is_open(&ctx, popover), "{opened:?}: Tab {press} of {} leaves the popover open", stops + 2);
            assert!(inside(&ctx, held), "{opened:?}: Tab {press} of {} keeps the focus on the popover's controls, never behind it: {held:?}", stops + 2);
            walked.push(held);
        }
        assert_eq!(walked[stops], first, "{opened:?}: past its last control Tab wraps to its first, as its arrows do: {walked:?}");
        frame(vec![key(egui::Key::Tab, egui::Modifiers::SHIFT)]);
        let (held, _) = frame(Vec::new());
        assert!(popover_is_open(&ctx, popover) && inside(&ctx, held), "{opened:?}: Shift+Tab walks back inside it");
        frame(vec![key(egui::Key::Escape, egui::Modifiers::NONE)]);
        frame(Vec::new());
        let (back, _) = frame(Vec::new());
        assert!(!popover_is_open(&ctx, popover), "{opened:?}: Escape closes it");
        assert_eq!(back, Some(opener), "{opened:?}: and hands the focus back to the control that opened it");
        let at = ctx.read_response(opener).expect("the opener is drawn").rect.center();
        let press = |pressed: bool| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        frame(vec![egui::Event::PointerMoved(at), press(true)]);
        frame(vec![press(false)]);
        ctx.memory_mut(|memory| memory.request_focus(opener));
        let (held, _) = frame(Vec::new());
        assert!(popover_is_open(&ctx, popover) && held == Some(opener), "{opened:?}: opened by the pointer, with the focus left on its opener: {held:?}");
        frame(vec![key(egui::Key::Tab, egui::Modifiers::NONE)]);
        let (held, _) = frame(Vec::new());
        assert!(!popover_is_open(&ctx, popover), "{opened:?}: a Tab from outside closes it, so nothing stays open behind the focus");
        assert!(!inside(&ctx, held) && !super::sheets(&ctx).iter().any(|sheet| sheet.id == popover), "{opened:?}: and it is gone: {held:?}");
    }
}

#[test]
fn menu_smooth_scroll_reports_moving_and_settles_across_frames() {
    let scale = Scale::new(1.0).expect("a unit scale");
    let kit = Kit::new(&Tokens::resolve(Theme::built_in(Mode::Dark), scale), &FamilyStyles::at(scale), false).compact();
    let ctx = ctx();
    let id = Id::new("long scroll menu");
    let scroll_id = id.with("menu scroll");
    let mut time = 0.0;
    let run_frame = |dt: f64, events: Vec<egui::Event>, time: &mut f64| -> Vec<Sheet> {
        *time += dt;
        let mut raw = input(*time, events);
        raw.predicted_dt = dt as f32;
        let mut out = ctx.run_ui(raw, |ui| {
            let opener = ui.interact(egui::Rect::from_min_size(egui::pos2(40.0, 40.0), egui::vec2(80.0, 24.0)), Id::new("long opener"), egui::Sense::click());
            let config = PopoverConfig::new(id, AnchorRect::of(opener.rect), "Long Menu").opener(Some(opener.id)).max_height(140.0);
            let _ = popover(ui.ctx(), &kit, config, |m| {
                for i in 0..40 {
                    let _ = m.item_as(Id::new(("long item", i)), &MenuItem::new(&format!("Item {i}")));
                }
            });
        });
        out.textures_delta.clear();
        sheets(&ctx)
    };
    let _ = run_frame(0.0, Vec::new(), &mut time);
    let open = run_frame(0.0, Vec::new(), &mut time);
    let sheet = open.iter().find(|s| s.id == id).expect("menu sheet is shown");
    let center = egui::pos2((sheet.rect().x0 + sheet.rect().x1) * 0.5, (sheet.rect().y0 + sheet.rect().y1) * 0.5);
    assert!(!super::host::any_scrolling(&ctx, &open));
    let wheel = egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Line, delta: egui::vec2(0.0, -3.0), phase: egui::TouchPhase::Move, modifiers: egui::Modifiers::NONE };
    let after_wheel = run_frame(0.0, vec![egui::Event::PointerMoved(center), wheel], &mut time);
    assert!(super::host::any_scrolling(&ctx, &after_wheel), "zero-dt wheel frame must keep reporting menu scrolling");
    let after_zero = run_frame(0.0, Vec::new(), &mut time);
    assert!(super::host::any_scrolling(&ctx, &after_zero), "second zero-dt frame must preserve pending menu scroll target");
    let mut latest = after_zero;
    for _ in 0..60 {
        latest = run_frame(1.0 / 60.0, Vec::new(), &mut time);
        if !super::host::any_scrolling(&ctx, &latest) {
            break;
        }
    }
    assert!(!super::host::any_scrolling(&ctx, &latest), "menu smooth scroll settles under 60 Hz frames");
    let offset = super::build::offset_of(&ctx, scroll_id);
    assert!(offset > 0.0, "menu offset advanced after settling: {offset}");
}
