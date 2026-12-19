use std::sync::Arc;

use scene_marks::Rect;

use crate::art::Art;
use crate::format::{Formatted, Look};
use crate::model::Paint;
use crate::value::Value;

pub fn more(count: usize) -> String {
    format!("+{count} More")
}

const TIMES: char = '\u{d7}';
const LISTED: &str = ", ";

#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct Listed {
    pub items: Vec<(String, usize)>,
    pub more: usize,
}

impl Listed {
    pub fn of(items: impl IntoIterator<Item = String>) -> Self {
        Self { items: counted(items), more: 0 }
    }

    pub fn capped(mut self, most: usize) -> Self {
        let cut = self.items.len().saturating_sub(most);
        self.items.truncate(self.items.len() - cut);
        Self { more: self.more + cut, ..self }
    }

    pub fn words(&self) -> String {
        let shown = self.items.iter().map(times).collect::<Vec<_>>().join(LISTED);
        match self.more {
            0 => shown,
            rest if shown.is_empty() => format!("+{rest}"),
            rest => format!("{shown} +{rest}"),
        }
    }
}

fn identity(value: &str) -> bool {
    let chars: Vec<char> = value.trim().chars().collect();
    let joined = |i: usize| chars[i] == '_' || (chars[i] == '.' && i > 0 && i + 1 < chars.len() && (chars[i - 1].is_ascii_alphabetic() || chars[i + 1].is_ascii_alphabetic()));
    !chars.is_empty() && chars.iter().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.')) && chars.iter().any(char::is_ascii_alphabetic) && (0..chars.len()).any(joined)
}

fn counted(items: impl IntoIterator<Item = String>) -> Vec<(String, usize)> {
    let mut out: Vec<(String, usize)> = Vec::new();
    for item in items {
        match out.iter_mut().find(|(seen, _)| *seen == item) {
            Some((_, n)) => *n += 1,
            None => out.push((item, 1)),
        }
    }
    out
}

fn times((item, n): &(String, usize)) -> String {
    if *n > 1 { format!("{item} {TIMES}{n}") } else { item.clone() }
}

fn listed_value(value: TipValue, most: usize) -> TipValue {
    match value {
        TipValue::List(list) => TipValue::List(list.capped(most)),
        other => other,
    }
}

fn folded(lines: Vec<TipRow>, most: usize) -> Vec<TipRow> {
    let mut out: Vec<TipRow> = Vec::with_capacity(lines.len());
    let mut run = 0;
    for (n, row) in lines.iter().enumerate() {
        let joins = n > 0 && {
            let last = &lines[n - 1];
            (row.indent && last.indent) || (!row.indent && !last.indent && !row.label.is_empty() && row.label == last.label)
        };
        run = if joins { run + 1 } else { 1 };
        if run <= most {
            out.push(row.clone());
            continue;
        }
        let left: Vec<&TipRow> = lines[n..].iter().take_while(|next| (row.indent && next.indent) || (!row.indent && !next.indent && next.label == row.label)).collect();
        if run == most + 1 && left.len() > 1 {
            let named = |r: &TipRow| if r.label.is_empty() || !r.indent { r.value.printed().0 } else { r.label.clone() };
            let items = Listed::of(left.iter().map(|r| named(r)));
            let label = if row.indent { String::new() } else { row.label.clone() };
            out.push(TipRow { indent: row.indent, ..TipRow::new(label, TipValue::List(items.capped(most))) });
        } else if run == most + 1 {
            out.push(row.clone());
        }
    }
    out
}

fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.trim(), b.trim());
    !a.is_empty() && (a == b || crate::format::same_figure(a, b))
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Of {
    pub row: Option<crate::model::RowKey>,
    pub field: &'static str,
    pub part: Option<Arc<str>>,
}

impl Of {
    pub const NAME: &'static str = "name";
    pub const SUB: &'static str = "sub";

    pub fn field(field: &'static str) -> Of {
        Of { row: None, field, part: None }
    }

    pub fn name() -> Of {
        Of::field(Of::NAME)
    }

