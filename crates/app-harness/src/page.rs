use crate::Look;
use scene_marks::motion::{AxisFollower, AxisRules};
use scene_marks::{
    ArtId, Color, Corners, Fades, Glass, GlassSource, Hatch, Key, Node, Paint, Patch, Point, RampId, Rect,
    RectStyle, Role, Scene, SceneBuilder, Shadow, ShapedText, SlotId, TextMeasure, Transform, Tween,
};
use scene_render::{BackdropSpec, GlassTier, Layer, Placement};
use scene_style::{
    ColourRole, FamilyStyles, Follower, GlassSurface, Mode, RadiusRole, RampKind, Scale, Spring, StrokeRole, Theme,
    Tokens, TypeRole, TypeStyle,
};
use scene_text::TextSystem;

pub const SEQUENTIAL: RampId = RampId(0);
pub const DIVERGING: RampId = RampId(1);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageConfig {
    pub size: (u32, u32),
    pub scale: f32,
    pub mode: Mode,
    pub hours_per_second: f64,
    pub figures_every_frame: bool,
    pub overlay: bool,
}

impl Default for PageConfig {
    fn default() -> Self {
        PageConfig {
            size: (3840, 2160),
            scale: 1.5,
            mode: Mode::Dark,
            hours_per_second: 1440.0,
            figures_every_frame: false,
            overlay: true,
        }
    }
}

const ENTITIES: usize = 40;
const SYLLABLES: [&str; 24] = [
    "val", "bel", "sen", "dra", "kes", "zel", "pra", "is", "os", "tost", "lo", "an", "zel", "ost", "ten", "mar", "vik",
    "ru", "len", "dor", "ka", "mir", "tal", "es",
];

fn hash(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

fn unit(seed: u64) -> f64 {
    (hash(seed) >> 11) as f64 / (1u64 << 53) as f64
}

struct Entity {
    name: String,
    colour: Color,
    art: ArtId,
    base: f64,
    f: [f64; 3],
    p: [f64; 3],
}

impl Entity {
    fn value(&self, hour: f64) -> f64 {
        let w = 1.0 + 0.30 * (hour * self.f[0] + self.p[0]).sin() + 0.18 * (hour * self.f[1] + self.p[1]).sin()
            + 0.04 * (hour * self.f[2] + self.p[2]).sin();
        self.base * w * (1.0 + hour / 200_000.0)
    }
}

fn entities(tokens: &Tokens) -> Vec<Entity> {
    (0..ENTITIES)
        .map(|i| {
            let s = i as u64 * 7919;
            let parts = 2 + (hash(s) % 2) as usize;
            let mut name = String::new();
            for k in 0..parts {
                name.push_str(SYLLABLES[(hash(s + k as u64 + 1) % SYLLABLES.len() as u64) as usize]);
            }
            let mut c = name.chars();
            let mut name: String = c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default();
            if i % 9 == 4 {
                name.push_str(" Union");
            }
            if i == 11 {
                name = "Союз Республик".to_owned();
            }
            if i == 23 {
                name = "Ελληνική Δημοκρατία".to_owned();
            }
            if i == 31 {
                name = "大和帝國".to_owned();
            }
            let slot = tokens.series.slot(i % tokens.series.len()).expect("palette slot");
            Entity {
                name,
                colour: slot.into(),
                art: ArtId(i as u32),
                base: 2.0e6 + 6.0e6 * unit(s + 11),
                f: [0.0004 + 0.0016 * unit(s + 3), 0.002 + 0.006 * unit(s + 4), 0.02 + 0.03 * unit(s + 5)],
                p: [std::f64::consts::TAU * unit(s + 6), std::f64::consts::TAU * unit(s + 7), std::f64::consts::TAU * unit(s + 8)],
            }
        })
        .collect()
}

pub fn flag_pixels(i: usize, w: u32, h: u32, tokens: &Tokens) -> Vec<u8> {
    let s = i as u64 * 104_729;
    let pick = |k: u64| {
        let c: Color = tokens.series.slot((hash(s + k) % 20) as usize).expect("slot").into();
        [c.r(), c.g(), c.b(), 255]
    };
    let stripes = [pick(1), pick(2), pick(3)];
    let vertical = hash(s) % 2 == 0;
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let band = if vertical { x * 3 / w } else { y * 3 / h };
            let mut px = stripes[band as usize];
            if hash(s + 9) % 4 == 0 {
                let (dx, dy) = (x as f32 - w as f32 / 2.0, y as f32 - h as f32 / 2.0);
                if dx * dx + dy * dy < (h as f32 / 5.0).powi(2) {
                    px = [250, 250, 250, 255];
                }
            }
            out.extend_from_slice(&px);
        }
    }
    out
}

fn group(n: f64) -> String {
    let v = n.round() as i64;
    let digits = v.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if v < 0 { format!("\u{2212}{out}") } else { out }
}

fn compact(n: f64) -> String {
    if n >= 1.0e6 {
        format!("{:.2}M", n / 1.0e6)
    } else if n >= 1.0e4 {
        format!("{:.1}k", n / 1.0e3)
    } else {
        group(n)
    }
}

