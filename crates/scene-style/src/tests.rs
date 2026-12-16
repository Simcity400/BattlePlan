use crate::gate::{Against, Gate, GateDesign, Ground, Ink, PaletteRules, Pairing, PairingInk, Panel, PanelSurfaces};
use crate::generated::{
    BACKDROP_BAKE_BLUR, BACKDROP_LIGHTS, CONTRAST_RANGE, FOCUS_RING, GATE, GLASS_FINISH, GLASS_SATURATION, SPRING_OMEGA_SETTLE,
};
use crate::theme::{Anchor, Ends, Floor, FloorOn, Input, Keep, ModeDesign, Rule, Source};
use crate::*;

fn hex(text: &str) -> Srgb8 {
    Srgb8::from_hex(text).unwrap()
}

fn round2(v: f32) -> f32 {
    (v * 100.0).round() / 100.0
}

fn least_contrast() -> f32 {
    least(CONTRAST_RANGE)
}

fn least((lo, _): (f64, f64)) -> f32 {
    let at = lo as f32;
    if f64::from(at) < lo { f32::from_bits(at.to_bits() + 1) } else { at }
}

const CANVAS: ColourRole = ColourRole::ALL[ColourRole::COUNT - 1];

struct Design {
    sources: [Source; ColourRole::COUNT],
    order: Vec<ColourRole>,
    reference: ThemeInputs,
    series: Vec<Srgb8>,
    ramp: Vec<Srgb8>,
    keep: Keep,
    range: (f64, f64),
    gate: GateDesign,
}

impl Design {
    fn new(mode: Mode) -> Self {
        let (canvas, series) = match mode {
            Mode::Dark => ("#0b0d11", ["#3d8bf0", "#e85556"]),
            Mode::Light => ("#eceef2", ["#2672d9", "#d93d3e"]),
        };
        let mut sources = [Source::Input { input: Input::Canvas, alpha: None }; ColourRole::COUNT];
        sources[ColourRole::FillInkLight as usize] = literal("#ffffff", 1.0, Keep::Fixed, None, None);
        sources[ColourRole::FillInkDark as usize] = literal("#000000", 1.0, Keep::Fixed, None, None);
        Self {
            sources,
            order: ColourRole::ALL.to_vec(),
            reference: ThemeInputs { mode, canvas: hex(canvas), accent: hex("#3d8bf0"), glow: hex("#5394ff"), contrast: 100.0 },
            series: series.map(hex).to_vec(),
            ramp: ["#325384", "#4a83d6", "#8dbfff"].map(hex).to_vec(),
            keep: Keep::Fixed,
            range: (50.0, 100.0),
            gate: GateDesign {
                canvas: CANVAS,
                lights: &[],
                glass: [(CANVAS, CANVAS); GlassSurface::COUNT],
                saturation: 1.0,
                text: 4.5,
                marks: 3.0,
                cvd_target: 0.0,
                normal_floor: 0.0,
                series_apart: 0.0,
                chroma_floor: 0.0,
                lightness_band: [(0.0, 1.0); 2],
                pairings: &[],
                pending: &[],
            },
        }
    }

    fn set(&mut self, role: ColourRole, source: Source) {
        self.sources[role as usize] = source;
        self.order.retain(|&r| r != role);
        self.order.push(role);
    }

    fn view(&self) -> ModeDesign<'_> {
        ModeDesign {
            sources: &self.sources,
            order: &self.order,
            reference: self.reference,
            series: &self.series,
            sequential: &self.ramp,
            sequential_keep: self.keep,
            diverging: &self.ramp,
            neutral_chroma_min: 0.02,
            contrast_range: self.range,
            gate: &self.gate,
            appearance: crate::Appearance::REFERENCE,
        }
    }

    fn derive(&self, inputs: ThemeInputs) -> Result<Theme, ThemeError> {
        Theme::derive(inputs, &self.view())
    }
}

fn literal(srgb: &str, alpha: f32, keep: Keep, contrast: Option<Ends>, floor: Option<Floor>) -> Source {
    Source::Literal { srgb: hex(srgb), alpha, rule: Rule { keep, floor, contrast } }
}

fn softens(soft: &str, alpha: f32) -> Option<Ends> {
    let soft = Colour::new(hex(soft), alpha);
    Some(Ends { soft, strong: soft })
}

