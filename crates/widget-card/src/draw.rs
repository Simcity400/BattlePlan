use std::sync::Arc;

use scene_marks::{Area, Color, Point, Rect, ShapedText};
use scene_style::{ColourRole, RadiusRole, TypeRole};
use widget_core::art::unshown;
use widget_core::ctx::{Ctx, baseline};
use widget_core::paint::missing_stub;
use widget_core::{Art, Drawn, Formatted, Look, Shown};
use widget_meter::row::{Columns, Field as MeterField, Mark as MeterMark, Presence, Row as MeterRow, place};

use crate::facts::{HeroFacts, ItemFacts, ListFacts, MeterRowFacts, RowFacts, SectionFacts, Way, text_of};
use crate::layout::Geo;
use crate::model::{CardSpec, StateMark};

const AT_LEAST: &str = "\u{2265}";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Field {
    Flag,
    Label,
    Value,
    Change,
    Title,
    Count,
    Sub,
    SubArt,
    RowFlag,
    Art,
    Date,
    Place,
    Figure,
    State,
    Gutter,
    Items,
}

impl Field {
    pub fn name(self) -> &'static str {
        match self {
            Field::Flag => "flag",
            Field::Label => "label",
            Field::Value => "figure",
            Field::Change => "change",
            Field::Title => "title",
            Field::Count => "count",
            Field::Sub => "sub",
            Field::SubArt => "owner flag",
            Field::RowFlag => "row flag",
            Field::Art => "art",
            Field::Date => "date",
            Field::Place => "place",
            Field::Figure => "row figure",
            Field::State => "state",
            Field::Gutter => "gutter",
            Field::Items => "items",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    Text { origin: Point, text: ShapedText, ink: Color },
    Hatch { rect: Rect, radius: f32 },
    Fill { rect: Rect, radius: f32, ink: Color },
    Ring { rect: Rect, width: f32, ink: Color },
    Line { from: Point, to: Point, width: f32, ink: Color },
    Art { rect: Rect, art: Art, radius: f32 },
    Wedge { area: Area, ink: Color },
    Meter(MeterRow),
    Shown { field: Field, shown: Shown },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Spoken {
    pub name: String,
    pub printed: String,
    pub spoken: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct HeroDrawn {
    pub marks: Vec<Mark>,
    pub spoken: Spoken,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrawnRow {
    pub marks: Vec<Mark>,
    pub spoken: Spoken,
    pub unshown: Vec<(&'static str, Arc<str>)>,
}

pub fn reading<'a>(subject: &'a Arc<str>, marks: &'a [Mark]) -> impl Iterator<Item = Drawn> + 'a {
    marks.iter().flat_map(move |m| {
        let own = match m {
            Mark::Shown { field, shown } => Some(Drawn { subject: subject.clone(), fact: field.name().to_owned(), shown: *shown }),
            _ => None,
        };
        let meter: Vec<Drawn> = match m {
            Mark::Meter(row) => row.drawn(subject).collect(),
            _ => Vec::new(),
        };
        own.into_iter().chain(meter)
    })
}

struct Pen<'a, 'b> {
    cx: &'a Ctx<'b>,
    marks: Vec<Mark>,
    band: (f32, f32),
}

impl Pen<'_, '_> {
    fn ink(&self, role: ColourRole) -> Color {
        self.cx.ink(role)
    }

    fn text(&mut self, x: f32, cy: f32, text: ShapedText, ink: Color) {
        let y = baseline(cy, 0.0, &text);
        self.marks.push(Mark::Text { origin: Point::new(x.round(), y), text, ink });
    }

    fn shows(&mut self, field: Field, shown: Shown) {
        self.marks.push(Mark::Shown { field, shown });
    }

    fn tab_width(&self) -> f32 {
        self.cx.styles.card.tab_gap + self.cx.styles.table.partial_tab_w
    }

    fn tab(&mut self, x: f32, cy: f32) {
        let tab = &self.cx.styles.table;
        let top = (cy - f32::midpoint(tab.partial_tab_h, 0.0)).round().min(self.band.1 - tab.partial_tab_h).max(self.band.0);
        let rect = Rect::from_size(x, top, tab.partial_tab_w, tab.partial_tab_h);
        let radius = self.cx.radius(RadiusRole::Mark).min(tab.partial_tab_w);
        self.marks.push(Mark::Hatch { rect, radius });
    }

    fn stub(&mut self, slot: Rect, f: &Formatted, right: bool) -> Rect {
        let stub = missing_stub(slot, f, right, self.cx);
        if let Some(r) = stub.hatch {
            self.marks.push(Mark::Hatch { rect: r, radius: self.cx.radius(self.cx.styles.missing.stub_radius) });
        }
        if let Some((x, text, ink)) = stub.words {
            self.text(x, slot.centre().y, text, ink);
        }
        stub.extent
    }

    fn words(&mut self, (x, width, cy): (f32, f32, f32), f: &Formatted, (font, ink): (TypeRole, Color), field: Field, right: bool) -> (f32, f32) {
        let st = &self.cx.styles.card;
        let ink = if f.look.is_missing() { self.ink(st.missing_ink) } else { ink };
        let width = width.max(0.0);
        let sign = (f.look == Look::AtLeast).then(|| self.cx.shape(AT_LEAST, font, None));
        let lead = sign.as_ref().map_or(0.0, |s| s.width + st.bound_gap);
        let trail = if f.look == Look::Partial { self.tab_width() } else { 0.0 };
        let shaped = self.cx.fit_label(&f.drawn, font, (width - lead - trail).max(0.0));
        if shaped.glyphs.is_empty() {
            let tab = self.cx.styles.table.partial_tab_w;
            if f.look == Look::Figure || f.look == Look::Zero || width < tab {
                return (x, x);
            }
            let at = if right { x + width - tab } else { x };
            self.tab(at, cy);
            self.shows(field, Shown::of(f.look));
            return (at, at + tab);
        }
        let total = lead + shaped.width + trail;
        let x0 = if right { x + width - total } else { x };
        if let Some(s) = sign {
            self.text(x0, cy, s, self.ink(st.bound_ink));
        }
        let end = x0 + lead + shaped.width;
        self.text(x0 + lead, cy, shaped, ink);
        if trail > 0.0 {
            self.tab(end + st.tab_gap, cy);
        }
        self.shows(field, Shown::of(f.look));
        (x0, x0 + total)
    }

    fn figure(&mut self, slot: Rect, f: &Formatted, style: (TypeRole, Color), field: Field, right: bool) -> (f32, f32) {
        if f.look.is_missing() {
            let r = self.stub(slot, f, right);
            self.shows(field, Shown::of(f.look));
            return (r.x0, r.x1);
        }
        self.words((slot.x0, slot.width(), slot.centre().y), f, style, field, right)
    }

    fn art(&mut self, rect: Rect, a: &Art, radius: f32, label: &'static str, field: Field, names: &mut Vec<(&'static str, Arc<str>)>) {
        self.marks.push(Mark::Art { rect, art: a.clone(), radius });
        match unshown(a, self.cx) {
            Some(name) => {
                names.push((label, name));
                self.shows(field, Shown::Missing);
            }
            None => self.shows(field, Shown::Exact),
        }
    }

    fn wedge(&mut self, x: f32, cy: f32, up: bool, ink: Color) {
        let st = &self.cx.styles.card;
        let (w, h) = (st.triangle_width, st.triangle_height);
        let xm = x + f32::midpoint(w, 0.0);
        let (flat, apex) = if up { (cy + f32::midpoint(h, 0.0), cy - f32::midpoint(h, 0.0)) } else { (cy - f32::midpoint(h, 0.0), cy + f32::midpoint(h, 0.0)) };
        self.marks.push(Mark::Wedge { area: Area { x0: x, x1: xm, top0: flat, top1: apex, bottom: flat }, ink });
        self.marks.push(Mark::Wedge { area: Area { x0: xm, x1: x + w, top0: apex, top1: flat, bottom: flat }, ink });
    }
}

pub fn flag(rect: Rect, a: &Art, cx: &Ctx<'_>) -> Vec<Mark> {
    let mut pen = Pen { cx, marks: Vec::new(), band: (rect.y0, rect.y1) };
    let mut names = Vec::new();
    pen.art(rect, a, cx.styles.card.flag_radius, "Flag", Field::Flag, &mut names);
    pen.marks
}

pub fn hero(facts: &HeroFacts<'_>, rect: Rect, cx: &Ctx<'_>) -> HeroDrawn {
    let st = &cx.styles.card;
    let mut pen = Pen { cx, marks: Vec::new(), band: (rect.y0, rect.y1) };
    let (x, y) = (rect.x0, rect.y0);
    let w = (rect.width() - st.hero_gap).max(0.0);
    let x1 = x + w;
    let label = cx.fit_label(facts.label, st.label_font, w);
    pen.text(x, y + st.hero_label_y, label, cx.ink(st.label_ink));
    pen.shows(Field::Label, Shown::Exact);
    let v = facts.value.text();
    let half = f32::midpoint(cx.ty(st.hero_font).line_height, 0.0);
    let figure_y = y + st.hero_figure_y;
    let slot = Rect::new(x, figure_y - half, x1, figure_y + half);
    let _ = pen.figure(slot, v, (st.hero_font, cx.ink(st.hero_ink)), Field::Value, false);
    if let Some(c) = &facts.change {
        let t = c.text();
        let cy = y + st.hero_delta_y;
        let half = f32::midpoint(cx.ty(st.label_font).line_height, 0.0);
        let end = if t.look.is_missing() {
            let r = pen.stub(Rect::new(x, cy - half, x1, cy + half), t, false);
            r.x1
        } else {
            let mut tx = x;
            match c.way() {
                Way::Up => pen.wedge(x, cy, true, cx.ink(st.gain_mark)),
                Way::Down => pen.wedge(x, cy, false, cx.ink(st.loss_mark)),
                Way::Flat => {}
            }
            if c.way() != Way::Flat {
                tx += st.triangle_width + st.triangle_gap;
            }
            let s = cx.fit_label(&t.drawn, st.label_font, (x1 - tx).max(0.0));
            let end = tx + s.width;
            pen.text(tx, cy, s, cx.ink(st.delta_ink));
            end
        };
        pen.shows(Field::Change, Shown::of(t.look));
        let l = cx.shape(&c.label, st.label_font, None);
        if end + st.change_gap + l.width <= x1 {
            pen.text(end + st.change_gap, cy, l, cx.ink(st.change_ink));
        }
    }
    HeroDrawn { marks: pen.marks, spoken: Spoken { name: facts.label.to_owned(), printed: v.drawn.clone(), spoken: facts.speech() } }
}

fn section(s: &SectionFacts<'_>, geo: &Geo, height: f32, cx: &Ctx<'_>) -> DrawnRow {
    let st = &cx.styles.card;
    let mut pen = Pen { cx, marks: Vec::new(), band: (0.0, height) };
    let (x0, x1) = (geo.gutter.0, geo.span.1);
    let cy = f32::midpoint(height, 0.0);
    let (_, mut end) = pen.words((x0, x1 - x0, cy), &text_of(s.title, "Title"), (st.section_font, cx.ink(st.section_ink)), Field::Title, false);
    if let Some(c) = s.count {
        let at = end + st.tally_gap;
        end = pen.words((at, x1 - at, cy), &text_of(c, "Count"), (st.tally_font, cx.ink(st.tally_ink)), Field::Count, false).1;
    }
    let from = end + st.rule_gap;
    if from < x1 {
        let y = cy.round() + f32::midpoint(cx.hairline(), 0.0);
        pen.marks.push(Mark::Line { from: Point::new(from, y), to: Point::new(x1, y), width: cx.hairline(), ink: cx.ink(st.section_rule) });
    }
    DrawnRow { marks: pen.marks, spoken: Spoken { name: s.name(), printed: String::new(), spoken: s.speech() }, unshown: Vec::new() }
}

fn item_meter(row: &mut MeterRow) {
    row.marks.retain(|m| {
        let named = matches!(m, MeterMark::Shown { field: MeterField::Name | MeterField::Pair | MeterField::Sub | MeterField::Art | MeterField::PairArt, .. });
        let empty = matches!(m, MeterMark::Text { text, .. } if text.glyphs.is_empty());
        !named && !empty
    });
}

fn state_mark(pen: &mut Pen<'_, '_>, (x, w, cy): (f32, f32, f32), mark: StateMark, f: &Formatted) {
    let cx = pen.cx;
    let st = &cx.styles.card;
    let rect = Rect::from_size(x, (cy - f32::midpoint(st.state_dot, 0.0)).round(), st.state_dot, st.state_dot);
    let radius = f32::midpoint(st.state_dot, 0.0);
    match mark {
        StateMark::Running => pen.marks.push(Mark::Fill { rect, radius, ink: cx.ink(st.running_mark) }),
        StateMark::Done => pen.marks.push(Mark::Fill { rect, radius, ink: cx.ink(st.done_mark) }),
        StateMark::Waiting => pen.marks.push(Mark::Ring { rect, width: st.state_ring, ink: cx.ink(st.waiting_mark) }),
        StateMark::Ended => pen.marks.push(Mark::Ring { rect, width: st.state_ring, ink: cx.ink(st.ended_mark) }),
    }
    let lead = st.state_dot + st.state_gap;
    let _ = pen.words((x + lead, w - lead, cy), f, (st.state_font, cx.ink(st.state_ink)), Field::State, false);
}

fn columns(name: f32, figure: f32, height: f32) -> Columns {
    Columns { media: (0.0, 0.0), pair: 0.0, name, figure, note: 0.0, height, sub: false, tab: true }
}

pub fn wrapped_title_lines(title: &Formatted, font: TypeRole, width: f32, cx: &Ctx<'_>) -> Option<Vec<ShapedText>> {
    let st = &cx.styles.card;
    if title.look.is_missing() || title.look == Look::AtLeast || !title.drawn.contains(' ') {
        return None;
    }
    let trail = if title.look == Look::Partial { st.tab_gap + cx.styles.table.partial_tab_w } else { 0.0 };
    let avail = (width - trail).max(0.0);
    if avail <= 0.0 || cx.text.width(&title.drawn, &cx.ty(font)) <= avail {
        return None;
    }
    let lines = cx.wrap_clamped(&title.drawn, font, avail, st.title_max_lines_count as usize);
    (lines.len() > 1).then_some(lines)
}

fn item(i: &mut ItemFacts<'_>, later: Option<&widget_meter::Facts<'_>>, (spec, meter_spec): (&CardSpec, &widget_meter::MeterSpec), geo: &Geo, height: f32, cx: &Ctx<'_>) -> DrawnRow {
    let st = &cx.styles.card;
    let mut pen = Pen { cx, marks: Vec::new(), band: (0.0, height) };
    let mut names = Vec::new();
    let mid = f32::midpoint(height, 0.0);
    let centred = |h: f32| (mid - f32::midpoint(h, 0.0)).round();
    let shift = if geo.date.is_some() && i.date.is_none() { -(geo.date_w + st.date_gap) } else { 0.0 };
    if let (Some(x), Some(d)) = (geo.date, i.date) {
        let t = d.text();
        let _ = pen.figure(Rect::new(x, 0.0, x + geo.date_w, height), &t, (st.date_font, cx.ink(st.date_ink)), Field::Date, false);
    }
    if let (Some((x, inset)), Some(a)) = (geo.flag, i.flag) {
        pen.art(Rect::from_size(x + inset, centred(st.item_flag_h), st.item_flag_w, st.item_flag_h), a, st.flag_radius, "Flag", Field::RowFlag, &mut names);
    }
    if let (Some((x, size)), Some(a)) = (geo.art, i.art) {
        pen.art(Rect::from_size(x + shift, centred(size.1), size.0, size.1), a, st.art_radius, "Picture", Field::Art, &mut names);
    }
    let (tx, tw) = (geo.title.0 + shift, geo.title.1 - shift);
    let ended = matches!(i.state, Some((StateMark::Ended, _)));
    let font = if spec.strong { st.title_strong_font } else { st.title_font };
    let ink = cx.ink(if ended { st.muted_ink } else { st.title_ink });
    let folded = if geo.compact { i.place } else { None };
    let two = i.sub.is_some() || i.sub_art.is_some() || folded.is_some();
    let title_fmt = text_of(i.title, "Name");
    let sy = if let Some(lines) = wrapped_title_lines(&title_fmt, font, tw, cx) {
        let title_lh = cx.ty(font).line_height;
        let sub_lh = cx.ty(st.sub_font).line_height;
        let n = lines.len();
        let titles_h = n as f32 * title_lh + n.saturating_sub(1) as f32 * st.wrap_line_gap;
        let block_h = if two { titles_h + st.wrap_line_gap + sub_lh } else { titles_h };
        let y0 = f32::midpoint((height - block_h).max(0.0), 0.0);
        let mut last_end = tx;
        let mut last_cy = mid;
        for (k, line) in lines.into_iter().enumerate() {
            let cy = y0 + f32::midpoint(title_lh, 0.0) + k as f32 * (title_lh + st.wrap_line_gap);
            last_end = tx + line.width;
            last_cy = cy;
            pen.text(tx, cy, line, ink);
        }
        if title_fmt.look == Look::Partial {
            pen.tab(last_end + st.tab_gap, last_cy);
        }
        pen.shows(Field::Title, Shown::of(title_fmt.look));
        y0 + titles_h + st.wrap_line_gap + f32::midpoint(sub_lh, 0.0)
    } else {
        let ty = if two { mid - st.title_up } else { mid };
        let _ = pen.words((tx, tw, ty), &title_fmt, (font, ink), Field::Title, false);
        mid + st.sub_down
    };
    if two {
        let mut sx = tx;
        if let Some(a) = i.sub_art {
            pen.art(Rect::from_size(sx, (sy - f32::midpoint(st.sub_flag_h, 0.0)).round(), st.sub_flag_w, st.sub_flag_h), a, st.flag_radius, "Owner flag", Field::SubArt, &mut names);
            sx += st.sub_flag_w + st.sub_flag_gap;
        }
        if let Some(s) = i.sub {
            sx = pen.words((sx, tx + tw - sx, sy), &text_of(s, "Detail"), (st.sub_font, cx.ink(st.sub_ink)), Field::Sub, false).1 + st.sub_flag_gap;
        }
        if let Some(p) = folded {
            let _ = pen.words((sx, tx + tw - sx, sy), &text_of(p, "Place"), (st.sub_font, cx.ink(st.place_ink)), Field::Place, false);
        }
    }
    if let (Some((px, pw)), Some(p)) = (geo.place, i.place) {
        let _ = pen.words((px, pw, mid), &text_of(p, "Place"), (st.place_font, cx.ink(st.place_ink)), Field::Place, false);
    }
    let mut printed = String::new();
    if let (Some(span), Some(m)) = (geo.meter, i.meter.as_mut()) {
        let mut row = place(m, later, span, &columns(0.0, geo.item_meter_figure, height), meter_spec, cx);
        item_meter(&mut row);
        printed.clone_from(&row.spoken.printed);
        pen.marks.push(Mark::Meter(row));
    }
    if let (Some((fx, fw)), Some(f)) = (geo.figure, i.figure_text()) {
        let _ = pen.figure(Rect::new(fx, 0.0, fx + fw, height), &f, (st.figure_font, cx.ink(st.figure_ink)), Field::Figure, true);
        printed = f.drawn;
    }
    if let (Some((sx, sw)), Some((mark, words))) = (geo.state, i.state) {
        state_mark(&mut pen, (sx, sw, mid), mark, &text_of(words, "State"));
    }
    let y = height - f32::midpoint(cx.hairline(), 0.0);
    pen.marks.push(Mark::Line { from: Point::new(geo.gutter.0, y), to: Point::new(geo.span.1, y), width: cx.hairline(), ink: cx.ink(st.item_divider) });
    i.unshown.clone_from(&names);
    DrawnRow { marks: pen.marks, spoken: Spoken { name: i.name(), printed, spoken: i.speech() }, unshown: names }
}

fn gutter(pen: &mut Pen<'_, '_>, g: Option<&widget_core::TextValue>, geo: &Geo, cy: f32) {
    let st = &pen.cx.styles.card;
    if let Some(g) = g {
        let style = (st.gutter_font, pen.cx.ink(st.gutter_ink));
        let _ = pen.words((geo.gutter.0, geo.gutter.1 - geo.gutter.0, cy), &text_of(g, "Label"), style, Field::Gutter, false);
    }
}

fn fit(l: &ListFacts<'_>, room: f32, cx: &Ctx<'_>) -> usize {
    let font = cx.ty(cx.styles.card.list_font);
    let n = l.items.len();
    if cx.text.width(&l.items_text(n), &font) <= room {
        return n;
    }
    let (mut lo, mut hi) = (1usize, n);
    while lo + 1 < hi {
        let mid = lo + (hi - lo) / (1 + 1);
        if cx.text.width(&l.items_text(mid), &font) <= room { lo = mid } else { hi = mid }
    }
    lo
}

fn list(l: &ListFacts<'_>, geo: &Geo, height: f32, cx: &Ctx<'_>) -> DrawnRow {
    let st = &cx.styles.card;
    let m = &cx.styles.missing;
    let mut pen = Pen { cx, marks: Vec::new(), band: (0.0, height) };
    let cy = f32::midpoint(height, 0.0);
    gutter(&mut pen, l.gutter, geo, cy);
    let (x, x1) = geo.span;
    let missing = l.missing();
    let partly = l.items.iter().any(|t| !matches!(t, widget_core::TextValue::Known(_)));
    if l.items.is_empty() {
        match &missing {
            Some(f) => {
                let _ = pen.stub(Rect::new(x, 0.0, x1, height), f, false);
                pen.shows(Field::Items, Shown::of(f.look));
            }
            None => {
                let _ = pen.words((x, x1 - x, cy), &text_of(l.none, "None"), (st.list_font, cx.ink(st.none_ink)), Field::Items, false);
            }
        }
    } else {
        let reserve = if missing.is_some() { m.stub_width + m.gap } else if partly { pen.tab_width() } else { 0.0 };
        let room = (x1 - x - reserve).max(0.0);
        let shown = fit(l, room, cx);
        let text = cx.fit_label(&l.items_text(shown), st.list_font, room);
        let end = x + text.width;
        pen.text(x, cy, text, cx.ink(st.list_ink));
        match &missing {
            Some(f) => {
                let _ = pen.stub(Rect::new(end + m.gap, 0.0, x1, height), f, false);
                pen.shows(Field::Items, Shown::Partial);
            }
            None if partly => {
                pen.tab(end + st.tab_gap, cy);
                pen.shows(Field::Items, Shown::Partial);
            }
            None => pen.shows(Field::Items, Shown::Exact),
        }
    }
    DrawnRow { marks: pen.marks, spoken: Spoken { name: l.label(), printed: String::new(), spoken: l.speech() }, unshown: Vec::new() }
}

fn meter_row(r: &mut MeterRowFacts<'_>, later: Option<&widget_meter::Facts<'_>>, meter_spec: &widget_meter::MeterSpec, geo: &Geo, height: f32, cx: &Ctx<'_>) -> DrawnRow {
    let st = &cx.styles.card;
    let mut pen = Pen { cx, marks: Vec::new(), band: (0.0, height) };
    gutter(&mut pen, r.gutter, geo, f32::midpoint(height, 0.0));
    let (x0, x1) = geo.span;
    let m = &r.meter;
    let presence = Presence { media: m.picture.is_some() || m.pair_picture.is_some(), pair: m.pair.is_some(), sub: false, note: m.note.is_some() };
    let own = Columns::fit(presence, 0.0, geo.meter_room, meter_spec, cx);
    let fits = if own.media.1 > height { height / own.media.1 } else { 1.0 };
    let media = (own.media.0 * fits, own.media.1 * fits);
    let ms = &cx.styles.meter;
    let beside = |w: f32, gap: f32| if w > 0.0 { w + gap } else { 0.0 };
    let room = (x1 - x0) - beside(media.0, ms.media_gap) - beside(own.pair, ms.media_gap) - beside(own.note, ms.note_gap) - ms.name_gap - ms.figure_gap - geo.meter_figure - ms.track_min;
    let name = st.meter_name.min(((x1 - x0) * st.meter_name_ratio).round()).min(room).max(0.0);
    let columns = Columns { media, pair: own.pair, note: own.note, ..columns(name, geo.meter_figure, height) };
    let row = place(&mut r.meter, later, (x0, x1), &columns, meter_spec, cx);
    let printed = row.spoken.printed.clone();
    let unshown = row.unshown.iter().map(|a| (crate::facts::picture_label(), a.clone())).collect();
    pen.marks.push(Mark::Meter(row));
    DrawnRow { marks: pen.marks, spoken: Spoken { name: r.name(), printed, spoken: r.speech() }, unshown }
}

pub fn row(f: &mut RowFacts<'_>, later: Option<&widget_meter::Facts<'_>>, spec: &CardSpec, meter_spec: &widget_meter::MeterSpec, geo: &Geo, height: f32, cx: &Ctx<'_>) -> DrawnRow {
    match f {
        RowFacts::Section(s) => section(s, geo, height, cx),
        RowFacts::Item(i) => item(i, later, (spec, meter_spec), geo, height, cx),
        RowFacts::List(l) => list(l, geo, height, cx),
        RowFacts::Meter(m) => meter_row(m, later, meter_spec, geo, height, cx),
    }
}
