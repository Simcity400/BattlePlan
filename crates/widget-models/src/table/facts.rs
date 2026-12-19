use std::borrow::Cow;
use std::cell::OnceCell;
use std::sync::Arc;

use widget_data::date::format_date_time;
use widget_data::format::{FormatOptions, format_text};
use widget_data::model::Paint;
use widget_data::tooltip::{TipRow, TipValue, Tone};
use widget_data::value::Reason;
use widget_data::{Art, Fact, Format, Formatted, Look, Ratio, Share, Shown, TextValue, Value};

use super::model::{Band, Figure, FlagList, HeadGroup, Icons, Kind, Mark as MarkCell, Restates, Segment, SortKey, Status, TableCell, TableModel, TipFigure, TipLine, Tone as CellTone, Who};
pub use crate::heat::matrix_facts::name_of;

pub const RANK: &str = "Rank";
pub const NONE: &str = "None";
pub const WON: &str = "Won";
pub const LOST: &str = "Lost";
pub const RATE: &str = "Win rate";
pub const DATE: &str = "Date";

pub fn incomplete(n: usize) -> String {
    if n == 1 { "The ranking is incomplete: 1 contender is not fully recorded.".to_owned() } else { format!("The ranking is incomplete: {n} contenders are not fully recorded.") }
}

pub fn contends(v: &Value) -> bool {
    matches!(v, Value::NotRecorded(_) | Value::Pending(_) | Value::Partial { bound: widget_data::Bound::AtLeast, .. })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Field {
    Value,
    Of,
    Prefix,
    Note,
    Sub,
    Item(u32),
    Won,
    Lost,
    Rate,
    A,
    B,
    Art(u32),
    Rank,
}

impl Field {
    pub fn name(self, column: &str) -> String {
        match self {
            Field::Value => column.to_owned(),
            Field::Of => format!("{column} of"),
            Field::Prefix => format!("{column} prefix"),
            Field::Note => format!("{column} note"),
            Field::Sub => format!("{column} sub"),
            Field::Item(k) => format!("{column} item {k}"),
            Field::Won => format!("{column} won"),
            Field::Lost => format!("{column} lost"),
            Field::Rate => format!("{column} rate"),
            Field::A => format!("{column} a"),
            Field::B => format!("{column} b"),
            Field::Art(k) => format!("{column} art {k}"),
            Field::Rank => "rank".to_owned(),
        }
    }
}

pub fn text_of(t: &TextValue) -> Formatted {
    format_text(t, &FormatOptions::default())
}

fn in_part(t: &TextValue) -> bool {
    matches!(t, TextValue::Partial { .. })
}

pub fn date_of(v: &Value) -> Formatted {
    let Some(text) = v.measured().and_then(|f| i32::try_from(f.trunc()).ok()).and_then(|h| widget_data::Text::new(format_date_time(h)).ok()) else {
        return widget_data::fact::printed(v, &Format::Integer);
    };
    let value = match v {
        Value::Partial { reason, bound, .. } => TextValue::Partial { text, reason: reason.clone(), bound: *bound },
        _ => TextValue::Known(text),
    };
    format_text(&value, &FormatOptions::default())
}

pub fn said(f: &Formatted) -> &str {
    &f.spoken
}

pub fn shown(f: &Formatted) -> Shown {
    Shown::of(f.look)
}

pub fn exact(f: &Formatted) -> bool {
    matches!(f.look, Look::Figure | Look::Zero)
}

enum Of<'a> {
    Figure(Fact<'a>),
    Rate(Share),
    Ready(Formatted),
}

pub struct Item<'a> {
    pub field: Field,
    pub label: Cow<'a, str>,
    of: Of<'a>,
    signed: bool,
    count: Option<u32>,
    word: Option<&'a str>,
    in_part: bool,
    text: OnceCell<Formatted>,
}

fn signed(mut f: Formatted) -> Formatted {
    for s in [&mut f.drawn, &mut f.unabbreviated, &mut f.exact, &mut f.spoken] {
        if !s.starts_with('+') {
            s.insert(0, '+');
        }
    }
    f
}

fn counted(mut f: Formatted, count: u32) -> Formatted {
    let mark = format!(" \u{d7}{count}");
    f.unabbreviated.push_str(&mark);
    f.exact.push_str(&mark);
    f.spoken.push_str(&mark);
    f
}