fn text_pairing(name: &'static str, role: ColourRole) -> &'static [Pairing] {
    Box::leak(Box::new([Pairing { name, ink: PairingInk::Role(role), text: true, on: &[(Ground::PANEL, &[])], opacity: 1.0 }]))
}

fn labels<const N: usize>() -> [ColourRole; N] {
    std::array::from_fn(|i| ColourRole::ALL[i])
}

fn with(text: &str, alpha: f32) -> Colour {
    Colour::new(hex(text), alpha)
}

fn measured(ink: Colour, panel: &Panel, cover: &[f64]) -> f64 {
    Against::new(&panel.drawn(|i| cover[i]).map(|s| [s; 2])).worst(ink)
}

fn bound(panel: &Panel, ink: Colour) -> f64 {
    PanelSurfaces::over(panel).unwrap().all().worst(ink)
}

struct Approved {
    canvas: &'static str,
    lights: [(&'static str, f32); 2],
    tint: (&'static str, f32),
    flat_tint: (&'static str, f32),
    inks: [&'static str; 3],
    series: [&'static str; 20],
    lightness: (f64, f64),
}

const APPROVED_DARK: Approved = Approved {
    canvas: "#0b0d11",
    lights: [("#3a7bd5", 0.10), ("#5394ff", 0.16)],
    tint: ("#171b22", 0.72),
    flat_tint: ("#15191f", 0.97),
    inks: ["#e9edf3", "#a2abb8", "#868f9c"],
    series: [
        "#3d8bf0", "#2c9e48", "#e0609a", "#9aa526", "#9a86f0", "#e85556", "#2aa5c9", "#e8743b", "#14a383", "#c89400",
        "#bf5542", "#0084c3", "#009360", "#6371cc", "#b36300", "#a559a4", "#917900", "#bd516a", "#0090a1", "#62891b",
    ],
    lightness: (0.48, 0.7),
};

const APPROVED_LIGHT: Approved = Approved {
    canvas: "#eceef2",
    lights: [("#7aa7f0", 0.11), ("#1f66e0", 0.07)],
    tint: ("#ffffff", 0.66),
    flat_tint: ("#fafbfc", 0.97),
    inks: ["#161a21", "#545c69", "#646c79"],
    series: [
        "#2672d9", "#1f8a3a", "#d4508c", "#7a8a10", "#6a52d6", "#d93d3e", "#1891b5", "#e0652a", "#0e977a", "#a87900",
        "#9a3322", "#00629f", "#00804f", "#4650a8", "#904200", "#833882", "#7f6700", "#982f4c", "#008a9b", "#436800",
    ],
    lightness: (0.43, 0.78),
};

const APPROVED_RULES: PaletteRules = PaletteRules { cvd_target: 8.0, normal_floor: 15.0, chroma_floor: 0.1, lightness: (0.0, 1.0) };

impl Approved {
    fn panel(&self) -> Panel {
        let pair = |(text, alpha): (&str, f32)| with(text, alpha);
        Panel {
            canvas: Colour::opaque(hex(self.canvas)),
            lights: self.lights.map(pair).to_vec(),
            tint: pair(self.tint),
            flat_tint: pair(self.flat_tint),
            saturation: 1.35,
        }
    }

    fn series(&self) -> Vec<Colour> {
        self.series.iter().map(|s| Colour::opaque(hex(s))).collect()
    }

    fn gate<'a>(&self, series: &'a [Colour]) -> Gate<'a> {
        Gate {
            grounds: std::array::from_fn(|_| self.panel()),
            text: ["primary", "secondary", "tertiary"].into_iter().zip(self.inks).map(|(name, ink)| Ink::on_panel(name, Colour::opaque(hex(ink)))).collect(),
            text_floor: 4.5,
            marks: Vec::new(),
            mark_floor: 3.0,
            series,
            palette: PaletteRules { lightness: self.lightness, ..APPROVED_RULES },
            pending: Vec::new(),
            fill_inks: FILL_INKS,
        }
    }
}

fn white_panel() -> Panel {
    let white = Colour::opaque(hex("#ffffff"));
    Panel { canvas: white, lights: vec![white], tint: white, flat_tint: white, saturation: 1.35 }
}

fn white_gate(series: &[Colour]) -> Gate<'_> {
    Gate {
        grounds: std::array::from_fn(|_| white_panel()),
        text: Vec::new(),
        text_floor: 4.5,
        marks: Vec::new(),
        mark_floor: 3.0,
        series,
        palette: PaletteRules { lightness: APPROVED_LIGHT.lightness, ..APPROVED_RULES },
        pending: Vec::new(),
        fill_inks: FILL_INKS,
    }
}

const FILL_INKS: [Colour; 2] = [Colour::new(Srgb8::new(255, 255, 255), 1.0), Colour::new(Srgb8::new(0, 0, 0), 1.0)];

fn greys_at_the_floor(panel: &Panel, floor: f64) -> (Srgb8, Srgb8) {
    let grey = |v: u8| Srgb8::new(v, v, v);
    let clears = |v: u8| crate::gate::fill_contrast(panel, floor, Colour::opaque(grey(v))).is_ok();
    let v = (0..u8::MAX).rev().find(|&v| clears(v)).expect("a grey clears the floor");
    (grey(v), grey(v + 1))
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }

    fn colour(&mut self) -> Srgb8 {
        Srgb8::new((self.next() * 255.0) as u8, (self.next() * 255.0) as u8, (self.next() * 255.0) as u8)
    }
}

fn coverages(lights: usize, mut rng: Rng) -> impl Iterator<Item = Vec<f64>> {
    const NEAR_CORNERS: [f64; 6] = [0.0, 0.05, 0.15, 0.85, 0.95, 1.0];
    const BUDGET: usize = 64;
    let grid = NEAR_CORNERS.len().checked_pow(lights as u32).filter(|&n| n <= BUDGET);
    let count = grid.unwrap_or(BUDGET) + 8;
    (0..count).map(move |k| match grid {
        Some(n) if k < n => (0..lights).map(|i| NEAR_CORNERS[k / NEAR_CORNERS.len().pow(i as u32) % NEAR_CORNERS.len()]).collect(),
        None if k < BUDGET => (0..lights).map(|_| NEAR_CORNERS[(rng.next() * NEAR_CORNERS.len() as f64) as usize]).collect(),
        _ => (0..lights).map(|_| rng.next()).collect(),
    })
}

#[test]
fn built_in_themes_pass_their_gate_and_derive_exactly_the_approved_values() {
    for mode in [Mode::Dark, Mode::Light] {
        let theme = Theme::custom(ThemeInputs::reference(mode)).unwrap();
        for role in ColourRole::ALL {
            let want = ModeDesign::live(mode).reference_value(role);
            let got = theme.colour().get(role);
            assert_eq!((got.srgb, got.alpha), (want.srgb, want.alpha), "{mode:?} {}", role.name());
        }
    }
}

#[test]
fn contrast_on_glass_agrees_with_the_design_direction() {
    let expected = [
        (APPROVED_DARK, ["#14171d", "#18202d", "#15191f"], [(13.96, 15.27), (7.07, 7.74), (5.02, 5.49)], (3.55, 3.89)),
        (APPROVED_LIGHT, ["#f9f9fb", "#f0f3fa", "#fafbfc"], [(15.74, 16.59), (6.09, 6.42), (4.78, 5.04)], (3.12, 3.29)),
    ];
    for (a, surfaces, inks, marks) in expected {
        let series = a.series();
        let report = crate::gate::check(&a.gate(&series)).unwrap();
        let s = report.surfaces;
        assert_eq!([s.calm, s.lit, s.flat], surfaces.map(hex), "{}", a.canvas);
        let figures: Vec<_> = report.text.iter().map(|i| (round2(i.worst_unsaturated), round2(i.calm))).collect();
        assert_eq!(figures, inks, "{}", a.canvas);
        assert_eq!((round2(report.marks.worst_unsaturated), round2(report.marks.calm)), marks, "{}", a.canvas);
    }
}

#[test]
fn palette_neighbours_stay_apart_and_only_three_slots_may_touch() {
    let expected = [(APPROVED_DARK, 8.7, 16.2, 9.5), (APPROVED_LIGHT, 9.1, 17.1, 10.2)];
    for (a, cvd, normal, touching) in expected {
        let series = a.series();
        let p = crate::gate::check(&a.gate(&series)).unwrap().palette;
        let one = |v: f32| (v * 10.0).round() / 10.0;
        assert_eq!((one(p.adjacent_cvd), one(p.adjacent_normal), one(p.touching_cvd)), (cvd, normal, touching), "{}", a.canvas);
        assert_eq!(p.touching_safe, 3, "{}", a.canvas);
    }
}

#[test]
fn a_series_slot_keeps_its_hue_in_both_schemes() {
    let [dark, light] = [Mode::Dark, Mode::Light].map(|mode| Theme::built_in(mode).series().colours().to_vec());
    for (slot, (d, l)) in dark.iter().zip(&light).enumerate() {
        let (a, b) = (d.srgb.oklch().h, l.srgb.oklch().h);
        let turn = (a - b).rem_euclid(360.0).min((b - a).rem_euclid(360.0));
        assert!(turn <= 12.0, "slot {slot} is hue {a:.0} in the dark scheme and {b:.0} in the light one");
    }
}

#[test]
fn a_palette_with_neighbours_too_alike_is_refused_by_name() {
    let mut series = APPROVED_DARK.series();
    series[5] = series[4];
    let refused = crate::gate::check(&APPROVED_DARK.gate(&series)).unwrap_err();
    assert!(matches!(refused, ThemeError::SeriesTooClose { slots: (4, 5), .. }), "{refused}");
}

#[test]
fn a_distance_just_under_the_normal_floor_is_refused_however_close() {
    let series = [Colour::opaque(hex("#1b62ab")), Colour::opaque(hex("#3d8bf0"))];
    let palette = PaletteRules { cvd_target: 0.0, normal_floor: 15.0, chroma_floor: 0.0, lightness: (0.0, 1.0) };
    let gate = Gate { mark_floor: 1.0, palette, ..white_gate(&series) };
    let refused = crate::gate::check(&gate).unwrap_err();
    assert!(matches!(refused, ThemeError::SeriesTooClose { slots: (0, 1), vision: Vision::Normal, .. }), "{refused}");
}

#[test]
fn the_gate_measures_a_translucent_ink_as_drawn_over_the_panel() {
    let series = APPROVED_DARK.series();
    let mut gate = APPROVED_DARK.gate(&series);
    let (tertiary, ink) = (gate.text[2].name, gate.text[2].colour);
    gate.text[2].colour = ink.with_alpha(0.6);
    let refused = crate::gate::check(&gate).unwrap_err();
    assert!(matches!(refused, ThemeError::TextBelowGate { name, .. } if name == tertiary), "{refused}");
    let calm = [[PanelSurfaces::over(gate.panel()).unwrap().calm; 2]];
    let on_calm = Against::new(&calm);
    let solved = crate::theme::solve_lightness(ink.srgb, 0.6, on_calm, gate.text_floor, true).unwrap();
    assert!(on_calm.worst(Colour::new(solved, 0.6)) >= gate.text_floor);
    assert!(on_calm.worst(Colour::opaque(solved)) > on_calm.worst(Colour::new(solved, 0.6)));
}

#[test]
fn the_gate_bounds_contrast_over_each_backdrop_light_alone() {
    let panel = Panel {
        canvas: Colour::opaque(hex("#102030")),
        lights: vec![with("#00ff00", 0.6), with("#ff00ff", 0.6)],
        tint: with("#171b22", 0.3),
        flat_tint: with("#15191f", 0.97),
        saturation: 1.35,
    };
    let mark = Colour::opaque(hex("#5aa050"));
    let corners = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]].map(|cover| measured(mark, &panel, &cover));
    let alone = corners[1].min(corners[2]);
    assert!(alone < corners[0].min(corners[3]), "the fixture's worst corner is one light alone: {corners:?}");
    assert!(bound(&panel, mark) <= alone, "{} above {alone}", bound(&panel, mark));
}

#[test]
fn the_light_fold_equals_every_on_off_corner() {
    let mut rng = Rng(0x5eed_f01d);
    for lights in 0..=8 {
        {
            for _ in 0..40 {
                let random = |rng: &mut Rng| Colour::new(rng.colour(), rng.next() as f32);
                let panel = Panel {
                    canvas: Colour::opaque(rng.colour()),
                    lights: (0..lights).map(|_| random(&mut rng)).collect(),
                    tint: random(&mut rng),
                    flat_tint: random(&mut rng),
                    saturation: 2.0 * rng.next() as f32,
                };
                let mut corners = [[[f64::MAX; 3], [f64::MIN; 3]]; 3];
                for lit in 0..1usize << lights {
                    for (span, surface) in corners.iter_mut().zip(panel.drawn(|i| (lit >> i & 1) as f64)) {
                        for k in 0..3 {
                            span[0][k] = span[0][k].min(surface[k]);
                            span[1][k] = span[1][k].max(surface[k]);
                        }
                    }
                }
                let fold = *PanelSurfaces::over(&panel).unwrap().spans();
                let apart = fold.iter().flatten().flatten().zip(corners.iter().flatten().flatten()).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
                assert!(apart < 1e-12, "{apart} with {lights} lights");
            }
        }
    }
}

#[test]
fn a_panel_whose_light_is_its_tint_draws_the_tint_with_the_light_off() {
    let shared = with("#171b22", 0.72);
    let canvas = Colour::opaque(hex("#0b0d11"));
    let panel = Panel { canvas, lights: vec![shared], tint: shared, flat_tint: shared, saturation: 1.35 };
    let alpha = f64::from(pack_alpha(shared.alpha)) / 255.0;
    let by_hand = [0, 1, 2].map(|i| shared.srgb.encoded()[i] * alpha + canvas.srgb.encoded()[i] * (1.0 - alpha));
    assert_eq!(panel.drawn(|_| 0.0)[0], by_hand);
    assert_eq!(PanelSurfaces::over(&panel).unwrap().calm, by_hand);
}

#[test]
fn a_floor_solved_on_the_panel_holds_for_partly_covered_lights() {
    let panel = Panel {
        canvas: Colour::opaque(hex("#f5e1f3")),
        lights: vec![with("#9c0c6f", 0.11), with("#91fb19", 0.07)],
        tint: with("#ffffff", 0.66),
        flat_tint: with("#fafbfc", 0.97),
        saturation: 1.35,
    };
    let surfaces = PanelSurfaces::over(&panel).unwrap();
    for (start, alpha) in [("#8a7f88", 1.0), ("#8a7f88", 0.6), ("#b0a0b0", 0.85)] {
        let solved = crate::theme::solve_lightness(hex(start), alpha, surfaces.all(), 4.5, false).unwrap();
        for cover in coverages(panel.lights.len(), Rng(7)) {
            let ratio = measured(Colour::new(solved, alpha), &panel, &cover);
            assert!(ratio >= 4.5, "{start} at {alpha}: {ratio} at {cover:?}");
        }
    }
}

#[test]
fn a_translucent_ink_never_measures_below_the_gate_bound_at_any_coverage() {
    let panel = Panel {
        canvas: Colour::opaque(hex("#200020")),
        lights: vec![with("#357ab0", 0.16), with("#3a7bd5", 0.0)],
        tint: with("#171b22", 0.5),
        flat_tint: with("#15191f", 0.97),
        saturation: 1.35,
    };
    let focus = with("#9ef433", 0.4);
    let limit = bound(&panel, focus);
    for a in [0.0, 0.15, 0.5, 1.0] {
        for b in [0.0, 0.15, 0.5, 1.0] {
            let ratio = measured(focus, &panel, &[a, b]);
            assert!(ratio >= limit, "{ratio} below the bound {limit} at {a} {b}");
        }
    }
}

#[test]
fn no_ink_measures_below_the_gate_bound_at_any_coverage() {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let mut panels: Vec<(Panel, Vec<(Colour, f64)>)> = Vec::new();
    for lights in [1, 2, 3] {
        for _ in 0..40 {
            let random = |rng: &mut Rng| Colour::new(rng.colour(), rng.next() as f32);
            let panel = Panel {
                canvas: Colour::opaque(rng.colour()),
                lights: (0..lights).map(|_| random(&mut rng)).collect(),
                tint: random(&mut rng),
                flat_tint: random(&mut rng),
                saturation: 1.0 + rng.next() as f32,
            };
            let surfaces = PanelSurfaces::over(&panel).unwrap();
            let mut inks = vec![random(&mut rng)];
            for alpha in [0.35, 0.6, 0.85] {
                let floor = 1.5 + 4.0 * rng.next();
                let start = crate::colour::quantise(surfaces.calm.map(crate::colour::decode));
                if let Some(ink) = crate::theme::solve_lightness(start, alpha, surfaces.all(), floor, rng.next() < 0.5) {
                    inks.push(Colour::new(ink, alpha));
                }
            }
            let inks = inks.into_iter().map(|ink| (ink, surfaces.all().worst(ink))).collect();
            panels.push((panel, inks));
        }
    }
    let themes = [Mode::Dark, Mode::Light].map(|mode| Theme::custom(ThemeInputs::reference(mode)).unwrap());
    for theme in &themes {
        let panel = Panel::of(&GATE, |r| theme.colour().get(r));
        let inks = GATE.pairings.iter().filter_map(|p| if let PairingInk::Role(role) = p.ink { Some(theme.colour().get(role)) } else { None });
        let inks = inks.map(|ink| (ink, bound(&panel, ink))).collect();
        panels.push((panel, inks));
    }
    for (n, (panel, inks)) in panels.iter().enumerate() {
        for cover in coverages(panel.lights.len(), Rng(n as u64 + 1)) {
            for &(ink, limit) in inks {
                let ratio = measured(ink, panel, &cover);
                assert!(ratio >= limit, "{ink:?} {ratio} below {limit} at {cover:?} on {panel:?}");
            }
        }
    }
}

#[test]
fn the_gate_refuses_a_measure_fill_that_cannot_be_seen() {
    let series = APPROVED_LIGHT.series();
    let gate = white_gate(&series);
    let (clears, short) = greys_at_the_floor(gate.panel(), gate.mark_floor);
    let measure = "measure";
    let with_mark = |ink: Srgb8| crate::gate::check(&Gate { marks: vec![Ink::on_panel(measure, Colour::opaque(ink))], ..gate.clone() });
    assert!(with_mark(clears).is_ok());
    let refused = with_mark(short).unwrap_err();
    assert!(matches!(refused, ThemeError::MarkRoleBelowGate { name, .. } if name == measure), "{refused}");
    let refused = with_mark(hex("#ffffff")).unwrap_err();
    assert!(refused.to_string().contains(measure), "{refused}");
}

#[test]
fn an_ink_is_measured_on_every_surface_it_is_drawn_on() {
    let series = APPROVED_LIGHT.series();
    let gate = white_gate(&series);
    let grey = Colour::opaque(hex("#767676"));
    let band = with("#000000", 0.3);
    let on_panel = Gate { text: vec![Ink::on_panel("label", grey)], ..gate.clone() };
    assert!(crate::gate::check(&on_panel).is_ok());
    let on_band = Gate { text: vec![Ink { name: "label", colour: grey, on: vec![(Ground::PANEL, Vec::new()), (Ground::PANEL, vec![band])] }], ..gate.clone() };
    let refused = crate::gate::check(&on_band).unwrap_err();
    assert!(matches!(refused, ThemeError::TextBelowGate { name: "label", .. }), "{refused}");
    let stacked = Gate { text: vec![Ink { name: "label", colour: grey, on: vec![(Ground::PANEL, vec![with("#ffffff", 0.5), band])] }], ..gate };
    let Err(ThemeError::TextBelowGate { ratio, .. }) = crate::gate::check(&stacked) else { panic!("refused on the stack") };
    let under = crate::colour::over_encoded(hex("#000000").encoded(), f64::from(pack_alpha(0.3)) / 255.0, hex("#ffffff").encoded());
    let by_hand = crate::colour::ratio_encoded(grey.srgb.encoded(), under);
    assert!((f64::from(ratio) - by_hand).abs() < 1e-6, "{ratio} {by_hand}");
}

#[test]
fn a_pairing_is_drawn_at_its_opacity_on_its_surfaces_at_theirs() {
    let [ink, band] = labels();
    let on: &'static [(Ground, &'static [(ColourRole, f32)])] = Box::leak(Box::new([(Ground::PANEL, &[] as &[_]), (Ground::PANEL, Box::leak(Box::new([(band, 0.5)])))]));
    let pairings: &'static [Pairing] = Box::leak(Box::new([Pairing { name: "fixture.ink", ink: PairingInk::Role(ink), text: true, on, opacity: 0.25 }]));
    let design = GateDesign { pairings, ..Design::new(Mode::Dark).gate };
    let colours = ColourRoles::from_array(ColourRole::ALL.map(|r| Colour::new(hex("#808080"), if r == band { 0.8 } else { 1.0 })));
    let gate = Gate::of(&design, &colours, &[], Mode::Dark);
    assert_eq!(gate.text.len(), 1);
    assert_eq!((gate.text[0].name, gate.text[0].colour.alpha), ("fixture.ink", 0.25));
    assert_eq!(gate.text[0].on.iter().map(|(_, s)| s.iter().map(|c| c.alpha).collect::<Vec<_>>()).collect::<Vec<_>>(), vec![vec![], vec![0.8 * 0.5]]);
}

#[test]
fn a_pending_pairing_is_measured_and_reported_but_not_refused() {
    let series = APPROVED_LIGHT.series();
    let gate = Gate { text: vec![Ink::on_panel("held", Colour::opaque(hex("#bbbbbb")))], ..white_gate(&series) };
    assert!(crate::gate::check(&gate).is_err());
    let report = crate::gate::check(&Gate { pending: vec![("held", 1.0)], ..gate.clone() }).unwrap();
    assert_eq!(report.pending.len(), 1);
    let refused = crate::gate::check(&Gate { pending: vec![("held", 4.0)], ..gate }).unwrap_err();
    assert!(matches!(refused, ThemeError::PendingBelowRecord { name: "held", at: 4.0, .. }), "{refused}");
    let held = report.pending[0];
    assert!(held.name == "held" && held.worst < held.min && report.text.is_empty(), "{held:?}");
}

