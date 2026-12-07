use crate::look::Look;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Flag {
    Ger,
    Sov,
    Jap,
    Eng,
    Fra,
    Ita,
    Pol,
}

impl Flag {
    pub const ALL: [Flag; 7] = [Flag::Ger, Flag::Sov, Flag::Jap, Flag::Eng, Flag::Fra, Flag::Ita, Flag::Pol];

    pub fn index(self) -> u32 {
        self as u32
    }
}

type Rgb = [f32; 3];

fn c(hex: u32) -> Rgb {
    [(hex >> 16) & 0xff, (hex >> 8) & 0xff, hex & 0xff].map(|v| v as f32 / 255.0)
}

fn segment(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let t = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    (p[0] - a[0] - t * dx).hypot(p[1] - a[1] - t * dy)
}

fn star(p: [f32; 2], centre: [f32; 2], outer: f32) -> bool {
    let inner = outer * 0.382;
    let pts: Vec<[f32; 2]> = (0..10)
        .map(|k| {
            let a = -std::f32::consts::FRAC_PI_2 + k as f32 * std::f32::consts::PI / 5.0;
            let r = if k % 2 == 0 { outer } else { inner };
            [centre[0] + r * a.cos(), centre[1] + r * a.sin()]
        })
        .collect();
    let mut inside = false;
    for i in 0..pts.len() {
        let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0] {
            inside = !inside;
        }
    }
    inside
}

fn flag_at(f: Flag, x: f32, y: f32) -> Rgb {
    match f {
        Flag::Ger => c(if y < 6.67 { 0x141414 } else if y < 13.33 { 0xf4f4f4 } else { 0xd52b1e }),
        Flag::Fra => c(if x < 10.0 { 0x0055a4 } else if x < 20.0 { 0xf4f4f4 } else { 0xef4135 }),
        Flag::Ita => c(if x < 10.0 { 0x009246 } else if x < 20.0 { 0xf4f4f4 } else { 0xce2b37 }),
        Flag::Pol => c(if y < 10.0 { 0xf4f4f4 } else { 0xdc143c }),
        Flag::Jap => c(if (x - 15.0).hypot(y - 10.0) < 6.0 { 0xbc002d } else { 0xf4f4f4 }),
        Flag::Sov => c(if star([x, y], [6.0, 6.1], 3.6) { 0xffd700 } else { 0xcc0000 }),
        Flag::Eng => {
            let p = [x, y];
            let diag = segment(p, [0.0, 0.0], [30.0, 20.0]).min(segment(p, [30.0, 0.0], [0.0, 20.0]));
            let cross = (x - 15.0).abs().min((y - 10.0).abs());
            if cross < 1.7 {
                c(0xc8102e)
            } else if cross < 3.0 {
                c(0xffffff)
            } else if diag < 0.7 {
                c(0xc8102e)
            } else if diag < 2.0 {
                c(0xffffff)
            } else {
                c(0x012169)
            }
        }
    }
}

const SS: usize = 4;

fn supersample(w: u32, h: u32, f: impl Fn(f32, f32) -> [f32; 4]) -> Vec<u8> {
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0.0f32; 4];
            for sy in 0..SS {
                for sx in 0..SS {
                    let px = x as f32 + (sx as f32 + 0.5) / SS as f32;
                    let py = y as f32 + (sy as f32 + 0.5) / SS as f32;
                    let v = f(px, py);
                    for k in 0..3 {
                        acc[k] += v[k] * v[3];
                    }
                    acc[3] += v[3];
                }
            }
            let n = (SS * SS) as f32;
            let a = acc[3] / n;
            let rgb = [0, 1, 2].map(|k| if acc[3] > 0.0 { acc[k] / acc[3] } else { 0.0 });
            out.extend_from_slice(&[rgb[0], rgb[1], rgb[2], a].map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8));
        }
    }
    out
}

fn over(top: [f32; 4], rgb: Rgb) -> Rgb {
    [0, 1, 2].map(|k| top[k] * top[3] + rgb[k] * (1.0 - top[3]))
}

pub fn flag(f: Flag, w: u32, h: u32) -> Vec<u8> {
    let (wf, hf) = (w as f32, h as f32);
    supersample(w, h, |x, y| {
        let rgb = flag_at(f, x / wf * 30.0, y / hf * 20.0);
        let t = {
            let (dx, dy) = (160f32.to_radians().sin(), -160f32.to_radians().cos());
            let len = (wf * dx).abs() + (hf * dy).abs();
            (((x - wf * 0.5) * dx + (y - hf * 0.5) * dy) / len + 0.5).clamp(0.0, 1.0)
        };
        let sheen = if t < 0.45 { [1.0, 1.0, 1.0, 0.22 * (1.0 - t / 0.45)] } else { [0.0, 0.0, 0.0, 0.08 * (t - 0.45) / 0.55] };
        let rgb = over(sheen, rgb);
        let edge = x.min(y).min(wf - x).min(hf - y);
        let rgb = if edge < 1.0 { over([0.0, 0.0, 0.0, 0.07], rgb) } else { rgb };
        [rgb[0], rgb[1], rgb[2], 1.0]
    })
}

