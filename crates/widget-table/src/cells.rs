use std::sync::Arc;

use scene_marks::{Color, Point, Rect, ShapedText, Tween};
use scene_style::{RadiusRole, TypeRole};
use widget_core::ctx::{Ctx, baseline};
use widget_core::model::Paint;
use widget_core::{Art, Format, Formatted, Look, Shown, Value};

pub use crate::facts::{date_of, name_of, text_of};
use crate::facts::{self, CellFacts, Field, Figured, Item, Listed, Shape};
use crate::fit::Col;
use crate::layout::{Mark, Spoken};
use crate::model::{Kind, Mark as MarkCell, Segment, StatusMark, StockForm, TableModel, Tone};
use crate::order;

pub fn hours_per_day() -> i32 {
    game_base::calendar::HOURS_PER_DAY
}

pub fn formatted(v: &Value, format: &Format) -> Formatted {
    widget_core::fact::printed(v, format)
}

pub fn day_of(v: &Value) -> Option<String> {
    v.measured().and_then(|f| i32::try_from(f.trunc()).ok()).map(widget_core::date::format_day)
}

pub struct CellCx<'a, 'b> {
    pub model: &'a TableModel,
    pub row: usize,
    pub next: Option<(&'a TableModel, usize, usize, Option<order::Scale>)>,
    pub scale: Option<order::Scale>,
    pub column: usize,
    pub col: &'a Col,
    pub x0: f32,
    pub x1: f32,
    pub cell_x0: f32,
    pub cell_x1: f32,
    pub height: f32,
    pub indent: f32,
    pub muted: bool,
    pub strong: bool,
    pub show_date: bool,
    pub hover: bool,
    pub sorted: bool,
    pub paint: Option<Paint>,
    pub cx: &'a Ctx<'b>,
    pub marks: Vec<Mark>,
    pub areas: Vec<(crate::layout::TableTarget, Rect)>,
}

fn magnitude(kind: Kind, v: &Value) -> Option<f64> {
    let v = v.measured()?.approx_f64();
    Some(if matches!(kind, Kind::TwoWay | Kind::Shaded) { v.abs() } else { v.max(0.0) })
}

fn fraction(bar: Option<&Value>, value: Option<&Value>, kind: Kind, scale: Option<order::Scale>) -> Option<f32> {
    if let Some(b) = bar {
        return b.measured().map(|x| (x.approx_f64() as f32).clamp(0.0, 1.0));
    }
    let v = magnitude(kind, value?)?;
    let max = scale?.max?;
    Some(((v / max) as f32).clamp(0.0, 1.0))
}

fn drawn_text(f: &Formatted) -> &str {
    if f.look == Look::AtLeast { &f.exact } else { &f.drawn }
}

impl CellCx<'_, '_> {
    fn mid(&self) -> f32 {
        f32::midpoint(self.height, 0.0)
    }

    fn ink(&self, role: scene_style::ColourRole) -> Color {
        self.cx.ink(role)
    }

    fn primary(&self) -> Color {
        let st = &self.cx.styles.table;
        if self.muted { self.ink(st.secondary_ink) } else { self.ink(st.primary_ink) }
    }

    fn secondary(&self) -> Color {
        self.ink(self.cx.styles.table.secondary_ink)
    }

    fn room(&self) -> f32 {
        (self.x1 - self.x0 - self.indent).max(0.0)
    }

    fn shown(&mut self, field: Field, shown: Shown) {
        self.marks.push(Mark::Shown { field, shown });
    }

    fn text_at(&mut self, x: f32, text: ShapedText, ink: Color) -> f32 {
        let w = text.width;
        let y = baseline(0.0, self.height, &text);
        self.marks.push(Mark::Text { origin: Point::new(x.round(), y), text, ink });
        w
    }

    fn shape(&self, s: &str, role: TypeRole, max: Option<f32>) -> ShapedText {
        self.cx.shape(s, role, max)
    }

    fn figure_font(&self) -> TypeRole {
        if self.strong { TypeRole::FigureStrong } else { self.cx.styles.table.figure_font }
    }

    fn right_text(&mut self, right: f32, s: &str, role: TypeRole, ink: Color, room: f32) -> f32 {
        let t = self.cx.fit_label(s, role, room);
        let x = right - t.width;
        self.text_at(x, t, ink);
        x
    }

    fn left_text(&mut self, left: f32, s: &str, role: TypeRole, ink: Color, room: f32) -> f32 {
        let t = self.cx.fit_label(s, role, room);
        left + self.text_at(left, t, ink)
    }

