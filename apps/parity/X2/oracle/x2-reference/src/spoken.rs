use std::fmt::Write as _;

use app_base::access::{self, Frame, Published};
use app_base::x2::{bits, escaped};
use chrome_controls::{Availability, Toggle, access as controls};
use egui::{Id, Pos2, Rect, Sense, pos2, vec2};
use scene_marks::{Key, Node, NodeId, Role};

use crate::random::Random;

const ROLES: [Role; 16] = [Role::Table, Role::Row, Role::Cell, Role::ColumnHeader, Role::List, Role::ListItem, Role::Chart, Role::Series, Role::Point, Role::Group, Role::Label, Role::Image, Role::Button, Role::Region, Role::Status, Role::Alert];
const FAMILIES: [views::Family; 11] = [views::Family::Bars, views::Family::Meter, views::Family::Breakdown, views::Family::Card, views::Family::Flow, views::Family::Timeline, views::Family::Upgrades, views::Family::TimeChart, views::Family::HeatMatrix, views::Family::HeatLanes, views::Family::Table];

fn marks(r: &mut Random, root: Option<Role>) -> Vec<Node> {
    let count = 1 + r.below(14);
    let mut out: Vec<Node> = Vec::new();
    for at in 0..count {
        let role = if at == 0 && !r.one_in(5) { root.unwrap_or(Role::Table) } else if r.one_in(2) { Role::ListItem } else { *r.pick(&ROLES) };
        let (x, y) = (r.length(320.0) - 20.0, r.length(220.0) - 20.0);
        let mut node = Node::new(Key(if r.one_in(8) { 7 } else { at as u64 + 10 }), role, scene_marks::Rect::new(x, y, x + r.length(120.0), y + r.length(60.0)));
        node.parent = (at > 0 && !r.one_in(6)).then(|| NodeId::listed(if r.one_in(2) { 0 } else { r.below(at) as u32 }));
        node.name = r.text(3);
        if r.one_in(3) {
            node = node.value(r.text(2), r.text(3));
        }
        node.pressed = r.one_in(6).then(|| r.one_in(2));
        out.push(node);
    }
    out
}

fn told(out: &mut String, marker: &str, node: &egui::accesskit::Node, place: &str) {
    let list = |all: &[&str]| all.join("+");
    let mut states = Vec::new();
    if node.is_disabled() {
        states.push("disabled");
    }
    let toggled = node.toggled().map(|on| format!("{on:?}"));
    let toggled = toggled.as_deref().unwrap_or("-");
    let selected = node.is_selected().map_or("-", |on| if on { "yes" } else { "no" });
    let expanded = node.is_expanded().map_or("-", |on| if on { "yes" } else { "no" });
    let actions: Vec<String> = [egui::accesskit::Action::Click, egui::accesskit::Action::Focus, egui::accesskit::Action::Increment, egui::accesskit::Action::Decrement].into_iter().filter(|action| node.supports_action(*action)).map(|action| format!("{action:?}")).collect();
    let range = node.numeric_value().map_or_else(|| "-".to_owned(), |value| format!("{:016x}/{:016x}/{:016x}/{:016x}", value.to_bits(), node.min_numeric_value().unwrap_or(-1.0).to_bits(), node.max_numeric_value().unwrap_or(-1.0).to_bits(), node.numeric_value_step().unwrap_or(-1.0).to_bits()));
    let edges = node.bounds().map_or_else(|| "-".to_owned(), |b| format!("{:016x} {:016x} {:016x} {:016x}", b.x0.to_bits(), b.y0.to_bits(), b.x1.to_bits(), b.y1.to_bits()));
    let _ = writeln!(out, "{marker} {:?} {place} {edges} {toggled} {selected} {expanded} [{}] [{}] {range} {}/{} {} {} {}", node.role(), list(&states), actions.join("+"), node.position_in_set().map_or_else(|| "-".to_owned(), |at| at.to_string()), node.size_of_set().map_or_else(|| "-".to_owned(), |of| of.to_string()), escaped(node.label().unwrap_or_default()), escaped(node.value().unwrap_or_default()), escaped(node.description().unwrap_or_default()));
}

