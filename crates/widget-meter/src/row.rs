use std::hash::Hash;
use std::sync::Arc;

use scene_marks::{Color, Corners, Key, Point, Rect, RectStyle, ShapedText, Tween};
use scene_style::{RadiusRole, TypeRole};
use widget_core::art::{art, unshown};
use widget_core::ctx::{Ctx, baseline};
use widget_core::model::Cell;
use widget_core::paint::{hatch, missing_stub};
use widget_core::{Art, Drawn, Look, Out, Shown, TextValue};

use crate::facts::{AT_LEAST, Facts, Heading, fill_shown, fraction, name_of, shown_of, text_of};
use crate::model::{Media, MeterModel, MeterSpec};

const PAIRED: &str = "\u{203a}";

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Presence {
    pub media: bool,
    pub pair: bool,
    pub sub: bool,
    pub note: bool,
}

impl Presence {
    pub fn of(model: &MeterModel) -> Self {
        let t = &model.rows;
        let cols = crate::facts::Cols::of(t);
        let any = |c: Option<usize>| c.is_some_and(|c| (0..t.len()).any(|i| !matches!(t.cell(i, c), Cell::Empty)));
        Presence { media: any(cols.art) || any(cols.pair_art), pair: any(cols.pair), sub: any(cols.sub), note: any(cols.note) }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Columns {
    pub media: (f32, f32),
    pub pair: f32,
    pub name: f32,
    pub figure: f32,
    pub note: f32,
    pub height: f32,
    pub sub: bool,
    pub tab: bool,
}

pub fn figure_width(facts: &Facts<'_>, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.meter;
    let t = facts.value.text();
    if t.look.is_missing() {
        let m = &cx.styles.missing;
        if t.look == Look::NotApplicable {
            return cx.text.width(&t.drawn, &cx.ty(m.not_applicable_font));
        }
        return m.stub_width + m.gap + cx.text.width(&t.drawn, &cx.ty(m.words_font));
    }
    let p = facts.printed();
    let mut w = cx.text.width(&p.drawn, &cx.ty(st.figure_font));
    if p.bound {
        w += st.partial_tab_gap + cx.text.width(AT_LEAST, &cx.ty(st.figure_font));
    }
    w
}

impl Columns {
    pub fn fit(presence: Presence, widest_figure: f32, width: f32, spec: &MeterSpec, cx: &Ctx<'_>) -> Self {
        Self::fit_tab(presence, widest_figure, true, width, spec, cx)
    }

    pub fn fit_tab(presence: Presence, widest_figure: f32, reserve_tab: bool, width: f32, spec: &MeterSpec, cx: &Ctx<'_>) -> Self {
        let st = &cx.styles.meter;
        let tab = &cx.styles.table;
        let media = match (presence.media, spec.media) {
            (false, _) => (0.0, 0.0),
            (true, Media::Flag) => (st.flag_w, st.flag_h),
            (true, Media::Picture) => (st.art_size, st.art_size),
        };
        let pair = if presence.pair { st.pair_gap + cx.text.width(PAIRED, &cx.ty(st.name_font)) + st.pair_gap + media.0 } else { 0.0 };
        let note = if presence.note && width >= st.note_min_width { st.note_width } else { 0.0 };
        let tab_room = if reserve_tab { st.partial_tab_gap + tab.partial_tab_w } else { 0.0 };
        let figure = st.figure_width.max(widest_figure.ceil()) + tab_room;
        let media_room = if media.0 > 0.0 { media.0 + st.media_gap } else { 0.0 };
        let note_room = if note > 0.0 { note + st.note_gap } else { 0.0 };
        let inner = (width - st.pad_x - st.pad_x).max(0.0);
        let room = inner - media_room - pair - st.name_gap - st.figure_gap - figure - note_room;
        let min_name = (inner * st.name_ratio).clamp(st.name_width, st.name_max);
        let desired_track = (inner * st.track_ratio).round().clamp(st.track_min, st.track_max);
        let max_name = (room - st.track_min).max(0.0);
        let name = (room - desired_track).max(min_name).min(max_name).max(0.0);
        let sub = presence.sub && spec.height == crate::model::Height::Regular;
        let height = match spec.height {
            crate::model::Height::Compact => st.compact_row_height,
            crate::model::Height::Regular if sub => st.sub_row_height,
            crate::model::Height::Regular => st.row_height,
        };
        Columns { media, pair, name, figure, note, height, sub, tab: reserve_tab }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Field {
    Name,
    Pair,
    Sub,
    Art,
    PairArt,
    Value,
    Fill,
    Tick(usize),
    Note,
    Title,
    Count,
    Caption,
}

impl Field {
    pub fn name(&self) -> String {
        match self {
            Field::Name => "name".into(),
            Field::Pair => "pair".into(),
            Field::Sub => "sub".into(),
            Field::Art => "art".into(),
            Field::PairArt => "pair art".into(),
            Field::Value => "value".into(),
            Field::Fill => "fill".into(),
            Field::Tick(k) => format!("threshold {k}"),
            Field::Note => "note".into(),
            Field::Title => "title".into(),
            Field::Count => "count".into(),
            Field::Caption => "caption".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    Track { rect: Rect, radius: f32, ink: Color },
    Fill { rect: Tween<Rect>, radius: f32, ink: Color },
    Hatch { rect: Tween<Rect>, radius: f32 },
    Line { ends: Tween<(Point, Point)>, width: f32, ink: Color },
    Text { origin: Point, text: ShapedText, ink: Color },
    Art { rect: Rect, art: Art, radius: f32 },
    Shown { field: Field, shown: Shown },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Spoken {
    pub name: String,
    pub printed: String,
    pub spoken: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub marks: Vec<Mark>,
    pub spoken: Spoken,
    pub unshown: Vec<Arc<str>>,
}

impl Row {
    pub fn drawn(&self, subject: &Arc<str>) -> impl Iterator<Item = Drawn> + '_ {
        let subject = subject.clone();
        self.marks.iter().filter_map(move |m| match m {
            Mark::Shown { field, shown } => Some(Drawn { subject: subject.clone(), fact: field.name(), shown: *shown }),
            _ => None,
        })
    }
}

struct Pen<'a, 'b> {
    cx: &'a Ctx<'b>,
    height: f32,
    marks: Vec<Mark>,
}

impl Pen<'_, '_> {
    fn text(&mut self, x: f32, dy: f32, text: ShapedText, ink: Color) {
        let y = baseline(0.0, self.height, &text) + dy;
        self.marks.push(Mark::Text { origin: Point::new(x.round(), y), text, ink });
    }

    fn shows(&mut self, field: Field, shown: Shown) {
        self.marks.push(Mark::Shown { field, shown });
    }

    fn picture(&mut self, x: f32, size: (f32, f32), a: &Art, radius: f32, unshown_names: &mut Vec<Arc<str>>, field: Field) {
        let rect = Rect::from_size(x, (f32::midpoint(self.height, -size.1)).round(), size.0, size.1);
        self.marks.push(Mark::Art { rect, art: a.clone(), radius });
        if let Some(name) = unshown(a, self.cx) {
            unshown_names.push(name);
            self.shows(field, Shown::Missing);
        }
    }

    fn tab(&mut self, x: f32, dy: f32) {
        self.tab_moving(Tween::from(x), dy);
    }

    fn tab_moving(&mut self, x: Tween<f32>, dy: f32) {
        let tab = &self.cx.styles.table;
        let y = (f32::midpoint(self.height, -tab.partial_tab_h) + dy).round();
        let radius = self.cx.radius(scene_style::RadiusRole::Mark).min(tab.partial_tab_w);
        let at = |x: f32| Rect::from_size(x, y, tab.partial_tab_w, tab.partial_tab_h);
        self.marks.push(Mark::Hatch { rect: Tween::new(at(x.from), at(x.to)), radius });
    }

    fn rule(&mut self, x: Tween<f32>, (y0, y1): (f32, f32), width: f32, ink: Color) {
        let at = |x: f32| (Point::new(x, y0), Point::new(x, y1));
        self.marks.push(Mark::Line { ends: Tween::new(at(x.from), at(x.to)), width, ink });
    }

    fn words(&mut self, (x, width, dy): (f32, f32, f32), t: &TextValue, label: &str, (font, ink): (TypeRole, Color), field: Field) -> f32 {
        let f = text_of(t, label);
        let ink = if f.look.is_missing() { self.cx.ink(self.cx.styles.meter.missing_ink) } else { ink };
        let shaped = self.cx.shape(&f.drawn, font, Some(width.max(0.0)));
        let mut end = x + shaped.width;
        self.text(x, dy, shaped, ink);
        if matches!(f.look, Look::Partial | Look::AtLeast) {
            let gap = self.cx.styles.meter.partial_tab_gap;
            self.tab(end + gap, dy);
            end += gap + self.cx.styles.table.partial_tab_w;
        }
        self.shows(field, Shown::of(f.look));
        end
    }
}

pub fn place(facts: &mut Facts<'_>, next: Option<&Facts<'_>>, span: (f32, f32), columns: &Columns, spec: &MeterSpec, cx: &Ctx<'_>) -> Row {
    let st = &cx.styles.meter;
    let tab = &cx.styles.table;
    let height = columns.height;
    let mid = f32::midpoint(height, 0.0);
    let mut pen = Pen { cx, height, marks: Vec::new() };
    let mut unshown_names = Vec::new();
    let (x0, x1) = span;
    let mut x = x0;
    let art_radius = if spec.media == Media::Picture { st.art_radius } else { st.flag_radius };
    if columns.media.0 > 0.0 {
        if let Some(a) = facts.picture {
            pen.picture(x, columns.media, a, art_radius, &mut unshown_names, Field::Art);
        }
        x += columns.media.0 + st.media_gap;
    }
    if columns.pair > 0.0 {
        if facts.pair.is_some() {
            let arrow = cx.shape(PAIRED, st.name_font, None);
            pen.text(x, 0.0, arrow, cx.ink(st.sub_ink));
            if let Some(a) = facts.pair_picture {
                pen.picture(x + columns.pair - columns.media.0, columns.media, a, art_radius, &mut unshown_names, Field::PairArt);
            }
        }
        x += columns.pair + st.media_gap;
    }
    let lines = columns.sub && facts.sub.is_some();
    let (name_dy, sub_dy) = if lines { (-st.name_rise, st.sub_drop) } else { (0.0, 0.0) };
    let named = facts.pair.or(facts.name);
    if let Some(n) = named {
        let field = if facts.pair.is_some() { Field::Pair } else { Field::Name };
        let _ = pen.words((x, columns.name, name_dy), n, "Name", (st.name_font, cx.ink(st.name_ink)), field);
    }
    if lines && let Some(s) = facts.sub {
        let _ = pen.words((x, columns.name, sub_dy), s, "Detail", (st.sub_font, cx.ink(st.sub_ink)), Field::Sub);
    }
    let note_x0 = x1 - columns.note;
    let figure_x1 = if columns.note > 0.0 { note_x0 - st.note_gap } else { x1 };
    let figure_x0 = figure_x1 - columns.figure;
    let text_x1 = if columns.tab { figure_x1 - st.partial_tab_gap - tab.partial_tab_w } else { figure_x1 };
    let track_x0 = x + columns.name + st.name_gap;
    let track_x1 = (figure_x0 - st.figure_gap).max(track_x0);
    let ty = (mid - f32::midpoint(st.track_height, 0.0)).round();
    let track = Rect::new(track_x0, ty, track_x1, ty + st.track_height);
    let radius = st.track_radius.min(f32::midpoint(st.track_height, 0.0));
    let missing_radius = cx.radius(RadiusRole::Mark).min(f32::midpoint(st.track_height, 0.0));
    let width = track.width();
    let along = |f: f64| track_x0 + width * f as f32;

    let printed = facts.printed();
    let value_look = facts.value.text().look;
    if value_look.is_missing() {
        let slot = Rect::new(figure_x0, 0.0, figure_x1, height);
        let stub = missing_stub(slot, facts.value.text(), true, cx);
        if let Some(r) = stub.hatch {
            pen.marks.push(Mark::Hatch { rect: Tween::from(r), radius: cx.radius(cx.styles.missing.stub_radius) });
        }
        if let Some((sx, text, ink)) = stub.words {
            pen.text(sx, 0.0, text, ink);
        }
        if value_look != Look::NotApplicable && width > 0.0 {
            pen.marks.push(Mark::Hatch { rect: Tween::from(track), radius: missing_radius });
            pen.shows(Field::Fill, Shown::Missing);
        }
    } else {
        let text = cx.shape(&printed.drawn, st.figure_font, None);
        let left = text_x1 - text.width;
        pen.text(left, 0.0, text, cx.ink(st.figure_ink));
        if printed.bound {
            let sign = cx.shape(AT_LEAST, st.figure_font, None);
            let w = sign.width;
            pen.text(left - st.partial_tab_gap - w, 0.0, sign, cx.ink(st.bound_ink));
        }
        if printed.tab {
            pen.tab(text_x1 + st.partial_tab_gap, 0.0);
        }
        match fraction(&facts.fill) {
            _ if width <= 0.0 => {}
            Some(now) => {
                let shown = fill_shown(&facts.fill);
                let moving = next.filter(|n| fill_shown(&n.fill) == shown);
                let then = moving.and_then(|n| fraction(&n.fill)).unwrap_or(now);
                let bar = |f: f64| Rect::new(track_x0, ty, along(f), ty + st.track_height);
                let fill = Tween::new(bar(now), bar(then));
                pen.marks.push(Mark::Track { rect: track, radius, ink: cx.ink(st.track) });
                pen.marks.push(Mark::Fill { rect: fill, radius, ink: cx.ink(st.fill) });
                match shown {
                    Shown::AtLeast => {
                        let rest = |f: f64| Rect::new(along(f), ty, track_x1, ty + st.track_height);
                        pen.marks.push(Mark::Hatch { rect: Tween::new(rest(now), rest(then)), radius });
                    }
                    Shown::Partial => {
                        let least = |r: Rect| Rect::new(r.x0, r.y0, r.x1.max(r.x0 + tab.partial_tab_w), r.y1);
                        pen.marks.push(Mark::Hatch { rect: Tween::new(least(fill.from), least(fill.to)), radius });
                    }
                    _ => {}
                }
                pen.shows(Field::Fill, shown);
                let (t0, t1) = (mid - f32::midpoint(st.threshold_tick_height, 0.0), mid + f32::midpoint(st.threshold_tick_height, 0.0));
                for (k, tick) in facts.ticks.iter().enumerate() {
                    let Some(p) = tick.place.measured().map(|r| r.numerator() as f64 / r.denominator() as f64) else { continue };
                    if p <= 0.0 || p >= 1.0 {
                        continue;
                    }
                    let at = shown_of(&tick.place);
                    let later = moving.and_then(|n| n.ticks.iter().find(|t| t.k == tick.k)).filter(|t| shown_of(&t.place) == at).and_then(|t| fraction(&t.place)).unwrap_or(p);
                    let tx = Tween::new(along(p).round(), along(later).round());
                    pen.rule(tx, (t0, t1), st.threshold_tick_width, cx.ink(st.threshold_tick));
                    if at != Shown::Exact {
                        pen.tab_moving(tx.map(|x| x - f32::midpoint(tab.partial_tab_w, 0.0)), 0.0);
                    }
                    pen.shows(Field::Tick(k), at);
                }
            }
            None => {
                pen.marks.push(Mark::Hatch { rect: Tween::from(track), radius });
                pen.shows(Field::Fill, shown_of(&facts.fill));
            }
        }
        if spec.ends {
            for at in [track_x0, track_x1] {
                pen.rule(Tween::from(at.round()), (ty - st.end_overhang, ty + st.track_height + st.end_overhang), st.threshold_tick_width, cx.ink(st.end_rule));
            }
        }
    }
    pen.shows(Field::Value, printed.shown);
    if columns.note > 0.0 && let Some((label, n)) = facts.note {
        let f = text_of(n, label);
        let qualified = matches!(f.look, Look::Partial | Look::AtLeast);
        let room = if qualified { columns.note - st.partial_tab_gap - tab.partial_tab_w } else { columns.note };
        let shaped = cx.shape(&f.drawn, st.note_font, Some(room.max(0.0)));
        let ink = if f.look.is_missing() { cx.ink(st.missing_ink) } else { cx.ink(st.note_ink) };
        let left = x1 - shaped.width;
        pen.text(left, 0.0, shaped, ink);
        if qualified {
            pen.tab(left - st.partial_tab_gap - tab.partial_tab_w, 0.0);
        }
        pen.shows(Field::Note, Shown::of(f.look));
    }
    facts.unshown = unshown_names.clone();
    let speech = facts.speech();
    let spoken = Spoken { name: facts.identity(), printed: printed.drawn, spoken: speech };
    Row { marks: pen.marks, spoken, unshown: unshown_names }
}

pub fn place_heading(h: &Heading<'_>, span: (f32, f32), height: f32, cx: &Ctx<'_>) -> Row {
    let st = &cx.styles.meter;
    let mut pen = Pen { cx, height, marks: Vec::new() };
    let (x0, x1) = span;
    let top_gap = (height - st.section_height - st.section_after).max(0.0);
    let dy = f32::midpoint(top_gap, -st.section_after);
    let mut right = x1;
    if let Some(c) = h.caption {
        let f = text_of(c, "Caption");
        let t = cx.shape(&f.drawn, st.caption_font, Some((x1 - x0).max(0.0)));
        right -= t.width;
        pen.text(right, dy, t, cx.ink(if f.look.is_missing() { st.missing_ink } else { st.caption_ink }));
        if matches!(f.look, Look::Partial | Look::AtLeast) {
            right -= st.partial_tab_gap + cx.styles.table.partial_tab_w;
            pen.tab(right, dy);
        }
        pen.shows(Field::Caption, Shown::of(f.look));
        right -= st.name_gap;
    }
    let mut x = x0;
    if let Some(title) = h.title {
        x = pen.words((x, right - x, dy), title, "Title", (st.section_font, cx.ink(st.section_ink)), Field::Title) + st.name_gap;
    }
    if let Some(c) = h.count {
        let _ = pen.words((x, right - x, dy), c, "Count", (st.caption_font, cx.ink(st.caption_ink)), Field::Count);
    }
    let name = h.title.map(|t| name_of(t).spoken).unwrap_or_default();
    Row { marks: pen.marks, spoken: Spoken { name, printed: String::new(), spoken: h.speech() }, unshown: Vec::new() }
}

pub fn draw<T: Hash + Clone>(out: &mut Out<T>, key: Key, row: &Row, cx: &Ctx<'_>) {
    for (n, m) in row.marks.iter().enumerate() {
        let k = key.child(n);
        match m {
            Mark::Track { rect, radius, ink } => out.b.rect(k, *rect, &RectStyle::fill(*ink).radius(*radius).corners(Corners::ROUND_RIGHT)),
            Mark::Fill { rect, radius, ink } => out.b.rect(k, *rect, &RectStyle::fill(*ink).radius(*radius).corners(Corners::ROUND_RIGHT)),
            Mark::Hatch { rect, radius } => out.b.hatch(k, *rect, &hatch(cx, *radius)),
            Mark::Line { ends, width, ink } => out.b.line(k, *ends, *width, *ink),
            Mark::Text { origin, text, ink } => out.b.text(k, *origin, text, *ink),
            Mark::Art { rect, art: a, radius } => art(out, k, *rect, a, *radius, cx),
            Mark::Shown { .. } => {}
        }
    }
}