fn nice(max: f64) -> f64 {
    let m = max.max(1.0);
    let p = 10f64.powf(m.log10().floor());
    let f = m / p;
    let n = if f <= 1.0 {
        1.0
    } else if f <= 2.0 {
        2.0
    } else if f <= 5.0 {
        5.0
    } else {
        10.0
    };
    n * p
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Family {
    Table,
    Chart,
    Bars,
    Heat,
    Ring,
    Overlay,
}

struct Ranked {
    order: Vec<usize>,
    rows: Vec<(usize, f32)>,
}

pub struct Widget {
    pub family: Family,
    pub placement: Placement,
    pub scene: Scene,
    pub title: String,
    seed: usize,
    built_reading: i64,
    built_figure: i64,
    followers: Vec<Follower>,
    axis: AxisFollower,
    ranked: Option<Ranked>,
    chart_step: i64,
    plot_w: f32,
    plot_x0: f32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct StepStats {
    pub rebuilt: usize,
    pub marks: usize,
    pub records: usize,
    pub patch_bytes: usize,
    pub max_patch_bytes: usize,
    pub family_bytes: [(usize, usize); 6],
    pub seconds: [f64; 4],
}

pub struct DemoPage {
    pub cfg: PageConfig,
    pub tokens: Tokens,
    pub styles: FamilyStyles,
    pub theme: &'static Theme,
    entities: Vec<Entity>,
    pub widgets: Vec<Widget>,
    pub hour: f64,
    figure_clock: f64,
}

const CHART_SPAN: f64 = 720.0;
const CHART_STEP: f64 = 6.0;
const CHART_SERIES: usize = 8;

impl DemoPage {
    pub fn new(cfg: PageConfig) -> Self {
        let theme = Theme::built_in(cfg.mode);
        let scale = Scale::new(cfg.scale).expect("positive scale");
        let tokens = Tokens::resolve(theme, scale);
        let styles = FamilyStyles::at(scale);
        let entities = entities(&tokens);
        let families = [
            Family::Table,
            Family::Chart,
            Family::Table,
            Family::Bars,
            Family::Table,
            Family::Heat,
            Family::Chart,
            Family::Table,
            Family::Ring,
            Family::Table,
            Family::Chart,
            Family::Bars,
            Family::Table,
            Family::Heat,
            Family::Table,
            Family::Ring,
            Family::Chart,
            Family::Table,
            Family::Bars,
            Family::Table,
            Family::Heat,
            Family::Chart,
            Family::Table,
            Family::Ring,
            Family::Table,
            Family::Chart,
            Family::Bars,
            Family::Table,
            Family::Heat,
            Family::Ring,
        ];
        let titles = |f: Family, i: usize| -> String {
            let t = match f {
                Family::Table => ["Manpower", "Factories", "Divisions", "Army losses", "Convoys", "Fuel"][i % 6],
                Family::Chart => ["Industry over time", "Casualties", "Air superiority", "Fuel capacity"][i % 4],
                Family::Bars => ["Strength race", "Naval tonnage", "Air wings"][i % 3],
                Family::Heat => ["Losses by week", "Production by week"][i % 2],
                Family::Ring => ["Equipment mix", "Army composition"][i % 2],
                Family::Overlay => "Kesprais Union",
            };
            t.to_owned()
        };
        let s = cfg.scale;
        let (pw, ph) = (cfg.size.0 as f32, cfg.size.1 as f32);
        let gap = (12.0 * s).round();
        let top = (52.0 * s).round();
        let cols = 6;
        let rows = 5;
        let cw = ((pw - gap * (cols as f32 + 1.0)) / cols as f32).floor();
        let rh = ((ph - top - gap * rows as f32) / rows as f32).floor();
        let mut widgets: Vec<Widget> = families
            .iter()
            .enumerate()
            .map(|(i, &family)| {
                let (c, r) = ((i % cols) as f32, (i / cols) as f32);
                let x = (gap + c * (cw + gap)).round();
                let y = (top + r * (rh + gap)).round();
                Widget {
                    family,
                    placement: Placement { rect: Rect::new(x, y, x + cw, y + rh), layer: Layer::Page },
                    scene: Scene::new(),
                    title: titles(family, i),
                    seed: i,
                    built_reading: i64::MIN,
                    built_figure: i64::MIN,
                    followers: vec![Follower::default(); ENTITIES],
                    axis: AxisFollower::at(1.0),
                    ranked: None,
                    chart_step: i64::MIN,
                    plot_w: 0.0,
                    plot_x0: 0.0,
                }
            })
            .collect();
        if cfg.overlay {
            let (w, h) = ((300.0 * s).round(), (150.0 * s).round());
            let a = widgets[13].placement.rect;
            let (x, y) = ((a.x0 + 0.55 * a.width()).round(), (a.y0 + 0.35 * a.height()).round());
            widgets.push(Widget {
                family: Family::Overlay,
                placement: Placement { rect: Rect::new(x, y, x + w, y + h), layer: Layer::Overlay },
                scene: Scene::new(),
                title: titles(Family::Overlay, 0),
                seed: 99,
                built_reading: i64::MIN,
                built_figure: i64::MIN,
                followers: Vec::new(),
                axis: AxisFollower::at(1.0),
                ranked: None,
                chart_step: i64::MIN,
                plot_w: 0.0,
                plot_x0: 0.0,
            });
        }
        DemoPage { cfg, tokens, styles, theme, entities, widgets, hour: 2000.0, figure_clock: 0.0 }
    }

    pub fn look(&self) -> Look {
        let blur = self.tokens.blur.get(scene_style::BlurRole::Overlay);
        Look {
            backdrop: BackdropSpec::ambient(&self.tokens.backdrop(), self.tokens.glass_saturation, blur * 2.0),
            tier: GlassTier::Full,
            text_gamma: text_gamma(),
        }
    }

    pub fn ramps(&self) -> [(RampId, &scene_style::Ramp); 2] {
        [(SEQUENTIAL, self.tokens.ramp(RampKind::Sequential)), (DIVERGING, self.tokens.ramp(RampKind::Diverging))]
    }

    pub fn flag_size(&self) -> (u32, u32) {
        let t = &self.styles.table;
        ((t.flag_w * 2.0).round() as u32, (t.flag_h * 2.0).round() as u32)
    }

    pub fn flags(&self) -> Vec<(ArtId, u32, u32, Vec<u8>)> {
        let (w, h) = self.flag_size();
        (0..ENTITIES).map(|i| (ArtId(i as u32), w, h, flag_pixels(i, w, h, &self.tokens))).collect()
    }

    pub fn step(&mut self, dt: f64, text: &TextSystem, mut out: impl FnMut(usize, &Placement, Patch)) -> StepStats {
        self.hour += dt * self.cfg.hours_per_second;
        self.figure_clock += dt;
        let interval = 1.0 / self.cfg.hours_per_second;
        let rank = self.tokens.followers.rank_follower;
        let settle = (rank.interval_count as f64 * interval).clamp(f64::from(rank.min_ms) / 1000.0, f64::from(rank.max_ms) / 1000.0) as f32;
        let fades = if interval >= 1.0 / 60.0 {
            let enter = self.tokens.motion.enter.seconds().min(interval as f32);
            let exit = self.tokens.motion.exit.seconds().min(interval as f32);
            Fades { enter, exit }
        } else {
            Fades::NONE
        };
        let figure_tick = if self.cfg.figures_every_frame { self.hour.floor() as i64 } else { (self.figure_clock * 8.0).floor() as i64 };
        let mut stats = StepStats::default();
        let ctx = Ctx { t: &self.tokens, s: &self.styles, e: &self.entities, text };
        let hour = self.hour;
        for (i, w) in self.widgets.iter_mut().enumerate() {
            let rebuilt = w.update(&ctx, hour, figure_tick, settle, fades, dt as f32, &mut stats.seconds);
            stats.rebuilt += usize::from(rebuilt);
            let t3 = std::time::Instant::now();
            w.scene.advance(dt as f32);
            let p = w.scene.patch();
            stats.seconds[3] += t3.elapsed().as_secs_f64();
            let b = p.bytes();
            stats.patch_bytes += b;
            stats.max_patch_bytes = stats.max_patch_bytes.max(b);
            let f = &mut stats.family_bytes[w.family as usize];
            f.0 += b;
            f.1 += 1;
            stats.marks += w.scene.mark_count();
            stats.records += w.scene.record_count();
            out(i, &w.placement, p);
        }
        stats
    }
}

pub const STEM_DARKENING: (f32, f32) = (scene_text::STEM_DARKENING[0], scene_text::STEM_DARKENING[1]);

pub fn text_gamma() -> (f32, f32) {
    (scene_render::TEXT_GAMMA[0], scene_render::TEXT_GAMMA[1])
}

struct Ctx<'a> {
    t: &'a Tokens,
    s: &'a FamilyStyles,
    e: &'a [Entity],
    text: &'a TextSystem,
}

impl Ctx<'_> {
    fn ink(&self, role: ColourRole) -> Color {
        self.t.colour(role).into()
    }

    fn ty(&self, role: TypeRole) -> TypeStyle {
        self.t.type_scale.get(role)
    }

    fn shape(&self, s: &str, role: TypeRole, max: Option<f32>) -> ShapedText {
        self.text.shape(s, &self.ty(role), max)
    }

    fn hair(&self) -> f32 {
        self.t.stroke.get(StrokeRole::Hairline)
    }
}

