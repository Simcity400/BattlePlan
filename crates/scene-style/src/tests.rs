use crate::colour::Colour;
use crate::generated::{
    BACKDROP_LIGHTS, COLOUR_SOURCES, CONTRAST_RANGE, GATE, GLASS_BLEND, GLASS_SATURATION, SPRING_OMEGA_SETTLE,
};
use crate::theme::{Source, reference_value};
use crate::*;

fn hex(text: &str) -> Srgb8 {
    Srgb8::from_hex(text).unwrap()
}

fn round2(v: f32) -> f32 {
    (v * 100.0).round() / 100.0
}

fn floor(mode: Mode, role: ColourRole) -> f32 {
    let index = match mode {
        Mode::Dark => 0,
        Mode::Light => 1,
    };
    match COLOUR_SOURCES[index][role as usize] {
        Source::Literal { rule, .. } => rule.floor.expect("the role has a floor").ratio as f32,
        _ => panic!("{} is not a literal role", role.name()),
    }
}

fn ink(theme: &Theme, role: ColourRole) -> InkContrast {
    *theme.gate_report().text.iter().find(|i| i.role == role).unwrap()
}

#[test]
fn built_in_themes_derive_exactly_the_approved_values() {
    for mode in [Mode::Dark, Mode::Light] {
        let theme = Theme::built_in(mode);
        for role in ColourRole::ALL {
            let want = reference_value(role, &ThemeInputs::reference(mode));
            let got = theme.colour().get(role);
            assert_eq!((got.srgb, got.alpha), (want.srgb, want.alpha), "{mode:?} {}", role.name());
        }
    }
}

#[test]
fn contrast_on_glass_agrees_with_the_design_direction() {
    let expected = [
        (Mode::Dark, ["#14171d", "#18202d", "#15191f"], [(13.97, 15.27), (7.08, 7.74), (5.02, 5.49)], (3.56, 3.89)),
        (Mode::Light, ["#f9f9fb", "#f0f4fa", "#fafbfc"], [(15.75, 16.59), (6.09, 6.42), (4.78, 5.04)], (3.13, 3.29)),
    ];
    let roles = [ColourRole::TextPrimary, ColourRole::TextSecondary, ColourRole::TextTertiary];
    for (mode, surfaces, inks, marks) in expected {
        let theme = Theme::built_in(mode);
        let report = theme.gate_report();
        let s = report.surfaces;
        assert_eq!([s.calm, s.lit, s.flat], surfaces.map(hex), "{mode:?}");
        for (role, (worst, calm)) in roles.into_iter().zip(inks) {
            let i = ink(theme, role);
            assert_eq!((round2(i.worst_unsaturated), round2(i.calm)), (worst, calm), "{mode:?} {}", role.name());
            assert!(i.worst <= i.worst_unsaturated && f64::from(i.worst) >= GATE.text);
        }
        assert_eq!((round2(report.marks.worst_unsaturated), round2(report.marks.calm)), marks, "{mode:?}");
        assert!(f64::from(report.marks.worst) >= GATE.marks);
    }
}

#[test]
fn palette_neighbours_stay_apart_and_only_three_slots_may_touch() {
    let expected = [(Mode::Dark, 8.7, 16.2, 9.5), (Mode::Light, 9.1, 17.1, 10.2)];
    for (mode, cvd, normal, touching) in expected {
        let p = Theme::built_in(mode).gate_report().palette;
        let one = |v: f32| (v * 10.0).round() / 10.0;
        assert_eq!((one(p.adjacent_cvd), one(p.adjacent_normal), one(p.touching_cvd)), (cvd, normal, touching), "{mode:?}");
        assert_eq!(p.touching_safe, 3, "{mode:?}");
        assert_eq!(Theme::built_in(mode).series().len(), SERIES_SLOTS);
    }
}

#[test]
fn a_palette_with_neighbours_too_alike_is_refused_by_name() {
    let mut slots = Theme::dark().series().colours().to_vec();
    slots[5] = slots[4];
    let palette = Palette::new(slots.try_into().unwrap());
    let refused = crate::gate::check(Theme::dark().colour(), &palette, Mode::Dark).unwrap_err();
    assert!(matches!(refused, ThemeError::SeriesTooClose { slots: (4, 5), .. }), "{refused}");
}

