use std::sync::Arc;

use widget_core::date::{format_date_range, format_day, format_hour_span};
use widget_core::format::{FormatOptions, format_text};
use widget_core::model::{Cell, Paint, Row, RowKey, Table};
use widget_core::tooltip::{TipRow, TipValue};
use widget_core::value::{Bound, Reason, Text};
use widget_core::{Art, Formatted, Look, Shown, TextValue};

use crate::model::{Gap, Kind, L, Opens, R, RUNS, SHAPES, SINCES, Shape, Since, TONES, TimelineModel, TimelineSpec, Tone, UNTILS, Until, kind_of, opens_of, pick, run_id};

pub(crate) const STARTED_BY: &str = "It was first seen after a recording gap, so it started during the gap.";
pub const ENDED_UNSEEN: &str = "It was last seen here, so it ended during the recording gap that follows.";
pub const ONGOING: &str = "Ongoing";
pub const NAME: &str = "Name";
pub const DETAIL: &str = "Detail";
pub const OUTCOME: &str = "Outcome";
pub const LABEL: &str = "Label";
pub const LANE: &str = "Lane";
pub const STARTED: &str = "Started";
pub const ENDED: &str = "Ended";
pub const ON: &str = "On";
pub const STATUS: &str = "Status";
pub const SINCE: &str = "Since";
pub const DURATION: &str = "Duration";
pub(crate) const FACT_DETAIL: &str = "detail";

fn fixed(text: &'static str) -> Reason {
    Reason::new(text).expect("a fixed reason")
}

pub fn said(t: &TextValue, figure: &str) -> Formatted {
    format_text(t, &FormatOptions { figure: Some(figure), ..FormatOptions::default() })
}

pub fn shown_of(t: &TextValue) -> Shown {
    Shown::of(said(t, NAME).look)
}

fn known(s: String) -> TextValue {
    Text::new(s).map_or_else(|_| TextValue::NotRecorded(fixed(NO_DATE)), TextValue::Known)
}

const NO_DATE: &str = "The date of this hour cannot be written.";

fn dated(hour: i32, partial: Option<&'static str>) -> TextValue {
    match (Text::new(format_day(hour)), partial) {
        (Ok(text), Some(why)) => TextValue::Partial { text, reason: fixed(why), bound: Bound::Partial },
        (Ok(text), None) => TextValue::Known(text),
        (Err(_), _) => TextValue::NotRecorded(fixed(NO_DATE)),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LaneFacts<'a> {
    pub key: &'a RowKey,
    pub kind: Kind,
    pub name: &'a TextValue,
    pub sub: Option<&'a TextValue>,
    pub sub_icon: Option<&'a Art>,
    pub sub_days: [Option<i32>; 2],
    pub sub_name: Option<&'a TextValue>,
    pub pair: Option<&'a TextValue>,
    pub outcome: Option<&'a TextValue>,
    pub flag: Option<&'a Art>,
    pub icon: Option<&'a Art>,
    pub pair_flag: Option<&'a Art>,
    pub swatch: Option<Paint>,
    pub blank: Option<&'a TextValue>,
    pub parent: Option<&'a RowKey>,
    pub opens: Option<Opens>,
    pub unshown: Vec<Arc<str>>,
}

fn text_at(row: &Row, l: L) -> Option<&TextValue> {
    row.cells.get(l.at()).and_then(Cell::text)
}

fn art_at(row: &Row, l: L) -> Option<&Art> {
    row.cells.get(l.at()).and_then(Cell::art)
}

static NO_NAME: std::sync::OnceLock<TextValue> = std::sync::OnceLock::new();

pub fn lane(t: &Table, i: usize) -> LaneFacts<'_> {
    let row = &t.rows()[i];
    let name = text_at(row, L::Name).unwrap_or_else(|| NO_NAME.get_or_init(|| TextValue::NotRecorded(fixed(UNNAMED))));
    LaneFacts {
        key: &row.key,
        kind: kind_of(row).unwrap_or(Kind::Lane),
        name,
        sub: text_at(row, L::Sub),
        sub_icon: art_at(row, L::SubIcon),
        sub_days: [L::SubFrom, L::SubTo].map(|l| row.cells.get(l.at()).and_then(Cell::int).and_then(|h| i32::try_from(h).ok())),
        sub_name: text_at(row, L::SubName),
        pair: text_at(row, L::Pair),
        outcome: text_at(row, L::Outcome),
        flag: art_at(row, L::Flag),
        icon: art_at(row, L::Icon),
        pair_flag: art_at(row, L::PairFlag),
        swatch: row.cells.get(L::Swatch.at()).and_then(Cell::paint),
        blank: text_at(row, L::Blank),
        parent: row.cells.get(L::Parent.at()).and_then(Cell::key),
        opens: opens_of(row),
        unshown: Vec::new(),
    }
}

