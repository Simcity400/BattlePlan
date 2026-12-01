use std::path::Path;

use crate::gate::{GateDesign, Ground, Pairing, PairingInk};
use crate::palette::RampKind;
use crate::theme::{Anchor, Derivation, Floor, FloorOn, Input, Keep, ModeDesign, Rule, Source};
use crate::*;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Expect {
    Hold,
    Equal,
    Named,
    Refused,
    Refuse { text: bool },
}

const RESTRUCTURED: &str = "this design changes which glass surfaces exist or which setting owns them: regenerate and rebuild, then check";

fn structure(text: &str) -> Result<(), String> {
    use std::collections::BTreeSet;
    let names = |surfaces: &[GlassSurface]| surfaces.iter().map(|s| s.name().to_owned()).collect::<BTreeSet<_>>();
    let built = [("surfaces", names(&GlassSurface::ALL)), ("owner glass", names(GLASS_SETTING.surfaces)), ("owner chromeGlass", names(CHROME_GLASS_SETTING.surfaces))];
    for (record, wanted) in built {
        let words = record.split(' ').count();
        let handed: Option<BTreeSet<String>> = text.lines().find(|line| line.split(' ').take(words).eq(record.split(' '))).map(|line| line.split(' ').skip(words).map(str::to_owned).collect());
        match handed {
            Some(handed) if handed == wanted => {}
            Some(handed) => return Err(format!("{RESTRUCTURED} ({record}: {handed:?}, built with {wanted:?})")),
            None => return Err(format!("{RESTRUCTURED} (no {record} record)")),
        }
    }
    Ok(())
}

struct ModeData {
    sources: [Option<Source>; ColourRole::COUNT],
    order: Vec<ColourRole>,
    reference: Option<ThemeInputs>,
    series: Vec<Srgb8>,
    sequential: Vec<Srgb8>,
    diverging: Vec<Srgb8>,
}

struct Handed {
    label: String,
    expect: Expect,
    modes: [ModeData; 2],
    sources: [[Source; ColourRole::COUNT]; 2],
    keep: Keep,
    neutral: f64,
    range: (f64, f64),
    gate: GateDesign,
}

impl Handed {
    fn views(&self) -> [ModeDesign<'_>; 2] {
        [0, 1].map(|i| {
            let m = &self.modes[i];
            ModeDesign {
                sources: &self.sources[i],
                order: &m.order,
                reference: m.reference.expect("reference inputs"),
                series: &m.series,
                sequential: &m.sequential,
                sequential_keep: self.keep,
                diverging: &m.diverging,
                neutral_chroma_min: self.neutral,
                contrast_range: self.range,
                gate: &self.gate,
            }
        })
    }
}

fn leak(text: &str) -> &'static str {
    Box::leak(text.to_owned().into_boxed_str())
}

fn role(name: &str) -> ColourRole {
    ColourRole::ALL.into_iter().find(|r| r.name() == name).unwrap_or_else(|| panic!("{name} is not a colour role of this build"))
}

fn mode_of(word: &str) -> usize {
    match word {
        "dark" => 0,
        "light" => 1,
        other => panic!("{other} is not a mode"),
    }
}

fn input(name: &str) -> Input {
    match name {
        "canvas" => Input::Canvas,
        "accent" => Input::Accent,
        "glow" => Input::Glow,
        other => panic!("{other} is not a theme input"),
    }
}

fn anchor(token: &str) -> Anchor {
    match token.split_once(':') {
        None if token == "neutral" => Anchor::Neutral,
        Some(("input", name)) => Anchor::Input(input(name)),
        Some(("role", name)) => Anchor::Role(role(name)),
        _ => panic!("{token} is not an anchor"),
    }
}

fn keep(word: &str, from: &str) -> Keep {
    match word {
        "fixed" => Keep::Fixed,
        "offset" => Keep::Offset(anchor(from)),
        "hue" => Keep::Hue(anchor(from)),
        other => panic!("{other} is not a keep rule"),
    }
}

fn number<T: std::str::FromStr>(token: &str) -> T {
    token.parse().unwrap_or_else(|_| panic!("{token} is not a number"))
}

