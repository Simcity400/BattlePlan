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
        scene_marks::ShapedText { glyphs: Vec::new(), width: max_width.map_or(width, |most| width.min(most)), ascent: style.size * 0.8, descent: style.size * 0.2, truncated: false }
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
fn a_menu_fits_its_widest_row_and_stacks_rows_in_order_without_overlap() {
    let (ctx, kit) = (ctx(), kit());
    show(&ctx, &kit, Vec::new(), 0.0, true);
    let (shown, _) = show(&ctx, &kit, Vec::new(), 0.1, true);
    let sheet = shown.first().expect("the open menu is drawn as one sheet");
    let rows: Vec<_> = ids().into_iter().map(|id| sheet.laid.get(id).expect("every row is laid out").rect).collect();
    assert!(sheet.laid.size.0 >= kit.c.widget_menu_min_width, "a menu is never narrower than its minimum");
    let widest = Mono.width(LABELS[2], &kit.tokens.type_scale.get(scene_style::TypeRole::Body));
    assert!(sheet.laid.size.0 >= widest + kit.c.menu_row_pad_x * 2.0, "the menu fits its widest label: {} for {widest}", sheet.laid.size.0);
    for pair in rows.windows(2) {
        assert!(pair[1].y0 >= pair[0].y1 - 0.5, "rows stack downward without overlap: {pair:?}");
        assert!((pair[0].width() - pair[1].width()).abs() < 0.5, "rows share the menu's width");
    }
    assert!(rows[2].y0 - rows[1].y1 >= kit.c.control_stroke + kit.c.menu_separator_pad_y, "the separator sits between the second and third rows");
    assert!(sheet.laid.size.1 >= rows[3].y1 + kit.c.popover_pad - 0.5, "the plate holds its last row and its padding: {} for a last row ending at {}", sheet.laid.size.1, rows[3].y1);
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
    let row = kit.c.picker_row_height;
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
    let shape = Modal { id: Id::new("test modal"), label: "Test Modal", size: egui::vec2(600.0, 400.0), radius: scene_style::RadiusRole::Overlay };
    let menu = Id::new("test menu");
    let frame = |time: f64, events: Vec<egui::Event>| {
        let mut button = egui::Rect::NOTHING;
        ctx.run_ui(input(time, events), |ui| {
            let draw = |m: &mut Menu<'_>| m.ghost(ghost, crate::icons::Icon::Plus, "Add Bars", false, 28.0, 16.0).rect;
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
    let words = Mono.width("Add Bars", &kit().tokens.type_scale.get(scene_style::TypeRole::Label));
    assert!(shown.width() >= words + 2.0 * kit().c.text_tooltip_pad_x - 0.5, "the tooltip is wide enough for its words: {shown:?} for {words}");
    assert!(shown.intersects(modal) && shown.right() < modal.right(), "inside a modal the tooltip is not pushed beside the modal: {shown:?} for {modal:?}");
    assert!((shown.center().x - button.center().x).abs() < 1.0 && shown.top() >= button.bottom(), "it sits under its button: {shown:?} for {button:?}");
    let (shown, _, menu) = hovered_tip(false);
    assert!(!shown.intersects(menu) && shown.left() >= menu.right(), "inside a menu the tooltip sits beside the menu: {shown:?} for {menu:?}");
}

#[derive(Clone, Copy, PartialEq)]
enum Over {
    Nothing,
    Menu,
    Modal,
}

fn field_clip(over: Over) -> (egui::Rect, egui::Rect, Option<egui::Rect>) {
    let (ctx, kit) = (ctx(), kit());
    let field = egui::Rect::from_min_size(egui::pos2(20.0, 60.0), egui::vec2(300.0, 28.0));
    let menu = Id::new("test menu");
    let mut clip = egui::Rect::NOTHING;
    for time in [0.0, 0.1, 0.2] {
        ctx.run_ui(input(time, Vec::new()), |ui| {
            clip = crate::components::uncovered_clip(ui, field);
            match over {
                Over::Nothing => {}
                Over::Menu => {
                    let opener = egui::Rect::from_min_size(egui::pos2(200.0, 20.0), egui::vec2(80.0, 24.0));
                    let _ = popover(ui.ctx(), &kit, PopoverConfig::new(menu, AnchorRect::of(opener), "Test Menu"), |m| m.item_as(ids()[0], &MenuItem::new(LABELS[0])).clicked());
                }
                Over::Modal => {
                    let shape = Modal { id: Id::new("test modal"), label: "Test Modal", size: egui::vec2(600.0, 400.0), radius: scene_style::RadiusRole::Overlay };
                    let _ = modal(ui.ctx(), &kit, &shape, |m| {
                        let ink = m.kit.c.overlay_ink;
                        m.text("Body", scene_style::TypeRole::Body, ink);
                    });
                }
            }
        }).textures_delta.clear();
    }
    (field, clip, ctx.memory(|memory| memory.area_rect(menu)))
}

#[test]
fn an_egui_field_under_a_menu_is_clipped_to_its_uncovered_part_and_under_a_modal_is_hidden() {
    let (field, clip, _) = field_clip(Over::Nothing);
    assert_eq!(clip, field, "with no overlay open the field draws whole");
    let (field, clip, menu) = field_clip(Over::Menu);
    let menu = menu.expect("the menu is shown");
    assert!(menu.intersects(field), "the menu opens over the field: {menu:?} {field:?}");
    assert!(clip.is_positive() && !clip.intersect(menu).is_positive() && clip.left() == field.left(), "the field keeps only the part left of the menu: {clip:?} beside {menu:?}");
    let (_, clip, _) = field_clip(Over::Modal);
    assert!(!clip.is_positive(), "under a modal's scrim the field draws nothing: {clip:?}");
}
