use game_base::calendar::{MONTHS_PER_QUARTER, month_abbreviation, month_first_hour, month_index, month_last_hour, month_name, month_year, year_in_century, year_months};
use scene_marks::{Color, Rect, ShapedText, Stamp};
use widget_core::model::RowKey;
use widget_core::{Bound, Ctx, Value};

use crate::model::{Answer, TimeChartModel};

pub const SO_FAR: &str = "So Far";

pub fn from_text(hour: i32) -> String {
    widget_core::date::game_date(hour).map_or_else(String::new, |d| format!("From {} {}", d.day, widget_core::date::short_month(d.month)))
}
pub const IN: &str = "In";
pub const YEAR: &str = "y:";
pub const NOT_IN_RECORDING: &str = "Is Not In This Recording";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Columns {
    Months,
    Years,
    Year(i32),
}

impl Columns {
    pub fn of(model: &TimeChartModel, drill: Option<i32>) -> Columns {
        match (model.spec().months, drill) {
            (Some(m), Some(year)) if m.yearly => Columns::Year(year),
            (Some(m), None) if m.yearly => Columns::Years,
            _ => Columns::Months,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub key: RowKey,
    pub lo: f32,
    pub hi: f32,
    pub value: Value,
    pub colour: Color,
    pub opacity: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MonthCol {
    pub month: i32,
    pub last: i32,
    pub hour: i32,
    pub open: bool,
    pub dark: Option<RowKey>,
    pub read: bool,
    pub parts: Vec<Part>,
    pub missing: Vec<RowKey>,
    pub unread: Vec<RowKey>,
    pub outside: bool,
    pub from: Option<i32>,
    pub partial: bool,
    pub stamp: Stamp,
}

impl MonthCol {
    pub fn drawn(&self) -> bool {
        self.dark.is_none() && self.read
    }

    pub fn whole(&self) -> bool {
        self.unread.is_empty()
    }

    pub fn lower_bound(&self) -> bool {
        self.drawn() && (self.partial || self.from.is_some() || !self.whole() || !self.missing.is_empty())
    }

    pub fn hatched(&self) -> bool {
        !self.outside && (!self.drawn() || self.lower_bound())
    }

    fn same(&self, other: &MonthCol) -> bool {
        self.month == other.month && self.last == other.last && self.open == other.open && self.dark == other.dark && self.read == other.read && self.parts == other.parts && self.missing == other.missing && self.unread == other.unread && self.outside == other.outside && self.from == other.from && self.partial == other.partial
    }

    pub fn extent(&self) -> (f32, f32) {
        self.parts.iter().fold((0.0f32, 0.0f32), |(lo, hi), p| (lo.min(p.lo), hi.max(p.hi)))
    }

    pub fn year(&self) -> i32 {
        month_year(self.month).0
    }

    pub fn total(&self) -> Option<Value> {
        if !self.drawn() || !self.missing.is_empty() {
            return None;
        }
        Value::sum(self.parts.iter().map(|p| &p.value)).ok()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Label {
    pub text: String,
    pub shaped: ShapedText,
    pub major: bool,
    pub centre: f32,
    pub row: u8,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MonthSlot {
    pub cols: (usize, usize),
    pub months: (i32, i32),
    pub x0: f32,
    pub x1: f32,
    pub bar: (f32, f32),
    pub labels: Vec<Label>,
    pub rule: bool,
    pub stamp: Stamp,
}

impl MonthSlot {
    pub fn folded(&self) -> bool {
        self.cols.1 > self.cols.0
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SoFar {
    pub text: String,
    pub shaped: ShapedText,
    pub centre: f32,
    pub value: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MonthsPlace {
    pub columns: Columns,
    pub cols: Vec<MonthCol>,
    pub months: Option<Vec<MonthCol>>,
    pub slots: Vec<MonthSlot>,
    pub colours: Vec<(Color, f32)>,
    pub labels: Stamp,
    pub so_far: Option<SoFar>,
    pub from_note: Option<SoFar>,
    pub totals: Vec<SoFar>,
    pub rows: u8,
}

impl MonthsPlace {
    pub fn slot_at(&self, x: f32) -> Option<&MonthSlot> {
        let i = self.slots.partition_point(|s| s.x1 <= x);
        self.slots.get(i).filter(|s| s.x0 <= x).or_else(|| if x < self.slots.first()?.x0 { self.slots.first() } else { self.slots.last() })
    }

    fn holds(&self, s: &MonthSlot, month: i32) -> bool {
        (self.cols[s.cols.0].month..=self.cols[s.cols.1].last).contains(&month)
    }

    pub fn slot_of(&self, hour: i32) -> Option<&MonthSlot> {
        let month = month_index(hour);
        self.slots.iter().find(|s| self.holds(s, month))
    }

    pub fn hour_of(&self, slot: &MonthSlot) -> i32 {
        self.cols[slot.cols.1].hour
    }

    pub fn index_of(&self, hour: i32) -> Option<usize> {
        let month = month_index(hour);
        self.slots.iter().position(|s| self.holds(s, month))
    }

    pub fn drills(&self) -> bool {
        self.columns == Columns::Years
    }

    pub fn monthly(&self) -> Vec<MonthCol> {
        self.months.clone().unwrap_or_else(|| self.cols.clone())
    }

    pub fn unread(&self, s: &MonthSlot) -> bool {
        let cols = &self.cols[s.cols.0..=s.cols.1];
        !cols.iter().all(|c| c.outside) && (s.folded() || !cols[0].drawn())
    }

    pub fn short(&self, s: &MonthSlot) -> bool {
        !s.folded() && self.cols[s.cols.0].lower_bound()
    }

    pub fn slot_title(&self, s: &MonthSlot) -> String {
        if s.folded() { span_title(&self.cols[s.cols.0], &self.cols[s.cols.1], self.columns) } else { title(&self.cols[s.cols.0], self.columns) }
    }

    pub fn hatched_titles(&self) -> Vec<String> {
        self.slots.iter().filter(|s| self.unread(s) || self.short(s)).map(|s| self.slot_title(s)).collect()
    }
}

pub const UNREAD_KEY: &str = widget_core::body::STATE_NOT_RECORDED;
pub const UNREAD_NOTE: &str = "Hatching marks months the recording did not read. A hatched span has no height; a bar under hatching is at least its figure.";

pub fn unread_ink(cx: &Ctx<'_>) -> Color {
    cx.ink(cx.styles.missing.hatch_line)
}

pub fn unread_entry(cx: &Ctx<'_>) -> widget_core::paint::LegendEntry {
    widget_core::paint::LegendEntry { pattern: widget_core::paint::Pattern::Hatched, ..widget_core::paint::LegendEntry::new(UNREAD_KEY, cx.ink(cx.styles.legend.missing_swatch_mark)) }
}

pub fn is_unread_entry(e: &widget_core::paint::LegendEntry) -> bool {
    e.pattern == widget_core::paint::Pattern::Hatched && e.id.is_none() && e.label == UNREAD_KEY
}

pub fn title(col: &MonthCol, columns: Columns) -> String {
    let (year, month) = month_year(col.month);
    let name = match columns {
        Columns::Years if month == 1 => year.to_string(),
        Columns::Years => format!("{year}, From {}", month_name(month)),
        Columns::Months | Columns::Year(_) => format!("{} {year}", month_name(month)),
    };
    let name = match col.from {
        Some(from) => format!("{name} \u{b7} {}", from_text(from)),
        None => name,
    };
    if col.open { format!("{name} \u{b7} {SO_FAR}") } else { name }
}

pub fn span_title(first: &MonthCol, last: &MonthCol, columns: Columns) -> String {
    let ((y0, m0), (y1, m1)) = (month_year(first.month), month_year(last.last));
    match columns {
        Columns::Years if y0 == y1 => y0.to_string(),
        Columns::Years => format!("{y0} \u{2013} {y1}"),
        Columns::Months | Columns::Year(_) => format!("{} {y0} \u{2013} {} {y1}", month_abbreviation(m0), month_abbreviation(m1)),
    }
}

fn gap_key(model: &TimeChartModel, hour: i32) -> Option<RowKey> {
    let (first, ..) = model.gap_at(hour)?;
    model.gap_spans().into_iter().find(|g| g.first == first).map(|g| g.key)
}

fn stacked(parts: &mut [Part]) {
    let (mut up, mut down) = (0.0f32, 0.0f32);
    for p in parts {
        let v = p.value.measured().expect("a drawn part holds a measured reading").plotted();
        (p.lo, p.hi) = if v >= 0.0 {
            up += v;
            (up - v, up)
        } else {
            down += v;
            (down, down - v)
        };
    }
}

pub fn earlier(answer: &Answer, month: i32) -> bool {
    matches!(answer, Answer::At { hour, .. } | Answer::Listed { hour, .. } if *hour < month_first_hour(month))
}

fn column(model: &TimeChartModel, keys: &[RowKey], colours: &[(Color, f32)], month: i32) -> MonthCol {
    let last = month_last_hour(month);
    let hour = last.min(model.hour());
    let open = model.hour() < last;
    if let Some(key) = gap_key(model, hour) {
        return MonthCol { month, last: month, hour, open, dark: Some(key), read: false, parts: Vec::new(), missing: keys.to_vec(), unread: keys.to_vec(), outside: false, from: None, partial: false, stamp: Stamp::fresh() };
    }
    let mut parts = Vec::new();
    let mut missing = Vec::new();
    let mut unread = Vec::new();
    let mut outside = true;
    let mut partial = false;
    for (key, &(colour, opacity)) in keys.iter().zip(colours) {
        match model.answer(key, hour) {
            None | Some(Answer::Absent { .. }) => {}
            Some(answer) if earlier(&answer, month) => {
                outside = false;
                unread.push(key.clone());
            }
            Some(Answer::At { value, .. }) if value.measured().is_some() => {
                outside = false;
                partial |= matches!(value, Value::Partial { .. });
                parts.push(Part { key: key.clone(), lo: 0.0, hi: 0.0, value, colour, opacity });
            }
            Some(_) => {
                outside = false;
                missing.push(key.clone());
            }
        }
    }
    stacked(&mut parts);
    let first = model.first();
    let from = (partial && month_index(first) == month && first > month_first_hour(month)).then_some(first);
    MonthCol { month, last: month, hour, open, dark: None, read: !parts.is_empty(), parts, missing, unread, outside, from, partial, stamp: Stamp::fresh() }
}

pub fn months_shown(model: &TimeChartModel, window: (f32, f32)) -> (i32, i32) {
    let at = |offset: f32| model.origin().saturating_add(offset.max(0.0) as i32);
    let (first, last) = (month_index(model.first()), month_index(model.hour()));
    let a = month_index(at(window.0)).clamp(first, last);
    let z = month_index(at(window.1)).clamp(a, last);
    (a, z)
}

pub fn shown_for(columns: Columns, (a, z): (i32, i32)) -> (i32, i32) {
    match columns {
        Columns::Year(year) => {
            let (jan, dec) = year_months(year);
            (a.max(jan).min(z), z.min(dec).max(a))
        }
        Columns::Months | Columns::Years => (a, z),
    }
}

pub const PART_UNREAD: &str = "Some months shown were not wholly read, so the total is at least this";
pub const NONE_READ: &str = "No month shown holds a recorded reading";
pub const TOO_LARGE: &str = "The months' figures are too large to add together";

pub fn total(model: &TimeChartModel, drill: Option<i32>, window: (f32, f32)) -> Option<widget_core::frame::Total> {
    model.spec().months?;
    let (a, z) = shown_for(Columns::of(model, drill), months_shown(model, window));
    let keys: Vec<RowKey> = model.keys().filter(|key| !model.hidden(key)).cloned().collect();
    let colours = vec![(Color::TRANSPARENT, 1.0); keys.len()];
    let mut sum = Value::Zero;
    let mut short = false;
    let mut read = false;
    let quiet = model.spec().months.and_then(|m| m.quiet).filter(|_| keys.is_empty());
    for month in a..=z {
        let col = column(model, &keys, &colours, month);
        if quiet.is_some_and(|(first, last)| (first..=last).contains(&month)) && col.dark.is_none() {
            read = true;
            continue;
        }
        if col.outside {
            continue;
        }
        read |= col.read;
        short |= col.dark.is_some() || col.partial || !col.missing.is_empty() || !col.unread.is_empty() || col.from.is_some();
        match Value::sum(std::iter::once(&sum).chain(col.parts.iter().map(|p| &p.value))) {
            Ok(next) => sum = next,
            Err(_) => return Some(widget_core::frame::Total { value: Value::NotRecorded(widget_core::Reason::new(TOO_LARGE).ok()?), format: model.spec().format.clone(), unit: model.spec().unit.clone(), out: None }),
        }
    }
    let value = if !read {
        Value::NotRecorded(widget_core::Reason::new(NONE_READ).ok()?)
    } else if short && let Some(value) = sum.exact() {
        Value::partial(value, widget_core::Reason::new(PART_UNREAD).ok()?, Bound::AtLeast)
    } else {
        sum
    };
    Some(widget_core::frame::Total { value, format: model.spec().format.clone(), unit: model.spec().unit.clone(), out: None })
}

pub fn columns(model: &TimeChartModel, (a, z): (i32, i32), colours: &[(Color, f32)], kept: Option<(Vec<MonthCol>, i32)>) -> Vec<MonthCol> {
    let keys: Vec<RowKey> = model.keys().cloned().collect();
    let (mut kept, through) = kept.unwrap_or_default();
    kept.retain(|c| (a..=z).contains(&c.month));
    let mut kept = kept.into_iter().peekable();
    let mut out = Vec::with_capacity(usize::try_from(z - a + 1).unwrap_or(0));
    for month in a..=z {
        while kept.next_if(|c| c.month < month).is_some() {}
        let before = kept.next_if(|c| c.month == month);
        match before {
            Some(c) if !c.open && c.hour <= through && c.hour < model.hour() => out.push(c),
            before => {
                let mut fresh = column(model, &keys, colours, month);
                if let Some(b) = before.filter(|b| b.same(&fresh)) {
                    fresh.stamp = b.stamp;
                }
                out.push(fresh);
            }
        }
    }
    out
}

fn year_of(months: &[MonthCol], keys: &[RowKey], colours: &[(Color, f32)], head: i32) -> MonthCol {
    let (first, last) = (&months[0], &months[months.len() - 1]);
    let year = first.year();
    let open = head < month_last_hour(year_months(year).1);
    let dark = months.iter().find_map(|c| c.dark.clone());
    let mut parts = Vec::new();
    let mut missing = Vec::new();
    let unread: Vec<RowKey> = keys.iter().filter(|key| months.iter().any(|c| c.unread.contains(key))).cloned().collect();
    let outside = months.iter().all(|c| c.outside);
    for (key, &(colour, opacity)) in keys.iter().zip(colours) {
        if months.iter().any(|c| c.missing.contains(key)) {
            missing.push(key.clone());
            continue;
        }
        let mut readings = months.iter().filter_map(|c| c.parts.iter().find(|p| &p.key == key).map(|p| &p.value)).peekable();
        if readings.peek().is_none() {
            continue;
        }
        match Value::sum(readings) {
            Ok(value) => parts.push(Part { key: key.clone(), lo: 0.0, hi: 0.0, value, colour, opacity }),
            Err(_) => missing.push(key.clone()),
        }
    }
    stacked(&mut parts);
    let read = dark.is_none() && !parts.is_empty();
    MonthCol { month: first.month, last: last.month, hour: last.hour, open, dark, read, parts, missing, unread, outside, from: first.from, partial: months.iter().any(|c| c.partial), stamp: Stamp::fresh() }
}

pub fn years(model: &TimeChartModel, months: &[MonthCol], colours: &[(Color, f32)], before: &[MonthCol]) -> Vec<MonthCol> {
    let keys: Vec<RowKey> = model.keys().cloned().collect();
    months
        .chunk_by(|a, b| a.year() == b.year())
        .map(|group| {
            let mut col = year_of(group, &keys, colours, model.hour());
            if let Some(b) = before.iter().find(|b| b.month == col.month).filter(|b| b.same(&col)) {
                col.stamp = b.stamp;
            }
            col
        })
        .collect()
}

pub fn extent(cols: &[MonthCol]) -> Option<(f64, f64)> {
    let drawn: Vec<(f32, f32)> = cols.iter().filter(|c| c.drawn()).map(MonthCol::extent).collect();
    if drawn.is_empty() {
        return None;
    }
    let (lo, hi) = drawn.iter().fold((0.0f32, 0.0f32), |(lo, hi), &(a, z)| (lo.min(a), hi.max(z)));
    Some((f64::from(lo), f64::from(hi)))
}

fn groups(cols: &[MonthCol], fold: bool, at_least: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < cols.len() {
        if cols[i].drawn() {
            out.push((i, i));
            i += 1;
            continue;
        }
        let start = i;
        while i < cols.len() && !cols[i].drawn() {
            i += 1;
        }
        if fold && i - start >= at_least {
            out.push((start, i - 1));
        } else {
            out.extend((start..i).map(|k| (k, k)));
        }
    }
    out
}

fn initial(name: &str) -> String {
    name.chars().next().map(String::from).unwrap_or_default()
}

fn wanted(cols: &[MonthCol], g: (usize, usize), columns: Columns, narrow: bool, every: Option<u8>) -> Vec<(String, bool, u8)> {
    let (y0, m0) = month_year(cols[g.0].month);
    let (y1, _) = month_year(cols[g.1].last);
    let year = |y: i32| if narrow { widget_core::date::short_year(y) } else { y.to_string() };
    if g.1 > g.0 || cols[g.0].last > cols[g.0].month {
        let text = if y0 == y1 { year(y0) } else if narrow { format!("{}\u{2013}{:02}", year(y0), year_in_century(y1)) } else { format!("{y0}\u{2013}{:02}", year_in_century(y1)) };
        return vec![(text, true, 0)];
    }
    match columns {
        Columns::Years => vec![(year(y0), true, 0)],
        Columns::Year(_) => vec![(if narrow { initial(month_abbreviation(m0)) } else { month_abbreviation(m0).to_owned() }, false, 0)],
        Columns::Months => {
            let mut out = Vec::new();
            if every.is_some_and(|n| (m0 - 1) % n == 0) {
                let name = month_abbreviation(m0);
                out.push((if narrow && every == Some(1) { initial(name) } else { name.to_owned() }, false, 0));
            }
            if m0 == 1 || g.0 == 0 {
                out.push((year(y0), true, 1));
            }
            out
        }
    }
}

pub struct Room {
    pub plot: Rect,
    pub narrow: bool,
}

pub struct Before {
    pub slots: Vec<MonthSlot>,
    pub labels: Stamp,
    pub stamps: Vec<(i32, Stamp)>,
    pub so_far: Option<SoFar>,
    pub totals: Vec<SoFar>,
}

pub fn rows(columns: Columns, cx: &Ctx<'_>) -> u8 {
    if columns == Columns::Months { u8::try_from(cx.styles.time_chart.month_axis_row_count).unwrap_or(u8::MAX).max(1) } else { 1 }
}

pub fn place(model: &TimeChartModel, columns: Columns, cols: Vec<MonthCol>, months: Option<Vec<MonthCol>>, colours: Vec<(Color, f32)>, room: &Room, before: Option<Before>, cx: &Ctx<'_>) -> MonthsPlace {
    let st = &cx.styles.time_chart;
    let fold = model.spec().months.is_some_and(|m| m.fold);
    let at_least = (if columns == Columns::Years { st.month_year_fold_count } else { st.month_fold_count }).max(1) as usize;
    let groups = groups(&cols, fold, at_least);
    let folds = groups.iter().filter(|g| g.1 > g.0).count();
    let singles = groups.len() - folds;
    let width = room.plot.width();
    let fold_w = if folds == 0 { 0.0 } else { st.month_fold_width.min(st.month_fold_min.max(width * st.month_fold_ratio / folds as f32)) };
    let slot_w = ((width - folds as f32 * fold_w) / singles.max(1) as f32).max(st.month_bar_min);
    let bar_max = if columns == Columns::Years { st.month_year_bar_max } else { st.month_bar_max };
    let font = cx.ty(st.tick_font);
    let every = if columns != Columns::Months {
        None
    } else if slot_w >= st.month_so_far_min {
        Some(1)
    } else if slot_w * f32::from(MONTHS_PER_QUARTER) >= st.month_so_far_min {
        Some(MONTHS_PER_QUARTER)
    } else {
        None
    };
    let Before { slots: mut before_slots, labels: before_labels, stamps: before_stamps, so_far: before_so_far, totals: before_totals } =
        before.unwrap_or(Before { slots: Vec::new(), labels: Stamp::fresh(), stamps: Vec::new(), so_far: None, totals: Vec::new() });
    let stamp_of = |month: i32| before_stamps.binary_search_by_key(&month, |s| s.0).ok().map(|i| before_stamps[i].1);
    let said = |s: &MonthSlot| s.labels.iter().map(|l| (l.text.clone(), l.centre, l.row)).collect::<Vec<_>>();
    let before_said: Vec<Vec<(String, f32, u8)>> = before_slots.iter().map(said).collect();
    let mut slots = Vec::with_capacity(groups.len());
    let mut x = room.plot.x0;
    let rows = rows(columns, cx);
    let mut right_edge = vec![f32::NEG_INFINITY; usize::from(rows)];
    for &g in &groups {
        let w = if g.1 > g.0 { fold_w } else { slot_w };
        let bar_w = (w * st.month_bar_ratio).clamp(st.month_bar_min, bar_max);
        let bar = (x + f32::midpoint(w - bar_w, 0.0), x + f32::midpoint(w + bar_w, 0.0));
        let months = (cols[g.0].month, cols[g.1].last);
        let prior = before_slots.iter().find(|s| s.months == months && s.x0 == x && s.x1 == x + w && s.bar == bar).map(|s| s.stamp);
        let unchanged = cols[g.0..=g.1].iter().all(|c| stamp_of(c.month) == Some(c.stamp));
        let stamp = prior.filter(|_| unchanged).unwrap_or_else(Stamp::fresh);
        let centre = x + f32::midpoint(w, 0.0);
        let mut labels = Vec::new();
        for (text, major, row) in wanted(&cols, g, columns, room.narrow, every) {
            let half = f32::midpoint(cx.text.width(&text, &font), 0.0);
            let slot = usize::from(row.min(rows - 1));
            let centre = if row == 1 && every.is_none() { (x + f32::midpoint(w, 0.0)).max(room.plot.x0 + half) } else { centre };
            if centre - half < right_edge[slot] + st.month_label_gap {
                continue;
            }
            right_edge[slot] = centre + half;
            let shaped = before_slots.iter_mut().find_map(|s| s.labels.iter().position(|l| l.text == text).map(|i| s.labels.swap_remove(i))).map_or_else(|| cx.text.shape(&text, &font, None), |l| l.shaped);
            labels.push(Label { text, shaped, major, centre, row });
        }
        let rule = columns == Columns::Months && g.0 > 0 && month_year(cols[g.0].month).1 == 1;
        slots.push(MonthSlot { cols: g, months, x0: x, x1: x + w, bar, labels, rule, stamp });
        x += w;
    }
    let totals = year_totals(model, columns, &cols, &slots, &before_totals, cx);
    let so_far = slots.iter().filter(|_| totals.is_empty()).find(|s| !s.folded() && cols[s.cols.0].open && cols[s.cols.0].drawn() && s.x1 - s.x0 >= st.month_so_far_min).map(|s| {
        let col = &cols[s.cols.0];
        let value = col.extent().1;
        let shaped = before_so_far.as_ref().map_or_else(|| cx.shape(SO_FAR, st.month_so_far_font, None), |b| b.shaped.clone());
        SoFar { text: SO_FAR.to_owned(), shaped, centre: f32::midpoint(s.x0, s.x1), value }
    });
    let from_note = slots.iter().find(|s| cols[s.cols.0].from.is_some() && cols[s.cols.0].drawn() && !cols[s.cols.0].open && s.x1 - s.x0 >= st.month_so_far_min).map(|s| {
        let col = &cols[s.cols.0];
        let text = col.from.map(from_text).unwrap_or_default();
        SoFar { shaped: cx.shape(&text, st.month_so_far_font, None), text, centre: f32::midpoint(s.x0, s.x1), value: col.extent().1 }
    });
    let now_said: Vec<Vec<(String, f32, u8)>> = slots.iter().map(said).collect();
    let labels = if before_said == now_said { before_labels } else { Stamp::fresh() };
    MonthsPlace { columns, cols, months, slots, colours, labels, so_far, from_note, totals, rows }
}

fn year_totals(model: &TimeChartModel, columns: Columns, cols: &[MonthCol], slots: &[MonthSlot], before: &[SoFar], cx: &Ctx<'_>) -> Vec<SoFar> {
    let st = &cx.styles.time_chart;
    if columns != Columns::Years {
        return Vec::new();
    }
    let worded = |compact: bool| -> Option<Vec<SoFar>> {
        let options = widget_core::format::FormatOptions { compact, ..widget_core::format::FormatOptions::default() };
        let mut out = Vec::new();
        for s in slots.iter().filter(|s| !s.folded() && cols[s.cols.0].drawn()) {
            let col = &cols[s.cols.0];
            let Some(figure) = col.total().and_then(|v| widget_core::format::format_value(&v, &model.spec().format, &options).ok()) else { continue };
            let text = if col.open { format!("{} {SO_FAR}", figure.drawn) } else { figure.drawn };
            let shaped = before.iter().find(|b| b.text == text).map_or_else(|| cx.shape(&text, st.month_so_far_font, None), |b| b.shaped.clone());
            if shaped.width > s.x1 - s.x0 {
                return None;
            }
            out.push(SoFar { text, shaped, centre: f32::midpoint(s.x0, s.x1), value: col.extent().1 });
        }
        Some(out)
    };
    worded(false).or_else(|| worded(true)).unwrap_or_default()
}
