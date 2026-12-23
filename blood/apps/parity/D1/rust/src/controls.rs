//! Controls, icons, pictures in boxes, and lines of text.
use crate::{Random, bits};
use scene_controls::{Availability, Kind, Toggle, chip, metrics, paint::{self, Live, Paint}, runtime::Measures};
use scene_marks::*;
use scene_style::*;
use std::fmt::Write as _;
use widget_core::ctx::{Measure, PillLook};
use widget_data::{art, icons};

fn hex(bytes: &[u8]) -> String { bytes.iter().fold(String::new(), |mut s, b| { write!(s, "{b:02x}").unwrap(); s }) }

pub fn cases() -> String {
    let mut out = String::new();
    let r = &mut Random(991);
    let looks: Vec<(Tokens, FamilyStyles)> = [(Mode::Dark, 1.0), (Mode::Light, 1.25)].map(|(m, s)| { let t = Tokens::resolve(Theme::built_in(m), Scale::new(s).unwrap()); let f = t.styles(); (t, f) }).into();
    let kinds = [Kind::Primary, Kind::Secondary, Kind::Quiet, Kind::Danger, Kind::Link];
    let toggles = [Toggle::On, Toggle::Off, Toggle::Unknown];
    let surfaces = FloatingSurface::ALL;
    for case in 0..6000u64 {
        let look = r.below(2) as usize;
        let (tokens, styles) = &looks[look];
        let scale = r.pick(&[1.0, 1.0, 1.5]);
        let opacity = r.pick(&[1.0, 1.0, 0.35, 0.0]);
        let (a, b, c, n) = (r.below(2) == 0, r.below(2) == 0, r.unit(), r.below(20));
        let live = Live { hovered: r.below(2) == 0, hover_amount: (r.below(3) == 0).then(|| r.unit()), pressed: r.below(4) == 0, ring: r.below(4) == 0, held: r.below(4) == 0 };
        let (x, y) = (r.between(0.0, 300.0), r.between(0.0, 300.0));
        let rect = Rect::from_size(x, y, r.between(4.0, 200.0), r.between(4.0, 60.0));
        let color = Color(r.next() as u32);
        let p = Paint { c: &styles.chrome, tokens, scale, opacity };
        let mut s = SceneBuilder::new();
        let key = Key(case);
        let what = r.below(19);
        match what {
            0 => paint::floating_surface(&mut s, &p, key, rect, surfaces[n as usize % 4], c * 9.0, a.then_some(ElevationRole::ALL[n as usize % ElevationRole::COUNT])),
            1 => paint::ring(&mut s, &p, key, rect, c * 9.0, a),
            2 => paint::switch(&mut s, &p, key, rect, toggles[n as usize % 3], if a { f32::from(b) } else { c }, live),
            3 => paint::slider(&mut s, &p, key, rect, c * 1.4 - 0.2, live),
            4 => paint::segment(&mut s, &p, key, rect, a, live),
            5 => paint::track(&mut s, &p, key, rect),
            6 => paint::tab(&mut s, &p, key, rect, a, live),
            7 => paint::button(&mut s, &p, key, rect, kinds[n as usize % 5], live),
            8 => paint::button_face(&mut s, &p, key, rect, c * 9.0, kinds[n as usize % 5], live),
            9 => paint::icon_button(&mut s, &p, key, rect, a, live),
            10 => paint::row(&mut s, &p, key, rect, a, b, live),
            11 => paint::field(&mut s, &p, key, rect, a, b, c),
            12 => paint::search(&mut s, &p, key, rect, a, live),
            13 => paint::nav(&mut s, &p, key, rect, a, live),
            14 => paint::nav_item(&mut s, &p, key, rect, a, live),
            15 => paint::swatch(&mut s, &p, key, rect, a.then_some(color), c * 9.0, live),
            16 => paint::samples(&mut s, &p, key, rect, &vec![color; n as usize % 6], c * 9.0),
            17 => { paint::keycap_face(&mut s, &p, key, rect, a); paint::keycap_group(&mut s, &p, key.child("group"), rect, live); }
            _ => paint::keycap_field(&mut s, &p, key, rect, a),
        }
        let mut scene = Scene::new();
        scene.reconcile(s.finish(), Fades::NONE);
        let flag = u8::from;
        write!(out, "control {what} {look} {} {} {} {} {} {n} {} {} {} {} {} {} {} {:08x}\t{case}\t{}", bits(scale), bits(opacity), flag(a), flag(b), bits(c), flag(live.hovered), live.hover_amount.map_or("-".into(), bits), flag(live.pressed), flag(live.ring), flag(live.held), bits(rect.x0), [rect.y0, rect.x1, rect.y1].map(bits).join(" "), color.0, scene.draw_list().iter().map(|(m, _)| hex(bytemuck::bytes_of(m))).collect::<Vec<_>>().join(" ")).unwrap();
        let inks = [paint::segment_ink(&styles.chrome, a, live), paint::button_ink(&styles.chrome, kinds[n as usize % 5], live), paint::icon_ink(&styles.chrome, a, live), scene_controls::ink(&styles.chrome, kinds[n as usize % 5])];
        let chip = chip::widget(tokens, &styles.frame);
        writeln!(out, " {inks:?} {:?} {}", chip::label_ink(&chip, a, b), chip::plated(&chip, a)).unwrap();
    }
    for (look, (tokens, styles)) in looks.iter().enumerate() {
        let c = &styles.chrome;
        for density in [metrics::Density::Regular, metrics::Density::Menu] {
            writeln!(out, "sizes {look} {density:?}\t{:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?}", metrics::menu(c, density), metrics::field(c, density), metrics::button(c, density, metrics::ButtonSize::Regular), metrics::button(c, density, metrics::ButtonSize::Small), metrics::segment(c, density), metrics::icon_button(c, density), metrics::row(c, density), metrics::slider(c, density), metrics::keycap(c, density)).unwrap();
        }
        writeln!(out, "sizes {look} once\t{:?} {:?} {:?} {:?} {:?} {:?} {:?}", metrics::switch(c), metrics::zoom(c), metrics::caption(c), metrics::shell_icon_button(c), chip::shell(c), chip::widget(tokens, &styles.frame), Measures::of(tokens, styles)).unwrap();
        writeln!(out, "floating {look}\t{:?}", c.floating()).unwrap();
        for density in [metrics::Density::Regular, metrics::Density::Menu] { for part in ["\u{2191}", "\u{2193}", "\u{2190}", "\u{2192}", "Ctrl", ""] { writeln!(out, "keycap {look} {density:?} {part}\t{:?}", chrome_controls::keycap::font(c, density, part)).unwrap(); } }
        for interval in [0.0, 0.004, 0.016666666, 1.0 / 60.0, 0.016666672, 0.05, 0.1, 0.2, 3.0, -1.0, f32::NAN] { let f = scene_controls::runtime::fades(tokens, interval); writeln!(out, "fades {look} {}\t{} {}", bits(interval), bits(f.enter), bits(f.exit)).unwrap(); }
        for n in [0.0, 1.0, 13.5, -7.25] { writeln!(out, "logical {look} {}\t{} {} {}", bits(n), bits(tokens.scale.logical(n)), bits(scroll_eps(n)), bits(scroll_drift_eps())).unwrap(); }
        for role in ColourRole::ALL { writeln!(out, "drawing {look} {}\t{:?}", role.name(), paint::roles_drawing(tokens, [Color::from(tokens.colour(role)).0, 0])).unwrap(); }
    }
    writeln!(out, "held\t{:?} {:?}", Availability::held_if(true, "why").reason(), Availability::held_if(false, "why").reason()).unwrap();
    for icon in icons::Icon::ALL { writeln!(out, "icon {}\t{:?} {:?}", icon.name(), icon.art().handle, icon.parts()).unwrap(); }
    writeln!(out, "grid\t{} {}", bits(icons::grid()), bits(icons::stroke_width())).unwrap();
    for _ in 0..2000 {
        let rect = Rect::from_size(r.between(-9.0, 300.0), r.between(-9.0, 300.0), r.between(-1.0, 200.0), r.between(-1.0, 60.0));
        let size = [r.below(130) as u32, r.below(90) as u32];
        let content = [r.below(9) as u32, r.below(9) as u32, r.below(130) as u32, r.below(90) as u32];
        let look = art::ArtLook { size, luminance: 0.5, opaque: true, content };
        let text = |r: Rect| r.to_array().map(bits).join(" ");
        writeln!(out, "art {} {} {}\t{} | {} | {} | {:?}", text(rect), size.map(|n| n.to_string()).join(" "), content.map(|n| n.to_string()).join(" "), text(art::contained(rect, size)), text(art::trimmed(rect, &look)), text(art::snapped(rect)), art::pixels(rect)).unwrap();
    }
    for value in [None, Some(false), Some(true)] { let t = Toggle::from(value); writeln!(out, "toggle\t{:?} {:?} {}", t, t.on(), t.flipped()).unwrap(); }
    for (shown, tip) in [("", "Save"), ("Save", "save"), (" Save\u{a0}", "SAVE"), ("Save", "\u{2003}save\u{202f}"), ("Save", "Save all"), ("Save", " "), ("Save", "\u{a0}"), ("", ""), ("\u{c4}rger", "\u{e4}rger"), ("-", "Close"), ("-", " ")] {
        writeln!(out, "tip\t{shown}\t{tip}\t{:?}", chrome_controls::tip::adds((shown != "-").then_some(shown), tip)).unwrap();
    }
    for chords in [&[][..], &["Ctrl+S"], &["Ctrl+S", "F5", "\u{2191}"]] { writeln!(out, "chords\t{}\t{}", chords.join(","), chrome_controls::keycap::spoken(&chords.iter().map(|c| (*c).to_owned()).collect::<Vec<_>>())).unwrap(); }
    let own = Typography { own: std::array::from_fn(|i| i % 2 == 1), ..Typography::default() };
    writeln!(out, "owns\t{:?}", TypeFamily::ALL.map(|f| own.owns(f))).unwrap();
    for case in 0..60u32 {
        let size = [1 + r.below(5) as u32, r.below(4) as u32];
        let rgba: Vec<u8> = (0..size[0] * size[1] * 4).map(|_| if r.below(3) == 0 { 0 } else { r.next() as u8 }).collect();
        writeln!(out, "look {} {} {}\t{case}\t{}", size[0], size[1], hex(&rgba), art::ArtLook::of(size, &rgba).map_or("none".into(), |l| format!("{:?} {} {} {:?}", l.size, bits(l.luminance), l.opaque, l.content))).unwrap();
    }
    writeln!(out, "row font\t{:?} {:?}", paint::row_font(true), paint::row_font(false)).unwrap();
    for handle in ["icon:plane", "icon:nothing", "plane", "missing/1/Flag Not Recorded", "missing/1/why", "x flag-chain/1/GER", ""] {
        let art = art::Art::new(handle, "words");
        writeln!(out, "handle {handle}\t{:?} {} {:?}", icons::Icon::from_handle(handle).map(|i| i.name()), art.is_flag(), art.why_missing()).unwrap();
    }
    let palette = &looks[0].0.series;
    for i in 0..palette.len() { writeln!(out, "apart {i}\t{:?}", (0..60).map(|n| palette.apart_from(i, Seen::of(Srgb8::new((n * 4) as u8, 120, (255 - n * 3) as u8)))).collect::<Vec<_>>()).unwrap(); }
    let painted = |ink: u32| -> Vec<Painted> { (0..9u64).map(|k| Painted { key: Key(90 - k % 4), at: (k / 4) as u32, inks: [if k % 3 == 0 { ink } else { 5 }, 7] }).collect() };
    writeln!(out, "repainted\t{:?}", repainted(&painted(1), &painted(2)).iter().map(|k| k.0).collect::<Vec<_>>()).unwrap();
    out + &lines(r, &looks[0].0)
}