#[test]
fn the_gate_measures_a_translucent_ink_as_drawn_over_the_panel() {
    let mut colours = *Theme::dark().colour();
    colours.text_tertiary = colours.text_tertiary.with_alpha(0.6);
    let refused = crate::gate::check(&colours, Theme::dark().series(), Mode::Dark).unwrap_err();
    assert!(matches!(refused, ThemeError::TextBelowGate { role: ColourRole::TextTertiary, .. }), "{refused}");
    let calm = crate::gate::calm(|r| Theme::dark().colour().get(r));
    let solved = crate::theme::solve_lightness(colours.text_tertiary.srgb, 0.6, &[calm], GATE.text, true).unwrap();
    assert!(crate::gate::ink_worst(solved, 0.6, &[calm]) >= GATE.text);
    assert!(crate::gate::ink_worst(solved, 1.0, &[calm]) > crate::gate::ink_worst(solved, 0.6, &[calm]));
}

#[test]
fn the_gate_bounds_contrast_over_each_backdrop_light_alone() {
    let inputs = ThemeInputs { canvas: hex("#102030"), accent: hex("#000000"), glow: hex("#00ff00"), ..ThemeInputs::DARK };
    let refused = Theme::custom(inputs).unwrap_err();
    assert!(matches!(refused, ThemeError::MarkBelowGate { .. }), "{refused}");
}

#[test]
fn the_panel_bound_holds_for_partly_covered_lights() {
    let inputs = ThemeInputs { canvas: hex("#f5e1f3"), accent: hex("#91fb19"), glow: hex("#9c0c6f"), ..ThemeInputs::LIGHT };
    let theme = crate::theme::Derivation::new(inputs).run(&crate::generated::RESOLVE_ORDER).unwrap();
    let [b, a] = BACKDROP_LIGHTS;
    for cover_b in [0.0, 0.5, 1.0] {
        for cover_a in [0.0, 0.5, 1.0] {
            let mut c = *theme.colour();
            let (lb, la) = (c.get(b), c.get(a));
            for (role, light, cover) in [(b, lb, cover_b), (a, la, cover_a)] {
                let faded = light.with_alpha(light.alpha * cover);
                match role {
                    ColourRole::BackdropGlowA => c.backdrop_glow_a = faded,
                    ColourRole::BackdropGlowB => c.backdrop_glow_b = faded,
                    _ => unreachable!("the backdrop lights are the two glows"),
                }
            }
            let panels = crate::gate::PanelSurfaces::of(|r| c.get(r));
            for role in GATE.text_roles {
                let ink = theme.colour().get(role);
                let ratio = crate::gate::ink_worst(ink.srgb, ink.alpha, panels.all());
                assert!(ratio >= GATE.text, "{} {ratio} at {cover_b} {cover_a}", role.name());
            }
        }
    }
}

#[test]
fn the_gate_refuses_a_measure_fill_that_cannot_be_seen() {
    let mut colours = *Theme::light().colour();
    colours.data_measure = Colour::opaque(hex("#e0e4ea"));
    let refused = crate::gate::check(&colours, Theme::light().series(), Mode::Light).unwrap_err();
    assert!(refused.to_string().contains("data-measure"), "{refused}");
    let inputs = ThemeInputs { accent: hex("#004455"), glow: hex("#ff00ff"), ..ThemeInputs::LIGHT };
    let refused = Theme::custom(inputs).unwrap_err();
    assert!(
        matches!(refused, ThemeError::MarkBelowGate { .. } | ThemeError::MarkRoleBelowGate { role: ColourRole::DataMeasure, .. }),
        "{refused}"
    );
}

#[test]
fn every_role_a_widget_draws_as_text_or_a_mark_is_gated() {
    let text = [ColourRole::Missing, ColourRole::AccentInk, ColourRole::TextPositive, ColourRole::TextWarning];
    let marks = [ColourRole::Negative, ColourRole::Positive, ColourRole::Warning, ColourRole::Accent, ColourRole::FocusRing, ColourRole::Missing];
    for mode in [Mode::Dark, Mode::Light] {
        let theme = Theme::built_in(mode);
        let unseen = Colour::opaque(theme.gate_report().surfaces.calm);
        for role in text.into_iter().chain(marks) {
            let mut all = ColourRole::ALL.map(|r| theme.colour().get(r));
            all[role as usize] = unseen;
            let refused = crate::gate::check(&ColourRoles::from_array(all), theme.series(), mode).unwrap_err();
            let named = match refused {
                ThemeError::TextBelowGate { role: r, .. } | ThemeError::MarkRoleBelowGate { role: r, .. } => r == role,
                _ => false,
            };
            assert!(named, "{mode:?} {}: {refused}", role.name());
        }
    }
}

