use crate::{Cases, Random, bits};
use scene_style::*;

fn hex(c: Srgb8) -> String { c.to_hex() }
fn colour(c: Colour) -> [String; 2] { [hex(c.srgb), bits(c.alpha)] }
fn any(r: &mut Random) -> Srgb8 {
    let n = r.next();
    match r.below(6) {
        0 => Srgb8::new(n as u8, n as u8, n as u8),
        1 => Srgb8::new(if n & 1 == 0 { 0 } else { 255 }, (n >> 8) as u8, (n >> 16) as u8),
        _ => Srgb8::new(n as u8, (n >> 8) as u8, (n >> 16) as u8),
    }
}
fn alpha(r: &mut Random) -> f32 { match r.below(6) { 0 => 0.0, 1 => 1.0, _ => r.unit() } }
fn colour_in(r: &mut Random) -> Colour { Colour::new(any(r), alpha(r)) }
fn odd(r: &mut Random) -> f32 { match r.below(12) { 0 => f32::NAN, 1 => -0.0, 2 => f32::INFINITY, 3 => -1.5, 4 => 7.25, _ => r.between(-0.2, 1.3) } }

fn mode(m: Mode) -> String { format!("{m:?}") }
fn inputs(i: &ThemeInputs) -> Vec<String> { vec![mode(i.mode), hex(i.canvas), hex(i.accent), hex(i.glow), bits(i.contrast)] }
fn answer<T: std::fmt::Debug>(r: Result<T, scene_style_error::Error>) -> String { match r { Ok(v) => format!("{v:?}"), Err(e) => format!("refused: {e}") } }
mod scene_style_error { pub type Error = String; }