fn shifted(mut t: ShapedText, dx: f32) -> ShapedText {
    let d = dx.round() as i32;
    for g in &mut t.glyphs {
        g.x += d;
    }
    t
}

fn baseline(top: f32, height: f32, t: &ShapedText) -> f32 {
    (top + (height + t.ascent - t.descent) * 0.5).round()
}

fn frame(b: &mut SceneBuilder, c: &Ctx<'_>, w: &Widget, summary: &str) -> Rect {
    let size = w.placement.rect;
    let r = Rect::new(0.0, 0.0, size.width(), size.height());
    let surface = if w.family == Family::Overlay { GlassSurface::Overlay } else { GlassSurface::Panel };
    let full = c.t.glass(GlassTier::Full, surface);
    let flat = c.t.glass(GlassTier::Flat, surface);
    for (i, layer) in full.shadow.iter().enumerate() {
        b.shadow(
            Key::of(("shadow", i)),
            r,
            full.radius,
            &Shadow { dx: layer.x, dy: layer.y, blur: layer.blur, spread: layer.spread, color: layer.colour.into() },
        );
    }
    b.glass(
        Key::of("glass"),
        r,
        full.radius,
        &Glass {
            tint: full.tint.into(),
            flat_tint: flat.tint.into(),
            highlight: full.highlight.into(),
            edge: full.edge.into(),
            edge_width: full.edge_width,
            source: if w.family == Family::Overlay { GlassSource::Live } else { GlassSource::Backdrop },
        },
    );
    let f = &c.s.frame;
    let title = c.shape(&w.title, f.title_font, Some(size.width() * 0.5));
    let y = baseline(0.0, f.header_height, &title);
    b.text(Key::of("title"), Point::new(f.header_pad_left, y), &title, c.ink(ColourRole::TextPrimary));
    let sum = c.shape(summary, f.summary_font, Some(size.width() * 0.3));
    b.text(
        Key::of("summary"),
        Point::new((f.header_pad_left + title.width + f.title_gap).round(), baseline(0.0, f.header_height, &sum)),
        &sum,
        c.ink(f.summary_ink),
    );
    let chip_label = c.shape("Live", TypeRole::Label, None);
    let dot = (6.0 * c.t.scale.factor()).round();
    let chip_w = (chip_label.width + dot + c.t.space.get(scene_style::SpaceRole::Md) * 2.0 + c.t.space.get(scene_style::SpaceRole::Xs)).round();
    let x1 = size.width() - f.header_pad_right - f.menu_width - f.control_gap;
    let cy = ((f.header_height - f.control_height) * 0.5).round();
    let chip = Rect::new(x1 - chip_w, cy, x1, cy + f.control_height);
    b.rect(Key::of("chip"), chip, &RectStyle::fill(c.ink(ColourRole::FillControl)).radius(c.t.radius.get(RadiusRole::Chip)));
    let dx = chip.x0 + c.t.space.get(scene_style::SpaceRole::Md);
    let dy = (chip.y0 + (f.control_height - dot) * 0.5).round();
    b.rect(Key::of("live dot"), Rect::new(dx, dy, dx + dot, dy + dot), &RectStyle::fill(c.ink(ColourRole::Accent)).radius(dot));
    b.text(
        Key::of("live"),
        Point::new(dx + dot + c.t.space.get(scene_style::SpaceRole::Xs), baseline(chip.y0, f.control_height, &chip_label)),
        &chip_label,
        c.ink(ColourRole::TextSecondary),
    );
    Rect::new(f.body_pad_x, f.header_height + f.body_pad_top, size.width() - f.body_pad_x, size.height() - f.body_pad_bottom)
}