fn alpha(token: &str) -> Option<f32> {
    (token != "-").then(|| number(token))
}

fn hexes(tokens: &[&str]) -> Vec<Srgb8> {
    tokens.iter().map(|t| Srgb8::from_hex(t).unwrap()).collect()
}

fn source(t: &[&str]) -> Source {
    match t[0] {
        "input" => Source::Input { input: input(t[1]), alpha: alpha(t[2]) },
        "role" => Source::Role { role: role(t[1]), alpha: alpha(t[2]) },
        "ramp" => Source::Ramp { ramp: if t[1] == "sequential" { RampKind::Sequential } else { RampKind::Diverging }, step: number(t[2]) },
        "literal" => {
            let floor = (t[5] != "-").then(|| Floor {
                ratio: number(t[5]),
                on: match t[6] {
                    "calm" => FloorOn::Calm,
                    "panels" => FloorOn::Panels,
                    target => FloorOn::Role(role(target.strip_prefix("role:").expect("a floor target"))),
                },
            });
            Source::Literal { srgb: Srgb8::from_hex(t[1]).unwrap(), alpha: number(t[2]), rule: Rule { keep: keep(t[3], t[4]), floor, fade: t[7] == "true" } }
        }
        other => panic!("{other} is not a source"),
    }
}

fn parse(text: &str) -> Handed {
    let blank = || ModeData { sources: [None; ColourRole::COUNT], order: Vec::new(), reference: None, series: Vec::new(), sequential: Vec::new(), diverging: Vec::new() };
    let (mut label, mut expect, mut modes) = (String::new(), None, [blank(), blank()]);
    let (mut keep_rule, mut neutral, mut range) = (Keep::Fixed, 0.0, (0.0, 0.0));
    let (mut panel, mut lights, mut bands, mut pairings, mut pending) = (None, Vec::new(), [(0.0, 0.0); 2], Vec::new(), Vec::new());
    let mut glass: [Option<(ColourRole, ColourRole)>; GlassSurface::COUNT] = [None; GlassSurface::COUNT];
    for line in text.lines().filter(|l| !l.is_empty()) {
        let t: Vec<&str> = line.split(' ').collect();
        match t[0] {
            "case" => label = t[1].to_owned(),
            "expect" => {
                expect = Some(match (t[1], t.get(2).copied()) {
                    ("hold", _) => Expect::Hold,
                    ("equal", _) => Expect::Equal,
                    ("named", _) => Expect::Named,
                    ("refused", _) => Expect::Refused,
                    ("refuse", Some(class)) => Expect::Refuse { text: class == "text" },
                    _ => panic!("{line}: not an expectation"),
                })
            }
            "roles" => {
                let mut handed: Vec<&str> = t[1..].to_vec();
                let mut built: Vec<&str> = ColourRole::ALL.iter().map(|r| r.name()).collect();
                handed.sort_unstable();
                built.sort_unstable();
                assert_eq!(handed, built, "{label}: a handed design names the colour roles this build has, in any order");
            }
            "reference" => {
                let [canvas, accent, glow] = [t[2], t[3], t[4]].map(|h| Srgb8::from_hex(h).unwrap());
                let mode = if mode_of(t[1]) == 0 { Mode::Dark } else { Mode::Light };
                modes[mode_of(t[1])].reference = Some(ThemeInputs { mode, canvas, accent, glow, contrast: number(t[5]) });
            }
            "neutral" => neutral = number(t[1]),
            "range" => range = (number(t[1]), number(t[2])),
            "keep" => keep_rule = keep(t[1], t[2]),
            "order" => modes[mode_of(t[1])].order = t[2..].iter().map(|n| role(n)).collect(),
            "series" => modes[mode_of(t[1])].series = hexes(&t[2..]),
            "sequential" => modes[mode_of(t[1])].sequential = hexes(&t[2..]),
            "diverging" => modes[mode_of(t[1])].diverging = hexes(&t[2..]),
            "source" => modes[mode_of(t[1])].sources[role(t[2]) as usize] = Some(source(&t[3..])),
            "gate" => panel = Some((role(t[1]), role(t[2]), role(t[3]), number(t[4]), number(t[5]), number(t[6]), number(t[7]), number(t[8]), number(t[9]))),
            "lights" => lights = t[1..].iter().map(|n| role(n)).collect(),
            "surfaces" | "owner" => {}
            "glass" => glass[surface(t[1]) as usize] = Some((role(t[2]), role(t[3]))),
            "band" => bands[mode_of(t[1])] = (number(t[2]), number(t[3])),
            "pending" => pending.push((leak(t[1]), number(t[2]))),
            "pairing" => {
                let on: Vec<(Ground, &'static [(ColourRole, f32)])> = t[5..]
                    .iter()
                    .map(|stack| {
                        let mut layers = stack.split('+');
                        let ground = match layers.next().expect("a stack opens with its ground") {
                            "backdrop" => Ground::Backdrop,
                            name => Ground::Glass(surface(name)),
                        };
                        let bands = layers.map(|layer| layer.split_once('@').map(|(r, o)| (role(r), number(o))).expect("role@opacity")).collect::<Vec<_>>();
                        (ground, &*Box::leak(bands.into_boxed_slice()))
                    })
                    .collect();
                let ink = if t[2] == "series" { PairingInk::Series } else { PairingInk::Role(role(t[2])) };
                pairings.push(Pairing { name: leak(t[1]), ink, text: t[3] == "text", on: Box::leak(on.into_boxed_slice()), opacity: number(t[4]) });
            }
            other => panic!("{other}: not a record of a handed design"),
        }
    }
    let (canvas, _, _, saturation, text, marks, cvd_target, normal_floor, chroma_floor) = panel.expect("a gate record");
    let gate = GateDesign {
        canvas,
        lights: Box::leak(lights.into_boxed_slice()),
        glass: glass.map(|tints| tints.expect("a glass record for every glass surface")),
        saturation,
        text,
        marks,
        cvd_target,
        normal_floor,
        chroma_floor,
        lightness_band: bands,
        pairings: Box::leak(pairings.into_boxed_slice()),
        pending: Box::leak(pending.into_boxed_slice()),
    };
    let sources = [0, 1].map(|i| {
        let s = &modes[i].sources;
        std::array::from_fn(|r| s[r].unwrap_or_else(|| panic!("{label}: {} has no source", ColourRole::ALL[r].name())))
    });
    Handed { expect: expect.unwrap_or_else(|| panic!("{label}: no expectation")), label, modes, sources, keep: keep_rule, neutral, range, gate }
}

fn surface(name: &str) -> GlassSurface {
    GlassSurface::ALL.into_iter().find(|g| g.name() == name).unwrap_or_else(|| panic!("{name} is not a glass surface"))
}

fn least((lo, _): (f64, f64)) -> f32 {
    let at = lo as f32;
    if f64::from(at) < lo { f32::from_bits(at.to_bits() + 1) } else { at }
}

type Derived = Vec<(ThemeInputs, Result<Theme, ThemeError>)>;

fn derive(views: &[ModeDesign; 2]) -> Derived {
    views
        .iter()
        .flat_map(|view| [view.reference.contrast, least(view.contrast_range)].map(|contrast| ThemeInputs { contrast, ..view.reference }))
        .zip([0, 0, 1, 1])
        .map(|(inputs, i)| (inputs, Theme::derive(inputs, &views[i])))
        .collect()
}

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

fn seed(label: &str, inputs: &ThemeInputs) -> u64 {
    format!("{label} {:?} {}", inputs.mode, inputs.contrast).bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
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

fn draws_what_the_gate_passed(label: &str, theme: &Theme, gate: &GateDesign, inputs: &ThemeInputs) {
    let colour = |r: ColourRole| theme.colour().get(r);
    for cover in coverages(gate.lights.len(), seed(label, inputs)) {
        let backdrop = gate.lights.iter().zip(&cover).fold(encoded(colour(gate.canvas).srgb), |acc, (&light, &c)| {
            let l = colour(light);
            over(encoded(l.srgb), packed(l.alpha) * c, acc)
        });
        let luma = 0.2126 * backdrop[0] + 0.7152 * backdrop[1] + 0.0722 * backdrop[2];
        let saturated = backdrop.map(|v| (luma + (v - luma) * f64::from(gate.saturation)).clamp(0.0, 1.0));
        let panels = |ground: Ground| match ground {
            Ground::Glass(surface) => {
                let (tint, flat) = gate.glass[surface as usize];
                let (tint, flat) = (colour(tint), colour(flat));
                vec![over(encoded(tint.srgb), packed(tint.alpha), saturated), over(encoded(flat.srgb), packed(flat.alpha), backdrop)]
            }
            Ground::Backdrop => vec![backdrop],
        };
        let check = |name: &str, ink: Colour, (ground, stack): (Ground, &[(ColourRole, f32)]), floor: f64| {
            for panel in panels(ground) {
                let under = stack.iter().fold(panel, |acc, &(band, opacity)| {
                    let b = colour(band);
                    over(encoded(b.srgb), packed(b.alpha * opacity), acc)
                });
                let drawn = over(encoded(ink.srgb), packed(ink.alpha), under);
                let measured = ratio(drawn, under);
                assert!(measured >= floor, "{label} {inputs:?}: {name} draws at {measured} below {floor} at coverage {cover:?}");
            }
        };
        for (slot, &c) in theme.series().colours().iter().enumerate() {
            check(&format!("series slot {}", slot + 1), c, (Ground::PANEL, &[]), gate.marks);
        }
        for p in gate.pairings {
            let floor = gate.pending.iter().find(|(n, _)| *n == p.name).map_or(if p.text { gate.text } else { gate.marks }, |&(_, at)| at);
            let inks: Vec<Colour> = match p.ink {
                PairingInk::Role(r) => vec![colour(r)],
                PairingInk::Series => theme.series().colours().to_vec(),
            };
            for ink in inks {
                for &stack in p.on {
                    check(p.name, ink.with_alpha(ink.alpha * p.opacity), stack, floor);
                }
            }
        }
    }
}

fn solid_at_its_end(label: &str, theme: &Theme, gate: &GateDesign) {
    let a = theme.appearance();
    for (value, max, surfaces) in [(a.glass, *Appearance::GLASS.end(), GLASS_SETTING.surfaces), (a.chrome_glass, *Appearance::CHROME_GLASS.end(), CHROME_GLASS_SETTING.surfaces)] {
        if value < max {
            continue;
        }
        for &surface in surfaces {
            let (tint, flat) = gate.glass[surface as usize];
            for role in [tint, flat] {
                assert_eq!(theme.colour().get(role).alpha, 1.0, "{label} {a:?}: {} glass is solid at its end, so {} is opaque", surface.name(), role.name());
            }
        }
    }
}

fn named(gate: &GateDesign, series: usize, refused: &ThemeError) -> bool {
    let pairing = |name: &str| gate.pairings.iter().any(|p| p.name == name);
    match *refused {
        ThemeError::TextBelowGate { name, .. } | ThemeError::MarkRoleBelowGate { name, .. } | ThemeError::PendingBelowRecord { name, .. } => pairing(name),
        ThemeError::MarkBelowGate { slot, .. } => slot < series,
        ThemeError::FloorUnreachable { role, .. } => ColourRole::ALL.contains(&role),
        _ => false,
    }
}

fn holds(label: &str, views: &[ModeDesign; 2], expect: Expect, base: Option<&Derived>) {
    let derived = derive(views);
    for (k, (inputs, result)) in derived.iter().enumerate() {
        let view = &views[k / 2];
        match (expect, result) {
            (Expect::Refuse { text }, result) => {
                if inputs.contrast != view.reference.contrast {
                    continue;
                }
                let refused = result.as_ref().err().unwrap_or_else(|| panic!("{label} {inputs:?}: a transparent role bound as an ink or mark passed"));
                let theme = Derivation::new(*inputs, view).run(view.order).unwrap_or_else(|e| panic!("{label}: {e}"));
                let unseen: Vec<&str> = view
                    .gate
                    .pairings
                    .iter()
                    .filter(|p| matches!(p.ink, PairingInk::Role(r) if packed(theme.colour().get(r).alpha * p.opacity) == 0.0))
                    .map(|p| p.name)
                    .collect();
                let by_name = match *refused {
                    ThemeError::TextBelowGate { name, .. } if text => unseen.contains(&name),
                    ThemeError::MarkRoleBelowGate { name, .. } if !text => unseen.contains(&name),
                    _ => false,
                };
                assert!(by_name, "{label} {inputs:?}: refused as {refused}, not by the name of a transparent {} among {unseen:?}", if text { "ink" } else { "mark" });
            }
            (Expect::Refused, result) => {
                if inputs.contrast != view.reference.contrast {
                    continue;
                }
                let refused = result.as_ref().err().unwrap_or_else(|| panic!("{label} {inputs:?}: passed where the handed design draws below its floor"));
                assert!(named(view.gate, view.series.len(), refused), "{label} {inputs:?}: refused as {refused}, not by a pairing's name");
            }
            (_, Ok(theme)) => {
                draws_what_the_gate_passed(label, theme, view.gate, inputs);
                for (glass, chrome_glass) in [(40.0, 40.0), (100.0, 100.0), (40.0, 100.0), (100.0, 40.0)] {
                    let glazed = theme.with_appearance_in(view, &Appearance { glass, chrome_glass, ..Appearance::REFERENCE });
                    draws_what_the_gate_passed(label, &glazed, view.gate, inputs);
                    solid_at_its_end(label, &glazed, view.gate);
                }
                if expect == Expect::Equal {
                    let was = base.expect("a base design")[k].1.as_ref().expect("the base design derives");
                    if theme != was {
                        let role = ColourRole::ALL.into_iter().find(|&r| theme.colour().get(r) != was.colour().get(r));
                        let what = role.map_or("its series, ramps or gate figures".to_owned(), |r| format!("{} {:?}, was {:?}", r.name(), theme.colour().get(r), was.colour().get(r)));
                        panic!("{label} {inputs:?}: an equivalent edit changed what the design resolves to: {what}");
                    }
                }
            }
            (Expect::Named, Err(refused)) => assert!(named(view.gate, view.series.len(), refused), "{label} {inputs:?}: refused as {refused}, not by a pairing's name"),
            (_, Err(refused)) => panic!("{label} {inputs:?}: {refused}"),
        }
    }
}

#[test]
fn every_design_handed_as_data_derives_themes_that_draw_what_the_gate_passes() {
    holds("built-in", &[Mode::Dark, Mode::Light].map(ModeDesign::live), Expect::Hold, None);
    let Ok(folder) = std::env::var("SCENE_STYLE_DESIGNS") else { return };
    let count: usize = number(&std::env::var("SCENE_STYLE_DESIGN_COUNT").expect("SCENE_STYLE_DESIGN_COUNT names how many designs the folder holds"));
    let mut files: Vec<_> = std::fs::read_dir(Path::new(&folder)).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|x| x == "design")).collect();
    files.sort();
    assert_eq!(files.len(), count, "{folder}");
    let mut handed = Vec::new();
    for file in &files {
        let text = std::fs::read_to_string(file).unwrap();
        let restructured = text.lines().any(|line| line == "expect restructured");
        match (structure(&text), restructured) {
            (Err(why), true) => assert!(why.starts_with(RESTRUCTURED), "{}: {why}", file.display()),
            (Err(why), false) => panic!("{}: {why}", file.display()),
            (Ok(()), true) => panic!("{}: a design that keeps the build's glass structure was handed as restructured", file.display()),
            (Ok(()), false) => handed.push(parse(&text)),
        }
    }
    let base = handed.iter().find(|h| h.label == "base").expect("a base design");
    let base_derived = derive(&base.views());
    let built_in = derive(&[Mode::Dark, Mode::Light].map(ModeDesign::live));
    let themes = |d: &Derived| d.iter().map(|(_, r)| r.as_ref().ok().cloned()).collect::<Vec<_>>();
    assert_eq!(themes(&base_derived), themes(&built_in), "the unedited design, handed as data, derives the built-in themes");
    for h in &handed {
        holds(&h.label, &h.views(), h.expect, Some(&base_derived));
    }
}