impl<'a> Item<'a> {
    fn new(field: Field, label: impl Into<Cow<'a, str>>, of: Of<'a>) -> Self {
        Item { field, label: label.into(), of, signed: false, count: None, word: None, in_part: false, text: OnceCell::new() }
    }

    fn worded(mut self, word: Option<&'a str>) -> Self {
        self.word = word;
        self
    }

    fn figure(field: Field, label: impl Into<Cow<'a, str>>, value: &'a Value, format: &'a Format) -> Self {
        Self::new(field, label, Of::Figure(Fact::new("", Cow::Borrowed(value), format)))
    }

    fn ready(field: Field, label: impl Into<Cow<'a, str>>, text: Formatted) -> Self {
        Self::new(field, label, Of::Ready(text))
    }

    fn word(field: Field, label: impl Into<Cow<'a, str>>, word: &str) -> Self {
        Self::ready(field, label, Formatted { look: Look::Figure, drawn: word.to_owned(), unabbreviated: word.to_owned(), exact: word.to_owned(), spoken: word.to_owned() })
    }

    pub fn value(&self) -> Option<&Value> {
        match &self.of {
            Of::Figure(f) => Some(f.value()),
            _ => None,
        }
    }

    pub fn ratio(&self) -> Option<&Value<Ratio>> {
        match &self.of {
            Of::Rate(s) => Some(s.value()),
            _ => None,
        }
    }

    pub fn fraction(&self) -> Option<f64> {
        match &self.of {
            Of::Rate(s) => s.fraction(),
            _ => None,
        }
    }

    fn read_in_part(mut self, on: bool) -> Self {
        self.in_part = on;
        self
    }

    pub fn partial(&self) -> bool {
        self.in_part
            || match &self.of {
            Of::Figure(f) => matches!(f.value(), Value::Partial { .. }),
            Of::Rate(s) => matches!(s.value(), Value::Partial { .. }),
            Of::Ready(_) => false,
        }
    }

    pub fn text(&self) -> &Formatted {
        let base = match &self.of {
            Of::Figure(f) => f.text(),
            Of::Rate(s) => s.text(),
            Of::Ready(t) => t,
        };
        let inapplicable = match &self.of {
            Of::Figure(f) => matches!(f.value(), Value::NotApplicable(_)),
            _ => base.look == Look::NotApplicable,
        };
        if let Some(word) = self.word.filter(|_| inapplicable) {
            return self.text.get_or_init(|| widget_data::fact::said_as(base, word));
        }
        let positive = self.signed && self.value().and_then(Value::measured).is_some_and(|m| !m.is_negative() && !m.is_zero());
        let count = self.count.filter(|&c| c != 1);
        if !positive && count.is_none() {
            return base;
        }
        self.text.get_or_init(|| {
            let base = if positive && !base.look.is_missing() { signed(base.clone()) } else { base.clone() };
            match count {
                Some(c) => counted(base, c),
                None => base,
            }
        })
    }

    pub fn shown(&self) -> Shown {
        shown(self.text())
    }

    pub fn count(&self) -> Option<u32> {
        self.count.filter(|&c| c != 1)
    }

    fn tip(&self, label: impl Into<String>) -> TipRow {
        TipRow::of(label, self.text())
    }

    fn row(&self) -> TipRow {
        self.tip(self.label.to_string())
    }
}

pub struct Figured<'a> {
    pub value: Item<'a>,
    pub of: Option<Item<'a>>,
    pub prefix: Option<Item<'a>>,
    pub note: Option<Item<'a>>,
    pub bar: Option<&'a Value>,
    pub paint: Option<Paint>,
    pub split: &'a [Segment],
    pub art: Option<&'a Art>,
    pub alert: bool,
    pub strong: bool,
    pub note_tone: CellTone,
    pub mark: Option<CellTone>,
    pub band: Option<Band>,
}

pub struct Listed<'a> {
    pub list: Item<'a>,
    pub items: Vec<Item<'a>>,
    pub arts: Vec<Option<&'a Art>>,
    pub icons: bool,
}