const UNNAMED: &str = "This recording does not hold this name.";

impl LaneFacts<'_> {
    pub fn identity(&self) -> String {
        let name = said(self.name, NAME).spoken;
        match self.pair {
            Some(p) => format!("{name} and {}", said(p, NAME).spoken),
            None => name,
        }
    }

    pub fn title(&self) -> String {
        let name = said(self.name, NAME).drawn;
        match self.pair {
            Some(p) => format!("{name} \u{2013} {}", said(p, NAME).drawn),
            None => name,
        }
    }

    pub fn speech(&self, open: Option<bool>) -> String {
        let mut out = vec![self.identity()];
        out.extend(self.sub.map(|s| said(s, DETAIL).spoken));
        out.extend(self.outcome.map(|o| said(o, OUTCOME).spoken));
        out.extend(open.map(|o| if o { "expanded".to_owned() } else { "collapsed".to_owned() }));
        out.retain(|s| !s.is_empty());
        out.join(", ")
    }

    pub(crate) fn names_day(&self, hour: i32) -> bool {
        self.sub_days.iter().flatten().any(|&day| widget_core::date::same_day(day, hour))
    }

    pub fn tip_rows(&self) -> Vec<TipRow> {
        let mut rows = Vec::new();
        for (label, t) in [(NAME, Some(self.name)), (NAME, self.pair)] {
            if let Some(t) = t.filter(|t| in_part(t) || said(t, label).look != Look::Figure) {
                rows.push(TipRow::of(label, &said(t, label)));
            }
        }
        if let Some(t) = self.sub {
            rows.push(fact_row(DETAIL, t).art(self.sub_icon.cloned()).about(widget_core::tooltip::Of::field(FACT_DETAIL)));
        }
        if let Some(t) = self.outcome {
            rows.push(fact_row(OUTCOME, t));
        }
        rows
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GapFacts<'a> {
    pub first: i32,
    pub last: i32,
    pub open: bool,
    pub kind: widget_core::model::Darkness,
    pub reason: &'a Reason,
}

impl GapFacts<'_> {
    pub fn range(&self) -> String {
        format_hour_span(self.first, self.last)
    }

    fn said(&self) -> String {
        self.range()
    }

    pub fn speech(&self) -> String {
        widget_core::missing::met_reason(self.reason, Some(self.first));
        format!("{} {}", self.kind.label(), self.said())
    }

    pub fn tip(&self) -> TipRow {
        TipRow::new(self.kind.label(), TipValue::Text(self.said()))
    }
}

pub fn gap(g: &Gap, hour: i32) -> GapFacts<'_> {
    GapFacts { first: g.first, last: g.last.unwrap_or(hour).min(hour), open: g.last.is_none(), kind: g.kind, reason: &g.reason }
}

pub(crate) fn gaps_over(spec: &TimelineSpec, hour: i32, from: i32, to: i32) -> impl Iterator<Item = GapFacts<'_>> {
    spec.gaps.iter().filter(|g| g.kind.is_gap()).map(move |g| gap(g, hour)).filter(move |g| g.first <= to && g.last >= from)
}

pub fn tweens(m: &TimelineModel, next: &TimelineModel) -> bool {
    let (a, b) = (&m.spec.0, &next.spec.0);
    next.hour >= m.hour && a.first == b.first && a.scope == b.scope && a.height == b.height
}

pub fn same_run(now: &RunFacts<'_>, then: &RunFacts<'_>) -> bool {
    now.key == then.key && now.start == then.start && now.shape == then.shape && now.paint == then.paint && now.since == then.since && now.lane == then.lane
}

