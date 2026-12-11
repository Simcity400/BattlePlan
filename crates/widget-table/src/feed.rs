use std::sync::Arc;

use scene_marks::{Color, Point, Rect, ShapedText};
use scene_style::{Density, RadiusRole, TypeRole};
use widget_core::ctx::{Ctx, baseline};
use widget_core::date::{HOUR_EPOCH, HOURS_PER_DAY, MONTH_NAMES, clock, format_time, short_month};
use widget_core::icons::Icon;
use widget_core::model::RowKey;
use widget_core::tooltip::{TipRow, TipValue, Tooltip};
use widget_core::{Art, TextValue};

use crate::layout::{Mark, ROW, TableTarget};
use widget_models::table::feed as key;

use crate::model::{Feed, FlagList, TableCell, TableModel, Who};
use crate::order::{LineKind, Ordered};

pub const FLAG: &str = "flag:";

pub fn of(model: &TableModel) -> Option<Feed> {
    model.spec().log.and_then(|l| l.feed)
}

#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
enum Size {
    Tiny,
    Compressed,
    Medium,
    Wide,
}

fn size(width: f32, cx: &Ctx<'_>) -> Size {
    let st = &cx.styles.table;
    if width >= st.feed_wide_min {
        Size::Wide
    } else if width >= st.feed_medium_min {
        Size::Medium
    } else if width >= st.feed_compressed_min {
        Size::Compressed
    } else {
        Size::Tiny
    }
}

#[derive(Clone, Copy)]
struct Cols {
    title: Option<usize>,
    actor: Option<usize>,
    chosen: Option<usize>,
    targets: Option<usize>,
    seen: Option<usize>,
    kind: Option<usize>,
}

impl Cols {
    fn of(m: &TableModel) -> Self {
        Cols { title: m.column(key::TITLE), actor: m.column(key::ACTOR), chosen: m.column(key::CHOSEN), targets: m.column(key::TARGETS), seen: m.column(key::SEEN), kind: m.column(key::KIND) }
    }
}

fn who(m: &TableModel, r: usize, c: Option<usize>) -> Option<&Who> {
    match m.rows.cell(r, c?) {
        TableCell::Who(w) => Some(w),
        _ => None,
    }
}

fn text(m: &TableModel, r: usize, c: Option<usize>) -> Option<&TextValue> {
    match m.rows.cell(r, c?) {
        TableCell::Text(t, _) => Some(t),
        _ => None,
    }
}

fn flags(m: &TableModel, r: usize, c: Option<usize>) -> &[Who] {
    match c.map(|c| m.rows.cell(r, c)) {
        Some(TableCell::Flags(FlagList::Listed(list, _))) => list,
        _ => &[],
    }
}

fn words(t: &TextValue) -> String {
    crate::facts::name_of(t).drawn
}

fn partial(t: &TextValue) -> Option<&str> {
    match t {
        TextValue::Partial { reason, .. } => Some(reason.as_str()),
        _ => None,
    }
}

struct Moment<'m> {
    key: &'m RowKey,
    hour: i32,
    title: Option<&'m Who>,
    actor: Option<&'m Who>,
    chosen: Option<&'m TextValue>,
    targets: &'m [Who],
    seen: &'m [Who],
    kind: Option<&'m TextValue>,
}

impl Moment<'_> {
    fn news(&self) -> bool {
        !self.seen.is_empty()
    }

    fn war(&self) -> bool {
        self.kind.is_some()
    }

    fn title(&self) -> TextValue {
        self.title.map_or_else(|| TextValue::NotApplicable(widget_core::Reason::new("The moment names no title").expect("fixed reason")), |w| w.name.clone())
    }

    fn art(&self) -> Option<&Art> {
        self.title.and_then(|w| w.art.as_ref())
    }
}

fn moment(m: &TableModel, c: Cols, r: usize) -> Moment<'_> {
    Moment {
        key: m.rows.key(r),
        hour: m.rows.info(r).hour.unwrap_or(m.hour),
        title: who(m, r, c.title),
        actor: who(m, r, c.actor),
        chosen: text(m, r, c.chosen),
        targets: flags(m, r, c.targets),
        seen: flags(m, r, c.seen),
        kind: text(m, r, c.kind).filter(|t| t.text().is_some()),
    }
}

