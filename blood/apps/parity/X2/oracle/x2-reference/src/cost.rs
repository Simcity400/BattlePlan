use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;
use std::sync::Arc;

use app_base::access::{self, Frame, Published};
use app_ui::components::{self as kit_ui, AnchorRect, Kit, MenuItem, PopoverConfig};
use app_ui::menu::{self, Kind, Lines, Node, layout};
use egui::{Event, Id, Key, Modifiers, Pos2, Rect, Sense, pos2, vec2};
use scene_style::{ColourRole, Mode, Scale, Theme, Tokens, TypeRole};
use taffy::prelude::*;

use crate::boxes::Ruled;

struct Counted;

thread_local! {
    static ASKED: Cell<u64> = const { Cell::new(0) };
}

unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = ASKED.try_with(|asked| asked.set(asked.get() + 1));
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        unsafe { System.dealloc(at, layout) }
    }

    unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let _ = ASKED.try_with(|asked| asked.set(asked.get() + 1));
        unsafe { System.realloc(at, layout, size) }
    }
}

#[global_allocator]
static HEAP: Counted = Counted;

unsafe extern "system" {
    fn GetCurrentThread() -> isize;
    fn GetThreadTimes(thread: isize, made: *mut u64, ended: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
}

struct Quick;

impl scene_marks::TextMeasure for Quick {
    fn shape(&self, text: &str, style: &scene_style::TypeStyle, _: Option<f32>) -> scene_marks::ShapedText {
        scene_marks::ShapedText { width: self.width(text, style), ..Default::default() }
    }

    fn width(&self, text: &str, style: &scene_style::TypeStyle) -> f32 {
        text.len() as f32 * 0.5 * style.size
    }
}

fn thread_ns() -> u64 {
    let (mut made, mut ended, mut kernel, mut user) = (0, 0, 0, 0);
    unsafe { GetThreadTimes(GetCurrentThread(), &raw mut made, &raw mut ended, &raw mut kernel, &raw mut user) };
    (kernel + user) * 100
}

fn timed(name: &str, mut work: impl FnMut(u64)) {
    let began = std::time::Instant::now();
    work(0);
    let first = began.elapsed().as_nanos();
    let mut at = 1;
    let mut many = 1_u64;
    loop {
        let from = thread_ns();
        for _ in 0..many {
            work(at);
            at += 1;
        }
        if thread_ns() - from >= 60_000_000 {
            break;
        }
        many *= 2;
    }
    many *= 5;
    let mut rounds = Vec::new();
    let asked = ASKED.get();
    for _ in 0..5 {
        let from = thread_ns();
        for _ in 0..many {
            work(at);
            at += 1;
        }
        rounds.push((thread_ns() - from) as f64 / many as f64);
    }
    let asked = (ASKED.get() - asked) as f64 / (5 * many) as f64;
    rounds.sort_by(f64::total_cmp);
    println!("{name} {:.0} {:.0} {first} {asked:.1}", rounds[0], rounds[4]);
}

fn flex(axis: FlexDirection, gap: f32) -> Style {
    Style { display: Display::Flex, flex_direction: axis, gap: Size { width: length(gap), height: length(gap) }, ..Default::default() }
}

fn text(node: usize, parent: usize, words: &str, role: TypeRole, lines: Lines, style: Style) -> Node {
    Node { key: Id::new(node), parent: Some(parent), style, kind: Kind::Text { text: words.to_owned(), role, ink: ColourRole::AccentInk, lines, dim: false } }
}

fn page(rows: usize) -> Vec<Node> {
    let mut root = flex(FlexDirection::Column, 4.0);
    root.padding = taffy::Rect { left: length(8.0), right: length(8.0), top: length(8.0), bottom: length(8.0) };
    let mut out = vec![Node { key: Id::new(0usize), parent: None, style: root, kind: Kind::Box }];
    for i in 0..rows {
        let row = out.len();
        let mut style = flex(FlexDirection::Row, 8.0);
        style.align_items = AlignItems::CENTER;
        style.padding = taffy::Rect { left: length(4.0), right: length(4.0), top: length(2.0), bottom: length(2.0) };
        out.push(Node { key: Id::new(row), parent: Some(0), style, kind: Kind::Box });
        out.push(text(row + 1, row, &format!("Setting {i}"), TypeRole::Body, Lines::One, Style { flex_shrink: 0.0, ..Default::default() }));
        out.push(text(row + 2, row, &format!("A longer explanation that runs over more than one line, and has the number {i}."), TypeRole::Label, Lines::Wrap(3), Style { flex_grow: 1.0, flex_basis: length(0.0), ..Default::default() }));
        let mut button = flex(FlexDirection::Row, 0.0);
        button.align_items = AlignItems::CENTER;
        button.justify_content = JustifyContent::CENTER;
        button.size = Size { width: length(60.0), height: length(20.0) };
        button.flex_shrink = 0.0;
        out.push(Node { key: Id::new(row + 3), parent: Some(row), style: button, kind: Kind::Box });
        out.push(text(row + 4, row + 3, "Change", TypeRole::BodyStrong, Lines::One, Style::default()));
    }
    out
}

fn places(count: usize) -> Vec<(Id, Rect)> {
    (0..count).map(|i| (Id::new(("place", i)), Rect::from_min_size(pos2((i % 25) as f32 * 36.0, (i / 25) as f32 * 18.0), vec2(30.0, 14.0)))).collect()
}

fn pointer(turn: u64) -> Event {
    Event::PointerMoved(pos2((turn * 37 % 900) as f32, (turn * 53 % 720) as f32))
}

fn input(size: egui::Vec2, turn: u64, events: Vec<Event>) -> egui::RawInput {
    egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), time: Some(turn as f64 * 0.016), events, focused: true, ..Default::default() }
}

