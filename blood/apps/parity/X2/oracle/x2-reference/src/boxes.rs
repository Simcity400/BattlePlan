use app_ui::menu::{Kind, Lines, Node, layout};
use scene_marks::{ShapedText, TextMeasure};
use scene_style::{Mode, Scale, Theme, Tokens, TypeRole, TypeStyle};
use taffy::prelude::*;

use crate::random::Random;

pub struct Ruled;

impl TextMeasure for Ruled {
    fn shape(&self, text: &str, style: &TypeStyle, _: Option<f32>) -> ShapedText {
        ShapedText { width: self.width(text, style), ..Default::default() }
    }

    fn width(&self, text: &str, style: &TypeStyle) -> f32 {
        text.chars().map(|c| if c.is_ascii_digit() { 0.55 } else if " .,il".contains(c) { 0.25 } else { 0.6 }).sum::<f32>() * style.size
    }
}

fn dimension(r: &mut Random, high: f32, auto: usize) -> Dimension {
    match r.below(auto + 4) {
        0 | 1 => length(r.length(high)),
        2 => percent(r.between(0.0, 1.2)),
        3 => percent(1.0),
        _ => Dimension::auto(),
    }
}

fn limit(r: &mut Random, high: f32) -> LengthPercentageAuto {
    match r.below(8) {
        0 | 1 | 2 => length(r.length(high)),
        3 => percent(r.between(0.0, 1.2)),
        _ => LengthPercentageAuto::auto(),
    }
}

fn edge(r: &mut Random, high: f32, auto: usize) -> LengthPercentageAuto {
    match r.below(auto + 3) {
        0 => length(r.length(high)),
        1 => length(-r.length(high * 0.25)),
        2 => percent(r.between(0.0, 0.5)),
        _ => LengthPercentageAuto::auto(),
    }
}

fn margin(r: &mut Random) -> LengthPercentageAuto {
    match r.below(12) {
        0 => LengthPercentageAuto::auto(),
        1 => length(r.length(20.0)),
        2 => length(-r.length(6.0)),
        3 => percent(r.between(0.0, 0.2)),
        _ => length(0.0),
    }
}

fn pad(r: &mut Random) -> LengthPercentage {
    if r.one_in(3) { length(r.length(16.0)) } else { length(0.0) }
}

fn align(r: &mut Random) -> AlignItems {
    *r.pick(&[AlignItems::STRETCH, AlignItems::STRETCH, AlignItems::CENTER, AlignItems::START, AlignItems::END, AlignItems::FLEX_START, AlignItems::FLEX_END, AlignItems::BASELINE])
}

fn style(r: &mut Random) -> Style {
    let mut s = Style { display: Display::Flex, ..Default::default() };
    s.flex_direction = if r.one_in(2) { FlexDirection::Row } else { FlexDirection::Column };
    if r.one_in(5) {
        s.flex_wrap = FlexWrap::Wrap;
    }
    s.align_items = align(r);
    if r.one_in(8) {
        s.align_self = Some(align(r));
    }
    s.justify_content = *r.pick(&[JustifyContent::FLEX_START, JustifyContent::FLEX_START, JustifyContent::CENTER, JustifyContent::FLEX_END, JustifyContent::SPACE_BETWEEN]);
    s.position = *r.pick(&[Position::Static, Position::Static, Position::Static, Position::Static, Position::Static, Position::Relative, Position::Absolute]);
    if s.position != Position::Static {
        s.inset = Rect { left: edge(r, 60.0, 2), right: edge(r, 60.0, 4), top: edge(r, 60.0, 2), bottom: edge(r, 60.0, 4) };
    }
    if r.one_in(4) {
        s.margin = Rect { left: margin(r), right: margin(r), top: margin(r), bottom: margin(r) };
    }
    if r.one_in(3) {
        s.padding = Rect { left: pad(r), right: pad(r), top: pad(r), bottom: pad(r) };
    }
    s.size = Size { width: dimension(r, 260.0, 6), height: dimension(r, 90.0, 6) };
    if r.one_in(5) {
        s.min_size = Size { width: limit(r, 160.0), height: limit(r, 50.0) };
    }
    if r.one_in(5) {
        s.max_size = Size { width: limit(r, 300.0), height: limit(r, 120.0) };
    }
    if r.one_in(3) {
        s.gap = Size { width: length(r.length(14.0)), height: length(r.length(14.0)) };
    }
    s.flex_grow = *r.pick(&[0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 0.5]);
    s.flex_shrink = *r.pick(&[1.0, 1.0, 1.0, 0.0, 0.0, 2.0]);
    s.flex_basis = if r.one_in(8) { dimension(r, 120.0, 1) } else { Dimension::auto() };
    if r.one_in(10) {
        s.overflow = taffy::Point { x: taffy::Overflow::Clip, y: taffy::Overflow::Clip };
    }
    s
}