    fn hatch_chip(&mut self, f: &Formatted, end: bool, left: f32, right: f32) -> f32 {
        let stub = widget_core::paint::missing_stub(Rect::new(left, 0.0, right, self.height), f, end, self.cx);
        if let Some(r) = stub.hatch {
            self.marks.push(Mark::Hatch { rect: r });
        }
        if let Some((x, words, _)) = stub.words {
            let ink = self.ink(self.cx.styles.table.missing_ink);
            self.text_at(x, words, ink);
        }
        stub.extent.x0
    }

    fn missing(&mut self, field: Field, f: &Formatted, end: bool, left: f32, right: f32) -> f32 {
        self.shown(field, facts::shown(f));
        let st = &self.cx.styles.table;
        let need = match f.look {
            Look::NotApplicable => self.shape(&f.drawn, st.figure_font, None).width,
            Look::Pending => self.cx.styles.frame.skeleton_figure_width,
            _ => self.cx.styles.missing.stub_width,
        };
        if right - left < need {
            return self.missing_in_cell(f);
        }
        match f.look {
            Look::NotApplicable => {
                let (role, ink) = (st.figure_font, self.ink(st.tertiary_ink));
                if end {
                    self.right_text(right, &f.drawn, role, ink, right - left)
                } else {
                    self.left_text(left, &f.drawn, role, ink, right - left);
                    left
                }
            }
            Look::Pending => {
                let fr = &self.cx.styles.frame;
                let w = fr.skeleton_figure_width.min((right - left).max(0.0));
                let x = if end { right - w } else { left };
                let r = Rect::from_size(x, (self.mid() - f32::midpoint(fr.skeleton_bar_height, 0.0)).round(), w, fr.skeleton_bar_height);
                self.marks.push(Mark::Fill { rect: Tween::from(r), colour: self.ink(self.cx.styles.table.skeleton_ground), radius: self.cx.radius(RadiusRole::Mark) });
                x
            }
            _ => self.hatch_chip(f, end, left, right),
        }
    }

    fn missing_in_cell(&mut self, f: &Formatted) -> f32 {
        let st = &self.cx.styles.table;
        let cell = Rect::new(self.cell_x0, 0.0, self.cell_x1, self.height);
        match f.look {
            Look::NotApplicable => {
                let dash = self.shape(&f.drawn, st.figure_font, None);
                let x = cell.centre().x - f32::midpoint(dash.width, 0.0);
                let ink = self.ink(st.tertiary_ink);
                self.text_at(x, dash, ink);
            }
            Look::Pending => {
                let h = self.cx.styles.frame.skeleton_bar_height.min(self.height);
                let r = Rect::new(cell.x0, (self.mid() - f32::midpoint(h, 0.0)).round(), cell.x1, (self.mid() + f32::midpoint(h, 0.0)).round());
                self.marks.push(Mark::Fill { rect: Tween::from(r), colour: self.ink(st.skeleton_ground), radius: self.cx.radius(RadiusRole::Mark) });
            }
            _ => self.marks.push(Mark::Hatch { rect: cell }),
        }
        cell.x0
    }

    fn partial_tab(&mut self, f: &Formatted, right: f32) {
        if !matches!(f.look, Look::Partial | Look::AtLeast) {
            return;
        }
        let st = &self.cx.styles.table;
        let r = Rect::from_size(right + st.split_gap, (self.mid() - f32::midpoint(st.partial_tab_h, 0.0)).round(), st.partial_tab_w, st.partial_tab_h);
        self.marks.push(Mark::Hatch { rect: r });
    }

    fn figure_in(&mut self, field: Field, f: &Formatted, right: f32, room: f32, role: TypeRole, ink: Color) -> f32 {
        self.shown(field, facts::shown(f));
        let x = self.right_text(right, drawn_text(f), role, ink, room);
        let x = if f.look == Look::AtLeast {
            let lead = self.shape("\u{2265} ", role, None);
            let lw = lead.width;
            let lead_ink = self.ink(self.cx.styles.table.tertiary_ink);
            self.text_at(x - lw, lead, lead_ink);
            x - lw
        } else {
            x
        };
        self.partial_tab(f, right);
        x
    }

    fn operand(&mut self, field: Field, f: &Formatted, right: f32, room: f32, ink: Color) -> f32 {
        if f.look.is_missing() {
            return self.missing(field, f, true, right - room, right);
        }
        let role = self.figure_font();
        self.figure_in(field, f, right, room, role, ink)
    }