fn day_of(hour: i32) -> i32 {
    (hour - HOUR_EPOCH + 1).div_euclid(HOURS_PER_DAY)
}

fn year_of(hour: i32) -> Option<i32> {
    clock(hour).map(|d| d.year)
}

fn day_words(hour: i32, year: bool) -> String {
    clock(hour).map_or_else(String::new, |d| if year { format!("{} {} {}", d.day, short_month(d.month), d.year) } else { format!("{} {}", d.day, short_month(d.month)) })
}

fn day_width(cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.table;
    let role = cx.ty(st.feed_day_font);
    (1..=MONTH_NAMES.len()).filter_map(|month| u8::try_from(month).ok()).map(|month| cx.text.width(&format!("30 {}", short_month(month)), &role).ceil()).fold(st.feed_day_width, f32::max)
}

fn hour_words(hour: i32) -> String {
    clock(hour).map_or_else(String::new, |d| format_time(d.hour))
}

#[derive(Clone, Copy, Default)]
struct Lead {
    year: Option<i32>,
    gap: bool,
}

fn lead(model: &TableModel, order: &Ordered, line: usize, start: usize) -> Lead {
    let hour = |i: usize| order.lines.get(i).filter(|l| l.kind == LineKind::Row).and_then(|l| model.rows.info(l.row as usize).hour);
    let Some(me) = hour(line) else { return Lead::default() };
    let before = (start..line).rev().find_map(hour);
    match before {
        None => Lead { year: year_of(me), gap: false },
        Some(b) if year_of(b) != year_of(me) => Lead { year: year_of(me), gap: false },
        Some(b) => Lead { year: None, gap: day_of(b) != day_of(me) },
    }
}

fn lead_height(feed: Feed, lead: Lead, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.table;
    match feed {
        Feed::Day => lead.year.map_or(0.0, |_| st.group_head_height) + if lead.gap { st.feed_day_gap } else { 0.0 },
        Feed::Cards => 0.0,
    }
}

fn line_h(role: TypeRole, cx: &Ctx<'_>) -> f32 {
    cx.ty(role).line_height
}

fn art_size(density: Density, width: f32, cx: &Ctx<'_>) -> (f32, f32) {
    let st = &cx.styles.table;
    let (w, h) = (st.feed_art_w.get(density), st.feed_art_h.get(density));
    if size(width, cx) <= Size::Compressed && density != Density::Compact { (st.feed_art_compressed_w, st.feed_art_compressed_h) } else { (w, h) }
}

fn date_texts(hour: i32, width: f32, cx: &Ctx<'_>) -> Option<(String, String)> {
    (size(width, cx) >= Size::Medium).then(|| (day_words(hour, width >= cx.styles.table.feed_card_year_min), hour_words(hour)))
}

struct CardText {
    title: Vec<ShapedText>,
    room: f32,
    date: Option<(ShapedText, ShapedText)>,
}

fn card_text(m: &Moment<'_>, width: f32, density: Density, cx: &Ctx<'_>) -> CardText {
    let st = &cx.styles.table;
    let (aw, _) = art_size(density, width, cx);
    let date = date_texts(m.hour, width, cx).map(|(d, h)| (cx.shape(&d, TypeRole::Label, None), cx.shape(&h, TypeRole::Label, None)));
    let date_w = date.as_ref().map_or(0.0, |(d, h)| d.width.max(h.width) + st.feed_part_gap);
    let room = (width - aw - cx.styles.card.gap - date_w).max(0.0);
    let title = cx.wrap_clamped(&words(&m.title()), st.feed_title_font, room - partial(&m.title()).map_or(0.0, |_| cx.styles.card.partial_dot + cx.styles.card.partial_dot_gap), cx.styles.card.title_max_lines_count as usize);
    CardText { title, room, date }
}

fn card_height(m: &Moment<'_>, width: f32, density: Density, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.table;
    let t = card_text(m, width, density, cx);
    let (_, ah) = art_size(density, width, cx);
    let chosen = m.chosen.is_some() && density != Density::Compact;
    let text = line_h(st.feed_title_font, cx) * t.title.len().max(1) as f32 + line_h(TypeRole::Label, cx) + if chosen { line_h(TypeRole::Label, cx) } else { 0.0 };
    (st.feed_row_pad_y + st.feed_row_pad_y + ah.max(text)).round()
}