#[test]
fn every_pending_pairing_fails_where_the_built_in_themes_draw_it_and_records_what_it_measures() {
    let figures: Vec<PendingFigure> = [Mode::Dark, Mode::Light]
        .into_iter()
        .flat_map(|mode| [100.0, least_contrast()].map(move |contrast| (mode, contrast)))
        .flat_map(|(mode, contrast)| Theme::custom(ThemeInputs { contrast, ..ThemeInputs::reference(mode) }).unwrap().gate_report().pending.clone())
        .collect();
    for &(name, at) in GATE.pending {
        let mine: Vec<&PendingFigure> = figures.iter().filter(|p| p.name == name).collect();
        assert!(mine.iter().any(|p| p.worst < p.min), "{name} is pending but clears its floor in both themes at every contrast; take it off gate.pending");
        let worst = mine.iter().map(|p| f64::from(p.worst)).fold(f64::MAX, f64::min);
        assert_eq!(at, (worst * 100.0).floor() / 100.0, "{name}: gate.pending records {at}; it measures {worst:.4} today");
    }
}

#[test]
fn the_better_of_the_two_fill_inks_reads_as_text_on_every_fill_and_a_theme_that_weakens_one_is_refused() {
    use crate::library::{BuiltInTheme, Overrides};
    let floor = GATE.text;
    let inks = |theme: &Theme| [ColourRole::FillInkLight, ColourRole::FillInkDark].map(|role| theme.colour().get(role));
    let levels: Vec<Srgb8> = (0..=u8::MAX).flat_map(|v| [Srgb8::new(v, v, v), Srgb8::new(v, u8::MAX - v, v / 2), Srgb8::new(u8::MAX - v, v / 3, v)]).collect();
    for built_in in BuiltInTheme::all() {
        for mode in [Mode::Dark, Mode::Light] {
            let theme = Theme::overridden(built_in.half(mode).inputs, &built_in.overrides(mode)).expect("a built-in theme derives");
            let [light, dark] = inks(&theme);
            assert_eq!((light.alpha, dark.alpha), (1.0, 1.0), "{} {mode:?}: both fill inks are opaque", built_in.id);
            for &fill in &levels {
                let better = contrast_ratio(light.srgb, fill).max(contrast_ratio(dark.srgb, fill));
                assert!(f64::from(better) >= floor, "{} {mode:?}: on {} the better fill ink reads at {better:.2}:1", built_in.id, fill.to_hex());
            }
        }
    }
    let refused = |role: ColourRole, colour: Colour| Theme::overridden(ThemeInputs::DARK, &Overrides { colours: vec![(role, colour)], series: vec![] }).unwrap_err();
    assert!(matches!(refused(ColourRole::FillInkDark, Colour::opaque(hex("#303030"))), ThemeError::FillInksBelowGate { .. }), "a grey dark ink leaves a mid fill below text");
    assert!(matches!(refused(ColourRole::FillInkLight, Colour::opaque(hex("#d0d0d0"))), ThemeError::FillInksBelowGate { .. }), "so does a grey light ink");
    assert!(matches!(refused(ColourRole::FillInkDark, Colour::new(hex("#000000"), 0.88)), ThemeError::FillInkTranslucent { .. }), "a translucent ink is refused by name");
}

#[test]
fn a_pending_pairing_that_gets_worse_is_refused_by_name() {
    let theme = Theme::dark();
    for &(name, _) in GATE.pending {
        let mut gate = Gate::of(&GATE, theme.colour(), theme.series().colours(), Mode::Dark);
        for ink in gate.text.iter_mut().chain(gate.marks.iter_mut()).filter(|ink| ink.name == name) {
            ink.colour = ink.colour.with_alpha(0.0);
        }
        let refused = crate::gate::check(&gate).unwrap_err();
        assert!(matches!(refused, ThemeError::PendingBelowRecord { name: n, .. } if n == name), "{name}: {refused}");
    }
}

#[test]
fn a_fill_just_under_the_mark_floor_is_refused_however_close() {
    let series = APPROVED_LIGHT.series();
    let gate = white_gate(&series);
    let ink = hex("#5e1264");
    let clears = |alpha: f32| bound(gate.panel(), Colour::new(ink, alpha)) >= gate.mark_floor;
    let (mut short, mut enough) = (0.0_f32, 1.0_f32);
    assert!(!clears(short) && clears(enough));
    loop {
        let mid = (short + enough) / 2.0;
        if mid <= short || mid >= enough {
            break;
        }
        if clears(mid) { enough = mid } else { short = mid }
    }
    assert!(crate::gate::fill_contrast(gate.panel(), gate.mark_floor, Colour::new(ink, enough)).is_ok());
    let refused = crate::gate::fill_contrast(gate.panel(), gate.mark_floor, Colour::new(ink, short)).unwrap_err();
    assert!(matches!(refused, ThemeError::FillBelowGate { .. }), "{refused}");
    let refused = crate::gate::check(&Gate { marks: vec![Ink::on_panel("measure", Colour::new(ink, short))], ..gate.clone() }).unwrap_err();
    assert!(matches!(refused, ThemeError::MarkRoleBelowGate { name: "measure", .. }), "{refused}");
}

#[test]
fn every_ink_the_gate_is_given_is_measured_and_named() {
    let series = APPROVED_LIGHT.series();
    let base = APPROVED_LIGHT.gate(&series);
    let unseen = Colour::opaque(crate::colour::quantise(PanelSurfaces::over(base.panel()).unwrap().calm.map(crate::colour::decode)));
    let marks: Vec<_> = ["first", "second", "third"].into_iter().map(|name| Ink::on_panel(name, Colour::opaque(hex("#000000")))).collect();
    let base = Gate { marks, ..base };
    assert!(crate::gate::check(&base).is_ok());
    for i in 0..base.text.len() {
        let mut gate = base.clone();
        gate.text[i].colour = unseen;
        let named = gate.text[i].name;
        let refused = crate::gate::check(&gate).unwrap_err();
        assert!(matches!(refused, ThemeError::TextBelowGate { name, .. } if name == named), "{refused}");
    }
    for i in 0..base.marks.len() {
        let mut gate = base.clone();
        gate.marks[i].colour = unseen;
        let named = gate.marks[i].name;
        let refused = crate::gate::check(&gate).unwrap_err();
        assert!(matches!(refused, ThemeError::MarkRoleBelowGate { name, .. } if name == named), "{refused}");
    }
}

#[test]
fn the_report_names_the_weakest_mark_whether_a_role_or_a_slot() {
    let series = APPROVED_LIGHT.series();
    let gate = white_gate(&series);
    let report = |marks: Vec<Ink>| crate::gate::check(&Gate { marks, ..gate.clone() }).unwrap().marks;
    let slot_8 = bound(gate.panel(), series[7]);
    let plain = report(Vec::new());
    assert_eq!((plain.worst, plain.weakest), (slot_8 as f32, WeakestMark::Slot(7)));
    let (faint, _) = greys_at_the_floor(gate.panel(), gate.mark_floor);
    let faint = Colour::opaque(faint);
    assert!(bound(gate.panel(), faint) < slot_8, "the grey at the floor is not below slot 8");
    let named = report(vec![Ink::on_panel("first", faint)]);
    assert_eq!((named.worst, named.weakest), (bound(gate.panel(), faint) as f32, WeakestMark::Pairing("first")));
    let (stronger, weaker) = (Colour::opaque(hex("#e66d84")), Colour::opaque(hex("#a09626")));
    let (a, b) = (bound(gate.panel(), stronger), bound(gate.panel(), weaker));
    assert!(b < a && a as f32 == b as f32 && b >= gate.mark_floor, "{a} {b}: two fills a hair apart that round to the same figure");
    let marks = vec![Ink::on_panel("first", stronger), Ink::on_panel("second", weaker)];
    assert_eq!(crate::gate::check(&Gate { marks, ..gate }).unwrap().marks.weakest, WeakestMark::Pairing("second"));
}

#[test]
fn a_family_checks_a_fill_it_derives_against_the_mark_floor() {
    for mode in [Mode::Dark, Mode::Light] {
        let theme = Theme::built_in(mode);
        let ratio = |fill| match theme.mark_contrast(fill) {
            Ok(ratio) | Err(ThemeError::FillBelowGate { ratio, .. }) => ratio,
            Err(other) => panic!("{other}"),
        };
        for p in GATE.pairings.iter().filter(|p| !p.text && !GATE.pending.iter().any(|(n, _)| *n == p.name) && p.on == [(Ground::PANEL, &[] as &[_])] && p.opacity == 1.0) {
            let PairingInk::Role(role) = p.ink else { continue };
            let fill = theme.colour().get(role);
            assert!(theme.mark_contrast(fill).is_ok(), "{mode:?} {}", p.name);
            assert!(ratio(fill.with_alpha(fill.alpha / 2.0)) < ratio(fill), "{mode:?} {}", p.name);
        }
        let unseen = Colour::opaque(theme.gate_report().surfaces.calm);
        let refused = theme.mark_contrast(unseen).unwrap_err();
        assert!(matches!(refused, ThemeError::FillBelowGate { .. }), "{mode:?} {refused}");
        assert!(refused.to_string().contains("the fill"), "{refused}");
    }
}

#[test]
fn a_fill_whose_alpha_is_not_a_proportion_is_refused_by_name() {
    let panel = white_panel();
    for alpha in [1.5, -0.25, f32::NAN, f32::INFINITY] {
        let refused = crate::gate::fill_contrast(&panel, 3.0, with("#000000", alpha)).unwrap_err();
        assert!(matches!(&refused, ThemeError::AlphaOutOfRange { colour, .. } if colour == "the fill"), "{alpha}: {refused}");
    }
    let refused = Theme::dark().mark_contrast(with("#000000", 2.0)).unwrap_err();
    assert!(matches!(refused, ThemeError::AlphaOutOfRange { .. }), "{refused}");
}

#[test]
fn a_translucent_canvas_is_refused_by_name() {
    let series = APPROVED_DARK.series();
    let mut gate = APPROVED_DARK.gate(&series);
    for panel in &mut gate.grounds {
        panel.canvas = panel.canvas.with_alpha(0.0);
    }
    let refused = crate::gate::check(&gate).unwrap_err();
    assert!(matches!(refused, ThemeError::CanvasTranslucent { .. }), "{refused}");
}

#[test]
fn a_floor_measured_on_a_translucent_colour_is_refused_by_name() {
    let [target, floored] = labels();
    let mut design = Design::new(Mode::Dark);
    design.set(target, Source::Input { input: Input::Accent, alpha: Some(0.8) });
    design.set(floored, literal("#ffffff", 1.0, Keep::Fixed, None, Some(Floor { ratio: 4.5, on: FloorOn::Role(target) })));
    let refused = design.derive(design.reference).unwrap_err();
    assert!(matches!(refused, ThemeError::FloorOnTranslucent { role, on, .. } if role == floored && on == target), "{refused}");
}

#[test]
fn at_lower_contrast_a_floor_on_a_role_is_met_on_that_role_s_final_colour() {
    let [target, floored] = labels();
    let mut design = Design::new(Mode::Light);
    design.set(target, Source::Input { input: Input::Accent, alpha: None });
    design.set(floored, literal("#ffffff", 1.0, Keep::Fixed, softens("#eceef2", 1.0), Some(Floor { ratio: 4.5, on: FloorOn::Role(target) })));
    let theme = design.derive(ThemeInputs { contrast: least(design.range), ..design.reference }).unwrap();
    let ratio = contrast_ratio(theme.colour().get(floored).srgb, theme.colour().get(target).srgb);
    assert!(ratio >= 4.5, "{ratio}");
}

#[test]
fn an_alias_of_a_fading_colour_is_measured_at_its_final_opacity_as_a_floor_target() {
    let [faded, alias, floored] = labels();
    let mut design = Design::new(Mode::Light);
    design.set(faded, literal("#000000", 1.0, Keep::Fixed, softens("#000000", 0.5), None));
    design.set(alias, Source::Role { role: faded, alpha: None });
    design.set(floored, literal("#ffffff", 1.0, Keep::Fixed, None, Some(Floor { ratio: 4.5, on: FloorOn::Role(alias) })));
    assert!(design.derive(design.reference).is_ok());
    let refused = design.derive(ThemeInputs { contrast: least(design.range), ..design.reference }).unwrap_err();
    assert!(matches!(refused, ThemeError::FloorOnTranslucent { role, on, .. } if role == floored && on == alias), "{refused}");
}

#[test]
fn a_floor_on_a_role_holds_when_only_its_target_fades() {
    let [target, ink] = labels();
    for (ratio, reached) in [(4.0, true), (12.0, false)] {
        let mut design = Design::new(Mode::Dark);
        design.set(target, literal("#e9edf3", 1.0, Keep::Fixed, softens("#7a7f86", 1.0), Some(Floor { ratio: 4.5, on: FloorOn::Panels })));
        design.set(ink, literal("#3a3f46", 1.0, Keep::Fixed, None, Some(Floor { ratio, on: FloorOn::Role(target) })));
        let full = design.derive(design.reference).unwrap();
        assert!(f64::from(contrast_ratio(full.colour().get(ink).srgb, full.colour().get(target).srgb)) >= ratio.min(9.0), "{ratio}");
        match design.derive(ThemeInputs { contrast: least(design.range), ..design.reference }) {
            Ok(theme) => {
                let measured = f64::from(contrast_ratio(theme.colour().get(ink).srgb, theme.colour().get(target).srgb));
                assert!(reached && measured >= ratio, "{ratio}: {measured}");
            }
            Err(refused) => assert!(
                !reached && matches!(refused, ThemeError::FloorUnreachable { role, on: FloorTarget::Role(on), .. } if role == ink && on == target),
                "{ratio}: {refused}"
            ),
        }
    }
}

