use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use scene_marks::motion::Decimal;
use scene_marks::{Area, AreaPaint, Color, Hatch, Key, Point, RampId, Rect, RectStyle, Shadow, ShapedText, Stamp};
use scene_style::{ColourRole, RadiusRole, RampKind, ShadowLayer, SpaceRole, StrokeRole, TypeRole};

use crate::ctx::{Ctx, baseline};
use crate::fixed::Fixed;
use crate::format::{Format, Formatted, MAX_DISPLAY_DECIMALS, NumberFormat, Percent, format_shown};
use crate::legend_at::LegendAt;
use crate::out::Out;
pub use crate::tooltip::{Pattern, Swatch};

pub trait Resolve {
    fn resolve(self, tokens: &scene_style::Tokens) -> Color;
}

impl Resolve for Swatch {
    fn resolve(self, tokens: &scene_style::Tokens) -> Color {
        match self {
            Self::Paint(paint, _) => paint.resolve(tokens),
            Self::Legend(colour, _) => colour,
        }
    }
}

impl Resolve for crate::model::Paint {
    fn resolve(self, tokens: &scene_style::Tokens) -> Color {
        use crate::model::Paint;
        match self {
            Paint::Recorded(c) => widget_data::model::cell::floored(c, tokens),
            Paint::Series(slot) => tokens
                .series
                .slot(usize::from(slot) % tokens.series.len().max(1))
                .map_or(Color::TRANSPARENT, Color::from),
            Paint::Role(role) => tokens.colour(role).into(),
            Paint::UnknownRole(_) => tokens.colour(ColourRole::Missing).into(),
        }
    }
}

pub fn ramp_id(kind: RampKind) -> RampId {
    match kind {
        RampKind::Sequential => RampId(0),
        RampKind::Diverging => RampId(1),
    }
}

pub fn hatch(cx: &Ctx<'_>, radius: f32) -> Hatch {
    Hatch {
        pitch: cx.styles.frame.hatch_pitch,
        width: cx.stroke(StrokeRole::Hatch),
        radius,
        line: cx.ink(cx.styles.missing.hatch_line),
        ground: cx.ink(cx.styles.missing.hatch_ground),
    }
}

pub fn missing_cell_hatch(rect: Rect, radius: f32, cx: &Ctx<'_>) -> Option<Hatch> {
    let st = &cx.styles.missing;
    (rect.width().min(rect.height()) >= st.cell_hatch_min).then(|| Hatch {
        pitch: st.cell_hatch_pitch,
        width: cx.stroke(StrokeRole::Hatch),
        radius,
        line: cx.ink(st.hatch_line),
        ground: Color::TRANSPARENT,
    })
}

pub fn stripes(cx: &Ctx<'_>, radius: f32) -> Hatch {
    hatch_in(cx, cx.ink(scene_style::ColourRole::GlassPanelFlat), radius)
}

pub fn hatch_in(cx: &Ctx<'_>, line: Color, radius: f32) -> Hatch {
    Hatch { pitch: cx.styles.frame.hatch_pitch, width: cx.stroke(StrokeRole::Hatch), radius, line, ground: Color::TRANSPARENT }
}

pub fn outline_in(cx: &Ctx<'_>, line: Color, radius: f32) -> RectStyle {
    RectStyle::fill(Color::TRANSPARENT).radius(radius).stroke(cx.hairline(), line)
}

pub fn partial_cue<T: Hash + Clone>(out: &mut Out<T>, key: Key, rect: Rect, ink: Color, cx: &Ctx<'_>) {
    let r = f32::midpoint(rect.width().min(rect.height()).max(cx.styles.frame.partial_cue_size), 0.0);
    let ring = rect.centred(r + r, r + r);
    out.b.rect(key, ring, &RectStyle::fill(Color::TRANSPARENT).radius(r).stroke(cx.styles.frame.partial_cue_stroke.min(r), ink));
    let left = std::f32::consts::FRAC_PI_2;
    out.b.sector(key.child("half"), ring.centre(), (0.0, r), (left, left + std::f32::consts::PI), 0.0, ink);
}

pub fn shadow<T: Hash + Clone>(out: &mut Out<T>, key: Key, rect: Rect, radius: f32, layers: &[ShadowLayer]) {
    for (i, layer) in layers.iter().enumerate() {
        out.b.shadow(key.child(i), rect, radius, &Shadow { dx: layer.x, dy: layer.y, blur: layer.blur, spread: layer.spread, color: layer.colour.into() });
    }
}

pub fn lift_plate<T: Hash + Clone>(out: &mut Out<T>, key: Key, rect: Rect, cx: &Ctx<'_>) {
    let st = &cx.styles.bars;
    let radius = cx.radius(st.lift_radius);
    let layers = cx.tokens.elevation.get(st.lift_shadow);
    let fill: Color = cx.tokens.colour(st.lift_plate).with_alpha(1.0).into();
    let shadows = layers.map(|s| ([s.x, s.y, s.blur, s.spread].map(f32::to_bits), Color::from(s.colour)));
    out.group(key.child("group"), drawn_stamp((rect_bits(rect), radius.to_bits(), fill, shadows)), |out| {
        shadow(out, key.child("shadow"), rect, radius, &layers);
        out.b.rect(key.child("plate"), rect, &RectStyle::fill(fill).radius(radius));
    });
}