#[expect(clippy::large_enum_variant, reason = "one cell is composed at a time and read in place, so its facts stay unboxed")]
pub enum Shape<'a> {
    Blank,
    Figure(Box<Figured<'a>>),
    Text { value: Item<'a>, note: Option<Item<'a>>, who: Option<&'a Who>, status: Option<&'a Status> },
    List(Listed<'a>),
    Absent(Item<'a>),
    Date(Item<'a>, &'a Value),
    WinRate { won: Item<'a>, lost: Item<'a>, rate: Item<'a> },
    Pair { a: Item<'a>, b: Item<'a>, heads: (&'a str, &'a str), split: &'a [Segment] },
    Action(Item<'a>),
    Mark(&'a MarkCell),
}

pub struct CellFacts<'a> {
    pub column: usize,
    pub key: &'a str,
    pub label: &'a str,
    pub kind: Kind,
    look: &'a super::model::Look,
    pub shape: Shape<'a>,
    pub tips: &'a [TipLine],
    pub art: Vec<(Field, Arc<str>)>,
}

pub type Unshown<'u> = Option<&'u dyn Fn(&Art) -> Option<Arc<str>>>;

pub const DIFFERENCE: &str = "Difference";

fn out_of(value: &Item<'_>, of: &Item<'_>) -> Option<TipValue> {
    match (TipValue::of(value.text()), TipValue::of(of.text())) {
        (TipValue::Figure(a), TipValue::Figure(b)) => Some(TipValue::Figure(format!("{a} of {b}"))),
        (none @ TipValue::NotApplicable, TipValue::Figure(_)) => Some(none),
        _ => None,
    }
}

fn under(row: TipRow) -> TipRow {
    let value = match row.value {
        TipValue::Figure(b) => TipValue::Figure(format!("of {b}")),
        other => other,
    };
    TipRow { label: String::new(), value, indent: true, ..row }
}

fn list_text(items: &[Item<'_>], partial: Option<&Reason>, word: Option<&str>) -> Formatted {
    let joined = |f: fn(&Formatted) -> &str| items.iter().map(|i| f(i.text()).to_owned()).collect::<Vec<_>>().join(", ");
    let none = word.unwrap_or(NONE);
    let (exact, spoken) = if items.is_empty() { (none.to_owned(), none.to_owned()) } else { (joined(|f| &f.exact), joined(|f| &f.spoken)) };
    let drawn = if items.is_empty() { none.to_owned() } else { String::new() };
    if let Some(r) = partial {
        widget_data::missing::met_reason(r, None);
    }
    Formatted { look: Look::Figure, unabbreviated: drawn.clone(), drawn, exact, spoken }
}

pub fn inapplicable(look: &super::model::Look) -> &str {
    look.inapplicable.as_deref().unwrap_or(NONE)
}

pub fn heads(look: &super::model::Look) -> (&str, &str) {
    match &look.head {
        Some(HeadGroup::Pair(a, b)) => (a, b),
        _ => ("", ""),
    }
}

pub fn compose<'a>(model: &'a TableModel, row: usize, column: usize, unshown: Unshown<'_>) -> CellFacts<'a> {
    let col = &model.columns()[column];
    let look = model.look(column);
    let format = &col.format;
    let label: &'a str = &col.label;
    let mut art: Vec<(Field, Arc<str>)> = Vec::new();
    let unseen = |a: &Art| unshown.and_then(|f| f(a));
    let mut tips: &'a [TipLine] = &[];
    let word = Some(inapplicable(look));
    let cell = model.rows().cell(row, column);
    let heading = !cell.applies() && (model.heading(row) || model.rows().info(row).total);
    let shape = match cell {
        _ if heading => Shape::Blank,
        TableCell::Blank if look.kind == Kind::Mark => {
            let unmarked = match look.inapplicable.as_deref() {
                Some(word) => Formatted { look: Look::Figure, drawn: word.to_owned(), unabbreviated: word.to_owned(), exact: word.to_owned(), spoken: word.to_owned() },
                None => Formatted { look: Look::NotApplicable, drawn: String::new(), unabbreviated: String::new(), exact: String::new(), spoken: String::new() },
            };
            Shape::Text { value: Item::ready(Field::Value, label, unmarked), note: None, who: None, status: None }
        }
        TableCell::Blank | TableCell::Info(_) => Shape::Blank,
        TableCell::Figure(f) => {
            let f: &'a Figure = f;
            tips = &f.tips;
            let format = f.format.as_ref().unwrap_or(format);
            let mut value = Item::figure(Field::Value, f.tip_label.as_deref().unwrap_or(label), &f.value, format).worded(word);
            value.signed = matches!(look.kind, Kind::TwoWay | Kind::Shaded);
            let skill = (look.kind == Kind::Skill).then(|| f.art.as_ref().or(look.icon.as_ref())).flatten();
            art.extend(skill.and_then(unseen).map(|n| (Field::Art(0), n)));
            Shape::Figure(Box::new(Figured {
                value,
                of: f.of.as_ref().map(|o| Item::figure(Field::Of, label, o, format).worded(word)),
                prefix: f.prefix.as_ref().map(|p| Item::word(Field::Prefix, format!("{label} prefix"), p.as_str())),
                note: f.note.as_ref().map(|n| Item::word(Field::Note, if f.note_tone == CellTone::Plain { String::new() } else { format!("{label} {DIFFERENCE}") }, n.as_str())),
                bar: f.bar.as_ref(),
                paint: f.paint,
                split: &f.split,
                art: skill,
                alert: f.alert,
                strong: f.strong,
                note_tone: f.note_tone,
                mark: f.mark,
                band: f.band,
            }))
        }
        TableCell::Text(t, note) => Shape::Text { value: Item::ready(Field::Value, label, text_of(t)).worded(word).read_in_part(in_part(t)), note: note.as_ref().map(|n| Item::word(Field::Note, "", n.as_str())), who: None, status: None },
        TableCell::Who(w) => {
            art.extend(w.art.as_ref().and_then(unseen).map(|n| (Field::Art(0), n)));
            Shape::Text { value: Item::ready(Field::Value, label, name_of(&w.name)).read_in_part(in_part(&w.name)), note: w.note.as_ref().map(|n| Item::word(Field::Note, "", n.as_str())), who: Some(w), status: None }
        }
        TableCell::Status(s) => Shape::Text { value: Item::ready(Field::Value, label, text_of(&s.word)).worded(word).read_in_part(in_part(&s.word)), note: None, who: None, status: Some(s) },
        TableCell::Flags(FlagList::Listed(list, partial)) => {
            let items: Vec<Item<'a>> = list.iter().enumerate().map(|(k, w)| Item::ready(Field::Item(k as u32), label, name_of(&w.name)).read_in_part(in_part(&w.name))).collect();
            for (k, w) in list.iter().enumerate() {
                let name = match &w.art {
                    Some(a) => unseen(a),
                    None => unshown.map(|_| w.name.text().map_or_else(|| Arc::from("?"), |t| Arc::from(t.as_str()))),
                };
                art.extend(name.map(|n| (Field::Art(k as u32), n)));
            }
            Shape::List(Listed { list: Item::ready(Field::Value, label, list_text(&items, partial.as_ref(), word)), items, arts: list.iter().map(|w| w.art.as_ref()).collect(), icons: false })
        }
        TableCell::Icons(Icons::Listed(list, partial)) => {
            let items: Vec<Item<'a>> = list
                .iter()
                .enumerate()
                .map(|(k, i)| {
                    let mut item = Item::word(Field::Item(k as u32), label, i.name.as_str());
                    item.count = i.count;
                    item
                })
                .collect();
            for (k, i) in list.iter().enumerate() {
                art.extend(unseen(&i.art).map(|n| (Field::Art(k as u32), n)));
            }
            Shape::List(Listed { list: Item::ready(Field::Value, label, list_text(&items, partial.as_ref(), word)), items, arts: list.iter().map(|i| Some(&i.art)).collect(), icons: true })
        }
        TableCell::Flags(FlagList::Absent(v)) | TableCell::Icons(Icons::Absent(v)) => Shape::Absent(Item::figure(Field::Value, label, v, format).worded(word)),
        TableCell::Hour(v) => Shape::Date(Item::ready(Field::Value, if label.is_empty() { DATE } else { label }, date_of(v)).worded(word).read_in_part(matches!(v, Value::Partial { .. })), v),
        TableCell::WinRate(w) => Shape::WinRate {
            won: Item::figure(Field::Won, WON, &w.won, format),
            lost: Item::figure(Field::Lost, LOST, &w.lost, format),
            rate: Item::new(Field::Rate, RATE, Of::Rate(Share::new(w.rate.clone()))),
        },
        TableCell::Pair(p) => {
            let (la, lb) = heads(look);
            Shape::Pair { a: Item::figure(Field::A, format!("{label} ({la})"), &p.a, format).worded(word), b: Item::figure(Field::B, format!("{label} ({lb})"), &p.b, format).worded(word), heads: (la, lb), split: &p.split }
        }
        TableCell::Action(t) => Shape::Action(Item::word(Field::Value, label, t.as_str())),
        TableCell::Mark(m) => Shape::Mark(m),
    };
    CellFacts { column, key: &col.key, label, kind: look.kind, look, shape, tips, art }
}

pub fn mark_art(m: &MarkCell) -> Art {
    match m {
        MarkCell::Art(a) | MarkCell::Tile(a) => a.clone(),
        MarkCell::Glyph(g) => {
            let (handle, short) = match g {
                super::model::Glyph::Helmet => ("glyph:helmet", "H"),
                super::model::Glyph::Place => ("glyph:place", "P"),
                super::model::Glyph::Loss => ("glyph:loss", "L"),
                super::model::Glyph::Transfer => ("glyph:transfer", "T"),
            };
            Art::new(handle, short)
        }
    }
}

pub fn sort_key(cell: &TableCell) -> SortKey<'_> {
    match cell {
        TableCell::Figure(f) if f.value.is_absent() => SortKey::Value(&f.value),
        TableCell::Figure(f) => SortKey::Value(f.sort.as_ref().unwrap_or(&f.value)),
        TableCell::Text(t, _) => SortKey::Text(t),
        TableCell::Who(w) => SortKey::Text(&w.name),
        TableCell::Hour(v) => SortKey::Value(v),
        TableCell::WinRate(w) => SortKey::Rate(&w.rate),
        TableCell::Status(s) => SortKey::Text(&s.word),
        TableCell::Pair(p) => SortKey::Value(&p.a),
        _ => SortKey::None,
    }
}

pub fn unread(key: SortKey<'_>) -> bool {
    match key {
        SortKey::Value(v) => contends(v),
        SortKey::Rate(r) => matches!(r, Value::NotRecorded(_) | Value::Pending(_) | Value::Partial { bound: widget_data::Bound::AtLeast, .. }),
        SortKey::Text(t) => matches!(t, TextValue::NotRecorded(_) | TextValue::Pending(_)),
        SortKey::None => false,
    }
}

fn tip_tone(t: CellTone) -> Tone {
    match t {
        CellTone::Accent => Tone::Accent,
        CellTone::Warning => Tone::Warning,
        CellTone::Positive => Tone::Positive,
        CellTone::Negative => Tone::Negative,
        CellTone::Grey | CellTone::Muted => Tone::Muted,
        CellTone::Plain | CellTone::Secondary => Tone::Default,
    }
}

fn named_art(mut row: TipRow, art: Option<&Art>) -> TipRow {
    if let Some(art) = art.filter(|a| a.why_missing().is_none()) {
        if let TipValue::Figure(name) = row.value {
            row.value = TipValue::Text(name);
        }
        row.art = Some(art.clone());
    }
    row
}

pub const FACT_COLUMN: &str = "column";

pub fn column_fact(column: &str) -> widget_data::tooltip::Of {
    item_fact(column, Field::Value)
}

pub fn item_fact(column: &str, field: Field) -> widget_data::tooltip::Of {
    widget_data::tooltip::Of::field(FACT_COLUMN).part(field.name(column))
}

pub fn tip_line(line: &TipLine) -> TipRow {
    let printed = match &line.figure {
        TipFigure::Value(v, f) => widget_data::fact::printed(v, f),
        TipFigure::Text(t) => text_of(t),
    };
    let tone = match &line.figure {
        TipFigure::Value(v, _) if matches!(line.tone, Tone::Positive | Tone::Negative) => line.tone.for_amount(v),
        _ => line.tone,
    };
    let mut row = TipRow::of(line.label.to_string(), &printed).tone(tone);
    if let TipFigure::Value(v, Format::Date) = &line.figure
        && let Some(hour) = v.measured().and_then(|h| i32::try_from(h.trunc()).ok())
    {
        row = row.dated(hour);
    }
    match &line.restates {
        Some(Restates::Column(column)) => row = row.about(column_fact(column)),
        Some(Restates::Note(column)) => row = row.about(item_fact(column, Field::Note)),
        Some(Restates::Sub) => row = row.about(widget_data::tooltip::Of::sub()),
        None => {}
    }
    if line.indent && let Some(icon) = line.art.as_ref().filter(|art| !art.is_flag()) {
        row = row.label_icon(Some(icon));
    } else {
        row = named_art(row, line.art.as_ref());
    }
    row.indent = line.indent;
    row.divider = line.divider;
    row.strong = line.strong;
    row
}

fn with<'s>(items: impl IntoIterator<Item = Option<&'s str>>, by: &str) -> String {
    items.into_iter().flatten().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(by)
}

impl CellFacts<'_> {
    pub fn items(&self) -> Vec<&Item<'_>> {
        match &self.shape {
            Shape::Blank | Shape::Mark(_) => Vec::new(),
            Shape::Figure(f) => [f.prefix.as_ref(), Some(&f.value), f.of.as_ref(), f.note.as_ref()].into_iter().flatten().collect(),
            Shape::Text { value, note, .. } => [Some(value), note.as_ref()].into_iter().flatten().collect(),
            Shape::List(l) => std::iter::once(&l.list).chain(&l.items).collect(),
            Shape::Absent(i) | Shape::Date(i, _) | Shape::Action(i) => vec![i],
            Shape::WinRate { won, lost, rate } => vec![won, lost, rate],
            Shape::Pair { a, b, .. } => vec![a, b],
        }
    }

    pub fn item(&self, field: Field) -> Option<&Item<'_>> {
        self.items().into_iter().find(|i| i.field == field)
    }

    pub fn speech(&self) -> String {
        let body = match &self.shape {
            Shape::Blank => String::new(),
            Shape::Mark(m) => mark_art(m).short.to_string(),
            Shape::Figure(f) => {
                let value = match &f.of {
                    Some(of) if !of.text().look.is_missing() && !f.value.text().look.is_missing() => format!("{} of {}", said(f.value.text()), said(of.text())),
                    _ => said(f.value.text()).to_owned(),
                };
                let value = with([f.prefix.as_ref().map(|p| said(p.text())), Some(&value)], " ");
                with([Some(value.as_str()), f.note.as_ref().map(|n| said(n.text()))], ", ")
            }
            Shape::Text { value, note, .. } => with([Some(said(value.text())), note.as_ref().map(|n| said(n.text()))], ", "),
            Shape::List(l) => said(l.list.text()).to_owned(),
            Shape::Absent(i) | Shape::Date(i, _) | Shape::Action(i) => said(i.text()).to_owned(),
            Shape::WinRate { won, lost, rate } => {
                let (w, l, r) = (said(won.text()), said(lost.text()), said(rate.text()));
                let parts = [(!w.is_empty()).then(|| format!("{w} won")), (!l.is_empty()).then(|| format!("{l} lost")), (!r.is_empty()).then(|| format!("win rate {r}"))];
                parts.into_iter().flatten().collect::<Vec<_>>().join(", ")
            }
            Shape::Pair { a, b, heads: (la, lb), .. } => {
                let (a, b) = (said(a.text()), said(b.text()));
                [(!a.is_empty()).then(|| format!("{la} {a}")), (!b.is_empty()).then(|| format!("{lb} {b}"))].into_iter().flatten().collect::<Vec<_>>().join(", ")
            }
        };
        body
    }

    pub fn copy(&self) -> String {
        match &self.shape {
            Shape::Blank | Shape::Mark(_) => String::new(),
            Shape::Figure(f) => {
                let value = match &f.of {
                    Some(of) => widget_data::missing::slashed(said(f.value.text()), said(of.text())),
                    None => said(f.value.text()).to_owned(),
                };
                with([f.prefix.as_ref().map(|p| said(p.text())), Some(&value), f.note.as_ref().map(|n| said(n.text()))], " ")
            }
            Shape::Text { value, note, .. } => with([Some(said(value.text())), note.as_ref().map(|n| said(n.text()))], " "),
            Shape::List(l) => said(l.list.text()).to_owned(),
            Shape::Absent(i) | Shape::Date(i, _) | Shape::Action(i) => said(i.text()).to_owned(),
            Shape::WinRate { won, lost, rate } => {
                let (w, l, r) = (said(won.text()), said(lost.text()), said(rate.text()));
                let counts = if w.is_empty() || l.is_empty() { String::new() } else { format!("{w}\u{2013}{l}") };
                let rate = (!r.is_empty()).then(|| format!("{} {r}", RATE.to_lowercase()));
                with([Some(counts.as_str()), rate.as_deref()], ", ")
            }
            Shape::Pair { a, b, .. } => with([Some(said(a.text())), Some(said(b.text()))], " / "),
        }
    }

    pub fn tip_rows(&self, focus: bool, title: &str, whole: bool) -> Vec<TipRow> {
        // An alternate label adds meaning even when the amount fits (e.g. agreed vs delivered).
        let whole = whole && !matches!(&self.shape, Shape::Figure(f) if f.value.label != self.label);
        let focused = |r: TipRow| if focus { r.strong() } else { r };
        let amount = |item: &Item<'_>, mark| {
            let Some(value) = item.value() else { return Tone::Default };
            if focus && value.is_nothing() {
                Tone::Default
            } else if self.look.balance {
                Tone::balance(value)
            } else {
                tip_tone(mark).for_amount(value)
            }
        };
        let said = |i: &Item<'_>| !whole || i.partial() || i.text().look.is_missing();
        let row = |i: &Item<'_>| said(i).then(|| i.row().about(item_fact(self.key, i.field)));
        let note = |i: &Item<'_>| said(i).then(|| TipRow { indent: i.label.is_empty(), ..i.row().about(item_fact(self.key, i.field)) });
        let mut rows = Vec::new();
        let mut tips = Vec::new();
        match &self.shape {
            Shape::Blank | Shape::Mark(_) | Shape::Action(_) => {}
            Shape::Figure(f) => {
                rows.extend(f.prefix.as_ref().and_then(row));
                let mark = if f.alert { CellTone::Negative } else { f.mark.unwrap_or(self.look.tone) };
                let figure = |r: TipRow| focused(r.tone(amount(&f.value, mark)).label_icon(f.art));
                match f.of.as_ref().filter(|of| said(&f.value) || said(of)) {
                    Some(of) => match out_of(&f.value, of) {
                        Some(both) => rows.push(figure(TipRow::new(f.value.label.to_string(), both))),
                        None => {
                            rows.extend(row(&f.value).map(figure));
                            if !f.value.text().look.is_missing() {
                                rows.extend(row(of).map(under));
                            }
                        }
                    },
                    None => rows.extend(row(&f.value).map(figure)),
                }
                rows.extend(f.note.as_ref().and_then(note).map(|r| r.tone(tip_tone(f.note_tone))));
                tips.extend(self.tips.iter().map(tip_line));
            }
            Shape::Text { value, note: n, who, status } => {
                let t = value.text();
                if said(value) && (!exact(t) || t.drawn != title) {
                    let art = who.and_then(|w| w.art.as_ref());
                    let ink = tip_tone(status.map_or(self.look.tone, |s| s.tone));
                    let row = value.row().about(item_fact(self.key, value.field)).tone(ink);
                    rows.push(focused(named_art(row, art)));
                }
                rows.extend(n.as_ref().and_then(note));
            }
            Shape::List(l) => {
                for i in l.items.iter().filter(|i| said(i)) {
                    let first = rows.is_empty();
                    let mut row = i.tip(if first { self.label } else { "" }).about(item_fact(self.key, i.field));
                    if let [art] = l.arts.as_slice() {
                        row = named_art(row, *art);
                    }
                    row.indent = !first;
                    rows.push(row);
                }
                if l.items.is_empty() && !whole {
                    rows.push(TipRow::new(self.label, TipValue::Figure(l.list.text().exact.clone())));
                }
            }
            Shape::Absent(i) | Shape::Date(i, _) => rows.extend(row(i).map(focused)),
            // The battle counts have their own columns and their own visibility.
            Shape::WinRate { rate, .. } => rows.extend(row(rate).map(focused)),
            Shape::Pair { a, b, heads: (left, right), .. } if (said(a) || said(b)) && exact(a.text()) && exact(b.text()) => {
                let heads = [left.to_string(), right.to_string()];
                let values = [a.text().unabbreviated.clone(), b.text().unabbreviated.clone()];
                let tones = [a, b].map(|item| amount(item, self.look.tone));
                rows.push(focused(TipRow::new(self.label, TipValue::Comparison { heads, values, tones })));
            }
            Shape::Pair { a, b, .. } => rows.extend([a, b].into_iter().filter_map(|i| row(i).map(|r| focused(r.tone(amount(i, self.look.tone)))))),
        }
        let fact = column_fact(self.key);
        rows.into_iter().map(|row| if row.of.is_some() { row } else { row.about(fact.clone()) }).chain(tips).collect()
    }
}

pub fn rank_row(rank: u32, unranked: Option<&str>) -> Option<TipRow> {
    match (rank, unranked) {
        (_, Some(_)) => Some(TipRow::new(RANK, TipValue::NotApplicable)),
        (0, None) => None,
        (n, None) => Some(TipRow::new(RANK, TipValue::Figure(n.to_string()))),
    }
}