pub fn heights(model: &TableModel, order: &Ordered, width: f32, density: Density, cx: &Ctx<'_>) -> Vec<f32> {
    let Some(feed) = of(model) else { return Vec::new() };
    let st = &cx.styles.table;
    let c = Cols::of(model);
    let row_h = st.row_height.get(density);
    let mut out = vec![row_h; order.lines.len()];
    for span in &order.panes {
        for i in span.start as usize..(span.end as usize).min(out.len()) {
            let l = &order.lines[i];
            out[i] = match l.kind {
                LineKind::Row => {
                    let r = l.row as usize;
                    let m = moment(model, c, r);
                    let band = match feed {
                        Feed::Day => row_h,
                        Feed::Cards => card_height(&m, width, density, cx),
                    };
                    lead_height(feed, lead(model, order, i, span.start as usize), cx) + band
                }
                LineKind::Gap(from, _) if crate::layout::is_marker(model, from) => cx.styles.table.marker_row_height,
                LineKind::Gap(..) => row_h,
                LineKind::Group(_) => st.group_head_height,
            };
        }
    }
    out
}

struct Pen<'a, 'b> {
    marks: &'a mut Vec<(u16, Mark)>,
    areas: &'a mut Vec<(TableTarget, Rect)>,
    cx: &'a Ctx<'b>,
}

impl Pen<'_, '_> {
    fn text(&mut self, x: f32, top: f32, height: f32, text: ShapedText, ink: Color) -> f32 {
        let w = text.width;
        let y = baseline(top, height, &text);
        self.marks.push((ROW, Mark::Text { origin: Point::new(x.round(), y), text, ink }));
        w
    }

    fn art(&mut self, rect: Rect, art: Option<&Art>, name: &str, alone: bool) {
        let radius = self.cx.radius(RadiusRole::Mark).min(f32::midpoint(rect.height(), 0.0));
        let art = art.cloned().unwrap_or_else(|| Art::new("", name));
        self.marks.push((ROW, Mark::Art { rect, art, radius, alone }));
    }

    fn flag(&mut self, rect: Rect, w: &Who, target: TableTarget) {
        let rect = Rect::from_size(rect.x0.round(), rect.y0.round(), rect.width(), rect.height());
        self.art(rect, w.art.as_ref(), &words(&w.name), true);
        self.areas.push((target, rect));
    }

    fn icon(&mut self, rect: Rect, icon: Icon, ink: Color) {
        self.marks.push((ROW, Mark::Icon { rect, icon, ink }));
    }

    fn rule(&mut self, x0: f32, x1: f32, y: f32) {
        let st = &self.cx.styles.table;
        self.marks.push((ROW, Mark::Rule { rect: Rect::new(x0, y - self.cx.hairline(), x1, y), role: st.divider }));
    }

    fn dot(&mut self, x: f32, top: f32, height: f32) -> f32 {
        let card = &self.cx.styles.card;
        let d = card.partial_dot;
        let rect = Rect::from_size((x + card.partial_dot_gap).round(), (top + f32::midpoint(height, -d)).round(), d, d);
        self.marks.push((ROW, Mark::Fill { rect: rect.into(), colour: self.cx.ink(card.partial_mark), radius: f32::midpoint(d, 0.0), eased: false }));
        card.partial_dot_gap + d
    }
}

fn flag_key(row: &RowKey, column: &str, at: usize) -> TableTarget {
    TableTarget::Cell(row.clone(), Arc::from(format!("{FLAG}{column}:{at}")))
}