#[test]
fn the_report_names_the_weakest_mark_whether_a_role_or_a_slot() {
    let theme = Theme::custom(ThemeInputs { accent: hex("#004455"), ..ThemeInputs::LIGHT }).unwrap();
    let marks = theme.gate_report().marks;
    let measure = theme.colour().data_measure;
    let panels = crate::gate::PanelSurfaces::of(|r| theme.colour().get(r));
    let ratio = crate::gate::ink_worst(measure.srgb, measure.alpha, panels.all()) as f32;
    assert_eq!((marks.worst, marks.weakest), (ratio, WeakestMark::Role(ColourRole::DataMeasure)));
    assert!(matches!(Theme::dark().gate_report().marks.weakest, WeakestMark::Slot(_)));
}

#[test]
fn semantic_colours_drawn_as_text_clear_the_text_gate() {
    for mode in [Mode::Dark, Mode::Light] {
        let theme = Theme::built_in(mode);
        for role in [ColourRole::TextNegative, ColourRole::TextPositive, ColourRole::TextWarning] {
            assert!(f64::from(ink(theme, role).worst) >= GATE.text, "{mode:?} {}", role.name());
        }
    }
}

#[test]
fn a_floor_out_of_reach_one_way_is_solved_the_other_way() {
    let inputs = ThemeInputs { accent: hex("#888888"), ..ThemeInputs::LIGHT };
    assert!(contrast_ratio(Theme::light().colour().text_on_accent.srgb, inputs.accent) < floor(Mode::Light, ColourRole::TextOnAccent));
    let theme = Theme::custom(inputs).unwrap();
    let on_accent = theme.colour().text_on_accent.srgb;
    assert!(on_accent.oklch().l < inputs.accent.oklch().l);
    assert!(contrast_ratio(on_accent, inputs.accent) >= floor(Mode::Light, ColourRole::TextOnAccent));
}

#[test]
fn the_order_of_colours_in_the_design_source_never_matters() {
    let order = crate::generated::RESOLVE_ORDER_REVERSED;
    assert_ne!(order, crate::generated::RESOLVE_ORDER);
    for mode in [Mode::Dark, Mode::Light] {
        let theme = crate::theme::Derivation::new(ThemeInputs::reference(mode)).run(&order).unwrap();
        assert_eq!(theme.colour(), Theme::built_in(mode).colour(), "{mode:?}");
    }
}

#[test]
fn a_custom_theme_derives_from_its_inputs_and_clears_every_floor() {
    let inputs = ThemeInputs { canvas: hex("#14121b"), accent: hex("#f2a65a"), glow: hex("#d9826a"), ..ThemeInputs::DARK };
    let theme = Theme::custom(inputs).unwrap();
    let c = theme.colour();
    assert_eq!(c.surface_canvas.srgb, inputs.canvas);
    assert_eq!(c.accent.srgb, inputs.accent);
    let glow_b = reference_value(ColourRole::BackdropGlowB, &ThemeInputs::DARK);
    assert_eq!((c.backdrop_glow_b.srgb, c.backdrop_glow_b.alpha), (inputs.glow, glow_b.alpha));
    assert_eq!(c.positive, Theme::dark().colour().positive);
    assert_ne!(c.glass_panel.srgb, Theme::dark().colour().glass_panel.srgb);
    assert!(ink(&theme, ColourRole::TextPrimary).calm >= floor(Mode::Dark, ColourRole::TextPrimary));
    assert!(ink(&theme, ColourRole::TextSecondary).worst >= floor(Mode::Dark, ColourRole::TextSecondary));
    assert!(ink(&theme, ColourRole::TextTertiary).worst >= floor(Mode::Dark, ColourRole::TextTertiary));
    assert!(contrast_ratio(c.text_on_accent.srgb, c.accent.srgb) >= floor(Mode::Dark, ColourRole::TextOnAccent));
    let hue = |s: Srgb8| s.oklch().h;
    let turn = |a: f64, b: f64| (a - b).rem_euclid(360.0);
    let dark = Theme::dark().colour();
    let text_turn = turn(hue(c.text_primary.srgb), hue(dark.text_primary.srgb));
    let accent_turn = turn(hue(inputs.accent), hue(ThemeInputs::DARK.accent));
    assert!((text_turn - accent_turn).abs() < 10.0, "{text_turn} {accent_turn}");
    let ramp = theme.sequential().steps();
    assert!(ramp.iter().all(|s| turn(hue(s.srgb), hue(inputs.accent)).min(turn(hue(inputs.accent), hue(s.srgb))) < 8.0));
}

