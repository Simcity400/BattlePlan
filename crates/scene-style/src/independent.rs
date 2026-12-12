use crate::gate::{GateReport, Ground, PairingInk};
use crate::generated::{CONTRAST_RANGE, GATE};
use crate::*;

type Rgb = [f64; 3];

fn encoded(c: Srgb8) -> Rgb {
    [c.r, c.g, c.b].map(|v| f64::from(v) / 255.0)
}

fn packed(alpha: f32) -> f64 {
    f64::from((alpha.clamp(0.0, 1.0) * 255.0).round()) / 255.0
}

fn over(top: Rgb, alpha: f64, bottom: Rgb) -> Rgb {
    [0, 1, 2].map(|i| top[i] * alpha + bottom[i] * (1.0 - alpha))
}

fn luminance(c: Rgb) -> f64 {
    let lin = |v: f64| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
}

fn ratio(a: Rgb, b: Rgb) -> f64 {
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

fn seed(label: &str) -> u64 {
    label.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

fn coverages(lights: usize, mut state: u64) -> [Vec<f64>; 3] {
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as f64 / (1u64 << 53) as f64
    };
    [vec![0.0; lights], vec![1.0; lights], (0..lights).map(|_| next()).collect()]
}

#[derive(Clone, Copy)]
struct Drawn {
    worst: f64,
    unsaturated: f64,
    calm: f64,
}

impl Drawn {
    const NONE: Self = Self { worst: f64::MAX, unsaturated: f64::MAX, calm: f64::MAX };

    fn min(self, other: Self) -> Self {
        Self { worst: self.worst.min(other.worst), unsaturated: self.unsaturated.min(other.unsaturated), calm: self.calm.min(other.calm) }
    }
}

struct Composited<'t> {
    theme: &'t Theme,
    label: String,
    measurements: usize,
}

impl Composited<'_> {
    fn colour(&self, role: ColourRole) -> Colour {
        self.theme.colour().get(role)
    }

    fn drawn(&mut self, ink: Colour, ground: Ground, stack: &[(ColourRole, f32)]) -> Drawn {
        let mut out = Drawn::NONE;
        for (k, cover) in coverages(GATE.lights.len(), seed(&self.label)).into_iter().enumerate() {
            let backdrop = GATE.lights.iter().zip(&cover).fold(encoded(self.colour(GATE.canvas).srgb), |acc, (&light, &c)| {
                let l = self.colour(light);
                over(encoded(l.srgb), packed(l.alpha) * c, acc)
            });
            let luma = 0.2126 * backdrop[0] + 0.7152 * backdrop[1] + 0.0722 * backdrop[2];
            let saturated = backdrop.map(|v| (luma + (v - luma) * f64::from(GATE.saturation)).clamp(0.0, 1.0));
            let panels: Vec<(Rgb, bool)> = match ground {
                Ground::Glass(surface) => {
                    let (tint, flat) = GATE.glass[surface as usize];
                    let (tint, flat) = (self.colour(tint), self.colour(flat));
                    vec![
                        (over(encoded(tint.srgb), packed(tint.alpha), backdrop), true),
                        (over(encoded(tint.srgb), packed(tint.alpha), saturated), false),
                        (over(encoded(flat.srgb), packed(flat.alpha), backdrop), true),
                    ]
                }
                Ground::Backdrop => vec![(backdrop, true)],
            };
            for (i, (panel, unsaturated)) in panels.into_iter().enumerate() {
                let under = stack.iter().fold(panel, |acc, &(band, opacity)| {
                    let b = self.colour(band);
                    over(encoded(b.srgb), packed(b.alpha * opacity), acc)
                });
                let measured = ratio(over(encoded(ink.srgb), packed(ink.alpha), under), under);
                self.measurements += 1;
                out.worst = out.worst.min(measured);
                if unsaturated {
                    out.unsaturated = out.unsaturated.min(measured);
                }
                if k == 0 && i == 0 {
                    out.calm = measured;
                }
            }
        }
        out
    }

    fn pairing(&mut self, ink: Colour, on: &[(Ground, &[(ColourRole, f32)])]) -> Drawn {
        on.iter().fold(Drawn::NONE, |acc, &(ground, stack)| acc.min(self.drawn(ink, ground, stack)))
    }
}

const SLACK: f64 = 1e-4;

fn agrees(label: &str, name: &str, what: &str, measured: f64, reported: f32) {
    assert!((measured - f64::from(reported)).abs() <= SLACK, "{label}: {name} {what} is drawn at {measured}, and the gate reports {reported}");
}

fn bounds(label: &str, name: &str, measured: f64, reported: f32, floor: f64) {
    assert!(measured + SLACK >= f64::from(reported), "{label}: {name} is drawn at {measured}, below the {reported} the gate reports as its worst");
    assert!(measured + SLACK >= floor, "{label}: {name} is drawn at {measured}, below its floor {floor}");
}