impl Widget {
    fn update(&mut self, c: &Ctx<'_>, hour: f64, figure_tick: i64, settle: f32, fades: Fades, dt: f32, t: &mut [f64; 4]) -> bool {
        let k = hour.floor() as i64;
        let frac = (hour - k as f64) as f32;
        let rebuilt = match self.family {
            Family::Chart => {
                let step = (hour / CHART_STEP).floor() as i64;
                let changed = step != self.chart_step || figure_tick != self.built_figure;
                if changed {
                    self.chart_step = step;
                    self.built_figure = figure_tick;
                    let t0 = std::time::Instant::now();
                    let b = self.build_chart(c, step, figure_tick);
                    let t1 = std::time::Instant::now();
                    self.scene.reconcile(b, fades);
                    t[0] += (t1 - t0).as_secs_f64();
                    t[1] += t1.elapsed().as_secs_f64();
                }
                let t2 = std::time::Instant::now();
                self.pose_chart(c, hour, step, dt);
                t[2] += t2.elapsed().as_secs_f64();
                changed
            }
            _ => {
                let changed = k != self.built_reading || figure_tick != self.built_figure;
                if changed {
                    self.built_reading = k;
                    self.built_figure = figure_tick;
                    let t0 = std::time::Instant::now();
                    let b = match self.family {
                        Family::Table => self.build_table(c, k, figure_tick),
                        Family::Bars => self.build_bars(c, k, figure_tick),
                        Family::Heat => self.build_heat(c, k),
                        Family::Ring => self.build_ring(c, k, figure_tick),
                        Family::Chart | Family::Overlay => self.build_overlay(c, figure_tick),
                    };
                    let t1 = std::time::Instant::now();
                    self.scene.reconcile(b, fades);
                    t[0] += (t1 - t0).as_secs_f64();
                    t[1] += t1.elapsed().as_secs_f64();
                }
                let t2 = std::time::Instant::now();
                self.scene.set_fraction(frac);
                if matches!(self.family, Family::Table | Family::Bars) {
                    self.pose_ranks(c, settle, dt, hour);
                }
                t[2] += t2.elapsed().as_secs_f64();
                changed
            }
        };
        rebuilt
    }

    fn members(&self, n: usize) -> Vec<usize> {
        (0..n).map(|i| (self.seed * 7 + i * 3) % ENTITIES).collect()
    }

    fn rank(&mut self, c: &Ctx<'_>, k: i64, members: &[usize], visible: usize, row_h: f32) {
        let mut values = [0.0f64; ENTITIES];
        for &e in members {
            values[e] = c.e[e].value(k as f64) * (1.0 + (self.seed as f64) * 0.01);
        }
        let v = |e: usize| values[e];
        let mut order: Vec<usize> = match &self.ranked {
            Some(r) => r.order.clone(),
            None => {
                let mut o = members.to_vec();
                o.sort_by(|a, b| v(*b).total_cmp(&v(*a)).then(a.cmp(b)));
                o
            }
        };
        let lead = 0.005;
        let mut swapped = true;
        while swapped {
            swapped = false;
            for i in 1..order.len() {
                if v(order[i]) > v(order[i - 1]) * (1.0 + lead) {
                    order.swap(i, i - 1);
                    swapped = true;
                }
            }
        }
        let rows = order.iter().take(visible + 1).enumerate().map(|(i, &e)| (e, i as f32 * row_h)).collect();
        if self.ranked.is_none() {
            for (i, &e) in order.iter().enumerate() {
                self.followers[e] = Follower { position: i as f32 * row_h, velocity: 0.0 };
            }
        }
        self.ranked = Some(Ranked { order, rows });
    }

    fn pose_ranks(&mut self, c: &Ctx<'_>, settle: f32, dt: f32, hour: f64) {
        let Some(r) = &self.ranked else { return };
        let mut sx = 1.0;
        if self.family == Family::Bars {
            let data_max = r.rows.iter().map(|&(e, _)| c.e[e].value(hour)).fold(1.0, f64::max);
            let rules = AxisRules { settle: c.t.motion.axis.seconds(), grow: 0.4, shrink_ratio: 0.18, shrink_delay: 0.4 };
            let hi = self.axis.step(nice(data_max) as f32, data_max as f32, &rules, dt).max(1.0);
            sx = self.plot_w / hi;
        }
        let spring = Spring::settling_in(settle);
        let visible = r.rows.len().saturating_sub(1) as f32;
        let row_h = if r.rows.len() > 1 { r.rows[1].1 } else { 1.0 };
        for &(e, target) in &r.rows {
            let f = spring.step(self.followers[e], target, dt);
            self.followers[e] = f;
            let opacity = (visible - f.position / row_h.max(1.0)).clamp(0.0, 1.0);
            let t = self.scene.transform(Key::of(("row", e))).unwrap_or(Transform::IDENTITY);
            self.scene.set_transform(Key::of(("row", e)), Transform { translate: Point::new(t.translate.x, f.position.round()), opacity, ..t });
            if let Some(t) = self.scene.transform(Key::of(("bar", e))) {
                self.scene.set_transform(Key::of(("bar", e)), Transform { translate: Point::new(t.translate.x, f.position.round()), scale: Point::new(sx, 1.0), opacity });
                let k = hour.floor();
                let (v0, v1) = (c.e[e].value(k), c.e[e].value(k + 1.0));
                let v = (v0 + (v1 - v0) * (hour - k)) as f32;
                self.scene.set_transform(Key::of(("val", e)), Transform::translate(self.plot_x0 + v * sx, f.position.round()).with_opacity(opacity));
            }
        }
        for &e in r.order.iter().skip(r.rows.len()) {
            self.followers[e] = Follower { position: visible * row_h + row_h, velocity: 0.0 };
        }
    }