#[test]
fn at_lower_contrast_a_text_role_clears_the_surfaces_its_aliases_are_drawn_on() {
    let [ink, alias, faint, band] = labels();
    let mut design = Design::new(Mode::Dark);
    design.set(ink, literal("#e9edf3", 1.0, Keep::Fixed, softens("#7a7f86", 1.0), Some(Floor { ratio: 4.5, on: FloorOn::Panels })));
    design.set(alias, Source::Role { role: ink, alpha: None });
    design.set(faint, Source::Role { role: alias, alpha: Some(0.9) });
    design.set(band, literal("#5a5f66", 1.0, Keep::Fixed, None, None));
    let on: &'static [(Ground, &'static [(ColourRole, f32)])] = Box::leak(Box::new([(Ground::PANEL, &[] as &[_]), (Ground::PANEL, Box::leak(Box::new([(band, 1.0)])))]));
    let pairing = |name, role| Pairing { name, ink: PairingInk::Role(role), text: true, on, opacity: 1.0 };
    design.gate.pairings = Box::leak(Box::new([pairing("fixture.aliasInk", alias), pairing("fixture.faintInk", faint)]));
    let theme = design.derive(ThemeInputs { contrast: least(design.range), ..design.reference }).unwrap();
    let over_band = theme.colour().get(band).srgb.encoded();
    for role in [alias, faint] {
        let drawn = theme.colour().get(role);
        let ratio = crate::colour::ratio_encoded(crate::colour::over_encoded(drawn.srgb.encoded(), f64::from(pack_alpha(drawn.alpha)) / 255.0, over_band), over_band);
        assert!(ratio >= design.gate.text, "{}: {ratio}", role.name());
    }
}

#[test]
fn an_ink_is_measured_at_the_alpha_the_renderer_packs() {
    let black = Colour::opaque(hex("#000000"));
    let panel = Panel { canvas: black, lights: Vec::new(), tint: black, flat_tint: black, saturation: 1.0 };
    let white = with("#ffffff", 0.4565);
    assert_eq!(pack_alpha(white.alpha), 116);
    let ratio = bound(&panel, white);
    let drawn = crate::colour::ratio_encoded([116.0 / 255.0; 3], [0.0; 3]);
    assert!((ratio - drawn).abs() < 1e-12 && ratio < 4.5, "{ratio} {drawn}");
}

#[test]
fn a_ramp_colour_draws_the_colour_the_gate_measures() {
    let steps = ["#f2805a", "#b86243", "#764737", "#2a2f37", "#36587b", "#3f81c1", "#59aaf8"].map(hex);
    let ramp = crate::palette::Ramp::new(&steps);
    for t in [0.0, 0.23716667, 0.5, 0.731, 1.0] {
        let c = ramp.at(t);
        let [r, g, b, _] = c.premultiplied_linear();
        assert_eq!([r, g, b], c.srgb.linear(), "{t}");
    }
}

#[test]
fn a_floor_out_of_reach_one_way_is_solved_the_other_way() {
    let target = [[hex("#888888").encoded(); 2]];
    let on_grey = Against::new(&target);
    let white = hex("#ffffff");
    assert!(on_grey.worst(Colour::opaque(white)) < 4.5);
    let solved = crate::theme::solve_lightness(white, 1.0, on_grey, 4.5, true).unwrap();
    assert!(solved.oklch().l < hex("#888888").oklch().l);
    assert!(on_grey.worst(Colour::opaque(solved)) >= 4.5);
}

#[test]
fn the_order_of_colours_in_the_design_source_never_matters() {
    for mode in [Mode::Dark, Mode::Light] {
        let order = crate::generated::RESOLVE_ORDER_REVERSED[mode.index()];
        let theme = crate::theme::Derivation::new(ThemeInputs::reference(mode), &ModeDesign::live(mode)).run(&order).unwrap();
        assert_eq!(theme.colour(), Theme::built_in(mode).colour(), "{mode:?}");
    }
}

#[test]
fn a_custom_theme_derives_from_its_inputs_and_clears_every_floor() {
    let [glow, accent, fixed, offset, ink, on_accent, ramped] = labels();
    let mut design = Design::new(Mode::Dark);
    design.set(glow, Source::Input { input: Input::Glow, alpha: Some(0.3) });
    design.set(accent, Source::Input { input: Input::Accent, alpha: None });
    design.set(fixed, literal("#2c9e48", 1.0, Keep::Fixed, None, None));
    design.set(offset, literal("#171b22", 0.72, Keep::Offset(Anchor::Input(Input::Canvas)), None, None));
    design.set(ink, literal("#a2c4f0", 1.0, Keep::Hue(Anchor::Input(Input::Accent)), None, Some(Floor { ratio: 7.0, on: FloorOn::Panels })));
    design.set(on_accent, literal("#ffffff", 1.0, Keep::Fixed, None, Some(Floor { ratio: 4.5, on: FloorOn::Role(accent) })));
    design.set(ramped, Source::Ramp { ramp: RampKind::Sequential, step: 1 });
    design.keep = Keep::Hue(Anchor::Input(Input::Accent));
    design.gate.pairings = text_pairing("fixture.ink", ink);
    let inputs = ThemeInputs { canvas: hex("#14121b"), accent: hex("#f2a65a"), glow: hex("#d9826a"), ..design.reference };
    let theme = design.derive(inputs).unwrap();
    let c = |role| theme.colour().get(role);
    assert_eq!(c(CANVAS), Colour::opaque(inputs.canvas));
    assert_eq!(c(accent), Colour::opaque(inputs.accent));
    assert_eq!(c(glow), Colour::new(inputs.glow, 0.3));
    assert_eq!(c(fixed), Colour::opaque(hex("#2c9e48")));
    assert_ne!(c(offset).srgb, hex("#171b22"));
    assert_eq!(c(offset).alpha, 0.72);
    assert!(bound(&Panel::of(&design.gate, c), c(ink)) >= 7.0);
    assert!(contrast_ratio(c(on_accent).srgb, inputs.accent) >= 4.5);
    assert_eq!(theme.gate_report().text.iter().map(|i| i.name).collect::<Vec<_>>(), [design.gate.pairings[0].name]);
    let hue = |s: Srgb8| s.oklch().h;
    let apart = |a: f64, b: f64| (a - b).rem_euclid(360.0).min((b - a).rem_euclid(360.0));
    let turn = (hue(inputs.accent) - hue(design.reference.accent)).rem_euclid(360.0);
    let turned = |from: Srgb8, to: Srgb8| apart((hue(to) - hue(from)).rem_euclid(360.0), turn);
    assert!(turned(hex("#a2c4f0"), c(ink).srgb) < 10.0, "{:?}", c(ink));
    for (step, was) in theme.sequential().steps().iter().zip(&design.ramp) {
        assert!(turned(*was, step.srgb) < 8.0, "{step:?}");
    }
    assert_eq!(c(ramped), theme.sequential().steps()[1]);
}

#[test]
fn a_custom_theme_that_cannot_hold_contrast_is_refused_with_its_reason() {
    let [ink, faint] = labels();
    let mut design = Design::new(Mode::Dark);
    design.set(ink, literal("#ffffff", 1.0, Keep::Fixed, None, Some(Floor { ratio: 7.0, on: FloorOn::Panels })));
    let grey = ThemeInputs { canvas: hex("#777777"), ..design.reference };
    let refused = design.derive(grey).unwrap_err();
    assert!(matches!(refused, ThemeError::FloorUnreachable { role, on: FloorTarget::EveryPanel, .. } if role == ink), "{refused}");
    assert!(refused.to_string().contains(ink.name()), "{refused}");
    design.set(faint, literal("#222222", 1.0, Keep::Fixed, None, None));
    design.gate.pairings = text_pairing("fixture.faint", faint);
    let refused = design.derive(design.reference).unwrap_err();
    assert!(matches!(refused, ThemeError::TextBelowGate { name, .. } if name == design.gate.pairings[0].name), "{refused}");
    let (min, max) = design.range;
    let low = design.derive(ThemeInputs { contrast: (min - 1.0) as f32, ..design.reference }).unwrap_err();
    assert!(matches!(low, ThemeError::ContrastOutOfRange { min: m, max: x, .. } if m == min && x == max), "{low}");
    assert!(design.derive(ThemeInputs { contrast: f32::NAN, ..design.reference }).is_err());
}

#[test]
fn contrast_moves_inks_and_hairlines_between_their_ends_through_the_reference() {
    let [accent, fixed, hairline, ink, alias, faint] = labels();
    for (mode, rule_ink, ends, start) in [(Mode::Dark, "#ffffff", ["#d6dbe2", "#ffffff"], "#ebedf1"), (Mode::Light, "#141820", ["#2a2f36", "#000000"], "#15181b")] {
        let mut design = Design::new(mode);
        design.reference.contrast = 75.0;
        design.set(accent, Source::Input { input: Input::Accent, alpha: None });
        design.set(fixed, literal("#2c9e48", 0.5, Keep::Fixed, None, None));
        let rule = |a: f32| Colour::new(hex(rule_ink), a);
        design.set(hairline, literal(rule_ink, 0.12, Keep::Fixed, Some(Ends { soft: rule(0.05), strong: rule(0.19) }), None));
        let [soft, strong] = ends.map(|e| Colour::opaque(hex(e)));
        design.set(ink, literal(start, 1.0, Keep::Fixed, Some(Ends { soft, strong }), Some(Floor { ratio: 4.5, on: FloorOn::Panels })));
        design.set(alias, Source::Role { role: ink, alpha: None });
        design.set(faint, Source::Role { role: ink, alpha: Some(0.6) });
        let at = |contrast: f32| design.derive(ThemeInputs { contrast, ..design.reference }).unwrap();
        let (low, mid, reference, high) = (at(least(design.range)), at(62.5), at(75.0), at(100.0));
        let c = |theme: &Theme, role| theme.colour().get(role);
        assert_eq!(c(&reference, ink), Colour::opaque(hex(start)), "{mode:?}");
        assert_eq!(c(&reference, hairline).alpha, 0.12, "{mode:?}");
        assert_eq!((c(&low, hairline).alpha, c(&high, hairline).alpha), (0.05, 0.19), "{mode:?}: the ends are reached at the ends of the range");
        assert!((c(&mid, hairline).alpha - 0.085).abs() < 1e-6, "{mode:?}: halfway to the soft end is halfway in alpha: {}", c(&mid, hairline).alpha);
        assert_eq!(c(&high, ink), strong, "{mode:?}");
        let canvas = design.reference.canvas;
        let ratio = |theme: &Theme| contrast_ratio(c(theme, ink).srgb, canvas);
        assert!(ratio(&low) < ratio(&mid) && ratio(&mid) < ratio(&reference) && ratio(&reference) < ratio(&high), "{mode:?}: contrast rises with the setting");
        assert!(bound(&Panel::of(&design.gate, |r| c(&low, r)), c(&low, ink)) >= design.gate.text, "{mode:?}: the soft end is held at the text floor");
        for theme in [&low, &mid, &high] {
            assert_eq!((c(theme, fixed), c(theme, accent)), (c(&reference, fixed), c(&reference, accent)), "{mode:?}");
            assert_eq!(c(theme, alias), c(theme, ink), "{mode:?}");
            assert_eq!(c(theme, faint), c(theme, ink).with_alpha(0.6), "{mode:?}");
        }
    }
}

#[test]
fn tokens_resolve_for_any_interface_scale_with_device_hairlines() {
    let one = Tokens::resolve(Theme::dark(), Scale::ONE);
    let s = Scale::new(1.5).unwrap();
    assert_eq!((s.px(8.0), s.device(1.0)), (12.0, 1.0));
    for factor in [1.0, 1.25, 1.5, 1.75, 2.0] {
        let scale = Scale::new(factor).unwrap();
        let t = Tokens::resolve(Theme::dark(), scale);
        for role in StrokeRole::ALL {
            let (at, was) = (t.stroke.get(role), one.stroke.get(role));
            assert!(at == scale.px(was) || at == scale.device(was), "{role:?} {at} {was}");
        }
        assert!(SpaceRole::ALL.iter().all(|&r| t.space.get(r) == scale.px(one.space.get(r))));
        assert!(RadiusRole::ALL.iter().all(|&r| t.radius.get(r) == scale.px(one.radius.get(r))));
        for role in TypeRole::ALL {
            let (at, was) = (t.type_scale.get(role), one.type_scale.get(role));
            assert_eq!((at.size, at.line_height), (scale.px(was.size), scale.px(was.line_height)), "{role:?}");
            assert!(at.size >= t.type_min_size, "{role:?}");
        }
        assert_eq!(t.focus_ring.width, t.stroke.get(FOCUS_RING.width));
        assert_eq!(t.motion, one.motion);
    }
    assert_eq!(s.hairline_centre(10.7), 10.5);
    assert_eq!(s.snap(10.7), 11.0);
    assert!(Scale::new(0.0).is_err() && Scale::new(f32::INFINITY).is_err());
}