#[expect(clippy::too_many_arguments, reason = "a feed row is drawn from its line, its place and its look")]
pub fn row_marks(model: &TableModel, order: &Ordered, line: usize, start: usize, hovered: bool, x0: f32, width: f32, density: Density, cx: &Ctx<'_>, marks: &mut Vec<(u16, Mark)>, areas: &mut Vec<(TableTarget, Rect)>) -> Option<Rect> {
    let feed = of(model)?;
    let st = &cx.styles.table;
    let c = Cols::of(model);
    let l = &order.lines[line];
    let r = l.row as usize;
    let m = moment(model, c, r);
    let x1 = x0 + width;
    let lead = lead(model, order, line, start);
    let mut pen = Pen { marks, areas, cx };
    let mut top = 0.0;
    if let (Feed::Day, Some(year)) = (feed, lead.year) {
        let h = st.group_head_height;
        let t = cx.shape(&year.to_string(), st.feed_day_font, None);
        pen.text(x0, top, h, t, cx.ink(st.secondary_ink));
        pen.rule(x0, x1, top + h);
        top += h;
    }
    if feed == Feed::Day && lead.gap {
        top += st.feed_day_gap;
    }
    let band_h = match feed {
        Feed::Day => st.row_height.get(density),
        Feed::Cards => card_height(&m, width, density, cx),
    };
    let band = Rect::new(x0, top, x1, top + band_h);
    if hovered {
        pen.marks.push((ROW, Mark::Band { rect: band, role: st.hover_band }));
    }
    pen.areas.push((TableTarget::Row(m.key.clone()), band));
    let strip = match feed {
        Feed::Day => (band.y0, band.height()),
        Feed::Cards => (band.y1 - st.row_height.get(density).min(band.height()), st.row_height.get(density).min(band.height())),
    };
    let view = (hovered && crate::layout::opens(model, r, cx)).then(|| crate::layout::view_marks(m.key, x1, strip, cx, pen.marks, pen.areas));
    let band = match (feed, view) {
        (Feed::Day, Some(v)) => Rect::new(band.x0, band.y0, v.x0, band.y1),
        _ => band,
    };
    let first = lead.year.is_some() || lead.gap || line == start || day_of(m.hour) != order.lines[start..line].iter().rev().find(|x| x.kind == LineKind::Row).and_then(|x| model.rows.info(x.row as usize).hour).map_or(i32::MIN, day_of);
    match feed {
        Feed::Day => day_row(&m, band, first, hovered, &mut pen),
        Feed::Cards => card_row(&m, band, density, &mut pen),
    }
    pen.rule(x0, x1, band.y1);
    view
}

fn targets(pen: &mut Pen<'_, '_>, m: &Moment<'_>, right: f32, top: f32, height: f32, wide: bool) -> f32 {
    let st = &pen.cx.styles.table;
    if m.targets.is_empty() {
        return right;
    }
    let cap = if wide { st.feed_target_wide_count } else { st.feed_target_narrow_count } as usize;
    let shown = if m.targets.len() > cap && !wide { cap } else { m.targets.len().min(cap) };
    let more = m.targets.len() - shown;
    let mut x = right;
    if more > 0 {
        let t = pen.cx.shape(&format!("+{more}"), TypeRole::Label, None);
        x -= t.width;
        pen.text(x, top, height, t, pen.cx.ink(st.tertiary_ink));
        x -= st.flags_gap;
    }
    for (i, w) in m.targets[..shown].iter().enumerate().rev() {
        x -= st.flag_w;
        pen.flag(Rect::from_size(x, top + f32::midpoint(height, -st.flag_h), st.flag_w, st.flag_h), w, flag_key(m.key, key::TARGETS, i));
        if i > 0 {
            x -= st.flags_gap;
        }
    }
    x -= st.feed_part_gap;
    let s = pen.cx.styles.frame.chevron_size;
    let rect = Rect::from_size((x - s).round(), (top + f32::midpoint(height, -s)).round(), s, s);
    pen.icon(rect, Icon::ChevronRight, pen.cx.ink(st.tertiary_ink));
    x - s - st.feed_part_gap
}

fn lead_mark(pen: &mut Pen<'_, '_>, m: &Moment<'_>, rect: Rect) {
    let st = &pen.cx.styles.table;
    if m.news() {
        let s = st.flag_h;
        pen.icon(Rect::from_size((rect.x0 + f32::midpoint(rect.width(), -s)).round(), (rect.y0 + f32::midpoint(rect.height(), -s)).round(), s, s), Icon::Globe, pen.cx.ink(st.tertiary_ink));
    } else if let Some(actor) = m.actor {
        pen.flag(rect, actor, flag_key(m.key, key::ACTOR, 0));
    }
}