    fn build_table(&mut self, c: &Ctx<'_>, k: i64, fig: i64) -> scene_marks::Build {
        let mut b = SceneBuilder::new();
        let body = frame(&mut b, c, self, "Top countries");
        let st = &c.s.table;
        let row_h = st.row_height.get(scene_style::Density::Compact);
        let head_h = st.column_head_height;
        let visible = ((body.height() - head_h) / row_h).floor().max(1.0) as usize;
        let members = self.members(30);
        self.rank(c, k, &members, visible, row_h);
        let cols = ["Total", "Active", "Lost"];
        let fig_w = (body.width() * 0.17).round();
        let col_x: Vec<f32> = (0..3).map(|i| body.x1 - st.cell_pad_x - (2 - i) as f32 * (fig_w + st.cell_pad_x)).collect();
        let head = c.ty(st.head_font);
        for (i, name) in cols.iter().enumerate() {
            let t = c.text.shape(name, &head, None);
            let ink = if i == 0 { ColourRole::TextPrimary } else { ColourRole::TextSecondary };
            b.text(Key::of(("head", i)), Point::new((col_x[i] - t.width).round(), baseline(body.y0, head_h, &t)), &t, c.ink(ink));
        }
        b.rect(Key::of("head rule"), Rect::new(body.x0, body.y0 + head_h - c.hair(), body.x1, body.y0 + head_h), &RectStyle::fill(c.ink(st.head_rule)));
        let rows_top = body.y0 + head_h;
        let clip = b.clip(Rect::new(body.x0 - 4.0, rows_top, body.x1 + 4.0, body.y1));
        b.set_clip(clip);
        let table = b.node(Node::new(Key::of("table"), Role::Table, body).name(self.title.clone()));
        let ranked = self.ranked.as_ref().expect("ranked");
        let rows: Vec<(usize, f32)> = ranked.rows.clone();
        let max = rows.first().map_or(1.0, |&(e, _)| c.e[e].value(k as f64));
        let name_x = body.x0 + st.rank_width + st.flag_gap + st.flag_w + st.flag_gap;
        let name_w = col_x[0] - fig_w - name_x - st.cell_pad_x;
        let data = c.ty(st.figure_font);
        for (rank, &(e, _)) in rows.iter().enumerate() {
            let ent = &c.e[e];
            let y = self.followers[e].position.round();
            let slot = b.slot(Key::of(("row", e)), Transform::translate(0.0, y));
            b.set_slot(slot);
            let ry = rows_top;
            let rk = c.shape(&(rank + 1).to_string(), TypeRole::Micro, None);
            b.text(Key::of(("rank", e)), Point::new((body.x0 + st.rank_width - rk.width).round(), baseline(ry, row_h, &rk)), &rk, c.ink(ColourRole::TextTertiary));
            let fy = (ry + (row_h - st.flag_h) * 0.5).round();
            let fx = body.x0 + st.rank_width + st.flag_gap;
            b.art(Key::of(("flag", e)), Rect::new(fx, fy, fx + st.flag_w, fy + st.flag_h), ent.art, 2.0 * c.t.scale.factor(), Color::hex(0xffffff));
            let nm = c.text.shape(&ent.name, &c.ty(st.name_font), Some(name_w));
            b.text(Key::of(("name", e)), Point::new(name_x, baseline(ry, row_h, &nm)), &nm, c.ink(ColourRole::TextPrimary));
            let vals = [ent.value(fig as f64), ent.value(fig as f64) * 0.61, ent.value(fig as f64) * 0.087];
            let bar_h = st.behind_bar_height.get(scene_style::Density::Compact);
            let wv = |kk: f64| (ent.value(kk) / max).clamp(0.0, 1.0) as f32 * st.behind_bar_max_width;
            let bx1 = col_x[0] + st.cell_pad_x * 0.5;
            let by = (ry + (row_h - bar_h) * 0.5).round();
            b.rect(
                Key::of(("behind", e)),
                Tween::new(Rect::new(bx1 - wv(k as f64), by, bx1, by + bar_h), Rect::new(bx1 - wv(k as f64 + 1.0), by, bx1, by + bar_h)),
                &RectStyle::fill(ent.colour.with_alpha(st.behind_bar_opacity)).radius(c.t.radius.get(st.behind_bar_radius)),
            );
            for (ci, v) in vals.iter().enumerate() {
                let missing = ci == 2 && e % 7 == 3;
                if missing {
                    let chip = Rect::new(col_x[ci] - 44.0 * c.t.scale.factor(), ry + (row_h - 18.0 * c.t.scale.factor()) * 0.5, col_x[ci], ry + (row_h + 18.0 * c.t.scale.factor()) * 0.5);
                    b.hatch(
                        Key::of(("na", e)),
                        chip,
                        &Hatch {
                            pitch: 5.0 * c.t.scale.factor(),
                            width: c.t.stroke.get(StrokeRole::Hatch),
                            radius: c.t.radius.get(RadiusRole::Mark),
                            line: c.ink(ColourRole::MissingHatch),
                            ground: c.ink(ColourRole::MissingFill),
                        },
                    );
                    let dash = c.text.shape("\u{2014}", &data, None);
                    b.text(Key::of(("dash", e)), Point::new((chip.x0 + (chip.width() - dash.width) * 0.5).round(), baseline(ry, row_h, &dash)), &dash, c.ink(ColourRole::Missing));
                    continue;
                }
                let t = c.text.shape(&group(*v), &data, None);
                b.text(Key::of(("fig", e, ci)), Point::new((col_x[ci] - t.width).round(), baseline(ry, row_h, &t)), &t, c.ink(ColourRole::TextPrimary));
            }
            b.rect(Key::of(("div", e)), Rect::new(body.x0, ry + row_h - c.hair(), body.x1, ry + row_h), &RectStyle::fill(c.ink(st.divider)));
            b.hit(Key::of(("row", e)), Rect::new(body.x0, ry, body.x1, ry + row_h));
            let row = b.node(Node::new(Key::of(("row", e)), Role::Row, Rect::new(body.x0, ry, body.x1, ry + row_h)).parent(table).name(ent.name.clone()).hour(fig as i32));
            b.node(Node::new(Key::of(("cell", e)), Role::Cell, Rect::new(col_x[0] - fig_w, ry, col_x[0], ry + row_h)).parent(row).value(group(vals[0]), format!("{} people", vals[0].round())).hour(fig as i32));
        }
        b.set_slot(SlotId::NONE);
        b.finish()
    }

