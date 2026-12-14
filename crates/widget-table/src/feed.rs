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
        chosen: text(m, r, c.chosen).filter(|t| t.text().is_some()),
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

fn title_lines(density: Density, cx: &Ctx<'_>) -> usize {
    if density == Density::Compact { 1 } else { cx.styles.card.title_max_lines_count as usize }
}

pub fn band_height(feed: Feed, width: f32, density: Density, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.table;
    if feed == Feed::Day {
        return st.row_height.get(density);
    }
    let (_, art) = art_size(density, width, cx);
    let lines = title_lines(density, cx) as f32;
    let text = line_h(st.feed_title_font, cx) + lines * line_h(TypeRole::Label, cx);
    (st.feed_row_pad_y + art.max(text) + st.feed_row_pad_y).round()
}

pub fn heights(model: &TableModel, order: &Ordered, width: f32, density: Density, cx: &Ctx<'_>) -> Vec<f32> {
    let Some(feed) = of(model) else { return Vec::new() };
    let st = &cx.styles.table;
    let band = band_height(feed, width, density, cx);
    let row_h = st.row_height.get(density);
    let mut out = vec![row_h; order.lines.len()];
    for span in &order.panes {
        for i in span.start as usize..(span.end as usize).min(out.len()) {
            let l = &order.lines[i];
            out[i] = match l.kind {
                LineKind::Row if feed == Feed::Day => lead_height(feed, lead(model, order, i, span.start as usize), cx) + band,
                LineKind::Row => band,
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
    said: &'a mut widget_core::tooltip::Seen,
    cx: &'a Ctx<'b>,
}

impl Pen<'_, '_> {
    fn said(&mut self, of: widget_core::tooltip::Of, words: String, text: ShapedText) -> ShapedText {
        if !text.truncated && !text.glyphs.is_empty() {
            self.said.shows(of, words);
        }
        text
    }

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

    fn flag(&mut self, rect: Rect, w: &Who) {
        let rect = Rect::from_size(rect.x0.round(), rect.y0.round(), rect.width(), rect.height());
        self.art(rect, w.art.as_ref(), &words(&w.name), true);
    }

    fn icon(&mut self, rect: Rect, icon: Icon, ink: Color) {
        self.marks.push((ROW, Mark::Icon { rect, icon, ink }));
    }

    fn rule(&mut self, x0: f32, x1: f32, y: f32) {
        let st = &self.cx.styles.table;
        self.marks.push((ROW, Mark::Rule { rect: Rect::new(x0, y - self.cx.hairline(), x1, y), role: st.divider }));
    }

    fn dot(&mut self, x: f32, top: f32, height: f32) {
        let card = &self.cx.styles.card;
        let d = card.partial_dot;
        let rect = Rect::from_size((x + card.partial_dot_gap).round(), (top + f32::midpoint(height, -d)).round(), d, d);
        self.marks.push((ROW, Mark::Partial { rect, colour: self.cx.ink(card.partial_mark) }));
    }
}

#[expect(clippy::too_many_arguments, reason = "a feed row is drawn from its line, its place and its look")]
pub fn row_marks(model: &TableModel, order: &Ordered, (line, start, cued): (usize, usize, bool), hovered: bool, x0: f32, width: f32, viewport_top: f32, density: Density, cx: &Ctx<'_>, (marks, areas, said): (&mut Vec<(u16, Mark)>, &mut Vec<(TableTarget, Rect)>, &mut widget_core::tooltip::Seen)) {
    let Some(feed) = of(model) else { return };
    let st = &cx.styles.table;
    let c = Cols::of(model);
    let l = &order.lines[line];
    let r = l.row as usize;
    let m = moment(model, c, r);
    let x1 = x0 + width;
    let lead = lead(model, order, line, start);
    let mut pen = Pen { marks, said, cx };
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
    let band_h = band_height(feed, width, density, cx);
    let band = Rect::new(x0, top, x1, top + band_h);
    if hovered {
        pen.marks.push((ROW, Mark::Band { rect: band, role: st.hover_band }));
    }
    areas.push((TableTarget::Row(m.key.clone()), band));
    match feed {
        Feed::Day => {
            let half = f32::midpoint(band_h, 0.0);
            let first_visible = (-half..half).contains(&viewport_top);
            day_row(&m, band, (lead.year.is_some() || lead.gap || first_visible, cued, crate::layout::row_acts(model, r, cx)), &mut pen);
        }
        Feed::Cards => card_row(&m, band, density, &mut pen),
    }
    if st.show_dividers {
        pen.rule(x0, x1, band.y1);
    }
}

fn targets_width(m: &Moment<'_>, wide: bool, cx: &Ctx<'_>) -> f32 {
    let st = &cx.styles.table;
    if m.targets.is_empty() {
        return 0.0;
    }
    let cap = (if wide { st.feed_target_wide_count } else { st.feed_target_narrow_count } as usize).max(1);
    let shown = m.targets.len().min(cap);
    let arrow = cx.text.width(crate::cells::ARROW, &cx.ty(TypeRole::Label)) + st.feed_part_gap;
    let more = if m.targets.len() > cap { cx.text.width(&format!("+{}", m.targets.len() - (cap - 1)), &cx.ty(TypeRole::Label)) } else { 0.0 };
    st.feed_part_gap + arrow + shown as f32 * (st.flag_w + st.flags_gap) - st.flags_gap + more
}

fn targets(pen: &mut Pen<'_, '_>, m: &Moment<'_>, x: f32, top: f32, height: f32, wide: bool) {
    let st = &pen.cx.styles.table;
    if m.targets.is_empty() {
        return;
    }
    let cap = (if wide { st.feed_target_wide_count } else { st.feed_target_narrow_count } as usize).max(1);
    let shown = if m.targets.len() > cap { cap - 1 } else { m.targets.len() };
    let more = m.targets.len() - shown;
    let arrow = pen.cx.shape(crate::cells::ARROW, TypeRole::Label, None);
    let mut x = x + st.feed_part_gap;
    x += pen.text(x, top, height, arrow, pen.cx.ink(st.tertiary_ink)) + st.feed_part_gap;
    for w in &m.targets[..shown] {
        pen.flag(Rect::from_size(x, top + f32::midpoint(height, -st.flag_h), st.flag_w, st.flag_h), w);
        x += st.flag_w + st.flags_gap;
    }
    if more > 0 {
        let t = pen.cx.shape(&format!("+{more}"), TypeRole::Label, None);
        pen.text(x, top, height, t, pen.cx.ink(st.tertiary_ink));
    }
}

fn lead_mark(pen: &mut Pen<'_, '_>, m: &Moment<'_>, rect: Rect) {
    let st = &pen.cx.styles.table;
    if m.news() {
        let s = st.flag_h;
        pen.icon(Rect::from_size((rect.x0 + f32::midpoint(rect.width(), -s)).round(), (rect.y0 + f32::midpoint(rect.height(), -s)).round(), s, s), Icon::Globe, pen.cx.ink(st.tertiary_ink));
    } else if let Some(actor) = m.actor {
        pen.flag(rect, actor);
    }
}

fn title_marks(pen: &mut Pen<'_, '_>, m: &Moment<'_>, x: f32, room: f32, top: f32, height: f32) -> f32 {
    let st = &pen.cx.styles.table;
    let title = m.title();
    let dot = partial(&title).map_or(0.0, |_| pen.cx.styles.card.partial_dot + pen.cx.styles.card.partial_dot_gap);
    let t = pen.cx.fit_label(&words(&title), st.name_font, (room - dot).max(0.0));
    let t = pen.said(widget_core::tooltip::Of::name(), words(&title), t);
    let ink = if title.text().is_some() { pen.cx.ink(st.primary_ink) } else { pen.cx.ink(st.missing_ink) };
    let end = x + pen.text(x, top, height, t, ink);
    if dot > 0.0 {
        pen.dot(end, top, height);
        return end + dot;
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
    let t = pen.said(widget_core::tooltip::Of::field(FACT_CHOSEN), words(chosen), t);
    let w = t.width;
    pen.text(tx, top, height, t, pen.cx.ink(st.secondary_ink));
    if dot > 0.0 {
        pen.dot(tx + w, top, height);
    }
}

fn day_row(m: &Moment<'_>, band: Rect, (first, cued, acts): (bool, bool, bool), pen: &mut Pen<'_, '_>) {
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
    if cued {
        let (cue, ink) = widget_core::paint::drill_cue(cx);
        right -= cx.space(scene_style::SpaceRole::Xs) + cue.width;
        if acts {
            pen.text(right, top, h, cue, ink);
        }
        right -= st.feed_part_gap;
    }
    if size == Size::Wide {
        let t = cx.shape(&hour_words(m.hour), TypeRole::Label, None);
        let t = pen.said(widget_core::tooltip::Of::field(FACT_HOUR), hour_words(m.hour), t);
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
    }
    let after = if m.war() { targets_width(m, size == Size::Wide, cx) } else { 0.0 };
    right -= after;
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
    let end = title_marks(pen, m, x, (right - x).max(0.0), top, h);
    if m.war() {
        targets(pen, m, end, top, h, size == Size::Wide);
    }
}

fn countries(n: usize) -> String {
    widget_core::format::counted(n, "Country", "Countries")
}

fn card_row(m: &Moment<'_>, band: Rect, density: Density, pen: &mut Pen<'_, '_>) {
    let cx = pen.cx;
    let st = &cx.styles.table;
    let width = band.width();
    let (aw, ah) = art_size(density, width, cx);
    let top = band.y0 + st.feed_row_pad_y;
    let art_box = Rect::from_size(band.x0, band.y0 + f32::midpoint(band.height(), -ah), aw, ah);
    let mut flag_in_box = false;
    match m.art() {
        Some(art) => pen.art(art_box, Some(art), &words(&m.title()), false),
        None if m.war() => {
            let mut x = art_box.x0;
            let y = art_box.y0 + f32::midpoint(ah, -st.flag_h);
            if let Some(actor) = m.actor {
                pen.flag(Rect::from_size(x, y, st.flag_w, st.flag_h), actor);
            }
            x += st.flag_w;
            if let Some(target) = m.targets.first() {
                let between = aw - st.flag_w - st.flag_w;
                let s = st.feed_lead_chevron.min(between).max(0.0);
                pen.icon(Rect::from_size((x + f32::midpoint(between, -s)).round(), (art_box.y0 + f32::midpoint(ah, -s)).round(), s, s), Icon::ChevronRight, cx.ink(st.tertiary_ink));
                pen.flag(Rect::from_size(art_box.x1 - st.flag_w, y, st.flag_w, st.flag_h), target);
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
    let mut right = band.x1;
    let date = date_texts(m.hour, width, cx);
    if let Some((day_said, hour_said)) = &date {
        let day = cx.shape(day_said, TypeRole::Label, None);
        let hour = cx.shape(hour_said, TypeRole::Label, None);
        let hour = pen.said(widget_core::tooltip::Of::field(FACT_HOUR), hour_said.clone(), hour);
        let day = pen.said(widget_core::tooltip::Of::field(FACT_DAY), day_said.clone(), day);
        let date_width = day.width.max(hour.width);
        pen.text(right - day.width, top, title_lh, day, cx.ink(st.secondary_ink));
        pen.text(right - hour.width, top + title_lh, label_lh, hour, cx.ink(st.tertiary_ink));
        right -= date_width + st.feed_part_gap;
    }
    let room = (right - x).max(0.0);
    let compact = density == Density::Compact;
    let title = m.title();
    let dot = partial(&title).map_or(0.0, |_| cx.styles.card.partial_dot + cx.styles.card.partial_dot_gap);
    let lines = cx.wrap_clamped(&words(&title), st.feed_title_font, (room - dot).max(0.0), title_lines(density, cx));
    if lines.last().is_some_and(|last| !last.truncated) {
        pen.said.shows(widget_core::tooltip::Of::name(), words(&title));
    }
    let mut y = top;
    let multiple = lines.len() > 1;
    let ink = if title.text().is_some() { cx.ink(st.primary_ink) } else { cx.ink(st.missing_ink) };
    let mut end = x;
    for (n, shaped) in lines.into_iter().enumerate() {
        let h = if n == 0 { title_lh } else { label_lh };
        end = x + pen.text(x, y, h, shaped, ink);
        y += h;
    }
    if dot > 0.0 {
        pen.dot(end, y - label_lh, label_lh);
    }
    let mut wx = x;
    let sub = &cx.styles.card;
    let who = if m.news() {
        let s = sub.sub_flag_h;
        pen.icon(Rect::from_size(wx.round(), (y + f32::midpoint(label_lh, -s)).round(), s, s), Icon::Globe, cx.ink(st.tertiary_ink));
        wx += s + sub.sub_flag_gap;
        countries(m.seen.len())
    } else if let Some(kind) = m.kind {
        words(kind)
    } else {
        if let Some(actor) = m.actor.filter(|_| !flag_in_box) {
            pen.flag(Rect::from_size(wx, y + f32::midpoint(label_lh, -sub.sub_flag_h), sub.sub_flag_w, sub.sub_flag_h), actor);
            wx += sub.sub_flag_w + sub.sub_flag_gap;
        }
        m.actor.map_or_else(String::new, |a| words(&a.name))
    };
    if date.is_none() {
        let day = cx.shape(&day_words(m.hour, false), TypeRole::Label, None);
        right -= day.width;
        if right >= wx {
            pen.text(right, y, label_lh, day, cx.ink(st.secondary_ink));
        }
        right -= st.feed_part_gap;
    } else if multiple {
        right = band.x1;
    }
    if m.chosen.is_some() && (compact || multiple) {
        let available = (right - wx).max(0.0);
        let needed = cx.text.width(&who, &cx.ty(TypeRole::Label)) + st.feed_part_gap;
        if available - needed >= st.feed_chosen_min_width {
            let wt = cx.shape(&who, TypeRole::Label, None);
            let wt = pen.said(widget_core::tooltip::Of::sub(), who, wt);
            pen.text(wx, y, label_lh, wt, cx.ink(st.tertiary_ink));
            wx += needed;
        }
        if right - wx > st.feed_tick {
            chosen_marks(pen, m, wx, right - wx, y, label_lh);
        }
    } else {
        let wt = cx.fit_label(&who, TypeRole::Label, (right - wx).max(0.0));
        let wt = pen.said(widget_core::tooltip::Of::sub(), who, wt);
        pen.text(wx, y, label_lh, wt, cx.ink(st.tertiary_ink));
        if !compact && !multiple {
            chosen_marks(pen, m, x, (band.x1 - x).max(0.0), y + label_lh, label_lh);
        }
    }
}

pub fn gap_marks(words: &str, x0: f32, width: f32, height: f32, cx: &Ctx<'_>, marks: &mut Vec<(u16, Mark)>) {
    let st = &cx.styles.table;
    let x = x0 + day_width(cx) + st.feed_part_gap;
    marks.push((ROW, Mark::Hatch { rect: Rect::from_size(x.round(), (f32::midpoint(height, -st.flag_h)).round(), st.flag_w, st.flag_h) }));
    let tx = x + st.flag_w + st.feed_part_gap;
    let t = cx.fit_label(words, st.name_font, (x0 + width - tx).max(0.0));
    marks.push((ROW, Mark::Text { origin: Point::new(tx.round(), baseline(0.0, height, &t)), text: t, ink: cx.ink(st.tertiary_ink) }));
    if st.show_dividers {
        marks.push((ROW, Mark::Rule { rect: Rect::new(x0, height - cx.hairline(), x0 + width, height), role: st.divider }));
    }
}

const FACT_CHOSEN: &str = "chosen";
const FACT_HOUR: &str = "hour";
const FACT_DAY: &str = "day";

pub fn tooltip(model: &TableModel, target: &TableTarget, anchor: Rect, said: &widget_core::tooltip::Seen) -> Option<Tooltip> {
    let r = model.rows.position(target.row()?)?;
    let columns = Cols::of(model);
    let m = moment(model, columns, r);
    let title = m.title();
    let mut rows = Vec::new();
    if m.news() {
        rows.push(TipRow::new("Seen By", TipValue::Text(countries(m.seen.len()))));
    }
    if let Some(answer) = m.chosen {
        rows.push(TipRow::new("Chosen", TipValue::Text(words(answer))).about(widget_core::tooltip::Of::field(FACT_CHOSEN)));
    } else if let Some(missing @ (TextValue::NotRecorded(_) | TextValue::Pending(_))) = text(model, r, columns.chosen) {
        rows.push(TipRow::new("Chosen", TipValue::of(&crate::facts::name_of(missing))));
    }
    for country in m.targets {
        rows.push(TipRow::new("Target", TipValue::Text(words(&country.name))).art(country.art.clone()));
    }
    let mut tip = Tooltip::new(words(&title), Some(m.hour), rows, anchor)
        .art(m.actor.and_then(|a| a.art.clone()))
        .sub(m.actor.map(|a| words(&a.name)));
    if tip.unrecorded().is_empty() {
        for value in [Some(&title), m.chosen, m.actor.map(|w| &w.name)].into_iter().flatten() {
            if let Some(why) = partial(value) {
                tip.rows.push(TipRow::new("Partial", TipValue::Text(why.to_owned())));
            }
        }
    }
    let seen = if said.has(&widget_core::tooltip::Of::field(FACT_HOUR), &hour_words(m.hour)) { said.clone().at(m.hour) } else { said.clone() };
    Some(tip.beyond(&seen))
}
