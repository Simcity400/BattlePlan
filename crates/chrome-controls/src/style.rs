use egui::{Margin, Stroke, TextStyle};
use scene_style::{ChromeStyle, ColourRole, FamilyStyles, Mode, Scale, SpaceRole, Theme, Tokens, TypeRole};

use crate::text::{colour, font_id, font_of, radius};

pub fn backdrop_veil(reach: f32) -> f32 {
    let c = FamilyStyles::at(Scale::ONE).chrome;
    c.backdrop_image_veil_min_opacity + (c.backdrop_image_veil_max_opacity - c.backdrop_image_veil_min_opacity) * reach
}

fn margin(tokens: &Tokens, x: SpaceRole, y: SpaceRole) -> Margin {
    let at = |role| tokens.space.get(role).round().clamp(0.0, f32::from(i8::MAX)) as i8;
    Margin::symmetric(at(x), at(y))
}

pub fn text_format(tokens: &Tokens, role: TypeRole, ink: egui::Color32) -> egui::TextFormat {
    let spec = tokens.type_scale.get(role);
    egui::TextFormat {
        font_id: font_id(tokens, role),
        extra_letter_spacing: spec.tracking,
        color: ink,
        coords: egui::epaint::text::VariationCoords::new([(b"wght", f32::from(spec.weight))]),
        ..Default::default()
    }
}

pub fn visuals(tokens: &Tokens, c: &ChromeStyle) -> egui::Visuals {
    let ink = |role| colour(tokens, role);
    let line = c.control_stroke;
    let mut visuals = if tokens.mode == Mode::Dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    visuals.override_text_color = Some(ink(ColourRole::TextPrimary));
    visuals.weak_text_color = Some(ink(c.quiet_ink));
    visuals.hyperlink_color = ink(ColourRole::AccentInk);
    visuals.warn_fg_color = ink(ColourRole::TextWarning);
    visuals.error_fg_color = ink(ColourRole::TextNegative);
    let chrome = chrome_fill(tokens);
    visuals.panel_fill = chrome;
    let popup = crate::menu::surface_frame(c, tokens, tokens.floating_material(scene_style::FloatingSurface::Hover));
    visuals.window_fill = popup.fill;
    visuals.window_stroke = popup.stroke;
    visuals.window_corner_radius = popup.corner_radius;
    visuals.menu_corner_radius = popup.corner_radius;
    visuals.popup_shadow = popup.shadow;
    visuals.extreme_bg_color = ink(c.button_band);
    visuals.text_edit_bg_color = Some(ink(c.button_band));
    visuals.faint_bg_color = ink(c.row_hover_band);
    visuals.code_bg_color = ink(c.button_band);
    visuals.selection.bg_fill = ink(c.row_selected_band);
    visuals.text_cursor.blink = false;
    visuals.selection.stroke = Stroke::new(c.focus_stroke, ink(c.focus_line));
    visuals.disabled_alpha = c.disabled_opacity;
    let control = radius(tokens, c.chip_radius);
    for (state, fill) in [
        (&mut visuals.widgets.noninteractive, chrome),
        (&mut visuals.widgets.inactive, ink(c.button_band)),
        (&mut visuals.widgets.hovered, ink(c.button_hover_band)),
        (&mut visuals.widgets.active, ink(c.button_press_band)),
        (&mut visuals.widgets.open, ink(c.button_press_band)),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = Stroke::new(line, ink(c.control_line));
        state.fg_stroke = Stroke::new(line, ink(c.button_ink));
        state.corner_radius = control;
        state.expansion = 0.0;
    }
    visuals.widgets.active.bg_stroke = Stroke::new(c.focus_stroke, ink(c.focus_line));
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(line, ink(c.divider_line));
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(line, ink(c.quiet_ink));
    visuals
}