#[test]
fn ramps_interpolate_through_their_steps_in_oklab() {
    for steps in [&["#202c3d", "#293e5c", "#325384", "#3a69ad", "#4a83d6", "#659ff4", "#8dbfff"][..], &["#c2460d", "#da8061", "#aecef1", "#0074ca"]] {
        let steps: Vec<Srgb8> = steps.iter().map(|s| hex(s)).collect();
        let ramp = crate::palette::Ramp::new(&steps);
        let last = (steps.len() - 1) as f32;
        for (i, step) in ramp.steps().iter().enumerate() {
            assert_eq!(ramp.at(i as f32 / last).srgb, step.srgb);
        }
        assert_eq!(ramp.at(-1.0).srgb, steps[0]);
        assert_eq!(ramp.at(f32::NAN).srgb, steps[0]);
        let half = ramp.at(0.5 / last).oklab();
        let (a, b) = (ramp.steps()[0].oklab(), ramp.steps()[1].oklab());
        for k in 0..3 {
            assert!((half[k] - (a[k] + b[k]) / 2.0).abs() < 0.004);
        }
        assert_eq!(ramp.at_signed(0.0), ramp.at(0.5));
    }
}

#[test]
fn a_spring_settles_as_the_boards_do() {
    let axis = Motion { duration_ms: 320, easing: Easing::Spring };
    let spring = axis.spring().unwrap();
    assert_eq!(spring.omega, SPRING_OMEGA_SETTLE / axis.seconds());
    let mut f = Follower { position: 1.0, velocity: 0.0 };
    for _ in 0..32 {
        f = spring.step(f, 0.0, axis.seconds() / 32.0);
    }
    let closed = (1.0 + SPRING_OMEGA_SETTLE) * (-SPRING_OMEGA_SETTLE).exp();
    assert!((f.position - closed).abs() < 1e-4, "{} {closed}", f.position);
    assert!((axis.progress(axis.seconds()) - (1.0 - closed)).abs() < 1e-5);
    let grid: Vec<f32> = (0..=40).map(|k| axis.progress(axis.seconds() * k as f32 / 20.0)).collect();
    assert!(grid.windows(2).all(|w| w[0] <= w[1]), "{grid:?}");
    assert!((axis.progress(10.0 * axis.seconds()) - 1.0).abs() < 1e-6);
    assert_eq!(axis.progress(-1.0), 0.0);
    let hover = Motion { duration_ms: 90, easing: Easing::CubicBezier(CubicBezier { x1: 0.2, y1: 0.0, x2: 0.0, y2: 1.0 }) };
    assert!(hover.progress(0.0).abs() < 1e-6 && (hover.progress(hover.seconds()) - 1.0).abs() < 1e-6);
    assert!(hover.progress(hover.seconds() / 2.0) > 0.5);
    assert_eq!(Motion { duration_ms: 0, easing: Easing::None }.progress(0.0), 1.0);
    let late = Motion { duration_ms: 90, easing: Easing::CubicBezier(CubicBezier { x1: 1.0, y1: 0.0, x2: 1.0, y2: 0.0 }) };
    assert_eq!((late.progress(0.0), late.progress(late.seconds())), (0.0, 1.0));
    assert_eq!(axis.progress(f32::MAX), 1.0);
    let refused = ThemeError::ContrastOutOfRange { contrast: 50.0, min: 50.00000001, max: 100.0 };
    assert!(refused.to_string().contains("outside 50.00000001 to 100"), "{refused}");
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
        (t.colour.get(GLASS_FINISH.edge), t.stroke.get(GLASS_FINISH.edge_width), t.colour.get(GLASS_FINISH.highlight))
    );
    let flat = t.glass(GlassTier::Flat, GlassSurface::Overlay);
    assert_eq!((flat.tint, flat.blur, flat.saturation), (t.colour.get(overlay.flat_tint), 0.0, 1.0));
    assert_eq!(flat.shadow, t.elevation.get(overlay.elevation));
    for (layer, at_one) in flat.shadow.iter().zip(one.elevation.get(overlay.elevation)) {
        assert_eq!(layer.spread, at_one.spread * 2.0);
    }
    let backdrop = t.backdrop();
    assert_eq!(backdrop.lights.map(|c| c.alpha), BACKDROP_LIGHTS.map(|r| ModeDesign::live(Mode::Light).reference_value(r).alpha));
    assert_eq!(backdrop.bake_blur, one.blur.get(BACKDROP_BAKE_BLUR) * 2.0);
}

#[test]
fn colours_carry_srgb_and_linear_light() {
    let c = Colour::new(hex("#ffffff"), 0.5);
    assert_eq!(c.linear(), [1.0, 1.0, 1.0]);
    assert_eq!(c.premultiplied_linear(), [0.5, 0.5, 0.5, 0.5]);
    assert!((Colour::opaque(hex("#808080")).linear()[0] - 0.215_861).abs() < 1e-5);
    assert_eq!(hex("#A1B2C3").to_hex(), "#a1b2c3");
    assert!(Srgb8::from_hex("#12345").is_err() && Srgb8::from_hex("#12345g").is_err());
    let (blue, lavender) = (hex("#245fd4"), hex("#bcb8e2"));
    assert_eq!((blue.mixed(hex("#ffffff"), 0.0), blue.mixed(hex("#ffffff"), 1.0)), (blue, hex("#ffffff")));
    let turned = blue.with_hue_of(lavender).oklch();
    assert!((turned.h - lavender.oklch().h).abs() < 2.0 && (turned.l - blue.oklch().l).abs() < 0.01, "{turned:?}");
    assert_eq!(blue.with_hue_of(hex("#808080")), blue, "a grey has no hue to lend");
    let muted = hex("#7a8f6e");
    assert_eq!(muted.with_chroma(1.0), muted, "100% leaves a colour exactly as it was");
    let (vivid, soft) = (muted.with_chroma(2.0).oklch(), muted.with_chroma(0.5).oklch());
    let held = |c: crate::colour::Oklch| (c.l - muted.oklch().l).abs() < 0.01 && (c.h - muted.oklch().h).abs() < 2.0;
    assert!(held(vivid) && held(soft) && vivid.c > muted.oklch().c * 1.8 && soft.c < muted.oklch().c * 0.6, "{vivid:?} {soft:?}");
    let pushed = blue.with_chroma(2.0).oklch();
    assert!(pushed.c >= blue.oklch().c && (pushed.h - blue.oklch().h).abs() < 2.0 && (pushed.l - blue.oklch().l).abs() < 0.01, "a colour near the gamut edge keeps its hue and lightness instead of clipping: {pushed:?}");
}

#[test]
fn the_renderer_draws_what_the_design_may_ask_for() {
    let backdrop = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../scene-render/src/backdrop.rs"));
    let lights = backdrop.split("= backdrop.lights;").next().and_then(|head| head.rsplit("let [").next()).expect("the renderer destructures the lights");
    assert_eq!(lights.trim_end().trim_end_matches(']').split(',').count(), crate::generated::RENDERER_LIGHTS, "{lights}");
    let renderer = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../scene-render/src/lib.rs"));
    let stride: usize = renderer.split("const RAMP_STRIDE: usize = ").nth(1).and_then(|t| t.split(';').next()).and_then(|n| n.trim().parse().ok()).expect("RAMP_STRIDE");
    assert_eq!(stride - 1, crate::generated::RENDERER_RAMP_STOPS);
}

#[test]
fn the_gate_and_the_material_saturate_and_hold_with_the_coefficients_the_glass_shader_uses() {
    let shader = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../scene-render/src/marks.wgsl"));
    for needle in ["let luma = dot(rgb, vec3f(", "let y = dot(lin, vec3f("] {
        let line = shader.lines().find(|l| l.contains(needle)).unwrap_or_else(|| panic!("the shader computes {needle}"));
        let inside = line.split("vec3f(").nth(1).and_then(|t| t.split(')').next()).expect("three coefficients");
        let read: Vec<f64> = inside.split(',').map(|v| v.trim().parse().expect("a number")).collect();
        assert_eq!(read, crate::colour::LUMA.to_vec(), "{line}");
    }
    assert!(shader.contains("clamp(mix(vec3f(luma), rgb, amount), vec3f(0.0), vec3f(1.0))"), "the shader mixes from luma towards the colour by the saturation");
    assert!(shader.contains("lin * (window.y / y)") && shader.contains("lin + (vec3f(1.0) - lin) * ((window.x - y) / (1.0 - y))"), "the shader holds luminance as the material does");
    assert!(shader.contains(&format!("{:.1}", crate::glass::WINDOW_STEPS)), "the shader unpacks the window in the steps the material quantises to");
}

fn worst_text_ratio(material: &Material, inks: &[(ColourRole, Colour)]) -> (f64, ColourRole, [f64; 3]) {
    let n = 33;
    let mut worst = (f64::INFINITY, ColourRole::TextPrimary, [0.0; 3]);
    for r in 0..n {
        for g in 0..n {
            for b in 0..n {
                let ground = [r, g, b].map(|v| f64::from(v) / f64::from(n - 1));
                let glass = material.composite(ground);
                for &(role, ink) in inks {
                    let ratio = crate::colour::ratio_encoded(ink.srgb.encoded(), glass);
                    if ratio < worst.0 {
                        worst = (ratio, role, ground);
                    }
                }
            }
        }
    }
    worst
}

#[test]
fn every_legible_role_holds_the_text_ratio_on_every_glass_level_over_any_backdrop() {
    let mut themes = appearance_themes();
    for glass in [40.0, 60.0, 100.0] {
        themes.push(Theme::built_in(Mode::Dark).with_appearance(&Appearance { glass, chrome_glass: glass, ..Appearance::REFERENCE }));
        themes.push(Theme::built_in(Mode::Light).with_appearance(&Appearance { glass, chrome_glass: glass, ..Appearance::REFERENCE }));
    }
    let mut held = 0;
    for theme in &themes {
        let t = Tokens::resolve(theme, Scale::ONE);
        let inks: Vec<(ColourRole, Colour)> = crate::generated::GLASS_LEGIBLE.iter().map(|&r| (r, t.colour(r))).collect();
        for surface in GlassSurface::ALL {
            let m = t.material(surface);
            assert!(m.legible, "{:?} {surface:?} found no window that keeps its text legible: tint {:?}, inks {:?}", t.mode, m.tint, inks.iter().map(|(r, c)| (r.name(), c.srgb.to_hex(), crate::colour::ratio_encoded(c.srgb.encoded(), m.tint.srgb.encoded()))).collect::<Vec<_>>());
            let (ratio, role, ground) = worst_text_ratio(&m, &inks);
            assert!(ratio >= GATE.text, "{:?} {surface:?}: {} is {ratio:.3}:1 over {ground:?} inside window {:?}", t.mode, role.name(), m.window);
            held += usize::from(m.window != [0.0, 1.0]);
        }
    }
    assert!(held > 0, "no level needed its luminance held, so the test proves nothing about the window");
}

const GLOW_SHOWS_THROUGH: f64 = 3.0;

#[test]
fn text_on_a_widget_panel_over_every_corner_of_each_built_in_theme_s_backdrop_clears_the_gate_and_the_lights_show_through() {
    use crate::library::BuiltInTheme;
    for built_in in BuiltInTheme::all() {
        for mode in [Mode::Dark, Mode::Light] {
            let theme = Theme::overridden(built_in.half(mode).inputs, &built_in.overrides(mode)).expect("a built-in theme derives");
            let tokens = Tokens::resolve(&theme.with_appearance(&Appearance::of(&built_in.style, ChartMotion::Smooth)), Scale::ONE);
            let backdrop = tokens.backdrop();
            let material = tokens.material(GlassSurface::Panel);
            let bare = Panel { canvas: backdrop.canvas, lights: backdrop.lights.to_vec(), tint: backdrop.canvas.with_alpha(0.0), flat_tint: backdrop.canvas.with_alpha(0.0), saturation: 1.0 };
            let corners: Vec<[f64; 3]> = (0..1usize << backdrop.lights.len()).map(|lit| material.composite(bare.drawn(|i| (lit >> i & 1) as f64)[0])).collect();
            for (lit, panel) in corners.iter().enumerate() {
                for role in crate::generated::GLASS_LEGIBLE {
                    let ratio = crate::colour::ratio_encoded(tokens.colour(role).srgb.encoded(), *panel);
                    assert!(ratio >= GATE.text, "{} {mode:?}: {} is {ratio:.3}:1 on a panel over lights {lit:b}", built_in.id, role.name());
                }
            }
            if mode == Mode::Dark && built_in.style.backdrop == BackdropStyle::Ambient && built_in.style.panels == PanelStyle::Glass {
                let apart = corners.iter().map(|c| (0..3).map(|k| (c[k] - corners[0][k]).abs()).fold(0.0, f64::max)).fold(0.0, f64::max);
                assert!(apart * 255.0 >= GLOW_SHOWS_THROUGH, "{} {mode:?}: a panel over the lights differs from one over the bare canvas by {:.2} levels", built_in.id, apart * 255.0);
            }
        }
    }
}

