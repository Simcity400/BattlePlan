use std::sync::Arc;

use scene_marks::{Area, Color, Point, Rect, ShapedText};
use scene_style::{ColourRole, TypeRole};
use widget_core::art::unshown;
use widget_core::ctx::{Ctx, baseline};
use widget_core::icons::Icon;
use widget_core::paint::missing_stub;
use widget_core::{Art, Drawn, Formatted, Shown, TextValue};
use crate::meter::row::{Columns, Field as MeterField, Mark as MeterMark, Presence, Row as MeterRow, place};

use crate::facts::{HeroFacts, ItemFacts, ListFacts, MeterRowFacts, ProfileFacts, RowFacts, SectionFacts, Way, text_of};
use crate::layout::{Geo, Size, Slot};
use crate::model::{CardSpec, HeroLook, ItemLook, StateMark};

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
    Portrait,
}

impl Field {
    pub fn of(self) -> widget_core::tooltip::Of {
        match self {
            Field::Title | Field::Label => widget_core::tooltip::Of::name(),
            Field::Sub => widget_core::tooltip::Of::sub(),
            other => widget_core::tooltip::Of::field(other.name()),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Field::Flag => "flag",
            Field::Label => "label",
            Field::Value => widget_models::card::facts::FACT_HERO_FIGURE,
            Field::Change => widget_models::card::facts::FACT_CHANGE,
            Field::Title => "title",
            Field::Count => "count",
            Field::Sub => "sub",
            Field::SubArt => "owner flag",
            Field::RowFlag => "row flag",
            Field::Art => "art",
            Field::Date => widget_models::card::facts::FACT_DATE,
            Field::Place => widget_models::card::facts::FACT_PLACE,
            Field::Figure => widget_models::card::facts::FACT_FIGURE,
            Field::State => widget_models::card::facts::FACT_STATE,
            Field::Gutter => "gutter",
            Field::Items => "items",
            Field::Portrait => "portrait",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    Text { origin: Point, text: ShapedText, ink: Color },
    Fill { rect: Rect, radius: f32, ink: Color },
    Ring { rect: Rect, width: f32, ink: Color },
    Line { from: Point, to: Point, width: f32, ink: Color },
    Art { rect: Rect, art: Art, radius: f32 },
    Emblem { rect: Rect, art: Art },
    Icon { rect: Rect, icon: Icon, ink: Color },
    Wedge { area: Area, ink: Color },
    Flip(Option<(Point, f32)>),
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
    pub said: widget_core::tooltip::Seen,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrawnRow {
    pub marks: Vec<Mark>,
    pub spoken: Spoken,
    pub unshown: Vec<(&'static str, Arc<str>)>,
    pub said: widget_core::tooltip::Seen,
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
    said: widget_core::tooltip::Seen,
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

    fn stub(&mut self, slot: Rect, f: &Formatted, right: bool) -> Rect {
        let stub = missing_stub(slot, f, right, self.cx);
        if let Some((x, text, ink)) = stub.words {
            self.text(x, slot.centre().y, text, ink);
        }
        stub.extent
    }

    fn words(&mut self, (x, width, cy): (f32, f32, f32), f: &Formatted, (font, ink): (TypeRole, Color), field: Field, right: bool) -> (f32, f32) {
        let st = &self.cx.styles.card;
        let ink = if f.look.is_missing() { self.ink(st.missing_ink) } else { ink };
        let shaped = self.cx.fit_whole(&f.drawn, font, width);
        if shaped.glyphs.is_empty() {
            if f.look.is_missing() {
                self.shows(field, Shown::of(f.look));
            }
            return (x, x);
        }
        if !shaped.truncated {
            self.said.shows(field.of(), f.drawn.clone());
        }
        let total = shaped.width;
        let x0 = if right { x + width - total } else { x };
        self.text(x0, cy, shaped, ink);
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

    fn picture(&mut self, rect: Rect, a: &Art, plate: bool, names: &mut Vec<(&'static str, Arc<str>)>) {
        let st = &self.cx.styles.card;
        if !plate {
            self.art(rect, a, st.art_radius, "Picture", Field::Art, names);
            return;
        }
        let f = &self.cx.styles.frame;
        let ink = widget_core::ctx::mix(self.cx.ink(f.art_plate), self.cx.ink(ColourRole::SurfaceCanvas), st.art_plate_canvas_opacity);
        self.marks.push(Mark::Fill { rect, radius: f.art_plate_radius, ink });
        self.art(rect, a, f.art_plate_radius, "Picture", Field::Art, names);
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
        let (flat, apex) = (cy + f32::midpoint(h, 0.0), cy - f32::midpoint(h, 0.0));
        self.marks.push(Mark::Flip(Some((Point::new(xm, cy), if up { 1.0 } else { -1.0 }))));
        self.marks.push(Mark::Wedge { area: Area { x0: x, x1: xm, top0: flat, top1: apex, bottom: flat }, ink });
        self.marks.push(Mark::Wedge { area: Area { x0: xm, x1: x + w, top0: apex, top1: flat, bottom: flat }, ink });
        self.marks.push(Mark::Flip(None));
    }

    fn state(&mut self, (x, w, cy): (f32, f32, f32), mark: StateMark, f: &Formatted) {
        let cx = self.cx;
        let st = &cx.styles.card;
        let rect = Rect::from_size(x, (cy - f32::midpoint(st.state_dot, 0.0)).round(), st.state_dot, st.state_dot);
        let radius = f32::midpoint(st.state_dot, 0.0);
        match mark {
            StateMark::Running => self.marks.push(Mark::Fill { rect, radius, ink: cx.ink(st.running_mark) }),
            StateMark::Done => self.marks.push(Mark::Fill { rect, radius, ink: cx.ink(st.done_mark) }),
            StateMark::Waiting => self.marks.push(Mark::Ring { rect, width: st.state_ring, ink: cx.ink(st.waiting_mark) }),
            StateMark::Ended => self.marks.push(Mark::Ring { rect, width: st.state_ring, ink: cx.ink(st.ended_mark) }),
        }
        let lead = st.state_dot + st.state_gap;
        let ink = if mark == StateMark::Ended { st.ended_mark } else { st.state_ink };
        let _ = self.words((x + lead, w - lead, cy), f, (st.state_font, cx.ink(ink)), Field::State, false);
    }

    fn divider(&mut self, (x0, x1): (f32, f32), height: f32) {
        let cx = self.cx;
        let y = height - f32::midpoint(cx.hairline(), 0.0);
        self.marks.push(Mark::Line { from: Point::new(x0, y), to: Point::new(x1, y), width: cx.hairline(), ink: cx.ink(cx.styles.card.item_divider) });
    }
}

pub fn flag(rect: Rect, a: &Art, cx: &Ctx<'_>) -> Vec<Mark> {
    let mut pen = Pen { cx, marks: Vec::new(), said: widget_core::tooltip::Seen::new() };
    let mut names = Vec::new();
    pen.art(rect, a, widget_core::art::flag_radius(cx), "Flag", Field::Flag, &mut names);
    pen.marks
}

pub(crate) fn profile_meter(model: &crate::model::CardModel, next: Option<&crate::model::CardModel>, key: &widget_core::model::RowKey, (span, open): (Rect, bool), cx: &Ctx<'_>) -> Vec<Mark> {
    let st = &cx.styles.card;
    let cols = crate::meter::Cols::of(&model.meters.rows);
    let Some(j) = model.meters.rows.position(key) else { return Vec::new() };
    let mut facts = crate::meter::compose(&model.meters.rows, &cols, &model.meters.spec.0, j);
    let next_cols = next.map(|n| crate::meter::Cols::of(&n.meters.rows));
    let later = next.zip(next_cols.as_ref()).and_then(|(n, c)| n.meters.rows.position(key).map(|k| crate::meter::compose(&n.meters.rows, c, &n.meters.spec.0, k)));
    let mut pen = Pen { cx, marks: Vec::new(), said: widget_core::tooltip::Seen::new() };
    let cy = span.centre().y;
    let mut x = span.x0;
    if let Some(label) = facts.name {
        let (_, end) = pen.words((x, span.width(), cy), &text_of(label, "Name"), (st.sub_font, cx.ink(st.label_ink)), Field::Label, false);
        x = end + st.profile_gap;
    }
    let figure = crate::meter::row::figure_width(&facts, cx).ceil();
    let mut row = place(&mut facts, later.as_ref(), (x, span.x1), &Columns { open, ..columns(0.0, figure, cy + cy) }, &model.meters.spec.0, cx);
    item_meter(&mut row);
    pen.marks.push(Mark::Meter(row));
    pen.marks
}

pub fn profile(p: &ProfileFacts<'_>, rect: Rect, battles: Option<(f32, f32)>, (pw, ph): (f32, f32), size: Size, cx: &Ctx<'_>) -> HeroDrawn {
    let st = &cx.styles.card;
    let mut pen = Pen { cx, marks: Vec::new(), said: widget_core::tooltip::Seen::new() };
    let mut names = Vec::new();
    let mut x = rect.x0;
    if let Some(a) = p.art {
        pen.art(Rect::from_size(x, rect.y0, pw, ph), a, st.art_radius, "Portrait", Field::Portrait, &mut names);
    }
    x += pw + st.profile_gap;
    let width = (rect.x1 - x).max(0.0);
    let (name_lh, sub_lh, state_lh) = (cx.ty(st.profile_font).line_height, cx.ty(st.sub_font).line_height, cx.ty(st.state_font).line_height);
    let has_sub = p.sub.is_some() || p.sub_art.is_some();
    let block = name_lh + if has_sub { sub_lh } else { 0.0 } + if p.state.is_some() { state_lh } else { 0.0 };
    let mut y = rect.y0 + f32::midpoint(ph, -block).max(0.0).round();
    let name = text_of(p.name, "Name");
    let _ = pen.words((x, width, y + f32::midpoint(name_lh, 0.0)), &name, (st.profile_font, cx.ink(st.title_ink)), Field::Title, false);
    y += name_lh;
    if has_sub {
        let cy = y + f32::midpoint(sub_lh, 0.0);
        let mut sx = x;
        let words = p.sub.map(|s| text_of(s, "Detail"));
        let (rank, rest) = match words.as_ref().map(|w| w.drawn.split_once(crate::facts::SUB_JOIN)) {
            Some(Some((rank, rest))) if p.sub_art.is_some() && size > Size::Tiny => (Some(rank.to_owned()), Some(rest.to_owned())),
            _ => (None, None),
        };
        match (rank, rest, &words) {
            (Some(rank), Some(rest), Some(w)) => {
                let r = Formatted { drawn: format!("{rank}{}", crate::facts::SUB_JOIN), ..w.clone() };
                sx = pen.words((sx, x + width - sx, cy), &r, (st.sub_font, cx.ink(st.sub_tertiary_ink)), Field::Sub, false).1;
                if let Some(a) = p.sub_art {
                    pen.art(Rect::from_size(sx, (cy - f32::midpoint(st.profile_flag_h, 0.0)).round(), st.profile_flag_w, st.profile_flag_h), a, widget_core::art::flag_radius(cx), "Owner flag", Field::SubArt, &mut names);
                    sx += st.profile_flag_w + st.sub_flag_gap;
                }
                let rest = Formatted { drawn: rest, ..w.clone() };
                let _ = pen.words((sx, x + width - sx, cy), &rest, (st.sub_font, cx.ink(st.sub_tertiary_ink)), Field::Sub, false);
            }
            (_, _, Some(w)) => {
                let _ = pen.words((sx, x + width - sx, cy), w, (st.sub_font, cx.ink(st.sub_tertiary_ink)), Field::Sub, false);
            }
            _ => {}
        }
        y += sub_lh;
    }
    if let Some((mark, words)) = p.state {
        pen.state((x, width, y + f32::midpoint(state_lh, 0.0)), mark, &text_of(words, "State"));
    }
    if let (Some(line), Some((right, by))) = (p.line, battles) {
        let f = text_of(line, "Battles");
        if f.look.is_missing() {
            let _ = pen.stub(Rect::new(rect.x0, by - f32::midpoint(sub_lh, 0.0), right, by + f32::midpoint(sub_lh, 0.0)), &f, true);
            pen.shows(Field::Figure, Shown::of(f.look));
        } else {
            let parts: Vec<(ShapedText, Option<ShapedText>)> = f
                .drawn
                .split(crate::facts::SUB_JOIN)
                .map(|part| {
                    let (figure, word) = part.split_once(' ').unwrap_or((part, ""));
                    (cx.shape(figure, st.battle_font, None), (!word.is_empty()).then(|| cx.shape(word, st.battle_word_font, None)))
                })
                .collect();
            let total: f32 = parts.iter().map(|(n, w)| n.width + w.as_ref().map_or(0.0, |w| st.battle_word_gap + w.width)).sum::<f32>() + st.battle_gap * parts.len().saturating_sub(1) as f32;
            let mut lx = right - total;
            for (figure, word) in parts {
                let w = figure.width;
                pen.text(lx, by, figure, cx.ink(st.battle_ink));
                lx += w;
                if let Some(word) = word {
                    lx += st.battle_word_gap;
                    let w = word.width;
                    pen.text(lx, by, word, cx.ink(st.battle_word_ink));
                    lx += w;
                }
                lx += st.battle_gap;
            }
            pen.shows(Field::Figure, Shown::of(f.look));
        }
    }
    let spoken = Spoken { name: name.spoken.clone(), printed: String::new(), spoken: p.speech() };
    HeroDrawn { marks: pen.marks, spoken, said: pen.said }
}

pub(crate) fn battles_width(line: &TextValue, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.card;
    let f = text_of(line, "Battles");
    if f.look.is_missing() {
        return cx.text.width(&f.drawn, &cx.ty(cx.styles.missing.not_applicable_font));
    }
    let parts: Vec<&str> = f.drawn.split(crate::facts::SUB_JOIN).collect();
    let words: f32 = parts
        .iter()
        .map(|part| {
            let (figure, word) = part.split_once(' ').unwrap_or((part, ""));
            cx.text.width(figure, &cx.ty(st.battle_font)) + if word.is_empty() { 0.0 } else { st.battle_word_gap + cx.text.width(word, &cx.ty(st.battle_word_font)) }
        })
        .sum();
    (words + st.battle_gap * parts.len().saturating_sub(1) as f32).ceil()
}

pub fn hero(facts: &HeroFacts<'_>, rect: Rect, size: Size, expanded: bool, cx: &Ctx<'_>) -> HeroDrawn {
    match facts.look {
        HeroLook::Figure => figure_hero(facts, rect, cx),
        HeroLook::Reading(icon) => reading_hero(facts, icon, rect, expanded, cx),
        HeroLook::Skill => skill_hero(facts, rect, size, cx),
        HeroLook::Badge => badge_hero(facts, rect, cx),
    }
}

fn reading_hero(facts: &HeroFacts<'_>, icon: Icon, rect: Rect, expanded: bool, cx: &Ctx<'_>) -> HeroDrawn {
    let st = &cx.styles.card;
    let mut pen = Pen { cx, marks: Vec::new(), said: widget_core::tooltip::Seen::new() };
    let value = facts.value.text();
    let label_h = cx.ty(st.label_font).line_height;
    let slot = Rect::new(rect.x0, rect.y0 + label_h, rect.x1, rect.y1 - st.gap);
    let font = if expanded { st.lead_figure_font } else { cx.styles.table.figure_font };
    let _ = pen.figure(slot, value, (font, cx.ink(st.hero_ink)), Field::Value, false);
    let cy = rect.y0 + f32::midpoint(label_h, 0.0);
    let size = st.chevron_size;
    let mut x = rect.x0;
    let room = rect.width() - st.gap;
    if room >= size + st.gap + cx.text.width(facts.label, &cx.ty(st.label_font)) {
        let rect = Rect::from_size(x, (cy - f32::midpoint(size, 0.0)).round(), size, size);
        let ink = if icon == Icon::Play { st.running_mark } else { st.label_ink };
        pen.marks.push(Mark::Icon { rect, icon, ink: cx.ink(ink) });
        x = rect.x1 + st.gap;
    }
    let label = cx.fit_whole(facts.label, st.label_font, (rect.x1 - x - st.gap).max(0.0));
    if !label.truncated && !label.glyphs.is_empty() {
        pen.said.shows(Field::Label.of(), facts.label.to_owned());
    }
    pen.text(x, cy, label, cx.ink(st.label_ink));
    HeroDrawn { marks: pen.marks, spoken: Spoken { name: facts.label.to_owned(), printed: value.drawn.clone(), spoken: facts.speech() }, said: pen.said }
}

fn skill_hero(facts: &HeroFacts<'_>, rect: Rect, size: Size, cx: &Ctx<'_>) -> HeroDrawn {
    let st = &cx.styles.card;
    let mut pen = Pen { cx, marks: Vec::new(), said: widget_core::tooltip::Seen::new() };
    let mut names = Vec::new();
    let (aw, ah) = if size == Size::Tiny { (st.skill_art_tiny_w, st.skill_art_tiny_h) } else { (st.skill_art_w, st.skill_art_h) };
    let cy = rect.centre().y;
    if let Some(a) = facts.art {
        pen.art(Rect::from_size(rect.x0, (cy - f32::midpoint(ah, 0.0)).round(), aw, ah), a, 0.0, "Picture", Field::Art, &mut names);
    }
    let x = rect.x0 + aw + st.skill_number_gap;
    let v = facts.value.text();
    let _ = pen.figure(Rect::new(x, rect.y0, rect.x1, rect.y1), v, (st.skill_font, cx.ink(st.hero_ink)), Field::Value, false);
    HeroDrawn { marks: pen.marks, spoken: Spoken { name: facts.label.to_owned(), printed: v.drawn.clone(), spoken: facts.speech() }, said: pen.said }
}

fn badge_hero(facts: &HeroFacts<'_>, rect: Rect, cx: &Ctx<'_>) -> HeroDrawn {
    let st = &cx.styles.card;
    let mut pen = Pen { cx, marks: Vec::new(), said: widget_core::tooltip::Seen::new() };
    let v = facts.value.text();
    let drawn = facts.art.filter(|a| !widget_core::art::missing(a, cx));
    if let Some(a) = drawn {
        pen.marks.push(Mark::Emblem { rect, art: a.clone() });
    }
    if let Some(a) = facts.art {
        pen.shows(Field::Art, if unshown(a, cx).is_some() { Shown::Missing } else { Shown::Exact });
    }
    if v.look.is_missing() {
        let _ = pen.stub(rect, v, false);
    } else {
        let sprite = drawn.and_then(|a| widget_core::art::fitted(rect, a, cx));
        let on = sprite.unwrap_or(rect);
        let centre = if sprite.is_some() { Point::new(on.x0 + on.width() * st.badge_centre_x_ratio, on.y0 + on.height() * st.badge_centre_y_ratio) } else { on.centre() };
        let shaped = cx.shape(&v.drawn, st.badge_font, None);
        let x = (centre.x - f32::midpoint(shaped.width, 0.0)).round();
        let edge = cx.hairline();
        pen.text(x + edge, centre.y + edge, shaped.clone(), cx.ink(st.badge_edge_ink));
        pen.text(x, centre.y, shaped, cx.ink(st.badge_face_ink));
    }
    pen.shows(Field::Value, Shown::of(v.look));
    HeroDrawn { marks: pen.marks, spoken: Spoken { name: facts.label.to_owned(), printed: v.drawn.clone(), spoken: facts.speech() }, said: pen.said }
}

fn figure_hero(facts: &HeroFacts<'_>, rect: Rect, cx: &Ctx<'_>) -> HeroDrawn {
    let st = &cx.styles.card;
    let mut pen = Pen { cx, marks: Vec::new(), said: widget_core::tooltip::Seen::new() };
    let (x, y) = (rect.x0, rect.y0);
    let w = (rect.width() - st.hero_gap).max(0.0);
    let x1 = x + w;
    let label = cx.fit_whole(facts.label, st.label_font, w);
    if !label.truncated && !label.glyphs.is_empty() {
        pen.said.shows(Field::Label.of(), facts.label.to_owned());
    }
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
            let s = cx.fit_whole(&t.drawn, st.label_font, (x1 - tx).max(0.0));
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
    HeroDrawn { marks: pen.marks, spoken: Spoken { name: facts.label.to_owned(), printed: v.drawn.clone(), spoken: facts.speech() }, said: pen.said }
}

fn figure_edge(geo: &Geo, slot: Slot, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.card;
    let beside = |w: f32| if w > 0.0 { w + st.gap } else { 0.0 };
    slot.x1 - beside(geo.state_w) - beside(geo.date_w)
}

fn section(s: &SectionFacts<'_>, slot: Slot, (folded, ruled): (bool, bool), head: Option<(&str, f32)>, cx: &Ctx<'_>) -> DrawnRow {
    let st = &cx.styles.card;
    let mut pen = Pen { cx, marks: Vec::new(), said: widget_core::tooltip::Seen::new() };
    let (x0, x1) = (slot.x0, slot.x1);
    if ruled {
        pen.marks.push(Mark::Fill { rect: Rect::new(x0.round(), 0.0, x1.round(), cx.hairline()), radius: 0.0, ink: cx.ink(st.section_rule) });
    }
    let cy = f32::midpoint(slot.height, 0.0);
    let quiet = (st.tally_font, cx.ink(st.chevron_ink));
    let head = head.filter(|_| !folded).map(|(words, edge)| (cx.shape(words, st.tally_font, None), edge));
    let right = head.as_ref().map_or(x1, |(t, edge)| edge - t.width - st.tally_gap);
    let count = s.count.map(|c| text_of(c, "Count"));
    let count_w = count.as_ref().map_or(0.0, |c| cx.text.width(&c.drawn, &cx.ty(st.tally_font)) + st.tally_gap);
    let title_room = (right - x0 - count_w - st.fold_gap - st.chevron_size).max(0.0);
    let (_, mut x) = pen.words((x0, title_room, cy), &text_of(s.title, "Title"), (st.section_font, cx.ink(st.section_ink)), Field::Title, false);
    if let Some(c) = &count {
        let (_, end) = pen.words((x + st.tally_gap, (right - x - st.tally_gap).max(0.0), cy), c, quiet, Field::Count, false);
        x = end;
    }
    let chevron = Rect::from_size((x + st.fold_gap).min(x1 - st.chevron_size), (cy - f32::midpoint(st.chevron_size, 0.0)).round(), st.chevron_size, st.chevron_size);
    pen.marks.push(Mark::Icon { rect: chevron, icon: if folded { Icon::ChevronRight } else { Icon::ChevronDown }, ink: cx.ink(st.chevron_ink) });
    if let Some((t, edge)) = head.filter(|(t, edge)| edge - t.width >= chevron.x1 + st.tally_gap) {
        pen.text(edge - t.width, cy, t, quiet.1);
    }
    DrawnRow { marks: pen.marks, spoken: Spoken { name: s.name(), printed: String::new(), spoken: s.speech() }, unshown: Vec::new(), said: pen.said }
}

fn item_meter(row: &mut MeterRow) {
    row.marks.retain(|m| {
        let named = matches!(m, MeterMark::Shown { field: MeterField::Name | MeterField::Pair | MeterField::Sub | MeterField::Art | MeterField::PairArt, .. });
        let empty = matches!(m, MeterMark::Text { text, .. } if text.glyphs.is_empty());
        !named && !empty
    });
}

fn bar_only(row: &mut MeterRow) {
    row.marks.retain(|m| matches!(m, MeterMark::Track { .. } | MeterMark::Fill { .. } | MeterMark::Line { .. } | MeterMark::Shown { field: MeterField::Fill | MeterField::Tick(_), .. }));
}

pub(crate) fn lead_bar(geo: &Geo, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.card;
    if geo.notes { st.lead_bar_height.max(cx.styles.meter.track_open_height) } else { st.lead_bar_height }
}

fn bar_span((x0, x1): (f32, f32), figure: f32, cx: &Ctx<'_>) -> (f32, f32) {
    let st = &cx.styles.meter;
    (x0 - st.name_gap, if figure > 0.0 { x1 } else { x1 + st.figure_gap })
}

fn columns(name: f32, figure: f32, height: f32) -> Columns {
    Columns { media: (0.0, 0.0), pair: 0.0, owner: 0.0, name, figure, note: 0.0, height, sub: false, short: false, joined: false, names: widget_core::ctx::FlagSet::Named, chip_names: widget_core::ctx::FlagSet::Named, open: false }
}

pub(crate) fn wrapped_sub_lines(sub: &Formatted, width: f32, cx: &Ctx<'_>) -> Option<Vec<ShapedText>> {
    let st = &cx.styles.card;
    if sub.look.is_missing() || !sub.drawn.contains(' ') || width <= 0.0 || cx.text.width(&sub.drawn, &cx.ty(st.sub_font)) <= width {
        return None;
    }
    let lines = cx.wrap_clamped(&sub.drawn, st.sub_font, width, st.note_max_lines_count as usize);
    (lines.len() > 1).then_some(lines)
}

pub(crate) fn sub_room(geo: &Geo, meter: bool, art: bool, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.card;
    (title_width(geo, meter, cx) - if art { st.sub_flag_w + st.sub_flag_gap } else { 0.0 }).max(0.0)
}

pub(crate) fn wrapped_title_lines(title: &Formatted, font: TypeRole, width: f32, cx: &Ctx<'_>) -> Option<Vec<ShapedText>> {
    let st = &cx.styles.card;
    if title.look.is_missing() || !title.drawn.contains(' ') {
        return None;
    }
    let avail = width.max(0.0);
    if avail <= 0.0 || cx.text.width(&title.drawn, &cx.ty(font)) <= avail {
        return None;
    }
    let lines = cx.wrap_clamped(&title.drawn, font, avail, st.title_max_lines_count as usize);
    (lines.len() > 1).then_some(lines)
}

fn reading_width(geo: &Geo, meter: bool, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.card;
    let gap = |w: f32| if w > 0.0 { w + st.gap } else { 0.0 };
    let meter_w = if meter && !geo.stacked { geo.meter_w + st.gap } else { 0.0 };
    gap(geo.state_w) + gap(geo.date_w) + gap(geo.figure_w) + meter_w
}

fn left_width(geo: &Geo, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.card;
    (if geo.flag { st.item_flag_w + st.gap } else { 0.0 }) + geo.art.map_or(0.0, |(w, _)| w + st.gap)
}

pub(crate) fn title_width(geo: &Geo, meter: bool, cx: &Ctx<'_>) -> f32 {
    (geo.x1 - geo.x0 - geo.cue - left_width(geo, cx) - reading_width(geo, meter, cx)).max(0.0)
}

fn lead(i: &mut ItemFacts<'_>, later: Option<&crate::meter::Facts<'_>>, (spec, meter_spec): (&CardSpec, &crate::meter::MeterSpec), geo: &Geo, slot: Slot, cx: &Ctx<'_>) -> DrawnRow {
    let st = &cx.styles.card;
    let mut pen = Pen { cx, marks: Vec::new(), said: widget_core::tooltip::Seen::new() };
    let mut names = Vec::new();
    let art = crate::layout::lead_art(geo, i.art.is_some(), cx);
    let band = lead_bar(geo, cx);
    let bar = st.lead_bar_gap + band;
    let block_h = slot.height - st.lead_pad_top - st.lead_pad_bottom - bar;
    let mid = st.lead_pad_top + f32::midpoint(block_h, 0.0);
    let mut x = slot.x0;
    if let Some(flag) = i.flag {
        let rect = Rect::from_size(x, (mid - f32::midpoint(st.item_flag_h, 0.0)).round(), st.item_flag_w, st.item_flag_h);
        pen.art(rect, flag, widget_core::art::flag_radius(cx), "Flag", Field::RowFlag, &mut names);
        x += st.item_flag_w + st.lead_gap;
    }
    if let Some(a) = i.art {
        pen.picture(Rect::from_size(x, (mid - f32::midpoint(art, 0.0)).round(), art, art), a, spec.plate, &mut names);
        x += art + st.lead_gap;
    }
    let mut right = slot.x1;
    let mut printed = String::new();
    if let Some(m) = i.meter.as_mut() {
        let p = m.printed();
        let value = m.value.text().clone();
        if value.look.is_missing() {
            let r = pen.stub(Rect::new(right - st.figure_min_width, mid - f32::midpoint(art, 0.0), right, mid + f32::midpoint(art, 0.0)), &value, true);
            right = r.x0 - st.lead_gap;
        } else {
            let shaped = cx.shape(&p.drawn, st.lead_figure_font, None);
            let w = shaped.width;
            pen.text(right - w, mid, shaped, cx.ink(st.hero_ink));
            pen.said.shows(MeterField::Value.of(), p.drawn.clone());
            right -= w.max(cx.text.width(crate::facts::LEAD_PROBE, &cx.ty(st.lead_figure_font))) + st.lead_gap;
        }
        pen.shows(Field::Figure, p.shown);
        printed.clone_from(&p.drawn);
        let top = slot.height - st.lead_pad_bottom - band;
        let span = bar_span((slot.x0, slot.x1), 0.0, cx);
        let later = later.filter(|next| next.name == m.name);
        let mut row = place(m, later, span, &{ let centre = top + f32::midpoint(band, 0.0); Columns { height: centre + centre, open: geo.notes, ..columns(0.0, 0.0, 0.0) } }, meter_spec, cx);
        bar_only(&mut row);
        row.said = widget_core::tooltip::Seen::new();
        pen.marks.push(Mark::Meter(row));
    } else if let Some(f) = i.figure_text() {
        let (start, _) = pen.figure(Rect::new(x, mid - f32::midpoint(art, 0.0), right, mid + f32::midpoint(art, 0.0)), &f, (st.lead_figure_font, cx.ink(st.hero_ink)), Field::Figure, true);
        right = start - st.lead_gap;
        printed = f.drawn;
    }
    let title_lh = cx.ty(st.lead_font).line_height;
    let sub_lh = cx.ty(st.sub_font).line_height;
    let state = i.state.filter(|_| i.meter.is_none());
    let title_y = if i.sub.is_some() || state.is_some() { mid - f32::midpoint(sub_lh, 0.0) } else { mid };
    let sub_y = mid + f32::midpoint(title_lh, 0.0);
    let _ = pen.words((x, right - x, title_y), &text_of(i.title, "Name"), (st.lead_font, cx.ink(st.title_ink)), Field::Title, false);
    if let Some((mark, words)) = state {
        pen.state((x, right - x, sub_y), mark, &text_of(words, "State"));
    } else if let Some(s) = i.sub {
        let _ = pen.words((x, right - x, sub_y), &text_of(s, "Detail"), (st.sub_font, cx.ink(st.sub_tertiary_ink)), Field::Sub, false);
    }
    i.unshown.clone_from(&names);
    DrawnRow { marks: pen.marks, spoken: Spoken { name: i.name(), printed, spoken: i.speech() }, unshown: names, said: pen.said }
}

fn tile(i: &mut ItemFacts<'_>, geo: &Geo, slot: Slot, cx: &Ctx<'_>) -> DrawnRow {
    let st = &cx.styles.card;
    let mut pen = Pen { cx, marks: Vec::new(), said: widget_core::tooltip::Seen::new() };
    let mut names = Vec::new();
    let mid = f32::midpoint(slot.height, 0.0);
    let mut x = slot.x0;
    let marked = i.look == ItemLook::Mark || geo.size == Size::Tiny;
    if let Some(a) = i.flag {
        pen.art(Rect::from_size(x, (mid - f32::midpoint(st.item_flag_h, 0.0)).round(), st.item_flag_w, st.item_flag_h), a, widget_core::art::flag_radius(cx), "Flag", Field::RowFlag, &mut names);
        x += st.item_flag_w + st.tile_gap;
    } else if let Some(a) = i.art {
        pen.art(Rect::from_size(x, (mid - f32::midpoint(st.tile_art_h, 0.0)).round(), st.tile_art_w, st.tile_art_h), a, 0.0, "Picture", Field::Art, &mut names);
        x += st.tile_art_w + st.tile_gap;
    }
    let title = text_of(i.title, "Name");
    let room = slot.x1 - x - st.tile_gap;
    let whole = !i.flag.is_some_and(Art::is_flag) || cx.fit_beside(&title.drawn, st.list_font, room, true, geo.tile_names).is_some();
    if !marked && whole {
        let _ = pen.words((x, room, mid), &title, (st.list_font, cx.ink(st.sub_ink)), Field::Title, false);
    }
    i.unshown.clone_from(&names);
    DrawnRow { marks: pen.marks, spoken: Spoken { name: i.name(), printed: String::new(), spoken: i.speech() }, unshown: names, said: pen.said }
}

fn item(i: &mut ItemFacts<'_>, later: Option<&crate::meter::Facts<'_>>, (spec, meter_spec): (&CardSpec, &crate::meter::MeterSpec), geo: &Geo, (slot, head): (Slot, Option<&str>), cx: &Ctx<'_>) -> DrawnRow {
    match i.look {
        ItemLook::Lead => return lead(i, later, (spec, meter_spec), geo, slot, cx),
        ItemLook::Tile | ItemLook::Mark => return tile(i, geo, slot, cx),
        ItemLook::Row => {}
    }
    let st = &cx.styles.card;
    let has_meter = i.meter.is_some();
    let note = i.tip.filter(|_| geo.notes).map(|n| text_of(n, "Description")).filter(|n| !n.look.is_missing());
    let note_lines = note.as_ref().map(|n| note_lines(n, title_width(geo, has_meter, cx), cx)).unwrap_or_default();
    let note_h = if note_lines.is_empty() { 0.0 } else { note_height(note.as_ref().expect("lines come from a note"), title_width(geo, has_meter, cx), cx) };
    let sub_lh = cx.ty(st.sub_font).line_height;
    let alone = i.place.filter(|_| geo.place).is_none();
    let sub_wrap = i.sub.filter(|_| geo.notes && geo.subs && alone).and_then(|s| wrapped_sub_lines(&text_of(s, "Detail"), sub_room(geo, has_meter, i.sub_art.is_some(), cx), cx));
    let sub_more = sub_wrap.as_ref().map_or(0.0, |l| (l.len() - 1) as f32 * sub_lh);
    let height = slot.height - note_h - sub_more;
    let mut pen = Pen { cx, marks: Vec::new(), said: widget_core::tooltip::Seen::new() };
    let mut names = Vec::new();
    let stacked = has_meter && geo.stacked;
    let mid = if stacked { f32::midpoint(height, 0.0) - st.title_up } else { f32::midpoint(height, 0.0) };
    let centred = |h: f32| (f32::midpoint(height, -h)).round();
    let mut x = slot.x0;
    if geo.flag {
        if let Some(a) = i.flag {
            pen.art(Rect::from_size(x, centred(st.item_flag_h), st.item_flag_w, st.item_flag_h), a, widget_core::art::flag_radius(cx), "Flag", Field::RowFlag, &mut names);
        }
        x += st.item_flag_w + st.gap;
    }
    if let Some(size) = geo.art {
        if let Some(a) = i.art {
            pen.picture(Rect::from_size(x, centred(size.1), size.0, size.1), a, spec.plate, &mut names);
        }
        x += size.0 + st.gap;
    }
    let mut right = slot.x1 - geo.cue;
    if geo.cue > 0.0 && i.detail.is_some_and(|d| cx.offers(d.as_str())) {
        let (cue, ink) = widget_core::paint::drill_cue(cx);
        pen.text(slot.x1 - cue.width, f32::midpoint(height, 0.0), cue, ink);
    }
    let full = f32::midpoint(height, 0.0);
    if geo.state_w > 0.0 {
        if let Some((mark, words)) = i.state {
            pen.state((right - geo.state_w, geo.state_w, full), mark, &text_of(words, "State"));
        }
        right -= geo.state_w + st.gap;
    }
    let date_below = geo.subs && i.sub.is_some() && spec.plate && geo.size <= Size::Compressed && i.meter.is_none();
    if geo.date_w > 0.0 {
        if let Some(d) = i.date {
            let text = if geo.date_short { d.short() } else { d.text() };
            let top = if date_below { mid + st.sub_down - f32::midpoint(sub_lh, 0.0) } else { 0.0 };
            let bottom = if date_below { top + sub_lh } else { height };
            let _ = pen.figure(Rect::new(right - geo.date_w, top, right, bottom), &text, (st.date_font, cx.ink(st.date_ink)), Field::Date, true);
        }
        right -= geo.date_w + st.gap;
    }
    let mut printed = String::new();
    if geo.figure_w > 0.0 {
        if let Some(f) = i.figure_shown(head.is_some()) {
            let _ = pen.figure(Rect::new(right - geo.figure_w, 0.0, right, height), &f, (st.figure_font, cx.ink(st.figure_ink)), Field::Figure, true);
            printed = f.drawn;
            right -= geo.figure_w + st.gap;
        }
    }
    let title_x1 = if let Some(m) = i.meter.as_mut() {
        if stacked {
            let bar_y = height - st.lead_pad_bottom - f32::midpoint(lead_bar(geo, cx) - cx.styles.meter.track_height.min(lead_bar(geo, cx)), 0.0);
            let span = bar_span((x, right), geo.item_meter_figure, cx);
            let mut row = place(m, later, span, &Columns { open: geo.notes, ..columns(0.0, geo.item_meter_figure, bar_y + bar_y) }, meter_spec, cx);
            item_meter(&mut row);
            pen.said.extend(&row.said);
            if printed.is_empty() {
                printed.clone_from(&row.spoken.printed);
            }
            pen.marks.push(Mark::Meter(row));
            right
        } else {
            let span = (right - geo.meter_w, right);
            let mut row = place(m, later, span, &Columns { open: geo.notes, ..columns(0.0, geo.item_meter_figure, height) }, meter_spec, cx);
            item_meter(&mut row);
            pen.said.extend(&row.said);
            if printed.is_empty() {
                printed.clone_from(&row.spoken.printed);
            }
            pen.marks.push(Mark::Meter(row));
            span.0 - st.gap
        }
    } else {
        right
    };
    let tw = (title_x1 - x).max(0.0);
    let title_width = if date_below && geo.date_w > 0.0 { tw + geo.date_w + st.gap } else { tw };
    let ended = matches!(i.state, Some((StateMark::Ended, _)));
    let font = st.title_font;
    let ink = cx.ink(if ended { st.muted_ink } else { st.title_ink });
    let place_line = i.place.filter(|_| geo.place);
    let two = geo.subs && (i.sub.is_some() || i.sub_art.is_some() || place_line.is_some());
    let title_fmt = text_of(i.title, "Name");
    let sy = if let Some(lines) = wrapped_title_lines(&title_fmt, font, tw, cx).filter(|_| geo.size > Size::Compressed) {
        let title_lh = cx.ty(font).line_height;
        let n = lines.len();
        let titles_h = n as f32 * title_lh + n.saturating_sub(1) as f32 * st.wrap_line_gap;
        let block_h = if two { titles_h + st.wrap_line_gap + sub_lh } else { titles_h };
        let y0 = mid - f32::midpoint(block_h, 0.0);
        if lines.last().is_some_and(|line| !line.truncated) {
            pen.said.shows(Field::Title.of(), title_fmt.drawn.clone());
        }
        for (k, line) in lines.into_iter().enumerate() {
            let cy = y0 + f32::midpoint(title_lh, 0.0) + k as f32 * (title_lh + st.wrap_line_gap);
            pen.text(x, cy, line, ink);
        }
        pen.shows(Field::Title, Shown::of(title_fmt.look));
        y0 + titles_h + st.wrap_line_gap + f32::midpoint(sub_lh, 0.0)
    } else {
        let ty = if two { mid - st.title_up } else { mid };
        let _ = pen.words((x, title_width, ty), &title_fmt, (font, ink), Field::Title, false);
        mid + st.sub_down
    };
    if two {
        let mut sx = x;
        let sub_ink = cx.ink(st.sub_tertiary_ink);
        if let Some(a) = i.sub_art {
            pen.art(Rect::from_size(sx, (sy - f32::midpoint(st.sub_flag_h, 0.0)).round(), st.sub_flag_w, st.sub_flag_h), a, widget_core::art::flag_radius(cx), "Owner flag", Field::SubArt, &mut names);
            sx += st.sub_flag_w + st.sub_flag_gap;
        }
        let joined = match (i.sub.map(|s| text_of(s, "Detail")), place_line.map(|p| text_of(p, "Place"))) {
            (Some(s), Some(p)) if !s.look.is_missing() && !p.look.is_missing() => Some((Formatted { drawn: format!("{}{}{}", s.drawn, crate::facts::SUB_JOIN, p.drawn), ..s }, Field::Sub)),
            (Some(s), _) => Some((s, Field::Sub)),
            (None, Some(p)) => Some((p, Field::Place)),
            (None, None) => None,
        };
        if let (Some(lines), Some((f, _))) = (sub_wrap, &joined) {
            if lines.last().is_some_and(|line| !line.truncated) {
                pen.said.shows(Field::Sub.of(), f.drawn.clone());
            }
            for (k, line) in lines.into_iter().enumerate() {
                pen.text(sx, sy + k as f32 * sub_lh, line, sub_ink);
            }
            pen.shows(Field::Sub, Shown::of(f.look));
        } else if let Some((f, field)) = &joined {
            let _ = pen.words((sx, x + tw - sx, sy), f, (st.sub_font, sub_ink), *field, false);
        }
        if let (Some((f, Field::Sub)), Some(sub), Some(place)) = (&joined, i.sub, place_line)
            && pen.said.has(&Field::Sub.of(), &f.drawn)
        {
            pen.said.shows(Field::Sub.of(), text_of(sub, "Detail").drawn);
            pen.said.shows(Field::Place.of(), text_of(place, "Place").drawn);
            pen.shows(Field::Place, Shown::Exact);
        }
    }
    for (k, line) in note_lines.into_iter().enumerate() {
        pen.text(x, height + sub_more + f32::midpoint(sub_lh, 0.0) + k as f32 * sub_lh, line, cx.ink(st.sub_ink));
    }
    pen.divider((slot.x0, slot.x1), slot.height);
    i.unshown.clone_from(&names);
    DrawnRow { marks: pen.marks, spoken: Spoken { name: i.name(), printed, spoken: i.speech() }, unshown: names, said: pen.said }
}

fn note_lines(note: &Formatted, width: f32, cx: &Ctx<'_>) -> Vec<ShapedText> {
    let st = &cx.styles.card;
    if width <= 0.0 || note.drawn.is_empty() {
        return Vec::new();
    }
    cx.wrap_clamped(&note.drawn, st.sub_font, width, st.note_max_lines_count as usize)
}

pub(crate) fn note_height(note: &Formatted, width: f32, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.card;
    let lines = note_lines(note, width, cx).len();
    if lines == 0 { 0.0 } else { (lines as f32 * cx.ty(st.sub_font).line_height + st.note_pad_bottom).ceil() }
}

fn gutter(pen: &mut Pen<'_, '_>, g: Option<&TextValue>, geo: &Geo, cy: f32) {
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
    let mut pen = Pen { cx, marks: Vec::new(), said: widget_core::tooltip::Seen::new() };
    let cy = f32::midpoint(height, 0.0);
    gutter(&mut pen, l.gutter, geo, cy);
    let (x, x1) = geo.span;
    let missing = l.missing();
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
        let room = (x1 - x).max(0.0);
        let shown = fit(l, room, cx);
        let said = l.items_text(shown);
        let text = cx.fit_whole(&said, st.list_font, room);
        if !text.truncated && !text.glyphs.is_empty() {
            pen.said.shows(Field::Items.of(), said);
        }
        pen.text(x, cy, text, cx.ink(st.list_ink));
        pen.shows(Field::Items, Shown::Exact);
    }
    DrawnRow { marks: pen.marks, spoken: Spoken { name: l.label(), printed: String::new(), spoken: l.speech() }, unshown: Vec::new(), said: pen.said }
}

pub(crate) fn meter_columns(m: &crate::meter::Facts<'_>, meter_spec: &crate::meter::MeterSpec, geo: &Geo, height: f32, cx: &Ctx<'_>) -> Columns {
    let (x0, x1) = geo.span;
    let presence = Presence { media: m.picture.is_some() || m.pair_picture.is_some(), pair: m.pair.is_some(), sub: false, note: m.note.is_some() };
    let own = Columns::fit(presence, crate::meter::row::Widths::default(), geo.meter_room, meter_spec, cx);
    let fits = if own.media.1 > height { height / own.media.1 } else { 1.0 };
    let media = (own.media.0 * fits, own.media.1 * fits);
    let ms = &cx.styles.meter;
    let beside = |w: f32, gap: f32| if w > 0.0 { w + gap } else { 0.0 };
    let room = (x1 - x0) - beside(media.0, ms.media_gap) - beside(own.pair, ms.media_gap) - beside(own.note, ms.note_gap) - ms.name_gap - ms.figure_gap - geo.meter_figure;
    let name = geo.meter_widths.name_column(room, cx);
    Columns { media, pair: own.pair, note: own.note, names: geo.meter_names, open: geo.notes, ..columns(name, geo.meter_figure, height) }
}

fn meter_row(r: &mut MeterRowFacts<'_>, later: Option<&crate::meter::Facts<'_>>, meter_spec: &crate::meter::MeterSpec, geo: &Geo, height: f32, cx: &Ctx<'_>) -> DrawnRow {
    let mut pen = Pen { cx, marks: Vec::new(), said: widget_core::tooltip::Seen::new() };
    gutter(&mut pen, r.gutter, geo, f32::midpoint(height, 0.0));
    let columns = meter_columns(&r.meter, meter_spec, geo, height, cx);
    let row = place(&mut r.meter, later, geo.span, &columns, meter_spec, cx);
    let printed = row.spoken.printed.clone();
    let unshown = row.unshown.iter().map(|a| (crate::facts::picture_label(), a.clone())).collect();
    pen.said.extend(&row.said);
    pen.marks.push(Mark::Meter(row));
    pen.divider((geo.x0, geo.x1), height);
    DrawnRow { marks: pen.marks, spoken: Spoken { name: r.name(), printed, spoken: r.speech() }, unshown, said: pen.said }
}

pub fn row(f: &mut RowFacts<'_>, later: Option<&crate::meter::Facts<'_>>, specs: (&CardSpec, &crate::meter::MeterSpec), geo: &Geo, (slot, folded, ruled, head, dated): (Slot, bool, bool, Option<&str>, Option<&str>), cx: &Ctx<'_>) -> DrawnRow {
    let head = head.filter(|_| geo.figure_w > 0.0);
    match f {
        RowFacts::Section(s) => section(s, slot, (folded, ruled), dated.or(head).map(|h| (h, figure_edge(geo, slot, cx))), cx),
        RowFacts::Item(i) => item(i, later, specs, geo, (slot, head), cx),
        RowFacts::List(l) => list(l, geo, slot.height, cx),
        RowFacts::Meter(m) => meter_row(m, later, specs.1, geo, slot.height, cx),
    }
}
