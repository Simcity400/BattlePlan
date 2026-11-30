use crate::colour::Colour;
use crate::gate::{Panel, PanelSurfaces};
use crate::generated::{
    BACKDROP_CANVAS, BACKDROP_LIGHTS, COLOUR_SOURCES, CONTRAST_RANGE, GATE, GLASS_BLEND, GLASS_EDGE, GLASS_EDGE_WIDTH,
    GLASS_HIGHLIGHT, GLASS_PANEL, GLASS_SATURATION, SPRING_OMEGA_SETTLE,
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

struct Approved {
    mode: Mode,
    canvas: &'static str,
    lights: [(&'static str, f64); 2],
    tint: (&'static str, f64),
    flat_tint: (&'static str, f64),
    inks: [&'static str; 3],
    series: [&'static str; 20],
}

const APPROVED_DARK: Approved = Approved {
    mode: Mode::Dark,
    canvas: "#0b0d11",
    lights: [("#3a7bd5", 0.10), ("#5394ff", 0.16)],
    tint: ("#171b22", 0.72),
    flat_tint: ("#15191f", 0.97),
    inks: ["#e9edf3", "#a2abb8", "#868f9c"],
    series: [
        "#3d8bf0", "#2c9e48", "#e0609a", "#9aa526", "#9a86f0", "#e85556", "#2aa5c9", "#e8743b", "#14a383", "#c89400",
        "#bf5542", "#0084c3", "#009360", "#6371cc", "#b36300", "#a559a4", "#917900", "#bd516a", "#0090a1", "#62891b",
    ],
};

const APPROVED_LIGHT: Approved = Approved {
    mode: Mode::Light,
    canvas: "#eceef2",
    lights: [("#7aa7f0", 0.11), ("#1f66e0", 0.07)],
    tint: ("#ffffff", 0.66),
    flat_tint: ("#fafbfc", 0.97),
    inks: ["#161a21", "#545c69", "#646c79"],
    series: [
        "#2672d9", "#1f8a3a", "#d4508c", "#7a8a10", "#6a52d6", "#d93d3e", "#1891b5", "#e0652a", "#0e977a", "#a87900",
        "#9a3322", "#00629f", "#00804f", "#4650a8", "#904200", "#833882", "#7f6700", "#982f4c", "#008a9b", "#436800",
    ],
};

impl Approved {
    fn colours(&self) -> ColourRoles {
        let spec = GLASS_PANEL.spec();
        let with = |(text, alpha): (&str, f64)| Colour::new(hex(text), alpha as f32);
        let ink = |i: usize| Colour::opaque(hex(self.inks[i]));
        ColourRoles::from_array(ColourRole::ALL.map(|r| match BACKDROP_LIGHTS.iter().position(|&light| light == r) {
            _ if r == BACKDROP_CANVAS => Colour::opaque(hex(self.canvas)),
            _ if r == spec.tint => with(self.tint),
            _ if r == spec.flat_tint => with(self.flat_tint),
            Some(i) => with(self.lights[i]),
            None if r == ColourRole::TextSecondary => ink(1),
            None if r == ColourRole::TextTertiary => ink(2),
            None => ink(0),
        }))
    }

    fn series(&self) -> Palette {
        let slots: Vec<Colour> = self.series.iter().map(|s| Colour::opaque(hex(s))).collect();
        Palette::new(slots.try_into().unwrap())
    }

    fn report(&self) -> GateReport {
        crate::gate::check(&self.colours(), &self.series(), self.mode).unwrap()
    }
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
        (APPROVED_DARK, ["#14171d", "#18202d", "#15191f"], [(13.97, 15.27), (7.08, 7.74), (5.02, 5.49)], (3.56, 3.89)),
        (APPROVED_LIGHT, ["#f9f9fb", "#f0f4fa", "#fafbfc"], [(15.75, 16.59), (6.09, 6.42), (4.78, 5.04)], (3.13, 3.29)),
    ];
    let roles = [ColourRole::TextPrimary, ColourRole::TextSecondary, ColourRole::TextTertiary];
    for (a, surfaces, inks, marks) in expected {
        let report = a.report();
        let s = report.surfaces;
        assert_eq!([s.calm, s.lit, s.flat], surfaces.map(hex), "{:?}", a.mode);
        for (role, (worst, calm)) in roles.into_iter().zip(inks) {
            let i = report.text.iter().find(|i| i.role == role).unwrap();
            assert_eq!((round2(i.worst_unsaturated), round2(i.calm)), (worst, calm), "{:?} {}", a.mode, role.name());
        }
        assert_eq!((round2(report.marks.worst_unsaturated), round2(report.marks.calm)), marks, "{:?}", a.mode);
    }
}

#[test]
fn palette_neighbours_stay_apart_and_only_three_slots_may_touch() {
    let expected = [(APPROVED_DARK, 8.7, 16.2, 9.5), (APPROVED_LIGHT, 9.1, 17.1, 10.2)];
    for (a, cvd, normal, touching) in expected {
        let p = a.report().palette;
        let one = |v: f32| (v * 10.0).round() / 10.0;
        assert_eq!((one(p.adjacent_cvd), one(p.adjacent_normal), one(p.touching_cvd)), (cvd, normal, touching), "{:?}", a.mode);
        assert_eq!(p.touching_safe, 3, "{:?}", a.mode);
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
    let solved = crate::theme::solve_lightness(colours.text_tertiary.srgb, 0.6, &[[calm; 2]], GATE.text, true).unwrap();
    assert!(crate::gate::ink_worst(solved, 0.6, &[[calm; 2]]) >= GATE.text);
    assert!(crate::gate::ink_worst(solved, 1.0, &[[calm; 2]]) > crate::gate::ink_worst(solved, 0.6, &[[calm; 2]]));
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
    let panel = Panel::of(|r| theme.colour().get(r));
    for cover in coverages(&[0.0, 0.5, 1.0]) {
        for role in GATE.text_roles {
            let ratio = measured(theme.colour().get(role), &panel, &cover);
            assert!(ratio >= GATE.text, "{} {ratio} at {cover:?}", role.name());
        }
    }
}

fn coverages(steps: &[f64]) -> Vec<Vec<f64>> {
    let n = BACKDROP_LIGHTS.len();
    (0..steps.len().pow(n as u32)).map(|pick| (0..n).map(|i| steps[pick / steps.len().pow(i as u32) % steps.len()]).collect()).collect()
}

fn measured(ink: Colour, panel: &Panel, cover: &[f64]) -> f64 {
    crate::gate::ink_worst(ink.srgb, ink.alpha, &panel.drawn(|i| cover[i]).map(|s| [s; 2]))
}

#[test]
fn a_translucent_ink_never_measures_below_the_gate_bound_at_any_coverage() {
    let panel = Panel {
        canvas: Colour::opaque(hex("#200020")),
        lights: std::array::from_fn(|i| if i == 0 { Colour::new(hex("#357ab0"), 0.16) } else { Colour::new(hex("#3a7bd5"), 0.0) }),
        tint: Colour::new(hex("#171b22"), 0.5),
        flat_tint: Colour::new(hex("#15191f"), 0.97),
    };
    let focus = Colour::new(hex("#9ef433"), 0.4);
    let bound = crate::gate::ink_worst(focus.srgb, focus.alpha, PanelSurfaces::over(&panel).all());
    for cover in coverages(&[0.0, 0.15, 0.5, 1.0]) {
        let ratio = measured(focus, &panel, &cover);
        assert!(ratio >= bound, "{ratio} below the bound {bound} at {cover:?}");
    }
}

#[test]
fn no_gated_role_measures_below_its_reported_worst_at_any_coverage() {
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    let mut themes = vec![Theme::dark().clone(), Theme::light().clone()];
    for _ in 0..400 {
        let base = if next() < 0.5 { ThemeInputs::DARK } else { ThemeInputs::LIGHT };
        let mut channel = |from: f64, span: f64| {
            let mut c = || (from + next() * span) as u8;
            Srgb8::new(c(), c(), c())
        };
        let canvas = if base.mode == Mode::Dark { channel(0.0, 48.0) } else { channel(208.0, 47.0) };
        let (accent, glow) = (channel(0.0, 255.0), channel(0.0, 255.0));
        let contrast = CONTRAST_RANGE.0 + (CONTRAST_RANGE.1 - CONTRAST_RANGE.0) * next() as f32;
        themes.extend(Theme::custom(ThemeInputs { canvas, accent, glow, contrast, ..base }));
    }
    let near_corners = coverages(&[0.0, 0.05, 0.15, 0.85, 0.95, 1.0]);
    for theme in &themes {
        let get = |r| theme.colour().get(r);
        let panel = Panel::of(get);
        let spans = PanelSurfaces::over(&panel);
        let random = Colour::new(Srgb8::new((next() * 255.0) as u8, (next() * 255.0) as u8, (next() * 255.0) as u8), next() as f32);
        let mut fills = vec![random];
        for alpha in [0.35, 0.6, 0.85] {
            let start = theme.gate_report().surfaces.calm;
            if let Some(ink) = crate::theme::solve_lightness(start, alpha, spans.all(), GATE.marks, theme.mode() == Mode::Dark) {
                fills.push(Colour::new(ink, alpha));
            }
        }
        let bounds: Vec<f32> = fills
            .iter()
            .map(|&fill| match theme.mark_contrast(fill) {
                Ok(ratio) | Err(ThemeError::FillBelowGate { ratio, .. }) => ratio,
                Err(other) => panic!("{other}"),
            })
            .collect();
        let random_covers = (0..8).map(|_| BACKDROP_LIGHTS.iter().map(|_| next()).collect::<Vec<_>>());
        for cover in near_corners.iter().cloned().chain(random_covers) {
            for i in &theme.gate_report().text {
                let ratio = measured(get(i.role), &panel, &cover) as f32;
                assert!(ratio >= i.worst, "{} {ratio} below {} at {cover:?} in {:?}", i.role.name(), i.worst, theme.inputs());
            }
            for role in GATE.mark_roles {
                let worst = theme.mark_contrast(get(role)).unwrap();
                let ratio = measured(get(role), &panel, &cover) as f32;
                assert!(ratio >= worst, "{} {ratio} below {worst} at {cover:?} in {:?}", role.name(), theme.inputs());
            }
            for (fill, &worst) in fills.iter().zip(&bounds) {
                let ratio = measured(*fill, &panel, &cover) as f32;
                assert!(ratio >= worst, "{fill:?} {ratio} below {worst} at {cover:?} in {:?}", theme.inputs());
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
    let (mut all, series) = white_panel();
    let (clears, short) = greys_at_the_mark_floor();
    all[ColourRole::DataMeasure as usize] = Colour::opaque(clears);
    assert!(crate::gate::check(&ColourRoles::from_array(all), &series, Mode::Light).is_ok());
    all[ColourRole::DataMeasure as usize] = Colour::opaque(short);
    let refused = crate::gate::check(&ColourRoles::from_array(all), &series, Mode::Light).unwrap_err();
    assert!(matches!(refused, ThemeError::MarkRoleBelowGate { role: ColourRole::DataMeasure, .. }), "{refused}");
}

#[test]
fn a_fill_just_under_the_mark_floor_is_refused_however_close() {
    let (mut all, series) = white_panel();
    let colours = ColourRoles::from_array(all);
    let ink = hex("#5e1264");
    let spans = PanelSurfaces::of(|r| colours.get(r));
    let clears = |alpha: f32| crate::gate::ink_worst(ink, alpha, spans.all()) >= GATE.marks;
    let (mut short, mut enough) = (0.0_f32, 1.0_f32);
    assert!(!clears(short) && clears(enough));
    loop {
        let mid = (short + enough) / 2.0;
        if mid <= short || mid >= enough {
            break;
        }
        if clears(mid) { enough = mid } else { short = mid }
    }
    assert!(crate::gate::fill_contrast(&colours, Colour::new(ink, enough)).is_ok());
    let refused = crate::gate::fill_contrast(&colours, Colour::new(ink, short)).unwrap_err();
    assert!(matches!(refused, ThemeError::FillBelowGate { .. }), "{refused}");
    all[ColourRole::DataMeasure as usize] = Colour::new(ink, short);
    let refused = crate::gate::check(&ColourRoles::from_array(all), &series, Mode::Light).unwrap_err();
    assert!(matches!(refused, ThemeError::MarkRoleBelowGate { role: ColourRole::DataMeasure, .. }), "{refused}");
}

fn greys_at_the_mark_floor() -> (Srgb8, Srgb8) {
    let colours = ColourRoles::from_array(white_panel().0);
    let grey = |v: u8| Srgb8::new(v, v, v);
    let clears = |v: u8| crate::gate::fill_contrast(&colours, Colour::opaque(grey(v))).is_ok();
    let v = (0..u8::MAX).rev().find(|&v| clears(v)).expect("a grey clears the mark floor on white");
    (grey(v), grey(v + 1))
}

fn white_panel() -> ([Colour; ColourRole::COUNT], Palette) {
    let spec = crate::generated::GLASS_PANEL.spec();
    let lit = |r: ColourRole| r == crate::generated::BACKDROP_CANVAS || r == spec.tint || r == spec.flat_tint || BACKDROP_LIGHTS.contains(&r);
    let all = ColourRole::ALL.map(|r| Colour::opaque(hex(if lit(r) { "#ffffff" } else { "#000000" })));
    let slots: Vec<Colour> = APPROVED_LIGHT.series.iter().map(|s| Colour::opaque(hex(s))).collect();
    (all, Palette::new(slots.try_into().unwrap()))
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
    let white = hex("#ffffff");
    let (plain, series) = white_panel();
    let marks = |all| crate::gate::check(&ColourRoles::from_array(all), &series, Mode::Light).unwrap().marks;
    let weakest_slot = contrast_ratio(hex(APPROVED_LIGHT.series[7]), white);
    assert_eq!((marks(plain).worst, marks(plain).weakest), (weakest_slot, WeakestMark::Slot(7)));
    let (faint, _) = greys_at_the_mark_floor();
    let mut measured = plain;
    measured[ColourRole::DataMeasure as usize] = Colour::opaque(faint);
    let ratio = contrast_ratio(faint, white);
    assert!(ratio < weakest_slot, "the grey at the floor, {ratio}:1, is not below slot 8's {weakest_slot}:1");
    assert_eq!((marks(measured).worst, marks(measured).weakest), (ratio, WeakestMark::Role(ColourRole::DataMeasure)));
}

#[test]
fn a_family_checks_a_fill_it_derives_against_the_mark_floor() {
    for mode in [Mode::Dark, Mode::Light] {
        let theme = Theme::built_in(mode);
        let ratio = |fill| match theme.mark_contrast(fill) {
            Ok(ratio) | Err(ThemeError::FillBelowGate { ratio, .. }) => ratio,
            Err(other) => panic!("{other}"),
        };
        let measure = theme.colour().data_measure;
        let cleared = theme.mark_contrast(measure).unwrap();
        assert!(cleared >= theme.gate_report().marks.worst && f64::from(cleared) >= GATE.marks, "{mode:?}");
        assert!(ratio(measure.with_alpha(measure.alpha / 2.0)) < ratio(measure), "{mode:?}");
        let unseen = Colour::opaque(theme.gate_report().surfaces.calm);
        let refused = theme.mark_contrast(unseen).unwrap_err();
        assert!(matches!(refused, ThemeError::FillBelowGate { .. }), "{mode:?} {refused}");
        assert!(refused.to_string().contains("the fill"), "{refused}");
    }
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
    let (panel, overlay) = (GlassSurface::Panel.spec(), GlassSurface::Overlay.spec());
    let full = t.glass(GlassTier::Full, GlassSurface::Panel);
    assert_eq!(
        (full.tint, full.blur, full.saturation, full.radius),
        (t.colour.get(panel.tint), one.blur.get(panel.blur) * 2.0, GLASS_SATURATION, one.radius.get(panel.radius) * 2.0)
    );
    assert_eq!(
        (full.edge, full.edge_width, full.highlight),
        (t.colour.get(GLASS_EDGE), t.stroke.get(GLASS_EDGE_WIDTH), t.colour.get(GLASS_HIGHLIGHT))
    );
    let flat = t.glass(GlassTier::Flat, GlassSurface::Overlay);
    assert_eq!((flat.tint, flat.blur, flat.saturation), (t.colour.get(overlay.flat_tint), 0.0, 1.0));
    assert_eq!(flat.shadow, t.elevation.get(overlay.elevation));
    for (layer, at_one) in flat.shadow.iter().zip(one.elevation.get(overlay.elevation)) {
        assert_eq!(layer.spread, at_one.spread * 2.0);
    }
    let backdrop = t.backdrop();
    assert_eq!(backdrop.lights.map(|c| c.alpha), BACKDROP_LIGHTS.map(|r| reference_value(r, &ThemeInputs::LIGHT).alpha));
    assert_eq!((backdrop.bake_blur, backdrop.blend), (one.blur.get(crate::generated::BACKDROP_BAKE_BLUR) * 2.0, GLASS_BLEND));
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