fn marks(count: usize, changed: usize) -> Vec<scene_marks::Node> {
    (0..count)
        .map(|i| {
            let y = i as f32 * 20.0;
            let mut node = scene_marks::Node::new(scene_marks::Key(i as u64 + 10), if i == 0 { scene_marks::Role::List } else { scene_marks::Role::ListItem }, scene_marks::Rect::new(0.0, y, 300.0, y + 18.0));
            node.parent = (i > 0).then(|| scene_marks::NodeId::listed(0));
            node.name = format!("Row number {i}");
            node.value(format!("{i}"), if i == changed { "another value".to_owned() } else { format!("{i} divisions") })
        })
        .collect()
}

pub fn cost() {
    let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::new(1.0).unwrap());
    let bounds = layout::Bounds { width: None, min_width: 200.0, max: (600.0, 40_000.0) };
    let measures: [(&str, &dyn scene_marks::TextMeasure); 2] = [("layout-quick", &Quick), ("layout", &Ruled)];
    for (name, rows) in [(0, 4), (0, 40), (0, 400), (1, 4), (1, 40), (1, 400)] {
        let (name, measure) = measures[name];
        let words = layout::Text { tokens: &tokens, measure };
        let nodes = page(rows);
        let laid = layout::lay_out(&nodes, bounds, &words, &|_| 0.0);
        println!("size {name}-{rows} {} {} {}", laid.items.len(), laid.size.0, laid.size.1);
        timed(&format!("{name}-{rows}"), |_| {
            black_box(layout::lay_out(black_box(&nodes), bounds, &words, &|_| 0.0));
        });
    }
    let screen = vec2(900.0, 720.0);
    for count in [40, 200, 1000] {
        let ctx = egui::Context::default();
        let all = places(count);
        timed(&format!("pointer-{count}"), |turn| {
            let _ = black_box(ctx.run_ui(input(screen, turn, vec![pointer(turn)]), |ui| {
                for (id, rect) in &all {
                    black_box(ui.interact(*rect, *id, Sense::click()));
                }
            }));
        });
    }
    for long in [20, 200, 2000] {
        let ctx = egui::Context::default();
        let mut held: String = (0..long).map(|i| if i % 6 == 5 { ' ' } else { 'a' }).collect();
        ctx.memory_mut(|memory| memory.request_focus(Id::new("field")));
        timed(&format!("typing-{long}"), |turn| {
            let event = if turn % 2 == 0 { Event::Text("x".to_owned()) } else { Event::Key { key: Key::Backspace, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE } };
            let _ = black_box(ctx.run_ui(input(screen, turn, vec![event]), |ui| {
                ui.add(egui::TextEdit::singleline(&mut held).id(Id::new("field")));
            }));
        });
        println!("size typing-{long} {}", held.chars().count());
    }
    for rows in [10, 100] {
        let ctx = egui::Context::default();
        menu::measure_with(&ctx, Arc::new(Ruled));
        let kit = Kit::new(&tokens, &tokens.styles(), true);
        let id = Id::new("menu");
        let anchor = Rect::from_min_size(pos2(100.0, 10.0), vec2(80.0, 26.0));
        kit_ui::popover_open(&ctx, id, None);
        let labels: Vec<String> = (0..rows).map(|row| format!("Row {row}")).collect();
        timed(&format!("open-menu-{rows}"), |turn| {
            let events = vec![pointer(turn)];
            kit_ui::note_input(&ctx, &events);
            let _ = black_box(ctx.run_ui(input(vec2(900.0, 4000.0), turn, events), |ui| {
                let ctx = ui.ctx().clone();
                let _ = menu::popover(&ctx, &kit, PopoverConfig::new(id, AnchorRect::of(anchor), "Menu"), |m| {
                    let open: Vec<Id> = labels.iter().enumerate().map(|(row, label)| m.item_as(id.with(("row", row)), &MenuItem::new(label)).id).collect();
                    kit_ui::menu_keys(&ctx, &open);
                });
                black_box(menu::host::finish(&ctx, &kit));
            }));
        });
    }
    for count in [50, 500, 5000] {
        let area = Rect::from_min_size(Pos2::ZERO, vec2(400.0, 200_000.0));
        let versions: Vec<Vec<scene_marks::Node>> = (0..2).map(|at| marks(count, if at == 0 { usize::MAX } else { count / 2 })).collect();
        let frame = |revision: u64| {
            let (nodes, spoken) = access::widget(&versions[(revision % 2) as usize], Some(views::Family::Bars), "Bars");
            Frame { placement: 1, stamp: revision, revision, title: "Equipment".to_owned(), rect: area, nodes, spoken }
        };
        let mut published = Published::default();
        let still = [frame(0)];
        println!("size spoken-{count} {}", published.publish(&still, area, 1.0).nodes.len());
        timed(&format!("spoken-still-{count}"), |_| {
            black_box(published.publish(black_box(&still), area, 1.0));
        });
        timed(&format!("spoken-changed-{count}"), |turn| {
            black_box(published.publish(&[frame(turn + 1)], area, 1.0));
        });
    }
    let ctx = egui::Context::default();
    let chrome = tokens.styles().chrome;
    timed("buttons-40", |turn| {
        let _ = black_box(ctx.run_ui(input(screen, turn, vec![pointer(turn)]), |ui| {
            for at in 0..40 {
                let rect = Rect::from_min_size(pos2((at % 8) as f32 * 110.0, (at / 8) as f32 * 40.0), vec2(100.0, 30.0));
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                black_box(chrome_controls::button(&mut child, &chrome, &tokens, chrome_controls::Kind::Secondary, chrome_controls::Size::Regular, LABELS[at % 4]));
            }
        }));
    });
}

const LABELS: [&str; 4] = ["Save", "Try Again", "Record Campaign", "Open Replay"];