fn title_marks(pen: &mut Pen<'_, '_>, m: &Moment<'_>, x: f32, room: f32, top: f32, height: f32, role: TypeRole) -> f32 {
    let st = &pen.cx.styles.table;
    let title = m.title();
    let dot = partial(&title).map_or(0.0, |_| pen.cx.styles.card.partial_dot + pen.cx.styles.card.partial_dot_gap);
    let t = pen.cx.fit_label(&words(&title), role, (room - dot).max(0.0));
    let (w, cut) = (t.width, t.truncated);
    let ink = if title.text().is_some() { pen.cx.ink(st.primary_ink) } else { pen.cx.ink(st.missing_ink) };
    pen.text(x, top, height, t, ink);
    let mut end = x + w;
    if dot > 0.0 {
        end += pen.dot(end, top, height);
    }
    if cut || dot > 0.0 {
        pen.areas.push((TableTarget::Cell(m.key.clone(), Arc::from(key::TITLE)), Rect::new(x, top, end, top + height)));
    }
    end
}

fn chosen_marks(pen: &mut Pen<'_, '_>, m: &Moment<'_>, x: f32, room: f32, top: f32, height: f32) {
    let st = &pen.cx.styles.table;
    let Some(chosen) = m.chosen else { return };
    let tick = st.feed_tick;
    pen.icon(Rect::from_size(x.round(), (top + f32::midpoint(height, -tick)).round(), tick, tick), Icon::Check, pen.cx.ink(st.accent_mark));
    let tx = x + tick + f32::midpoint(st.feed_part_gap, 0.0);
    let dot = partial(chosen).map_or(0.0, |_| pen.cx.styles.card.partial_dot + pen.cx.styles.card.partial_dot_gap);
    let t = pen.cx.fit_label(&words(chosen), TypeRole::Label, (room - tick - f32::midpoint(st.feed_part_gap, 0.0) - dot).max(0.0));
    let (w, cut) = (t.width, t.truncated);
    pen.text(tx, top, height, t, pen.cx.ink(st.secondary_ink));
    let mut end = tx + w;
    if dot > 0.0 {
        end += pen.dot(end, top, height);
    }
    if cut || dot > 0.0 {
        pen.areas.push((TableTarget::Cell(m.key.clone(), Arc::from(key::CHOSEN)), Rect::new(tx, top, end, top + height)));
    }
}

fn day_row(m: &Moment<'_>, band: Rect, first: bool, hovered: bool, pen: &mut Pen<'_, '_>) {
    let cx = pen.cx;
    let st = &cx.styles.table;
    let size = size(band.width(), cx);
    let (top, h) = (band.y0, band.height());
    let mut x = band.x0;
    let day_w = if size == Size::Tiny { cx.shape("30", st.feed_day_font, None).width } else { day_width(cx) };
    if first {
        let words = if size == Size::Tiny { clock(m.hour).map_or_else(String::new, |d| d.day.to_string()) } else { day_words(m.hour, false) };
        let t = cx.fit_label(&words, st.feed_day_font, day_w);
        pen.text(x, top, h, t, cx.ink(st.secondary_ink));
    }
    x += day_w + st.feed_part_gap;
    lead_mark(pen, m, Rect::from_size(x, top + f32::midpoint(h, -st.flag_h), st.flag_w, st.flag_h));
    x += st.flag_w + st.feed_part_gap;
    let mut right = band.x1;
    if hovered {
        let t = cx.shape(&hour_words(m.hour), TypeRole::Label, None);
        right -= t.width;
        pen.text(right, top, h, t, cx.ink(st.tertiary_ink));
        right -= st.feed_part_gap;
    }
    if m.news() && size >= Size::Medium {
        let n = m.seen.len();
        let t = cx.shape(&countries(n), TypeRole::Label, None);
        right -= t.width;
        pen.text(right, top, h, t, cx.ink(st.tertiary_ink));
        right -= st.feed_part_gap;
    } else if m.war() {
        right = targets(pen, m, right, top, h, size == Size::Wide);
    }
    if size == Size::Wide && m.chosen.is_some() {
        let col = (band.width() * st.feed_chosen_ratio).round();
        let cx0 = right - col;
        chosen_marks(pen, m, cx0, col, top, h);
        right = cx0 - st.feed_part_gap;
    } else if m.chosen.is_some() {
        let title = m.title();
        let dot = partial(&title).map_or(0.0, |_| cx.styles.card.partial_dot + cx.styles.card.partial_dot_gap);
        let need = cx.text.width(&words(&title), &cx.ty(st.name_font)) + dot + st.feed_part_gap + st.feed_part_gap;
        let spare = right - x - need;
        if spare >= st.feed_chosen_min_width {
            chosen_marks(pen, m, right - spare, spare, top, h);
            right -= spare;
        }
    }
    title_marks(pen, m, x, (right - x).max(0.0), top, h, st.name_font);
}

