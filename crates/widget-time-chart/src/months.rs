use game_base::calendar::{month_abbreviation, month_index, month_last_hour, month_name, month_year, opens_quarter, year_in_century};
use scene_marks::{Color, Rect, ShapedText, Stamp};
use widget_core::model::RowKey;
use widget_core::{Ctx, Fixed};

use crate::model::{Answer, TimeChartModel};

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub key: RowKey,
    pub lo: f32,
    pub hi: f32,
    pub value: Fixed,
    pub colour: Color,
    pub opacity: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MonthCol {
    pub month: i32,
    pub hour: i32,
    pub open: bool,
    pub dark: Option<RowKey>,
    pub read: bool,
    pub parts: Vec<Part>,
    pub stamp: Stamp,
}

impl MonthCol {
    pub fn drawn(&self) -> bool {
        self.dark.is_none() && self.read
    }

    fn same(&self, other: &MonthCol) -> bool {
        self.month == other.month && self.open == other.open && self.dark == other.dark && self.read == other.read && self.parts == other.parts
    }

    pub fn extent(&self) -> (f32, f32) {
        self.parts.iter().fold((0.0f32, 0.0f32), |(lo, hi), p| (lo.min(p.lo), hi.max(p.hi)))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Label {
    pub text: String,
    pub shaped: ShapedText,
    pub major: bool,
    pub centre: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MonthSlot {
    pub cols: (usize, usize),
    pub months: (i32, i32),
    pub x0: f32,
    pub x1: f32,
    pub bar: (f32, f32),
    pub label: Option<Label>,
    pub stamp: Stamp,
}

impl MonthSlot {
    pub fn folded(&self) -> bool {
        self.cols.1 > self.cols.0
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MonthsPlace {
    pub cols: Vec<MonthCol>,
    pub slots: Vec<MonthSlot>,
    pub colours: Vec<(Color, f32)>,
    pub labels: Stamp,
}

impl MonthsPlace {
    pub fn slot_at(&self, x: f32) -> Option<&MonthSlot> {
        let i = self.slots.partition_point(|s| s.x1 <= x);
        self.slots.get(i).filter(|s| s.x0 <= x).or_else(|| if x < self.slots.first()?.x0 { self.slots.first() } else { self.slots.last() })
    }

    pub fn slot_of(&self, hour: i32) -> Option<&MonthSlot> {
        let month = month_index(hour);
        self.slots.iter().find(|s| (self.cols[s.cols.0].month..=self.cols[s.cols.1].month).contains(&month))
    }

    pub fn hour_of(&self, slot: &MonthSlot) -> i32 {
        self.cols[slot.cols.1].hour
    }

    pub fn index_of(&self, hour: i32) -> Option<usize> {
        let month = month_index(hour);
        self.slots.iter().position(|s| (self.cols[s.cols.0].month..=self.cols[s.cols.1].month).contains(&month))
    }
}

pub fn title(col: &MonthCol) -> String {
    let (year, month) = month_year(col.month);
    let name = format!("{} {year}", month_name(month));
    if col.open {
        let day = widget_core::date::game_date(col.hour).map_or(0, |d| d.day);
        format!("{name}, to {day} {}", month_name(month))
    } else {
        name
    }
}

pub fn span_title(first: &MonthCol, last: &MonthCol) -> String {
    let ((y0, m0), (y1, m1)) = (month_year(first.month), month_year(last.month));
    format!("{} {y0} \u{2013} {} {y1}", month_abbreviation(m0), month_abbreviation(m1))
}

fn gap_key(model: &TimeChartModel, hour: i32) -> Option<RowKey> {
    let (first, ..) = model.gap_at(hour)?;
    model.gap_spans().into_iter().find(|g| g.first == first).map(|g| g.key)
}

fn column(model: &TimeChartModel, keys: &[RowKey], colours: &[(Color, f32)], month: i32) -> MonthCol {
    let last = month_last_hour(month);
    let hour = last.min(model.hour());
    let open = model.hour() < last;
    if let Some(key) = gap_key(model, hour) {
        return MonthCol { month, hour, open, dark: Some(key), read: false, parts: Vec::new(), stamp: Stamp::fresh() };
    }
    let (mut up, mut down, mut read) = (0.0f32, 0.0f32, false);
    let mut parts = Vec::new();
    for (key, &(colour, opacity)) in keys.iter().zip(colours) {
        let Some(Answer::At { value, .. }) = model.answer(key, hour) else { continue };
        let Some(value) = value.measured() else { continue };
        read = true;
        let v = value.plotted();
        let (lo, hi) = if v >= 0.0 {
            up += v;
            (up - v, up)
        } else {
            down += v;
            (down, down - v)
        };
        parts.push(Part { key: key.clone(), lo, hi, value, colour, opacity });
    }
    MonthCol { month, hour, open, dark: None, read, parts, stamp: Stamp::fresh() }
}

pub fn months_shown(model: &TimeChartModel, window: (f32, f32)) -> (i32, i32) {
    let at = |offset: f32| model.origin().saturating_add(offset.max(0.0) as i32);
    let (first, last) = (month_index(model.first()), month_index(model.hour()));
    let a = month_index(at(window.0)).clamp(first, last);
    let z = month_index(at(window.1)).clamp(a, last);
    (a, z)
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

fn candidate(cols: &[MonthCol], g: (usize, usize), after_fold: bool, first: bool, last: bool, small: bool) -> Option<(String, bool)> {
    let (y0, m0) = month_year(cols[g.0].month);
    if g.1 > g.0 {
        let (y1, _) = month_year(cols[g.1].month);
        let text = if y0 == y1 { y0.to_string() } else { format!("{y0}\u{2013}{:02}", year_in_century(y1)) };
        return Some((text, true));
    }
    if m0 == 1 {
        return Some((y0.to_string(), true));
    }
    let quarter = opens_quarter(m0);
    if first || after_fold {
        return Some((format!("{} {y0}", month_abbreviation(m0)), false));
    }
    if small && !last {
        return None;
    }
    (quarter || cols[g.0].read).then(|| (month_abbreviation(m0).to_owned(), false))
}

pub struct Room {
    pub plot: Rect,
    pub small: bool,
}

pub struct Before {
    pub slots: Vec<MonthSlot>,
    pub labels: Stamp,
    pub stamps: Vec<(i32, Stamp)>,
}

pub fn place(model: &TimeChartModel, cols: Vec<MonthCol>, colours: Vec<(Color, f32)>, room: &Room, before: Option<Before>, cx: &Ctx<'_>) -> MonthsPlace {
    let st = &cx.styles.time_chart;
    let fold = model.spec().months.is_some_and(|m| m.fold);
    let groups = groups(&cols, fold, st.month_fold_count.max(1) as usize);
    let folds = groups.iter().filter(|g| g.1 > g.0).count();
    let singles = groups.len() - folds;
    let width = room.plot.width();
    let fold_w = if folds == 0 { 0.0 } else { st.month_fold_width.min(st.month_fold_min.max(width * st.month_fold_ratio / folds as f32)) };
    let slot_w = ((width - folds as f32 * fold_w) / singles.max(1) as f32).max(st.month_bar_min);
    let font = cx.ty(st.tick_font);
    let Before { slots: mut before_slots, labels: before_labels, stamps: before_stamps } = before.unwrap_or(Before { slots: Vec::new(), labels: Stamp::fresh(), stamps: Vec::new() });
    let stamp_of = |month: i32| before_stamps.binary_search_by_key(&month, |s| s.0).ok().map(|i| before_stamps[i].1);
    let said = |s: &MonthSlot| s.label.as_ref().map(|l| (l.text.clone(), l.centre, l.major));
    let before_said: Vec<Option<(String, f32, bool)>> = before_slots.iter().map(said).collect();
    let mut slots = Vec::with_capacity(groups.len());
    let mut x = room.plot.x0;
    let mut right_edge = f32::NEG_INFINITY;
    for (i, &g) in groups.iter().enumerate() {
        let w = if g.1 > g.0 { fold_w } else { slot_w };
        let bar_w = (w * st.month_bar_ratio).clamp(st.month_bar_min, st.month_bar_max);
        let bar = (x + f32::midpoint(w - bar_w, 0.0), x + f32::midpoint(w + bar_w, 0.0));
        let months = (cols[g.0].month, cols[g.1].month);
        let prior = before_slots.iter().find(|s| s.months == months && s.x0 == x && s.x1 == x + w && s.bar == bar).map(|s| s.stamp);
        let unchanged = cols[g.0..=g.1].iter().all(|c| stamp_of(c.month) == Some(c.stamp));
        let stamp = prior.filter(|_| unchanged).unwrap_or_else(Stamp::fresh);
        let after_fold = i > 0 && groups[i - 1].1 > groups[i - 1].0;
        let centre = x + f32::midpoint(w, 0.0);
        let label = candidate(&cols, g, after_fold, i == 0, i + 1 == groups.len(), room.small).and_then(|(text, major)| {
            let half = f32::midpoint(cx.text.width(&text, &font), 0.0);
            if centre - half < right_edge + st.month_label_gap {
                return None;
            }
            right_edge = centre + half;
            let shaped = before_slots.iter_mut().find_map(|s| s.label.take_if(|l| l.text == text)).map_or_else(|| cx.text.shape(&text, &font, None), |l| l.shaped);
            Some(Label { text, shaped, major, centre })
        });
        slots.push(MonthSlot { cols: g, months, x0: x, x1: x + w, bar, label, stamp });
        x += w;
    }
    let labels = if before_said.len() == slots.len() && before_said.iter().zip(&slots).all(|(a, b)| *a == said(b)) { before_labels } else { Stamp::fresh() };
    MonthsPlace { cols, slots, colours, labels }
}
