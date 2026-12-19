use widget_core::Resolve;
use std::sync::Arc;

use scene_marks::{Color, Point, Rect, ShapedText, Tween};
use scene_style::{RadiusRole, TypeRole};
use widget_core::ctx::{Ctx, baseline};
use widget_core::{Art, Format, Formatted, Look, Shown, Value};

pub use crate::facts::{date_of, name_of, text_of};
use crate::facts::{self, CellFacts, Field, Figured, Item, Listed, Shape};
use crate::fit::Col;
use crate::layout::{Mark, Spoken};
use crate::model::{Band, BandPart, Kind, Mark as MarkCell, Segment, StatusMark, TableModel, Tone};
use crate::order;

pub(crate) const ARROW: &str = "\u{2192}";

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
    pub series: &'a widget_core::series::Dealt<widget_core::model::RowKey>,
    pub row: usize,
    pub next: Option<(&'a TableModel, usize, usize, Option<order::Scale>)>,
    pub scale: Option<order::Scale>,
    pub column: usize,
    pub col: &'a Col,
    pub x0: f32,
    pub x1: f32,
    pub cell_x0: f32,
    pub cell_x1: f32,
    pub top: f32,
    pub height: f32,
    pub indent: f32,
    pub muted: bool,
    pub strong: bool,
    pub new_day: bool,
    pub hover: bool,
    pub sorted: bool,
    pub density: scene_style::Density,
    pub cx: &'a Ctx<'b>,
    pub marks: Vec<Mark>,
    pub areas: Vec<(crate::layout::TableTarget, Rect)>,
    pub partial: bool,
    pub sub_whole: bool,
    pub drawn_value: Option<String>,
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

fn progress_fill(bar: Option<&Value>, value: Option<&Value>) -> Option<f32> {
    match bar {
        Some(bar) => bar.measured().map(|x| (x.approx_f64() as f32).clamp(0.0, 1.0)),
        None => value?.measured().map(|points| ((points.approx_f64() / widget_core::format::PERCENT_POINTS) as f32).clamp(0.0, 1.0)),
    }
}

impl CellCx<'_, '_> {
    fn mid(&self) -> f32 {
        self.top + f32::midpoint(self.height, 0.0)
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
        let y = baseline(self.top, self.height, &text);
        self.marks.push(Mark::Text { origin: Point::new(x.round(), y), text, ink });
        w
    }

    fn shape(&self, s: &str, role: TypeRole, max: Option<f32>) -> ShapedText {
        self.cx.shape(s, role, max)
    }

    fn figure_font(&self) -> TypeRole {
        if self.strong || self.sorted { TypeRole::FigureStrong } else { self.cx.styles.table.figure_font }
    }

    fn whole_figure(&mut self, right: f32, f: &Formatted, value: Option<&Value>, role: TypeRole, ink: Color, room: f32) -> f32 {
        let style = self.cx.ty(role);
        let format = &self.model.columns()[self.column].format;
        let column = crate::fit::drawn(self.model, (self.row, self.column), f, value, &self.col.form);
        let shown = if self.cx.text.width(&column, &style) <= room {
            column
        } else {
            let forms = value.and_then(Value::measured).map(|v| widget_core::format::shorter_forms(v, format)).unwrap_or_default();
            forms.iter().find(|form| self.cx.text.width(form, &style) <= room).or(forms.last()).cloned().unwrap_or(column)
        };
        self.partial |= !widget_core::format::same_figure(&shown, &f.unabbreviated) && !widget_core::format::same_figure(&shown, &f.exact);
        self.drawn_value = Some(shown.clone());
        let t = self.shape(&shown, role, None);
        // A skill and its icon share one starting position down the column.
        let width = if self.model.look(self.column).kind == Kind::Skill { self.col.slot.min(room).max(t.width) } else { t.width };
        let x = right - width;
        self.text_at(x, t, ink);
        x
    }

    fn fits(&mut self, s: &str, role: TypeRole, room: f32) -> Option<ShapedText> {
        self.partial |= self.cx.text.width(s, &self.cx.ty(role)) > room;
        self.cx.fit_words(s, role, room)
    }

    fn right_text(&mut self, right: f32, s: &str, role: TypeRole, ink: Color, room: f32) -> f32 {
        let Some(t) = self.fits(s, role, room) else { return right };
        let x = right - t.width;
        self.text_at(x, t, ink);
        x
    }

    fn left_text(&mut self, left: f32, s: &str, role: TypeRole, ink: Color, room: f32) -> f32 {
        let Some(t) = self.fits(s, role, room) else { return left };
        left + self.text_at(left, t, ink)
    }

    fn missing(&mut self, field: Field, f: &Formatted, end: bool, left: f32, right: f32) -> f32 {
        self.shown(field, facts::shown(f));
        let st = &self.cx.styles.table;
        let need = match f.look {
            Look::Pending => self.cx.styles.frame.skeleton_figure_width,
            _ => self.shape(&f.drawn, st.figure_font, None).width,
        };
        if right - left < need {
            let beside = end && right < self.x1;
            if f.look == Look::Pending || !beside {
                return self.missing_in_cell(f);
            }
            let ink = self.ink(st.tertiary_ink);
            return self.right_text(right, &f.drawn, st.figure_font, ink, (right - self.cell_x0).max(0.0));
        }
        if f.look == Look::Pending {
            let fr = &self.cx.styles.frame;
            let w = fr.skeleton_figure_width.min((right - left).max(0.0));
            let x = if end { right - w } else { left };
            let r = Rect::from_size(x, (self.mid() - f32::midpoint(fr.skeleton_bar_height, 0.0)).round(), w, fr.skeleton_bar_height);
            self.marks.push(Mark::Fill { rect: Tween::from(r), colour: self.ink(st.skeleton_ground), radius: self.cx.radius(RadiusRole::Mark), is_bar: false });
            return x;
        }
        let (role, ink) = (st.figure_font, self.ink(st.tertiary_ink));
        if end {
            self.right_text(right, &f.drawn, role, ink, right - left)
        } else {
            self.left_text(left, &f.drawn, role, ink, right - left);
            left
        }
    }

    fn missing_in_cell(&mut self, f: &Formatted) -> f32 {
        let st = &self.cx.styles.table;
        let cell = Rect::new(self.cell_x0, self.top, self.cell_x1, self.top + self.height);
        if f.look == Look::Pending {
            let h = self.cx.styles.frame.skeleton_bar_height.min(self.height);
            let r = Rect::new(cell.x0, (self.mid() - f32::midpoint(h, 0.0)).round(), cell.x1, (self.mid() + f32::midpoint(h, 0.0)).round());
            self.marks.push(Mark::Fill { rect: Tween::from(r), colour: self.ink(st.skeleton_ground), radius: self.cx.radius(RadiusRole::Mark), is_bar: false });
        } else if let Some(said) = self.fits(&f.drawn, st.figure_font, cell.width()) {
            let x = cell.centre().x - f32::midpoint(said.width, 0.0);
            let ink = self.ink(st.tertiary_ink);
            self.text_at(x, said, ink);
        }
        cell.x0
    }

    fn figure_in(&mut self, field: Field, f: &Formatted, right: f32, room: f32, role: TypeRole, ink: Color) -> f32 {
        self.shown(field, facts::shown(f));
        self.right_text(right, &f.drawn, role, ink, room)
    }

    fn value_in(&mut self, field: Field, f: &Formatted, value: Option<&Value>, right: f32, room: f32, role: TypeRole, ink: Color) -> f32 {
        self.shown(field, facts::shown(f));
        self.whole_figure(right, f, value, role, ink, room)
    }

    fn operand(&mut self, field: Field, f: &Formatted, value: Option<&Value>, right: f32, room: f32, ink: Color) -> f32 {
        if f.look.is_missing() {
            return self.missing(field, f, true, right - room, right);
        }
        let role = self.figure_font();
        self.value_in(field, f, value, right, room, role, ink)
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
            Tone::Warning => self.ink(st.warning_mark),
            _ => self.ink(st.accent_mark),
        }
    }

    fn paint(&self, paint: Option<widget_core::model::Paint>) -> Option<widget_core::model::Paint> {
        match paint {
            Some(p) => self.series.paint(self.model.rows.key(self.row), p),
            other => other,
        }
    }

    fn art(&mut self, x: f32, w: f32, h: f32, art: &Art, field: Field, unshown: &[(Field, Arc<str>)]) -> f32 {
        self.art_beside(x, (w, h), art, field, unshown, false)
    }

    fn art_beside(&mut self, x: f32, (w, h): (f32, f32), art: &Art, field: Field, unshown: &[(Field, Arc<str>)], alone: bool) -> f32 {
        let r = Rect::from_size(x.round(), (self.mid() - f32::midpoint(h, 0.0)).round(), w, h);
        let radius = self.cx.radius(RadiusRole::Mark).min(f32::midpoint(h, 0.0));
        self.marks.push(Mark::Art { rect: r, art: art.clone(), radius, alone });
        if unshown.iter().any(|(f, _)| *f == field) {
            self.shown(field, Shown::Missing);
        }
        w
    }

    fn track(&mut self, left: f32, width: f32, from: f32, to: f32, colour: Color) {
        let st = &self.cx.styles.table;
        let h = if self.col.reach.is_infinite() { st.track_open_height } else { st.track_height };
        let y = (self.mid() - f32::midpoint(h, 0.0)).round();
        let radius = f32::midpoint(h, 0.0);
        self.marks.push(Mark::Fill { rect: Tween::from(Rect::from_size(left, y, width, h)), colour: self.ink(st.track_ground), radius, is_bar: false });
        let r = |f: f32| Rect::from_size(left, y, width * f, h);
        self.marks.push(Mark::Fill { rect: Tween::new(r(from), r(to)), colour, radius, is_bar: true });
    }

    fn split(&mut self, left: f32, width: f32, y: f32, h: f32, segments: &[Segment]) {
        let gap = self.cx.styles.table.split_gap;
        let mut x = left;
        let n = segments.len();
        for (k, s) in segments.iter().enumerate() {
            let share = (s.share.approx_f64() as f32).clamp(0.0, 1.0);
            let w = (width * share - if k + 1 < n { gap } else { 0.0 }).max(0.0);
            let r = Rect::from_size(x, y, w, h);
            let colour = if s.hatched { self.ink(self.cx.styles.table.tertiary_mark) } else { s.paint.resolve(self.cx.tokens) };
            self.marks.push(Mark::Fill { rect: Tween::from(r), colour, radius: 0.0, is_bar: true });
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

    fn later_progress(&self, now: f32) -> f32 {
        let Some((nm, nr, nc, _)) = self.next else { return now };
        let next = facts::compose(nm, nr, nc, None);
        let Shape::Figure(nf) = &next.shape else { return now };
        progress_fill(nf.bar, nf.value.value()).unwrap_or(now)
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

pub fn place(cc: &mut CellCx<'_, '_>, columns: &[Col]) -> Placed {
    let cx = cc.cx;
    let unseen = move |a: &Art| widget_core::art::unshown(a, cx);
    let facts = facts::compose(cc.model, cc.row, cc.column, Some(&unseen));
    let printed = match &facts.shape {
        Shape::Blank => String::new(),
        Shape::Figure(f) => figure(cc, &facts, f),
        Shape::Text { value, note, who, status } => {
            let note = note.as_ref().filter(|n| {
                who.is_none() || cc.model.spec().log.is_none() || !columns.iter().any(|c| {
                    matches!(cc.model.rows.cell(cc.row, c.column), crate::model::TableCell::Text(v, _) if v.text().is_some_and(|t| t.as_str() == n.text().drawn))
                })
            });
            text(cc, &facts, value, note, *who, *status)
        }
        Shape::List(l) => list(cc, &facts, l),
        Shape::Absent(i) => {
            let (left, right) = (cc.x0 + cc.indent, cc.x1);
            cc.missing(i.field, i.text(), false, left, right);
            i.text().drawn.clone()
        }
        Shape::Date(i, hour) => date(cc, i, hour),
        Shape::WinRate { won, lost, rate } => win_rate(cc, won, lost, rate),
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
    let mut deferred: Option<(ShapedText, Color)> = None;
    let mut slide = 0.0f32;
    let worded = v.look == Look::NotApplicable && f.of.as_ref().is_some_and(|of| {
        let role = cc.figure_font();
        let width = |s: &str| cc.cx.text.width(s, &cc.cx.ty(role));
        width(&v.drawn) + width("/") + width(&of.text().drawn) > room
    });
    if worded {
        cc.partial = true;
    }
    if let Some(of) = f.of.as_ref().filter(|of| !worded && !v.look.is_missing() && !of.text().look.is_missing()) {
        let o = of.text();
        let x = {
            let (role, ink) = (cc.figure_font(), cc.ink(st.tertiary_ink));
            cc.figure_in(Field::Of, o, right_edge, room, role, ink)
        };
        let slash = cc.shape("/", cc.figure_font(), None);
        right_edge = x - slash.width;
        let ink = cc.ink(st.tertiary_ink);
        cc.text_at(right_edge, slash, ink);
        tail = format!("/{}", o.drawn);
    }
    if let Some(band) = f.band {
        return banded(cc, f, band);
    }
    if let Some(note) = &f.note {
        let ink = match f.note_tone {
            Tone::Plain => cc.secondary(),
            tone => cc.tone(tone),
        };
        let t = cc.shape(&format!(" {}", note.text().drawn), st.note_font, None);
        if cc.col.reach.is_infinite() && cc.col.bars {
            deferred = Some((t, ink));
            cc.shown(Field::Note, Shown::Exact);
            tail = format!(" {}{tail}", note.text().drawn);
        } else if t.width + st.bar_gap < room && (cc.model.look(cc.column).subject.is_none() || t.width + cc.cx.text.width(&v.drawn, &cc.cx.ty(cc.figure_font())) <= room) {
            right_edge -= t.width;
            cc.text_at(right_edge, t, ink);
            cc.shown(Field::Note, Shown::Exact);
            tail = format!(" {}{tail}", note.text().drawn);
        } else {
            cc.partial = true;
        }
    }
    let measured = f.value.value().and_then(Value::measured);
    let now = fraction(f.bar, f.value.value(), kind, cc.scale);
    match kind {
        Kind::Track | Kind::Share => {
            let track = st.track_width.min(room - cc.col.slot - st.bar_gap);
            let show_track = if kind == Kind::Track { track >= st.track_min_width } else { cc.sorted && room >= st.share_figure_slot + st.share_track_width + st.bar_gap };
            if show_track && let Some(n) = now {
                let colour = match kind {
                    Kind::Share => cc.paint(f.paint).map_or(cc.ink(st.measure_mark), |p| p.resolve(cc.cx.tokens)),
                    _ if f.alert => cc.ink(st.negative_mark),
                    _ => cc.fill_tone(cc.model.look(cc.column).tone),
                };
                let tw = if kind == Kind::Share { st.share_track_width } else { track };
                let later = cc.later(n, f.bar.is_some());
                cc.track(left, tw, n, later, colour);
            }
        }
        Kind::TwoWay => {
            let zero = measured.is_some_and(widget_core::Fixed::is_zero);
            if room >= st.two_way_slot + st.bar_gap + cc.col.slot
                && let Some(m) = measured
                && let Some(n) = now.or(zero.then_some(0.0))
            {
                let sign = if m.is_negative() { -1.0 } else { 1.0 };
                let half = f32::midpoint(st.two_way_slot, 0.0);
                let centre = (left + half).round();
                cc.marks.push(Mark::Rule { rect: Rect::new(centre, 0.0, centre + cc.cx.hairline(), cc.height), role: st.axis_rule });
                if !zero {
                    let h = st.behind_bar_height.get(cc.density).min(cc.height);
                    let y = (cc.mid() - f32::midpoint(h, 0.0)).round();
                    let reach = |f: f32| if f > 0.0 { (half * f).max(st.behind_bar_min_width.min(half)) } else { 0.0 };
                    let r = |f: f32| if sign > 0.0 { Rect::new(centre + cc.cx.hairline(), y, centre + cc.cx.hairline() + reach(f), y + h) } else { Rect::new(centre - reach(f), y, centre, y + h) };
                    let colour = if sign > 0.0 { cc.ink(st.positive_mark) } else { cc.ink(st.negative_mark) };
                    let later = cc.later(n, f.bar.is_some());
                    cc.marks.push(Mark::Fill { rect: Tween::new(r(n), r(later)), colour, radius: cc.cx.radius(st.behind_bar_radius), is_bar: true });
                }
            }
        }
        Kind::Shaded => {
            if let Some(fr) = now.filter(|x| *x > 0.0) {
                let alpha = st.shaded_min_opacity + st.shaded_span_opacity * fr;
                let positive = measured.is_some_and(|m| !m.is_negative());
                let colour = if positive { cc.ink(st.accent_mark) } else { cc.ink(st.negative_mark) };
                let h = st.shaded_height.min(cc.height);
                let r = Rect::new(cc.cell_x0 + f32::midpoint(st.cell_pad_x, 0.0), (cc.mid() - f32::midpoint(h, 0.0)).round(), cc.cell_x1 - f32::midpoint(st.cell_pad_x, 0.0), (cc.mid() + f32::midpoint(h, 0.0)).round());
                cc.marks.push(Mark::Fill { rect: Tween::from(r), colour: colour.with_alpha(alpha), radius: cc.cx.radius(RadiusRole::Mark), is_bar: false });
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
    let progress = crate::fit::progress(cc.model, cc.column);
    let percent = cc.model.rows.cell(cc.row, cc.column).figure().and_then(|own| own.format.as_ref()).is_none_or(widget_core::Format::is_percent);
    if progress && percent && let Some(fill) = progress_fill(f.bar, f.value.value()) {
        let printed = crate::fit::drawn(cc.model, (cc.row, cc.column), v, f.value.value(), &cc.col.form);
        let figure = cc.cx.text.width(&printed, &cc.cx.ty(cc.figure_font()));
        let room = right_edge - left - figure - st.bar_gap;
        let tw = if cc.col.reach.is_infinite() { (right_edge - left - cc.col.slot.max(figure) - st.bar_gap).floor() } else { st.track_width.min(room) };
        if tw >= st.track_min_width {
            let colour = if f.alert { cc.ink(st.negative_mark) } else { cc.fill_tone(cc.model.look(cc.column).tone) };
            let later = cc.later_progress(fill);
            cc.track(left, tw.floor(), fill, later, colour);
        } else {
            cc.partial = true;
        }
    }
    if st.show_behind_bars
        && !progress
        && cc.col.bars
        && (!cc.strong || f.mark.is_some())
        && measured.is_some_and(|m| !m.is_zero())
        && let Some(n) = now
    {
        let h = st.behind_bar_height.get(cc.density).min(cc.height);
        let y = (cc.mid() - f32::midpoint(h, 0.0)).round();
        let later = cc.later(n, f.bar.is_some());
        let colour = match f.mark {
            Some(Tone::Grey | Tone::Muted) => cc.ink(st.behind_bar_mark),
            Some(tone) => cc.fill_tone(tone),
            None => cc.fill_tone(cc.model.look(cc.column).tone),
        };
        let end = if cc.col.reach.is_infinite() { (right - cc.col.notes - cc.col.slot - st.bar_gap).floor() } else { (right_edge - cc.col.slot - st.bar_gap).floor() };
        let span = (end - left).clamp(0.0, cc.col.reach).min(cc.col.span);
        let length = |f: f32| if f > 0.0 { (span * f).max(st.behind_bar_min_width.min(span)) } else { 0.0 };
        if span >= st.track_min_width && cc.col.reach.is_finite() {
            let r = |f: f32| Rect::new(end - length(f), y, end, y + h);
            cc.marks.push(Mark::Fill { rect: Tween::new(r(n), r(later)), colour, radius: cc.cx.radius(st.behind_bar_radius), is_bar: true });
        } else if span >= st.track_min_width {
            let r = |f: f32| Rect::new(left, y, left + length(f), y + h);
            cc.marks.push(Mark::Fill { rect: Tween::new(r(n), r(later)), colour, radius: cc.cx.radius(st.behind_bar_radius), is_bar: true });
            if !v.look.is_missing() && f.of.is_none() {
                let shown = crate::fit::drawn(cc.model, (cc.row, cc.column), v, f.value.value(), &cc.col.form);
                let figure = cc.cx.text.width(&shown, &cc.cx.ty(cc.figure_font()));
                right_edge = (left + length(n) + st.bar_gap + figure).ceil().min(right);
                slide = ((left + length(later) + st.bar_gap + figure).ceil().min(right) - right_edge).round();
            }
        }
    }
    if let Some((t, _)) = deferred.as_ref().filter(|_| right_edge == right) {
        right_edge -= t.width;
    }
    let note_at = if right_edge == right { right } else { right_edge };
    let drawn_from = cc.marks.len();
    let value_x = if v.look.is_missing() {
        if kind == Kind::Skill {
            cc.missing(Field::Value, v, false, (right_edge - cc.col.slot).max(left), right_edge)
        } else {
            cc.missing(Field::Value, v, cc.col.end, left, right_edge)
        }
    } else {
        let ink = if v.look == Look::Zero && kind == Kind::Shaded { cc.ink(st.tertiary_ink) } else { cc.primary() };
        let role = cc.figure_font();
        let room = if right_edge < right { (right_edge - left).max(0.0) } else { room };
        cc.value_in(Field::Value, v, f.value.value(), right_edge, room, role, ink)
    };
    let value = cc.drawn_value.take().unwrap_or_else(|| v.drawn.clone());
    if let Some(icon) = f.art {
        let size = st.icon_size.min(value_x - left - st.icon_gap);
        if size > 0.0 {
            cc.art(value_x - st.icon_gap - size, size, size, icon, Field::Art(0), &facts.art);
        }
    }
    if let Some((t, ink)) = deferred {
        cc.text_at(note_at, t, ink);
    }
    if slide != 0.0 {
        for mark in &mut cc.marks[drawn_from..] {
            if let Mark::Text { origin, text, ink } = mark {
                let moved = Mark::Sliding { origin: Tween::new(*origin, Point::new(origin.x + slide, origin.y)), text: std::mem::take(text), ink: *ink };
                *mark = moved;
            }
        }
    }
    format!("{head}{value}{tail}")
}

fn banded(cc: &mut CellCx<'_, '_>, f: &Figured<'_>, band: Band) -> String {
    let st = &cc.cx.styles.table;
    let inset = f32::midpoint(st.cell_pad_x, 0.0);
    let edge = cc.cx.hairline() + cc.cx.hairline();
    let (top, bottom) = match band.part {
        BandPart::Single => (edge, cc.height - edge),
        BandPart::First => (edge, cc.height),
        BandPart::Middle => (0.0, cc.height),
        BandPart::Last => (0.0, cc.height - edge),
    };
    cc.marks.push(Mark::Patch { rect: Rect::new(cc.cell_x0 + inset, top, cc.cell_x1 - inset, bottom) });
    let v = f.value.text();
    cc.shown(Field::Value, facts::shown(v));
    cc.partial = true;
    if band.label {
        let text = cc.cx.fit_whole(widget_core::missing::BLANK_VALUE, st.missing_font, (cc.cell_x1 - cc.cell_x0 - st.cell_pad_x - st.cell_pad_x).max(0.0));
        let x = f32::midpoint(cc.cell_x0 + cc.cell_x1, -text.width).round();
        let ink = cc.ink(st.missing_ink);
        cc.text_at(x, text, ink);
    }
    v.drawn.clone()
}

fn text(cc: &mut CellCx<'_, '_>, facts: &CellFacts<'_>, value: &Item<'_>, note: Option<&Item<'_>>, who: Option<&crate::model::Who>, status: Option<&crate::model::Status>) -> String {
    let st = &cc.cx.styles.table;
    let (left, right) = (cc.x0 + cc.indent, cc.x1);
    let country = who.filter(|_| cc.col.country_who).and_then(|w| crate::fit::country_tag(cc.model, cc.row, w));
    let named = widget_core::format::name_or_tag(value.text().clone(), country);
    let f = &named;
    let mut x = left;
    if let Some(w) = who {
        if let Some(a) = &w.art {
            let (aw, ah, gap) = cc.col.artwork(cc.model, st);
            if !cc.model.spec().media && country.is_none() && !a.is_flag() && !a.handle.is_empty() && a.why_missing().is_none() {
                // Borrow half the padding on each side without moving the label or changing column fit.
                let inset = f32::midpoint(gap, 0.0).floor();
                let width = aw + inset + inset;
                let height = width.min(cc.height - gap).max(ah);
                let rect = Rect::from_size(x - inset, cc.mid() - f32::midpoint(height, 0.0), width, height);
                cc.marks.push(Mark::TrimmedArt { rect, art: a.clone() });
                if facts.art.iter().any(|(field, _)| *field == Field::Art(0)) {
                    cc.shown(Field::Art(0), Shown::Missing);
                }
            } else {
                cc.art(x, aw, ah, a, Field::Art(0), &facts.art);
            }
            x += aw + gap;
        } else if facts.kind == Kind::Who && w.paint.is_some() {
            let s = st.status_dot;
            let colour = cc.paint(w.paint).map_or(cc.ink(st.measure_mark), |p| p.resolve(cc.cx.tokens));
            cc.marks.push(Mark::Fill { rect: Tween::from(Rect::from_size(x, (cc.mid() - f32::midpoint(s, 0.0)).round(), s, s)), colour, radius: f32::midpoint(s, 0.0), is_bar: false });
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
        status_mark(&mut cc.marks, s.mark, r, colour, (cc.cx.hairline() + cc.cx.hairline(), cc.cx.styles.table.status_reach_ratio));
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
    let role = if cc.top > 0.0 { TypeRole::Label } else if cc.strong && status.is_none() { TypeRole::BodyStrong } else { st.name_font };
    cc.shown(Field::Value, facts::shown(f));
    let tag = country.filter(|_| !f.look.is_missing());
    let flagged = who.and_then(|w| w.art.as_ref()).is_some_and(|a| a.is_flag() || tag.is_some());
    let least = cc.col.least.get(&cc.row).copied().unwrap_or(f.drawn.len());
    let room = right - x;
    let clipped_name = flagged && cc.col.names && cc.cx.names && cc.cx.least_width(&f.drawn, least, role) > room;
    let flag_only = flagged && (!cc.col.names || !cc.cx.names || (clipped_name && room < st.slim_width));
    let sub = who.and_then(|w| w.sub.as_ref()).map(crate::facts::name_of).filter(|s| s.drawn != f.drawn);
    let sub_style = cc.cx.ty(st.sub_font);
    let name_h = cc.cx.ty(role).line_height;
    if let Some(sub) = sub.filter(|_| !flag_only && name_h + sub_style.line_height <= cc.height) {
        let top = (cc.mid() - f32::midpoint(name_h + sub_style.line_height, 0.0)).round();
        let name = cc.fits(&f.drawn, role, room).unwrap_or_else(|| cc.cx.fit_label(&f.drawn, role, room));
        cc.marks.push(Mark::Text { origin: Point::new(x.round(), baseline(top, name_h, &name)), text: name, ink });
        cc.sub_whole = cc.cx.text.width(&sub.drawn, &sub_style) <= (right - x).max(0.0);
        let under = cc.fits(&sub.drawn, st.sub_font, room).unwrap_or_else(|| cc.cx.fit_label(&sub.drawn, st.sub_font, room));
        let sub_ink = cc.ink(st.tertiary_ink);
        cc.marks.push(Mark::Text { origin: Point::new(x.round(), baseline(top + name_h, sub_style.line_height, &under)), text: under, ink: sub_ink });
        cc.shown(Field::Sub, facts::shown(&sub));
        cc.partial |= note.is_some();
        return format!("{}, {}", f.drawn, sub.drawn);
    }
    cc.partial |= flag_only;
    if !flag_only && status.is_none() && name_h + name_h <= cc.height && let Some(printed) = two_lines(cc, f, note, who.is_some(), (x, right), role, ink) {
        return printed;
    }
    if let Some(n) = note.filter(|_| who.is_none()) {
        return status_note(cc, f, n, x, right, role, ink);
    }
    let whole = !flag_only && cc.cx.text.width(&f.drawn, &cc.cx.ty(role)) <= right - x;
    let end = if flag_only {
        x
    } else if clipped_name || (!whole && cc.cx.fit_words(&f.drawn, role, room).is_none()) {
        cc.partial = true;
        x + cc.text_at(x, cc.cx.fit_label(&f.drawn, role, room), ink)
    } else {
        cc.left_text(x, &f.drawn, role, ink, room)
    };
    let mut printed = f.drawn.clone();
    if let Some(n) = note {
        let ink = cc.secondary();
        let s = if who.is_some() { format!(" \u{b7} {}", n.text().drawn) } else { format!(" {}", n.text().drawn) };
        let room = right - end;
        let fits = whole && cc.cx.text.width(&s, &cc.cx.ty(st.note_font)) <= room;
        cc.partial |= !fits;
        if fits {
            cc.left_text(end, &s, st.note_font, ink, room);
            cc.shown(Field::Note, Shown::Exact);
        }
        printed.push_str(&s);
    }
    printed
}

pub(crate) fn status_mark(marks: &mut Vec<Mark>, mark: StatusMark, r: Rect, colour: Color, (stroke, reach): (f32, f32)) {
    use std::f32::consts::{FRAC_PI_2, FRAC_PI_6, PI};
    let radius = f32::midpoint(r.width(), 0.0);
    let centre = r.centre();
    let ring = Mark::Ring { rect: r, colour, width: stroke, radius };
    match mark {
        StatusMark::Dot | StatusMark::Fill => marks.push(Mark::Fill { rect: Tween::from(r), colour, radius, is_bar: false }),
        StatusMark::Outline => marks.push(ring),
        StatusMark::Half => {
            marks.push(ring);
            marks.push(Mark::Sector { centre, radius, angles: (FRAC_PI_2, FRAC_PI_2 + PI), colour });
        }
        StatusMark::Cross => {
            let k = radius * std::f32::consts::FRAC_1_SQRT_2;
            let (a, b) = (Point::new(centre.x - k, centre.y - k), Point::new(centre.x + k, centre.y + k));
            let (c, e) = (Point::new(centre.x - k, centre.y + k), Point::new(centre.x + k, centre.y - k));
            marks.push(Mark::Line { from: a, to: b, width: stroke, colour });
            marks.push(Mark::Line { from: c, to: e, width: stroke, colour });
        }
        StatusMark::Dash => {
            let h = stroke.max(f32::midpoint(radius, 0.0)).round();
            let y = (centre.y - f32::midpoint(h, 0.0)).round();
            marks.push(Mark::Fill { rect: Tween::from(Rect::new(r.x0, y, r.x1, y + h)), colour, radius: f32::midpoint(h, 0.0), is_bar: false });
        }
        StatusMark::Won | StatusMark::Lost => {
            let up = mark == StatusMark::Won;
            let reach = r.height() * reach;
            let apex = Point::new(centre.x, if up { centre.y - f32::midpoint(reach, 0.0) } else { centre.y + f32::midpoint(reach, 0.0) });
            let towards = if up { FRAC_PI_2 } else { -FRAC_PI_2 };
            marks.push(Mark::Sector { centre: apex, radius: reach, angles: (towards - FRAC_PI_6, towards + FRAC_PI_6), colour });
        }
    }
}

fn two_lines(cc: &mut CellCx<'_, '_>, f: &Formatted, note: Option<&Item<'_>>, who: bool, (x, right): (f32, f32), role: TypeRole, ink: Color) -> Option<String> {
    let st = &cc.cx.styles.table;
    let room = (right - x).max(0.0);
    let width = |s: &str, role: TypeRole| cc.cx.text.width(s, &cc.cx.ty(role));
    let joined = |n: &str| if who { format!(" \u{b7} {n}") } else { format!(" {n}") };
    let first = widget_core::ctx::word_ends(&f.drawn).first().map_or(f.drawn.as_str(), |&end| &f.drawn[..end]);
    if width(first, role) > room {
        return None;
    }
    let name_fits = width(&f.drawn, role) <= room;
    let note = note.map(|n| n.text().drawn.clone());
    if name_fits && note.as_ref().is_none_or(|n| width(&f.drawn, role) + width(&joined(n), st.note_font) <= room) {
        return None;
    }
    let name_h = cc.cx.ty(role).line_height;
    let top = (cc.mid() - name_h).round();
    let printed = format!("{}{}", f.drawn, note.as_deref().map(joined).unwrap_or_default());
    let noted = note.is_some();
    match note.filter(|_| name_fits) {
        Some(n) => {
            let name = cc.shape(&f.drawn, role, None);
            cc.marks.push(Mark::Text { origin: Point::new(x.round(), baseline(top, name_h, &name)), text: name, ink });
            match cc.cx.fit_entire(&n, st.note_font, room) {
                Some(under) => {
                    let ink = cc.secondary();
                    cc.marks.push(Mark::Text { origin: Point::new(x.round(), baseline(top + name_h, name_h, &under)), text: under, ink });
                    cc.shown(Field::Note, Shown::Exact);
                }
                None => cc.partial = true,
            }
        }
        None => {
            let most = st.name_lines_count as usize;
            let lines = cc.cx.wrap_within(&f.drawn, role, room, most);
            if lines.is_empty() {
                // The second word may not fit at all. Use the single-line ellipsis and full hover.
                return None;
            }
            cc.partial |= noted || lines.iter().any(|l| l.truncated);
            for (k, line) in lines.into_iter().enumerate() {
                cc.marks.push(Mark::Text { origin: Point::new(x.round(), baseline(top + name_h * k as f32, name_h, &line)), text: line, ink });
            }
        }
    }
    Some(printed)
}

fn status_note(cc: &mut CellCx<'_, '_>, f: &Formatted, n: &Item<'_>, x: f32, right: f32, role: TypeRole, ink: Color) -> String {
    let st = &cc.cx.styles.table;
    let figure = n.text().drawn.clone();
    let printed = format!("{} \u{b7} {figure}", f.drawn);
    let room = (right - x).max(0.0);
    let note_ink = cc.secondary();
    if cc.cx.text.width(&f.drawn, &cc.cx.ty(role)) + cc.cx.text.width(&format!(" \u{b7} {figure}"), &cc.cx.ty(st.note_font)) <= room {
        let end = cc.left_text(x, &f.drawn, role, ink, room);
        cc.left_text(end, &format!(" \u{b7} {figure}"), st.note_font, note_ink, right - end);
    } else {
        cc.partial = true;
        cc.left_text(x, &figure, st.note_font, note_ink, room);
    }
    cc.shown(Field::Note, Shown::Exact);
    printed
}

fn list(cc: &mut CellCx<'_, '_>, facts: &CellFacts<'_>, l: &Listed<'_>) -> String {
    let st = &cc.cx.styles.table;
    let (left, right) = (cc.x0 + cc.indent, cc.x1);
    let whole = l.list.text();
    if l.items.is_empty() {
        let ink = cc.ink(st.tertiary_ink);
        cc.shown(Field::Value, facts::shown(whole));
        cc.left_text(left, &whole.drawn, st.figure_font, ink, right - left);
        return facts::NONE.to_owned();
    }
    let mut x = left;
    let mut drawn = Vec::new();
    if l.icons {
        cc.partial = true;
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
    } else if cc.col.names && l.items.len() == 1 && !l.arts[0].is_some_and(|a| *a.short == *l.items[0].text().drawn) && cc.cx.least_width(&l.items[0].text().drawn, cc.col.least.get(&cc.row).copied().unwrap_or(l.items[0].text().drawn.len()), st.name_font) <= right - left - st.flag_w - st.flag_gap {
        let (i, a) = (&l.items[0], l.arts[0]);
        let art = a.cloned().unwrap_or_else(|| Art::new("", i.text().drawn.chars().next().map(String::from).unwrap_or_default()));
        x += cc.art(x, st.flag_w, st.flag_h, &art, Field::Art(0), &facts.art) + st.flag_gap;
        cc.shown(i.field, i.shown());
        let ink = cc.primary();
        let name = i.text().drawn.clone();
        cc.left_text(x, &name, st.name_font, ink, (right - x).max(0.0));
        drawn.push(i.text().exact.clone());
    } else if cc.col.names && l.items.len() > 1 && cc.col.reach.is_infinite() && crate::fit::named_flags_width(l.items.iter().map(|i| i.text().drawn.as_str()), cc.model.look(cc.column).led, cc.cx) <= right - left {
        let led = cc.model.look(cc.column).led;
        for (k, (i, a)) in l.items.iter().zip(&l.arts).enumerate() {
            if k > 0 {
                x += st.cell_pad_x;
            }
            if led && k == 1 {
                let arrow = cc.shape(ARROW, st.note_font, None);
                let ink = cc.ink(st.tertiary_ink);
                x += cc.text_at(x, arrow, ink) + st.flags_gap;
            }
            let art = a.cloned().unwrap_or_else(|| Art::new("", i.text().drawn.chars().next().map(String::from).unwrap_or_default()));
            x += cc.art(x, st.flag_w, st.flag_h, &art, Field::Art(k as u32), &facts.art) + st.flag_gap;
            cc.shown(i.field, i.shown());
            let ink = cc.primary();
            let name = i.text().drawn.clone();
            let w = cc.cx.text.width(&name, &cc.cx.ty(st.name_font));
            cc.left_text(x, &name, st.name_font, ink, w.ceil());
            x += w;
            drawn.push(i.text().exact.clone());
        }
    } else if l.items.len() == 1 && l.arts[0].is_none() {
        let i = &l.items[0];
        if let Some(t) = cc.fits(&i.text().drawn, TypeRole::Label, (right - left - st.action_pad_x - st.action_pad_x).max(0.0)) {
            let h = st.action_height.min(cc.height);
            let r = Rect::from_size(left, (cc.mid() - f32::midpoint(h, 0.0)).round(), t.width + st.action_pad_x + st.action_pad_x, h);
            cc.marks.push(Mark::Fill { rect: Tween::from(r), colour: cc.ink(st.control_band), radius: f32::midpoint(h, 0.0), is_bar: false });
            let ink = cc.secondary();
            cc.text_at(r.x0 + st.action_pad_x, t, ink);
        }
        cc.shown(i.field, i.shown());
        drawn.push(i.text().exact.clone());
    } else {
        cc.partial = true;
        let step = st.flag_w + st.flags_gap;
        let n = l.items.len();
        let led = cc.model.look(cc.column).led && n > 1;
        let arrow = cc.shape(if led { ARROW } else { "" }, st.note_font, None);
        let lead = if led { arrow.width + st.flags_gap } else { 0.0 };
        let led_by = |k: usize| if k > 1 { lead } else { 0.0 };
        let fits = |k: usize| k as f32 * step - st.flags_gap + led_by(k) <= right - left;
        let cx = cc.cx;
        let more = |k: usize| cx.shape(&format!("+{}", n - k), st.note_font, None).width + st.flags_gap;
        let mut shown = n;
        while shown > 0 && !(fits(shown) && (shown == n || shown as f32 * step + led_by(shown) + more(shown) <= right - left)) {
            shown -= 1;
        }
        for (k, (i, a)) in l.items.iter().zip(&l.arts).enumerate().take(shown) {
            if led && k == 1 {
                let ink = cc.ink(st.tertiary_ink);
                x += cc.text_at(x, arrow.clone(), ink) + st.flags_gap;
            }
            let art = a.cloned().unwrap_or_else(|| Art::new("", i.text().drawn.chars().next().map(String::from).unwrap_or_default()));
            cc.art_beside(x, (st.flag_w, st.flag_h), &art, Field::Art(k as u32), &facts.art, true);
            cc.shown(i.field, i.shown());
            x += step;
            drawn.push(i.text().exact.clone());
        }
        if shown < n {
            let label = format!("+{}", n - shown);
            let ink = cc.secondary();
            cc.left_text(x, &label, st.note_font, ink, (right - x).max(0.0));
            drawn.push(label);
        }
    }
    cc.shown(Field::Value, facts::shown(whole));
    drawn.join(", ")
}

fn date(cc: &mut CellCx<'_, '_>, i: &Item<'_>, hour: &Value) -> String {
    let (left, right) = (cc.x0 + cc.indent, cc.x1);
    let f = i.text();
    if f.look.is_missing() {
        cc.missing(Field::Value, f, cc.col.end, left, right);
        return f.drawn.clone();
    }
    let short = cc.col.compact.then(|| hour.measured().and_then(|v| i32::try_from(v.trunc()).ok()).and_then(crate::fit::short_day)).flatten();
    cc.partial |= short.is_some();
    let day = short.or_else(|| day_of(hour)).unwrap_or_else(|| f.drawn.clone());
    if cc.new_day || cc.model.rows.info(cc.row).hour.is_none_or(|h| Some(i128::from(h)) != hour.measured().map(|n| n.trunc())) {
        cc.left_text(left, &day, TypeRole::Label, cc.secondary(), right - left);
    } else {
        cc.partial = true;
    }
    cc.shown(Field::Value, facts::shown(f));
    day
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
    cc.shown(Field::Won, facts::shown(fw));
    cc.shown(Field::Lost, facts::shown(fl));
    cc.shown(Field::Rate, rate.shown());
    let Some(share) = rate.fraction() else { return String::new() };
    let text = rate.text().drawn.clone();
    let role = cc.figure_font();
    let ink = cc.primary();
    let tx = cc.right_text(right, &text, role, ink, cc.room());
    let tw = (tx - left - st.bar_gap).min(st.track_width);
    if tw > 0.0 {
        let y = (cc.mid() - f32::midpoint(st.track_height, 0.0)).round();
        let share = share as f32;
        let won_r = Rect::from_size(left, y, tw * share, st.track_height);
        let lost_r = Rect::new(left + tw * share, y, left + tw, y + st.track_height);
        cc.marks.push(Mark::Fill { rect: Tween::from(won_r), colour: cc.ink(st.positive_mark), radius: 0.0, is_bar: true });
        cc.marks.push(Mark::Fill { rect: Tween::from(lost_r), colour: cc.ink(st.negative_mark), radius: 0.0, is_bar: true });
    }
    text
}

fn pair(cc: &mut CellCx<'_, '_>, a: &Item<'_>, b: &Item<'_>, (la, lb): (&str, &str), split: &[Segment]) -> String {
    let st = &cc.cx.styles.table;
    let (left, right) = (cc.x0 + cc.indent, cc.x1);
    let mid = f32::midpoint(left, right);
    let gap = f32::midpoint(st.bar_gap, 0.0);
    for (i, l, r) in [(a, left, mid - gap), (b, mid + gap, right)] {
        let ink = cc.primary();
        cc.operand(i.field, i.text(), i.value(), r, r - l, ink);
    }
    if !split.is_empty() {
        let y = (cc.height - st.pair_bar_gap - st.pair_bar_height).round();
        cc.split(left, right - left, y, st.pair_bar_height, split);
    }
    format!("{la} {}, {lb} {}", a.text().drawn, b.text().drawn)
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
    cc.marks.push(Mark::Fill { rect: Tween::from(r), colour: cc.ink(fill), radius: cc.cx.radius(RadiusRole::Control), is_bar: false });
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
        cc.marks.push(Mark::Fill { rect: Tween::from(r), colour: cc.ink(st.control_band), radius: cc.cx.radius(RadiusRole::Control), is_bar: false });
    }
    let inner = if tile { st.glyph_size.min(s) } else { s };
    let ix = f32::midpoint(cc.cell_x0, cc.cell_x1) - f32::midpoint(inner, 0.0);
    cc.art(ix, inner, inner, &art, Field::Art(0), &[]);
    String::new()
}
