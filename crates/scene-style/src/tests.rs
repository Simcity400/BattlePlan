use crate::colour::Colour;
use crate::theme::reference_value;
use crate::*;

fn hex(text: &str) -> Srgb8 {
    Srgb8::from_hex(text).unwrap()
}

fn round2(v: f32) -> f32 {
    (v * 100.0).round() / 100.0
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
    let dark = Theme::dark().colour();
    assert_eq!(dark.text_secondary.srgb, hex("#a2abb8"));
    assert_eq!(dark.backdrop_glow_a.srgb, hex("#5394ff"));
    assert_eq!(dark.backdrop_glow_a.alpha, 0.16);
    assert_eq!(dark.data_measure.srgb, Theme::dark().sequential().steps()[4].srgb);
    assert_eq!(Theme::light().colour().missing, Theme::light().colour().text_tertiary);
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
            assert!(i.worst <= i.worst_unsaturated && i.worst >= 4.5);
        }
        assert_eq!((round2(report.marks.worst_unsaturated), round2(report.marks.calm)), marks, "{mode:?}");
        assert!(report.marks.worst >= 3.0);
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
        assert_eq!(Theme::built_in(mode).series().len(), 20);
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
    let solved = crate::theme::solve_lightness(colours.text_tertiary.srgb, 0.6, &[calm], 4.5, true).unwrap();
    assert!(crate::gate::ink_worst(solved, 0.6, &[calm]) >= 4.5);
    assert!(crate::gate::ink_worst(solved, 1.0, &[calm]) > 4.6);
}

#[test]
fn the_gate_bounds_contrast_over_each_backdrop_light_alone() {
    let inputs = ThemeInputs { canvas: hex("#102030"), accent: hex("#000000"), glow: hex("#00ff00"), ..ThemeInputs::DARK };
    let refused = Theme::custom(inputs).unwrap_err();
    assert!(matches!(refused, ThemeError::MarkBelowGate { .. }), "{refused}");
}

#[test]
fn the_gate_refuses_a_measure_fill_that_cannot_be_seen() {
    let mut colours = *Theme::light().colour();
    colours.data_measure = Colour::opaque(hex("#e0e4ea"));
    let refused = crate::gate::check(&colours, Theme::light().series(), Mode::Light).unwrap_err();
    assert!(refused.to_string().contains("data-measure"), "{refused}");
    let inputs = ThemeInputs { accent: hex("#004455"), glow: hex("#ff00ff"), ..ThemeInputs::LIGHT };
    let refused = Theme::custom(inputs).unwrap_err();
    assert!(matches!(refused, ThemeError::MarkRoleBelowGate { role: ColourRole::DataMeasure, .. }), "{refused}");
}

#[test]
fn negative_figures_drawn_as_text_clear_the_text_gate() {
    for mode in [Mode::Dark, Mode::Light] {
        let theme = Theme::built_in(mode);
        assert!(ink(theme, ColourRole::TextNegative).worst >= 4.5, "{mode:?}");
    }
    let light = Theme::light().colour();
    assert_eq!((light.negative.srgb, light.text_negative.srgb), (hex("#cf3a35"), hex("#cd3834")));
    assert_eq!(Theme::dark().colour().text_negative.srgb, Theme::dark().colour().negative.srgb);
}

#[test]
fn a_floor_out_of_reach_one_way_is_solved_the_other_way() {
    let inputs = ThemeInputs { accent: hex("#aaaaaa"), ..ThemeInputs::LIGHT };
    let theme = Theme::custom(inputs).unwrap();
    let on_accent = theme.colour().text_on_accent.srgb;
    assert!(on_accent.oklch().l < inputs.accent.oklch().l);
    assert!(contrast_ratio(on_accent, inputs.accent) >= 4.5);
}

#[test]
fn the_order_of_colours_in_the_design_source_never_matters() {
    let early = [ColourRole::GlassPanel, ColourRole::SurfaceCanvas, ColourRole::TextPrimary];
    let order: Vec<_> = early.into_iter().chain(crate::generated::RESOLVE_ORDER.into_iter().filter(|r| !early.contains(r))).collect();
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
    assert_eq!((c.backdrop_glow_b.srgb, c.backdrop_glow_b.alpha), (inputs.glow, 0.10));
    assert_eq!(c.positive, Theme::dark().colour().positive);
    assert_ne!(c.glass_panel.srgb, Theme::dark().colour().glass_panel.srgb);
    assert!(ink(&theme, ColourRole::TextPrimary).calm >= 12.0);
    assert!(ink(&theme, ColourRole::TextSecondary).worst >= 6.0);
    assert!(ink(&theme, ColourRole::TextTertiary).worst >= 4.5);
    assert!(contrast_ratio(c.text_on_accent.srgb, c.accent.srgb) >= 4.5);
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
    let low = Theme::custom(ThemeInputs { contrast: 30.0, ..ThemeInputs::DARK }).unwrap_err();
    assert!(matches!(low, ThemeError::ContrastOutOfRange { .. }), "{low}");
    assert!(Theme::custom(ThemeInputs { contrast: f32::NAN, ..ThemeInputs::LIGHT }).is_err());
}

