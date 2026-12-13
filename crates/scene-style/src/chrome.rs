use crate::ChromeStyle;

impl ChromeStyle {
    pub fn floating(self) -> Self {
        Self {
            button_band: self.menu_control_band,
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
    fn floating_controls_share_page_outlines_and_keep_the_switch_accent_in_both_schemes() {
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
        assert_eq!(dark.colour(floating.control_line), dark.colour(page.control_line));
        assert!(dark.colour(floating.control_line).alpha > 0.0);
        assert_eq!(dark.colour(floating.switch_line).alpha, 0.0);
        for theme in [Theme::light(), Theme::dark(), &custom] {
            let tokens = Tokens::resolve(theme, Scale::ONE);
            assert_eq!(tokens.colour(floating.switch_on_band), tokens.colour(ColourRole::Accent));
            for c in [&page, &floating] {
                let track = tokens.colour(c.tab_track_band).over(tokens.colour(c.overlay_ground));
                let selected = tokens.colour(c.tab_selected_band).over(track);
                assert_ne!(selected.srgb, track.srgb, "the selected segment stands out from its track");
            }
        }
    }
}