#[test]
fn the_window_follows_the_palette_and_is_open_when_the_tint_is_opaque() {
    let t = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE);
    let solid = Tokens::resolve(&Theme::built_in(Mode::Dark).with_appearance(&Appearance { glass: 100.0, ..Appearance::REFERENCE }), Scale::ONE);
    let (m, s) = (t.material(GlassSurface::Overlay), solid.material(GlassSurface::Overlay));
    assert_eq!(s.window, [0.0, 1.0], "an opaque tint needs no window");
    let inks = crate::generated::GLASS_LEGIBLE.map(|r| t.colour(r));
    let (thinner, legible) = crate::glass::legible_window(m.tint.with_alpha(m.tint.alpha * 0.6), &inks, GATE.text);
    assert!(legible && thinner[1] < m.window[1], "a thinner tint holds the backdrop darker: {thinner:?} against {:?}", m.window);
    let light = Tokens::resolve(Theme::built_in(Mode::Light), Scale::ONE).material(GlassSurface::Overlay);
    assert!(light.window[0] > 0.0 && light.window[1] == 1.0, "dark ink on a light tint lifts the backdrop: {:?}", light.window);
    assert_eq!(m.tint, t.colour(GlassSurface::Overlay.spec().tint), "the material takes its tint from the palette's role");
}

#[test]
fn materials_resolve_every_level_from_the_design() {
    let one = Tokens::resolve(Theme::built_in(Mode::Light), Scale::ONE);
    let two = Tokens::resolve(Theme::built_in(Mode::Light), Scale::new(2.0).unwrap());
    for surface in GlassSurface::ALL {
        let spec = surface.spec();
        let (a, b) = (one.material(surface), two.material(surface));
        assert_eq!((b.blur, b.radius, b.edge_width), (a.blur * 2.0, a.radius * 2.0, two.stroke.get(GLASS_FINISH.edge_width)), "{surface:?} scales");
        assert_eq!((b.saturation, b.solid, b.rim, b.flat_tint), (spec.saturation[1], spec.solid, spec.rim, one.colour(spec.flat_tint)), "{surface:?}");
        assert_eq!(b.shadow, two.elevation.get(spec.elevation));
    }
    assert!(one.material(GlassSurface::Chrome).solid && !one.material(GlassSurface::Overlay).solid, "glass is for floating surfaces; the chrome is solid");
    assert_eq!(Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE).material(GlassSurface::Window).saturation, GlassSurface::Window.spec().saturation[0]);
    let solid = one.glass(GlassTier::Solid, GlassSurface::Overlay);
    assert_eq!((solid.tint.alpha, solid.blur), (1.0, 0.0), "reduce transparency is opaque");
}

fn appearance_themes() -> Vec<Theme> {
    let mut themes = vec![Theme::dark().clone(), Theme::light().clone()];
    for mode in [Mode::Dark, Mode::Light] {
        themes.push(Theme::custom(ThemeInputs { contrast: least_contrast(), ..ThemeInputs::reference(mode) }).unwrap());
    }
    themes.push(Theme::custom(ThemeInputs { glow: hex("#c79af0"), ..ThemeInputs::LIGHT }).unwrap());
    themes
}

fn scales() -> [Scale; 2] {
    [Scale::ONE, Scale::new(1.5).unwrap()]
}

fn passes_gate(theme: &Theme) -> bool {
    crate::gate::check(&Gate::of(&GATE, theme.colour(), theme.series().colours(), theme.mode())).is_ok()
}

#[test]
fn the_reference_appearance_resolves_today_s_tokens_field_for_field() {
    for theme in appearance_themes() {
        let same = theme.with_appearance(&Appearance::REFERENCE);
        assert_eq!(same, theme, "{:?}", theme.inputs());
        let glazed_and_back = theme.with_appearance(&Appearance { glass: 50.0, chrome_glass: 95.0, corners: Corners { scale: 30.0, ..Appearance::REFERENCE.corners }, chart_motion: ChartMotion::Cinematic, ..Appearance::REFERENCE }).with_appearance(&Appearance::default());
        assert_eq!(glazed_and_back, theme, "{:?}", theme.inputs());
        for scale in scales() {
            assert_eq!(Tokens::resolve(&same, scale), Tokens::resolve(&theme, scale), "{:?} at {scale:?}", theme.inputs());
        }
    }
}

#[test]
fn glass_follows_widget_surfaces_and_chrome_glass_the_app_s_own() {
    let theme = Theme::dark();
    let plain = Tokens::resolve(theme, Scale::ONE);
    let at = |appearance: Appearance| Tokens::resolve(&theme.with_appearance(&appearance), Scale::ONE);
    let recipe = |tokens: &Tokens, surface| tokens.glass(GlassTier::Full, surface);
    let flat = |tokens: &Tokens, surface| tokens.glass(GlassTier::Flat, surface).tint.alpha;

    let stronger = at(Appearance { glass: 90.0, ..Appearance::REFERENCE });
    for surface in [GlassSurface::Panel, GlassSurface::Overlay] {
        assert!(recipe(&stronger, surface).tint.alpha > recipe(&plain, surface).tint.alpha, "{surface:?} is more opaque");
        assert!(flat(&stronger, surface) > flat(&plain, surface), "{surface:?} flat is more opaque");
        assert!(recipe(&stronger, surface).blur < recipe(&plain, surface).blur, "{surface:?} blurs less");
        assert_eq!(recipe(&stronger, surface).tint.srgb, recipe(&plain, surface).tint.srgb, "{surface:?} keeps its tint");
    }
    assert_eq!(recipe(&stronger, GlassSurface::Chrome), recipe(&plain, GlassSurface::Chrome), "glass leaves the chrome alone");
    assert_eq!(stronger.appearance.glass, 90.0);

    let chrome = at(Appearance { chrome_glass: 95.0, ..Appearance::REFERENCE });
    assert!(recipe(&chrome, GlassSurface::Chrome).tint.alpha > recipe(&plain, GlassSurface::Chrome).tint.alpha);
    assert!(flat(&chrome, GlassSurface::Chrome) > flat(&plain, GlassSurface::Chrome));
    assert!(recipe(&chrome, GlassSurface::Chrome).blur < recipe(&plain, GlassSurface::Chrome).blur);
    for surface in [GlassSurface::Panel, GlassSurface::Overlay] {
        assert_eq!(recipe(&chrome, surface), recipe(&plain, surface), "chrome glass leaves {surface:?} alone");
    }

    let floating = at(Appearance { opacity: [91, 50, 81, 100], ..Appearance::REFERENCE });
    assert_eq!(floating.materials, plain.materials);
    assert_eq!(stronger.floating_materials, plain.floating_materials);
    let menu = floating.floating_material(FloatingSurface::Menu);
    let hover = floating.floating_material(FloatingSurface::Hover);
    let popup = floating.floating_material(FloatingSurface::Popup);
    let dialog = floating.floating_material(FloatingSurface::Dialog);
    assert_eq!((menu.tint.alpha, hover.tint.alpha, popup.tint.alpha, dialog.tint.alpha), (0.91, 0.5, 0.81, 1.0));
    assert_eq!((dialog.blur, dialog.flat_tint.alpha, dialog.window), (0.0, 1.0, [0.0, 1.0]));
    assert!(hover.window[1] < menu.window[1] && hover.legible && menu.legible);

    let solid = at(Appearance { glass: 100.0, chrome_glass: 100.0, ..Appearance::REFERENCE });
    for surface in GlassSurface::ALL {
        let glass = recipe(&solid, surface);
        assert_eq!((glass.tint.alpha, glass.blur), (1.0, 0.0), "{surface:?} is solid at the top of the range");
        assert_eq!(solid.glass(GlassTier::Flat, surface).tint.alpha, 1.0, "{surface:?}'s flat tint is opaque at its solid end");
    }
}

#[test]
fn a_flat_tint_changed_in_the_design_changes_what_chrome_glass_is_held_at() {
    let live = ModeDesign::live(Mode::Dark);
    let mut glass = GATE.glass;
    glass[GlassSurface::Chrome as usize].1 = ColourRole::GlassHighlight;
    let gate = GateDesign { glass, ..GATE };
    let view = ModeDesign { gate: &gate, ..live };
    let solid = Appearance { chrome_glass: 100.0, ..Appearance::REFERENCE };
    assert_eq!(Theme::dark().with_appearance(&solid).appearance().chrome_glass, 100.0, "the shipped design reaches solid chrome");
    let theme = Theme::derive(view.reference, &view).expect("the edited design derives at its reference");
    let held = theme.with_appearance_in(&view, &solid).appearance().chrome_glass;
    assert!(held < 100.0, "with the highlight as its flat tint, solid chrome would draw an opaque highlight under its inks; chrome glass is held at {held}");
}

#[test]
fn the_corner_scale_scales_every_radius_role_but_a_round_one() {
    for scale in scales() {
        let plain = Tokens::resolve(Theme::light(), scale);
        let at = |by: f32| Tokens::resolve(&Theme::light().with_appearance(&Appearance { corners: Corners { scale: by, ..Appearance::REFERENCE.corners }, ..Appearance::REFERENCE }), scale);
        let (double, square) = (at(200.0), at(0.0));
        for role in RadiusRole::ALL {
            let (want_double, want_square) = if role == RadiusRole::Round { (plain.radius.get(role), plain.radius.get(role)) } else { (plain.radius.get(role) * 2.0, 0.0) };
            assert_eq!(double.radius.get(role), want_double, "{role:?} at {scale:?}");
            assert_eq!(square.radius.get(role), want_square, "{role:?} at {scale:?}");
        }
        assert_eq!(double.focus_ring.row_radius, double.radius.get(RadiusRole::Control), "the focus ring follows the radius");
        assert_eq!(double.glass(GlassTier::Full, GlassSurface::Panel).radius, double.radius.get(RadiusRole::Panel));
        for surface in GlassSurface::ALL {
            let spec = surface.spec();
            assert_eq!(double.material(surface).radius, double.radius.get(spec.radius), "the {surface:?} material follows the radius");
            assert_eq!(Material { radius: plain.material(surface).radius, ..double.material(surface) }, plain.material(surface), "radius changes nothing else in the {surface:?} material");
        }
        assert_eq!(Tokens { radius: plain.radius, focus_ring: plain.focus_ring, appearance: plain.appearance, materials: plain.materials, floating_materials: plain.floating_materials, ..double }, plain, "radius changes nothing else");
    }
}

#[test]
fn glass_is_held_where_the_gate_still_passes_and_never_below_it() {
    for theme in appearance_themes() {
        for glass in [40.0, 47.5, 55.0, 62.5, 70.0, 85.0, 92.5, 100.0] {
            for chrome_glass in [40.0, 100.0] {
                let wanted = Appearance { glass, chrome_glass, ..Appearance::REFERENCE };
                let got = theme.with_appearance(&wanted);
                assert!(passes_gate(&got), "{:?} at {wanted:?}", theme.inputs());
                assert_eq!(got.gate_report(), &crate::gate::check(&Gate::of(&GATE, got.colour(), got.series().colours(), got.mode())).unwrap());
                let effective = got.appearance();
                assert!(Appearance::GLASS.contains(&effective.glass) && Appearance::CHROME_GLASS.contains(&effective.chrome_glass));
                if effective.glass != glass {
                    assert!((effective.glass - glass).abs() <= (theme.appearance().glass - glass).abs(), "held between the reference and the wish");
                    let further = Appearance { glass: f32::midpoint(effective.glass, glass), ..*effective };
                    assert_ne!(theme.with_appearance(&further).appearance().glass, further.glass, "a value past the held one fails the gate");
                }
            }
        }
    }
}

#[test]
fn an_appearance_outside_its_ranges_is_clamped_into_them() {
    let corners = Corners { scale: 900.0, radii: Radii { panel: -3.0, chip: f32::NAN, overlay: 40.0, ..Appearance::REFERENCE.corners.radii } };
    let wild = Theme::dark().with_appearance(&Appearance { glass: 500.0, chrome_glass: f32::NAN, corners, ..Appearance::REFERENCE });
    let held = Corners { scale: *Corners::SCALE.end(), radii: Radii { panel: 0.0, chip: 0.0, overlay: crate::ROUND, ..Appearance::REFERENCE.corners.radii } };
    assert_eq!(*wild.appearance(), Appearance { glass: 100.0, chrome_glass: Appearance::REFERENCE.chrome_glass, corners: held, ..Appearance::REFERENCE });
}

