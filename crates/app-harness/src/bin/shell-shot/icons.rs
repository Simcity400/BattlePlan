use scene_marks::{BandEdges, BandStyle, Color, Key, Point, Rect, RectStyle, SceneBuilder};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Ico {
    Mark,
    Gauge,
    Anchor,
    Eye,
    Map,
    Grid,
    Sidebar,
    Chev,
    Plus,
    Sliders,
    Play,
    ZoomIn,
    ZoomOut,
    Archive,
    Shield,
    Plane,
    Factory,
    Users,
    WMin,
    WMax,
    WClose,
}

#[derive(Clone, Copy)]
enum Prim {
    Stroke(&'static str),
    Fill(&'static str),
    Circle(f32, f32, f32),
    Rect(f32, f32, f32, f32, f32),
}

fn spec(i: Ico) -> (f32, &'static [Prim]) {
    use Prim::*;
    match i {
        Ico::Mark => (24.0, &[Fill("M12 1.5c.7 5.6 2.6 8.3 8.5 9.5-5.9 1.2-7.8 3.9-8.5 9.5-.7-5.6-2.6-8.3-8.5-9.5 5.9-1.2 7.8-3.9 8.5-9.5z")]),
        Ico::Gauge => (24.0, &[Stroke("M4 17a8.5 8.5 0 1 1 16 0"), Stroke("m12 14 4-4.5"), Circle(12.0, 14.5, 1.3)]),
        Ico::Anchor => (24.0, &[Circle(12.0, 5.5, 2.0), Stroke("M12 7.5v13M5 12.5H3.5a8.5 8.5 0 0 0 17 0H19M8.5 10.5h7")]),
        Ico::Eye => (24.0, &[Stroke("M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12z"), Circle(12.0, 12.0, 2.8)]),
        Ico::Map => (24.0, &[Stroke("M9 4 3.5 6v14L9 18l6 2 5.5-2V4L15 6 9 4z"), Stroke("M9 4v14M15 6v14")]),
        Ico::Grid => (24.0, &[Rect(3.5, 3.5, 7.0, 9.0, 1.8), Rect(13.5, 3.5, 7.0, 5.0, 1.8), Rect(13.5, 11.5, 7.0, 9.0, 1.8), Rect(3.5, 15.5, 7.0, 5.0, 1.8)]),
        Ico::Sidebar => (24.0, &[Rect(3.5, 4.5, 17.0, 15.0, 3.0), Stroke("M9.5 4.5v15")]),
        Ico::Chev => (24.0, &[Stroke("m6.5 9.5 5.5 5.5 5.5-5.5")]),
        Ico::Plus => (24.0, &[Stroke("M12 5v14M5 12h14")]),
        Ico::Sliders => (24.0, &[Stroke("M4 7h9M17 7h3M4 12h3M11 12h9M4 17h11M19 17h1"), Circle(15.0, 7.0, 2.0), Circle(9.0, 12.0, 2.0), Circle(17.0, 17.0, 2.0)]),
        Ico::Play => (24.0, &[Fill("M8 5.2v13.6c0 .8.9 1.3 1.6.8l10-6.8a1 1 0 0 0 0-1.6l-10-6.8C8.9 3.9 8 4.4 8 5.2z")]),
        Ico::ZoomIn => (24.0, &[Circle(10.5, 10.5, 6.5), Stroke("m20 20-4.6-4.6M8 10.5h5M10.5 8v5")]),
        Ico::ZoomOut => (24.0, &[Circle(10.5, 10.5, 6.5), Stroke("m20 20-4.6-4.6M8 10.5h5")]),
        Ico::Archive => (24.0, &[Rect(3.5, 4.5, 17.0, 4.5, 1.5), Stroke("M5 9v9a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V9M10 13h4")]),
        Ico::Shield => (24.0, &[Stroke("M12 3.5 19.5 6v5.5c0 4.6-3.2 7.8-7.5 9-4.3-1.2-7.5-4.4-7.5-9V6L12 3.5z")]),
        Ico::Plane => (24.0, &[Stroke("M20.5 3.5 3.5 10.5l6.8 2.7 2.7 6.8 7.5-16.5z"), Stroke("m10.3 13.2 4.5-4.5")]),
        Ico::Factory => (24.0, &[Stroke("M3.5 20.5V10l5.5 3.5V10l5.5 3.5V5.5l6-2.5v17.5h-17z"), Stroke("M7.5 17h1.5M12 17h1.5M16.5 17H18")]),
        Ico::Users => (24.0, &[Circle(9.0, 8.5, 3.3), Stroke("M3.5 19.5c0-3 2.5-5.5 5.5-5.5s5.5 2.5 5.5 5.5"), Stroke("M15.5 5.3a3.3 3.3 0 0 1 0 6.4M20.5 19.5c0-2.5-1.5-4.6-3.7-5.3")]),
        Ico::WMin => (10.0, &[Stroke("M0 5.5h10")]),
        Ico::WMax => (10.0, &[Rect(0.5, 0.5, 9.0, 9.0, 1.5)]),
        Ico::WClose => (10.0, &[Stroke("M.5.5l9 9M9.5.5l-9 9")]),
    }
}

struct Path {
    subpaths: Vec<(Vec<[f32; 2]>, bool)>,
}

fn numbers(s: &str) -> Vec<(char, Vec<f32>)> {
    let mut out: Vec<(char, Vec<f32>)> = Vec::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i] as char;
        if c.is_ascii_alphabetic() {
            out.push((c, Vec::new()));
            i += 1;
        } else if c == '-' || c == '.' || c.is_ascii_digit() {
            let start = i;
            let mut dot = c == '.';
            i += 1;
            while i < b.len() {
                let d = b[i] as char;
                if d.is_ascii_digit() {
                    i += 1;
                } else if d == '.' && !dot {
                    dot = true;
                    i += 1;
                } else {
                    break;
                }
            }
            let v: f32 = s[start..i].parse().expect("an icon path number");
            if let Some(last) = out.last_mut() {
                last.1.push(v);
            }
        } else {
            i += 1;
        }
    }
    out
}