pub fn medal(f: Flag, d: u32) -> Vec<u8> {
    let r = d as f32 * 0.5;
    supersample(d, d, |x, y| {
        let k = 20.0 / d as f32;
        let rgb = flag_at(f, (x - r) * k + 15.0, y * k);
        let (u, v) = (x / d as f32, y / d as f32);
        let g = ((u - 0.3).hypot(v - 0.22) / 0.52).min(1.0);
        let rgb = over([1.0, 1.0, 1.0, 0.4 * (1.0 - g)], rgb);
        let edge = r - (x - r).hypot(y - r);
        let rgb = if edge < 1.0 { over([1.0, 1.0, 1.0, 0.35], rgb) } else if edge < 2.0 { over([0.0, 0.0, 0.0, 0.05], rgb) } else { rgb };
        [rgb[0], rgb[1], rgb[2], 1.0]
    })
}

struct Perlin {
    perm: [u8; 512],
}

impl Perlin {
    fn new(seed: u32) -> Self {
        let mut p: Vec<u8> = (0..=255).collect();
        let mut s = seed.wrapping_mul(2_654_435_761).wrapping_add(1);
        for i in (1..256).rev() {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            p.swap(i, (s % (i as u32 + 1)) as usize);
        }
        let mut perm = [0u8; 512];
        for i in 0..512 {
            perm[i] = p[i & 255];
        }
        Perlin { perm }
    }

    fn noise(&self, x: f32, y: f32) -> f32 {
        let (xi, yi) = (x.floor(), y.floor());
        let (xf, yf) = (x - xi, y - yi);
        let (xi, yi) = ((xi as i32 & 255) as usize, (yi as i32 & 255) as usize);
        let fade = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
        let grad = |h: u8, x: f32, y: f32| {
            let a = f32::from(h) / 256.0 * std::f32::consts::TAU;
            a.cos() * x + a.sin() * y
        };
        let p = &self.perm;
        let aa = p[p[xi] as usize + yi];
        let ab = p[p[xi] as usize + yi + 1];
        let ba = p[p[xi + 1] as usize + yi];
        let bb = p[p[xi + 1] as usize + yi + 1];
        let (u, v) = (fade(xf), fade(yf));
        let x1 = grad(aa, xf, yf) + (grad(ba, xf - 1.0, yf) - grad(aa, xf, yf)) * u;
        let x2 = grad(ab, xf, yf - 1.0) + (grad(bb, xf - 1.0, yf - 1.0) - grad(ab, xf, yf - 1.0)) * u;
        x1 + (x2 - x1) * v
    }
}

const TABLE_R: [f32; 9] = [0.10, 0.12, 0.16, 0.19, 0.80, 0.46, 0.55, 0.66, 0.78];
const TABLE_G: [f32; 9] = [0.19, 0.22, 0.30, 0.34, 0.75, 0.57, 0.60, 0.62, 0.74];
const TABLE_B: [f32; 9] = [0.30, 0.33, 0.43, 0.47, 0.60, 0.37, 0.42, 0.53, 0.70];

fn encode(linear: f32) -> f32 {
    if linear <= 0.003_130_8 { linear * 12.92 } else { 1.055 * linear.powf(1.0 / 2.4) - 0.055 }
}

pub fn map(look: &Look, w: u32, h: u32) -> Vec<u8> {
    let noise = Perlin::new(11);
    let (sw, sh) = (1200.0f32, 900.0f32);
    let cover = (w as f32 / sw).max(h as f32 / sh);
    let (ox, oy) = ((w as f32 - sw * cover) * 0.5, (h as f32 - sh * cover) * 0.5);
    let mut grid = vec![0.0f32; (w * h) as usize];
    let mut plot = |x: f32, y: f32| {
        let (px, py) = (x * cover + ox, y * cover + oy);
        let (ix, iy) = (px.floor() as i64, py.floor() as i64);
        if ix >= 0 && iy >= 0 && (ix as u32) < w && (iy as u32) < h {
            let i = (iy as u32 * w + ix as u32) as usize;
            grid[i] = (grid[i] + 0.5).min(1.0);
        }
    };
    let steps = 4000;
    for gx in (60..1200).step_by(72) {
        let x0 = gx as f32;
        for k in 0..=steps {
            let t = k as f32 / steps as f32;
            let (x, y) = ((1.0 - t) * (1.0 - t) * x0 + 2.0 * t * (1.0 - t) * (x0 + 18.0) + t * t * x0, t * 900.0);
            plot(x, y);
        }
    }
    for gy in (50..900).step_by(64) {
        let y0 = gy as f32;
        for k in 0..=steps {
            let t = k as f32 / steps as f32;
            let (x, y) = (t * 1200.0, (1.0 - t) * (1.0 - t) * y0 + 2.0 * t * (1.0 - t) * (y0 - 22.0) + t * t * y0);
            plot(x, y);
        }
    }
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let (sx, sy) = ((x as f32 + 0.5 - ox) / cover, (y as f32 + 0.5 - oy) / cover);
            let mut n = 0.0;
            let mut amp = 1.0;
            let mut f = 0.0032;
            for _ in 0..5 {
                n += noise.noise(sx * f, sy * f) * amp;
                amp *= 0.5;
                f *= 2.0;
            }
            let v = ((n + 1.0) * 0.5 * 1.5 - 0.24).clamp(0.0, 1.0);
            let i = ((v * 9.0) as usize).min(8);
            let base = [TABLE_R[i], TABLE_G[i], TABLE_B[i]].map(encode);
            let g = grid[(y * w + x) as usize] * 0.16;
            let rgb = base.map(|c| c + (1.0 - c) * g);
            let rgb8 = look.dimmed(rgb.map(|v| (v * 255.0).round() as u8));
            out.extend_from_slice(&[rgb8[0], rgb8[1], rgb8[2], 255]);
        }
    }
    out
}