pub fn cases() -> String {
    let mut out = Cases::default();
    let r = &mut Random(0x9e37_79b9_7f4a_7c15);
    for text in ["#0a1b2C", "0a1b2c", "#0a1b2", "", "#", "#gg0000", "##12345", "+12345", "#é1234", "ABCDEF"] {
        out.add("hex", &[text.into()], format!("{:?}", Srgb8::from_hex(text)));
    }
    for _ in 0..4000 {
        let (a, b) = (any(r), any(r));
        out.add("contrast", &[hex(a), hex(b)], bits(contrast_ratio(a, b)));
        out.add("luminance", &[hex(a)], bits(relative_luminance(a)));
        out.add("neutral", &[hex(a)], a.is_neutral().to_string());
        out.add("hue_of", &[hex(a), hex(b)], hex(a.with_hue_of(b)));
        let s = odd(r);
        if !s.is_nan() { out.add("chroma", &[hex(a), bits(s)], hex(a.with_chroma(s))); }
        let t = r.unit();
        out.add("srgb_mixed", &[hex(a), hex(b), bits(t)], hex(a.mixed(b, t)));
        out.add("linear", &[hex(a)], format!("{:?}", a.linear()));
        for vision in [Vision::Normal, Vision::Protan, Vision::Deutan] { out.add("delta_e", &[hex(a), hex(b), format!("{vision:?}")], bits(delta_e(a, b, vision))); }
        let (x, y) = (colour_in(r), colour_in(r));
        let [x0, x1] = colour(x);
        let [y0, y1] = colour(y);
        let s = odd(r);
        if !s.is_nan() { out.add("mixed", &[x0.clone(), x1.clone(), y0.clone(), y1.clone(), bits(s)], format!("{:?}", x.mixed(y, s))); }
        out.add("over", &[x0.clone(), x1.clone(), y0, y1], format!("{:?}", x.over(y)));
        out.add("oklab", &[x0, x1], format!("{:?}", x.oklab()));
        let s = odd(r);
        out.add("pack", &[bits(s)], pack_alpha(s).to_string());
        let hsv = Hsv::of(a);
        out.add("hsv", &[hex(a)], format!("{hsv:?}"));
        let v = Hsv { h: r.between(-1.0, 2.0), s: r.between(-0.1, 1.1), v: r.between(-0.1, 1.1) };
        out.add("hsv_srgb", &[bits(v.h), bits(v.s), bits(v.v)], hex(v.srgb()));
        let (art, panel, floor) = (r.unit(), if r.below(2) == 0 { r.unit() * 0.2 } else { r.unit() }, r.between(1.0, 5.0));
        out.add("lift", &[bits(art), bits(panel), bits(floor)], format!("{:?} {}", art_lift(art, panel, floor), art_reaches(art, panel, floor)));
    }
    for case in 0..200 {
        let (w, h) = (r.below(7) as u32, r.below(6) as u32);
        let bytes: Vec<u8> = (0..w * h * 4).map(|i| if i % 4 == 3 { [0, 3, 8, 9, 255][r.below(if case % 3 == 0 { 2 } else { 5 }) as usize] } else { r.next() as u8 }).collect();
        let text: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        out.add("picture", &[w.to_string(), h.to_string(), text], format!("{:?} {} {:?}", art_luminance(&bytes), art_opaque(&bytes), art_content([w, h], &bytes)));
    }
    let tokens = Tokens::resolve(Theme::dark(), Scale::ONE);
    for role in MotionRole::ALL {
        for i in 0..60 {
            let t = if i < 40 { i as f32 * 0.0125 } else { r.between(-0.1, 1.5) };
            out.add("progress", &[role.name().into(), bits(t)], bits(tokens.motion.get(role).progress(t)));
        }
        out.add("spring", &[role.name().into()], format!("{:?}", tokens.motion.get(role).spring()));
    }
    for _ in 0..3000 {
        let seconds = r.pick(&[0.0, 0.05, 0.18, 0.5, 1.0]);
        let f = Follower { position: r.between(-500.0, 500.0), velocity: r.between(-2000.0, 2000.0) };
        let (target, dt) = (if r.below(5) == 0 { f.position } else { r.between(-500.0, 500.0) }, r.pick(&[0.0, 0.004, 0.0166, 0.1, 5.0]));
        out.add("step", &[bits(seconds), bits(f.position), bits(f.velocity), bits(target), bits(dt)], format!("{:?}", Spring::settling_in(seconds).step(f, target, dt)));
        let (tau, eps, launching) = (scroll_tau(), scroll_eps(r.between(0.5, 3.0)), r.below(2) == 0);
        out.add("glide", &[bits(f.position), bits(target), bits(dt), bits(tau), bits(eps), launching.to_string()], bits(glide_step(f.position, target, dt, tau, eps, launching)));
        let role = r.pick(&MotionRole::ALL);
        out.add("list_glide", &[bits(f.position), bits(target), bits(dt), role.name().into()], format!("{:?}", list_glide_step(f.position, target, dt, tokens.motion.get(role))));
    }
    for m in [Mode::Dark, Mode::Light] {
        let tokens = Tokens::resolve(Theme::built_in(m), Scale::ONE);
        for i in 0..200 {
            let t = if i < 100 { i as f32 / 99.0 } else { odd(r) };
            for kind in [RampKind::Sequential, RampKind::Diverging] { out.add("ramp", &[mode(m), format!("{kind:?}"), bits(t)], format!("{:?}", tokens.ramp(kind).at(t))); }
        }
        for _ in 0..150 {
            let c = any(r);
            out.add("floored", &[mode(m), hex(c)], format!("{:?} {}", tokens.marks.floored(c), bits(tokens.marks.contrast(c))));
        }
        for _ in 0..12 {
            let c = any(r);
            out.add("steps", &[mode(m), hex(c)], format!("{:?} {:?}", tokens.marks.steps(c), tokens.marks.steps_beside(c)));
        }
    }
    // Every theme the app comes with, both ways, at three scales, with its own look.
    for (n, theme) in BuiltInTheme::all().iter().enumerate() {
        for m in [Mode::Dark, Mode::Light] {
            let made = Theme::overridden(theme.half(m).inputs, &theme.overrides(m));
            let at = [n.to_string(), mode(m)];
            out.add("theme", &at, answer(made.clone().map_err(|e| e.to_string())));
            let Ok(made) = made else { continue };
            out.add("gate", &at, answer(made.gate_report().map_err(|e| e.to_string())));
            let made = made.with_appearance(&Appearance::of(&theme.style, ChartMotion::Smooth));
            for scale in [1.0, 1.25, 1.7] {
                let tokens = Tokens::resolve(&made, Scale::new(scale).unwrap());
                let at = [n.to_string(), mode(m), bits(scale)];
                out.add("tokens", &at, format!("{tokens:?}"));
                out.add("styles", &at, format!("{:?}", tokens.styles()));
                out.add("backdrop", &at, format!("{:?} {:?}", tokens.backdrop(), tokens.backdrop_lit(true)));
                let glass: Vec<GlassRecipeText> = [GlassTier::Full, GlassTier::Flat, GlassTier::Lite, GlassTier::Solid].into_iter().flat_map(|tier| GlassSurface::ALL.map(|s| format!("{:?}", tokens.glass(tier, s)))).collect();
                out.add("glass", &at, glass.join(" "));
                let own = Typography { interface: 1.07, display: 0.93, diagnostics: 1.2, own: [false, true, false, true, false] };
                out.add("rescaled", &at, format!("{:?}", tokens.clone().typed(own).rescaled(Scale::new(1.33).unwrap())));
                out.add("probing", &at, format!("{:?}", tokens.probing(&[ColourRole::Accent, ColourRole::TextPrimary], &[0, 3, 99])));
            }
        }
    }
    // Settings the user can make, out of range as well.
    for _ in 0..60 {
        let m = if r.below(2) == 0 { Mode::Dark } else { Mode::Light };
        let theme = &BuiltInTheme::all()[r.below(BuiltInTheme::all().len() as u64) as usize];
        let mut a = Appearance::of(&theme.style, r.pick(&[ChartMotion::Snappy, ChartMotion::Smooth, ChartMotion::Cinematic]));
        a.glass = r.pick(&[f32::NAN, 0.0, 40.0, 63.5, 78.0, 90.0, 100.0, 140.0]);
        a.chrome_glass = r.pick(&[f32::NAN, 0.0, 40.0, 63.5, 82.4, 90.0, 100.0, 140.0]);
        a.opacity = [0, 1, 2, 3].map(|_| r.pick(&[0, 50, 73, 100, 255]));
        a.corners.scale = r.pick(&[f32::NAN, -3.0, 0.0, 55.0, 100.0, 200.0, 900.0]);
        a.panels = r.pick(&[PanelStyle::Glass, PanelStyle::Flat, PanelStyle::Outlined]);
        a.saturation = r.pick(&[f32::NAN, 0.1, 0.5, 0.8, 1.0, 1.6, 2.0, 9.0]);
        a.smooth_numbers = r.below(2) == 0;
        let given: Vec<String> = [mode(m), theme.id.into(), format!("{:?}", a.chart_motion), bits(a.glass), bits(a.chrome_glass), a.opacity.map(|o| o.to_string()).join(","), bits(a.corners.scale), format!("{:?}", a.panels), bits(a.saturation), a.smooth_numbers.to_string()].into();
        let tokens = Tokens::resolve(&Theme::built_in(m).with_appearance(&a), Scale::ONE);
        out.add("appearance", &given, format!("{tokens:?} {:?}", tokens.number_transition()));
    }
    // Themes of the user's own: most pass, some are refused by name.
    for i in 0..160 {
        let m = if i % 2 == 0 { Mode::Dark } else { Mode::Light };
        let base = ThemeInputs::reference(m);
        let contrast = r.pick(&[50.0, 55.0, 62.5, 75.0, 88.0, 100.0, 49.0, 101.0]);
        let near = |r: &mut Random, c: Srgb8| { let v = r.next(); let n = |c: u8, v: u64| c.saturating_add((v % 24) as u8).saturating_sub(12); Srgb8::new(n(c.r, v), n(c.g, v >> 8), n(c.b, v >> 16)) };
        let made = match i % 8 { 0 | 1 => ThemeInputs { contrast, ..base }, 2 | 3 | 4 => ThemeInputs { canvas: near(r, base.canvas), accent: any(r), glow: any(r), contrast, ..base }, _ => ThemeInputs { canvas: any(r), accent: any(r), glow: any(r), contrast, ..base } };
        out.add("custom", &inputs(&made), answer(Theme::custom(made).map_err(|e| e.to_string())));
        let mut own = Overrides::default();
        let mut given = inputs(&made);
        for _ in 0..r.below(5) {
            let (role, c) = (r.pick(&ColourRole::ALL), colour_in(r));
            own.colours.push((role, c));
            given.push(format!("{}={}/{}", role.name(), hex(c.srgb), bits(c.alpha)));
        }
        for _ in 0..r.below(3) {
            let (slot, c) = (r.below(21) as usize, any(r));
            own.series.push((slot, c));
            given.push(format!("{slot}={}", hex(c)));
        }
        let count = given.len().to_string();
        given.insert(0, count);
        let made = Theme::overridden(made, &own);
        let gate = made.as_ref().ok().map(|t| answer(t.gate_report().map_err(|e| e.to_string())));
        out.add("overridden", &given, format!("{} {}", answer(made.map_err(|e| e.to_string())), gate.unwrap_or_default()));
    }
    let palette = Palette::of(Mode::Dark, [(2, Srgb8::new(1, 2, 3)), (77, Srgb8::new(9, 9, 9))]);
    out.add("palette", &[], format!("{palette:?} {} {} {}", palette.colour_blind_safe(), palette.apart(1, 2), palette.delta_e(3, 4, Vision::Protan)));
    let names: Vec<String> = ColourRole::ALL.map(|c| format!("{} {} {}", c.name(), c.group(), c.usage())).into();
    out.add("names", &[], names.join("|"));
    out.0
}
type GlassRecipeText = String;
