use scene_style::{ChromeStyle, TypeRole};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Density {
    #[default]
    Regular,
    Menu,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Switch {
    pub width: f32,
    pub height: f32,
    pub knob: f32,
    pub inset: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Control {
    pub height: f32,
    pub pad_x: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment {
    pub face: f32,
    pub pad_x: f32,
    pub track_pad: f32,
    pub gap: f32,
}

impl Segment {
    pub fn track(&self) -> f32 {
        self.face + self.track_pad + self.track_pad
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IconButton {
    pub hit: f32,
    pub glyph: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row {
    pub height: f32,
    pub tight: f32,
    pub pad_x: f32,
    pub pad_y: f32,
    pub gap: f32,
    pub label: TypeRole,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slider {
    pub width: f32,
    pub height: f32,
    pub thumb: f32,
    pub track: f32,
    pub readout: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Keycap {
    pub height: f32,
    pub min_width: f32,
    pub pad_x: f32,
    pub gap: f32,
    pub alternative_gap: f32,
    pub field_width: f32,
    pub font: TypeRole,
    pub arrow_font: TypeRole,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonSize {
    Regular,
    Small,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Menu {
    pub row_height: f32,
    pub pad_x: f32,
    pub pad_y: f32,
    pub gap: f32,
    pub icon: f32,
    pub pad: f32,
    pub popover_pad: f32,
    pub compact_pad: f32,
    pub picker_pad: f32,
    pub picker_row_height: f32,
    pub heading_height: f32,
}

pub fn menu(c: &ChromeStyle, density: Density) -> Menu {
    match density {
        Density::Regular => Menu {
            row_height: c.menu_row_min_height,
            pad_x: c.menu_row_pad_x,
            pad_y: c.menu_row_pad_y,
            gap: c.menu_row_gap,
            icon: c.menu_icon_size,
            pad: c.menu_pad,
            popover_pad: c.popover_pad,
            compact_pad: c.popover_compact_pad,
            picker_pad: c.picker_pad,
            picker_row_height: c.picker_row_height,
            heading_height: c.popover_heading_height,
        },
        Density::Menu => Menu {
            row_height: c.widget_menu_row_height,
            pad_x: c.widget_menu_row_pad_x,
            pad_y: c.widget_menu_row_pad_y,
            gap: c.widget_menu_row_gap,
            icon: c.widget_menu_icon_size,
            pad: c.widget_menu_pad,
            popover_pad: c.widget_menu_pad,
            compact_pad: c.widget_menu_pad,
            picker_pad: c.widget_menu_pad,
            picker_row_height: c.widget_menu_row_height,
            heading_height: c.widget_heading_height,
        },
    }
}

pub fn switch(c: &ChromeStyle) -> Switch {
    Switch { width: c.switch_width, height: c.switch_height, knob: c.switch_knob_size, inset: c.switch_knob_inset }
}

pub fn field(c: &ChromeStyle, density: Density) -> Control {
    match density {
        Density::Regular => Control { height: c.field_height, pad_x: c.field_pad_x },
        Density::Menu => Control { height: c.widget_control_height, pad_x: c.widget_control_pad_x },
    }
}

pub fn button(c: &ChromeStyle, density: Density, size: ButtonSize) -> Control {
    match (density, size) {
        (_, ButtonSize::Regular) => Control { height: c.button_height, pad_x: c.button_pad_x },
        (Density::Regular, ButtonSize::Small) => Control { height: c.button_small_height, pad_x: c.button_small_pad_x },
        (Density::Menu, ButtonSize::Small) => Control { height: c.widget_control_height, pad_x: c.widget_control_pad_x },
    }
}

pub fn segment(c: &ChromeStyle, density: Density) -> Segment {
    match density {
        Density::Regular => Segment { face: c.segment_height, pad_x: c.tab_pad_x, track_pad: c.segment_track_pad, gap: c.tab_gap },
        Density::Menu => Segment { face: c.widget_tab_height, pad_x: c.widget_tab_pad_x, track_pad: c.widget_tab_track_pad, gap: c.tab_gap },
    }
}

pub fn icon_button(c: &ChromeStyle, density: Density) -> IconButton {
    match density {
        Density::Regular => IconButton { hit: c.popover_action_size, glyph: c.popover_small_icon_size },
        Density::Menu => IconButton { hit: c.widget_action_size, glyph: c.widget_menu_icon_size },
    }
}

pub fn zoom(c: &ChromeStyle) -> IconButton {
    IconButton { hit: c.line_zoom_button_size, glyph: c.line_zoom_glyph_size }
}

pub fn caption(c: &ChromeStyle) -> IconButton {
    IconButton { hit: c.caption_width, glyph: c.caption_glyph_size }
}

pub fn shell_icon_button(c: &ChromeStyle) -> IconButton {
    IconButton { hit: c.gear_size, glyph: c.gear_glyph_size }
}

pub fn row(c: &ChromeStyle, density: Density) -> Row {
    match density {
        Density::Regular => Row { height: c.settings_row_min_height, tight: c.settings_row_tight_height, pad_x: c.settings_row_pad_x, pad_y: c.settings_row_pad_y, gap: c.menu_row_gap, label: c.row_label_font },
        Density::Menu => Row { height: c.widget_settings_row_height, tight: c.widget_settings_row_height, pad_x: c.widget_menu_row_pad_x, pad_y: 0.0, gap: c.widget_menu_row_gap, label: c.widget_row_label_font },
    }
}

pub fn slider(c: &ChromeStyle, density: Density) -> Slider {
    let width = match density {
        Density::Regular => c.settings_slider_width,
        Density::Menu => c.widget_slider_width,
    };
    Slider { width, height: c.switch_height, thumb: c.slider_thumb_size, track: c.slider_track_height, readout: c.settings_readout_width }
}

pub fn keycap(c: &ChromeStyle, density: Density) -> Keycap {
    match density {
        Density::Regular => Keycap { height: c.keycap_height, min_width: c.keycap_min_width, pad_x: c.keycap_pad_x, gap: c.keycap_gap, alternative_gap: c.keycap_alternative_gap, field_width: c.keycap_field_width, font: c.keycap_font, arrow_font: c.keycap_arrow_font },
        Density::Menu => Keycap { height: c.keycap_menu_height, min_width: c.keycap_menu_min_width, pad_x: c.keycap_pad_x, gap: c.keycap_gap, alternative_gap: c.keycap_alternative_gap, field_width: c.keycap_field_width, font: c.keycap_menu_font, arrow_font: c.keycap_menu_font },
    }
}