#[test]
fn a_custom_theme_that_cannot_hold_contrast_is_refused_with_its_reason() {
    let glaring = ThemeInputs { canvas: hex("#f4f4f4"), ..ThemeInputs::DARK };
    let refused = Theme::custom(glaring).unwrap_err();
    assert!(
        matches!(refused, ThemeError::FloorUnreachable { .. } | ThemeError::TextBelowGate { .. } | ThemeError::MarkBelowGate { .. }),
        "{refused}"
    );
    assert!(!refused.to_string().is_empty());
    let low = Theme::custom(ThemeInputs { contrast: CONTRAST_RANGE.0 - 1.0, ..ThemeInputs::DARK }).unwrap_err();
    assert!(matches!(low, ThemeError::ContrastOutOfRange { .. }), "{low}");
    assert!(Theme::custom(ThemeInputs { contrast: f32::NAN, ..ThemeInputs::LIGHT }).is_err());
}

#[test]
fn lower_contrast_pulls_inks_and_hairlines_toward_the_canvas_but_keeps_text_readable() {
    for base in [ThemeInputs::DARK, ThemeInputs::LIGHT] {
        let full = Theme::custom(base).unwrap();
        let least = CONTRAST_RANGE.0;
        let half = Theme::custom(ThemeInputs { contrast: least, ..base }).unwrap();
        let (f, h) = (full.colour(), half.colour());
        let canvas = base.canvas;
        assert!(contrast_ratio(h.text_primary.srgb, canvas) < contrast_ratio(f.text_primary.srgb, canvas));
        assert_eq!(h.hairline.alpha, f.hairline.alpha * (f64::from(least) / 100.0) as f32);
        assert_eq!(h.fill_control, f.fill_control);
        assert_eq!(h.accent, f.accent);
        assert_eq!(h.missing, h.text_tertiary, "{:?}", base.mode);
        assert_eq!((h.playhead.srgb, h.playhead.alpha), (h.text_primary.srgb, f.playhead.alpha), "{:?}", base.mode);
        for i in &half.gate_report().text {
            assert!(f64::from(i.worst) >= GATE.text, "{:?} {}", base.mode, i.role.name());
        }
    }
}

#[test]
fn tokens_resolve_for_any_interface_scale_with_device_hairlines() {
    let one = Tokens::resolve(Theme::dark(), Scale::ONE);
    let f1 = FamilyStyles::at(Scale::ONE);
    assert_eq!(Scale::new(1.5).unwrap().px(8.0), 12.0);
    for factor in [1.0, 1.25, 1.5, 1.75, 2.0] {
        let scale = Scale::new(factor).unwrap();
        let t = Tokens::resolve(Theme::dark(), scale);
        assert_eq!(t.stroke.hairline, one.stroke.hairline);
        assert_eq!(t.stroke.series, one.stroke.series * factor);
        assert_eq!(t.space.md, one.space.md * factor);
        assert_eq!(t.radius.panel, one.radius.panel * factor);
        assert_eq!(t.type_scale.body.size, one.type_scale.body.size * factor);
        assert_eq!(t.type_scale.body.line_height, one.type_scale.body.line_height * factor);
        assert!(TypeRole::ALL.iter().all(|&r| t.type_scale.get(r).size >= t.type_min_size));
        assert_eq!(t.focus_ring.width, t.stroke.focus);
        let f = FamilyStyles::at(scale);
        assert_eq!(f.frame.header_height, f1.frame.header_height * factor);
        assert_eq!(f.frame.held_opacity, f1.frame.held_opacity);
        assert_eq!(f.frame.held_badge_delay_ms, f1.frame.held_badge_delay_ms);
        assert_eq!(f.table.row_height.get(Density::Comfortable), f1.table.row_height.get(Density::Comfortable) * factor);
        assert_eq!(f.time_chart.y_tick_count, f1.time_chart.y_tick_count);
        assert_eq!(f.breakdown.child_tint_ratios, f1.breakdown.child_tint_ratios);
        assert_eq!(t.motion.axis.duration_ms, one.motion.axis.duration_ms);
    }
    let s = Scale::new(1.5).unwrap();
    assert_eq!(s.hairline_centre(10.7), 10.5);
    assert_eq!(s.snap(10.7), 11.0);
    assert!(Scale::new(0.0).is_err() && Scale::new(f32::INFINITY).is_err());
}

