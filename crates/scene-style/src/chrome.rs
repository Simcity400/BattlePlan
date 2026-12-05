use crate::ChromeStyle;

impl ChromeStyle {
    pub fn floating(self) -> Self {
        Self {
            button_band: self.menu_control_band,
            tab_track_band: self.menu_control_band,
            tab_selected_band: self.menu_selected_band,
            control_line: self.menu_control_line,
            switch_band: self.menu_switch_band,
            switch_on_band: self.menu_switch_on_band,
            switch_line: self.menu_switch_line,
            ..self
        }
    }
}