fn cubic(p0: [f32; 2], p1: [f32; 2], p2: [f32; 2], p3: [f32; 2], out: &mut Vec<[f32; 2]>) {
    const N: usize = 10;
    for k in 1..=N {
        let t = k as f32 / N as f32;
        let s = 1.0 - t;
        let w = [s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t];
        out.push([0, 1].map(|j| w[0] * p0[j] + w[1] * p1[j] + w[2] * p2[j] + w[3] * p3[j]));
    }
}

fn arc(p0: [f32; 2], r: f32, large: bool, sweep: bool, p1: [f32; 2], out: &mut Vec<[f32; 2]>) {
    let (dx, dy) = ((p0[0] - p1[0]) * 0.5, (p0[1] - p1[1]) * 0.5);
    let d2 = dx * dx + dy * dy;
    let r = r.max(d2.sqrt());
    let f = ((r * r - d2) / d2.max(1e-9)).max(0.0).sqrt() * if large == sweep { -1.0 } else { 1.0 };
    let (cx, cy) = ((p0[0] + p1[0]) * 0.5 + f * dy, (p0[1] + p1[1]) * 0.5 - f * dx);
    let a0 = (p0[1] - cy).atan2(p0[0] - cx);
    let mut a1 = (p1[1] - cy).atan2(p1[0] - cx);
    let tau = std::f32::consts::TAU;
    if sweep && a1 < a0 {
        a1 += tau;
    } else if !sweep && a1 > a0 {
        a1 -= tau;
    }
    let n = ((a1 - a0).abs() / 0.2).ceil().max(2.0) as usize;
    for k in 1..=n {
        let a = a0 + (a1 - a0) * k as f32 / n as f32;
        out.push([cx + r * a.cos(), cy + r * a.sin()]);
    }
}

fn parse(d: &str) -> Path {
    let mut subpaths: Vec<(Vec<[f32; 2]>, bool)> = Vec::new();
    let mut cur: Vec<[f32; 2]> = Vec::new();
    let mut at = [0.0f32; 2];
    let mut start = [0.0f32; 2];
    let mut last_ctrl: Option<[f32; 2]> = None;
    for (cmd, v) in numbers(d) {
        let rel = cmd.is_ascii_lowercase();
        let base = |p: [f32; 2], x: f32, y: f32| if rel { [p[0] + x, p[1] + y] } else { [x, y] };
        match cmd.to_ascii_uppercase() {
            'M' => {
                if cur.len() > 1 {
                    subpaths.push((std::mem::take(&mut cur), false));
                }
                cur.clear();
                for (k, c) in v.chunks_exact(2).enumerate() {
                    at = base(at, c[0], c[1]);
                    if k == 0 {
                        start = at;
                    }
                    cur.push(at);
                }
                last_ctrl = None;
            }
            'L' => {
                for c in v.chunks_exact(2) {
                    at = base(at, c[0], c[1]);
                    cur.push(at);
                }
                last_ctrl = None;
            }
            'H' => {
                for &x in &v {
                    at = [if rel { at[0] + x } else { x }, at[1]];
                    cur.push(at);
                }
                last_ctrl = None;
            }
            'V' => {
                for &y in &v {
                    at = [at[0], if rel { at[1] + y } else { y }];
                    cur.push(at);
                }
                last_ctrl = None;
            }
            'C' => {
                for c in v.chunks_exact(6) {
                    let (p1, p2, p3) = (base(at, c[0], c[1]), base(at, c[2], c[3]), base(at, c[4], c[5]));
                    cubic(at, p1, p2, p3, &mut cur);
                    last_ctrl = Some(p2);
                    at = p3;
                }
            }
            'S' => {
                for c in v.chunks_exact(4) {
                    let p1 = last_ctrl.map_or(at, |q| [2.0 * at[0] - q[0], 2.0 * at[1] - q[1]]);
                    let (p2, p3) = (base(at, c[0], c[1]), base(at, c[2], c[3]));
                    cubic(at, p1, p2, p3, &mut cur);
                    last_ctrl = Some(p2);
                    at = p3;
                }
            }
            'A' => {
                for c in v.chunks_exact(7) {
                    let p1 = base(at, c[5], c[6]);
                    arc(at, c[0], c[3] != 0.0, c[4] != 0.0, p1, &mut cur);
                    at = p1;
                }
                last_ctrl = None;
            }
            'Z' => {
                if cur.len() > 1 {
                    subpaths.push((std::mem::take(&mut cur), true));
                }
                at = start;
                cur.push(at);
                last_ctrl = None;
            }
            _ => {}
        }
    }
    if cur.len() > 1 {
        subpaths.push((cur, false));
    }
    Path { subpaths }
}