fn draws_what_the_gate_reports(label: String, theme: &Theme) -> usize {
    let report: &GateReport = theme.gate_report();
    let mut c = Composited { theme, label, measurements: 0 };
    let label = c.label.clone();
    let pending = |name: &str| GATE.pending.iter().find(|(n, _)| *n == name).map(|&(_, at)| at);
    let inks = |p: &crate::gate::Pairing| -> Vec<Colour> {
        let faded = |ink: Colour| ink.with_alpha(ink.alpha * p.opacity);
        match p.ink {
            PairingInk::Role(role) => vec![faded(theme.colour().get(role))],
            PairingInk::Series => theme.series().colours().iter().map(|&ink| faded(ink)).collect(),
        }
    };
    let mut text = report.text.iter();
    let mut held = report.pending.iter();
    let mut marks = Drawn::NONE;
    for &ink in theme.series().colours() {
        let drawn = c.pairing(ink, &[(Ground::PANEL, &[])]);
        bounds(&label, "a series slot", drawn.worst, report.marks.worst, GATE.marks);
        marks = marks.min(drawn);
    }
    for p in GATE.pairings.iter().filter(|p| p.text).chain(GATE.pairings.iter().filter(|p| !p.text)) {
        for ink in inks(p) {
            let drawn = c.pairing(ink, p.on);
            if let Some(at) = pending(p.name) {
                let figure = held.next().unwrap_or_else(|| panic!("{label}: the gate reports no figure for pending {}", p.name));
                assert_eq!(figure.name, p.name, "{label}: pending figures follow the declared pairings");
                bounds(&label, p.name, drawn.worst, figure.worst, at);
            } else if p.text {
                let figure = text.next().unwrap_or_else(|| panic!("{label}: the gate reports no figure for {}", p.name));
                assert_eq!(figure.name, p.name, "{label}: text figures follow the declared pairings");
                bounds(&label, p.name, drawn.worst, figure.worst, GATE.text);
                assert!(drawn.unsaturated + SLACK >= f64::from(figure.worst_unsaturated), "{label}: {} unsaturated is drawn at {}, below the gate's {}", p.name, drawn.unsaturated, figure.worst_unsaturated);
                agrees(&label, p.name, "calm", drawn.calm, figure.calm);
            } else {
                bounds(&label, p.name, drawn.worst, report.marks.worst, GATE.marks);
                marks = marks.min(drawn);
            }
        }
    }
    assert!(text.next().is_none() && held.next().is_none(), "{label}: the gate reports a figure for no declared pairing");
    assert!(marks.unsaturated + SLACK >= f64::from(report.marks.worst_unsaturated), "{label}: marks unsaturated are drawn at {}, below the gate's {}", marks.unsaturated, report.marks.worst_unsaturated);
    agrees(&label, "the weakest mark", "calm", marks.calm, report.marks.calm);
    c.measurements
}

fn ends((lo, hi): (f64, f64)) -> [f32; 2] {
    let (least, most) = (lo as f32, hi as f32);
    [if f64::from(least) < lo { least.next_up() } else { least }, if f64::from(most) > hi { most.next_down() } else { most }]
}

#[test]
fn the_probed_contrasts_lie_inside_a_range_whose_ends_are_not_f32_values() {
    for range in [(50.1, 100.0), (50.0, 99.9), (50.1, 99.9), CONTRAST_RANGE] {
        let [least, most] = ends(range);
        assert!(f64::from(least) >= range.0 && f64::from(most) <= range.1, "{range:?}: {least} and {most} are inside");
        assert!(f64::from(least.next_down()) < range.0 && f64::from(most.next_up()) > range.1, "{range:?}: {least} and {most} are the outermost values inside");
    }
}

#[test]
fn every_declared_pairing_draws_what_the_gate_reports_at_the_reference_and_glazed_appearances() {
    let glazed = [(40.0, 40.0), (100.0, 100.0), (40.0, 100.0), (100.0, 40.0)].map(|(glass, chrome_glass)| Appearance { glass, chrome_glass, ..Appearance::REFERENCE });
    let mut measurements = 0;
    for mode in [Mode::Dark, Mode::Light] {
        for contrast in ends(CONTRAST_RANGE) {
            let theme = Theme::custom(ThemeInputs { contrast, ..ThemeInputs::reference(mode) }).unwrap_or_else(|e| panic!("{mode:?} at contrast {contrast}: {e}"));
            for wanted in std::iter::once(Appearance::REFERENCE).chain(glazed) {
                let theme = theme.with_appearance(&wanted);
                let at = theme.appearance();
                measurements += draws_what_the_gate_reports(format!("{mode:?} at contrast {contrast}, glass {} chrome glass {} (asked {} {})", at.glass, at.chrome_glass, wanted.glass, wanted.chrome_glass), &theme);
            }
        }
    }
    assert!(measurements > 0);
}