    fn build_bars(&mut self, c: &Ctx<'_>, k: i64, fig: i64) -> scene_marks::Build {
        let mut b = SceneBuilder::new();
        let body = frame(&mut b, c, self, "Ranked by strength");
        let st = &c.s.bars;
        let row_h = st.row_height;
        let visible = ((body.height() - st.pad_top) / row_h).floor().max(1.0) as usize;
        let members = self.members(24);
        self.rank(c, k, &members, visible, row_h);
        let ranked = self.ranked.as_ref().expect("ranked");
        let rows = ranked.rows.clone();
        let max = rows.first().map_or(1.0, |&(e, _)| c.e[e].value(k as f64 + 1.0)) as f32;
        let x0 = body.x0 + st.rank_width + st.flag_gap + st.flag_w + st.flag_gap + st.name_width;
        let plot_w = body.x1 - x0 - st.value_gap - st.value_slot;
        let target = nice(f64::from(max)) as f32;
        let shown = self.axis.value().max(max);
        self.plot_w = plot_w;
        self.plot_x0 = x0;
        let sx = plot_w / shown.max(1.0);
        let top = body.y0 + st.pad_top;
        let clip = b.clip(Rect::new(body.x0, top, body.x1, body.y1));
        b.set_clip(clip);
        b.rect(Key::of("baseline"), Rect::new(x0 - c.hair(), top, x0, body.y1), &RectStyle::fill(c.ink(st.baseline)));
        let _ = target;
        for (rank, &(e, _)) in rows.iter().enumerate() {
            let ent = &c.e[e];
            let y = self.followers[e].position.round();
            let label = b.slot(Key::of(("row", e)), Transform::translate(0.0, y));
            b.set_slot(label);
            let rk = c.shape(&(rank + 1).to_string(), st.rank_font, None);
            b.text(Key::of(("rank", e)), Point::new((body.x0 + st.rank_width - rk.width).round(), baseline(top, row_h, &rk)), &rk, c.ink(st.rank_ink));
            let fx = body.x0 + st.rank_width + st.flag_gap;
            let fy = (top + (row_h - st.flag_h) * 0.5).round();
            b.art(Key::of(("flag", e)), Rect::new(fx, fy, fx + st.flag_w, fy + st.flag_h), ent.art, 2.0 * c.t.scale.factor(), Color::hex(0xffffff));
            let nm = c.text.shape(&ent.name, &c.ty(st.name_font), Some(st.name_width - st.flag_gap));
            b.text(Key::of(("name", e)), Point::new(fx + st.flag_w + st.flag_gap, baseline(top, row_h, &nm)), &nm, c.ink(ColourRole::TextPrimary));
            let bar = b.slot(Key::of(("bar", e)), Transform { translate: Point::new(x0, y), scale: Point::new(sx, 1.0), opacity: 1.0 });
            b.set_slot(bar);
            let by = (top + (row_h - st.bar_height) * 0.5).round();
            let (v0, v1) = (ent.value(k as f64) as f32, ent.value(k as f64 + 1.0) as f32);
            b.rect(
                Key::of(("len", e)),
                Tween::new(Rect::new(0.0, by, v0, by + st.bar_height), Rect::new(0.0, by, v1, by + st.bar_height)),
                &RectStyle::fill(ent.colour).radius(c.t.radius.get(st.bar_radius).min(st.bar_height / 3.0)).corners(Corners::ROUND_RIGHT),
            );
            b.hit(Key::of(("row", e)), Rect::new(0.0, top, v1, top + row_h));
            let val = b.slot(Key::of(("val", e)), Transform::translate(x0 + v0 * sx, y));
            b.set_slot(val);
            let t = shifted(c.text.shape(&compact(ent.value(fig as f64)), &c.ty(st.value_font), None), st.value_gap);
            b.text(Key::of(("val", e)), Point::new(0.0, baseline(top, row_h, &t)), &t, c.ink(ColourRole::TextPrimary));
        }
        b.set_slot(SlotId::NONE);
        b.finish()
    }

    fn build_heat(&mut self, c: &Ctx<'_>, k: i64) -> scene_marks::Build {
        let mut b = SceneBuilder::new();
        let body = frame(&mut b, c, self, "Weekly, by country");
        let st = &c.s.heat_matrix;
        let rows = ((body.height() - st.column_head_height) / st.row_height).floor().max(1.0) as usize;
        let name_w = st.name_width.min(body.width() * 0.32);
        let cols = 16i64;
        let cell = ((body.width() - name_w) / cols as f32).floor();
        let members = self.members(rows);
        let x0 = body.x0 + name_w;
        let y0 = body.y0 + st.column_head_height;
        let now = k.div_euclid(168);
        let first = now - cols + 1;
        let weeks = b.slot(Key::of("weeks"), Transform::translate(x0 - first as f32 * cell, 0.0));
        b.set_slot(weeks);
        let clip = b.clip(Rect::new(x0, body.y0, body.x1, body.y1));
        b.set_clip(clip);
        let ring = |r: i64| first + (r - first).rem_euclid(cols);
        for r in 0..cols {
            let w = ring(r);
            if w % 4 == 0 {
                let t = c.shape(&format!("W{}", w % 52 + 1), TypeRole::Label, None);
                b.text(Key::of(("colhead", w)), Point::new(w as f32 * cell, baseline(body.y0, st.column_head_height, &t)), &t, c.ink(ColourRole::TextSecondary));
            }
        }
        let max = members.iter().map(|&e| c.e[e].base * 1.6).fold(1.0, f64::max);
        for (row, &e) in members.iter().enumerate() {
            let ent = &c.e[e];
            let ry = y0 + row as f32 * st.row_height;
            for r in 0..cols {
                let w = ring(r);
                let rect = Rect::new(w as f32 * cell, ry, (w + 1) as f32 * cell - st.cell_gap, ry + st.row_height - st.cell_gap);
                if (e as i64 * 31 + w * 7 + self.seed as i64).rem_euclid(23) == 0 {
                    b.hatch(
                        Key::of(("cell", e, w)),
                        rect,
                        &Hatch {
                            pitch: 5.0 * c.t.scale.factor(),
                            width: c.t.stroke.get(StrokeRole::Hatch),
                            radius: c.t.radius.get(st.cell_radius),
                            line: c.ink(ColourRole::MissingHatch),
                            ground: c.ink(ColourRole::MissingFill),
                        },
                    );
                    continue;
                }
                let t = if w == now {
                    Tween::new((ent.value(k as f64) / max) as f32, (ent.value(k as f64 + 1.0) / max) as f32)
                } else {
                    Tween::from((ent.value(((w + 1) * 168) as f64) / max) as f32)
                };
                b.rect(Key::of(("cell", e, w)), rect, &RectStyle::paint(Paint::Ramp { ramp: SEQUENTIAL, t, alpha: 1.0 }).radius(c.t.radius.get(st.cell_radius)));
            }
        }
        b.set_slot(SlotId::NONE);
        b.set_clip(scene_marks::ClipId::WIDGET);
        for (row, &e) in members.iter().enumerate() {
            let ry = y0 + row as f32 * st.row_height;
            let nm = c.text.shape(&c.e[e].name, &c.ty(TypeRole::Body), Some(name_w - 6.0));
            b.text(Key::of(("name", e)), Point::new(body.x0, baseline(ry, st.row_height, &nm)), &nm, c.ink(ColourRole::TextPrimary));
        }
        b.finish()
    }