#[test]
fn chart_motion_sets_the_chart_durations_and_followers_and_smooth_is_today_s() {
    let at = |chart_motion| Tokens::resolve(&Theme::dark().with_appearance(&Appearance { chart_motion, ..Appearance::REFERENCE }), Scale::ONE);
    let (snappy, smooth, cinematic) = (at(ChartMotion::Snappy), at(ChartMotion::Smooth), at(ChartMotion::Cinematic));
    assert_eq!(Appearance::REFERENCE.chart_motion, ChartMotion::Smooth);
    assert_eq!(smooth, Tokens::resolve(Theme::dark(), Scale::ONE));
    let chart = [MotionRole::Digit, MotionRole::Settle, MotionRole::Enter, MotionRole::Exit, MotionRole::Widen, MotionRole::Split, MotionRole::Axis, MotionRole::Slide, MotionRole::Fold];
    for role in MotionRole::ALL {
        let (s, m, c) = (snappy.motion.get(role), smooth.motion.get(role), cinematic.motion.get(role));
        assert_eq!((s.easing, c.easing), (m.easing, m.easing), "{role:?} keeps its easing");
        if chart.contains(&role) {
            assert_eq!(s.duration_ms, m.duration_ms.div_ceil(2), "{role:?} snappy is half");
            assert_eq!(c.duration_ms, (m.duration_ms * 16 + 4) / 9, "{role:?} cinematic is 16/9");
        } else {
            assert_eq!((s, c), (m, m), "{role:?} is interface motion, not chart motion");
        }
    }
    let rank = |t: &Tokens| (t.followers.rank_follower.interval_count, t.followers.rank_follower.min_ms, t.followers.rank_follower.max_ms);
    assert_eq!(rank(&smooth), (2, 520, 520));
    assert_eq!(rank(&snappy), (2, 260, 260));
    assert_eq!(rank(&cinematic), (2, 924, 924));
    let axis = |t: &Tokens| (t.followers.axis_follower.grow_ratio, t.followers.axis_follower.shrink_ratio, t.followers.axis_follower.shrink_delay_ms);
    assert_eq!(axis(&snappy), (0.4, 0.18, 200));
    assert_eq!(axis(&cinematic), (0.4, 0.18, 711));
    let spring = |t: &Tokens| t.motion.axis.spring().unwrap().omega;
    assert!(spring(&snappy) > spring(&smooth) && spring(&smooth) > spring(&cinematic), "the axis spring settles in its scaled time");
    assert_eq!(Tokens { motion: smooth.motion, followers: smooth.followers, appearance: smooth.appearance, ..cinematic }, smooth, "chart motion changes nothing else");
}

#[test]
fn chrome_group_ink_report_follows_sidebar_glass() {
    let at = |chrome_glass: f32| Theme::light().with_appearance(&Appearance { glass: 100.0, chrome_glass, ..Appearance::REFERENCE });
    let on_chrome = |theme: &Theme| {
        let panel = Panel::on(&GATE, Ground::Glass(GlassSurface::Chrome), |role| theme.colour().get(role));
        PanelSurfaces::over(&panel).unwrap().all().worst(theme.colour().get(ColourRole::TextSecondary))
    };
    let (solid, glazed) = (at(100.0), at(40.0));
    assert!(glazed.appearance().chrome_glass < 100.0, "chrome glass moves: {:?}", glazed.appearance());
    let sidebar = solid.colour().get(GATE.glass[GlassSurface::Chrome as usize].1);
    assert_eq!(sidebar.alpha, 1.0);
    let opaque = f64::from(contrast_ratio(solid.colour().get(ColourRole::TextSecondary).srgb, sidebar.srgb));
    assert!((on_chrome(&solid) - opaque).abs() < 0.01, "on the opaque sidebar it measures {} against {opaque}", on_chrome(&solid));
    assert_ne!(on_chrome(&solid), on_chrome(&glazed), "the chrome ground follows the sidebar's glass");
}

#[test]
fn positive_rank_settling_time_survives_chart_motion_scaling() {
    let moving = Follower { position: 0.0, velocity: 3.0 };
    for seconds in [0.0, -1.0, f32::NAN] {
        for dt in [1.0 / 60.0, 0.0] {
            let stepped = Spring::settling_in(seconds).step(moving, 40.0, dt);
            assert_eq!(stepped, Follower { position: 40.0, velocity: 0.0 }, "a spring that settles in {seconds} s is settled after {dt} s");
        }
    }
    let gliding = Spring::settling_in(0.4).step(moving, 40.0, 1.0 / 60.0);
    assert!(gliding.position > 0.0 && gliding.position < 40.0, "{gliding:?}");
}

#[test]
fn a_passing_joint_glass_request_is_preserved() {
    use crate::appearance::glaze;
    let base = Theme::dark();
    let mut colour = *base.colour();
    colour.surface_canvas = Colour::opaque(hex("#b0b0b0"));
    colour.glass_chrome = Colour::new(hex("#0f1114"), 0.824);
    colour.glass_chrome_flat = Colour::new(hex("#0f1114"), 0.97);
    colour.fill_control_hover = Colour::new(hex("#f1f3f7"), 0.08);
    colour.text_tertiary = Colour::opaque(hex("#a3b0bd"));
    let bands: &'static [(ColourRole, f32)] = &[(ColourRole::FillControlHover, 1.0), (ColourRole::Warning, 0.3)];
    let on: &'static [(Ground, &'static [(ColourRole, f32)])] = Box::leak(Box::new([(Ground::Glass(GlassSurface::Chrome), bands)]));
    let pairings: &'static [Pairing] = Box::leak(Box::new([Pairing { name: "fixture.mark", ink: PairingInk::Role(ColourRole::TextTertiary), text: false, on, opacity: 1.0 }]));
    let design = GateDesign { pairings, pending: &[], ..GATE };
    let view = ModeDesign { gate: &design, ..ModeDesign::live(Mode::Dark) };
    let at = |glass: f32, chrome_glass: f32| Appearance { glass, chrome_glass, ..Appearance::REFERENCE };
    let passes = |appearance: Appearance| glaze(&view, &colour, &base.tints(), base.series(), &appearance).is_some_and(|g| g.appearance == appearance);
    assert!(!passes(at(95.0, Appearance::REFERENCE.chrome_glass)), "the fixture fails with chrome glass at its reference");
    let wanted = at(95.0, 100.0);
    let fitted = glaze(&view, &colour, &base.tints(), base.series(), &wanted).expect("the request passes");
    assert_eq!((fitted.appearance.glass, fitted.appearance.chrome_glass), (95.0, 100.0), "a request that passes jointly comes back as asked");
}

#[test]
fn lower_contrast_honours_a_pending_chrome_pairings_recorded_floor() {
    let [ink, faint] = labels();
    let mut design = Design::new(Mode::Dark);
    design.set(ink, literal("#e9edf3", 1.0, Keep::Fixed, softens("#7a7f86", 1.0), Some(Floor { ratio: 4.5, on: FloorOn::Panels })));
    design.set(faint, Source::Role { role: ink, alpha: None });
    let on: &'static [(Ground, &'static [(ColourRole, f32)])] = &[(Ground::PANEL, &[])];
    design.gate.pairings = Box::leak(Box::new([
        Pairing { name: "fixture.ink", ink: PairingInk::Role(ink), text: true, on, opacity: 1.0 },
        Pairing { name: "fixture.faintInk", ink: PairingInk::Role(faint), text: true, on, opacity: 0.14 },
    ]));
    design.gate.pending = &[("fixture.faintInk", 1.05)];
    let theme = design.derive(ThemeInputs { contrast: least(design.range), ..design.reference }).expect("a pending pairing is held to its recorded floor, not to the text floor");
    let faint = theme.gate_report().pending.iter().find(|p| p.name == "fixture.faintInk").expect("the pending pairing is reported").worst;
    assert!(faint >= 1.05, "{faint}");
}

#[test]
fn spring_step_preserves_zero_dt_and_lands_after_complete_decay() {
    let held = Follower { position: 1.0, velocity: 0.0 };
    assert_eq!(Spring::settling_in(1.0).step(held, 33_554_432.0, 0.0), held, "a zero-length step changes nothing");
    let moving = Follower { position: 2.5, velocity: -7.0 };
    assert_eq!(Spring::settling_in(0.4).step(moving, -3.0, 0.0), moving);
    let decayed = Spring::settling_in(1e-37).step(Follower { position: 0.0, velocity: 0.0 }, 40.0, 1.0 / 60.0);
    assert_eq!(decayed, Follower { position: 40.0, velocity: 0.0 }, "a spring that has fully decayed is on its target");
    for target in [896.0_f32, 33_554.5, -1_024.25, 0.5] {
        let short = Follower { position: f32::from_bits(target.to_bits() - 1), velocity: 0.0 };
        let mut f = short;
        for _ in 0..600 {
            f = Spring::settling_in(0.4).step(f, target, 1.0 / 60.0);
        }
        assert_eq!(f, Follower { position: target, velocity: 0.0 }, "a spring one float short of {target} lands on it rather than resting a float away for ever");
    }
    let starting = Spring::settling_in(0.4).step(Follower { position: 240.0, velocity: 0.0 }, 816.0, 1e-7);
    assert_eq!(starting.position, 240.0, "a step too short to show leaves a starting spring where it was");
    assert!(starting.velocity > 0.0, "and gathers speed rather than jumping to its target: {starting:?}");
    for settle in [0.12_f32, 0.2, 0.3, 0.4, 0.6] {
        for (from, target) in [(240.0_f32, 816.0_f32), (0.0, 896.0), (816.0, 240.0), (-3.0, 1.0), (1.0, 0.0), (12_000.0, 33_554.5)] {
            let mut f = Follower { position: from, velocity: 0.0 };
            for _ in 0..1_200 {
                f = Spring::settling_in(settle).step(f, target, 1.0 / 60.0);
            }
            assert_eq!(f, Follower { position: target, velocity: 0.0 }, "a spring from {from} to {target} over {settle}s lands rather than parking where the float grid holds it");
        }
    }
}

#[test]
fn returning_to_reference_restores_a_contrast_faded_chrome_tint() {
    let live = ModeDesign::live(Mode::Dark);
    let mut sources = *live.sources;
    let Source::Literal { rule, .. } = sources[ColourRole::GlassChromeFlat as usize] else { panic!("the flat chrome tint is a literal") };
    sources[ColourRole::GlassChromeFlat as usize] = Source::Literal { srgb: Srgb8::new(41, 52, 64), alpha: 0.97, rule: Rule { contrast: softens("#293440", 0.485), ..rule } };
    let view = ModeDesign { sources: Box::leak(Box::new(sources)), ..live };
    let theme = Theme::derive(ThemeInputs { contrast: least(view.contrast_range), ..view.reference }, &view).expect("the faded design derives");
    let faded = theme.colour().get(ColourRole::GlassChromeFlat).alpha;
    assert!(faded < 0.9, "the flat chrome tint is faded by contrast: {faded}");
    let away = theme.with_appearance_in(&view, &Appearance { chrome_glass: 40.0, ..Appearance::REFERENCE });
    let back = away.with_appearance_in(&view, &Appearance::REFERENCE);
    assert_eq!(back.appearance().chrome_glass, Appearance::REFERENCE.chrome_glass, "the reference is restored");
    assert_eq!(back.colour().get(ColourRole::GlassChromeFlat).alpha, faded, "the tint returns to its faded alpha");
}

#[test]
fn a_floored_colour_reference_follows_its_referent_and_solves_its_floor() {
    let mut design = Design::new(Mode::Dark);
    let custom_warning = Srgb8::from_hex("#22d3ee").unwrap();
    design.set(ColourRole::Warning, literal("#22d3ee", 1.0, Keep::Fixed, None, None));
    design.set(
        ColourRole::TextWarning,
        Source::Floored { role: ColourRole::Warning, alpha: None, floor: Floor { ratio: 4.5, on: FloorOn::Panels } },
    );
    let theme = design.derive(design.reference).expect("floored reference derives");
    assert_eq!(theme.colour().get(ColourRole::Warning).srgb, custom_warning);
    assert_eq!(theme.colour().get(ColourRole::TextWarning).srgb, custom_warning);

    let mut dim = Design::new(Mode::Dark);
    dim.set(ColourRole::Warning, literal("#7a4a00", 1.0, Keep::Fixed, None, None));
    dim.set(
        ColourRole::TextWarning,
        Source::Floored { role: ColourRole::Warning, alpha: None, floor: Floor { ratio: 4.5, on: FloorOn::Panels } },
    );
    let lifted = dim.derive(dim.reference).expect("floored reference lifts a dim referent to pass the floor");
    assert_ne!(lifted.colour().get(ColourRole::TextWarning).srgb, Srgb8::from_hex("#7a4a00").unwrap());
}

#[test]
fn custom_dark_canvas_sweep_preserves_legibility_and_refuses_only_genuinely_unreadable_canvases() {
    let required_text: Vec<&'static str> = GATE
        .pairings
        .iter()
        .filter(|p| p.text && !GATE.pending.iter().any(|&(name, _)| name == p.name))
        .map(|p| p.name)
        .collect();
    assert!(!required_text.is_empty());
    for canvas in ["#000000", "#040404", "#050505", "#08090b", "#0a0a0a"] {
        for contrast in [100.0, least_contrast()] {
            let inputs = ThemeInputs { canvas: hex(canvas), contrast, ..ThemeInputs::DARK };
            let theme = Theme::custom(inputs).unwrap_or_else(|e| panic!("{canvas} at contrast {contrast} must be accepted: {e}"));
            let report = theme.gate_report();
            for &name in &required_text {
                let ink = report.text.iter().find(|i| i.name == name).unwrap_or_else(|| panic!("{canvas} missing {name}"));
                assert!(f64::from(ink.worst) >= GATE.text, "{canvas} {name} = {}", ink.worst);
            }
        }
    }
    for canvas in ["#0f172a", "#101820", "#18181b"] {
        let theme = Theme::custom(ThemeInputs { canvas: hex(canvas), ..ThemeInputs::DARK }).unwrap_or_else(|e| panic!("{canvas} clears every floor at the default contrast: {e}"));
        let report = theme.gate_report();
        assert!(report.pending.is_empty() && f64::from(report.marks.worst) >= GATE.marks, "{canvas}: every mark clears its floor, none held as pending: {report:?}");
        assert!(report.text.iter().all(|ink| f64::from(ink.worst) >= GATE.text), "{canvas}: every text clears its floor");
    }
    let refused = ["#1e1e2e", "#202020", "#303030", "#ffffff"];
    for canvas in refused {
        let inputs = ThemeInputs { canvas: hex(canvas), ..ThemeInputs::DARK };
        let err = Theme::custom(inputs).expect_err(&format!("{canvas} should be refused"));
        assert!(!matches!(err, ThemeError::TextBelowGate { .. }), "{canvas} must not fail on text legibility: {err}");
        match canvas {
            "#1e1e2e" | "#202020" => assert!(matches!(err, ThemeError::MarkRoleBelowGate { ratio, min, .. } if ratio < min), "{canvas}: {err}"),
            "#ffffff" => assert!(matches!(err, ThemeError::MarkBelowGate { .. }), "{canvas}: {err}"),
            "#303030" => assert!(matches!(err, ThemeError::FloorUnreachable { .. }), "{canvas}: {err}"),
            _ => unreachable!(),
        }
        let msg = err.to_string();
        assert!(msg.contains(":1"), "{canvas}: refusal names its floor: {msg:?}");
    }
}

