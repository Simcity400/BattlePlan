use crate::ChromeStyle;

impl ChromeStyle {
    pub fn floating(self) -> Self {
        Self {
            button_band: self.menu_control_band,
            tab_track_band: self.menu_control_band,
            tab_selected_band: self.menu_selected_band,
            control_line: self.menu_control_line,
            switch_band: self.menu_switch_band,
            switch_line: self.menu_switch_line,
            ..self
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::*;

    fn hex(text: &str) -> Srgb8 {
        Srgb8::from_hex(text).unwrap()
    }

    #[test]
    fn floating_controls_draw_as_the_page_s_in_light_and_without_outlines_in_dark() {
        let page = FamilyStyles::at(Scale::ONE).chrome;
        let floating = page.floating();
        let swapped = |c: &ChromeStyle| [c.button_band, c.tab_track_band, c.tab_selected_band, c.control_line, c.switch_band, c.switch_line];
        let custom = Theme::custom(ThemeInputs { accent: hex("#2f7d4f"), contrast: 90.0, ..ThemeInputs::reference(Mode::Light) }).expect("a green light theme derives");
        for theme in [Theme::light(), &custom] {
            let light = Tokens::resolve(theme, Scale::ONE);
            for (on_page, on_menu) in swapped(&page).into_iter().zip(swapped(&floating)) {
                assert_eq!(light.colour(on_menu), light.colour(on_page), "{on_menu:?} draws in a light menu as {on_page:?} draws on the page");
            }
        }
        let dark = Tokens::resolve(Theme::dark(), Scale::ONE);
        for line in [floating.control_line, floating.switch_line] {
            assert_eq!(dark.colour(line).alpha, 0.0, "{line:?} draws no outline in a dark menu");
        }
        assert_eq!(dark.colour(floating.switch_on_band), dark.colour(page.switch_on_band), "a dark menu's switch is on in the page's switch fill");
        let light = Tokens::resolve(Theme::light(), Scale::ONE);
        assert_eq!(dark.colour(page.switch_on_band).srgb, light.colour(ColourRole::Accent).srgb, "a dark switch is on in the light theme's deeper accent, not dark's lighter one");
    }
}