    fn build_ring(&mut self, c: &Ctx<'_>, k: i64, fig: i64) -> scene_marks::Build {
        let mut b = SceneBuilder::new();
        let body = frame(&mut b, c, self, "Share of total");
        let st = &c.s.breakdown;
        let members = self.members(8);
        let r_out = (body.height().min(body.width() * 0.45) * 0.5).min(st.ring_radius_max).floor();
        let r_in = r_out * (1.0 - st.inner_width_ratio);
        let centre = Point::new(body.x0 + r_out, body.y0 + body.height() * 0.5);
        let totals = |kk: f64| members.iter().map(|&e| c.e[e].value(kk)).sum::<f64>();
        let (s0, s1) = (totals(k as f64), totals(k as f64 + 1.0));
        let mut a0 = (-std::f64::consts::FRAC_PI_2, -std::f64::consts::FRAC_PI_2);
        let legend_x = body.x0 + 2.0 * r_out + st.list_gap;
        for (i, &e) in members.iter().enumerate() {
            let ent = &c.e[e];
            let d0 = c.e[e].value(k as f64) / s0 * std::f64::consts::TAU;
            let d1 = c.e[e].value(k as f64 + 1.0) / s1 * std::f64::consts::TAU;
            let a1 = (a0.0 + d0, a0.1 + d1);
            b.sector(
                Key::of(("part", e)),
                centre,
                (r_in, r_out),
                Tween::new((a0.0 as f32, a1.0 as f32), (a0.1 as f32, a1.1 as f32)),
                st.sector_gap_px,
                ent.colour,
            );
            a0 = a1;
            let ly = body.y0 + i as f32 * st.legend_row_height;
            if ly + st.legend_row_height > body.y1 {
                continue;
            }
            let sy = (ly + (st.legend_row_height - st.swatch) * 0.5).round();
            b.rect(Key::of(("swatch", e)), Rect::new(legend_x, sy, legend_x + st.swatch, sy + st.swatch), &RectStyle::fill(ent.colour).radius(st.swatch_radius));
            let nm = c.text.shape(&ent.name, &c.ty(TypeRole::Body), Some((body.x1 - legend_x) * 0.5));
            b.text(Key::of(("lname", e)), Point::new(legend_x + st.swatch + 6.0 * c.t.scale.factor(), baseline(ly, st.legend_row_height, &nm)), &nm, c.ink(ColourRole::TextPrimary));
            let share = c.shape(&format!("{:.1}%", c.e[e].value(fig as f64) / totals(fig as f64) * 100.0), TypeRole::Data, None);
            b.text(Key::of(("share", e)), Point::new((body.x1 - share.width).round(), baseline(ly, st.legend_row_height, &share)), &share, c.ink(ColourRole::TextSecondary));
        }
        let total = c.shape(&compact(totals(fig as f64)), st.centre_figure, None);
        b.text(Key::of("total"), Point::new((centre.x - total.width * 0.5).round(), (centre.y + total.ascent * 0.35).round()), &total, c.ink(ColourRole::TextPrimary));
        b.finish()
    }

    fn build_overlay(&mut self, c: &Ctx<'_>, k: i64) -> scene_marks::Build {
        let mut b = SceneBuilder::new();
        let body = frame(&mut b, c, self, "");
        let e = &c.e[4];
        let lines = [("Manpower", group(e.value(k as f64))), ("Divisions", group(e.value(k as f64) / 9000.0)), ("Hour", k.to_string())];
        for (i, (label, value)) in lines.iter().enumerate() {
            let y = body.y0 + i as f32 * c.t.type_scale.get(TypeRole::Body).line_height;
            let l = c.shape(label, TypeRole::Label, None);
            b.text(Key::of(("ol", i)), Point::new(body.x0, baseline(y, 18.0 * c.t.scale.factor(), &l)), &l, c.ink(ColourRole::TextSecondary));
            let v = c.shape(value, TypeRole::Data, None);
            b.text(Key::of(("ov", i)), Point::new((body.x1 - v.width).round(), baseline(y, 18.0 * c.t.scale.factor(), &v)), &v, c.ink(ColourRole::TextPrimary));
        }
        b.finish()
    }

    fn chart_geometry(&self, c: &Ctx<'_>) -> (Rect, Rect) {
        let size = self.placement.rect;
        let f = &c.s.frame;
        let st = &c.s.time_chart;
        let body = Rect::new(f.body_pad_x, f.header_height + f.body_pad_top, size.width() - f.body_pad_x, size.height() - f.body_pad_bottom);
        let label_w = st.end_label_width.min(body.width() * 0.34);
        let plot = Rect::new(body.x0 + st.y_axis_width, body.y0 + st.plot_pad_top, body.x1 - label_w - st.plot_gap, body.y1 - st.x_axis_height);
        (body, plot)
    }