fn grow(r: &mut Random, nodes: &mut Vec<Node>, parent: usize, depth: usize, scrolls: bool) {
    for _ in 0..r.below(5) + usize::from(depth == 0) {
        let at = nodes.len();
        let key = egui::Id::new(at);
        let role = *r.pick(&[TypeRole::Body, TypeRole::Label, TypeRole::BodyStrong]);
        let ink = scene_style::ColourRole::AccentInk;
        let kind = match r.below(12) {
            0..=3 if depth > 0 => {
                let lines = match r.below(4) {
                    0 => Lines::One,
                    1 => Lines::Wrap(if r.one_in(2) { usize::MAX } else { 1 + r.below(3) }),
                    2 => Lines::Counts(1 + r.below(3), ink),
                    _ => Lines::Path,
                };
                Kind::Text { text: r.text(9), role, ink, lines, dim: false }
            }
            4 if depth > 0 => Kind::Mono { text: r.text(8), ink, wrap: r.one_in(2) },
            5 if scrolls => Kind::Scroll { id: key },
            6 => Kind::Span { from: 0.0, to: 1.0, height: 2.0, role: ink, round: false },
            _ => Kind::Box,
        };
        let mut style = style(r);
        let is_leaf = matches!(kind, Kind::Text { .. } | Kind::Mono { .. } | Kind::Span { .. });
        let is_scroll = matches!(kind, Kind::Scroll { .. });
        if is_scroll {
            style = Style { display: Display::Flex, flex_direction: FlexDirection::Column, max_size: Size { width: LengthPercentageAuto::auto(), height: length(r.length(80.0)) }, overflow: taffy::Point { x: if r.one_in(3) { taffy::Overflow::Scroll } else { taffy::Overflow::Visible }, y: taffy::Overflow::Scroll }, ..Default::default() };
        }
        if matches!(kind, Kind::Span { .. }) {
            style.position = Position::Absolute;
        }
        nodes.push(Node { key, parent: Some(parent), style, kind });
        if is_scroll {
            let content = nodes.len();
            nodes.push(Node { key: egui::Id::new(content), parent: Some(at), style: Style { display: Display::Flex, flex_direction: FlexDirection::Column, ..Default::default() }, kind: Kind::Box });
            grow(r, nodes, content, depth + 1, false);
        } else if !is_leaf && depth < 4 {
            grow(r, nodes, at, depth + 1, scrolls);
        }
    }
}

pub fn boxes(r: &mut Random, count: usize) {
    let tokens = [(Mode::Dark, 1.0), (Mode::Light, 1.25)].map(|(mode, scale)| Tokens::resolve(Theme::built_in(mode), Scale::new(scale).unwrap()));
    for _ in 0..count {
        let mut nodes = vec![Node { key: egui::Id::new(0usize), parent: None, style: Style { position: Position::Static, inset: Rect::auto(), margin: Rect::zero(), ..style(r) }, kind: Kind::Box }];
        grow(r, &mut nodes, 0, 0, true);
        if nodes.len() > 60 {
            continue;
        }
        let bounds = layout::Bounds { width: r.one_in(2).then(|| r.length(500.0)), min_width: r.length(200.0), max: (120.0 + r.length(600.0), 60.0 + r.length(500.0)) };
        let offsets: Vec<f32> = (0..nodes.len()).map(|_| if r.one_in(2) { 0.0 } else { r.length(120.0) }).collect();
        let text = layout::Text { tokens: &tokens[r.below(2)], measure: &Ruled };
        let of = |id: egui::Id| nodes.iter().position(|node| node.key == id).map_or(0.0, |at| offsets[at]);
        let _ = layout::lay_out(&nodes, bounds, &text, &of);
    }
}