pub fn egui_style(tokens: &Tokens, styles: &FamilyStyles, reduced: bool) -> egui::Style {
    let c = &styles.chrome;
    let mut style = egui::Style { visuals: visuals(tokens, c), ..egui::Style::default() };
    style.text_styles = [
        (TextStyle::Small, font_id(tokens, c.group_font)),
        (TextStyle::Body, font_id(tokens, TypeRole::Body)),
        (TextStyle::Button, font_id(tokens, c.button_font)),
        (TextStyle::Heading, font_id(tokens, c.heading_font)),
        (TextStyle::Monospace, font_of(tokens, &tokens.diagnostics)),
    ]
    .into();
    let spacing = &mut style.spacing;
    spacing.item_spacing = egui::vec2(c.button_gap, tokens.space.get(SpaceRole::Sm));
    spacing.button_padding = egui::vec2(c.button_pad_x, tokens.space.get(SpaceRole::Xs));
    spacing.window_margin = margin(tokens, SpaceRole::Lg, SpaceRole::Lg);
    spacing.menu_margin = margin(tokens, SpaceRole::Md, SpaceRole::Md);
    spacing.menu_width = c.menu_width;
    spacing.interact_size = egui::vec2(c.button_height, crate::metrics::button(c, crate::Density::Regular, crate::Size::Small).height);
    spacing.icon_width = styles.frame.icon_size;
    spacing.slider_width = c.menu_width;
    spacing.combo_width = c.combo_width;
    spacing.text_edit_width = c.menu_width;
    style.animation_time = if reduced { 0.0 } else { tokens.motion.hover.seconds() };
    if reduced {
        style.scroll_animation = egui::style::ScrollAnimation::none();
    }
    let bar = egui::style::ScrollStyle { bar_width: c.scroll_bar_width, ..egui::style::ScrollStyle::floating() };
    style.spacing.scroll = bar;
    style
}

pub fn paint(colour: scene_style::Colour) -> egui::Color32 {
    egui::Color32::from_rgba_unmultiplied(colour.srgb.r, colour.srgb.g, colour.srgb.b, scene_style::pack_alpha(colour.alpha))
}

pub fn shadow_of(layer: &scene_style::ShadowLayer) -> egui::Shadow {
    let whole = |v: f32| v.round().clamp(0.0, f32::from(u8::MAX)) as u8;
    egui::Shadow {
        offset: [layer.x.round().clamp(f32::from(i8::MIN), f32::from(i8::MAX)) as i8, layer.y.round().clamp(f32::from(i8::MIN), f32::from(i8::MAX)) as i8],
        blur: whole(layer.blur),
        spread: whole(layer.spread),
        color: paint(layer.colour),
    }
}

pub(crate) fn control_shadow(painter: &egui::Painter, tokens: &Tokens, rect: egui::Rect, corner: egui::CornerRadius) {
    let shadow = shadow_of(&crate::scene::control_shadow(tokens));
    painter.add(shadow.as_shape(rect, corner));
}

