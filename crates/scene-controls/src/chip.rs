use scene_marks::{Color, Glass, GlassSource, Key, LensGlass, LensId, Rect, SceneBuilder, Shadow, Through};
use scene_style::{ChromeStyle, ColourRole, FamilyStyles, FrameStyle, GlassSurface, GlassTier, LensFaceRole, Mode, Tokens, TypeRole};
use widget_core::icons::{Icon, draw_marks};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    pub height: f32,
    pub radius: f32,
    pub pad_left: f32,
    pub pad_right: f32,
    pub gap: f32,
    pub font: TypeRole,
    pub flag: (f32, f32),
    pub glyph: f32,
    pub chevron: f32,
    pub chevron_ink: ColourRole,
    pub ink: ColourRole,
    pub held_ink: ColourRole,
}

pub fn shell(c: &ChromeStyle) -> Metrics {
    Metrics {
        height: c.bar_chip_height,
        radius: c.bar_chip_radius,
        pad_left: c.bar_chip_pad_left,
        pad_right: c.bar_chip_pad_right,
        gap: c.bar_chip_gap,
        font: c.bar_chip_font,
        flag: (c.side_flag_width, c.side_flag_height),
        glyph: c.bar_icon_size,
        chevron: c.side_chev_size,
        chevron_ink: c.shell_faint_ink,
        ink: c.shell_ink,
        held_ink: c.shell_quiet_ink,
    }
}

pub fn widget(tokens: &Tokens, f: &FrameStyle) -> Metrics {
    Metrics {
        height: f.control_height,
        radius: tokens.radius.get(f.chip_radius),
        pad_left: f.view_menu_pad_left,
        pad_right: f.view_menu_pad_right,
        gap: f.view_menu_gap,
        font: TypeRole::Ui,
        flag: (f.chip_flag_w, f.chip_flag_h),
        glyph: f.chip_icon_size,
        chevron: f.chevron_size,
        chevron_ink: f.chevron_mark,
        ink: f.chip_ink,
        held_ink: f.chip_held_ink,
    }
}

pub fn label_ink(m: &Metrics, held: bool) -> ColourRole {
    if held { m.held_ink } else { m.ink }
}

#[derive(Clone, Copy, Debug)]
pub struct Face {
    pub lifted: bool,
    pub lift: f32,
    pub through: Through,
    pub source: GlassSource,
}

pub fn face(b: &mut SceneBuilder, tokens: &Tokens, styles: &FamilyStyles, key: Key, rect: Rect, radius: f32, face: &Face) {
    let f = &styles.frame;
    let radius = radius.min(f32::midpoint(rect.height(), 0.0));
    let panel = tokens.colour(f.panel_tint);
    match tokens.mode {
        Mode::Light => {
            let g = &tokens.lens;
            for (i, layer) in g.face(LensFaceRole::Plain).shadow.iter().enumerate() {
                b.shadow(key.child(("shadow", i)), rect, radius, &Shadow { dx: layer.x, dy: layer.y, blur: layer.blur, spread: layer.spread, color: layer.colour.into() });
            }
            let glass = LensGlass { lens: LensId::face(LensFaceRole::Plain), flat_tint: g.flat.into(), frost: g.frost.blur, through: face.through, refracts: true, lift: face.lift, fade: 0.0, source: face.source };
            b.lens(key, rect, radius, &glass);
        }
        Mode::Dark => {
            let fill = tokens.colour(if face.lifted { f.chip_hover_band } else { f.chip_band });
            let flat = tokens.glass(GlassTier::Flat, GlassSurface::Panel).tint;
            let glass = Glass {
                tint: fill.over(panel).into(),
                flat_tint: fill.over(flat).into(),
                highlight: tokens.colour(f.panel_highlight).into(),
                edge: tokens.colour(f.panel_edge).into(),
                edge_width: tokens.stroke.get(scene_style::StrokeRole::Hairline),
                source: face.source,
            };
            b.glass(key, rect, radius, &glass);
        }
    }
}

pub fn backdrop(tokens: &Tokens, styles: &FamilyStyles) -> Through {
    let g = &tokens.lens;
    let panel: Color = tokens.colour(styles.frame.panel_tint).into();
    Through::frosted(tokens.glass_saturation, 1.0).then(1.0, 1.0, panel).then(g.frost.saturation, g.frost.brightness, Color::TRANSPARENT)
}

pub fn chevron(b: &mut SceneBuilder, tokens: &Tokens, m: &Metrics, key: Key, left: f32, centre_y: f32) -> f32 {
    let rect = Rect::from_size(left, (centre_y - f32::midpoint(m.chevron, 0.0)).round(), m.chevron, m.chevron);
    draw_marks(b, key.child("chevron"), rect, Icon::ChevronDown, tokens.colour(m.chevron_ink).into());
    rect.x1
}
