#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

impl Point {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Rect {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl Rect {
    pub const fn new(x0: f32, y0: f32, x1: f32, y1: f32) -> Self {
        Self { x0, y0, x1, y1 }
    }

    pub fn from_size(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x0: x, y0: y, x1: x + w, y1: y + h }
    }

    pub fn width(&self) -> f32 {
        self.x1 - self.x0
    }

    pub fn height(&self) -> f32 {
        self.y1 - self.y0
    }

    pub fn contains(&self, p: Point) -> bool {
        p.x >= self.x0 && p.x < self.x1 && p.y >= self.y0 && p.y < self.y1
    }

    pub fn inset(&self, d: f32) -> Self {
        Self { x0: self.x0 + d, y0: self.y0 + d, x1: self.x1 - d, y1: self.y1 - d }
    }

    pub fn translate(&self, dx: f32, dy: f32) -> Self {
        Self { x0: self.x0 + dx, y0: self.y0 + dy, x1: self.x1 + dx, y1: self.y1 + dy }
    }

    pub fn centre(&self) -> Point {
        Point::new((self.x0 + self.x1) * 0.5, (self.y0 + self.y1) * 0.5)
    }

    pub fn centred(&self, w: f32, h: f32) -> Rect {
        let c = self.centre();
        Rect::from_size(c.x - w * 0.5, c.y - h * 0.5, w, h)
    }

    pub fn round(&self) -> Rect {
        Rect::new(self.x0.round(), self.y0.round(), self.x1.round(), self.y1.round())
    }

    pub fn is_empty(&self) -> bool {
        !(self.x1 > self.x0 && self.y1 > self.y0)
    }

    pub fn intersects(&self, o: &Rect) -> bool {
        self.x0.max(o.x0) < self.x1.min(o.x1) && self.y0.max(o.y0) < self.y1.min(o.y1)
    }

    pub fn union(&self, o: &Rect) -> Rect {
        Rect::new(self.x0.min(o.x0), self.y0.min(o.y0), self.x1.max(o.x1), self.y1.max(o.y1))
    }

    pub fn with_x(&self, x0: f32, x1: f32) -> Rect {
        Rect::new(x0, self.y0, x1, self.y1)
    }

    pub fn with_y(&self, y0: f32, y1: f32) -> Rect {
        Rect::new(self.x0, y0, self.x1, y1)
    }

    pub fn to_array(self) -> [f32; 4] {
        [self.x0, self.y0, self.x1, self.y1]
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct Color(pub u32);

impl Color {
    pub const TRANSPARENT: Color = Color(0);

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Color((r as u32) | ((g as u32) << 8) | ((b as u32) << 16) | ((a as u32) << 24))
    }

    pub const fn hex(rgb: u32) -> Self {
        Self::rgba((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, 255)
    }

    pub fn with_alpha(self, a: f32) -> Self {
        let a = u32::from(scene_style::pack_alpha(a));
        Color((self.0 & 0x00ff_ffff) | (a << 24))
    }

    pub fn r(self) -> u8 {
        self.0 as u8
    }

    pub fn g(self) -> u8 {
        (self.0 >> 8) as u8
    }

    pub fn b(self) -> u8 {
        (self.0 >> 16) as u8
    }

    pub fn a(self) -> u8 {
        (self.0 >> 24) as u8
    }

    pub fn tint_over(self, to: Color) -> Tint {
        let unit = |c: Color| [c.r(), c.g(), c.b()].map(|v| f32::from(v) / f32::from(u8::MAX));
        let (a, b) = (unit(self), unit(to));
        std::array::from_fn(|i| a[i] - b[i])
    }
}

pub type Tint = [f32; 3];

pub const UNTINTED: Tint = [0.0; 3];

impl From<scene_style::Colour> for Color {
    fn from(c: scene_style::Colour) -> Self {
        Color::rgba(c.srgb.r, c.srgb.g, c.srgb.b, 255).with_alpha(c.alpha)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Transform {
    pub translate: Point,
    pub scale: Point,
    pub opacity: f32,
}

impl Default for Transform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Transform {
    pub const IDENTITY: Transform =
        Transform { translate: Point::new(0.0, 0.0), scale: Point::new(1.0, 1.0), opacity: 1.0 };

    pub fn translate(x: f32, y: f32) -> Self {
        Self { translate: Point::new(x, y), ..Self::IDENTITY }
    }

    pub fn project(data_x: (f32, f32), px_x: (f32, f32), data_y: (f32, f32), px_y: (f32, f32)) -> Self {
        let (sx, tx) = axis_projection(data_x, px_x);
        let (sy, ty) = axis_projection(data_y, px_y);
        Self { translate: Point::new(tx, ty), scale: Point::new(sx, sy), opacity: 1.0 }
    }

    pub fn with_opacity(self, opacity: f32) -> Self {
        Self { opacity, ..self }
    }

    pub fn apply(&self, p: Point) -> Point {
        Point::new(p.x * self.scale.x + self.translate.x, p.y * self.scale.y + self.translate.y)
    }
}

fn axis_projection(data: (f32, f32), px: (f32, f32)) -> (f32, f32) {
    let scale = (px.1 - px.0) / (data.1 - data.0);
    let translate = px.0 - data.0 * scale;
    if scale.is_finite() && translate.is_finite() {
        return (scale, translate);
    }
    let centre = (px.0 + px.1) * 0.5;
    (0.0, if centre.is_finite() { centre } else { 0.0 })
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Tween<T> {
    pub from: T,
    pub to: T,
}

impl<T: Copy> Tween<T> {
    pub fn new(from: T, to: T) -> Self {
        Self { from, to }
    }

    pub fn map<U: Copy>(self, f: impl Fn(T) -> U) -> Tween<U> {
        Tween { from: f(self.from), to: f(self.to) }
    }
}

impl Tween<f32> {
    pub fn at(self, fraction: f32) -> f32 {
        self.from + (self.to - self.from) * fraction
    }
}

impl<T: Copy> From<T> for Tween<T> {
    fn from(v: T) -> Self {
        Self { from: v, to: v }
    }
}

pub const NUDGE_LANES: usize = 4;

pub type Lanes = [f32; NUDGE_LANES];

pub const AXIS_FIT_TOLERANCE: f32 = 1e-4;

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Nudge {
    pub by: Lanes,
    pub shade: f32,
    pub tint: Tint,
}

impl Nudge {
    pub const NONE: Nudge = Nudge { by: [0.0; 4], shade: 0.0, tint: UNTINTED };
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Wave {
    pub low: f32,
    pub period: f32,
    pub phase: f32,
}

impl Wave {
    pub fn between(low: f32, high: f32, period: f32) -> Self {
        Self { low: if high > 0.0 { (low / high).clamp(0.0, 1.0) } else { 1.0 }, period, phase: 0.0 }
    }

    pub fn phased(self, phase: f32) -> Self {
        Self { phase: phase.rem_euclid(1.0), ..self }
    }

    pub fn at(self, opacity: f32, clock: f32) -> f32 {
        if !(self.period > 0.0) {
            return opacity;
        }
        let dip = ((clock / self.period + self.phase).rem_euclid(1.0) * std::f32::consts::PI).sin();
        opacity * (1.0 - (1.0 - self.low) * dip * dip)
    }

    pub(crate) fn same(a: Option<Wave>, b: Option<Wave>) -> bool {
        let bits = |w: Option<Wave>| w.map(|w| [w.low.to_bits(), w.period.to_bits(), w.phase.to_bits()]);
        bits(a) == bits(b)
    }
}