#[derive(Clone, Debug, PartialEq)]
pub struct RunFacts<'a> {
    pub key: &'a RowKey,
    pub lane: &'a RowKey,
    pub id: &'a str,
    pub label: Option<&'a TextValue>,
    pub paint: Option<Paint>,
    pub shape: Shape,
    pub start: i32,
    pub end: Option<i32>,
    pub since: Since,
    pub until: Until,
    pub icon: Option<&'a Art>,
    pub tone: Option<Tone>,
    pub facts: Vec<(&'a str, &'a TextValue)>,
    pub gaps: Vec<GapFacts<'a>>,
}

fn hour_at(row: &Row, r: R) -> Option<i32> {
    row.cells.get(r.at()).and_then(Cell::int).and_then(|h| i32::try_from(h).ok())
}

pub fn run<'a>(m: &'a TimelineModel, row: &'a Row) -> Option<RunFacts<'a>> {
    let lane = row.cells.get(R::Lane.at()).and_then(Cell::key)?;
    let start = hour_at(row, R::Start)?;
    let end = hour_at(row, R::End);
    let c = |r: R| row.cells.get(r.at());
    let reach = end.unwrap_or(m.hour);
    Some(RunFacts {
        key: &row.key,
        lane,
        id: run_id(&row.key, lane).unwrap_or_default(),
        label: c(R::Label).and_then(Cell::text),
        paint: c(R::Paint).and_then(Cell::paint),
        shape: c(R::Shape).and_then(|x| pick(SHAPES, x)).unwrap_or(Shape::Bar),
        start,
        end,
        since: match c(R::Since).and_then(|x| pick(SINCES, x)).unwrap_or(Since::Seen) {
            Since::HeldBefore if start > m.spec.0.first => Since::By,
            since => since,
        },
        until: c(R::Until).and_then(|x| pick(UNTILS, x)).unwrap_or(Until::Seen),
        icon: c(R::Icon).and_then(Cell::art),
        tone: c(R::Tone).and_then(|x| pick(TONES, x)),
        facts: m.runs.columns().iter().zip(&row.cells).skip(RUNS.len()).filter_map(|(column, cell)| cell.text().map(|t| (&*column.label, t))).collect(),
        gaps: gaps_over(&m.spec.0, m.hour, start, reach).collect(),
    })
}

pub fn blanks(runs: impl Iterator<Item = (i32, i32)>, spec: &TimelineSpec, hour: i32) -> Vec<(i32, i32)> {
    let now = hour.saturating_add(1);
    let mut held: Vec<(i32, i32)> = runs.collect();
    held.extend(spec.gaps.iter().map(|g| (g.first, g.last.map_or(now, |l| l.saturating_add(1)))));
    held.sort_unstable();
    let mut out = Vec::new();
    let mut from = spec.first;
    for (a, z) in held {
        if a > from {
            out.push((from, a.min(now)));
        }
        from = from.max(z);
    }
    if from < now {
        out.push((from, now));
    }
    out.retain(|(a, z)| a < z);
    out
}

fn in_part(t: &TextValue) -> bool {
    matches!(t, TextValue::Partial { .. })
}

pub(crate) fn fact_row(label: &str, t: &TextValue) -> TipRow {
    let f = said(t, label);
    TipRow::new(label, if f.look == Look::Figure && !in_part(t) { TipValue::Text(f.drawn) } else { TipValue::of(&f) })
}

pub(crate) fn span_said(start: i32, last: Option<i32>) -> String {
    match last {
        Some(last) => format_date_range(start, last),
        None => format!("{SINCE} {}", format_day(start)),
    }
}

pub(crate) fn blank_said(status: &TextValue, (first, end): (i32, i32), hour: i32) -> String {
    let span = span_said(first, (end <= hour).then(|| end.saturating_sub(1)));
    format!("{} \u{b7} {span}", said(status, STATUS).drawn)
}

