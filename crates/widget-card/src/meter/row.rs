use std::hash::Hash;
use std::sync::Arc;

use scene_marks::{Color, Corners, Key, Point, Rect, RectStyle, ShapedText, Tween};
use scene_style::TypeRole;
use widget_core::art::{art, unshown};
use widget_core::ctx::{Ctx, FlagSet, baseline};
use widget_core::model::Cell;
use widget_core::out::Eased;
use widget_core::paint::missing_stub;
use widget_core::{Art, Drawn, Look, Out, Shown, TextValue};

use crate::meter::facts::{Facts, Heading, fill_shown, fraction, name_of, shown_of, text_of};
use crate::meter::model::{Media, MeterModel, MeterSpec};

const PAIRED: &str = "\u{2192}";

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
        let cols = crate::meter::facts::Cols::of(t);
        let chip = |i: usize| cols.line.is_some_and(|c| !matches!(t.cell(i, c), Cell::Empty));
        let any = |c: Option<usize>, chips: bool| c.is_some_and(|c| (0..t.len()).any(|i| (chips || !chip(i)) && !matches!(t.cell(i, c), Cell::Empty)));
        Presence { media: any(cols.art, true) || any(cols.pair_art, true), pair: any(cols.pair, false), sub: any(cols.sub, false), note: any(cols.note, false) }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Columns {
    pub media: (f32, f32),
    pub pair: f32,
    pub owner: f32,
    pub name: f32,
    pub figure: f32,
    pub note: f32,
    pub height: f32,
    pub sub: bool,
    pub short: bool,
    pub joined: bool,
    pub names: FlagSet,
    pub chip_names: FlagSet,
}

const JOIN: &str = " \u{b7} ";

pub fn joined_width(facts: &Facts<'_>, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.meter;
    match facts.note.zip(facts.short_note) {
        Some(((label, _), s)) if !facts.value.text().look.is_missing() => figure_width(facts, cx) + cx.text.width(&format!("{JOIN}{}", text_of(s, label).drawn), &cx.ty(st.note_font)),
        _ => 0.0,
    }
}

pub fn figure_width(facts: &Facts<'_>, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.meter;
    let t = facts.value.text();
    if t.look.is_missing() {
        return cx.text.width(&t.drawn, &cx.ty(cx.styles.missing.not_applicable_font));
    }
    cx.text.width(&facts.printed().drawn, &cx.ty(st.figure_font))
}