pub fn chrome_fill(tokens: &Tokens) -> egui::Color32 {
    let surface = scene_style::GlassSurface::Chrome;
    let tier = if tokens.material(surface).solid { scene_style::GlassTier::Solid } else { scene_style::GlassTier::Flat };
    paint(tokens.glass(tier, surface).tint)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapSizes {
    pub spinner_box: f32,
    pub opening_drop: f32,
    pub notice_inset: f32,
    pub notice_height_ratio: f32,
    pub notice_radius: f32,
    pub notice_pad: f32,
    pub notice_list_reserve: f32,
    pub notice_list_min_height: f32,
    pub hud_min_scale_ratio: f32,
    pub hud_bottom: f32,
    pub hud_stack_gap: f32,
    pub hud_pill_text_min_width: f32,
    pub hud_dot_radius: f32,
    pub hud_card_two_column_min_width: f32,
    pub hud_card_pad: f32,
    pub hud_card_column_gap: f32,
    pub hud_card_row_gap: f32,
    pub hud_card_row_height: f32,
    pub hud_card_key_column: f32,
    pub hud_card_label_column: f32,
    pub hud_card_max_width: f32,
    pub hud_card_edge: f32,
    pub hud_card_min_width: f32,
    pub hud_card_head_height: f32,
    pub hud_card_head_gap: f32,
    pub hud_card_radius: f32,
    pub hud_card_metric_gap: f32,
    pub hud_card_title_gap: f32,
    pub hud_card_dot_slot: f32,
    pub hud_card_dot_drop: f32,
    pub hud_card_subtitle_min_width: f32,
    pub hud_card_columns_count: usize,
    pub hud_key_height: f32,
    pub hud_key_pad_x: f32,
    pub hud_key_min_width: f32,
    pub hud_key_radius: f32,
    pub hud_key_gap: f32,
    pub hud_note_lead: f32,
    pub hud_note_gap: f32,
    pub hud_label_gap: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Overlay {
    pub plate: egui::Color32,
    pub border: egui::Color32,
    pub divider: egui::Color32,
    pub ink: egui::Color32,
    pub quiet_ink: egui::Color32,
    pub key_fill: egui::Color32,
    pub key_border: egui::Color32,
    pub warning_mark: egui::Color32,
    pub warning_ink: egui::Color32,
    pub error_ink: egui::Color32,
    pub title_size: f32,
    pub body_size: f32,
    pub label_size: f32,
    pub pill_pad_x: f32,
    pub pill_pad_y: f32,
    pub pill_radius: f32,
    pub pill_height: f32,
    pub fade_in: f64,
    pub fade_out: f64,
    pub reduced: bool,
    pub sizes: MapSizes,
}

pub fn standalone_look() -> (Tokens, FamilyStyles) {
    let scale = Scale::new(1.0).expect("unit scale");
    (Tokens::resolve(Theme::dark(), scale), FamilyStyles::at(scale))
}

impl Overlay {
    pub fn from_theme(tokens: &Tokens, styles: &FamilyStyles, reduced: bool) -> Self {
        let c = &styles.chrome;
        let plate = colour(tokens, c.overlay_plate);
        let ink = colour(tokens, c.overlay_ink);
        Self {
            plate,
            border: colour(tokens, c.overlay_edge),
            divider: colour(tokens, c.divider_line),
            ink,
            quiet_ink: colour(tokens, c.overlay_quiet_ink),
            key_fill: colour(tokens, c.button_band),
            key_border: colour(tokens, c.control_line),
            warning_mark: colour(tokens, c.warning_mark),
            warning_ink: colour(tokens, c.warning_ink),
            error_ink: colour(tokens, c.negative_ink),
            title_size: tokens.type_scale.get(TypeRole::BodyStrong).size,
            body_size: tokens.type_scale.get(TypeRole::Body).size,
            label_size: tokens.type_scale.get(TypeRole::Label).size,
            pill_pad_x: c.notice_pad_x,
            pill_pad_y: c.popover_compact_pad,
            pill_radius: tokens.radius.get(c.overlay_radius),
            pill_height: c.button_small_height,
            fade_in: f64::from(tokens.motion.overlay_in.seconds()),
            fade_out: f64::from(tokens.motion.overlay_out.seconds()),
            reduced,
            sizes: MapSizes {
                spinner_box: c.map_spinner_box,
                opening_drop: c.map_opening_drop,
                notice_inset: c.map_notice_inset,
                notice_height_ratio: c.map_notice_height_ratio,
                notice_radius: c.map_notice_radius,
                notice_pad: c.map_notice_pad,
                notice_list_reserve: c.map_notice_list_reserve,
                notice_list_min_height: c.map_notice_list_min_height,
                hud_min_scale_ratio: c.map_hud_min_scale_ratio,
                hud_bottom: c.map_hud_bottom,
                hud_stack_gap: c.map_hud_stack_gap,
                hud_pill_text_min_width: c.map_hud_pill_text_min_width,
                hud_dot_radius: c.map_hud_dot_radius,
                hud_card_two_column_min_width: c.map_hud_card_two_column_min_width,
                hud_card_pad: c.map_hud_card_pad,
                hud_card_column_gap: c.map_hud_card_column_gap,
                hud_card_row_gap: c.map_hud_card_row_gap,
                hud_card_row_height: c.map_hud_card_row_height,
                hud_card_key_column: c.map_hud_card_key_column,
                hud_card_label_column: c.map_hud_card_label_column,
                hud_card_max_width: c.map_hud_card_max_width,
                hud_card_edge: c.map_hud_card_edge,
                hud_card_min_width: c.map_hud_card_min_width,
                hud_card_head_height: c.map_hud_card_head_height,
                hud_card_head_gap: c.map_hud_card_head_gap,
                hud_card_radius: c.map_hud_card_radius,
                hud_card_metric_gap: c.map_hud_card_metric_gap,
                hud_card_title_gap: c.map_hud_card_title_gap,
                hud_card_dot_slot: c.map_hud_card_dot_slot,
                hud_card_dot_drop: c.map_hud_card_dot_drop,
                hud_card_subtitle_min_width: c.map_hud_card_subtitle_min_width,
                hud_card_columns_count: c.map_hud_card_columns_count as usize,
                hud_key_height: c.map_hud_key_height,
                hud_key_pad_x: c.map_hud_key_pad_x,
                hud_key_min_width: c.map_hud_key_min_width,
                hud_key_radius: c.map_hud_key_radius,
                hud_key_gap: c.map_hud_key_gap,
                hud_note_lead: c.map_hud_note_lead,
                hud_note_gap: c.map_hud_note_gap,
                hud_label_gap: c.map_hud_label_gap,
            },
        }
    }
}

impl Default for Overlay {
    fn default() -> Self {
        let (tokens, styles) = standalone_look();
        Self::from_theme(&tokens, &styles, false)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExportPlates {
    pub banner: egui::Color32,
    pub banner_text: egui::Color32,
    pub plate: egui::Color32,
    pub plate_edge: egui::Color32,
    pub text: egui::Color32,
    pub cut: egui::Color32,
    pub cut_text: egui::Color32,
    pub card: egui::Color32,
    pub card_dates: egui::Color32,
    pub card_detail: egui::Color32,
    pub banner_text_size: f32,
    pub banner_pad_x: f32,
    pub banner_pad_y: f32,
    pub date_text_size: f32,
    pub date_pad_x: f32,
    pub date_pad_y: f32,
    pub date_margin: f32,
    pub date_below_banner: f32,
    pub plate_radius: f32,
    pub cut_text_size: f32,
    pub cut_pad_x: f32,
    pub cut_pad_y: f32,
    pub cut_min_left: f32,
    pub cut_bottom: f32,
    pub card_width_ratio: f32,
    pub card_min_width: f32,
    pub card_heading_text_size: f32,
    pub card_dates_text_size: f32,
    pub card_detail_text_size: f32,
    pub card_gap: f32,
    pub card_min_top: f32,
    pub card_min_left: f32,
}

impl ExportPlates {
    pub fn from_theme(tokens: &Tokens, styles: &FamilyStyles) -> Self {
        let (c, f) = (&styles.chrome, &styles.frame);
        let band = tokens.colour(c.notice_band);
        let notice = paint(band.with_alpha(band.alpha * c.notice_opacity));
        Self {
            banner: notice,
            banner_text: colour(tokens, c.notice_ink),
            plate: colour(tokens, f.state_plate),
            plate_edge: colour(tokens, c.overlay_edge),
            text: colour(tokens, f.state_title_ink),
            cut: notice,
            cut_text: colour(tokens, c.notice_ink),
            card: paint(scene_controls::paint::canvas(tokens)),
            card_dates: colour(tokens, c.shell_quiet_ink),
            card_detail: colour(tokens, c.shell_faint_ink),
            banner_text_size: c.map_export_banner_text_size,
            banner_pad_x: c.map_export_banner_pad_x,
            banner_pad_y: c.map_export_banner_pad_y,
            date_text_size: c.map_export_date_text_size,
            date_pad_x: c.map_export_date_pad_x,
            date_pad_y: c.map_export_date_pad_y,
            date_margin: c.map_export_date_margin,
            date_below_banner: c.map_export_date_below_banner,
            plate_radius: c.map_export_plate_radius,
            cut_text_size: c.map_export_cut_text_size,
            cut_pad_x: c.map_export_cut_pad_x,
            cut_pad_y: c.map_export_cut_pad_y,
            cut_min_left: c.map_export_cut_min_left,
            cut_bottom: c.map_export_cut_bottom,
            card_width_ratio: c.map_export_card_width_ratio,
            card_min_width: c.map_export_card_min_width,
            card_heading_text_size: c.map_export_card_heading_text_size,
            card_dates_text_size: c.map_export_card_dates_text_size,
            card_detail_text_size: c.map_export_card_detail_text_size,
            card_gap: c.map_export_card_gap,
            card_min_top: c.map_export_card_min_top,
            card_min_left: c.map_export_card_min_left,
        }
    }
}

impl Default for ExportPlates {
    fn default() -> Self {
        let (tokens, styles) = standalone_look();
        Self::from_theme(&tokens, &styles)
    }
}