fn countries(n: usize) -> String {
    if n == 1 { "1 Country".to_owned() } else { format!("{n} Countries") }
}

fn card_row(m: &Moment<'_>, band: Rect, density: Density, pen: &mut Pen<'_, '_>) {
    let cx = pen.cx;
    let st = &cx.styles.table;
    let width = band.width();
    let size = size(width, cx);
    let (aw, ah) = art_size(density, width, cx);
    let t = card_text(m, width, density, cx);
    let top = band.y0 + st.feed_row_pad_y;
    let art_box = Rect::from_size(band.x0, top, aw, ah);
    let mut flag_in_box = false;
    match m.art() {
        Some(art) => pen.art(art_box, Some(art), &words(&m.title()), false),
        None if m.war() => {
            let mut x = art_box.x0;
            let y = art_box.y0 + f32::midpoint(ah, -st.flag_h);
            if let Some(actor) = m.actor {
                pen.flag(Rect::from_size(x, y, st.flag_w, st.flag_h), actor, flag_key(m.key, key::ACTOR, 0));
            }
            x += st.flag_w;
            if let Some(target) = m.targets.first() {
                let between = aw - st.flag_w - st.flag_w;
                let s = st.feed_lead_chevron.min(between).max(0.0);
                pen.icon(Rect::from_size((x + f32::midpoint(between, -s)).round(), (art_box.y0 + f32::midpoint(ah, -s)).round(), s, s), Icon::ChevronRight, cx.ink(st.tertiary_ink));
                pen.flag(Rect::from_size(art_box.x1 - st.flag_w, y, st.flag_w, st.flag_h), target, flag_key(m.key, key::TARGETS, 0));
            }
        }
        None if m.news() => lead_mark(pen, m, Rect::from_size(art_box.x0 + f32::midpoint(aw, -st.flag_w), art_box.y0 + f32::midpoint(ah, -st.flag_h), st.flag_w, st.flag_h)),
        None => {
            flag_in_box = true;
            lead_mark(pen, m, Rect::from_size(art_box.x0 + f32::midpoint(aw, -st.flag_w), art_box.y0 + f32::midpoint(ah, -st.flag_h), st.flag_w, st.flag_h));
        }
    }
    let x = band.x0 + aw + cx.styles.card.gap;
    let title_lh = line_h(st.feed_title_font, cx);
    let label_lh = line_h(TypeRole::Label, cx);
    let mut y = top;
    let title = m.title();
    let n = t.title.len();
    for (k, line) in t.title.into_iter().enumerate() {
        let w = line.width;
        let cut = line.truncated;
        let ink = if title.text().is_some() { cx.ink(st.primary_ink) } else { cx.ink(st.missing_ink) };
        pen.text(x, y, title_lh, line, ink);
        if k + 1 == n {
            let mut end = x + w;
            if partial(&title).is_some() {
                end += pen.dot(end, y, title_lh);
            }
            if cut || partial(&title).is_some() {
                pen.areas.push((TableTarget::Cell(m.key.clone(), Arc::from(key::TITLE)), Rect::new(x, top, end, y + title_lh)));
            }
        }
        y += title_lh;
    }
    if n == 0 {
        y += title_lh;
    }
    let mut wx = x;
    let sub = &cx.styles.card;
    let who_room = t.room;
    let mut who = if m.news() {
        let s = sub.sub_flag_h;
        pen.icon(Rect::from_size(wx.round(), (y + f32::midpoint(label_lh, -s)).round(), s, s), Icon::Globe, cx.ink(st.tertiary_ink));
        wx += s + sub.sub_flag_gap;
        if size >= Size::Medium { format!("World \u{b7} {}", countries(m.seen.len())) } else { countries(m.seen.len()) }
    } else if let Some(kind) = m.kind {
        words(kind)
    } else {
        if let Some(actor) = m.actor.filter(|_| !flag_in_box) {
            pen.flag(Rect::from_size(wx, y + f32::midpoint(label_lh, -sub.sub_flag_h), sub.sub_flag_w, sub.sub_flag_h), actor, flag_key(m.key, key::ACTOR, 0));
            wx += sub.sub_flag_w + sub.sub_flag_gap;
        }
        m.actor.map_or_else(String::new, |a| words(&a.name))
    };
    if t.date.is_none() {
        who = format!("{who} \u{b7} {}", day_words(m.hour, false));
    }
    let wt = cx.fit_label(&who, TypeRole::Label, (x + who_room - wx).max(0.0));
    pen.text(wx, y, label_lh, wt, cx.ink(st.tertiary_ink));
    y += label_lh;
    if density != Density::Compact {
        chosen_marks(pen, m, x, who_room, y, label_lh);
    }
    let right = band.x1;
    if let Some((d, h)) = t.date {
        let dx = right - d.width.max(h.width);
        let dx = dx.max(x);
        let (dw, hw) = (d.width, h.width);
        let col = dw.max(hw);
        pen.text(dx + col - dw, top, label_lh, d, cx.ink(st.secondary_ink));
        pen.text(dx + col - hw, top + label_lh, label_lh, h, cx.ink(st.tertiary_ink));
    }
}

