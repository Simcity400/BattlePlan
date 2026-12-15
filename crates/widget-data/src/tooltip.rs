use std::sync::Arc;

use scene_marks::Rect;

use crate::art::Art;
use crate::format::{Formatted, Look};
use crate::model::Paint;
use crate::value::{Bound, NO_VALUE, Reason};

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

    pub fn of_row(self, row: crate::model::RowKey) -> Of {
        Of { row: Some(row), ..self }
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
        row.figure().is_some_and(|value| self.has(of, value)) || row.least.as_deref().is_some_and(|value| self.has(of, value))
    }
}

pub const CLICK: &str = "Click";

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

    pub fn words(self) -> &'static str {
        match self {
            Click::OverTime => "Show Over Time",
            Click::Drill => "Break Down",
            Click::Detail => "Open Details",
            Click::Hide => "Hide Series",
            Click::Show => "Show Series",
            Click::Columns => "Choose Columns",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Tone {
    #[default]
    Default,
    Positive,
    Negative,
    Muted,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TipValue {
    Figure(String),
    Partial { figure: String, reason: Reason, bound: Bound },
    NotRecorded(Reason),
    NotApplicable(Reason),
    Pending(Reason),
    Text(String),
    List(Listed),
    Pair(Pair),
}

impl TipValue {
    pub fn of(formatted: &Formatted) -> TipValue {
        let reason = || formatted.reason.clone().unwrap_or_else(|| Reason::label(NO_VALUE).expect("a fixed label"));
        match formatted.look {
            Look::Figure | Look::Zero => TipValue::Figure(formatted.unabbreviated.clone()),
            Look::NotRecorded => TipValue::NotRecorded(reason()),
            Look::NotApplicable => TipValue::NotApplicable(reason()),
            Look::Pending => TipValue::Pending(reason()),
        }
    }

    pub fn unit(mut self, unit: Option<&str>) -> TipValue {
        let Some(unit) = unit.filter(|u| !u.is_empty()) else { return self };
        if let TipValue::Figure(figure) | TipValue::Partial { figure, .. } = &mut self
            && !figure.strip_suffix(unit).is_some_and(|before| unit == "%" || before.ends_with(char::is_whitespace))
        {
            figure.push(' ');
            figure.push_str(unit);
        }
        self
    }

    pub fn printed(&self) -> (String, bool) {
        match self {
            TipValue::Figure(text) | TipValue::Text(text) | TipValue::Partial { figure: text, .. } => (text.clone(), false),
            TipValue::List(list) => (list.words(), false),
            TipValue::Pair(pair) => (pair.words(), false),
            TipValue::NotApplicable(_) => (crate::missing::BLANK_VALUE.to_owned(), true),
            TipValue::NotRecorded(_) => (crate::missing::BLANK_VALUE.to_owned(), true),
            TipValue::Pending(_) => (crate::missing::BUSY.to_owned(), true),
        }
    }

    pub fn is_missing(&self) -> bool {
        matches!(self, TipValue::NotRecorded(_) | TipValue::NotApplicable(_) | TipValue::Pending(_))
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
    pub art: Option<Art>,
    pub pair_art: Option<Art>,
    pub pair: Option<Pair>,
    pub least: Option<String>,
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
        Self { label: label.into(), value, swatch: None, art: None, pair_art: None, pair: None, least: None, tone: Tone::Default, hour: None, indent: false, divider: false, strong: false, seen: false, of: None, date: None, aside: None }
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
        let joined = |figure: &str| format!("{figure} ({aside})");
        let value = match &self.value {
            TipValue::Figure(figure) => TipValue::Figure(joined(figure)),
            TipValue::Partial { figure, reason, bound } => TipValue::Partial { figure: joined(figure), reason: reason.clone(), bound: *bound },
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
        let least = matches!(value, TipValue::Partial { bound: Bound::AtLeast, .. }).then(|| formatted.unabbreviated.clone());
        Self { least, ..Self::new(label, value) }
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

    pub fn art(self, art: Option<Art>) -> Self {
        Self { art, ..self }
    }

    pub fn tone(self, tone: Tone) -> Self {
        Self { tone, ..self }
    }

    pub fn strong(self) -> Self {
        Self { strong: true, ..self }
    }

    fn figure(&self) -> Option<&str> {
        match &self.value {
            TipValue::Figure(text) | TipValue::Text(text) | TipValue::Partial { figure: text, .. } => Some(text),
            TipValue::NotRecorded(_) | TipValue::NotApplicable(_) | TipValue::Pending(_) | TipValue::List(_) | TipValue::Pair(_) => None,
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
        let (_, sub, dated) = self.heading();
        !self.title_seen || sub.is_some() || dated.is_some() || !self.lines().is_empty()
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
            let blank = matches!(row.value, TipValue::NotRecorded(_) | TipValue::NotApplicable(_));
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
            let last = keep - 1;
            if let Some(at) = lines[last..].iter().position(|row| row.strong).map(|at| at + last).filter(|&at| at > last && last > 0) {
                let lit = lines.remove(at);
                lines.insert(last - 1, lit);
            }
            let run = last > 0 && joins(&lines[last - 1], &lines[last]);
            let cut: Vec<&TipRow> = if run { lines[last..].iter().take_while(|row| joins(&lines[last - 1], row)).collect() } else { lines[last..].iter().collect() };
            let named = |r: &TipRow| if r.label.is_empty() || (run && !r.indent) { r.value.printed().0 } else { r.label.clone() };
            let items = Listed::of(cut.iter().map(|r| named(r)));
            let label = if run && !lines[last].indent { lines[last].label.clone() } else { String::new() };
            lines[last] = TipRow { indent: lines[last].indent && run, ..TipRow::new(label, TipValue::List(items.capped(listed))) };
            lines.truncate(keep);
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

#[cfg(test)]
mod tests {
    use super::{TipRow, TipValue, Tooltip};
    use crate::fact::Share;
    use crate::fixed::Fixed;
    use crate::value::Value;
    use scene_marks::Rect;

    #[test]
    fn a_hover_gives_one_unabridged_value_per_reading() {
        let ic = Value::known(Fixed::new(63_206_882_317, 5).unwrap());
        let compact = crate::format::format_value(&ic, &crate::Format::Integer, &crate::format::FormatOptions { compact: true, ..Default::default() }).unwrap();
        assert_eq!(compact.drawn, "632K");
        let short = TipRow::of("Industry", &compact).unit(Some("IC")).unit(Some("IC"));
        let gap = TipRow::of("Gap", &crate::fact::printed(&Value::known(Fixed::new(172_468, 4).unwrap()), &crate::Format::Decimal1));
        let eighth = Share::of(&Value::known(Fixed::integer(1)), &Value::known(Fixed::integer(8)));
        let share = TipRow::of("Share", eighth.text());
        let percent = TipRow::of("Resistance", &crate::fact::printed(&Value::known(Fixed::new(2_233_012, 5).unwrap()), &crate::Format::RecordedPercent(1))).unit(Some("%"));
        let partial = TipValue::Partial { figure: "40%".into(), reason: "Gaps".into(), bound: crate::Bound::Partial };
        assert_eq!(partial.clone().unit(Some("%")), partial);
        let tip = Tooltip::new("t", None, vec![short, gap, share, percent], Rect::new(0.0, 0.0, 1.0, 1.0));
        let values: Vec<_> = tip.lines().into_iter().map(|row| row.value).collect();
        assert_eq!(values, ["632,068 IC", "17.2", "13%", "22.3%"].map(|s| TipValue::Figure(s.into())));
    }

    #[test]
    fn a_hover_card_keeps_its_first_lines_in_the_views_order_and_counts_nothing() {
        let row = |n: usize| TipRow::new(format!("r{n}"), TipValue::Figure(n.to_string()));
        let under = |n: usize| TipRow { indent: true, ..row(n) };
        let labels = |lines: &[TipRow]| lines.iter().map(|row| row.label.clone()).collect::<Vec<_>>();
        let tip = Tooltip::new("t", None, vec![row(1), under(10), row(2), row(3), under(30), row(4), row(5)], Rect::new(0.0, 0.0, 1.0, 1.0));
        let cut = tip.summary_listed(3, 3);
        assert_eq!(labels(&cut)[..2], ["r1", "r10"], "a card keeps its first lines in the order the view gives them");
        assert_eq!(cut[2].value.printed().0, "r2, r3, r30 +2", "and folds what its cap cuts into one counted list, never a bare More: {cut:?}");
        assert_eq!(tip.summary(8).len(), 7);
    }

    #[test]
    fn a_cut_run_keeps_a_folded_line_and_a_views_count_reads_as_a_list_count() {
        use crate::value::Reason;
        let at = Rect::new(0.0, 0.0, 1.0, 1.0);
        let text = |label: &str, value: &str| TipRow::new(label, TipValue::Text(value.into()));
        let mut rows = vec![text("Name", "Tomoyuki Yamashita"), text("Rank", "General"), text("Traits", "")];
        rows.extend((0..14).map(|n| TipRow { indent: true, ..text(&format!("Trait {n}"), "Gained") }));
        let tip = Tooltip::new("t", None, rows, at);
        let kept = tip.summary_listed(8, 3);
        assert_eq!(kept.len(), 7, "a run of fourteen folds to three lines and one list line: {kept:?}");
        let short = tip.summary_listed(5, 3);
        let last = short.last().map(|row| row.value.printed().0).unwrap_or_default();
        assert!(short.len() == 5 && last.contains('+') && !last.contains("More"), "a cut inside a run ends in its folded list, never a bare cut: {last}");
        let named = super::Listed::of(["Ki-10", "Cheap", "Ki-43 Hayabusa Kai B"].map(str::to_owned));
        let aircraft = Tooltip::new("t", None, vec![TipRow::new("Aircraft", TipValue::List(super::Listed { more: 5, ..named }))], at);
        assert_eq!(aircraft.listed(3)[0].value.printed().0, "Ki-10, Cheap, Ki-43 Hayabusa Kai B +5", "a list's own count of what it leaves out reads after the items it names");
        assert_eq!(aircraft.listed(2)[0].value.printed().0, "Ki-10, Cheap +6", "and a cap adds what it cuts to that count");
        let losses = super::Of::field("losses");
        let seen = super::Seen::new().with(super::Of::name(), "United States").with(losses.clone(), "172,321+").at(100);
        let dated = TipRow::new("Since", TipValue::Text(crate::date::format_day(100))).dated(100);
        assert!(seen.dated(&dated), "the widget's own date is shown, by its hour");
        assert!(!seen.dated(&TipRow::new("Since", TipValue::Text(crate::date::format_day(100)))), "and a text that only reads like it is not a date");
        let low = Value::partial(Fixed::integer(172_321), Reason::from("Some losses were not recorded in these hours, so the count is low"), crate::value::Bound::AtLeast);
        let bound = TipRow::of("Losses", &crate::fact::printed(&low, &crate::Format::Integer)).about(losses);
        assert!(bound.value.printed().0.ends_with(crate::format::AT_LEAST), "a lower bound prints with its plus: {:?}", bound.value);
        assert!(seen.shows_row(&bound), "a lower bound whose figure the row prints with its plus is shown");
        let other = TipRow::new("Kills", TipValue::Figure("172,321".into())).about(super::Of::field("kills"));
        assert!(!seen.dated(&other) && !seen.shows_row(&other), "the same figure of another fact is neither a date nor shown");
    }

    #[test]
    fn a_card_drops_what_its_row_already_shows_in_full_and_with_nothing_left_is_bare() {
        use crate::value::Reason;
        let at = Rect::new(0.0, 0.0, 1.0, 1.0);
        let figure = |label: &str, value: &str| TipRow::new(label, TipValue::Figure(value.into()));
        let part = |label: &str, value: &str| TipRow::new(label, TipValue::Partial { figure: value.into(), reason: Reason::from("Part of this period was not recorded; its orders are left out."), bound: crate::value::Bound::Partial });
        let of = super::Of::field;
        let rows = vec![figure("Rank", "7").about(of("rank")), figure("Factories", "1,081").about(of("factories")), figure("Share", "12%").about(of("share")), part("Actions", "171").about(of("actions")), part("Played", "0:08:26").about(of("played")), figure("Joined", "1 Jan 1936").about(of("joined"))];
        let shown = |pairs: &[(&'static str, &str)]| pairs.iter().fold(super::Seen::new(), |seen, (field, value)| seen.with(if *field == "name" { super::Of::name() } else { of(field) }, *value));
        let drawn = shown(&[("name", "Nationalist Spain"), ("rank", "7"), ("factories", "1,081"), ("share", "12%"), ("actions", "171"), ("played", "0:08:26")]);
        let tip = Tooltip::new("Nationalist Spain", Some(100), rows.clone(), at).beyond(&drawn);
        let lines: Vec<(String, String)> = tip.lines().into_iter().map(|row| (row.label, row.value.printed().0)).collect();
        assert_eq!(lines, [("Joined".to_owned(), "1 Jan 1936".to_owned())], "the figures the row prints whole leave, and nothing is said about their state");
        assert!(tip.title_seen && tip.adds() && tip.heading().2.is_some(), "an hour the row's widget is not said to show stays");
        let cut = shown(&[("name", "Nationalist…"), ("factories", "1.08K")]);
        let kept = Tooltip::new("Nationalist Spain", Some(100), rows, at).beyond(&cut);
        assert!(!kept.title_seen && kept.lines().iter().any(|row| row.value.printed().0 == "1,081"), "a name or figure the row cuts or abbreviates stays, whole");
        let playing = || vec![figure("Playing", "0:30:22").about(of("playing"))];
        let said = Tooltip::new("Playing", Some(100), playing(), at).beyond(&shown(&[("name", "Playing"), ("playing", "0:30:22")]).at(100));
        assert!(!said.adds(), "a card that only repeats its mark at the hour its widget shows says nothing");
        assert_eq!((said.heading().2, said.lines().len()), (None, 0), "so it is bare: no hour line, no rows, only the action plate if the mark acts");
        let own = Tooltip::new("Playing", Some(64), playing(), at).beyond(&shown(&[("name", "Playing"), ("playing", "0:30:22")]).at(100));
        assert!(own.adds() && own.heading().2.is_some(), "a row's own hour is a fact its row does not show, so the card keeps it");
        let shown_at = Tooltip::new("Comintern", Some(100), vec![figure("Members", "7")], at).shown_at(100);
        assert_eq!((shown_at.heading().2, shown_at.lines().len()), (None, 1), "a card at the hour its widget shows drops only the hour line");
        assert!(Tooltip::new("Comintern", Some(64), Vec::new(), at).shown_at(100).heading().2.is_some(), "and keeps any other hour");
        let unnamed = Tooltip::new("Clock", None, vec![figure("Playing", "0:30:22")], at).beyond(&shown(&[("playing", "0:30:22")]));
        assert_eq!(unnamed.lines().len(), 1, "a line that names no fact is never taken for one by its words");
        let axis = |count: &str, share: &str, key: &str| figure("Axis", count).about(of("part").part(key)).aside(of("share").part(key), share);
        let shares = Tooltip::new("Eastern Poland", None, vec![axis("1,234", "49%", "axis"), axis("1,290", "51%", "allies")], at).beyond(&shown(&[]).with(of("share").part("axis"), "49%"));
        let said: Vec<String> = shares.lines().into_iter().map(|row| row.value.printed().0).collect();
        assert_eq!(said, ["1,234", "1,290 (51%)"], "a share the row prints leaves the count it qualifies, and one it does not print stays");
        let other = Tooltip::new("Clock", None, vec![figure("Divisions", "12").about(of("divisions")), figure("Brigades", "12").about(of("brigades"))], at).beyond(&shown(&[("divisions", "12")]));
        assert_eq!(other.lines().len(), 1, "a figure printed under another fact is a separate fact");
    }

    #[test]
    fn a_card_leaves_out_a_missing_value_and_never_says_its_reason() {
        use crate::value::{Bound, Reason};
        let why = "Political power spending is not available at this hour";
        let tip = Tooltip::new("Advisors", Some(100), vec![TipRow::new("PP Spent", TipValue::Partial { figure: "550".into(), reason: Reason::from(why), bound: Bound::Partial }), TipRow::new("Chief of Army", TipValue::NotRecorded(Reason::from(why)))], Rect::new(0.0, 0.0, 1.0, 1.0));
        let printed: Vec<_> = tip.lines().iter().map(|row| row.value.printed()).collect();
        assert_eq!(printed, [("550".to_owned(), false)], "a figure is shown as it is, and a missing value leaves its row out, with no words");
        assert_eq!(TipValue::Pending(Reason::from(why)).printed(), (crate::missing::BUSY.to_owned(), true));
        assert_eq!(TipValue::NotApplicable(Reason::label("Ongoing").unwrap()).printed(), (String::new(), true), "a value that does not apply is blank, never an app word");
        assert_eq!(TipValue::NotApplicable(Reason::from("No war is being fought at this hour")).printed(), (String::new(), true), "and never a sentence or None");
        assert_eq!(TipValue::NotRecorded(Reason::label("Before recording").unwrap()).printed(), (crate::missing::BLANK_VALUE.to_owned(), true), "a missing value never says why, however short");
    }

    #[test]
    fn a_card_says_each_thing_once_and_never_reads_a_value_for_its_label() {
        let at = Rect::new(0.0, 0.0, 1.0, 1.0);
        let row = |label: &str, value: &str| TipRow::new(label, TipValue::Figure(value.into()));
        let rows = vec![row("Artwork", "Laws").about(super::Of::name()), row("Category", "Laws"), row("Spent", "447"), row("Target", "Greater Italy"), row("Target", "Greater Italy"), row("Since", "Since 1 Jan 1936"), row("Stored", "0"), row("Need", "0"), row("Attacker", "German Reich"), row("Winner", "German Reich"), row("Signed", "Peace").at(10), row("Signed", "Peace").at(20)];
        let tip = Tooltip::new("Laws", Some(100), rows, at).sub(Some("Political Power".to_owned()));
        let lines: Vec<(String, String)> = tip.lines().into_iter().map(|row| (row.label, row.value.printed().0)).collect();
        let expected = [("Category", "Laws"), ("Spent", "447"), ("Target", "Greater Italy"), ("Since", "Since 1 Jan 1936"), ("Stored", "0"), ("Need", "0"), ("Attacker", "German Reich"), ("Winner", "German Reich"), ("Signed", "Peace"), ("Signed", "Peace")].map(|(label, value)| (label.to_owned(), value.to_owned()));
        assert_eq!(lines, expected, "a line that is the title's own fact and a row met before are left out; a value is never searched for its label, and equal figures under different labels or hours are separate facts");
        let named = Tooltip::new("Hellenic State", None, vec![row("Country", "Political Power").about(super::Of::sub())], at).sub(Some("Political Power".to_owned()));
        assert!(named.lines().is_empty(), "the subtitle's own fact is left out");
    }

    #[test]
    fn a_card_caps_each_list_folds_repeats_leaves_out_each_missing_field_and_shows_no_identities() {
        let at = Rect::new(0.0, 0.0, 1.0, 1.0);
        let text = |label: &str, value: &str| TipRow::new(label, TipValue::Text(value.into()));
        let missing = |label: &str| TipRow::new(label, TipValue::NotRecorded(crate::value::Reason::from("The game kept no record of this field at this hour")));
        let trait_row = |n: usize| TipRow { indent: true, ..text(&format!("Trait {n}"), "Gained") };
        let aircraft = super::Listed::of(["Fighter I", "Fighter I", "Fighter I", "Fighter I", "Fighter II", "Heavy Fighter I", "Naval Bomber I"].map(str::to_owned));
        let mut rows = vec![TipRow::new("Aircraft", TipValue::List(aircraft)), text("Prose", "Fighter I, Fighter II and others"), text("Content Identity", "news.135"), text("Good", "SWE_trade_ball_bearings"), missing("Attack"), missing("Defence"), text("Traits", "")];
        rows.extend((0..17).map(trait_row));
        let tip = Tooltip::new("Grenfell", None, rows, at);
        let lines: Vec<(String, String)> = tip.listed(3).into_iter().map(|row| (row.label, row.value.printed().0)).collect();
        assert_eq!(lines[0], ("Aircraft".to_owned(), "Fighter I \u{d7}4, Fighter II, Heavy Fighter I +1".to_owned()), "a list keeps three items, folds repeats and counts the rest after them");
        assert_eq!(lines[1], ("Prose".to_owned(), "Fighter I, Fighter II and others".to_owned()), "a text is never read as a list, whatever its commas");
        assert!(!lines.iter().any(|(_, value)| value.contains("news.135") || value.contains("SWE_trade")), "no identity reaches the card: {lines:?}");
        let traits: Vec<&(String, String)> = lines.iter().skip_while(|(label, _)| label != "Traits").skip(1).collect();
        assert_eq!(traits.len(), 4, "a run of seventeen lines keeps three and folds the rest into one list line: {traits:?}");
        assert_eq!(traits[3].1, "Trait 3, Trait 4, Trait 5 +11", "the folded line names what it holds as a list does, never a bare count");
        assert!(!lines.iter().any(|(label, _)| label == "Attack" || label == "Defence"), "each missing field leaves its row out: {lines:?}");
        assert!(!lines.iter().any(|(label, _)| label == "Not Recorded"), "and no line names what is missing");
        assert_eq!(Tooltip::new("t", None, vec![text("Price", "3.5K"), text("Ratio", "1.25")], at).lines().len(), 2, "a figure is never taken for an identity");
        let waiting = super::Of::field("column").part("waiting");
        let restated = Tooltip::new("Alicante", None, vec![text("Ships Waiting", "0").about(waiting.clone()), text("Ships waiting", "0").about(waiting), text("Repair Dockyards", "0")], at);
        let said: Vec<String> = restated.lines().into_iter().map(|row| row.label).collect();
        assert_eq!(said, ["Ships Waiting", "Repair Dockyards"], "a line about a fact the card already said, at the same value, is a repeat whatever its words");
    }

    #[test]
    fn a_cards_title_subtitle_and_hour_line_never_say_the_same_thing() {
        let at = Rect::new(0.0, 0.0, 1.0, 1.0);
        let hour = crate::date::HOUR_EPOCH + 24 * (365 * 1937 + 313);
        let dated = Tooltip::new(crate::date::format_day(hour), Some(hour), Vec::new(), at);
        assert_eq!(dated.heading(), (crate::date::format_date_time(hour), None, None), "a title that is the hour's own day takes the hour, and the hour line goes");
        let named = Tooltip::new("Northeastern Iberia", Some(hour), Vec::new(), at).sub(Some("Northeastern Iberia".to_owned()));
        assert_eq!(named.heading(), ("Northeastern Iberia".to_owned(), None, Some(crate::date::format_date_time(hour))), "a subtitle that repeats the title is dropped");
        let kept = Tooltip::new("Northeastern Iberia", None, Vec::new(), at).sub(Some("Air region".to_owned()));
        assert_eq!(kept.heading(), ("Northeastern Iberia".to_owned(), Some("Air region".to_owned()), None));
        let part = Tooltip::new("Japanese Puppet State", None, Vec::new(), at).sub(Some("Japan".to_owned()));
        assert_eq!(part.heading().1.as_deref(), Some("Japan"), "a subtitle is compared with the title whole, never searched for inside it");
    }

    #[test]
    fn a_row_names_its_own_hour_only_where_it_differs_from_the_heading() {
        let tip = Tooltip::new("Factories", Some(100), vec![TipRow::new("Ardenia", TipValue::Figure("133".into())).at(100), TipRow::new("Borvia", TipValue::Figure("92".into())).at(64), TipRow::new("Calder", TipValue::Figure("52".into()))], Rect::new(0.0, 0.0, 1.0, 1.0));
        assert_eq!(tip.rows.iter().map(|r| tip.row_hour(r)).collect::<Vec<_>>(), [None, Some(64), None]);
        let undated = Tooltip { hour: None, ..tip };
        assert_eq!(undated.rows.iter().map(|r| undated.row_hour(r)).collect::<Vec<_>>(), [Some(100), Some(64), None]);
    }

}
