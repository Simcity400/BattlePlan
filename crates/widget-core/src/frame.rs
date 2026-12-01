use std::f32::consts::{FRAC_PI_2, PI};
use std::hash::Hash;

use scene_marks::{Glass, GlassSource, Key, Node, Point, Rect, RectStyle, Role, Shadow, ShapedText};
use scene_style::{GlassSurface, GlassTier, RadiusRole, SpaceRole, TypeRole};

use crate::art::{Art, art};
use crate::ctx::{Ctx, baseline};
use crate::date::{Chip, date_parts, format_chip, format_date_range, format_day, format_hour_of_day};
use crate::out::{Out, Pulse};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FrameControl {
    Grip,
    Icon,
    Title,
    Country,
    View(u16),
    ViewMenu,
    Time,
    Menu,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CountryChip {
    pub label: String,
    pub art: Option<Art>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ViewSwitch {
    pub label: String,
    pub choices: Vec<String>,
    pub current: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TimeChip {
    Live { playing: bool },
    Campaign,
    Pinned { hour: Option<i32> },
    Range { span: Option<(i32, i32)> },
    Held { hour: i32 },
    Reading { hour: i32, spinner: bool },
}

pub const LIVE: &str = "Live";
pub const WHOLE_CAMPAIGN: &str = "Whole campaign";
pub const PINNED: &str = "Pinned";
pub const DATE_RANGE: &str = "Date range";
pub const HELD: &str = "Held";
pub const READING: &str = "Reading";

impl TimeChip {
    pub fn label(&self) -> String {
        match *self {
            TimeChip::Live { .. } => LIVE.to_owned(),
            TimeChip::Campaign => WHOLE_CAMPAIGN.to_owned(),
            TimeChip::Pinned { hour: Some(h) } => format!("{PINNED} · {}", format_day(h)),
            TimeChip::Pinned { hour: None } => PINNED.to_owned(),
            TimeChip::Range { span: Some((a, b)) } => format_date_range(a, b),
            TimeChip::Range { span: None } => DATE_RANGE.to_owned(),
            TimeChip::Held { hour } => format_chip(Chip::Held, hour),
            TimeChip::Reading { hour, .. } => format_chip(Chip::Reading, hour),
        }
    }

    pub(crate) fn short(&self) -> String {
        match self {
            TimeChip::Live { .. } | TimeChip::Reading { spinner: true, .. } => String::new(),
            TimeChip::Reading { spinner: false, .. } => READING.to_owned(),
            TimeChip::Campaign => WHOLE_CAMPAIGN.to_owned(),
            TimeChip::Pinned { .. } => PINNED.to_owned(),
            TimeChip::Range { .. } => DATE_RANGE.to_owned(),
            TimeChip::Held { hour } => match (date_parts(*hour), format_hour_of_day(*hour)) {
                (Some(date), Some(time)) => format!("{HELD} {} {time}", date.day_month),
                _ => self.shortest(),
            },
        }
    }

    pub(crate) fn shortest(&self) -> String {
        match self {
            TimeChip::Held { hour } => format_hour_of_day(*hour).map_or_else(|| HELD.to_owned(), |time| format!("{HELD} {time}")),
            other => other.short(),
        }
    }

    fn mark(&self) -> Mark {
        match self {
            TimeChip::Live { .. } => Mark::Dot,
            TimeChip::Reading { spinner: true, .. } => Mark::Spinner,
            _ => Mark::None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mark {
    None,
    Dot,
    Spinner,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct FrameContent {
    pub title: String,
    pub icon: Option<Art>,
    pub subtitle: Option<String>,
    pub summary: Option<String>,
    pub country: Option<CountryChip>,
    pub views: Option<ViewSwitch>,
    pub time: Option<TimeChip>,
    pub editing: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Look {
    Segments(Vec<Rect>),
    Chip { text: Option<ShapedText>, flag: Option<Rect>, chevron: bool, mark: Option<Rect> },
    Menu,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub control: FrameControl,
    pub rect: Rect,
    pub hit: Rect,
    pub look: Look,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FrameLayout {
    pub width: f32,
    pub height: f32,
    pub stage: u8,
    pub body: Rect,
    pub grip: Option<Rect>,
    pub icon: Option<Rect>,
    pub title: Option<(f32, ShapedText)>,
    pub subtitle: Option<(f32, ShapedText)>,
    pub summary: Option<(f32, ShapedText)>,
    pub controls: Vec<Placed>,
}


struct Measure<'a, 'b> {
    cx: &'a Ctx<'b>,
}

impl Measure<'_, '_> {
    fn w(&self, text: &str, role: TypeRole) -> f32 {
        self.cx.text.width(text, &self.cx.ty(role))
    }

    fn pad(&self) -> f32 {
        self.cx.space(SpaceRole::Md)
    }

    fn gap(&self) -> f32 {
        self.cx.space(SpaceRole::Sm)
    }

    fn chip(&self, text: Option<&str>, flag: bool, chevron: bool, mark: Mark) -> f32 {
        let f = &self.cx.styles.frame;
        let mut parts: Vec<f32> = Vec::new();
        if flag {
            parts.push(f.chip_flag_w);
        }
        match mark {
            Mark::Dot => parts.push(f.live_dot_size),
            Mark::Spinner => parts.push(f.spinner_size),
            Mark::None => {}
        }
        if let Some(t) = text.filter(|t| !t.is_empty()) {
            parts.push(self.w(t, TypeRole::Ui));
        }
        if chevron {
            parts.push(f.chevron_size);
        }
        let gaps = parts.len().saturating_sub(1) as f32 * self.gap();
        (self.pad() + parts.iter().sum::<f32>() + gaps + self.pad()).ceil()
    }

    fn segments(&self, v: &ViewSwitch) -> Vec<f32> {
        v.choices.iter().map(|c| (self.pad() + self.w(c, TypeRole::Ui) + self.pad()).ceil()).collect()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Form {
    Full,
    Compact,
    Hidden,
}

struct Stage {
    summary: bool,
    view: Form,
    country: Form,
    time: Form,
}

fn full(_: bool) -> Stage {
    Stage { summary: true, view: Form::Full, country: Form::Full, time: Form::Full }
}

fn no_summary(_: bool) -> Stage {
    Stage { summary: false, ..full(false) }
}

fn view_menu(_: bool) -> Stage {
    Stage { view: Form::Compact, ..no_summary(false) }
}

fn compact(live: bool) -> Stage {
    Stage { country: Form::Compact, time: if live { Form::Compact } else { Form::Full }, ..view_menu(live) }
}

fn folded(_: bool) -> Stage {
    Stage { summary: false, view: Form::Hidden, country: Form::Hidden, time: Form::Compact }
}

const LADDER: &[fn(bool) -> Stage] = &[full, no_summary, view_menu, compact, folded];

pub fn layout(content: &FrameContent, width: f32, height: f32, show_summary: bool, cx: &Ctx<'_>) -> FrameLayout {
    let f = &cx.styles.frame;
    let m = Measure { cx };
    let header = Rect::new(0.0, 0.0, width, f.header_height);
    let inner = (width - f.header_pad_left - f.header_pad_right).max(0.0);
    let mut left = f.header_pad_left;
    let grip = content.editing.then(|| {
        let r = Rect::from_size(left, header.centre().y - f32::midpoint(f.icon_size, 0.0), f.icon_size, f.icon_size).round();
        left = r.x1 + f.title_gap;
        r
    });
    let icon = content.icon.as_ref().map(|_| {
        let r = Rect::from_size(left, header.centre().y - f32::midpoint(f.icon_size, 0.0), f.icon_size, f.icon_size).round();
        left = r.x1 + f.title_gap;
        r
    });
    let fixed = left - f.header_pad_left;
    let title_w = m.w(&content.title, f.title_font);
    let subtitle_w = content.subtitle.as_deref().map_or(0.0, |s| m.w(s, f.summary_font) + f.title_gap);
    let summary_w = content.summary.as_deref().filter(|_| show_summary).map_or(0.0, |s| m.w(s, f.summary_font) + f.title_gap);
    let title_need = (title_w + subtitle_w).min(inner * f.title_keep_ratio);
    let live = matches!(content.time, Some(TimeChip::Live { .. } | TimeChip::Reading { .. }));

    let widths = |st: &Stage| -> Vec<(FrameControl, f32)> {
        let mut out = Vec::new();
        if let Some(c) = &content.country {
            match st.country {
                Form::Full => out.push((FrameControl::Country, m.chip(Some(&c.label), c.art.is_some(), true, Mark::None))),
                Form::Compact => out.push((FrameControl::Country, m.chip(if c.art.is_some() { None } else { Some(&c.label) }, c.art.is_some(), false, Mark::None))),
                Form::Hidden => {}
            }
        }
        if let Some(v) = content.views.as_ref().filter(|v| v.choices.len() > 1) {
            let current = v.choices.get(usize::from(v.current)).map_or("", String::as_str);
            let form = if st.view == Form::Full && v.choices.len() > f.view_segment_count as usize { Form::Compact } else { st.view };
            match form {
                Form::Full => out.push((FrameControl::View(0), m.segments(v).iter().sum())),
                Form::Compact => out.push((FrameControl::ViewMenu, m.chip(Some(current), false, true, Mark::None))),
                Form::Hidden => {}
            }
        }
        if let Some(t) = &content.time {
            match st.time {
                Form::Full => out.push((FrameControl::Time, m.chip(Some(&t.label()), false, false, t.mark()))),
                Form::Compact => out.push((FrameControl::Time, m.chip(Some(&t.short()), false, false, t.mark()))),
                Form::Hidden => out.push((FrameControl::Time, m.chip(Some(&t.shortest()), false, false, t.mark()))),
            }
        }
        out.push((FrameControl::Menu, f.menu_width));
        out
    };
    let total = |ws: &[(FrameControl, f32)]| ws.iter().map(|(_, w)| w).sum::<f32>() + ws.len() as f32 * f.control_gap;

    let last = LADDER.len() - 1;
    let chosen = LADDER
        .iter()
        .position(|stage| {
            let st = stage(live);
            fixed + title_need + if st.summary { summary_w } else { 0.0 } + total(&widths(&st)) <= inner
        })
        .unwrap_or(last);
    let st = LADDER[chosen](live);
    let chosen = u8::try_from(chosen).unwrap_or(u8::MAX);
    let placed_widths = widths(&st);
    let chip_top = (header.centre().y - f32::midpoint(f.control_height, 0.0)).round();
    let mut x = width - f.header_pad_right;
    let mut controls = Vec::new();
    for (control, w) in placed_widths.iter().rev() {
        let rect = Rect::new(x - w, chip_top, x, chip_top + f.control_height);
        x = rect.x0 - f.control_gap;
        controls.push(place(content, *control, rect, &st, cx));
    }
    controls.reverse();
    let controls_left = x;

    let room = (controls_left - left).max(0.0);
    let title = cx.shape(&content.title, f.title_font, Some(room));
    let mut cursor = left + title.width;
    let subtitle = content.subtitle.as_deref().and_then(|s| {
        let rest = controls_left - cursor - f.title_gap;
        (rest > f.icon_size).then(|| {
            let t = cx.shape(s, f.summary_font, Some(rest));
            let at = cursor + f.title_gap;
            cursor = at + t.width;
            (at, t)
        })
    });
    let summary = content.summary.as_deref().filter(|_| show_summary && st.summary).and_then(|s| {
        let rest = controls_left - cursor - f.title_gap;
        (rest > f.icon_size).then(|| {
            let t = cx.shape(s, f.summary_font, Some(rest));
            (cursor + f.title_gap, t)
        })
    });
    let body = Rect::new(f.body_pad_x, f.header_height + f.body_pad_top, width - f.body_pad_x, height - f.body_pad_bottom);
    FrameLayout {
        width,
        height,
        stage: chosen,
        body,
        grip,
        icon,
        title: Some((left, title)),
        subtitle,
        summary,
        controls,
    }
}

fn hit_of(rect: Rect, min: f32, header: f32) -> Rect {
    let w = rect.width().max(min);
    let h = rect.height().max(min).min(header);
    let c = rect.centre();
    Rect::from_size(c.x - f32::midpoint(w, 0.0), (c.y - f32::midpoint(h, 0.0)).max(0.0), w, h)
}

fn place(content: &FrameContent, control: FrameControl, rect: Rect, st: &Stage, cx: &Ctx<'_>) -> Placed {
    let f = &cx.styles.frame;
    let pad = cx.space(SpaceRole::Md);
    let title = &content.title;
    let hit = hit_of(rect, f.hit_target, f.header_height);
    let mark_rect = |x: f32, size: f32| Rect::from_size(x, (rect.centre().y - f32::midpoint(size, 0.0)).round(), size, size);
    match control {
        FrameControl::View(_) => {
            let v = content.views.as_ref().expect("view switch");
            let m = Measure { cx };
            let mut x = rect.x0;
            let segs = m
                .segments(v)
                .into_iter()
                .map(|w| {
                    let r = Rect::new(x, rect.y0, x + w, rect.y1);
                    x += w;
                    r
                })
                .collect();
            Placed { control, rect, hit, look: Look::Segments(segs), name: v.label.clone() }
        }
        FrameControl::ViewMenu => {
            let v = content.views.as_ref().expect("view switch");
            let current = v.choices.get(usize::from(v.current)).cloned().unwrap_or_default();
            let text = cx.shape(&current, TypeRole::Ui, None);
            Placed { control, rect, hit, name: format!("{}: {current}", v.label), look: Look::Chip { text: Some(text), flag: None, chevron: true, mark: None } }
        }
        FrameControl::Country => {
            let c = content.country.as_ref().expect("country chip");
            let compact = st.country == Form::Compact;
            let flag = c.art.as_ref().map(|_| Rect::from_size(rect.x0 + pad, (rect.centre().y - f32::midpoint(f.chip_flag_h, 0.0)).round(), f.chip_flag_w, f.chip_flag_h));
            let text = (!compact || flag.is_none()).then(|| cx.shape(&c.label, TypeRole::Ui, None));
            Placed { control, rect, hit, name: format!("{title}: choose countries"), look: Look::Chip { text, flag, chevron: !compact, mark: None } }
        }
        FrameControl::Time => {
            let t = content.time.expect("time chip");
            let label = match st.time {
                Form::Full => t.label(),
                Form::Compact => t.short(),
                Form::Hidden => t.shortest(),
            };
            let size = match t.mark() {
                Mark::Dot => f.live_dot_size,
                Mark::Spinner => f.spinner_size,
                Mark::None => 0.0,
            };
            let mark = (size > 0.0).then(|| mark_rect(rect.x0 + pad, size));
            let text = (!label.is_empty()).then(|| cx.shape(&label, TypeRole::Ui, None));
            Placed { control, rect, hit, name: format!("{title}: time, {}", t.label()), look: Look::Chip { text, flag: None, chevron: false, mark } }
        }
        FrameControl::Menu => Placed { control, rect, hit, name: format!("Configure {title}"), look: Look::Menu },
        FrameControl::Grip | FrameControl::Icon | FrameControl::Title => Placed { control, rect, hit, name: title.clone(), look: Look::Menu },
    }
}

pub fn marks<T: Hash + Clone>(content: &FrameContent, l: &FrameLayout, hover: Option<FrameControl>, lit: bool, cx: &Ctx<'_>, out: &mut Out<T>) {
    let f = &cx.styles.frame;
    let panel = Rect::new(0.0, 0.0, l.width, l.height);
    let full = cx.tokens.glass(GlassTier::Full, GlassSurface::Panel);
    let flat = cx.tokens.glass(GlassTier::Flat, GlassSurface::Panel);
    let radius = cx.radius(f.panel_radius);
    for (i, layer) in full.shadow.iter().enumerate() {
        out.b.shadow(
            Key::of(("frame", "shadow", i)),
            panel,
            radius,
            &Shadow { dx: layer.x, dy: layer.y, blur: layer.blur, spread: layer.spread, color: layer.colour.into() },
        );
    }
    out.b.glass(
        Key::of(("frame", "glass")),
        panel,
        radius,
        &Glass {
            tint: cx.tokens.colour(f.panel_tint).into(),
            flat_tint: flat.tint.into(),
            highlight: full.highlight.into(),
            edge: full.edge.into(),
            edge_width: full.edge_width,
            source: GlassSource::Backdrop,
        },
    );
    let root = Key::of(("frame", "region"));
    out.b.node(Node::new(root, Role::Region, panel).name(content.title.clone()));
    out.set_root(root);
    let header = (0.0, f.header_height);
    let node_of = |control: FrameControl| Key::of(("hit", crate::out::Target::<T>::Frame(control)));
    if let Some(g) = l.grip {
        dots(out, Key::of(("frame", "grip")), g, true, cx.ink(cx.styles.frame.grip_mark), cx);
        out.hit_frame(FrameControl::Grip, hit_of(g, f.hit_target, f.header_height));
        out.node(Node::new(node_of(FrameControl::Grip), Role::Button, g).name(format!("Move {}", content.title)));
    }
    if let (Some(r), Some(a)) = (l.icon, &content.icon) {
        art(out, Key::of(("frame", "icon")), r, a, cx.radius(RadiusRole::Mark), cx);
        out.hit_frame(FrameControl::Icon, hit_of(r, f.hit_target, f.header_height));
        out.node(Node::new(node_of(FrameControl::Icon), Role::Image, r).name(content.title.clone()));
    }
    if let Some((x, t)) = &l.title {
        out.b.text(Key::of(("frame", "title")), Point::new(*x, baseline(header.0, header.1, t)), t, cx.ink(cx.styles.frame.title_ink));
        if t.truncated {
            let r = Rect::new(*x, 0.0, x + t.width, f.header_height);
            out.hit_frame(FrameControl::Title, r);
            out.node(Node::new(node_of(FrameControl::Title), Role::Label, r).name(content.title.clone()));
        }
    }
    if let (Some((x, t)), Some(text)) = (&l.subtitle, &content.subtitle) {
        out.b.text(Key::of(("frame", "subtitle")), Point::new(x.round(), baseline(header.0, header.1, t)), t, cx.ink(cx.styles.frame.subtitle_ink));
        out.node(Node::new(Key::of(("frame", "subtitle")), Role::Label, Rect::new(*x, 0.0, x + t.width, f.header_height)).name(text.clone()));
    }
    if let (Some((x, t)), Some(text)) = (&l.summary, &content.summary) {
        out.b.text(Key::of(("frame", "summary")), Point::new(x.round(), baseline(header.0, header.1, t)), t, cx.ink(f.summary_ink));
        out.node(Node::new(Key::of(("frame", "summary")), Role::Label, Rect::new(*x, 0.0, x + t.width, f.header_height)).name(text.clone()));
    }
    let chip_radius = cx.radius(RadiusRole::Chip);
    for p in &l.controls {
        let key = Key::of(("frame", p.control));
        let hovered = hover == Some(p.control);
        match &p.look {
            Look::Segments(segs) => {
                let v = content.views.as_ref().expect("view switch");
                out.b.rect(Key::of(("frame", "views")), p.rect, &RectStyle::fill(cx.ink(cx.styles.frame.chip_band)).radius(chip_radius));
                let group = out.node(Node::new(Key::of(("frame", "views", "group")), Role::Group, p.rect).name(v.label.clone()));
                for (i, (r, label)) in segs.iter().zip(&v.choices).enumerate() {
                    let index = u16::try_from(i).unwrap_or(u16::MAX);
                    let control = FrameControl::View(index);
                    let k = Key::of(("frame", control));
                    let selected = index == v.current;
                    if selected {
                        let inset = cx.space(SpaceRole::Hair);
                        let lifted = Rect::new(r.x0 + inset, r.y0 + inset, r.x1 - inset, r.y1 - inset);
                        out.b.rect(k.child("wash"), lifted, &RectStyle::fill(cx.ink(cx.styles.frame.chip_selected_band)).radius((chip_radius - inset).max(0.0)));
                    } else if hover == Some(control) {
                        out.b.rect(k.child("wash"), *r, &RectStyle::fill(cx.ink(cx.styles.frame.chip_hover_band)).radius(chip_radius));
                    }
                    let t = cx.shape(label, TypeRole::Ui, None);
                    let ink = if selected { cx.styles.frame.view_selected_ink } else { cx.styles.frame.view_ink };
                    out.b.text(k, Point::new((r.centre().x - f32::midpoint(t.width, 0.0)).round(), baseline(r.y0, r.height(), &t)), &t, cx.ink(ink));
                    out.hit_frame(control, hit_of(*r, f.hit_target, f.header_height));
                    out.node(Node::new(Key::of(("hit", crate::out::Target::<T>::Frame(control))), Role::Button, *r).parent(group).name(label.clone()).value(
                        if selected { "selected" } else { "" },
                        if selected { "selected" } else { "" },
                    ));
                }
                continue;
            }
            Look::Chip { text, flag, chevron, mark } => {
                let held = matches!((p.control, content.time), (FrameControl::Time, Some(TimeChip::Held { .. })));
                let plate = hovered || held || p.control != FrameControl::Time;
                if plate {
                    let fill = if hovered || held { cx.styles.frame.chip_hover_band } else { cx.styles.frame.chip_band };
                    let radius = if p.control == FrameControl::ViewMenu { cx.radius(f.view_menu_radius).min(f32::midpoint(p.rect.height(), 0.0)) } else { chip_radius };
                    out.b.rect(key, p.rect, &RectStyle::fill(cx.ink(fill)).radius(radius));
                }
                let pad = cx.space(SpaceRole::Md);
                let gap = cx.space(SpaceRole::Sm);
                let mut x = p.rect.x0 + pad;
                if let (Some(r), Some(c)) = (flag, &content.country)
                    && let Some(a) = &c.art
                {
                    art(out, key.child("flag"), *r, a, cx.radius(RadiusRole::Mark), cx);
                    x = r.x1 + gap;
                }
                if let Some(r) = mark {
                    match content.time.map(|t| t.mark()) {
                        Some(Mark::Dot) => {
                            out.pulse(Pulse { key: key.child("pulse"), low: f.pulse_low_opacity, high: 1.0, period: crate::pose::seconds(f.pulse_ms), only_playing: true });
                            out.b.rect(key.child("dot"), *r, &RectStyle::fill(cx.ink(cx.styles.frame.live_mark)).radius(r.width()));
                            out.still();
                        }
                        Some(Mark::Spinner) => {
                            let c = r.centre();
                            let outer = f32::midpoint(r.width(), 0.0);
                            out.b.sector(key.child("spinner"), c, (outer - f.spinner_stroke, outer), (0.0, PI + FRAC_PI_2), 0.0, cx.ink(cx.styles.frame.spinner_mark));
                        }
                        _ => {}
                    }
                    x = r.x1 + gap;
                }
                if let Some(t) = text {
                    let ink = match p.control {
                        FrameControl::ViewMenu => cx.styles.frame.view_menu_ink,
                        _ if held => cx.styles.frame.chip_held_ink,
                        _ => cx.styles.frame.chip_ink,
                    };
                    out.b.text(key.child("text"), Point::new(x.round(), baseline(p.rect.y0, p.rect.height(), t)), t, cx.ink(ink));
                    x += t.width + gap;
                }
                if *chevron {
                    let h = f32::midpoint(f.chevron_size, 0.0);
                    chevron_mark(out, key.child("chevron"), Rect::from_size(x, (p.rect.centre().y - f32::midpoint(h, 0.0)).round(), f.chevron_size, h), cx);
                }
            }
            Look::Menu => {
                let ink = if hovered { cx.styles.frame.menu_hover_mark } else { cx.styles.frame.menu_mark };
                if hovered {
                    out.b.rect(key.child("wash"), p.rect, &RectStyle::fill(cx.ink(cx.styles.frame.chip_hover_band)).radius(chip_radius));
                }
                if lit || hovered {
                    dots(out, key, p.rect, false, cx.ink(ink), cx);
                }
            }
        }
        out.hit_frame(p.control, p.hit);
        let mut node = Node::new(node_of(p.control), Role::Button, p.rect).name(p.name.clone());
        if let (FrameControl::Country, Some(c)) = (p.control, &content.country) {
            node = node.value(c.label.clone(), c.label.clone());
        }
        out.node(node);
    }
}

fn dots<T: Hash + Clone>(out: &mut Out<T>, key: Key, rect: Rect, grid: bool, ink: scene_marks::Color, cx: &Ctx<'_>) {
    let f = &cx.styles.frame;
    let d = f.menu_dot_size;
    let step = d + f.menu_dot_gap;
    let c = rect.centre();
    let cols: &[f32] = if grid { &[-1.0, 1.0] } else { &[-1.0, 0.0, 1.0] };
    let rows: &[f32] = if grid { &[-1.0, 0.0, 1.0] } else { &[0.0] };
    let half = f32::midpoint(d, 0.0);
    let spread = if grid { f32::midpoint(step, 0.0) } else { step };
    for (i, &cxo) in cols.iter().enumerate() {
        for (j, &cyo) in rows.iter().enumerate() {
            let x = c.x + cxo * spread - half;
            let y = c.y + cyo * step - half;
            out.b.rect(key.child((i, j)), Rect::from_size(x.round(), y.round(), d, d), &RectStyle::fill(ink).radius(d));
        }
    }
}

fn chevron_mark<T: Hash + Clone>(out: &mut Out<T>, key: Key, r: Rect, cx: &Ctx<'_>) {
    let f = &cx.styles.frame;
    let ink = cx.ink(cx.styles.frame.chevron_mark);
    let mid = r.centre();
    let (top, bottom) = (r.y0, r.y1);
    out.b.line(key, (Point::new(r.x0, top), Point::new(mid.x, bottom)), f.chevron_stroke, ink);
    out.b.line(key.child("b"), (Point::new(mid.x, bottom), Point::new(r.x1, top)), f.chevron_stroke, ink);
}