pub fn gap_marks(words: &str, x0: f32, width: f32, height: f32, cx: &Ctx<'_>, marks: &mut Vec<(u16, Mark)>) {
    let st = &cx.styles.table;
    let x = x0 + day_width(cx) + st.feed_part_gap;
    marks.push((ROW, Mark::Hatch { rect: Rect::from_size(x.round(), (f32::midpoint(height, -st.flag_h)).round(), st.flag_w, st.flag_h) }));
    let tx = x + st.flag_w + st.feed_part_gap;
    let t = cx.fit_label(words, st.name_font, (x0 + width - tx).max(0.0));
    marks.push((ROW, Mark::Text { origin: Point::new(tx.round(), baseline(0.0, height, &t)), text: t, ink: cx.ink(st.tertiary_ink) }));
    marks.push((ROW, Mark::Rule { rect: Rect::new(x0, height - cx.hairline(), x0 + width, height), role: st.divider }));
}

pub fn tooltip(model: &TableModel, target: &TableTarget, anchor: Rect) -> Option<Tooltip> {
    let TableTarget::Cell(row_key, column) = target else { return None };
    let r = model.rows.position(row_key)?;
    let c = Cols::of(model);
    let m = moment(model, c, r);
    if let Some(rest) = column.strip_prefix(FLAG) {
        let (col, at) = rest.split_once(':')?;
        let at: usize = at.parse().ok()?;
        let w = match col {
            key::ACTOR => m.actor?,
            key::TARGETS => m.targets.get(at)?,
            key::SEEN => m.seen.get(at)?,
            _ => return None,
        };
        return Some(Tooltip::new(words(&w.name), None, Vec::new(), anchor).art(w.art.clone()));
    }
    if &**column == key::TITLE {
        let title = m.title();
        let rows = partial(&title).map(|why| vec![TipRow::new("Partial", TipValue::Text(why.to_owned()))]).unwrap_or_default();
        return Some(Tooltip::new(words(&title), None, rows, anchor));
    }
    if &**column == key::CHOSEN {
        let chosen = m.chosen?;
        let rows = partial(chosen).map(|why| vec![TipRow::new("Partial", TipValue::Text(why.to_owned()))]).unwrap_or_default();
        return Some(Tooltip::new(words(chosen), None, rows, anchor));
    }
    None
}