    pub fn sub() -> Of {
        Of::field(Of::SUB)
    }

    pub fn part(self, part: impl Into<Arc<str>>) -> Of {
        Of { part: Some(part.into()), ..self }
    }

}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    facts: Vec<(Of, String)>,
    hour: Option<i32>,
}

impl Seen {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn shows(&mut self, of: Of, printed: impl Into<String>) {
        let printed = printed.into();
        if !printed.trim().is_empty() && !self.has(&of, &printed) {
            self.facts.push((of, printed));
        }
    }

    pub fn with(mut self, of: Of, printed: impl Into<String>) -> Self {
        self.shows(of, printed);
        self
    }

    pub fn at(self, hour: i32) -> Self {
        Self { hour: Some(hour), ..self }
    }

    pub fn printed(&self) -> Vec<String> {
        self.facts.iter().map(|(_, printed)| printed.clone()).collect()
    }

    pub fn extend(&mut self, other: &Seen) {
        for (of, printed) in &other.facts {
            self.shows(of.clone(), printed.clone());
        }
    }

    pub fn has(&self, of: &Of, value: &str) -> bool {
        self.facts.iter().any(|(seen, printed)| seen == of && same(printed, value))
    }

    pub fn dated(&self, row: &TipRow) -> bool {
        row.date.zip(self.hour).is_some_and(|(date, hour)| crate::date::same_day(date, hour))
    }

    pub fn shows_row(&self, row: &TipRow) -> bool {
        let Some(of) = &row.of else { return false };
        row.figure().is_some_and(|value| self.has(of, value))
    }
}

pub const PAIR: &str = " \u{2192} ";

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Pair {
    pub from: String,
    pub to: String,
}

impl Pair {
    pub fn new(from: impl Into<String>, to: impl Into<String>) -> Self {
        Self { from: from.into(), to: to.into() }
    }