#[test]
fn lower_contrast_pulls_inks_and_hairlines_toward_the_canvas_but_keeps_text_readable() {
    for base in [ThemeInputs::DARK, ThemeInputs::LIGHT] {
        let full = Theme::custom(base).unwrap();
        let half = Theme::custom(ThemeInputs { contrast: 50.0, ..base }).unwrap();
        let (f, h) = (full.colour(), half.colour());
        let canvas = base.canvas;
        assert!(contrast_ratio(h.text_primary.srgb, canvas) < contrast_ratio(f.text_primary.srgb, canvas));
        assert_eq!(h.hairline.alpha, f.hairline.alpha * 0.5);
        assert_eq!(h.fill_control, f.fill_control);
        assert_eq!(h.accent, f.accent);
        assert_eq!(h.missing, h.text_tertiary, "{:?}", base.mode);
        assert_eq!((h.playhead.srgb, h.playhead.alpha), (h.text_primary.srgb, f.playhead.alpha), "{:?}", base.mode);
        for i in &half.gate_report().text {
            assert!(i.worst >= 4.5, "{:?} {}", base.mode, i.role.name());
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
        assert_eq!(t.stroke.hairline, 1.0);
        assert_eq!(t.stroke.series, one.stroke.series * factor);
        assert_eq!(t.space.md, one.space.md * factor);
        assert_eq!(t.radius.panel, one.radius.panel * factor);
        assert_eq!(t.type_scale.body.size, one.type_scale.body.size * factor);
        assert_eq!(t.type_scale.body.line_height, one.type_scale.body.line_height * factor);
        assert!(TypeRole::ALL.iter().all(|&r| t.type_scale.get(r).size >= t.type_min_size));
        assert_eq!(t.focus_ring.width, t.stroke.focus);
        let f = FamilyStyles::at(scale);
        assert_eq!(f.frame.header_height, f1.frame.header_height * factor);
        assert_eq!(f.frame.held_opacity, 0.55);
        assert_eq!(f.frame.held_badge_delay_ms, 400);
        assert_eq!(f.table.row_height.get(Density::Comfortable), f1.table.row_height.get(Density::Comfortable) * factor);
        assert_eq!(f.time_chart.y_tick_count, 4);
        assert_eq!(f.breakdown.child_tint_ratios, [0.12, 0.3]);
        assert_eq!(t.motion.axis.duration_ms, 320);
    }
    let s = Scale::new(1.5).unwrap();
    assert_eq!(s.hairline_centre(10.7), 10.5);
    assert_eq!(s.snap(10.7), 11.0);
    assert!(Scale::new(0.0).is_err() && Scale::new(f32::INFINITY).is_err());
}

#[test]
fn family_styles_name_their_token_roles() {
    let f = FamilyStyles::at(Scale::ONE);
    assert_eq!(f.table.figure_font, TypeRole::Data);
    assert_eq!(f.table.divider, ColourRole::Hairline);
    assert_eq!(f.table.rank_motion, FollowerRole::RankFollower);
    assert_eq!(f.time_chart.series_stroke, StrokeRole::Series);
    assert_eq!(f.heat_matrix.ramp, RampKind::Sequential);
    assert_eq!(f.bars.bar_radius, RadiusRole::Mark);
    assert_eq!(f.meter.fill, ColourRole::DataMeasure);
    assert_eq!(f.frame.panel_tint, ColourRole::GlassPanel);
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
    assert_eq!(div.at_signed(0.0).srgb, div.steps()[3].srgb);
}

#[test]
fn the_axis_follower_settles_as_the_boards_do() {
    let axis = Tokens::resolve(Theme::dark(), Scale::ONE).motion.axis;
    let spring = axis.spring().unwrap();
    assert_eq!(spring.omega, 5.8 / 0.32);
    let mut f = Follower { position: 1.0, velocity: 0.0 };
    for _ in 0..32 {
        f = spring.step(f, 0.0, 0.01);
    }
    let closed = (1.0 + 5.8_f32) * (-5.8_f32).exp();
    assert!((f.position - closed).abs() < 1e-4, "{} {closed}", f.position);
    assert!((axis.progress(axis.seconds()) - (1.0 - closed)).abs() < 1e-5);
    let hover = Tokens::resolve(Theme::dark(), Scale::ONE).motion.hover;
    assert!(hover.progress(0.0).abs() < 1e-6 && (hover.progress(hover.seconds()) - 1.0).abs() < 1e-6);
    assert!(hover.progress(hover.seconds() / 2.0) > 0.5);
    assert_eq!(Tokens::resolve(Theme::dark(), Scale::ONE).motion.instant.progress(0.0), 1.0);
}

#[test]
fn glass_tiers_give_the_renderer_its_recipe() {
    let t = Tokens::resolve(Theme::light(), Scale::new(2.0).unwrap());
    let full = t.glass(GlassTier::Full, GlassSurface::Panel);
    assert_eq!((full.tint, full.blur, full.saturation, full.radius), (t.colour.glass_panel, 56.0, 1.35, 20.0));
    assert_eq!((full.edge, full.edge_width, full.highlight), (t.colour.glass_edge, 1.0, t.colour.glass_highlight));
    let flat = t.glass(GlassTier::Flat, GlassSurface::Overlay);
    assert_eq!((flat.tint, flat.blur, flat.saturation), (t.colour.glass_overlay_flat, 0.0, 1.0));
    assert_eq!(flat.shadow, t.elevation.overlay);
    assert_eq!(t.elevation.overlay[1].spread, -28.0);
    let backdrop = t.backdrop();
    assert_eq!(backdrop.lights.map(|c| c.alpha), [0.11, 0.07]);
    assert_eq!((backdrop.bake_blur, backdrop.blend), (320.0, Blend::Srgb));
}

#[test]
fn colours_carry_srgb_and_linear_light() {
    let c = Colour::new(hex("#ffffff"), 0.5);
    assert_eq!(c.linear, [1.0, 1.0, 1.0]);
    assert_eq!(c.premultiplied_linear(), [0.5, 0.5, 0.5, 0.5]);
    assert!((Colour::opaque(hex("#808080")).linear[0] - 0.215_861).abs() < 1e-5);
    assert_eq!(hex("#5394FF").to_hex(), "#5394ff");
    assert!(Srgb8::from_hex("#12345").is_err() && Srgb8::from_hex("#12345g").is_err());
}