    fn build_chart(&mut self, c: &Ctx<'_>, step: i64, fig: i64) -> scene_marks::Build {
        let mut b = SceneBuilder::new();
        let _ = frame(&mut b, c, self, "Last 30 days");
        let (_, plot) = self.chart_geometry(c);
        let st = &c.s.time_chart;
        let members = self.members(CHART_SERIES);
        let hi = self.axis.value();
        let ticks = 4;
        let tick_step = nice(f64::from(hi) / f64::from(ticks)) as f32;
        let ty = b.slot(Key::of("ticks"), Transform { translate: Point::new(0.0, plot.y1), scale: Point::new(1.0, -plot.height() / hi.max(1.0)), opacity: 1.0 });
        b.set_slot(ty);
        let tick_ink = c.ink(st.tick_ink);
        let tick_clip = b.clip(Rect::new(0.0, plot.y0 - c.ty(st.tick_font).line_height, plot.x1, plot.y1 + c.ty(st.tick_font).line_height));
        b.set_clip(tick_clip);
        let mut v = 0.0f32;
        while v <= hi {
            let key = (v as i64, "tick");
            b.line(Key::of(("grid", key)), (Point::new(plot.x0, v), Point::new(plot.x1, v)), c.hair(), c.ink(st.grid));
            let t = c.text.shape(&compact(f64::from(v)), &c.ty(st.tick_font), None);
            let dx = -(t.width + 8.0 * c.t.scale.factor());
            let mut t = shifted(t, dx);
            for g in &mut t.glyphs {
                g.y += (t.ascent * 0.35).round() as i32;
            }
            b.text(Key::of(("ticklabel", key)), Point::new(plot.x0, v), &t, tick_ink);
            v += tick_step.max(1.0);
        }
        let plot_slot = b.slot(Key::of("plot"), Transform::IDENTITY);
        b.set_slot(plot_slot);
        let clip = b.clip(plot);
        b.set_clip(clip);
        let width = c.t.stroke.get(st.series_stroke);
        for &e in &members {
            let ent = &c.e[e];
            let p = |j: i64| Point::new((j as f64 * CHART_STEP) as f32, ent.value(j as f64 * CHART_STEP) as f32);
            let ring = (CHART_SPAN / CHART_STEP) as i64 + 2;
            let lo = step - ring + 1;
            for r in 0..ring {
                let j = lo + (r - lo).rem_euclid(ring);
                b.line(Key::of(("seg", e, j)), (p(j - 1), p(j)), width, ent.colour);
            }
            let a = p(step);
            b.line(Key::of(("lead", e)), Tween::new((a, a), (a, p(step + 1))), width, ent.colour);
        }
        let (body, _) = self.chart_geometry(c);
        let label_clip = b.clip(body);
        b.set_clip(label_clip);
        let size = self.placement.rect;
        for &e in &members {
            let ent = &c.e[e];
            let dot = b.slot(Key::of(("dot", e)), Transform::IDENTITY);
            b.set_slot(dot);
            let r = st.end_dot_radius;
            b.rect(
                Key::of(("end", e)),
                Rect::new(-r - st.end_dot_ring, -r - st.end_dot_ring, r + st.end_dot_ring, r + st.end_dot_ring),
                &RectStyle::fill(ent.colour).radius(r + st.end_dot_ring).stroke(st.end_dot_ring, c.ink(ColourRole::MarkRing)),
            );
            let label = b.slot(Key::of(("label", e)), Transform::IDENTITY);
            b.set_slot(label);
            let sw = 8.0 * c.t.scale.factor();
            b.rect(Key::of(("lsw", e)), Rect::new(0.0, -sw * 0.5, sw, sw * 0.5), &RectStyle::fill(ent.colour).radius(2.0 * c.t.scale.factor()));
            let lw = size.width() - c.s.frame.body_pad_x - plot.x1 - st.plot_gap;
            let fig = c.text.shape(&compact(ent.value(fig as f64)), &c.ty(TypeRole::Data), None);
            let nm = c.text.shape(&ent.name, &c.ty(TypeRole::Label), Some((lw - sw - fig.width - 12.0 * c.t.scale.factor()).max(10.0)));
            let mid = ((nm.ascent - nm.descent) * 0.5).round();
            b.text(Key::of(("lname", e)), Point::new(sw + 4.0 * c.t.scale.factor(), mid), &nm, c.ink(ColourRole::TextSecondary));
            b.text(Key::of(("lfig", e)), Point::new((lw - fig.width).round(), mid), &fig, c.ink(ColourRole::TextPrimary));
        }
        b.set_slot(SlotId::NONE);
        b.set_clip(scene_marks::ClipId::WIDGET);
        b.rect(Key::of("baseline"), Rect::new(plot.x0, plot.y1 - c.hair(), plot.x1, plot.y1), &RectStyle::fill(c.ink(st.baseline)));
        b.finish()
    }

    fn pose_chart(&mut self, c: &Ctx<'_>, hour: f64, step: i64, dt: f32) {
        let (_, plot) = self.chart_geometry(c);
        let st = &c.s.time_chart;
        let members = self.members(CHART_SERIES);
        let frac = ((hour / CHART_STEP) - step as f64) as f32;
        self.scene.set_fraction(frac);
        let mut data_max = 1.0f64;
        let first = ((hour - CHART_SPAN) / CHART_STEP).floor() as i64;
        for &e in &members {
            for j in (first..=step + 1).step_by(4) {
                data_max = data_max.max(c.e[e].value(j as f64 * CHART_STEP));
            }
            data_max = data_max.max(c.e[e].value(hour));
        }
        let rules = AxisRules { settle: c.t.motion.axis.seconds(), grow: 0.4, shrink_ratio: 0.18, shrink_delay: 0.4 };
        let target = nice(data_max) as f32;
        let hi = self.axis.step(target, data_max as f32, &rules, dt).max(1.0);
        let sx = plot.width() / CHART_SPAN as f32;
        let sy = -plot.height() / hi;
        let plot_t = Transform { translate: Point::new(plot.x1 - (hour as f32) * sx, plot.y1), scale: Point::new(sx, sy), opacity: 1.0 };
        self.scene.set_transform(Key::of("plot"), plot_t);
        self.scene.set_transform(Key::of("ticks"), Transform { translate: Point::new(0.0, plot.y1), scale: Point::new(1.0, sy), opacity: 1.0 });
        let mut ys: Vec<(usize, f32)> = members
            .iter()
            .map(|&e| {
                let a = c.e[e].value(step as f64 * CHART_STEP) as f32;
                let b = c.e[e].value((step + 1) as f64 * CHART_STEP) as f32;
                (e, plot.y1 + (a + (b - a) * frac) * sy)
            })
            .collect();
        let x_end = plot.x1 - (hour as f32 - (step as f32 * CHART_STEP as f32 + frac * CHART_STEP as f32)) * sx;
        for &(e, y) in &ys {
            self.scene.set_transform(Key::of(("dot", e)), Transform::translate(x_end, y));
        }
        ys.sort_by(|a, b| a.1.total_cmp(&b.1));
        let h = st.end_label_height + st.end_label_gap;
        let mut last = f32::NEG_INFINITY;
        for (e, y) in &mut ys {
            let y2 = y.max(last + h).round();
            last = y2;
            self.scene.set_transform(Key::of(("label", *e)), Transform::translate(plot.x1 + st.plot_gap, y2));
        }
    }
}