pub fn note_too_wide(facts: &Facts<'_>, room: f32, cx: &Ctx<'_>) -> bool {
    match (facts.note, facts.short_note) {
        (Some((label, n)), Some(_)) => cx.text.width(&text_of(n, label).drawn, &cx.ty(cx.styles.meter.note_font)) > room,
        _ => false,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Widths {
    pub figure: f32,
    pub name: f32,
    pub least: f32,
    pub owner: f32,
    pub owner_least: f32,
    pub sub: f32,
    pub joined: f32,
    pub flags: bool,
}

impl Widths {
    pub fn of<'f>(facts: impl Iterator<Item = &'f Facts<'f>> + Clone, cx: &Ctx<'_>) -> Self {
        let widest = |w: &dyn Fn(&Facts<'_>) -> f32| facts.clone().map(w).fold(0.0f32, f32::max);
        let mut named = facts.clone().filter(|f| f.pair.or(f.name).is_some()).peekable();
        let flags = named.peek().is_some() && named.all(|f| flagged_name(f).is_some());
        let st = &cx.styles.meter;
        let least = |names: Vec<String>| cx.least_widths(&names.iter().map(String::as_str).collect::<Vec<_>>(), st.name_font).into_iter().fold(0.0f32, f32::max);
        let flagged: Vec<String> = facts.clone().filter_map(|f| flagged_name(f).map(|n| text_of(n, "Name").drawn)).collect();
        let owners: Vec<String> = facts.clone().filter(|f| f.pair.is_some() && f.picture.is_some_and(Art::is_flag)).filter_map(|f| f.name.map(|n| text_of(n, "Name").drawn)).collect();
        let owner = owners.iter().map(|n| cx.text.width(n, &cx.ty(st.name_font))).fold(0.0f32, f32::max);
        Widths { figure: widest(&|f| figure_width(f, cx)), name: widest(&|f| name_width(f, cx)), least: least(flagged), owner, owner_least: least(owners), sub: widest(&|f| sub_width(f, cx)), joined: widest(&|f| joined_width(f, cx)), flags }
    }

    pub fn keep(room: f32, cx: &Ctx<'_>) -> f32 {
        let f = &cx.styles.frame;
        f.named_plot_least.min((room * f.plot_least_ratio).floor()).max(f.plot_least)
    }

    pub fn name_column(&self, room: f32, cx: &Ctx<'_>) -> f32 {
        let keep = Self::keep(room, cx);
        let named = !self.flags || (cx.names && self.least.ceil() <= room - keep);
        let wanted = if named { self.name.max(self.sub) } else { self.sub };
        widget_core::fit::label_beside(room, wanted, if self.flags { keep } else { cx.styles.frame.plot_least })
    }

    pub fn owner_column(&self, room: f32, name: f32, cx: &Ctx<'_>) -> f32 {
        let keep = Self::keep(room, cx);
        let left = room - name - cx.styles.meter.media_gap;
        if !cx.names || self.owner <= 0.0 || self.owner_least.ceil() > left - keep {
            return 0.0;
        }
        widget_core::fit::label_beside(left, self.owner, keep)
    }
}

pub fn name_width(facts: &Facts<'_>, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.meter;
    facts.pair.or(facts.name).map_or(0.0, |n| {
        let f = text_of(n, "Name");
        let dot = if f.reason.is_some() && !f.look.is_missing() { st.partial_dot + st.partial_dot_gap } else { 0.0 };
        cx.text.width(&f.drawn, &cx.ty(st.name_font)) + dot
    })
}

pub fn sub_width(facts: &Facts<'_>, cx: &Ctx<'_>) -> f32 {
    facts.sub.map_or(0.0, |s| cx.text.width(&text_of(s, "Detail").drawn, &cx.ty(cx.styles.meter.sub_font)))
}

impl Columns {
    pub fn fit(presence: Presence, widths: Widths, width: f32, spec: &MeterSpec, cx: &Ctx<'_>) -> Self {
        let st = &cx.styles.meter;
        let media = match (presence.media, spec.media) {
            (false, _) => (0.0, 0.0),
            (true, Media::Flag) => (st.flag_w, st.flag_h),
            (true, Media::Picture) => (st.art_size, st.art_size),
        };
        let pair = if presence.pair { st.pair_gap + cx.text.width(PAIRED, &cx.ty(st.name_font)) + st.pair_gap + media.0 } else { 0.0 };
        let note = if presence.note && width >= st.note_min_width { st.note_width } else { 0.0 };
        let figure = st.figure_width.max(widths.figure.ceil());
        let joined = presence.note && note <= 0.0 && widths.joined > 0.0 && widths.joined <= figure + st.note_width;
        let figure = if joined { figure.max(widths.joined.ceil()) } else { figure };
        let media_room = if media.0 > 0.0 { media.0 + st.media_gap } else { 0.0 };
        let note_room = if note > 0.0 { note + st.note_gap } else { 0.0 };
        let inner = (width - st.pad_x - st.pad_x).max(0.0);
        let room = inner - media_room - pair - st.name_gap - st.figure_gap - figure - note_room;
        let name = widths.name_column(room, cx);
        let owner = if presence.pair { widths.owner_column(room, name, cx) } else { 0.0 };
        let sub = presence.sub && spec.height == crate::meter::model::Height::Regular;
        let height = match spec.height {
            crate::meter::model::Height::Compact => st.compact_row_height,
            crate::meter::model::Height::Regular if sub => st.sub_row_height,
            crate::meter::model::Height::Regular => st.row_height,
        };
        Columns { media, pair, owner, name, figure, note, height, sub, short: false, joined, names: FlagSet::Named, chip_names: FlagSet::Named }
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
    Chip,
}

impl Field {
    pub fn of(&self) -> widget_core::tooltip::Of {
        use widget_core::tooltip::Of;
        match self {
            Field::Name => Of::name(),
            Field::Sub => Of::sub(),
            Field::Value => Of::field(widget_models::meter::facts::FACT_VALUE),
            Field::Fill => Of::field(widget_models::meter::facts::FACT_FILL),
            Field::Note => Of::field(widget_models::meter::facts::FACT_NOTE),
            Field::Tick(k) => Of::field("threshold").part(k.to_string()),
            Field::Pair => Of::field("pair"),
            Field::Art => Of::field("art"),
            Field::PairArt => Of::field("pair art"),
            Field::Title => Of::field("title"),
            Field::Count => Of::field("count"),
            Field::Caption => Of::field("caption"),
            Field::Chip => Of::field("chip"),
        }
    }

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
            Field::Chip => "chip".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    Track { rect: Rect, radius: f32, ink: Color },
    Fill { rect: Tween<Rect>, radius: f32, ink: Color },
    Partial { rect: Rect, ink: Color },
    Line { ends: Tween<(Point, Point)>, width: f32, ink: Color },
    Text { origin: Point, text: ShapedText, ink: Color },
    Art { rect: Rect, art: Art, radius: f32, alone: bool },
    Icon { rect: Rect, icon: widget_core::icons::Icon, ink: Color },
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
    pub said: widget_core::tooltip::Seen,
}

impl Row {
    pub fn shortened(&self) -> bool {
        self.marks.iter().any(|m| matches!(m, Mark::Text { text, .. } if text.truncated || text.glyphs.is_empty()))
    }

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
    names: FlagSet,
    said: widget_core::tooltip::Seen,
}

pub fn name_room(t: &TextValue, width: f32, cx: &Ctx<'_>) -> (String, f32) {
    let st = &cx.styles.meter;
    let f = text_of(t, "Name");
    let dot = if f.reason.is_some() && !f.look.is_missing() { st.partial_dot + st.partial_dot_gap } else { 0.0 };
    (f.drawn, (width - dot).max(0.0))
}

pub fn names_fit(named: impl IntoIterator<Item = (String, f32)>, cx: &Ctx<'_>) -> FlagSet {
    let named: Vec<(String, f32)> = named.into_iter().collect();
    cx.flag_set(named.iter().map(|(name, room)| (name.as_str(), *room)), cx.styles.meter.name_font)
}

pub fn flagged_name<'f>(facts: &Facts<'f>) -> Option<&'f TextValue> {
    let (name, picture) = if facts.pair.is_some() { (facts.pair, facts.pair_picture) } else { (facts.name, facts.picture) };
    name.filter(|_| picture.is_some_and(Art::is_flag))
}

impl Pen<'_, '_> {
    fn text(&mut self, x: f32, dy: f32, text: ShapedText, ink: Color) {
        let y = baseline(0.0, self.height, &text) + dy;
        self.marks.push(Mark::Text { origin: Point::new(x.round(), y), text, ink });
    }

    fn shows(&mut self, field: Field, shown: Shown) {
        self.marks.push(Mark::Shown { field, shown });
    }

    fn picture(&mut self, (x, alone): (f32, bool), size: (f32, f32), a: &Art, radius: f32, unshown_names: &mut Vec<Arc<str>>, field: Field) {
        let rect = Rect::from_size(x, (f32::midpoint(self.height, -size.1)).round(), size.0, size.1);
        self.marks.push(Mark::Art { rect, art: a.clone(), radius, alone });
        if let Some(name) = unshown(a, self.cx) {
            unshown_names.push(name);
            self.shows(field, Shown::Missing);
        }
    }

    fn rule(&mut self, x: Tween<f32>, (y0, y1): (f32, f32), width: f32, ink: Color) {
        let at = |x: f32| (Point::new(x, y0), Point::new(x, y1));
        self.marks.push(Mark::Line { ends: Tween::new(at(x.from), at(x.to)), width, ink });
    }

    fn words(&mut self, (x, width, dy): (f32, f32, f32), t: &TextValue, label: &str, (font, ink): (TypeRole, Color), (field, flag): (Field, bool)) -> f32 {
        let st = &self.cx.styles.meter;
        let f = text_of(t, label);
        let ink = if f.look.is_missing() { self.cx.ink(st.missing_ink) } else { ink };
        let partial = f.reason.is_some() && !f.look.is_missing();
        let dot = if partial { st.partial_dot + st.partial_dot_gap } else { 0.0 };
        let shaped = self.cx.fit_name(&f.drawn, font, (width - dot).max(0.0), flag, self.names);
        if !shaped.truncated && !shaped.glyphs.is_empty() {
            self.said.shows(field.of(), f.drawn.clone());
        }
        let end = x + shaped.width;
        self.text(x, dy, shaped, ink);
        if partial {
            let d = st.partial_dot;
            let rect = Rect::from_size((end + st.partial_dot_gap).round(), (f32::midpoint(self.height, -d) + dy).round(), d, d);
            self.marks.push(Mark::Partial { rect, ink: self.cx.ink(st.partial_mark) });
        }
        self.shows(field, Shown::of(f.look));
        end + dot
    }
}

pub fn place(facts: &mut Facts<'_>, next: Option<&Facts<'_>>, span: (f32, f32), columns: &Columns, spec: &MeterSpec, cx: &Ctx<'_>) -> Row {
    let st = &cx.styles.meter;
    let height = columns.height;
    let mid = f32::midpoint(height, 0.0);
    let mut pen = Pen { cx, height, marks: Vec::new(), names: columns.names, said: widget_core::tooltip::Seen::new() };
    let mut unshown_names = Vec::new();
    let (x0, x1) = span;
    let mut x = x0;
    let art_radius = if spec.media == Media::Picture { st.art_radius } else { widget_core::art::flag_radius(cx) };
    if columns.media.0 > 0.0 {
        if let Some(a) = facts.picture {
            pen.picture((x, (facts.pair.is_some() && columns.owner <= 0.0) || facts.name.is_none()), columns.media, a, art_radius, &mut unshown_names, Field::Art);
        }
        x += columns.media.0 + st.media_gap;
    }
    if columns.owner > 0.0 {
        if let Some(n) = facts.name.filter(|_| facts.pair.is_some()) {
            let _ = pen.words((x, columns.owner, 0.0), n, "Name", (st.name_font, cx.ink(st.name_ink)), (Field::Name, facts.picture.is_some_and(widget_core::Art::is_flag)));
        }
        x += columns.owner + st.media_gap;
    }
    if columns.pair > 0.0 {
        if facts.pair.is_some() {
            let arrow = cx.shape(PAIRED, st.name_font, None);
            pen.text(x, 0.0, arrow, cx.ink(st.sub_ink));
            if let Some(a) = facts.pair_picture {
                pen.picture((x + columns.pair - columns.media.0, false), columns.media, a, art_radius, &mut unshown_names, Field::PairArt);
            }
        }
        x += columns.pair + st.media_gap;
    }
    let lines = columns.sub && facts.sub.is_some();
    let named = facts.pair.or(facts.name);
    let unnamed = named.is_some() && flagged_name(facts).is_some() && !(columns.names.named() && cx.names);
    let (name_dy, sub_dy) = if lines && !unnamed { (-st.name_rise, st.sub_drop) } else { (0.0, 0.0) };
    if let Some(n) = named {
        let field = if facts.pair.is_some() { Field::Pair } else { Field::Name };
        let flag = if facts.pair.is_some() { facts.pair_picture } else { facts.picture }.is_some_and(widget_core::Art::is_flag);
        let _ = pen.words((x, columns.name, name_dy), n, "Name", (st.name_font, cx.ink(st.name_ink)), (field, flag));
    }
    if lines && let Some(s) = facts.sub {
        let _ = pen.words((x, columns.name, sub_dy), s, "Detail", (st.sub_font, cx.ink(st.sub_ink)), (Field::Sub, false));
    }
    let note_x0 = x1 - columns.note;
    let figure_x1 = if columns.note > 0.0 { note_x0 - st.note_gap } else { x1 };
    let figure_x0 = figure_x1 - columns.figure;
    let text_x1 = figure_x1;
    let track_x0 = x + columns.name + st.name_gap;
    let track_x1 = (figure_x0 - st.figure_gap).max(track_x0);
    let ty = (mid - f32::midpoint(st.track_height, 0.0)).round();
    let track = Rect::new(track_x0, ty, track_x1, ty + st.track_height);
    let radius = st.track_radius.min(f32::midpoint(st.track_height, 0.0));
    let width = track.width();
    let along = |f: f64| track_x0 + width * f as f32;

    let printed = facts.printed();
    let value_look = facts.value.text().look;
    let note_only = facts.standalone_note().is_some();
    if !note_only && value_look.is_missing() {
        let slot = Rect::new(figure_x0, 0.0, figure_x1, height);
        let stub = missing_stub(slot, facts.value.text(), true, cx);
        if let Some((sx, text, ink)) = stub.words {
            pen.text(sx, 0.0, text, ink);
        }
        if value_look != Look::NotApplicable && width > 0.0 {
            let ground = if value_look == Look::NotRecorded { cx.styles.missing.hatch_ground } else { st.track };
            pen.marks.push(Mark::Track { rect: track, radius, ink: cx.ink(ground) });
            pen.shows(Field::Fill, Shown::Missing);
        }
    } else if !note_only {
        let tail = facts.note.zip(facts.short_note).filter(|_| columns.joined).map(|((label, _), s)| (text_of(s, label), cx.shape(&format!("{JOIN}{}", text_of(s, label).drawn), st.note_font, None)));
        let end = match tail {
            Some((f, t)) => {
                pen.said.shows(Field::Note.of(), f.drawn.clone());
                let x = text_x1 - t.width;
                pen.text(x, 0.0, t, cx.ink(st.note_ink));
                pen.shows(Field::Note, Shown::of(f.look));
                x
            }
            None => text_x1,
        };
        let text = cx.shape(&printed.drawn, st.figure_font, None);
        pen.said.shows(Field::Value.of(), printed.drawn.clone());
        let left = end - text.width;
        pen.text(left, 0.0, text, cx.ink(st.figure_ink));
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
                    pen.shows(Field::Tick(k), at);
                }
            }
            None => {
                let shown = shown_of(&facts.fill);
                let ground = if shown == Shown::Missing { cx.styles.missing.hatch_ground } else { st.track };
                pen.marks.push(Mark::Track { rect: track, radius, ink: cx.ink(ground) });
                pen.shows(Field::Fill, shown);
            }
        }
        if spec.ends {
            for at in [track_x0, track_x1] {
                pen.rule(Tween::from(at.round()), (ty - st.end_overhang, ty + st.track_height + st.end_overhang), st.threshold_tick_width, cx.ink(st.end_rule));
            }
        }
    }
    pen.shows(Field::Value, Shown::of(value_look));
    let room = if note_only { x1 - track_x0 } else { columns.note };
    if room > 0.0 && let Some((label, n)) = facts.note {
        let f = text_of(n, label);
        let shorter = facts.short_note.map(|s| text_of(s, label));
        let short = || shorter.as_ref().and_then(|s| cx.fit_entire(&s.drawn, st.note_font, room).map(|t| (s.drawn.clone(), t)));
        let whole = || cx.fit_entire(&f.drawn, st.note_font, room).map(|t| (f.drawn.clone(), t));
        let fitted = if columns.short { short().or_else(whole) } else { whole().or_else(short) };
        if let Some((said, shaped)) = fitted {
            pen.said.shows(Field::Note.of(), said);
            let ink = if f.look.is_missing() { cx.ink(st.missing_ink) } else { cx.ink(st.note_ink) };
            let left = x1 - shaped.width;
            pen.text(left, 0.0, shaped, ink);
            pen.shows(Field::Note, Shown::of(f.look));
        }
    }
    facts.unshown = unshown_names.clone();
    let speech = facts.speech();
    let spoken = Spoken { name: facts.identity(), printed: printed.drawn, spoken: speech };
    Row { marks: pen.marks, spoken, unshown: unshown_names, said: pen.said }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ChipSpot {
    pub x0: f32,
    pub x1: f32,
    pub first: bool,
    pub last: bool,
    pub look: ChipLook,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChipLook {
    pub owner: bool,
    pub names: bool,
    pub said: bool,
}

impl ChipLook {
    pub fn at(inner: f32, cx: &Ctx<'_>) -> Self {
        let st = &cx.styles.meter;
        ChipLook { owner: inner >= st.chip_owner_min_width, names: inner >= st.chip_names_min_width, said: inner >= st.chip_date_min_width }
    }
}

pub fn chip_width(target: Option<&TextValue>, said: Option<(&str, &TextValue)>, look: ChipLook, columns: &Columns, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.meter;
    let media = columns.media.0;
    let name = target.filter(|_| look.names).map_or(0.0, |n| st.media_gap + cx.text.width(&name_of(n).drawn, &cx.ty(st.name_font)));
    let said = said.filter(|_| look.said).map_or(0.0, |(label, s)| st.name_gap + cx.text.width(&text_of(s, label).drawn, &cx.ty(st.sub_font)));
    (media + name + said).ceil()
}

pub fn place_chip(facts: &mut Facts<'_>, spot: ChipSpot, owner: (f32, f32), columns: &Columns, spec: &MeterSpec, cx: &Ctx<'_>) -> Row {
    let st = &cx.styles.meter;
    let mut pen = Pen { cx, height: columns.height, marks: Vec::new(), names: columns.chip_names, said: widget_core::tooltip::Seen::new() };
    let mut unshown_names = Vec::new();
    let radius = if spec.media == Media::Picture { st.art_radius } else { widget_core::art::flag_radius(cx) };
    let media_room = if columns.media.0 > 0.0 { columns.media.0 + st.media_gap } else { 0.0 };
    if spot.first {
        let (x0, x1) = owner;
        if columns.media.0 > 0.0
            && let Some(a) = facts.picture
        {
            pen.picture((x0, !(spot.look.owner && facts.name.is_some())), columns.media, a, radius, &mut unshown_names, Field::Art);
        }
        if spot.look.owner
            && let Some(n) = facts.name
        {
            let at = x0 + media_room;
            let _ = pen.words((at, x1 - at, 0.0), n, "Name", (st.name_font, cx.ink(st.name_ink)), (Field::Name, facts.picture.is_some_and(widget_core::Art::is_flag)));
        }
    }
    let mut x = spot.x0;
    if columns.media.0 > 0.0 {
        if let Some(a) = facts.pair_picture {
            pen.picture((x, !(spot.look.names && facts.pair.is_some())), columns.media, a, radius, &mut unshown_names, Field::PairArt);
        }
        x += columns.media.0;
    }
    if spot.look.names
        && let Some(p) = facts.pair
    {
        let at = x + st.media_gap;
        x = pen.words((at, spot.x1 - at, 0.0), p, "Name", (st.name_font, cx.ink(st.name_ink)), (Field::Pair, facts.pair_picture.is_some_and(widget_core::Art::is_flag)));
    }
    if spot.look.said
        && let Some((label, said)) = facts.chip
    {
        let at = x + st.name_gap;
        let _ = pen.words((at, spot.x1 - at, 0.0), said, label, (st.sub_font, cx.ink(st.sub_ink)), (Field::Chip, false));
    }
    facts.unshown = unshown_names.clone();
    let printed = facts.printed();
    Row { marks: pen.marks, spoken: Spoken { name: facts.identity(), printed: printed.drawn, spoken: facts.speech() }, unshown: unshown_names, said: pen.said }
}

pub fn place_heading(h: &Heading<'_>, span: (f32, f32), height: f32, folded: Option<bool>, cx: &Ctx<'_>) -> Row {
    let st = &cx.styles.meter;
    let mut pen = Pen { cx, height, marks: Vec::new(), names: FlagSet::Named, said: widget_core::tooltip::Seen::new() };
    let (x0, x1) = span;
    let top_gap = (height - st.section_height - st.section_after).max(0.0);
    let dy = f32::midpoint(top_gap, -st.section_after);
    let cy = f32::midpoint(height, 0.0) + dy;
    let chevron_room = if folded.is_some() { st.fold_gap + st.chevron_size } else { 0.0 };
    let mut right = x1;
    if let Some(c) = h.caption {
        let f = text_of(c, "Caption");
        let t = cx.fit_whole(&f.drawn, st.caption_font, (right - x0 - chevron_room).max(0.0));
        right -= t.width;
        pen.text(right, dy, t, cx.ink(if f.look.is_missing() { st.missing_ink } else { st.caption_ink }));
        pen.shows(Field::Caption, Shown::of(f.look));
        right -= st.name_gap;
    }
    let right = right - chevron_room;
    let mut x = x0;
    if let Some(title) = h.title {
        x = pen.words((x, right - x, dy), title, "Title", (st.section_font, cx.ink(st.section_ink)), (Field::Title, false));
    }
    if let Some(c) = h.count {
        x = pen.words((x + st.name_gap, (right - x - st.name_gap).max(0.0), dy), c, "Count", (st.caption_font, cx.ink(st.caption_ink)), (Field::Count, false));
    }
    if let Some(folded) = folded {
        let chevron = Rect::from_size(x + st.fold_gap, (cy - f32::midpoint(st.chevron_size, 0.0)).round(), st.chevron_size, st.chevron_size);
        let icon = if folded { widget_core::icons::Icon::ChevronRight } else { widget_core::icons::Icon::ChevronDown };
        pen.marks.push(Mark::Icon { rect: chevron, icon, ink: cx.ink(st.chevron_ink) });
    }
    let name = h.title.map(|t| name_of(t).spoken).unwrap_or_default();
    Row { marks: pen.marks, spoken: Spoken { name, printed: String::new(), spoken: h.speech() }, unshown: Vec::new(), said: pen.said }
}

pub fn draw<T: Hash + Clone>(out: &mut Out<T>, key: Key, row: &Row, within: Option<Key>, cx: &Ctx<'_>) {
    for (n, m) in row.marks.iter().enumerate() {
        let k = key.child(n);
        match m {
            Mark::Track { rect, radius, ink } => out.b.rect(k, *rect, &RectStyle::fill(*ink).radius(*radius).corners(Corners::ROUND_RIGHT)),
            Mark::Fill { rect, radius, ink } => {
                if let Some(slot) = within {
                    out.eased(Eased::rect(k.child("eased"), slot, *rect));
                }
                out.b.rect(k, *rect, &RectStyle::fill(*ink).grained().radius(*radius).corners(Corners::ROUND_RIGHT));
                if let Some(slot) = within {
                    out.b.select_slot(slot);
                }
            }
            Mark::Line { ends, width, ink } => out.b.line(k, *ends, *width, *ink),
            Mark::Partial { rect, ink } => widget_core::paint::partial_cue(out, k, *rect, *ink, cx),
            Mark::Text { origin, text, ink } => out.b.text(k, *origin, text, *ink),
            Mark::Art { rect, art: a, radius, alone: true } => widget_core::art::art_alone(out, k, *rect, a, *radius, cx),
            Mark::Art { rect, art: a, radius, alone: false } => art(out, k, *rect, a, *radius, cx),
            Mark::Icon { rect, icon, ink } => widget_core::icons::draw(out, k, *rect, *icon, *ink),
            Mark::Shown { .. } => {}
        }
    }
}
