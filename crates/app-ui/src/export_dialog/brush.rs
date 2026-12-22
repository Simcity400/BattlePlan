use crate::components::Kit;
use egui::{CornerRadius, Pos2, Rect, Shape, Stroke, StrokeKind};

pub(super) struct Brush {
    painters: Vec<egui::Painter>,
}

fn around(piece: Rect, cover: Rect) -> Vec<Rect> {
    if !piece.intersects(cover) {
        return vec![piece];
    }
    let (left, right) = (cover.left().max(piece.left()), cover.right().min(piece.right()));
    let sides = [
        Rect::from_min_max(piece.min, Pos2::new(left, piece.bottom())),
        Rect::from_min_max(Pos2::new(right, piece.top()), piece.max),
        Rect::from_min_max(Pos2::new(left, piece.top()), Pos2::new(right, cover.top().max(piece.top()))),
        Rect::from_min_max(Pos2::new(left, cover.bottom().min(piece.bottom())), Pos2::new(right, piece.bottom())),
    ];
    sides.into_iter().filter(|side| side.is_positive()).collect()
}

fn rounded(cover: Rect, radius: f32) -> Vec<Rect> {
    let rows = radius.floor().max(0.0);
    let mut parts = vec![Rect::from_min_max(Pos2::new(cover.left(), cover.top() + rows), Pos2::new(cover.right(), cover.bottom() - rows))];
    let mut row = 0.0;
    while row < rows {
        let up = radius - row - f32::midpoint(1.0, 0.0);
        let inset = radius - (radius * radius - up * up).max(0.0).sqrt();
        let (left, right) = (cover.left() + inset, cover.right() - inset);
        parts.push(Rect::from_min_max(Pos2::new(left, cover.top() + row), Pos2::new(right, cover.top() + row + 1.0)));
        parts.push(Rect::from_min_max(Pos2::new(left, cover.bottom() - row - 1.0), Pos2::new(right, cover.bottom() - row)));
        row += 1.0;
    }
    parts
}

impl Brush {
    pub(super) fn new(ctx: &egui::Context, kit: &Kit, layer: egui::LayerId, within: Rect) -> Self {
        let sheets = crate::menu::sheets(ctx);
        let own = sheets.iter().find(|sheet| sheet.id == super::dialog_id());
        let opacity = own.map_or(1.0, |sheet| sheet.opacity);
        let mut pieces = vec![within];
        for sheet in sheets.iter().filter(|sheet| sheet.layer != layer && sheet.opacity > 0.0 && sheet.layer.order >= layer.order) {
            let cover = crate::menu::egui_rect(sheet.rect());
            let radius = sheet.radius.map_or(0.0, |role| kit.tokens.radius.get(role));
            for part in rounded(cover, radius) {
                pieces = pieces.into_iter().flat_map(|piece| around(piece, part)).collect();
            }
        }
        let painter = |piece: Rect| {
            let mut painter = ctx.layer_painter(layer).with_clip_rect(piece);
            painter.set_opacity(opacity);
            painter
        };
        Brush { painters: pieces.into_iter().map(painter).collect() }
    }

    pub(super) fn add(&self, shape: &Shape) {
        for painter in &self.painters {
            painter.add(shape.clone());
        }
    }

    pub(super) fn fill(&self, rect: Rect, radius: CornerRadius, colour: egui::Color32) {
        self.add(&Shape::rect_filled(rect, radius, colour));
    }

    pub(super) fn outline(&self, rect: Rect, radius: CornerRadius, stroke: Stroke, kind: StrokeKind) {
        self.add(&Shape::rect_stroke(rect, radius, stroke, kind));
    }

    pub(super) fn picture(&self, texture: egui::TextureId, rect: Rect, uv: Rect, tint: egui::Color32) {
        self.add(&Shape::image(texture, rect, uv, tint));
    }

    pub(super) fn icon(&self, rect: Rect, icon: crate::icons::Icon, ink: egui::Color32) {
        for painter in &self.painters {
            crate::icons::paint(painter, rect, icon, ink);
        }
    }
}