#[test]
fn ramps_interpolate_through_their_steps_in_oklab() {
    let ramp = Theme::dark().sequential();
    let steps = ramp.steps();
    for (i, step) in steps.iter().enumerate() {
        assert_eq!(ramp.at(i as f32 / (RAMP_STEPS - 1) as f32).srgb, step.srgb);
    }
    assert_eq!(ramp.at(-1.0).srgb, steps[0].srgb);
    assert_eq!(ramp.at(f32::NAN).srgb, steps[0].srgb);
    let half = ramp.at(0.5 / (RAMP_STEPS - 1) as f32).oklab();
    let (a, b) = (steps[0].oklab(), steps[1].oklab());
    for k in 0..3 {
        assert!((half[k] - (a[k] + b[k]) / 2.0).abs() < 0.004);
    }
    let div = Theme::light().diverging();
    assert_eq!(div.at_signed(0.0).srgb, div.steps()[(RAMP_STEPS - 1) / 2].srgb);
}

#[test]
fn the_axis_follower_settles_as_the_boards_do() {
    let axis = Tokens::resolve(Theme::dark(), Scale::ONE).motion.axis;
    let spring = axis.spring().unwrap();
    assert_eq!(spring.omega, SPRING_OMEGA_SETTLE / axis.seconds());
    let mut f = Follower { position: 1.0, velocity: 0.0 };
    for _ in 0..32 {
        f = spring.step(f, 0.0, axis.seconds() / 32.0);
    }
    let closed = (1.0 + SPRING_OMEGA_SETTLE) * (-SPRING_OMEGA_SETTLE).exp();
    assert!((f.position - closed).abs() < 1e-4, "{} {closed}", f.position);
    assert!((axis.progress(axis.seconds()) - (1.0 - closed)).abs() < 1e-5);
    let hover = Tokens::resolve(Theme::dark(), Scale::ONE).motion.hover;
    assert!(hover.progress(0.0).abs() < 1e-6 && (hover.progress(hover.seconds()) - 1.0).abs() < 1e-6);
    assert!(hover.progress(hover.seconds() / 2.0) > 0.5);
    assert_eq!(Tokens::resolve(Theme::dark(), Scale::ONE).motion.instant.progress(0.0), 1.0);
}

#[test]
fn glass_tiers_give_the_renderer_its_recipe() {
    let one = Tokens::resolve(Theme::light(), Scale::ONE);
    let t = Tokens::resolve(Theme::light(), Scale::new(2.0).unwrap());
    let full = t.glass(GlassTier::Full, GlassSurface::Panel);
    assert_eq!(
        (full.tint, full.blur, full.saturation, full.radius),
        (t.colour.glass_panel, one.blur.panel * 2.0, GLASS_SATURATION, one.radius.panel * 2.0)
    );
    assert_eq!((full.edge, full.edge_width, full.highlight), (t.colour.glass_edge, t.stroke.hairline, t.colour.glass_highlight));
    let flat = t.glass(GlassTier::Flat, GlassSurface::Overlay);
    assert_eq!((flat.tint, flat.blur, flat.saturation), (t.colour.glass_overlay_flat, 0.0, 1.0));
    assert_eq!(flat.shadow, t.elevation.overlay);
    assert_eq!(t.elevation.overlay[1].spread, one.elevation.overlay[1].spread * 2.0);
    let backdrop = t.backdrop();
    assert_eq!(backdrop.lights.map(|c| c.alpha), BACKDROP_LIGHTS.map(|r| reference_value(r, &ThemeInputs::LIGHT).alpha));
    assert_eq!((backdrop.bake_blur, backdrop.blend), (one.blur.backdrop_bake * 2.0, GLASS_BLEND));
}

#[test]
fn colours_carry_srgb_and_linear_light() {
    let c = Colour::new(hex("#ffffff"), 0.5);
    assert_eq!(c.linear, [1.0, 1.0, 1.0]);
    assert_eq!(c.premultiplied_linear(), [0.5, 0.5, 0.5, 0.5]);
    assert!((Colour::opaque(hex("#808080")).linear[0] - 0.215_861).abs() < 1e-5);
    assert_eq!(hex("#A1B2C3").to_hex(), "#a1b2c3");
    assert!(Srgb8::from_hex("#12345").is_err() && Srgb8::from_hex("#12345g").is_err());
}