pub fn draw(b: &mut SceneBuilder, key: Key, ico: Ico, frame: Rect, stroke: f32, color: Color, rotate: f32) {
    let (vb, prims) = spec(ico);
    let k = frame.width() / vb;
    let (sin, cos) = rotate.sin_cos();
    let map = |p: [f32; 2]| {
        let (x, y) = (p[0] - vb * 0.5, p[1] - vb * 0.5);
        let (x, y) = (x * cos - y * sin, x * sin + y * cos);
        Point::new(frame.x0 + (x + vb * 0.5) * k, frame.y0 + (y + vb * 0.5) * k)
    };
    let w = stroke * k;
    for (pi, prim) in prims.iter().enumerate() {
        let key = key.child(pi);
        match *prim {
            Prim::Stroke(d) => {
                for (si, (pts, closed)) in parse(d).subpaths.iter().enumerate() {
                    let n = pts.len();
                    let segs = if *closed { n } else { n - 1 };
                    for j in 0..segs {
                        let (a, c) = (map(pts[j]), map(pts[(j + 1) % n]));
                        if (a.x - c.x).abs() + (a.y - c.y).abs() > 1e-4 {
                            b.line(key.child((si, j)), (a, c), w, color);
                        }
                    }
                }
            }
            Prim::Fill(d) => {
                for (si, (pts, _)) in parse(d).subpaths.iter().enumerate() {
                    let poly: Vec<Point> = pts.iter().map(|&p| map(p)).collect();
                    fill_monotone(b, key.child(si), &poly, color);
                }
            }
            Prim::Circle(cx, cy, r) => {
                let c = map([cx, cy]);
                b.sector(key, c, ((r * k - w * 0.5).max(0.0), r * k + w * 0.5), (0.0, std::f32::consts::TAU), 0.0, color);
            }
            Prim::Rect(x, y, rw, rh, rx) => {
                let (a, c) = (map([x, y]), map([x + rw, y + rh]));
                let r = Rect::new(a.x.min(c.x), a.y.min(c.y), a.x.max(c.x), a.y.max(c.y)).inset(-w * 0.5);
                b.rect(key, r, &RectStyle::fill(Color::TRANSPARENT).stroke(w, color).radius(rx * k + w * 0.5));
            }
        }
    }
}

fn fill_monotone(b: &mut SceneBuilder, key: Key, poly: &[Point], color: Color) {
    let n = poly.len();
    if n < 3 {
        return;
    }
    let mut xs: Vec<f32> = poly.iter().map(|p| p.x).collect();
    xs.sort_by(f32::total_cmp);
    xs.dedup_by(|a, b| (*a - *b).abs() < 1e-3);
    let edge_y = |a: Point, c: Point, x: f32| if (c.x - a.x).abs() < 1e-6 { a.y } else { a.y + (c.y - a.y) * (x - a.x) / (c.x - a.x) };
    for (si, w) in xs.windows(2).enumerate() {
        let (xa, xb) = (w[0], w[1]);
        let mid = (xa + xb) * 0.5;
        let mut crossing: Vec<(f32, f32, f32)> = Vec::new();
        for j in 0..n {
            let (a, c) = (poly[j], poly[(j + 1) % n]);
            if (a.x <= mid && c.x >= mid) || (c.x <= mid && a.x >= mid) {
                if (a.x - c.x).abs() < 1e-6 {
                    continue;
                }
                crossing.push((edge_y(a, c, mid), edge_y(a, c, xa), edge_y(a, c, xb)));
            }
        }
        crossing.sort_by(|p, q| p.0.total_cmp(&q.0));
        for (pair, two) in crossing.chunks_exact(2).enumerate() {
            let (top, bottom) = (two[0], two[1]);
            b.band(key.child((si, pair)), (xa, xb), BandEdges { a0: top.1, a1: bottom.1, b0: top.2, b1: bottom.2 }, &BandStyle::solid(color).tiled());
        }
    }
}