#[test]
fn typography_scales_each_role_by_its_own_size_and_the_defaults_are_exactly_todays_tokens() {
    let scale = Scale::new(1.5).unwrap();
    let plain = Tokens::resolve(Theme::dark(), scale);
    assert_eq!(plain.clone().typed(Typography::default()), plain, "the default typography is the resolved tokens, bit for bit");
    assert_eq!(plain.type_scale.title.family, TypeFamily::Display);
    for role in TypeRole::ALL.into_iter().filter(|&r| r != TypeRole::Title) {
        let spec = plain.type_scale.get(role);
        assert_eq!(spec.family, if spec.tabular { TypeFamily::Figures } else { TypeFamily::Interface }, "{role:?}: figures draw in the Figures family, the rest in the interface family");
    }
    let typed = plain.clone().typed(Typography { interface: 20.0 / 16.0, display: 12.0 / 14.0, diagnostics: 8.0 / 12.0, own: [true, false, false, true, false] });
    for role in TypeRole::ALL {
        let (at, was) = (typed.type_scale.get(role), plain.type_scale.get(role));
        let by = if role == TypeRole::Title { 12.0 / 14.0 } else { 20.0 / 16.0 };
        assert_eq!((at.size, at.line_height, at.family, at.weight), (was.size * by, was.line_height * by, was.family, was.weight), "{role:?}");
    }
    assert_eq!(typed.type_min_size, plain.type_min_size * 20.0 / 16.0);
    assert_eq!((typed.diagnostics.size, typed.diagnostics.family), (plain.type_scale.data.size * 8.0 / 12.0, TypeFamily::Diagnostics));
    assert!(typed.typography.owns(TypeFamily::Interface) && !typed.typography.owns(TypeFamily::Display));
}

#[test]
fn liquid_glass_derives_and_passes_the_gate_across_the_contrast_range_in_both_modes() {
    for mode in [Mode::Dark, Mode::Light] {
        let reference = ThemeInputs::reference(mode);
        let mut moved = Vec::new();
        for contrast in [least_contrast(), reference.contrast, CONTRAST_RANGE.1 as f32] {
            let theme = Theme::custom(ThemeInputs { contrast, ..reference }).unwrap_or_else(|e| panic!("{mode:?} at contrast {contrast}: {e}"));
            let measured: Vec<&str> = theme.gate_report().text.iter().map(|i| i.name).collect();
            for face in LensFaceRole::ALL.map(|f| format!("lens.faces.{}.", f.name())).into_iter().chain(["lens.veil.".to_owned()]) {
                assert!(measured.iter().any(|n| n.starts_with(&face)), "{mode:?} at contrast {contrast}: the gate measures the inks on {face}");
            }
            let glass = Tokens::resolve(&theme, Scale::ONE).lens;
            let plain = glass.face(LensFaceRole::Plain);
            assert_eq!(glass.face(LensFaceRole::Tint).ink, theme.colour().get(ColourRole::LensTintInk));
            moved.push([plain.fill.alpha, plain.fill_edge.alpha, theme.colour().get(ColourRole::Hairline).alpha, theme.colour().get(ColourRole::RowHover).alpha, plain.sheen.alpha]);
        }
        let rises = |k: usize| moved[0][k] < moved[1][k] && moved[1][k] < moved[2][k];
        assert!((0..4).all(rises), "{mode:?}: glass fill, separators and soft fills strengthen with contrast: {moved:?}");
        assert!(moved[0][4] < moved[1][4] && moved[1][4] == moved[2][4], "{mode:?}: the sheen is full from the reference up, as the mock's opacity is: {moved:?}");
    }
}

#[test]
fn a_custom_accent_reaches_the_tinted_glass_its_ink_and_its_shadow() {
    let hue = |s: Srgb8| s.oklch().h;
    let apart = |a: f64, b: f64| (a - b).rem_euclid(360.0).min((b - a).rem_euclid(360.0));
    for (mode, accent) in [(Mode::Dark, "#dfa370"), (Mode::Light, "#9d3f00")] {
        let reference = ThemeInputs::reference(mode);
        let inputs = ThemeInputs { accent: hex(accent), ..reference };
        let theme = Theme::custom(inputs).unwrap_or_else(|e| panic!("{mode:?}: {e}"));
        let (was, now) = (Tokens::resolve(Theme::built_in(mode), Scale::ONE).lens, Tokens::resolve(&theme, Scale::ONE).lens);
        let (before, tint) = (was.face(LensFaceRole::Tint), now.face(LensFaceRole::Tint));
        for (part, a, b) in [("fill", before.fill, tint.fill), ("rim", before.fill_edge, tint.fill_edge), ("shadow", before.shadow[1].colour, tint.shadow[1].colour)] {
            let (kept, held) = (apart(hue(a.srgb), hue(reference.accent)), apart(hue(b.srgb), hue(inputs.accent)));
            assert!((kept - held).abs() < 12.0, "{mode:?}: the tint's {part} keeps its hue to the accent: {a:?} to {b:?}");
        }
        assert_ne!(tint.ink, before.ink, "{mode:?}");
        let ink = theme.gate_report().text.iter().find(|i| i.name == "lens.faces.tint.lens-tint-ink").expect("the tint ink is measured");
        assert!(ink.worst >= 4.5, "{mode:?}: the tint ink clears the text floor on the tint: {ink:?}");
        let prominent = now.face(LensFaceRole::Prominent);
        assert!(apart(hue(prominent.fill.srgb), hue(inputs.accent)) < 12.0, "{mode:?}: the prominent fill follows the accent: {prominent:?}");
        assert!(contrast_ratio(prominent.ink.srgb, theme.colour().get(ColourRole::LensProminent).srgb) >= 4.5, "{mode:?}");
    }
}

#[test]
fn every_built_in_theme_derives_and_clears_the_gate_in_both_modes_with_its_style() {
    use crate::library::BuiltInTheme;
    let mut failed = Vec::new();
    for built_in in BuiltInTheme::all() {
        for mode in [Mode::Dark, Mode::Light] {
            let half = built_in.half(mode);
            match Theme::overridden(half.inputs, &built_in.overrides(mode)) {
                Ok(theme) => {
                    let styled = theme.with_appearance(&Appearance::of(&built_in.style, crate::ChartMotion::Smooth));
                    assert_eq!(styled.appearance().corners, built_in.style.corners.within(), "{} {mode:?} keeps its corners", built_in.id);
                    for &(role, colour) in half.colours {
                        let drawn = styled.colour().get(role);
                        if !crate::GlassSurface::ALL.iter().any(|surface| surface.spec().tint == role || surface.spec().flat_tint == role) {
                            assert_eq!(drawn, colour, "{} {mode:?} draws its own {}", built_in.id, role.name());
                        }
                    }
                    for (slot, &colour) in half.series.iter().enumerate() {
                        assert_eq!(styled.series().slot(slot).map(|c| c.srgb), Some(colour), "{} {mode:?} series slot {}", built_in.id, slot + 1);
                    }
                }
                Err(error) => failed.push(format!("{} {mode:?}: {error}", built_in.id)),
            }
        }
    }
    assert!(failed.is_empty(), "every built-in theme clears the gate:\n{}", failed.join("\n"));
    assert_eq!(BuiltInTheme::all().iter().filter(|theme| theme.kind != crate::ThemeKind::BuiltIn).count(), 14);
    let reference = BuiltInTheme::reference();
    assert_eq!(Appearance::of(&reference.style, crate::ChartMotion::Smooth), Appearance::REFERENCE);
    assert_eq!(Theme::overridden(reference.half(Mode::Dark).inputs, &reference.overrides(Mode::Dark)).as_ref(), Ok(Theme::dark()));
}

#[test]
fn a_recorded_colour_drawn_as_a_mark_keeps_its_hue_and_moves_in_lightness_only_to_the_mark_floor_in_every_theme() {
    use crate::library::BuiltInTheme;
    let floor = GATE.marks as f32;
    let steps = [0u8, 40, 61, 90, 128, 170, 210, 255];
    let recorded: Vec<Srgb8> = (0..steps.len().pow(3)).map(|i| Srgb8::new(steps[i / 64], steps[i / 8 % 8], steps[i % 8])).collect();
    for built_in in BuiltInTheme::all() {
        for mode in [Mode::Dark, Mode::Light] {
            let theme = Theme::overridden(built_in.half(mode).inputs, &built_in.overrides(mode)).expect("a built-in theme derives");
            let tokens = Tokens::resolve(&theme.with_appearance(&Appearance::of(&built_in.style, crate::ChartMotion::Smooth)), Scale::ONE);
            for &c in &recorded {
                let drawn = tokens.marks.floored(c);
                let at = tokens.marks.contrast(drawn);
                assert!(at >= floor, "{} {mode:?}: {} drawn as {} clears only {at:.2}", built_in.id, c.to_hex(), drawn.to_hex());
                if tokens.marks.contrast(c) >= floor {
                    assert_eq!(drawn, c, "{} {mode:?}: {} already clears the floor and is drawn as recorded", built_in.id, c.to_hex());
                    continue;
                }
                let (from, to) = (c.oklch(), drawn.oklch());
                assert!(at < floor + 0.25, "{} {mode:?}: {} moved past the floor to {at:.2}", built_in.id, c.to_hex());
                let turn = (from.h - to.h + 540.0).rem_euclid(360.0) - 180.0;
                assert!(from.c < 0.04 || to.c < 0.04 || turn.abs() < 12.0, "{} {mode:?}: {} keeps its hue, drawn as {} turned {turn:.1}", built_in.id, c.to_hex(), drawn.to_hex());
            }
        }
    }
}

#[test]
fn an_overridden_role_is_kept_and_what_derives_from_it_follows_while_back_to_derived_restores_it() {
    use crate::library::Overrides;
    let inputs = ThemeInputs::DARK;
    let plain = Theme::custom(inputs).unwrap();
    let negative = Colour::opaque(Srgb8::new(230, 60, 160));
    let changed = Theme::overridden(inputs, &Overrides { colours: vec![(ColourRole::Negative, negative)], series: vec![] }).unwrap();
    assert_eq!(changed.colour().get(ColourRole::Negative), negative);
    assert_ne!(changed.colour().get(ColourRole::TextNegative), plain.colour().get(ColourRole::TextNegative), "text-negative derives from the edited negative");
    assert_eq!(Theme::overridden(inputs, &Overrides::default()).unwrap(), plain);
    let past = Theme::overridden(inputs, &Overrides { colours: vec![], series: vec![(crate::SERIES_SLOTS, Srgb8::new(1, 2, 3))] });
    assert_eq!(past.err(), Some(ThemeError::NoSeriesSlot { slot: crate::SERIES_SLOTS, slots: crate::SERIES_SLOTS }));
    let grey = Theme::overridden(inputs, &Overrides { colours: vec![], series: vec![(0, Srgb8::new(128, 128, 128))] });
    assert!(matches!(grey, Err(ThemeError::SeriesBelowChroma { slot: 0, .. })), "a grey chart colour is refused by the colour-blind gate: {grey:?}");
}

#[test]
fn a_colour_survives_hsv_and_back_and_the_corners_of_hsv_are_the_primaries() {
    for hex_text in ["#000000", "#ffffff", "#ff0000", "#00ff00", "#0000ff", "#3a55b8", "#9aaef0", "#c58d04", "#808080", "#123456"] {
        let colour = hex(hex_text);
        assert_eq!(Hsv::of(colour).srgb(), colour, "{hex_text}");
    }
    assert_eq!(Hsv { h: 0.0, s: 1.0, v: 1.0 }.srgb(), hex("#ff0000"));
    assert_eq!(Hsv { h: 1.0 / 3.0, s: 1.0, v: 1.0 }.srgb(), hex("#00ff00"));
    assert_eq!(Hsv { h: 1.0, s: 1.0, v: 1.0 }.srgb(), hex("#ff0000"), "hue wraps");
    assert_eq!(Hsv { h: 0.4, s: 0.0, v: 1.0 }.srgb(), hex("#ffffff"));
}