pub fn rank_cues<T: Hash + Clone>(out: &mut Out<T>, key: Key, (up, down): (Key, Key), mark: Rect, cx: &Ctx<'_>) {
    let st = &cx.styles.bars;
    let (up_ink, down_ink) = (cx.ink(st.rank_up_mark), cx.ink(st.rank_down_mark));
    out.group(key, drawn_stamp((rect_bits(mark), up_ink, down_ink)), |out| {
        for (cue, rising, ink) in [(up, true, up_ink), (down, false, down_ink)] {
            let slot = out.b.select_slot(cue);
            out.b.set_slot(slot);
            triangle(out, cue.child("mark"), mark, rising, ink);
        }
    });
}

pub fn rect_bits(r: Rect) -> impl Hash {
    [r.x0, r.y0, r.x1, r.y1].map(f32::to_bits)
}

pub fn drawn_stamp(drawn: impl Hash) -> Stamp {
    let mut h = DefaultHasher::new();
    drawn.hash(&mut h);
    Stamp::of(h.finish())
}

pub fn triangle<T: Hash + Clone>(out: &mut Out<T>, key: Key, rect: Rect, up: bool, colour: Color) {
    let (tip, base) = if up { (rect.y0, rect.y1) } else { (rect.y1, rect.y0) };
    let mid = rect.centre().x;
    let paint = AreaPaint::Solid(colour);
    out.b.area(key.child("left"), Area { x0: rect.x0, x1: mid, top0: base, top1: tip, bottom: base }, &paint);
    out.b.area(key.child("right"), Area { x0: mid, x1: rect.x1, top0: tip, top1: base, bottom: base }, &paint);
}

pub fn sort_arrow<T: Hash + Clone>(out: &mut Out<T>, key: Key, at: Point, down: bool, cx: &Ctx<'_>) {
    sort_arrow_inked(out, key, at, down, cx.ink(cx.styles.table.accent_mark), cx);
}

pub fn sort_cue<T: Hash + Clone>(out: &mut Out<T>, key: Key, at: Point, down: bool, cx: &Ctx<'_>) {
    sort_arrow_inked(out, key, at, down, cx.ink(cx.styles.table.tertiary_mark), cx);
}

fn sort_arrow_inked<T: Hash + Clone>(out: &mut Out<T>, key: Key, at: Point, down: bool, ink: Color, cx: &Ctx<'_>) {
    let st = &cx.styles.table;
    let s = st.chevron_size;
    let reach = s + f32::midpoint(s, 0.0);
    let (tip, tail) = if down { (at.y + reach, at.y - reach) } else { (at.y - reach, at.y + reach) };
    let back = if down { tip - s } else { tip + s };
    let w = cx.hairline() + f32::midpoint(cx.hairline(), 0.0);
    out.b.line(key.child("arrow-shaft"), (Point::new(at.x, tail), Point::new(at.x, tip)), w, ink);
    out.b.line(key.child("arrow-a"), (Point::new(at.x - s, back), Point::new(at.x, tip)), w, ink);
    out.b.line(key.child("arrow-b"), (Point::new(at.x, tip), Point::new(at.x + s, back)), w, ink);
}

pub fn rank_gap((x0, x1): (f32, f32), height: f32, below: bool, cx: &Ctx<'_>) -> (Rect, ColourRole) {
    let y = if below { height - cx.hairline() } else { 0.0 };
    (Rect::new(x0, y, x1, y + cx.hairline()), cx.styles.frame.header_rule)
}

pub const DRILL_CUE: &str = "\u{203a}";

pub fn drill_cue(cx: &Ctx<'_>) -> (ShapedText, Color) {
    (cx.shape(DRILL_CUE, TypeRole::Label, None), cx.ink(cx.styles.legend.hidden_ink))
}

pub fn drill_cue_width(cx: &Ctx<'_>) -> f32 {
    (cx.text.width(DRILL_CUE, &cx.ty(TypeRole::Label)) + cx.space(SpaceRole::Sm)).ceil()
}

pub fn band<T: Hash + Clone>(out: &mut Out<T>, key: Key, rect: Rect, role: ColourRole, cx: &Ctx<'_>) {
    out.b.rect(key, rect, &RectStyle::fill(cx.ink(role)).radius(cx.radius(RadiusRole::Control)));
}

pub fn focus_ring<T: Hash + Clone>(out: &mut Out<T>, key: Key, rect: Rect, cx: &Ctx<'_>) {
    let ring = &cx.tokens.focus_ring;
    out.b.rect(
        key,
        rect,
        &RectStyle::fill(Color::TRANSPARENT).radius(cx.radius(RadiusRole::Control)).stroke(ring.width, cx.ink(ring.colour)),
    );
}

#[derive(Clone, Debug, PartialEq)]
pub struct MissingStub {
    pub words: Option<(f32, ShapedText, Color)>,
    pub extent: Rect,
}

pub fn missing_stub(slot: Rect, label: &Formatted, right: bool, cx: &Ctx<'_>) -> MissingStub {
    let m = &cx.styles.missing;
    let t = cx.shape(&label.drawn, m.not_applicable_font, Some(slot.width().max(0.0)));
    let x = if right { slot.x1 - t.width } else { slot.x0 };
    let extent = Rect::new(x, slot.y0, x + t.width, slot.y1);
    MissingStub { words: Some((x, t, cx.ink(m.not_applicable_ink))), extent }
}

