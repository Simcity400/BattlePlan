use scene_style::{ChromeStyle, ColourRole, FrameStyle, Tokens, TypeRole};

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
    pub lifted_ink: ColourRole,
    pub held_ink: ColourRole,
    pub resting_plate: bool,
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
        lifted_ink: c.shell_ink,
        held_ink: c.shell_quiet_ink,
        resting_plate: true,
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
        lifted_ink: f.chip_lifted_ink,
        held_ink: f.chip_held_ink,
        resting_plate: f.show_resting_chip_plate,
    }
}

pub fn label_ink(m: &Metrics, lifted: bool, held: bool) -> ColourRole {
    match (held, lifted) {
        (true, _) => m.held_ink,
        (false, true) => m.lifted_ink,
        (false, false) => m.ink,
    }
}

pub fn plated(m: &Metrics, lifted: bool) -> bool {
    lifted || m.resting_plate
}