impl RunFacts<'_> {
    pub fn ongoing(&self) -> bool {
        self.end.is_none()
    }

    pub fn began(&self) -> TextValue {
        dated(self.start, match self.since {
            Since::Seen | Since::HeldBefore => None,
            Since::By => Some(STARTED_BY),
        })
    }

    pub fn ended(&self) -> TextValue {
        match self.end {
            Some(e) => dated(e, (self.until == Until::Unseen).then_some(ENDED_UNSEEN)),
            None => known(ONGOING.to_owned()),
        }
    }

    pub(crate) fn start_shown(&self) -> Shown {
        shown_of(&self.began())
    }

    pub(crate) fn end_shown(&self) -> Shown {
        shown_of(&self.ended())
    }

    pub fn shown(&self) -> Shown {
        [self.start_shown(), self.end_shown()].into_iter().find(|s| *s != Shown::Exact).unwrap_or(Shown::Exact)
    }

    pub fn span(&self) -> String {
        if self.since == Since::By && self.shape == Shape::Bar && self.ongoing() {
            return format!("Started by {}", format_day(self.start));
        }
        span_said(self.start, match self.shape {
            Shape::Event => Some(self.start),
            Shape::Bar => self.end,
        })
    }

    pub(crate) fn label_said(&self) -> Option<Formatted> {
        self.label.map(|l| said(l, LABEL))
    }

    pub fn speech(&self, lane: &str) -> String {
        let mut out = Vec::new();
        out.extend(self.label_said().map(|l| l.spoken));
        if out.is_empty() {
            out.push(lane.to_owned());
        }
        let began = said(&self.began(), STARTED).spoken;
        match (self.shape, self.end) {
            (Shape::Event, _) => out.push(format!("on {began}")),
            (Shape::Bar, Some(_)) => out.push(format!("from {began} to {}", said(&self.ended(), ENDED).spoken)),
            (Shape::Bar, None) => out.push(format!("ongoing since {began}")),
        }
        out.extend(self.facts.iter().map(|(label, t)| format!("{label} {}", said(t, label).spoken)));
        out.extend(self.gaps.iter().map(GapFacts::speech));
        out.retain(|s| !s.is_empty());
        out.join(", ")
    }

    pub fn titled(&self, lane: &LaneFacts<'_>) -> (String, bool) {
        let title = lane.title();
        match self.label_said() {
            None => (title, true),
            Some(label) if label.drawn == title && matches!(lane.name, TextValue::Known(_)) => (title, true),
            Some(label) if lane.kind == Kind::Lane && lane.flag.is_some() => (format!("{title} \u{b7} {}", label.drawn), true),
            Some(label) => (label.drawn, false),
        }
    }

    pub fn tip_rows(&self, lane: &LaneFacts<'_>, named: bool, hour: i32) -> Vec<TipRow> {
        let mut rows = Vec::new();
        if !named {
            let name = said(lane.name, LANE);
            rows.push(TipRow::new(LANE, if name.look == Look::Figure { TipValue::Text(lane.title()) } else { TipValue::of(&name) }).about(widget_core::tooltip::Of::name()));
        }
        if let Some(l) = self.label.filter(|l| in_part(l) || said(l, LABEL).look != Look::Figure) {
            rows.push(TipRow::of(LABEL, &said(l, LABEL)));
        }
        let (began_value, ended_value) = (self.began(), self.ended());
        let began = said(&began_value, STARTED);
        let ended = said(&ended_value, ENDED);
        let exact = |t: &TextValue, f: &Formatted| f.look == Look::Figure && !in_part(t);
        match self.shape {
            Shape::Event if exact(&began_value, &began) => {}
            Shape::Event => rows.push(TipRow::of(ON, &said(&self.began(), ON))),
            Shape::Bar if exact(&began_value, &began) && exact(&ended_value, &ended) => {
                let end = self.end.map_or(hour, |e| e).saturating_add(1);
                rows.push(TipRow::new(DURATION, TipValue::Text(widget_core::date::lasted(end.saturating_sub(self.start)))));
            }
            Shape::Bar => {
                if !exact(&began_value, &began) && !(self.ongoing() && self.since == Since::By) {
                    rows.push(TipRow::of(STARTED, &began));
                }
                if !self.ongoing() && !exact(&ended_value, &ended) {
                    rows.push(TipRow::new(ENDED, TipValue::of(&ended)));
                }
            }
        }
        rows.extend(self.facts.iter().map(|(label, t)| fact_row(label, t)));
        rows.extend(self.gaps.iter().map(GapFacts::tip));
        rows
    }
}