/// Lines through the real fonts. Glyphs are numbered anew in the order they are first seen.
fn lines(r: &mut Random, tokens: &Tokens) -> String {
    let mut out = String::new();
    let system = scene_text::TextSystem::bundled_only();
    let look = PillLook::of(tokens);
    let measure = Measure::new(&system, tokens);
    let words = ["1,234", "12.5K", "-7", "\u{2212}42%", "+3.75M", "1.2.3", "99 of 100", "", " 5 ", "0", "12:30", "Production Lines", "\u{2039}name\u{203a}", "\u{2039}adjective\u{203a} Army of \u{2039}name\u{203a}", "a \u{2039} b", "\u{2039}value\u{203a} per day", "\u{141}\u{f3}d\u{17a} \u{2039}text\u{203a}", "7,500 \u{2039}value\u{203a}", "\u{2039}value\u{203a}\u{2039}value\u{203a}", "The 1st Panzer Division", "3\u{d7}4", "\u{2039}nam", "1234567890123", "\u{a0}12", "12\u{202f}", "\u{2003}7.5K\u{a0}", "+-", "1,2\u{2039}value\u{203a}", "8", "\u{2212}\u{a0}5"];
    let mut numbers: std::collections::HashMap<u32, usize> = std::collections::HashMap::new();
    writeln!(out, "pill\t{} {} {:08x} {:08x}", bits(look.pad), bits(look.radius), look.ink.0, look.plate.0).unwrap();
    for text in words {
        writeln!(out, "words\t{text}\t{:?} {:?} {}", spoken(text), cuts(text), holds_unrecorded(text)).unwrap();
        for _ in 0..40 {
            let role = r.pick(&TypeRole::ALL);
            let style = tokens.type_scale.get(role);
            let most = (r.below(2) == 0).then(|| r.between(0.0, 190.0).round());
            let line = measure.shape(text, &style, most);
            let mut id = |g: GlyphId| { let n = numbers.len(); *numbers.entry(g.0).or_insert(n) };
            write!(out, "line\t{text}\t{}\t{}\t{} {} {} {} {} {}", role.name(), most.map_or("-".into(), bits), bits(measure.width(text, &style)), bits(line.width), bits(line.ascent), bits(line.descent), line.truncated, line.number).unwrap();
            for g in &line.glyphs { write!(out, " {}:{}:{}", id(g.id), g.x, g.y).unwrap(); }
            for p in &line.pills { write!(out, " pill {} {} {} {} {}", p.first, p.end, bits(p.lead), bits(p.width), bits(p.radius)).unwrap(); }
            if let Some(d) = &line.digits { write!(out, " digits").unwrap(); for g in d.iter() { write!(out, " {}", id(*g)).unwrap(); } }
            out.push('\n');
        }
    }
    for role in TypeRole::ALL { writeln!(out, "widest\t{}\t{} {}", role.name(), bits(measure.widest(words, &tokens.type_scale.get(role))), bits(measure.widest([], &tokens.type_scale.get(role)))).unwrap(); }
    out
}