    fn tone(&self, tone: Tone) -> Color {
        let st = &self.cx.styles.table;
        match tone {
            Tone::Plain => self.primary(),
            Tone::Secondary => self.ink(st.secondary_ink),
            Tone::Muted | Tone::Grey => self.ink(st.tertiary_ink),
            Tone::Accent => self.ink(st.accent_ink),
            Tone::Positive => self.ink(st.positive_ink),
            Tone::Negative => self.ink(st.negative_ink),
            Tone::Warning => self.ink(st.warning_ink),
        }
    }

    fn fill_tone(&self, tone: Tone) -> Color {
        let st = &self.cx.styles.table;
        match tone {
            Tone::Negative => self.ink(st.negative_mark),
            Tone::Grey | Tone::Muted => self.ink(st.tertiary_mark),
            Tone::Positive => self.ink(st.positive_mark),
            _ => self.ink(st.accent_mark),
        }
    }

    fn art(&mut self, x: f32, w: f32, h: f32, art: &Art, field: Field, unshown: &[(Field, Arc<str>)]) -> f32 {
        let r = Rect::from_size(x.round(), (self.mid() - f32::midpoint(h, 0.0)).round(), w, h);
        let radius = self.cx.radius(RadiusRole::Mark).min(f32::midpoint(h, 0.0));
        self.marks.push(Mark::Art { rect: r, art: art.clone(), radius });
        if unshown.iter().any(|(f, _)| *f == field) {
            self.shown(field, Shown::Missing);
        }
        w
    }

    fn track(&mut self, left: f32, width: f32, from: f32, to: f32, colour: Color) {
        let st = &self.cx.styles.table;
        let h = st.track_height;
        let y = (self.mid() - f32::midpoint(h, 0.0)).round();
        let radius = f32::midpoint(h, 0.0);
        self.marks.push(Mark::Fill { rect: Tween::from(Rect::from_size(left, y, width, h)), colour: self.ink(st.track_ground), radius });
        let r = |f: f32| Rect::from_size(left, y, width * f, h);
        self.marks.push(Mark::Fill { rect: Tween::new(r(from), r(to)), colour, radius });
    }

    fn split(&mut self, left: f32, width: f32, y: f32, h: f32, segments: &[Segment]) {
        let gap = self.cx.styles.table.split_gap;
        let mut x = left;
        let n = segments.len();
        for (k, s) in segments.iter().enumerate() {
            let share = (s.share.approx_f64() as f32).clamp(0.0, 1.0);
            let w = (width * share - if k + 1 < n { gap } else { 0.0 }).max(0.0);
            let r = Rect::from_size(x, y, w, h);
            if s.hatched {
                self.marks.push(Mark::Hatch { rect: r });
            } else {
                self.marks.push(Mark::Fill { rect: Tween::from(r), colour: s.paint.resolve(self.cx.tokens), radius: 0.0 });
            }
            x += width * share;
        }
    }