    pub fn words(&self) -> String {
        format!("{}{PAIR}{}", self.from, self.to)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Click {
    OverTime,
    Drill,
    Detail,
    Hide,
    Show,
    Columns,
}

impl Click {
    pub fn of(intent: &crate::family::Intent) -> Option<Click> {
        use crate::family::Intent;
        match intent {
            Intent::Drill(into) if into.view.as_ref().is_some_and(|sibling| sibling.hour.is_none()) => Some(Click::OverTime),
            Intent::Drill(_) => Some(Click::Drill),
            Intent::OpenDetail(_) => Some(Click::Detail),
            Intent::ChooseColumns => Some(Click::Columns),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Tone {
    #[default]
    Default,
    Accent,
    Warning,
    Positive,
    Negative,
    Muted,
}

impl Tone {
    /// Use only for a net gain or shortfall. A signed measurement need not be a balance.
    pub fn balance(value: &Value) -> Self {
        match value.exact() {
            Some(n) if n.is_zero() => Self::Muted,
            Some(n) if n.is_negative() => Self::Negative,
            Some(_) => Self::Positive,
            None => Self::Default,
        }
    }

    /// Counts can be unsigned even when they describe losses. A lower bound of zero
    /// gives no evidence of a loss, while a nonzero lower bound does.
    pub fn for_amount(self, value: &Value) -> Self {
        match value.measured() {
            None => Self::Default,
            Some(n) if n.is_zero() => Self::Muted,
            Some(_) => self,
        }
    }
}

/// The count behind an average, shown alongside the reading it describes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SampleCount {
    pub label: &'static str,
    pub singular: &'static str,
    pub plural: &'static str,
}

impl SampleCount {
    pub fn attach(&self, row: &mut TipRow, detail: &TipRow) -> bool {
        if detail.label != self.label {
            return false;
        }
        let (TipValue::Figure(figure), TipValue::Figure(count)) = (&row.value, &detail.value) else { return false };
        let unit = if count == "1" { self.singular } else { self.plural };
        row.value = TipValue::WithCount { count: format!("{count} {unit}"), figure: figure.clone() };
        true
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TipValue {
    Figure(String),
    WithCount { count: String, figure: String },
    NotRecorded,
    NotApplicable,
    Pending,
    Text(String),
    List(Listed),
    Pair(Pair),
    Comparison { heads: [String; 2], values: [String; 2], tones: [Tone; 2] },
}

impl TipValue {
    pub fn of(formatted: &Formatted) -> TipValue {
        match formatted.look {
            Look::Figure | Look::Zero => TipValue::Figure(formatted.unabbreviated.clone()),
            Look::NotRecorded => TipValue::NotRecorded,
            Look::NotApplicable => TipValue::NotApplicable,
            Look::Pending => TipValue::Pending,
        }
    }

    pub fn unit(mut self, unit: Option<&str>) -> TipValue {
        let Some(unit) = unit.filter(|u| !u.is_empty()) else { return self };
        if let TipValue::Figure(figure) = &mut self
            && !figure.strip_suffix(unit).is_some_and(|before| unit == "%" || before.ends_with(char::is_whitespace))
        {
            figure.push(' ');
            figure.push_str(unit);
        }
        self
    }

    pub fn printed(&self) -> (String, bool) {
        match self {
            TipValue::Figure(text) | TipValue::Text(text) => (text.clone(), false),
            TipValue::WithCount { count, figure } => (format!("{count} · {figure}"), false),
            TipValue::List(list) => (list.words(), false),
            TipValue::Pair(pair) => (pair.words(), false),
            TipValue::Comparison { heads: [a, b], values: [x, y], .. } => (format!("{a} {x} / {b} {y}"), false),
            TipValue::NotApplicable | TipValue::NotRecorded => (crate::missing::BLANK_VALUE.to_owned(), true),
            TipValue::Pending => (crate::missing::BUSY.to_owned(), true),
        }
    }

    pub fn is_missing(&self) -> bool {
        matches!(self, TipValue::NotRecorded | TipValue::NotApplicable | TipValue::Pending)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Pattern {
    #[default]
    Solid,
    Hatched,
    Striped,
    Outlined,
    Words,
    Stroke,
    Dashed,
    Missing,
    MissingCell,
    Dot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Swatch {
    Paint(Paint, Pattern),
    Legend(scene_marks::Color, Pattern),
}

impl From<Paint> for Swatch {
    fn from(paint: Paint) -> Self {
        Self::Paint(paint, Pattern::Solid)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TipRow {
    pub label: String,
    pub value: TipValue,
    pub swatch: Option<Swatch>,
    pub label_icon: Option<Art>,
    pub art: Option<Art>,
    pub pair_art: Option<Art>,
    pub pair: Option<Pair>,
    pub tone: Tone,
    pub hour: Option<i32>,
    pub indent: bool,
    pub divider: bool,
    pub strong: bool,
    pub seen: bool,
    pub of: Option<Of>,
    pub date: Option<i32>,
    pub aside: Option<(Of, String)>,
}

impl TipRow {
    pub fn new(label: impl Into<String>, value: TipValue) -> Self {
        Self { label: label.into(), value, swatch: None, label_icon: None, art: None, pair_art: None, pair: None, tone: Tone::Default, hour: None, indent: false, divider: false, strong: false, seen: false, of: None, date: None, aside: None }
    }

    pub fn about(self, of: Of) -> Self {
        Self { of: Some(of), ..self }
    }

    pub fn dated(self, date: i32) -> Self {
        Self { date: Some(date), ..self }
    }

    pub fn aside(self, of: Of, figure: impl Into<String>) -> Self {
        Self { aside: Some((of, figure.into())), ..self }
    }

    fn with_aside(self) -> Self {
        let Some((_, aside)) = &self.aside else { return self };
        let value = match &self.value {
            TipValue::Figure(figure) => TipValue::Figure(format!("{figure} ({aside})")),
            other => other.clone(),
        };
        Self { value, aside: None, ..self }
    }

    pub fn seen(self, seen: bool) -> Self {
        Self { seen, ..self }
    }

    pub fn paired(self, pair: Pair) -> Self {
        Self { label: pair.words(), pair: Some(pair), ..self }
    }

    pub fn of(label: impl Into<String>, formatted: &Formatted) -> Self {
        let value = TipValue::of(formatted);
        Self::new(label, value)
    }

    pub fn unit(self, unit: Option<&str>) -> Self {
        Self { value: self.value.unit(unit), ..self }
    }

    pub fn at(self, hour: i32) -> Self {
        Self { hour: Some(hour), ..self }
    }

    pub fn swatch(self, swatch: impl Into<Swatch>) -> Self {
        Self { swatch: Some(swatch.into()), ..self }
    }

    pub fn label_icon(self, icon: Option<&Art>) -> Self {
        Self { label_icon: icon.filter(|art| art.why_missing().is_none()).cloned(), ..self }
    }

    pub fn art(self, art: Option<Art>) -> Self {
        Self { art, ..self }
    }

    pub fn tone(self, tone: Tone) -> Self {
        Self { tone, ..self }
    }

    pub fn strong(self) -> Self {
        Self { strong: true, ..self }
    }

    pub fn figure(&self) -> Option<&str> {
        match &self.value {
            TipValue::Figure(text) | TipValue::Text(text) => Some(text),
            TipValue::NotRecorded | TipValue::NotApplicable | TipValue::Pending | TipValue::List(_) | TipValue::Pair(_) | TipValue::Comparison { .. } | TipValue::WithCount { .. } => None,
        }
    }

    fn repeats(&self, earlier: &TipRow) -> bool {
        match (&self.of, &earlier.of) {
            (Some(of), Some(was)) => of == was && (&self.value, self.hour) == (&earlier.value, earlier.hour),
            (None, None) => (&self.label, &self.value, self.hour, self.swatch, &self.art, self.indent) == (&earlier.label, &earlier.value, earlier.hour, earlier.swatch, &earlier.art, earlier.indent),
            _ => false,
        }
    }

    fn heads(&self, title: &str, sub: Option<&str>) -> bool {
        match (&self.of, self.figure()) {
            (Some(of), Some(value)) if *of == Of::name() => value == title,
            (Some(of), Some(value)) if *of == Of::sub() => Some(value) == sub,
            _ => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tooltip {
    pub title: String,
    pub art: Option<Art>,
    pub pair_art: Option<Art>,
    pub pair: Option<Pair>,
    pub sub: Option<String>,
    pub keys: Option<String>,
    pub hour: Option<i32>,
    pub click: Option<Click>,
    pub rows: Vec<TipRow>,
    pub anchor: Rect,
    pub title_seen: bool,
    pub hour_seen: bool,
    pub inside: bool,
}

impl Tooltip {
    pub fn new(title: impl Into<String>, hour: Option<i32>, rows: Vec<TipRow>, anchor: Rect) -> Self {
        Self { title: title.into(), art: None, pair_art: None, pair: None, sub: None, keys: None, hour, click: None, rows, anchor, title_seen: false, hour_seen: false, inside: false }
    }

    pub fn beyond(mut self, drawn: &Seen) -> Self {
        self.title_seen |= drawn.has(&Of::name(), &self.title);
        self.hour_seen |= drawn.hour.is_some() && drawn.hour == self.hour;
        if self.sub.as_deref().is_some_and(|sub| drawn.has(&Of::sub(), sub)) {
            self.sub = None;
        }
        for row in &mut self.rows {
            row.seen |= drawn.shows_row(row);
            if row.aside.as_ref().is_some_and(|(of, figure)| drawn.has(of, figure)) {
                row.aside = None;
            }
        }
        self.told()
    }

    pub fn shown_at(mut self, hour: i32) -> Self {
        self.hour_seen |= self.hour == Some(hour);
        self
    }

    pub fn told(mut self) -> Self {
        if self.title_seen && !self.adds() {
            self.sub = None;
        }
        self
    }

    pub fn adds(&self) -> bool {
        let (title, sub, dated) = self.heading();
        (!self.title_seen && !title.trim().is_empty()) || sub.is_some() || dated.is_some() || !self.lines().is_empty()
    }

    pub fn art(self, art: Option<Art>) -> Self {
        Self { art, ..self }
    }

    pub fn paired(self, pair: Pair) -> Self {
        Self { title: pair.words(), pair: Some(pair), ..self }
    }

    pub fn pictures(self, art: Option<&Art>, pair: Option<&Art>) -> Self {
        Self { art: art.cloned(), pair_art: pair.cloned(), ..self }
    }

    pub fn keys(self, keys: Option<String>) -> Self {
        Self { keys, ..self }
    }

    pub fn sub(self, sub: Option<String>) -> Self {
        Self { sub, ..self }
    }

    pub fn lines(&self) -> Vec<TipRow> {
        self.listed(usize::MAX)
    }

    pub fn listed(&self, most: usize) -> Vec<TipRow> {
        let (mut lines, states) = self.parted(most);
        lines.extend(states);
        lines
    }

    fn parted(&self, most: usize) -> (Vec<TipRow>, Vec<TipRow>) {
        let mut lines: Vec<TipRow> = Vec::with_capacity(self.rows.len());
        for row in &self.rows {
            let row = row.clone().with_aside();
            let blank = matches!(row.value, TipValue::NotRecorded | TipValue::NotApplicable);
            if blank || row.seen || row.heads(&self.title, self.sub.as_deref()) || row.figure().is_some_and(identity) || lines.iter().any(|earlier| row.repeats(earlier)) {
                continue;
            }
            lines.push(TipRow { value: listed_value(row.value, most), ..row });
        }
        (folded(lines, most), Vec::new())
    }

    pub fn summary(&self, most: usize) -> Vec<TipRow> {
        self.summary_listed(most, usize::MAX)
    }

    pub fn summary_listed(&self, most: usize, listed: usize) -> Vec<TipRow> {
        let (mut lines, states) = self.parted(listed);
        let keep = most.saturating_sub(states.len()).max(1);
        if lines.len() > keep {
            let joins = |a: &TipRow, b: &TipRow| (a.indent && b.indent) || (!a.indent && !b.indent && !a.label.is_empty() && a.label == b.label);
            let mut last = keep - 1;
            if last > 0 && !lines[last - 1].strong && let Some(at) = lines[last..].iter().position(|row| row.strong && !row.value.printed().0.is_empty()) {
                let lit = lines.remove(last + at);
                lines.insert(last - 1, lit);
            }
            // Keep a section heading with its contents when the last row becomes a summary.
            if last > 0 && lines[last].indent && !lines[last - 1].indent && lines[last - 1].value.printed().0.is_empty() {
                last -= 1;
            }
            let cut = &lines[last..];
            let run = last > 0 && cut.iter().all(|row| joins(&lines[last - 1], row));
            let parents = cut.iter().any(|row| !row.indent);
            let named = |r: &TipRow| if r.label.is_empty() || (run && !r.indent) { r.value.printed().0 } else { r.label.clone() };
            let items = Listed::of(cut.iter().filter(|row| !parents || !row.indent).map(named));
            let label = if run && !lines[last].indent { lines[last].label.clone() } else { String::new() };
            lines[last] = TipRow { indent: lines[last].indent && run, ..TipRow::new(label, TipValue::List(items.capped(listed))) };
            lines.truncate(last + 1);
        }
        lines.extend(states);
        lines
    }

    pub fn heading(&self) -> (String, Option<String>, Option<String>) {
        let hour = self.hour.filter(|_| !self.hour_seen);
        let (title, dated) = match hour {
            Some(hour) if same(&self.title, &crate::date::format_day(hour)) => (crate::date::format_date_time(hour), None),
            hour => (self.title.clone(), hour.map(crate::date::format_date_time)),
        };
        let sub = self.sub.clone().filter(|sub| !same(&title, sub) && dated.as_deref().is_none_or(|d| !same(sub, d)));
        (title, sub, dated)
    }

    pub fn row_hour(&self, row: &TipRow) -> Option<i32> {
        row.hour.filter(|&h| self.hour != Some(h))
    }
}