fn sheets(r: &mut Random, out: &mut String) {
    out.push_str("N\n");
    let ppp = *r.pick(&[1.0_f32, 1.25, 1.5, 2.0]);
    let mut frames: Vec<(views::Family, String, Frame)> = Vec::new();
    for placement in 0..1 + r.below(4) as u32 {
        let family = *r.pick(&FAMILIES);
        let root = match access::body(family) {
            Some(access::Body::ListBox | access::Body::Lanes) => Some(Role::List),
            Some(access::Body::Region) => Some(Role::Chart),
            Some(access::Body::Grid) => Some(Role::Table),
            None => None,
        };
        let semantics = marks(r, root);
        let label = r.text(2);
        let (nodes, spoken) = access::widget(&semantics, Some(family), &label);
        let rect = Rect::from_min_size(pos2(r.length(500.0), r.length(300.0)), vec2(60.0 + r.length(300.0), 40.0 + r.length(200.0)));
        frames.push((family, label.clone(), Frame { placement, stamp: 1, revision: 1, title: r.text(2), rect, nodes, spoken }));
        describe(out, placement, &semantics, family, &label);
    }
    let mut area = Rect::from_min_size(Pos2::ZERO, vec2(640.0, 420.0));
    for round in 0..5 {
        if round > 0 {
            for at in 0..frames.len() {
                if r.one_in(2) {
                    continue;
                }
                let root = None;
                if r.one_in(2) {
                    let semantics = marks(r, root);
                    let (family, label, frame) = &mut frames[at];
                    let (nodes, spoken) = access::widget(&semantics, Some(*family), label);
                    frame.nodes = nodes;
                    frame.spoken = spoken;
                    frame.revision += 1;
                    frame.stamp += 1;
                    describe(out, frame.placement, &semantics, *family, label);
                } else {
                    frames[at].2.rect = frames[at].2.rect.translate(vec2(0.0, r.length(60.0) - 30.0));
                }
            }
            if r.one_in(5) {
                area = Rect::from_min_size(Pos2::ZERO, vec2(200.0 + r.length(500.0), 100.0 + r.length(400.0)));
            }
            if frames.len() > 1 && r.one_in(6) {
                frames.remove(r.below(frames.len()));
            }
        }
        let list: Vec<&Frame> = frames.iter().map(|(.., frame)| frame).collect();
        let _ = writeln!(out, "V {} {} {} {} {}", bits(ppp), bits(area.min.x), bits(area.min.y), bits(area.max.x), bits(area.max.y));
        for frame in &list {
            let _ = writeln!(out, "W {} {} {} {} {} {} {}", frame.placement, frame.revision, bits(frame.rect.min.x), bits(frame.rect.min.y), bits(frame.rect.max.x), bits(frame.rect.max.y), escaped(&frame.title));
        }
        let given: Vec<Frame> = list.iter().map(|frame| Frame { placement: frame.placement, stamp: frame.stamp, revision: frame.revision, title: frame.title.clone(), rect: frame.rect, nodes: frame.nodes.clone(), spoken: frame.spoken.clone() }).collect();
        let patch = Published::default().publish(&given, area, ppp);
        let _ = writeln!(out, "> groups {}", patch.groups.map_or_else(|| "same".to_owned(), |groups| groups.len().to_string()));
        for (id, node) in &patch.nodes {
            let children = node.children().len();
            let own = given.iter().position(|frame| Id::new((access::DASHBOARD, frame.placement)).accesskit_id() == *id);
            told(out, ">", node, &format!("{} {children}", own.map_or_else(|| "mark".to_owned(), |_| "group".to_owned())));
        }
    }
}

fn describe(out: &mut String, placement: u32, semantics: &[Node], family: views::Family, label: &str) {
    let shape = match access::body(family) {
        Some(access::Body::ListBox) => "list",
        Some(access::Body::Region) => "region",
        Some(access::Body::Grid) => "grid",
        Some(access::Body::Lanes) => "lanes",
        None => "none",
    };
    let _ = writeln!(out, "M {placement} {shape} {} {}", semantics.len(), escaped(label));
    for node in semantics {
        let b = node.bounds;
        let _ = writeln!(out, "n {} {} {} {} {} {} {} {}", node.key.0, ROLES.iter().position(|role| *role == node.role).unwrap(), node.parent.map_or_else(|| "-".to_owned(), |parent| parent.0.to_string()), node.pressed.map_or("-", |on| if on { "1" } else { "0" }), bits(b.x0), bits(b.y0), bits(b.x1), bits(b.y1));
        let _ = writeln!(out, "x {}", escaped(&node.name));
        if let Some(value) = &node.value {
            let _ = writeln!(out, "y {}", escaped(&value.spoken));
        }
    }
}

fn control(r: &mut Random, out: &mut String) {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let id = Id::new("control");
    let kind = r.below(10);
    let (label, text, reason) = (r.text(3), r.text(2), r.text(2));
    let (held, on, state) = (r.one_in(3), r.one_in(2), r.below(3));
    let range = controls::Range { value: f64::from(r.length(100.0)), low: 0.0, high: 100.0, step: f64::from(r.length(5.0)) };
    let rect = Rect::from_min_size(pos2(r.length(200.0), r.length(200.0)), vec2(r.length(90.0), r.length(40.0)));
    let output = ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0))), ..Default::default() }, |ui| {
        let response = ui.interact(rect, id, if kind == 9 { Sense::click_and_drag() } else { Sense::click() });
        let open = if held { Availability::Held(&reason) } else { Availability::Open };
        match kind {
            0 => controls::button(&response, &label, open),
            1 => controls::pressed(&response, &label, on, open),
            2 => controls::option(&response, &label, on, open),
            3 => controls::toggle(&response, &label, [Toggle::On, Toggle::Off, Toggle::Unknown][state], open),
            4 => controls::choice(&response, &label, on, open),
            5 => controls::tab(&response, &label, on),
            6 => controls::combo(&response, &label, &text, on, open),
            7 => controls::disclosure(&response, &label, on),
            8 => controls::link(&response, &label),
            _ => controls::adjustable(&response, &label, range, &text, open),
        }
    });
    let _ = writeln!(out, "C {kind} {} {} {state} {} {} {} {} {:016x} {:016x}", u8::from(held), u8::from(on), bits(rect.min.x), bits(rect.min.y), bits(rect.max.x), bits(rect.max.y), range.value.to_bits(), range.step.to_bits());
    for text in [&label, &text, &reason] {
        let _ = writeln!(out, "x {}", escaped(text));
    }
    let update = output.platform_output.accesskit_update.expect("nodes were asked for");
    let node = update.nodes.iter().find(|(own, _)| *own == id.accesskit_id()).expect("the control was drawn");
    told(out, ">", &node.1, "control 0");
}

pub fn spoken(r: &mut Random, count: usize, out: &mut String) {
    for _ in 0..count {
        if r.one_in(3) { control(r, out) } else { sheets(r, out) }
    }
}