    fn later(&self, now: f32, explicit: bool) -> f32 {
        let Some((nm, nr, nc, scale)) = self.next else { return now };
        let next = facts::compose(nm, nr, nc, None);
        let Shape::Figure(nf) = &next.shape else { return now };
        let complete = |s: Option<order::Scale>| s.is_some_and(|s| s.complete);
        if !(explicit && nf.bar.is_some()) && !(complete(self.scale) && complete(scale)) {
            return now;
        }
        fraction(nf.bar, nf.value.value(), nm.look(nc).kind, scale).unwrap_or(now)
    }
}

fn spoken(cc: &CellCx<'_, '_>, printed: String, facts: &CellFacts<'_>) -> Spoken {
    let label = cc.model.columns()[cc.column].label.to_string();
    Spoken { column: cc.column, rect: Rect::default(), label, printed, spoken: facts.speech() }
}

pub struct Placed {
    pub spoken: Option<Spoken>,
    pub art: Vec<(Field, Arc<str>)>,
}

pub fn place(cc: &mut CellCx<'_, '_>) -> Placed {
    let cx = cc.cx;
    let unseen = move |a: &Art| widget_core::art::unshown(a, cx);
    let facts = facts::compose(cc.model, cc.row, cc.column, Some(&unseen));
    let printed = match &facts.shape {
        Shape::Blank => String::new(),
        Shape::Figure(f) => figure(cc, &facts, f),
        Shape::Text { value, note, who, status } => text(cc, &facts, value, note.as_ref(), *who, *status),
        Shape::List(l) => list(cc, &facts, l),
        Shape::Absent(i) => {
            let (left, right) = (cc.x0 + cc.indent, cc.x1);
            cc.missing(i.field, i.text(), false, left, right);
            i.text().drawn.clone()
        }
        Shape::Date(i, hour) => date(cc, i, hour),
        Shape::WinRate { won, lost, rate } => win_rate(cc, won, lost, rate),
        Shape::Stock { form, operands, ai, share, .. } => stock(cc, *form, operands, *ai, *share),
        Shape::Pair { a, b, heads, split } => pair(cc, a, b, *heads, split),
        Shape::Action(i) => action(cc, i),
        Shape::Mark(m) => mark(cc, m),
    };
    let spoken = spoken(cc, printed, &facts);
    Placed { spoken: Some(spoken), art: facts.art }
}

fn figure(cc: &mut CellCx<'_, '_>, facts: &CellFacts<'_>, f: &Figured<'_>) -> String {
    let st = &cc.cx.styles.table;
    let kind = facts.kind;
    let (left, right) = (cc.x0 + cc.indent, cc.x1);
    let room = cc.room();
    let v = f.value.text();
    let mut right_edge = right;
    let mut tail = String::new();
    if let Some(of) = &f.of {
        let o = of.text();
        let x = if o.look.is_missing() { cc.missing(Field::Of, o, true, left, right_edge) } else {
            let (role, ink) = (cc.figure_font(), cc.secondary());
            cc.figure_in(Field::Of, o, right_edge, room, role, ink)
        };
        let slash = cc.shape(" / ", cc.figure_font(), None);
        right_edge = x - slash.width;
        let ink = cc.secondary();
        cc.text_at(right_edge, slash, ink);
        tail = format!(" / {}{}", if o.look == Look::AtLeast { "\u{2265} " } else { "" }, drawn_text(o));
    }
    if let Some(note) = &f.note {
        let ink = cc.secondary();
        let t = cc.shape(&format!(" {}", note.text().drawn), st.note_font, None);
        if t.width + st.bar_gap < room {
            right_edge -= t.width;
            cc.text_at(right_edge, t, ink);
            cc.shown(Field::Note, Shown::Exact);
            tail = format!(" {}{tail}", note.text().drawn);
        }
    }
    let measured = f.value.value().and_then(Value::measured);
    let now = fraction(f.bar, f.value.value(), kind, cc.scale);
    match kind {
        Kind::Track | Kind::Share => {
            let show_track = kind == Kind::Track || (cc.sorted && room >= st.share_figure_slot + st.share_track_width + st.bar_gap);
            if show_track && let Some(n) = now {
                let colour = match kind {
                    Kind::Share => f.paint.map_or(cc.ink(st.measure_mark), |p| p.resolve(cc.cx.tokens)),
                    _ if f.alert => cc.ink(st.negative_mark),
                    _ => cc.fill_tone(cc.model.look(cc.column).tone),
                };
                let tw = if kind == Kind::Share { st.share_track_width } else { st.track_width.min((room - st.bar_gap).max(0.0)) };
                let later = cc.later(n, f.bar.is_some());
                cc.track(left, tw, n, later, colour);
            }
        }
        Kind::TwoWay => {
            let zero = measured.is_some_and(widget_core::Fixed::is_zero);
            if room >= st.two_way_slot + st.bar_gap
                && let Some(m) = measured
                && let Some(n) = now.or(zero.then_some(0.0))
            {
                let f_now = n * if m.is_negative() { -1.0 } else { 1.0 };
                let half = f32::midpoint(st.two_way_slot, 0.0);
                let centre = left + half;
                let h = st.two_way_bar_height;
                let y = (cc.mid() - f32::midpoint(h, 0.0)).round();
                cc.marks.push(Mark::Rule { rect: Rect::new(centre, y, centre + cc.cx.hairline(), y + h), role: st.axis_rule });
                let r = |f: f32| if f >= 0.0 { Rect::new(centre, y, centre + half * f, y + h) } else { Rect::new(centre + half * f, y, centre, y + h) };
                let colour = if f_now == 0.0 { cc.ink(st.track_ground) } else { cc.ink(st.tertiary_mark) };
                cc.marks.push(Mark::Fill { rect: Tween::from(r(f_now)), colour, radius: cc.cx.radius(RadiusRole::Mark) });
            }
        }
        Kind::Shaded => {
            if let Some(fr) = now.filter(|x| *x > 0.0) {
                let alpha = st.shaded_min_opacity + st.shaded_span_opacity * fr;
                let positive = measured.is_some_and(|m| !m.is_negative());
                let colour = if positive { cc.ink(st.accent_mark) } else { cc.ink(st.negative_mark) };
                let h = st.shaded_height.min(cc.height);
                let r = Rect::new(cc.cell_x0 + f32::midpoint(st.cell_pad_x, 0.0), (cc.mid() - f32::midpoint(h, 0.0)).round(), cc.cell_x1 - f32::midpoint(st.cell_pad_x, 0.0), (cc.mid() + f32::midpoint(h, 0.0)).round());
                cc.marks.push(Mark::Fill { rect: Tween::from(r), colour: colour.with_alpha(alpha), radius: cc.cx.radius(RadiusRole::Mark) });
            }
        }
        Kind::Skill => {
            if let Some(icon) = f.art {
                let s = st.icon_size;
                cc.art(left, s, s, icon, Field::Art(0), &facts.art);
            }
        }
        _ => {}
    }
    if !f.split.is_empty() && kind == Kind::Figure && room > st.track_width + st.bar_gap {
        let y = (cc.mid() - f32::midpoint(st.track_height, 0.0)).round();
        cc.split(left, st.track_width, y, st.track_height, f.split);
    }
    let mut head = String::new();
    if let Some(prefix) = &f.prefix {
        let ink = cc.secondary();
        let p = prefix.text().drawn.clone();
        cc.left_text(left, &p, st.note_font, ink, room);
        cc.shown(Field::Prefix, Shown::Exact);
        head = format!("{p} ");
    }
    if cc.col.bars
        && !cc.strong
        && measured.is_some_and(|m| !m.is_zero())
        && let Some(n) = now
    {
        let behind = st.behind_bar_height.get(cc.model.spec().density);
        if behind <= cc.height {
            let later = cc.later(n, f.bar.is_some());
            let y = (cc.mid() - f32::midpoint(behind, 0.0)).round();
            let colour = if cc.sorted {
                f.paint.or(cc.paint).map_or(cc.ink(st.behind_bar_band), |p| p.resolve(cc.cx.tokens)).with_alpha(st.behind_bar_opacity)
            } else {
                cc.ink(st.track_ground)
            };
            let anchor = right + f32::midpoint(st.cell_pad_x, 0.0);
            let span = st.behind_bar_max_width.min((anchor - cc.cell_x0).max(0.0));
            let r = |f: f32| Rect::new(anchor - span * f, y, anchor, y + behind);
            cc.marks.push(Mark::Fill { rect: Tween::new(r(n), r(later)), colour, radius: cc.cx.radius(st.behind_bar_radius) });
        }
    }
    let value = if v.look.is_missing() {
        cc.missing(Field::Value, v, cc.col.end, left, right_edge);
        v.drawn.clone()
    } else {
        let ink = if v.look == Look::Zero && kind == Kind::Shaded { cc.ink(st.tertiary_ink) } else { cc.primary() };
        let role = cc.figure_font();
        cc.figure_in(Field::Value, v, right_edge, room, role, ink);
        format!("{}{}", if v.look == Look::AtLeast { "\u{2265} " } else { "" }, drawn_text(v))
    };
    format!("{head}{value}{tail}")
}

fn text(cc: &mut CellCx<'_, '_>, facts: &CellFacts<'_>, value: &Item<'_>, note: Option<&Item<'_>>, who: Option<&crate::model::Who>, status: Option<&crate::model::Status>) -> String {
    let st = &cc.cx.styles.table;
    let (left, right) = (cc.x0 + cc.indent, cc.x1);
    let f = value.text();
    let mut x = left;
    if let Some(w) = who {
        if let Some(a) = &w.art {
            x += cc.art(x, st.flag_w, st.flag_h, a, Field::Art(0), &facts.art) + st.flag_gap;
        } else if facts.kind == Kind::Who && w.paint.is_some() {
            let s = st.status_dot;
            let colour = w.paint.map_or(cc.ink(st.measure_mark), |p| p.resolve(cc.cx.tokens));
            cc.marks.push(Mark::Fill { rect: Tween::from(Rect::from_size(x, (cc.mid() - f32::midpoint(s, 0.0)).round(), s, s)), colour, radius: f32::midpoint(s, 0.0) });
            x += s + st.flag_gap;
        }
    }
    if f.look.is_missing() && who.is_none() {
        cc.missing(Field::Value, f, false, left, right);
        return f.drawn.clone();
    }
    if let Some(s) = status {
        let colour = cc.fill_tone(s.tone);
        let d = st.status_dot;
        let r = Rect::from_size(x, (cc.mid() - f32::midpoint(d, 0.0)).round(), d, d);
        match s.mark {
            StatusMark::Dot | StatusMark::Fill => cc.marks.push(Mark::Fill { rect: Tween::from(r), colour, radius: f32::midpoint(d, 0.0) }),
            StatusMark::Outline => cc.marks.push(Mark::Ring { rect: r, colour, width: cc.cx.hairline() + cc.cx.hairline(), radius: f32::midpoint(d, 0.0) }),
        }
        x += d + st.status_gap;
    }
    let ink = match (who, status) {
        (Some(_), _) if f.look.is_missing() => cc.secondary(),
        (None, None) => match cc.model.look(cc.column).tone {
            Tone::Plain => cc.primary(),
            other => cc.tone(other),
        },
        _ => cc.primary(),
    };
    let role = if cc.strong && status.is_none() { TypeRole::BodyStrong } else { st.name_font };
    cc.shown(Field::Value, facts::shown(f));
    let tag = (who.is_some() && cc.col.country_who && !f.look.is_missing())
        .then(|| cc.model.rows.info(cc.row).country.as_ref().map(|t| t.as_str()))
        .flatten();
    let end = if tag.is_some() {
        let t = cc.cx.fit_group_label(&f.drawn, tag, cc.col.use_tags, role, (right - x).max(0.0));
        x + cc.text_at(x, t, ink)
    } else {
        cc.left_text(x, &f.drawn, role, ink, right - x)
    };
    cc.partial_tab(f, end);
    let mut printed = f.drawn.clone();
    if let Some(n) = note {
        let ink = cc.secondary();
        let s = if who.is_some() { format!(" \u{b7} {}", n.text().drawn) } else { format!(" {}", n.text().drawn) };
        let tab = if matches!(f.look, Look::Partial | Look::AtLeast) { st.split_gap + st.partial_tab_w } else { 0.0 };
        cc.left_text(end + tab, &s, st.note_font, ink, right - end - tab);
        cc.shown(Field::Note, Shown::Exact);
        printed.push_str(&s);
    }
    printed
}

fn list(cc: &mut CellCx<'_, '_>, facts: &CellFacts<'_>, l: &Listed<'_>) -> String {
    let st = &cc.cx.styles.table;
    let (left, right) = (cc.x0 + cc.indent, cc.x1);
    let whole = l.list.text();
    if l.items.is_empty() {
        let ink = cc.ink(st.tertiary_ink);
        cc.shown(Field::Value, facts::shown(whole));
        let end = cc.left_text(left, &whole.drawn, st.figure_font, ink, right - left);
        cc.partial_tab(whole, end);
        return facts::NONE.to_owned();
    }
    let mut x = left;
    let mut drawn = Vec::new();
    if l.icons {
        for (k, (i, a)) in l.items.iter().zip(&l.arts).enumerate() {
            let Some(a) = a else { continue };
            if x + st.icon_size > right {
                continue;
            }
            x += cc.art(x, st.icon_size, st.icon_size, a, Field::Art(k as u32), &facts.art);
            cc.shown(i.field, i.shown());
            if let Some(c) = i.count() {
                let ink = cc.secondary();
                x = cc.left_text(x, &format!("\u{d7}{c}"), TypeRole::Micro, ink, right - x);
            }
            x += st.icon_gap;
            drawn.push(i.text().exact.clone());
        }
    } else {
        let step = st.flag_w + st.flags_gap;
        let n = l.items.len();
        let fits = |k: usize| k as f32 * step - st.flags_gap <= right - left;
        let cx = cc.cx;
        let more = |k: usize| cx.shape(&format!("+{}", n - k), st.note_font, None).width + st.flags_gap;
        let mut shown = n;
        while shown > 0 && !(fits(shown) && (shown == n || shown as f32 * step + more(shown) <= right - left)) {
            shown -= 1;
        }
        for (k, (i, a)) in l.items.iter().zip(&l.arts).enumerate().take(shown) {
            let art = a.cloned().unwrap_or_else(|| Art::new("", i.text().drawn.chars().next().map(String::from).unwrap_or_default()));
            cc.art(x, st.flag_w, st.flag_h, &art, Field::Art(k as u32), &facts.art);
            cc.shown(i.field, i.shown());
            x += step;
            drawn.push(i.text().exact.clone());
        }
        if shown < n {
            let label = format!("+{}", n - shown);
            let ink = cc.secondary();
            cc.left_text(x, &label, st.note_font, ink, (right - x).max(0.0));
            x += more(shown);
            drawn.push(label);
        }
    }
    cc.shown(Field::Value, facts::shown(whole));
    cc.partial_tab(whole, (x - st.split_gap - st.partial_tab_w).max(left));
    drawn.join(", ")
}

fn date(cc: &mut CellCx<'_, '_>, i: &Item<'_>, hour: &Value) -> String {
    let st = &cc.cx.styles.table;
    let (left, right) = (cc.x0 + cc.indent, cc.x1);
    let f = i.text();
    if f.look.is_missing() {
        cc.missing(Field::Value, f, cc.col.end, left, right);
        return f.drawn.clone();
    }
    let day = day_of(hour).unwrap_or_else(|| f.drawn.clone());
    let lead = if f.look == Look::AtLeast { "\u{2265} " } else { "" };
    if cc.show_date {
        let ink = cc.secondary();
        let end = cc.left_text(left, &format!("{lead}{day}"), st.figure_font, ink, right - left);
        cc.shown(Field::Value, facts::shown(f));
        cc.partial_tab(f, end);
    }
    format!("{lead}{day}")
}

fn win_rate(cc: &mut CellCx<'_, '_>, won: &Item<'_>, lost: &Item<'_>, rate: &Item<'_>) -> String {
    let st = &cc.cx.styles.table;
    let (left, right) = (cc.x0 + cc.indent, cc.x1);
    let (fw, fl) = (won.text(), lost.text());
    if fw.look.is_missing() || fl.look.is_missing() {
        let (field, f) = if fw.look.is_missing() { (Field::Won, fw) } else { (Field::Lost, fl) };
        cc.missing(field, f, true, left, right);
        return f.drawn.clone();
    }
    let lead = |f: &Formatted| if f.look == Look::AtLeast { "\u{2265} " } else { "" };
    let text = format!("{}{}\u{2013}{}{}", lead(fw), drawn_text(fw), lead(fl), drawn_text(fl));
    let role = cc.figure_font();
    let ink = cc.primary();
    let tx = cc.right_text(right, &text, role, ink, cc.room());
    cc.shown(Field::Won, facts::shown(fw));
    cc.shown(Field::Lost, facts::shown(fl));
    if !facts::exact(fw) {
        cc.partial_tab(fw, right);
    } else {
        cc.partial_tab(fl, right);
    }
    let tw = (tx - left - st.bar_gap).min(st.track_width);
    if tw > 0.0 {
        let y = (cc.mid() - f32::midpoint(st.track_height, 0.0)).round();
        cc.shown(Field::Rate, rate.shown());
        match rate.fraction() {
            Some(share) => {
                let share = share as f32;
                let won_r = Rect::from_size(left, y, tw * share, st.track_height);
                let lost_r = Rect::new(left + tw * share, y, left + tw, y + st.track_height);
                cc.marks.push(Mark::Fill { rect: Tween::from(won_r), colour: cc.ink(st.positive_mark), radius: 0.0 });
                cc.marks.push(Mark::Fill { rect: Tween::from(lost_r), colour: cc.ink(st.negative_mark), radius: 0.0 });
            }
            None => cc.marks.push(Mark::Rule { rect: Rect::from_size(left, y, tw, st.track_height), role: st.track_ground }),
        }
    }
    text
}

fn stock(cc: &mut CellCx<'_, '_>, form: StockForm, operands: &[Item<'_>], ai: bool, share: Option<widget_core::Fixed>) -> String {
    let st = &cc.cx.styles.table;
    let (left, right) = (cc.x0 + cc.indent, cc.x1);
    let short = |i: &Item<'_>| i.field == Field::Balance && i.value().and_then(Value::measured).is_some_and(|m| m.is_negative());
    match form {
        StockForm::Net => {
            let Some(b) = operands.first() else { return String::new() };
            let f = b.text();
            if f.look.is_missing() {
                cc.missing(b.field, f, true, left, right);
                return f.drawn.clone();
            }
            if !ai && let Some(share) = share {
                let half = f32::midpoint(right - left, 0.0);
                let centre = left + half;
                let fr = (share.approx_f64() as f32).clamp(-1.0, 1.0);
                let h = st.two_way_bar_height;
                let y = (cc.mid() - f32::midpoint(h, 0.0)).round();
                let r = if fr >= 0.0 { Rect::new(centre, y, centre + half * fr, y + h) } else { Rect::new(centre + half * fr, y, centre, y + h) };
                let colour = if fr < 0.0 { cc.ink(st.negative_mark) } else { cc.ink(st.accent_mark) };
                cc.marks.push(Mark::Rule { rect: Rect::new(centre, y, centre + cc.cx.hairline(), y + h), role: st.axis_rule });
                cc.marks.push(Mark::Fill { rect: Tween::from(r), colour, radius: cc.cx.radius(RadiusRole::Mark) });
                cc.shown(b.field, b.shown());
                if !facts::exact(f) {
                    cc.partial_tab(f, right - st.split_gap - st.partial_tab_w);
                }
            }
            String::new()
        }
        StockForm::Sum => {
            let slot = ((right - left) / facts::SUM.len() as f32).floor();
            let mut printed = Vec::new();
            for (k, o) in operands.iter().enumerate() {
                let r = left + slot * (k as f32 + 1.0) - st.operator_slot;
                let ink = if short(o) { cc.ink(st.negative_ink) } else { cc.primary() };
                cc.operand(o.field, o.text(), r, slot - st.operator_slot, ink);
                printed.push(drawn_text(o.text()).to_owned());
                let op = match k {
                    0 => Some("\u{2212}"),
                    1 => Some("="),
                    _ => None,
                };
                if let Some(op) = op
                    && !ai
                {
                    let ink = cc.secondary();
                    let t = cc.shape(op, st.figure_font, None);
                    let ox = r + f32::midpoint(st.operator_slot, -t.width);
                    cc.text_at(ox, t, ink);
                }
            }
            match printed.as_slice() {
                [p, n, b] => format!("{p} \u{2212} {n} = {b}"),
                other => other.join(" "),
            }
        }
        StockForm::Balance => {
            let Some(o) = operands.first() else { return String::new() };
            let f = o.text();
            if f.look.is_missing() {
                cc.missing(o.field, f, true, left, right);
                return f.drawn.clone();
            }
            let words = if ai { format!("{} produced a day", drawn_text(f)) } else { format!("{} a day", drawn_text(f)) };
            let ink = if short(o) { cc.ink(st.negative_ink) } else { cc.primary() };
            let shown = Formatted { drawn: words.clone(), exact: words.clone(), ..f.clone() };
            cc.figure_in(o.field, &shown, right, right - left, TypeRole::FigureStrong, ink);
            words
        }
    }
}

fn pair(cc: &mut CellCx<'_, '_>, a: &Item<'_>, b: &Item<'_>, (la, lb): (&str, &str), split: &[Segment]) -> String {
    let st = &cc.cx.styles.table;
    let (left, right) = (cc.x0 + cc.indent, cc.x1);
    let mid = f32::midpoint(left, right);
    let gap = f32::midpoint(st.bar_gap, 0.0);
    for (i, l, r) in [(a, left, mid - gap), (b, mid + gap, right)] {
        let ink = cc.primary();
        cc.operand(i.field, i.text(), r, r - l, ink);
    }
    if !split.is_empty() {
        let y = (cc.height - st.pair_bar_gap - st.pair_bar_height).round();
        cc.split(left, right - left, y, st.pair_bar_height, split);
    }
    let shown = |i: &Item<'_>| format!("{}{}", if i.text().look == Look::AtLeast { "\u{2265} " } else { "" }, drawn_text(i.text()));
    format!("{la} {}, {lb} {}", shown(a), shown(b))
}

fn action(cc: &mut CellCx<'_, '_>, i: &Item<'_>) -> String {
    let st = &cc.cx.styles.table;
    let (left, right) = (cc.x0 + cc.indent, cc.x1);
    let label = i.text().drawn.clone();
    let t = cc.shape(&label, TypeRole::Label, None);
    let w = (t.width + st.action_pad_x + st.action_pad_x).min((right - left).max(0.0));
    let h = st.action_height.min(cc.height);
    let r = Rect::from_size(right - w, (cc.mid() - f32::midpoint(h, 0.0)).round(), w, h);
    let fill = if cc.hover { st.control_hover_band } else { st.control_band };
    cc.marks.push(Mark::Fill { rect: Tween::from(r), colour: cc.ink(fill), radius: cc.cx.radius(RadiusRole::Control) });
    let ink = cc.ink(st.action_ink);
    let tx = r.centre().x - f32::midpoint(t.width, 0.0);
    cc.text_at(tx, t, ink);
    label
}

fn mark(cc: &mut CellCx<'_, '_>, m: &MarkCell) -> String {
    let st = &cc.cx.styles.table;
    let s = st.mark_art.min(cc.height);
    let x = f32::midpoint(cc.cell_x0, cc.cell_x1) - f32::midpoint(s, 0.0);
    let (art, tile) = (facts::mark_art(m), matches!(m, MarkCell::Tile(_)));
    if tile {
        let r = Rect::from_size(x.round(), (cc.mid() - f32::midpoint(s, 0.0)).round(), s, s);
        cc.marks.push(Mark::Fill { rect: Tween::from(r), colour: cc.ink(st.control_band), radius: cc.cx.radius(RadiusRole::Control) });
    }
    let inner = if tile { st.glyph_size.min(s) } else { s };
    let ix = f32::midpoint(cc.cell_x0, cc.cell_x1) - f32::midpoint(inner, 0.0);
    cc.art(ix, inner, inner, &art, Field::Art(0), &[]);
    String::new()
}

pub fn row_paint(model: &TableModel, row: usize) -> Option<Paint> {
    (1..model.columns().len()).find_map(|c| match model.rows().cell(row, c) {
        crate::model::TableCell::Who(w) => w.paint,
        _ => None,
    })
}
