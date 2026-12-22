use std::fmt;
use std::sync::LazyLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Srgb8 {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HexError;

impl fmt::Display for HexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a colour is written #rrggbb")
    }
}

impl std::error::Error for HexError {}

impl Srgb8 {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    pub fn from_hex(text: &str) -> Result<Self, HexError> {
        let digits = text.strip_prefix('#').unwrap_or(text);
        if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(HexError);
        }
        let value = u32::from_str_radix(digits, 16).map_err(|_| HexError)?;
        let [_, r, g, b] = value.to_be_bytes();
        Ok(Self { r, g, b })
    }

    pub fn mixed(self, other: Self, amount: f32) -> Self {
        quantise(self.oklab().mix(other.oklab(), f64::from(amount.clamp(0.0, 1.0))).linear().map(|v| v.clamp(0.0, 1.0)))
    }

    pub fn is_neutral(self) -> bool {
        self.oklch().c < crate::generated::NEUTRAL_CHROMA_MIN
    }

    pub fn with_hue_of(self, other: Self) -> Self {
        if other.is_neutral() {
            return self;
        }
        Oklch { h: other.oklch().h, ..self.oklch() }.srgb()
    }

    pub fn with_chroma(self, scale: f32) -> Self {
        if scale == 1.0 {
            return self;
        }
        let lch = self.oklch();
        let fits = |c: f64| Oklch { c, ..lch }.lab().linear().iter().all(|v| (-1e-4..=1.0 + 1e-4).contains(v));
        let wanted = lch.c * f64::from(scale.max(0.0));
        if fits(wanted) {
            return Oklch { c: wanted, ..lch }.srgb();
        }
        let (mut low, mut high) = (if wanted > lch.c { lch.c } else { 0.0 }, wanted);
        for _ in 0..24 {
            let mid = (low + high) / 2.0;
            if fits(mid) { low = mid } else { high = mid }
        }
        Oklch { c: low, ..lch }.srgb()
    }

    pub fn to_hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }

    pub fn linear(self) -> [f32; 3] {
        static LINEAR: LazyLock<[f32; 256]> = LazyLock::new(|| std::array::from_fn(|v| decode(v as f64 / 255.0) as f32));
        [self.r, self.g, self.b].map(|v| LINEAR[usize::from(v)])
    }

    pub(crate) fn encoded(self) -> Rgb {
        [self.r, self.g, self.b].map(|v| f64::from(v) / 255.0)
    }

    pub(crate) fn linear64(self) -> Rgb {
        self.encoded().map(decode)
    }

    pub(crate) fn oklab(self) -> Oklab {
        Oklab::from_linear(self.linear64())
    }

    pub(crate) fn oklch(self) -> Oklch {
        self.oklab().lch()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colour {
    pub srgb: Srgb8,
    pub alpha: f32,
}

impl Colour {
    pub const TRANSPARENT: Colour = Colour::new(Srgb8 { r: 0, g: 0, b: 0 }, 0.0);

    pub const fn new(srgb: Srgb8, alpha: f32) -> Self {
        Self { srgb, alpha }
    }

    pub fn linear(&self) -> [f32; 3] {
        self.srgb.linear()
    }

    pub fn opaque(srgb: Srgb8) -> Self {
        Self::new(srgb, 1.0)
    }

    pub fn mixed(self, to: Self, amount: f32) -> Self {
        if amount <= 0.0 {
            self
        } else if amount >= 1.0 {
            to
        } else {
            blend(self, to, f64::from(amount))
        }
    }

    pub fn with_alpha(self, alpha: f32) -> Self {
        Self { alpha, ..self }
    }

    pub fn over(self, bottom: Self) -> Self {
        let (a, b) = (f64::from(self.alpha), f64::from(bottom.alpha));
        let alpha = a + b * (1.0 - a);
        if alpha <= 0.0 {
            return self.with_alpha(0.0);
        }
        let (top, under) = (self.srgb.encoded(), bottom.srgb.encoded());
        let [r, g, bl] = [0, 1, 2].map(|i| ((top[i] * a + under[i] * b * (1.0 - a)) / alpha * 255.0).round().clamp(0.0, 255.0) as u8);
        Self::new(Srgb8::new(r, g, bl), alpha as f32)
    }


    pub fn oklab(&self) -> [f32; 3] {
        let lab = Oklab::from_linear(self.linear().map(f64::from));
        [lab.l as f32, lab.a as f32, lab.b as f32]
    }

    pub(crate) fn from_oklab(lab: Oklab, alpha: f32) -> Self {
        Self::new(quantise(lab.linear().map(|v| v.clamp(0.0, 1.0))), alpha)
    }
}

pub(crate) type Rgb = [f64; 3];

pub(crate) fn decode(v: f64) -> f64 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

pub(crate) fn encode(v: f64) -> f64 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.003_130_8 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

pub(crate) fn quantise(linear: Rgb) -> Srgb8 {
    let [r, g, b] = linear.map(|v| (encode(v) * 255.0).round() as u8);
    Srgb8 { r, g, b }
}

pub(crate) const LUMA: Rgb = [0.2126, 0.7152, 0.0722];

pub fn pack_alpha(alpha: f32) -> u8 {
    (alpha.clamp(0.0, 1.0) * 255.0).round() as u8
}

pub(crate) fn packed_alpha(alpha: f32) -> f64 {
    f64::from(pack_alpha(alpha)) / 255.0
}

pub(crate) fn luminance_encoded(rgb: Rgb) -> f64 {
    let [r, g, b] = rgb.map(decode);
    LUMA[0] * r + LUMA[1] * g + LUMA[2] * b
}

pub(crate) fn ratio_encoded(a: Rgb, b: Rgb) -> f64 {
    let (x, y) = (luminance_encoded(a), luminance_encoded(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

pub fn relative_luminance(colour: Srgb8) -> f32 {
    luminance_encoded(colour.encoded()) as f32
}

pub fn art_luminance(rgba: &[u8]) -> Option<f32> {
    let (sum, weight) = rgba.chunks_exact(4).filter(|px| px[3] > 0).fold((0.0f64, 0.0f64), |(sum, weight), px| {
        let alpha = f64::from(px[3]);
        (sum + alpha * luminance_encoded([px[0], px[1], px[2]].map(|c| f64::from(c) / 255.0)), weight + alpha)
    });
    (weight > 0.0).then(|| (sum / weight) as f32)
}

pub fn art_opaque(rgba: &[u8]) -> bool {
    rgba.chunks_exact(4).all(|px| px[3] == u8::MAX)
}

const CONTENT_ALPHA: u8 = 8;

pub type ArtContent = [u32; 4];

pub fn art_content([width, height]: [u32; 2], rgba: &[u8]) -> ArtContent {
    let mut bounds: Option<ArtContent> = None;
    let row = (width as usize * 4).max(4);
    for (y, line) in rgba.chunks_exact(row).enumerate().take(height as usize) {
        for (x, px) in line.chunks_exact(4).enumerate() {
            if px[3] > CONTENT_ALPHA {
                let (x, y) = (x as u32, y as u32);
                bounds = Some(bounds.map_or([x, y, x + 1, y + 1], |[x0, y0, x1, y1]| [x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1)]));
            }
        }
    }
    bounds.unwrap_or([0, 0, width, height])
}

pub fn art_lift(art: f32, panel: f32, floor: f32) -> Option<f32> {
    let (art, panel, floor) = (f64::from(art), f64::from(panel), f64::from(floor));
    let ratio = (art.max(panel) + 0.05) / (art.min(panel) + 0.05);
    if ratio >= floor {
        return None;
    }
    let target = if panel < 0.2 { floor * (panel + 0.05) - 0.05 } else { (panel + 0.05) / floor - 0.05 };
    Some((encode(target.clamp(0.0, 1.0)) / encode(art.max(0.001))).clamp(0.2, 4.0) as f32)
}

pub fn art_reaches(art: f32, panel: f32, floor: f32) -> bool {
    let Some(lift) = art_lift(art, panel, floor) else { return true };
    let lifted = decode((encode(f64::from(art).max(0.001)) * f64::from(lift)).clamp(0.0, 1.0));
    let panel = f64::from(panel);
    (lifted.max(panel) + 0.05) / (lifted.min(panel) + 0.05) >= f64::from(floor) * 0.999
}

pub fn mark_floor() -> f32 {
    crate::generated::GATE.marks as f32
}

pub fn text_floor() -> f32 {
    crate::generated::GATE.text as f32
}

pub fn contrast_ratio(a: Srgb8, b: Srgb8) -> f32 {
    ratio_encoded(a.encoded(), b.encoded()) as f32
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Oklab {
    pub l: f64,
    pub a: f64,
    pub b: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Oklch {
    pub l: f64,
    pub c: f64,
    pub h: f64,
}

impl Oklab {
    pub fn from_linear([r, g, b]: Rgb) -> Self {
        let l = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt();
        let m = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
        let s = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();
        Self {
            l: 0.210_454_255_3 * l + 0.793_617_785 * m - 0.004_072_046_8 * s,
            a: 1.977_998_495_1 * l - 2.428_592_205 * m + 0.450_593_709_9 * s,
            b: 0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766 * s,
        }
    }

    pub fn linear(self) -> Rgb {
        let l = (self.l + 0.396_337_777_4 * self.a + 0.215_803_757_3 * self.b).powi(3);
        let m = (self.l - 0.105_561_345_8 * self.a - 0.063_854_172_8 * self.b).powi(3);
        let s = (self.l - 0.089_484_177_5 * self.a - 1.291_485_548 * self.b).powi(3);
        [
            4.076_741_662_1 * l - 3.307_711_591_3 * m + 0.230_969_929_2 * s,
            -1.268_438_004_6 * l + 2.609_757_401_1 * m - 0.341_319_396_5 * s,
            -0.004_196_086_3 * l - 0.703_418_614_7 * m + 1.707_614_701 * s,
        ]
    }

    pub fn lch(self) -> Oklch {
        Oklch { l: self.l, c: self.a.hypot(self.b), h: self.b.atan2(self.a).to_degrees().rem_euclid(360.0) }
    }

    pub fn mix(self, other: Self, amount: f64) -> Self {
        Self {
            l: self.l + (other.l - self.l) * amount,
            a: self.a + (other.a - self.a) * amount,
            b: self.b + (other.b - self.b) * amount,
        }
    }

    pub fn distance(self, other: Self) -> f64 {
        (self.l - other.l).hypot(self.a - other.a).hypot(self.b - other.b)
    }
}

impl Oklch {
    pub fn lab(self) -> Oklab {
        let h = self.h.to_radians();
        Oklab { l: self.l, a: self.c * h.cos(), b: self.c * h.sin() }
    }

    pub fn srgb(self) -> Srgb8 {
        quantise(self.lab().linear().map(|v| v.clamp(0.0, 1.0)))
    }
}

pub(crate) fn blend(from: Colour, to: Colour, t: f64) -> Colour {
    let (a, b) = (f64::from(from.alpha), f64::from(to.alpha));
    let alpha = a + (b - a) * t;
    if alpha <= 0.0 {
        return Colour::new(to.srgb, 0.0);
    }
    let (x, y) = (from.srgb.encoded(), to.srgb.encoded());
    let [r, g, bl] = [0, 1, 2].map(|i| ((x[i] * a * (1.0 - t) + y[i] * b * t) / alpha * 255.0).round().clamp(0.0, 255.0) as u8);
    Colour::new(Srgb8::new(r, g, bl), alpha as f32)
}

pub(crate) fn over_encoded(top: Rgb, alpha: f64, bottom: Rgb) -> Rgb {
    [0, 1, 2].map(|i| top[i] * alpha + bottom[i] * (1.0 - alpha))
}

pub(crate) fn saturation_rows(s: f64) -> [Rgb; 3] {
    [0, 1, 2].map(|row| [0, 1, 2].map(|col| LUMA[col] * (1.0 - s) + if row == col { s } else { 0.0 }))
}

pub(crate) fn saturate(rgb: Rgb, amount: f64) -> Rgb {
    saturation_rows(amount).map(|row| (row[0] * rgb[0] + row[1] * rgb[1] + row[2] * rgb[2]).clamp(0.0, 1.0))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hsv {
    pub h: f32,
    pub s: f32,
    pub v: f32,
}

impl Hsv {
    pub const SECTORS: u8 = 6;

    pub fn of(srgb: Srgb8) -> Self {
        let [r, g, b] = [srgb.r, srgb.g, srgb.b].map(|c| f32::from(c) / 255.0);
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let delta = max - min;
        let sector = if delta == 0.0 {
            0.0
        } else if max == r {
            ((g - b) / delta).rem_euclid(f32::from(Self::SECTORS))
        } else if max == g {
            (b - r) / delta + 2.0
        } else {
            (r - g) / delta + 4.0
        };
        Self { h: sector / f32::from(Self::SECTORS), s: if max == 0.0 { 0.0 } else { delta / max }, v: max }
    }

    pub fn srgb(self) -> Srgb8 {
        let h = self.h.rem_euclid(1.0) * f32::from(Self::SECTORS);
        let (s, v) = (self.s.clamp(0.0, 1.0), self.v.clamp(0.0, 1.0));
        let c = v * s;
        let x = c * (1.0 - (h.rem_euclid(2.0) - 1.0).abs());
        let (r, g, b) = match h as u32 {
            0 => (c, x, 0.0),
            1 => (x, c, 0.0),
            2 => (0.0, c, x),
            3 => (0.0, x, c),
            4 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        let m = v - c;
        let byte = |channel: f32| ((channel + m) * 255.0).round().clamp(0.0, 255.0) as u8;
        Srgb8::new(byte(r), byte(g), byte(b))
    }
}
