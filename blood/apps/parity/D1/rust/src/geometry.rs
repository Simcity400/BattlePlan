//! The small pure functions of the marks that no sheet reaches.
use crate::{Random, bits};
use scene_marks::*;
use scene_style::*;
use std::fmt::Write as _;

/// Without the sign of 0: which of 0 and -0 is the smaller is left open by Rust itself.
fn plus(r: Rect) -> Rect { Rect::new(r.x0 + 0.0, r.y0 + 0.0, r.x1 + 0.0, r.y1 + 0.0) }

pub fn cases() -> String {
    let mut out = String::new();
    let r = &mut Random(31337);
    let text = |v: Rect| v.to_array().map(bits).join(" ");
    let tokens = [Mode::Dark, Mode::Light].map(|m| Tokens::resolve(Theme::built_in(m), Scale::ONE));
    for case in 0..3000u64 {
        let v: [f32; 12] = std::array::from_fn(|i| if r.below(40) == 0 { r.pick(&[0.0, f32::NAN, f32::INFINITY, 1e-7]) } else if i % 3 == 0 { r.between(-300.0, 300.0).round() + 0.0 } else { r.between(-300.0, 300.0) });
        let (a, b) = (Rect::new(v[0], v[1], v[2], v[3]), Rect::new(v[4], v[5], v[6], v[7]));
        let p = Point::new(v[8], v[9]);
        let (c, d) = (Color(r.next() as u32), Color(r.next() as u32));
        write!(out, "case {} {:08x} {:08x}\t", v.map(bits).join(" "), c.0, d.0).unwrap();
        write!(out, "{} {} {} {} {} ", text(a.centred(v[8], v[9])), text(plus(a.round())), text(a.union(&b)), text(a.translate(v[8], v[9])), text(a.inset(v[8]))).unwrap();
        write!(out, "{} {} {} {} {} ", a.is_empty(), a.intersects(&b), a.contains(p), bits(a.centre().x), bits(a.centre().y)).unwrap();
        let t = Transform::project((v[0], v[1]), (v[2], v[3]), (v[4], v[5]), (v[6], v[7]));
        let q = t.apply(p);
        write!(out, "{} {} {} ", text(Rect::new(t.translate.x, t.translate.y, t.scale.x, t.scale.y)), bits(q.x), bits(q.y)).unwrap();
        let wave = Wave::between(v[0], v[1], v[2]).phased(v[3]);
        write!(out, "{} {} {} ", bits(wave.low), bits(wave.phase), bits(wave.at(0.75, v[4]))).unwrap();
        let e = BandEdges { a0: v[0], a1: v[1], b0: v[2], b1: v[3] };
        let f = e.lerp(BandEdges { a0: v[4], a1: v[5], b0: v[6], b1: v[7] }, 0.3);
        let at = e.at(v[8] / 300.0, v[9] / 300.0);
        write!(out, "{} {} {} {} {} ", text(Rect::new(f.a0, f.a1, f.b0, f.b1)), bits(at.0), bits(at.1), bits(e.span().0), bits(e.span().1)).unwrap();
        write!(out, "{:?} {:08x} {:08x} {:08x} ", c.tint_over(d).map(bits), Color::hex(c.0 & 0xff_ffff).0, c.with_alpha(v[8] / 300.0).0, Color::from(tokens[0].colour(ColourRole::ALL[r.below(1) as usize])).0).unwrap();
        write!(out, "{} {} ", text(a.with_x(v[8], v[9])), text(a.with_y(v[8], v[9]))).unwrap();
        let mut b2 = SceneBuilder::new();
        b2.slot(Key(3), t);
        write!(out, "{:?} {} ", b2.slot_transform(Key(3)).map(|t| [t.translate.x, t.translate.y, t.scale.x, t.scale.y, t.opacity].map(bits)), b2.slot_transform(Key(4)).is_none()).unwrap();
        let source = if case % 2 == 0 { GlassSource::Live } else { GlassSource::Backdrop };
        b2.glass_surface_on(Key(2), b, &tokens[case as usize % 2].material(GlassSurface::ALL[case as usize % 4]), source);
        let mut scene = Scene::new();
        scene.reconcile(b2.finish(), Fades::NONE);
        let marks: Vec<String> = scene.draw_list().iter().map(|(m, _)| bytemuck::bytes_of(m).iter().map(|b| format!("{b:02x}")).collect()).collect();
        writeln!(out, "{}", marks.join(" ")).unwrap();
    }
    out
}