pub fn missing<T: Hash + Clone>(out: &mut Out<T>, key: Key, slot: Rect, label: &Formatted, right: bool, cx: &Ctx<'_>) -> Rect {
    let stub = missing_stub(slot, label, right, cx);
    if let Some((x, t, ink)) = &stub.words {
        out.b.text(key, Point::new(x.round(), baseline(slot.y0, slot.height(), t)), t, *ink);
    }
    stub.extent
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LegendEntry {
    pub label: String,
    pub colour: Color,
    pub hatched: bool,
    pub dash: Option<(f32, f32)>,
    pub pattern: Pattern,
    pub id: Option<Arc<str>>,
    pub hidden: bool,
    pub size: Option<f64>,
    pub art: Option<crate::Art>,
    pub folded: Vec<crate::TipRow>,
    pub folded_ids: Vec<Arc<str>>,
}

impl LegendEntry {
    pub fn new(label: impl Into<String>, colour: Color) -> Self {
        let label = label.into();
        let label = if label.trim().is_empty() || label == crate::missing::DASH { crate::missing::NAME_NOT_RECORDED.to_owned() } else { label };
        Self { label, colour, ..Self::default() }
    }

    pub fn sized(self, size: Option<f64>) -> Self {
        Self { size, ..self }
    }

    pub fn toggles(self, id: Arc<str>, hidden: &[Arc<str>]) -> Self {
        let hidden = crate::legend_toggle::is_hidden(hidden, &id);
        Self { id: Some(id), hidden, ..self }
    }

    fn sample(&self, cx: &Ctx<'_>) -> Swatch {
        if self.hidden {
            return Swatch::Legend(cx.ink(cx.styles.legend.hidden_ink), Pattern::Outlined);
        }
        let pattern = if self.hatched {
            Pattern::Missing
        } else if self.dash.is_some() {
            Pattern::Dashed
        } else {
            self.pattern
        };
        Swatch::Legend(self.colour, pattern)
    }
}

pub use crate::legend_toggle::{FEWER, MORE, more_label};

fn swatch_room(e: &LegendEntry, cx: &Ctx<'_>) -> f32 {
    let l = &cx.styles.legend;
    if e.pattern == Pattern::Words { 0.0 } else { l.swatch + l.swatch_gap }
}

fn entry_width(e: &LegendEntry, font: &scene_style::TypeStyle, cx: &Ctx<'_>) -> f32 {
    swatch_room(e, cx) + cx.text.width(&e.label, font)
}


fn more_entry(count: usize) -> LegendEntry {
    LegendEntry { pattern: Pattern::Words, id: Some(Arc::from(crate::legend_toggle::MORE_ID)), hidden: true, ..LegendEntry::new(more_label(count), Color::TRANSPARENT) }
}

pub fn legend_row(name: impl Into<String>, swatch: Option<Swatch>, art: Option<crate::Art>) -> crate::TipRow {
    crate::TipRow { swatch, art, ..crate::TipRow::new(name, crate::TipValue::Text(String::new())) }
}

pub fn legend_more(count: usize, rows: impl Iterator<Item = crate::TipRow>, named: usize, cx: &Ctx<'_>) -> LegendEntry {
    let cap = named.min(cx.styles.chrome.tooltip_rows_count as usize);
    let mut folded: Vec<_> = rows.take(cap).collect();
    if count > cap {
        folded.push(legend_row(more_label(count - cap), None, None));
    }
    LegendEntry { folded, ..more_entry(count) }
}

pub fn more_tip(entries: &[LegendEntry], anchor: Rect) -> Option<crate::Tooltip> {
    let more = entries.iter().find(|e| e.hidden && e.id.as_deref().is_some_and(crate::legend_toggle::is_more))?;
    Some(crate::Tooltip::new(more.label.clone(), None, more.folded.clone(), anchor))
}

pub fn legend_tip(entries: &[LegendEntry], id: &str, anchor: Rect) -> Option<crate::Tooltip> {
    if crate::legend_toggle::is_more(id) {
        return more_tip(entries, anchor);
    }
    let entry = entries.iter().find(|e| e.id.as_deref() == Some(id))?;
    let shown = |e: &&LegendEntry| !e.hidden && e.id.as_deref().is_some_and(|other| other != id && !crate::legend_toggle::is_more(other));
    let click = if entry.hidden { crate::tooltip::Click::Show } else if entries.iter().any(|e| shown(&e)) || entries.iter().any(|e| !e.folded_ids.is_empty()) { crate::tooltip::Click::Hide } else { return None };
    Some(crate::Tooltip { click: Some(click), ..crate::Tooltip::new(String::new(), None, Vec::new(), anchor) })
}

pub fn legend_fewer() -> LegendEntry {
    LegendEntry { pattern: Pattern::Words, id: Some(Arc::from(crate::legend_toggle::MORE_ID)), hidden: false, ..LegendEntry::new(FEWER, Color::TRANSPARENT) }
}

pub fn legend_lines(at: LegendAt, height: f32, cx: &Ctx<'_>) -> usize {
    let l = &cx.styles.legend;
    if at == LegendAt::Side {
        ((height / l.row_height).floor() as usize).max(1)
    } else if height >= l.wrap_min_height {
        usize::try_from(l.fold_row_count).unwrap_or(usize::MAX).max(1)
    } else {
        1
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fold {
    pub lines: usize,
    pub open: bool,
    pub named: usize,
}

pub fn legend_fit(entries: Vec<LegendEntry>, width: f32, fold: Fold, note: Option<&str>, at: LegendAt, cx: &Ctx<'_>) -> Vec<LegendEntry> {
    legend_fold(entries, width, fold, None, note, at, cx)
}

pub fn legend_room(lines: usize, at: LegendAt, cx: &Ctx<'_>) -> usize {
    if at == LegendAt::Side { lines.max(1) } else { lines.max(usize::try_from(cx.styles.legend.fold_row_count).unwrap_or(usize::MAX)) }
}

pub fn legend_fold(entries: Vec<LegendEntry>, width: f32, Fold { lines, open, named }: Fold, most: Option<usize>, note: Option<&str>, at: LegendAt, cx: &Ctx<'_>) -> Vec<LegendEntry> {
    let entries: Vec<LegendEntry> = entries.into_iter().filter(|e| e.hidden || e.size != Some(0.0)).collect();
    let lines = lines.max(1);
    let n = entries.len();
    let rows = |e: &[LegendEntry]| legend_rows_at(e, width, note, at, cx);
    let fits = |e: &[LegendEntry], lines: usize| rows(e).len() <= lines;
    let capped = most.is_some_and(|most| n > most + 1);
    if n == 0 {
        return entries;
    }
    let mut rank: Vec<usize> = (0..n).collect();
    rank.sort_by(|&a, &b| entries[b].size.unwrap_or(f64::NEG_INFINITY).total_cmp(&entries[a].size.unwrap_or(f64::NEG_INFINITY)));
    let with_more = |shown: usize| {
        let mut kept = vec![false; n];
        rank[..shown].iter().for_each(|&i| kept[i] = true);
        let mut e: Vec<LegendEntry> = entries.iter().zip(&kept).filter(|(_, k)| **k).map(|(e, _)| e.clone()).collect();
        e.push(more_entry(n - shown));
        e
    };
    let whole = rows(&entries).len();
    let shown = if !capped && whole <= if open { lines } else { legend_room(lines, at, cx) } {
        let lone = at != LegendAt::Side && whole > 1 && rows(&entries).last().is_some_and(|last| last.len() == 1);
        if !lone || !fits(&with_more(n - 1), whole - 1) {
            return entries;
        }
        n - 1
    } else {
        let (mut lo, mut hi) = match most {
            Some(most) => (most.min(n - 1), most.min(n - 1)),
            None => ((n - 1).min(1), n - 1),
        };
        while lo < hi {
            let mid = lo.midpoint(hi + 1);
            if fits(&with_more(mid), lines) { lo = mid } else { hi = mid - 1 }
        }
        if !fits(&with_more(lo), lines) {
            lo = 0;
        }
        lo
    };
    if open {
        let mut all = entries;
        all.push(legend_fewer());
        return all;
    }
    let mut kept = with_more(shown);
    kept.pop();
    let hidden = &rank[kept.len()..];
    let rows = hidden.iter().map(|&i| {
        let entry = &entries[i];
        legend_row(&entry.label, Some(entry.sample(cx)), entry.art.clone())
    });
    let folded_ids = hidden.iter().filter_map(|&i| entries[i].id.clone()).collect();
    kept.push(LegendEntry { folded_ids, ..legend_more(hidden.len(), rows, named, cx) });
    kept
}

pub fn legend_rows(entries: &[LegendEntry], width: f32, note: Option<&str>, cx: &Ctx<'_>) -> Vec<std::ops::Range<usize>> {
    legend_rows_at(entries, width, note, LegendAt::Top, cx)
}

pub fn legend_rows_at(entries: &[LegendEntry], width: f32, note: Option<&str>, at: LegendAt, cx: &Ctx<'_>) -> Vec<std::ops::Range<usize>> {
    if at == LegendAt::Side {
        return (0..entries.len().max(1)).map(|i| i..(i + 1).min(entries.len())).collect();
    }
    let l = &cx.styles.legend;
    let font = cx.ty(l.font);
    let reserve = note.map_or(0.0, |n| cx.text.width(n, &font).min(width * l.unit_max_ratio) + l.entry_gap);
    let limit = width - reserve;
    let mut rows = Vec::new();
    let mut start = 0;
    let mut used = 0.0;
    for (i, e) in entries.iter().enumerate() {
        let w = entry_width(e, &font, cx);
        let next = if i > start { used + l.entry_gap + w } else { w };
        if i > start && next > limit {
            rows.push(start..i);
            start = i;
            used = w;
        } else {
            used = next;
        }
    }
    if start < entries.len() || rows.is_empty() {
        rows.push(start..entries.len());
    }
    rows
}

pub fn legend_height(entries: &[LegendEntry], width: f32, height: f32, note: Option<&str>, cx: &Ctx<'_>) -> f32 {
    let l = &cx.styles.legend;
    let rows = legend_rows(entries, width, note, cx).len().max(1);
    let lines = if height >= l.wrap_min_height || rows <= legend_room(1, LegendAt::Top, cx) { rows } else { 1 };
    lines as f32 * l.row_height
}

pub fn wide(body: Rect, cx: &Ctx<'_>) -> bool {
    body.width() + cx.styles.frame.body_pad_x + cx.styles.frame.body_pad_x >= cx.styles.legend.wide_min
}

pub fn legend_split(body: Rect, entries: &[LegendEntry], note: Option<&str>, at: LegendAt, wide: bool, gap: f32, cx: &Ctx<'_>) -> crate::legend_at::Split {
    let l = &cx.styles.legend;
    let band = if entries.is_empty() && note.is_none() { 0.0 } else { legend_height(entries, body.width(), body.height(), note, cx) };
    crate::legend_at::split(body, at, wide, band, l.side_width, if band > 0.0 { gap } else { 0.0 })
}

pub fn swatch(colour: Color, radius: f32, cx: &Ctx<'_>) -> RectStyle {
    let style = RectStyle::fill(colour).radius(radius);
    if colour == cx.ink(cx.styles.missing.hatch_ground) { style.stroke(cx.hairline(), cx.ink(cx.styles.legend.missing_swatch_mark)) } else { style }
}

pub fn draw_swatch(b: &mut scene_marks::SceneBuilder, key: Key, rect: Rect, sample: Swatch, radius: f32, cx: &Ctx<'_>) {
    let colour = sample.resolve(cx.tokens);
    let pattern = match sample {
        Swatch::Paint(_, pattern) | Swatch::Legend(_, pattern) => pattern,
    };
    match pattern {
        Pattern::Solid => b.rect(key, rect, &swatch(colour, radius, cx)),
        Pattern::Missing => b.hatch(key, rect, &hatch(cx, radius)),
        Pattern::MissingCell => {
            b.rect(key, rect, &swatch(cx.ink(cx.styles.missing.hatch_ground), radius, cx));
            if let Some(hatch) = missing_cell_hatch(rect, radius, cx) {
                b.hatch(key.child("hatch"), rect, &hatch);
            }
        }
        Pattern::Hatched => b.hatch(key, rect, &hatch_in(cx, colour, radius)),
        Pattern::Striped => {
            b.rect(key, rect, &swatch(colour, radius, cx));
            b.hatch(key.child("stripes"), rect, &stripes(cx, radius));
        }
        Pattern::Outlined => b.rect(key, rect, &outline_in(cx, colour, radius)),
        Pattern::Stroke | Pattern::Dashed => {
            let st = &cx.styles.time_chart;
            let dash = if pattern == Pattern::Dashed { (st.paired_dash, st.paired_gap) } else { (0.0, 0.0) };
            let y = rect.centre().y;
            b.dashed(key, (Point::new(rect.x0, y), Point::new(rect.x1, y)), cx.stroke(StrokeRole::Series), colour, dash, 0.0);
        }
        Pattern::Dot => {
            let st = &cx.styles.heat_matrix;
            b.rect(key, rect, &RectStyle::fill(cx.ink(st.track_ground)).radius(radius));
            let d = st.own_dot.min(rect.width()).min(rect.height());
            let dot = Rect::from_size((rect.x0 + f32::midpoint(rect.width(), -d)).round(), (rect.y0 + f32::midpoint(rect.height(), -d)).round(), d, d);
            b.rect(key.child("dot"), dot, &RectStyle::fill(colour).radius(d));
        }
        Pattern::Words => {}
    }
}

pub fn legend_places(entries: &[LegendEntry], rect: Rect, note: Option<&str>, at: LegendAt, cx: &Ctx<'_>) -> Vec<Rect> {
    let l = &cx.styles.legend;
    let rows = legend_rows_at(entries, rect.width(), note, at, cx);
    let row_h = legend_row_height(rect, rows.len(), at, cx);
    let font = cx.ty(l.font);
    let mut out = Vec::with_capacity(entries.len());
    for (r, range) in rows.iter().enumerate() {
        let top = rect.y0 + row_h * r as f32;
        let mut x = rect.x0;
        for e in &entries[range.clone()] {
            let room = swatch_room(e, cx);
            let w = room + cx.text.width(&e.label, &font).min((rect.x1 - x - room).max(0.0));
            out.push(Rect::new(x, top, x + w, top + row_h));
            x += w + l.entry_gap;
        }
    }
    out
}

fn legend_row_height(rect: Rect, rows: usize, at: LegendAt, cx: &Ctx<'_>) -> f32 {
    let even = if rows == 0 { rect.height() } else { rect.height() / rows as f32 };
    if at == LegendAt::Side { even.min(cx.styles.legend.row_height) } else { even }
}

pub fn legend<T: Hash + Clone>(out: &mut Out<T>, key: Key, rect: Rect, entries: &[LegendEntry], note: Option<&str>, cx: &Ctx<'_>) {
    legend_at(out, key, rect, entries, note, LegendAt::Top, cx);
}

pub fn legend_at<T: Hash + Clone>(out: &mut Out<T>, key: Key, rect: Rect, entries: &[LegendEntry], note: Option<&str>, at: LegendAt, cx: &Ctx<'_>) {
    let l = &cx.styles.legend;
    let rows = legend_rows_at(entries, rect.width(), note, at, cx);
    let row_h = legend_row_height(rect, rows.len(), at, cx);
    let (ink, hidden_ink) = (cx.ink(l.ink), cx.ink(l.hidden_ink));
    let radius = cx.radius(l.swatch_radius).min(l.swatch_radius_max);
    for (r, range) in rows.iter().enumerate() {
        let top = rect.y0 + row_h * r as f32;
        let mut x = rect.x0;
        for i in range.clone() {
            let e = &entries[i];
            let k = key.child(i);
            let sw = Rect::from_size(x, (top + f32::midpoint(row_h, -l.swatch)).round(), l.swatch, l.swatch);
            if e.pattern == Pattern::Words {
                if let Some(t) = cx.fit_words(&e.label, l.font, (rect.x1 - x).max(0.0)) {
                    out.b.text(k.child("label"), Point::new(x.round(), baseline(top, row_h, &t)), &t, hidden_ink);
                    x += t.width + l.entry_gap;
                }
                continue;
            }
            draw_swatch(&mut out.b, k, sw, e.sample(cx), radius, cx);
            let tx = sw.x1 + l.swatch_gap;
            x = match cx.fit_words(&e.label, l.font, (rect.x1 - tx).max(0.0)) {
                Some(t) => {
                    out.b.text(k.child("label"), Point::new(tx.round(), baseline(top, row_h, &t)), &t, if e.hidden { hidden_ink } else { ink });
                    if e.hidden {
                        strike(out, k.child("strike"), (tx, tx + t.width), (top, row_h), hidden_ink, cx);
                    }
                    tx + t.width + l.entry_gap
                }
                None => sw.x1 + l.entry_gap,
            };
        }
        if r == 0
            && let Some(n) = note
        {
            if let Some(t) = cx.fit_words(n, l.font, rect.width() * l.unit_max_ratio) {
                let x = (rect.x1 - t.width).round();
                out.b.text(key.child("note"), Point::new(x, baseline(top, row_h, &t)), &t, ink);
                out.node(scene_marks::Node::new(key.child("note"), scene_marks::Role::Label, Rect::new(x, top, x + t.width, top + row_h)).name(n.to_owned()));
            }
        }
    }
}

pub fn strike<T: Hash + Clone>(out: &mut Out<T>, key: Key, (x0, x1): (f32, f32), (top, height): (f32, f32), ink: Color, cx: &Ctx<'_>) {
    let y = (top + f32::midpoint(height, 0.0)).round();
    out.b.line(key, (Point::new(x0.round(), y), Point::new(x1.round(), y)), cx.hairline(), ink);
}

pub fn softened(paint: crate::model::Paint, soft: bool, cx: &Ctx<'_>) -> Color {
    let colour = paint.resolve(cx.tokens);
    if soft && matches!(paint, crate::model::Paint::Recorded(_)) {
        let st = &cx.styles.time_chart;
        crate::ctx::mix(colour, cx.ink(st.soft_tint), st.soft_ratio)
    } else {
        colour
    }
}

pub fn tick_label(tick: Decimal, format: &Format) -> String {
    let fixed = Fixed::new(tick.units, tick.scale).unwrap_or(Fixed::ZERO);
    format_shown(fixed, format).unwrap_or_else(|_| format_shown(fixed, &Format::Amount).expect("amounts have no range limit"))
}

fn significant(text: &str) -> String {
    let digits: String = text.chars().filter(char::is_ascii_digit).collect();
    digits.trim_end_matches('0').to_owned()
}

pub fn tick_labels(ticks: &[Decimal], format: &Format) -> Vec<String> {
    let compact: Option<Vec<String>> = ticks
        .iter()
        .map(|d| {
            let fixed = Fixed::new(d.units, d.scale).ok()?;
            let c = crate::format::format_compact(fixed, format).ok()?;
            (!c.compacted || significant(&c.text) == significant(&d.units.to_string())).then_some(c.text)
        })
        .collect();
    let labels = compact.filter(|labels| ticks.iter().zip(labels).any(|(d, l)| l.len() < tick_label(*d, format).len())).unwrap_or_else(|| ticks.iter().map(|d| tick_label(*d, format)).collect());
    if !blurred(&labels) {
        return labels;
    }
    let detailed = match format {
        Format::Date | Format::ClockSeconds => format.clone(),
        Format::Share => Format::Number(NumberFormat::new(MAX_DISPLAY_DECIMALS).percent(Percent::Fraction)),
        Format::Percent2 | Format::Progress | Format::WholePercent | Format::RecordedPercent(_) => Format::Percent2,
        Format::Number(number) => Format::Number(NumberFormat { decimals: MAX_DISPLAY_DECIMALS, ..number.clone() }),
        Format::Amount | Format::Decimal1 | Format::Integer | Format::Width => Format::Amount,
    };
    let mut kept: Vec<String> = Vec::with_capacity(ticks.len());
    for tick in ticks {
        let label = tick_label(*tick, &detailed);
        let repeated = kept.contains(&label);
        kept.push(if repeated { String::new() } else { label });
    }
    kept
}

fn blurred(labels: &[String]) -> bool {
    labels.iter().enumerate().any(|(i, l)| l.starts_with('<') || l.starts_with(&format!("{}<", crate::format::MINUS)) || labels[..i].contains(l))
}

pub fn text_at<T: Hash + Clone>(out: &mut Out<T>, key: Key, text: &ShapedText, x: f32, row: (f32, f32), ink: Color) -> Rect {
    out.b.text(key, Point::new(x.round(), baseline(row.0, row.1, text)), text, ink);
    Rect::new(x, row.0, x + text.width, row.0 + row.1)
}

#[cfg(test)]
mod tests {
    use scene_marks::Color;
    use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};

    use super::{Fold, LegendEntry, Resolve, legend_fold};
    use crate::ctx::Ctx;
    use crate::legend_at::LegendAt;
    use crate::model::{Paint, UnknownRole};
    use crate::testing::MonoMeasure;

    #[test]
    fn a_folded_legend_keeps_its_largest_keys_in_drawn_order_and_more_names_the_rest_largest_first() {
        let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE);
        let styles = FamilyStyles::at(Scale::ONE);
        let text = MonoMeasure { em: 0.5 };
        let cx = Ctx::new(&tokens, &styles, &text, 0);
        let entries: Vec<LegendEntry> = [("Armour", 3.0), ("Support", 1.0), ("Infantry", 50.0), ("Cavalry", 8.0), ("Marines", 2.0)]
            .into_iter()
            .enumerate()
            .map(|(slot, (name, size))| LegendEntry::new(name, Paint::Series(slot as u8).resolve(&tokens)).sized(Some(size)))
            .collect();
        let width = (1..400).map(|w| w as f32).find(|&w| legend_fold(entries.clone(), w, Fold { lines: 1, open: false, named: 12 }, None, None, LegendAt::Top, &cx).len() == 3).expect("some width keeps two keys");
        let kept = legend_fold(entries.clone(), width, Fold { lines: 1, open: false, named: 12 }, None, None, LegendAt::Top, &cx);
        let names: Vec<&str> = kept.iter().map(|e| e.label.as_str()).collect();
        assert_eq!(names, ["Infantry", "Cavalry", "+3 More"], "the two largest keys stay, in the order their marks are drawn");
        let toggles = entries.iter().map(|e| e.clone().toggles(e.label.as_str().into(), &[])).collect();
        let one = legend_fold(toggles, width, Fold { lines: 1, open: false, named: 1 }, Some(1), None, LegendAt::Top, &cx);
        let ids = crate::legend_toggle::ids(&one);
        assert!(crate::legend_toggle::can_hide(&[], &ids, "Infantry"), "the only visible key can be hidden while other series are folded");
        let hidden = ["Armour", "Support", "Cavalry", "Marines"].map(std::sync::Arc::from);
        assert!(!crate::legend_toggle::can_hide(&hidden, &ids, "Infantry"), "the last plotted series stays visible");
        assert!(crate::legend_toggle::can_hide(&hidden[..3], &ids, "Infantry"), "a plotted series beyond the hover list still counts");
        let tip = super::more_tip(&kept, scene_marks::Rect::default()).expect("the folded legend opens a key");
        let names: Vec<&str> = tip.rows.iter().map(|row| row.label.as_str()).collect();
        assert_eq!(names, ["Armour", "Marines", "Support"], "+3 More names what it hides, largest first");
        for (row, i) in tip.rows.iter().zip([0, 4, 1]) {
            assert_eq!(row.swatch.map(|p| p.resolve(&tokens)), Some(entries[i].colour), "{} keeps its legend colour", row.label);
        }
        let limit = styles.chrome.tooltip_rows_count as usize;
        let many = entries.iter().cycle().take(limit + 7).cloned().collect();
        let kept = legend_fold(many, width, Fold { lines: 1, open: false, named: limit + 4 }, Some(0), None, LegendAt::Top, &cx);
        let tip = super::more_tip(&kept, scene_marks::Rect::default()).unwrap();
        let rows = tip.summary(limit);
        assert!(rows.len() <= limit, "the overflow hover keeps the card's cap");
        assert_eq!(rows.last().unwrap().label, "+7 More");
        let plain: Vec<LegendEntry> = entries.iter().map(|e| LegendEntry { size: None, ..e.clone() }).collect();
        let first = legend_fold(plain, width, Fold { lines: 1, open: false, named: 12 }, None, None, LegendAt::Top, &cx);
        assert_eq!(first.iter().map(|e| e.label.as_str()).collect::<Vec<_>>()[..2], ["Armour", "Support"], "keys without a size keep the order they come in");
    }

    #[test]
    fn a_legend_drops_keys_that_draw_nothing_shows_every_key_on_a_second_line_and_never_spends_a_line_on_one() {
        let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE);
        let styles = FamilyStyles::at(Scale::ONE);
        let text = MonoMeasure { em: 0.5 };
        let cx = Ctx::new(&tokens, &styles, &text, 0);
        let keys = |named: &[(&str, f64)]| named.iter().map(|&(name, size)| LegendEntry::new(name, Color::hex(0xffffff)).sized(Some(size))).collect::<Vec<_>>();
        let rows = |e: &[LegendEntry], w: f32| super::legend_rows_at(e, w, None, LegendAt::Top, &cx).len();
        let names = |e: &[LegendEntry]| e.iter().map(|e| e.label.clone()).collect::<Vec<_>>();
        let fold = |lines: usize| Fold { lines, open: false, named: 12 };
        let four = keys(&[("Destroyer", 50.0), ("Submarine", 40.0), ("Cruiser", 9.0), ("Carrier", 3.0)]);
        let width = (1..2000).map(|w| w as f32).find(|&w| rows(&four, w) == 1).expect("four keys fit one line somewhere") - 1.0;
        assert_eq!(rows(&four[..3], width), 1);
        let kept = legend_fold(four.clone(), width, fold(2), None, None, LegendAt::Top, &cx);
        assert_eq!(names(&kept), ["Destroyer", "Submarine", "Cruiser", "+1 More"], "a key alone on a second line folds into +1 More when that fits the first, the smallest one going");
        let five = keys(&[("Destroyer", 50.0), ("Submarine", 40.0), ("Cruiser", 9.0), ("Carrier", 3.0), ("Frigate", 2.0)]);
        let two = (1..2000).map(|w| w as f32).find(|&w| rows(&five, w) == 2 && super::legend_rows_at(&five, w, None, LegendAt::Top, &cx).last().is_some_and(|r| r.len() > 1)).expect("five keys take two full lines somewhere");
        let short = legend_fold(five.clone(), two, fold(1), None, None, LegendAt::Top, &cx);
        assert_eq!(names(&short), names(&five), "a short body takes a second line to show every key rather than fold them");
        assert_eq!(super::legend_height(&short, two, 100.0, None, &cx), 2.0 * styles.legend.row_height, "and its band is two lines tall");
        let with_none = [four.clone(), keys(&[("Battleship", 0.0)])].concat();
        assert_eq!(names(&legend_fold(with_none, 2000.0, fold(2), None, None, LegendAt::Top, &cx)), names(&four), "a key whose series draws nothing is not listed");
    }

    #[test]
    fn a_role_the_design_does_not_know_is_drawn_as_missing() {
        let tokens = scene_style::Tokens::resolve(scene_style::Theme::built_in(scene_style::Mode::Dark), scene_style::Scale::ONE);
        let unknown = Paint::UnknownRole(UnknownRole::named("a-role-from-a-newer-design"));
        assert_eq!(unknown.resolve(&tokens), Paint::Role(scene_style::ColourRole::Missing).resolve(&tokens));
    }

    #[test]
    fn a_recorded_colour_resolves_through_the_mark_floor_of_its_scheme() {
        use scene_style::{Mode, Scale, Srgb8, Theme, Tokens};
        let grey = scene_marks::Color::rgba(0x3d, 0x3f, 0x40, 0xff);
        let pale = scene_marks::Color::rgba(0xf4, 0xe8, 0x9a, 0xff);
        for mode in [Mode::Dark, Mode::Light] {
            let tokens = Tokens::resolve(Theme::built_in(mode), Scale::ONE);
            for c in [grey, pale] {
                let drawn = Paint::Recorded(c).resolve(&tokens);
                let at = tokens.marks.contrast(Srgb8::new(drawn.r(), drawn.g(), drawn.b()));
                assert!(at >= scene_style::mark_floor(), "{mode:?}: {c:?} drawn as {drawn:?} clears only {at:.2}");
            }
        }
        let dark = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE);
        assert_eq!(Paint::Recorded(pale).resolve(&dark), pale, "a colour already legible on its surface is drawn as recorded");
        let raw = Tokens::resolve(&Theme::built_in(Mode::Dark).clone().with_raw_recorded(true), Scale::ONE);
        assert_ne!(Paint::Recorded(grey).resolve(&dark), grey, "adjusted, a dark grey is lifted on the dark theme");
        assert_eq!(Paint::Recorded(grey).resolve(&raw), grey, "raw, every recorded colour is drawn exactly as the game recorded it");
    }

    #[test]
    fn a_widgets_series_keep_their_slots_colour_unless_one_already_shown_looks_like_it() {
        use widget_data::series::SeriesColours;
        use scene_style::{Mode, Scale, Theme, Tokens};
        for mode in [Mode::Dark, Mode::Light] {
            let tokens = Tokens::resolve(Theme::built_in(mode), Scale::ONE);
            let ramp = &tokens.series;
            let room = SeriesColours::room(&tokens);
            assert!((7..=ramp.len()).contains(&room), "{mode:?}: {room} colours apart");
            let mut book = SeriesColours::new(&tokens);
            let dealt = book.deal((0..40u8).map(|s| (s, Paint::Series(s))));
            let got: Vec<usize> = (0..40u8).filter_map(|s| dealt.get(&s).flatten()).map(usize::from).collect();
            assert_eq!(got.len(), room, "{mode:?}: as many series as colours apart, the rest fold into Other");
            for (n, &a) in got.iter().enumerate() {
                assert!(got[n + 1..].iter().all(|&b| ramp.apart(a, b)), "{mode:?}: {a} looks like another shown slot");
            }
            assert_eq!((dealt.get(&0), dealt.get(&7)), (Some(Some(0)), Some(Some(7))), "{mode:?}: a slot apart from the rest keeps its own colour");
            let mut two = SeriesColours::new(&tokens);
            let shared = two.deal([("laws", Paint::Series(0)), ("ideas", Paint::Series(0))]);
            assert_eq!(shared.get(&"ideas"), Some(Some(0)), "{mode:?}: of two series given one slot, the first by name keeps it");
            assert!(shared.get(&"laws").flatten().is_some_and(|s| s != 0 && ramp.apart(0, usize::from(s))), "{mode:?}: and the other takes a colour apart from it");
            assert_eq!(shared.paint(&"ideas", Paint::Series(0)), Some(Paint::Series(0)), "{mode:?}: a series is drawn in the slot it was dealt");
            assert_eq!(shared.paint(&"unseen", Paint::Series(3)), Some(Paint::Series(3)), "{mode:?}: a series the deal never saw keeps its slot");

            let country = Paint::Series(0).resolve(&tokens);
            let mut mixed = SeriesColours::new(&tokens);
            let met = mixed.deal([("GER", Paint::Recorded(country)), ("laws", Paint::Series(0)), ("ideas", Paint::Series(1))]);
            assert_eq!(met.paint(&"GER", Paint::Recorded(country)), Some(Paint::Recorded(country)), "{mode:?}: a country keeps the game's colour");
            let laws = met.paint(&"laws", Paint::Series(0)).map(|p| p.resolve(&tokens));
            assert!(laws.is_some_and(|c| c != country && ramp.colours().iter().position(|r| Color::from(*r) == c).is_some_and(|at| ramp.apart(0, at))), "{mode:?}: a category steps away from a shown country it looks like, as from a category");
            assert_eq!(met.paint(&"ideas", Paint::Series(1)), Some(Paint::Series(1)), "{mode:?}: a category apart from every shown country keeps its slot");

            let mut full = SeriesColours::new(&tokens);
            let folded = full.deal((0..40u8).map(|s| (s, Paint::Series(s))));
            assert!((0..40u8).any(|s| folded.paint(&s, Paint::Series(s)).is_none()), "{mode:?}: a series past the ramp is drawn as Other, not in a colour another holds");
        }
    }
}
