use std::borrow::Cow;
use std::cell::OnceCell;
use std::sync::Arc;

use widget_core::art::ART_UNSHOWN;
use widget_core::date::format_date_time;
use widget_core::format::{FormatOptions, NOT_APPLICABLE_LABEL, format_text};
use widget_core::model::Paint;
use widget_core::tooltip::{EXACT_VALUE, TipRow, TipValue, Tone};
use widget_core::value::Reason;
use widget_core::{Art, Fact, Fixed, Format, Formatted, Look, Ratio, Share, Shown, TextValue, Value};

use crate::model::{Figure, FlagList, HeadGroup, Icons, Kind, Mark as MarkCell, Segment, SortKey, Status, StockForm, TableCell, TableModel, TipFigure, TipLine, TipTone, Who};

pub const RANK: &str = "Rank";
pub const PICTURE: &str = "Picture";
pub const NONE: &str = "None";
pub const PRODUCED: &str = "Produced";
pub const NEEDED: &str = "Needed";
pub const BALANCE: &str = "Balance";
pub const WON: &str = "Won";
pub const LOST: &str = "Lost";
pub const RATE: &str = "Win rate";
pub const DATE: &str = "Date";
pub const SUM: &[Field] = &[Field::Produced, Field::Need, Field::Balance];

pub fn incomplete(n: usize) -> String {
    if n == 1 { "The ranking is incomplete: 1 contender is not fully recorded.".to_owned() } else { format!("The ranking is incomplete: {n} contenders are not fully recorded.") }
}

pub fn contends(v: &Value) -> bool {
    matches!(v, Value::NotRecorded(_) | Value::Pending(_) | Value::Partial { bound: widget_core::Bound::AtLeast, .. })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Field {
    Value,
    Of,
    Prefix,
    Note,
    Item(u32),
    Won,
    Lost,
    Rate,
    Produced,
    Need,
    Balance,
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
            Field::Item(k) => format!("{column} item {k}"),
            Field::Won => format!("{column} won"),
            Field::Lost => format!("{column} lost"),
            Field::Rate => format!("{column} rate"),
            Field::Produced => format!("{column} produced"),
            Field::Need => format!("{column} need"),
            Field::Balance => format!("{column} balance"),
            Field::A => format!("{column} a"),
            Field::B => format!("{column} b"),
            Field::Art(k) => format!("{column} art {k}"),
            Field::Rank => "rank".to_owned(),
        }
    }
}

pub fn name_of(t: &TextValue) -> Formatted {
    format_text(t, &FormatOptions { figure: Some("Name"), ..FormatOptions::default() })
}

pub fn text_of(t: &TextValue) -> Formatted {
    format_text(t, &FormatOptions::default())
}

pub fn date_of(v: &Value) -> Formatted {
    match v.measured().and_then(|f| i32::try_from(f.trunc()).ok()) {
        Some(h) => {
            let text = format_date_time(h);
            let at = |look: Look, spoken: String, r: &Reason| Formatted { look, drawn: text.clone(), exact: text.clone(), spoken, reason: Some(r.clone()) };
            match v {
                Value::Partial { reason, bound: widget_core::Bound::AtLeast, .. } => at(Look::AtLeast, format!("at least {text}, partial: {reason}"), reason),
                Value::Partial { reason, .. } => at(Look::Partial, format!("{text}, partial: {reason}"), reason),
                _ => Formatted { look: Look::Figure, drawn: text.clone(), exact: text.clone(), spoken: text, reason: None },
            }
        }
        None => widget_core::fact::printed(v, &Format::Integer),
    }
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
    text: OnceCell<Formatted>,
}

fn signed(mut f: Formatted) -> Formatted {
    for s in [&mut f.drawn, &mut f.exact, &mut f.spoken] {
        if !s.starts_with('+') {
            s.insert(0, '+');
        }
    }
    f
}

fn counted(mut f: Formatted, count: u32) -> Formatted {
    let mark = format!(" \u{d7}{count}");
    f.exact.push_str(&mark);
    match f.spoken.find(", partial:") {
        Some(at) => f.spoken.insert_str(at, &mark),
        None => f.spoken.push_str(&mark),
    }
    f
}

impl<'a> Item<'a> {
    fn new(field: Field, label: impl Into<Cow<'a, str>>, of: Of<'a>) -> Self {
        Item { field, label: label.into(), of, signed: false, count: None, text: OnceCell::new() }
    }

    fn figure(field: Field, label: impl Into<Cow<'a, str>>, value: &'a Value, format: &'a Format) -> Self {
        Self::new(field, label, Of::Figure(Fact::new("", Cow::Borrowed(value), format)))
    }

    fn ready(field: Field, label: impl Into<Cow<'a, str>>, text: Formatted) -> Self {
        Self::new(field, label, Of::Ready(text))
    }

    fn word(field: Field, label: impl Into<Cow<'a, str>>, word: &str) -> Self {
        Self::ready(field, label, Formatted { look: Look::Figure, drawn: word.to_owned(), exact: word.to_owned(), spoken: word.to_owned(), reason: None })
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

    pub fn text(&self) -> &Formatted {
        let positive = self.signed && self.value().and_then(Value::measured).is_some_and(|m| !m.is_negative() && !m.is_zero());
        let count = self.count.filter(|&c| c != 1);
        match &self.of {
            Of::Figure(f) if !positive && count.is_none() => f.text(),
            Of::Rate(s) if count.is_none() => s.text(),
            Of::Ready(t) if count.is_none() => t,
            of => self.text.get_or_init(|| {
                let base = match of {
                    Of::Figure(f) => f.text().clone(),
                    Of::Rate(s) => s.text().clone(),
                    Of::Ready(t) => t.clone(),
                };
                let base = if positive && !base.look.is_missing() { signed(base) } else { base };
                match count {
                    Some(c) => counted(base, c),
                    None => base,
                }
            }),
        }
    }

    pub fn shown(&self) -> Shown {
        shown(self.text())
    }

    pub fn count(&self) -> Option<u32> {
        self.count.filter(|&c| c != 1)
    }

    fn tip(&self, label: impl Into<String>) -> TipRow {
        TipRow::new(label, TipValue::of(self.text()))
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
    Stock { form: StockForm, operands: Vec<Item<'a>>, ranked: Option<Item<'a>>, ai: bool, share: Option<Fixed> },
    Pair { a: Item<'a>, b: Item<'a>, heads: (&'a str, &'a str), split: &'a [Segment] },
    Action(Item<'a>),
    Mark(&'a MarkCell),
}

pub struct CellFacts<'a> {
    pub column: usize,
    pub key: &'a str,
    pub label: &'a str,
    pub kind: Kind,
    pub shape: Shape<'a>,
    pub tips: &'a [TipLine],
    pub art: Vec<(Field, Arc<str>)>,
}

pub type Unshown<'u> = Option<&'u dyn Fn(&Art) -> Option<Arc<str>>>;

fn note_label(label: &str) -> String {
    if label.is_empty() { "Note".to_owned() } else { format!("{label} note") }
}

fn list_text(items: &[Item<'_>], partial: Option<&Reason>) -> Formatted {
    let joined = |f: fn(&Formatted) -> &str| items.iter().map(|i| f(i.text()).to_owned()).collect::<Vec<_>>().join(", ");
    let (exact, spoken) = if items.is_empty() { (NONE.to_owned(), NONE.to_owned()) } else { (joined(|f| &f.exact), joined(|f| &f.spoken)) };
    let drawn = if items.is_empty() { NOT_APPLICABLE_LABEL.to_owned() } else { String::new() };
    match partial {
        Some(r) => Formatted { look: Look::Partial, drawn, spoken: format!("{spoken}, partial: {r}"), exact, reason: Some(r.clone()) },
        None => Formatted { look: Look::Figure, drawn, exact, spoken, reason: None },
    }
}

pub fn heads(look: &crate::model::Look) -> (&str, &str) {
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
    let shape = match model.rows().cell(row, column) {
        TableCell::Blank | TableCell::Info(_) => Shape::Blank,
        TableCell::Figure(f) => {
            let f: &'a Figure = f;
            tips = &f.tips;
            let mut value = Item::figure(Field::Value, label, &f.value, format);
            value.signed = matches!(look.kind, Kind::TwoWay | Kind::Shaded);
            let skill = (look.kind == Kind::Skill).then(|| f.art.as_ref().or(look.icon.as_ref())).flatten();
            art.extend(skill.and_then(unseen).map(|n| (Field::Art(0), n)));
            Shape::Figure(Box::new(Figured {
                value,
                of: f.of.as_ref().map(|o| Item::figure(Field::Of, format!("{label} (of)"), o, format)),
                prefix: f.prefix.as_ref().map(|p| Item::word(Field::Prefix, format!("{label} prefix"), p.as_str())),
                note: f.note.as_ref().map(|n| Item::word(Field::Note, note_label(label), n.as_str())),
                bar: f.bar.as_ref(),
                paint: f.paint,
                split: &f.split,
                art: skill,
                alert: f.alert,
                strong: f.strong,
            }))
        }
        TableCell::Text(t, note) => Shape::Text { value: Item::ready(Field::Value, label, text_of(t)), note: note.as_ref().map(|n| Item::word(Field::Note, note_label(label), n.as_str())), who: None, status: None },
        TableCell::Who(w) => {
            art.extend(w.art.as_ref().and_then(unseen).map(|n| (Field::Art(0), n)));
            Shape::Text { value: Item::ready(Field::Value, label, name_of(&w.name)), note: w.note.as_ref().map(|n| Item::word(Field::Note, note_label(label), n.as_str())), who: Some(w), status: None }
        }
        TableCell::Status(s) => Shape::Text { value: Item::ready(Field::Value, label, text_of(&s.word)), note: None, who: None, status: Some(s) },
        TableCell::Flags(FlagList::Listed(list, partial)) => {
            let items: Vec<Item<'a>> = list.iter().enumerate().map(|(k, w)| Item::ready(Field::Item(k as u32), label, name_of(&w.name))).collect();
            for (k, w) in list.iter().enumerate() {
                let name = match &w.art {
                    Some(a) => unseen(a),
                    None => unshown.map(|_| w.name.text().map_or_else(|| Arc::from("?"), |t| Arc::from(t.as_str()))),
                };
                art.extend(name.map(|n| (Field::Art(k as u32), n)));
            }
            Shape::List(Listed { list: Item::ready(Field::Value, label, list_text(&items, partial.as_ref())), items, arts: list.iter().map(|w| w.art.as_ref()).collect(), icons: false })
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
            Shape::List(Listed { list: Item::ready(Field::Value, label, list_text(&items, partial.as_ref())), items, arts: list.iter().map(|i| Some(&i.art)).collect(), icons: true })
        }
        TableCell::Flags(FlagList::Absent(v)) | TableCell::Icons(Icons::Absent(v)) => Shape::Absent(Item::figure(Field::Value, label, v, format)),
        TableCell::Hour(v) => Shape::Date(Item::ready(Field::Value, if label.is_empty() { DATE } else { label }, date_of(v)), v),
        TableCell::WinRate(w) => Shape::WinRate {
            won: Item::figure(Field::Won, WON, &w.won, format),
            lost: Item::figure(Field::Lost, LOST, &w.lost, format),
            rate: Item::new(Field::Rate, RATE, Of::Rate(Share::new(w.rate.clone()))),
        },
        TableCell::Stock(s) => {
            let form = match look.kind {
                Kind::Stock(form) => form,
                _ => StockForm::Sum,
            };
            let produced = || Item::figure(Field::Produced, PRODUCED, &s.produced, format);
            let balance = || Item::figure(Field::Balance, BALANCE, &s.balance, format);
            let operands = match (form, s.ai) {
                (StockForm::Sum, false) => vec![produced(), Item::figure(Field::Need, NEEDED, &s.need, format), balance()],
                (StockForm::Sum | StockForm::Balance, true) => vec![produced()],
                (StockForm::Balance | StockForm::Net, _) => vec![balance()],
            };
            let ranked = (!operands.iter().any(|o| o.field == Field::Balance)).then(balance);
            Shape::Stock { form, operands, ranked, ai: s.ai, share: s.share }
        }
        TableCell::Pair(p) => {
            let (la, lb) = heads(look);
            Shape::Pair { a: Item::figure(Field::A, format!("{label} ({la})"), &p.a, format), b: Item::figure(Field::B, format!("{label} ({lb})"), &p.b, format), heads: (la, lb), split: &p.split }
        }
        TableCell::Action(t) => Shape::Action(Item::word(Field::Value, label, t.as_str())),
        TableCell::Mark(m) => Shape::Mark(m),
    };
    CellFacts { column, key: &col.key, label, kind: look.kind, shape, tips, art }
}

pub fn mark_art(m: &MarkCell) -> Art {
    match m {
        MarkCell::Art(a) | MarkCell::Tile(a) => a.clone(),
        MarkCell::Glyph(g) => {
            let (handle, short) = match g {
                crate::model::Glyph::Helmet => ("glyph:helmet", "H"),
                crate::model::Glyph::Place => ("glyph:place", "P"),
                crate::model::Glyph::Loss => ("glyph:loss", "L"),
                crate::model::Glyph::Transfer => ("glyph:transfer", "T"),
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
        TableCell::Stock(s) => SortKey::Value(&s.balance),
        TableCell::Status(s) => SortKey::Text(&s.word),
        TableCell::Pair(p) => SortKey::Value(&p.a),
        _ => SortKey::None,
    }
}

pub fn unread(key: SortKey<'_>) -> bool {
    match key {
        SortKey::Value(v) => contends(v),
        SortKey::Rate(r) => matches!(r, Value::NotRecorded(_) | Value::Pending(_) | Value::Partial { bound: widget_core::Bound::AtLeast, .. }),
        SortKey::Text(t) => matches!(t, TextValue::NotRecorded(_) | TextValue::Pending(_)),
        SortKey::None => false,
    }
}

fn tip_tone(t: TipTone) -> Tone {
    match t {
        TipTone::Default => Tone::Default,
        TipTone::Positive => Tone::Positive,
        TipTone::Negative => Tone::Negative,
        TipTone::Muted => Tone::Muted,
    }
}

pub fn tip_line(line: &TipLine) -> TipRow {
    let value = match &line.figure {
        TipFigure::Value(v, f) => TipValue::of(&widget_core::fact::printed(v, f)),
        TipFigure::Text(t) => TipValue::of(&text_of(t)),
    };
    let mut row = TipRow::new(line.label.to_string(), value).tone(tip_tone(line.tone));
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
            Shape::Stock { operands, ranked, .. } => operands.iter().chain(ranked).collect(),
            Shape::Pair { a, b, .. } => vec![a, b],
        }
    }

    pub fn item(&self, field: Field) -> Option<&Item<'_>> {
        self.items().into_iter().find(|i| i.field == field)
    }

    fn pictures(&self) -> String {
        self.art.iter().map(|(_, a)| format!("{a} {ART_UNSHOWN}")).collect::<Vec<_>>().join(", ")
    }

    pub fn speech(&self) -> String {
        let body = match &self.shape {
            Shape::Blank => String::new(),
            Shape::Mark(m) => mark_art(m).short.to_string(),
            Shape::Figure(f) => {
                let value = match &f.of {
                    Some(of) => format!("{} of {}", said(f.value.text()), said(of.text())),
                    None => said(f.value.text()).to_owned(),
                };
                let value = with([f.prefix.as_ref().map(|p| said(p.text())), Some(&value)], " ");
                with([Some(value.as_str()), f.note.as_ref().map(|n| said(n.text()))], ", ")
            }
            Shape::Text { value, note, .. } => with([Some(said(value.text())), note.as_ref().map(|n| said(n.text()))], ", "),
            Shape::List(l) => said(l.list.text()).to_owned(),
            Shape::Absent(i) | Shape::Date(i, _) | Shape::Action(i) => said(i.text()).to_owned(),
            Shape::WinRate { won, lost, rate } => format!("{} won, {} lost, win rate {}", said(won.text()), said(lost.text()), said(rate.text())),
            Shape::Stock { operands, ranked, .. } => operands.iter().chain(ranked).map(|o| format!("{} {}", o.label.to_lowercase(), said(o.text()))).collect::<Vec<_>>().join(", "),
            Shape::Pair { a, b, heads: (la, lb), .. } => format!("{la} {}, {lb} {}", said(a.text()), said(b.text())),
        };
        with([Some(body.as_str()), Some(&self.pictures())], ", ")
    }

    pub fn copy(&self) -> String {
        match &self.shape {
            Shape::Blank | Shape::Mark(_) => String::new(),
            Shape::Figure(f) => {
                let value = match &f.of {
                    Some(of) => format!("{} / {}", said(f.value.text()), said(of.text())),
                    None => said(f.value.text()).to_owned(),
                };
                with([f.prefix.as_ref().map(|p| said(p.text())), Some(&value), f.note.as_ref().map(|n| said(n.text()))], " ")
            }
            Shape::Text { value, note, .. } => with([Some(said(value.text())), note.as_ref().map(|n| said(n.text()))], " "),
            Shape::List(l) => said(l.list.text()).to_owned(),
            Shape::Absent(i) | Shape::Date(i, _) | Shape::Action(i) => said(i.text()).to_owned(),
            Shape::WinRate { won, lost, rate } => format!("{}\u{2013}{}, {} {}", said(won.text()), said(lost.text()), RATE.to_lowercase(), said(rate.text())),
            Shape::Stock { operands, .. } => match operands.as_slice() {
                [p, n, b] => format!("{} \u{2212} {} = {}", said(p.text()), said(n.text()), said(b.text())),
                other => other.iter().map(|o| said(o.text())).collect::<Vec<_>>().join(", "),
            },
            Shape::Pair { a, b, .. } => format!("{} / {}", said(a.text()), said(b.text())),
        }
    }

    pub fn tip_rows(&self, focus: bool, title: &str) -> Vec<TipRow> {
        let tone = |r: TipRow| if focus { r.tone(Tone::Positive) } else { r };
        let mut rows = Vec::new();
        match &self.shape {
            Shape::Blank | Shape::Mark(_) | Shape::Action(_) => {}
            Shape::Figure(f) => {
                let t = f.value.text();
                if focus && exact(t) && t.exact != t.drawn {
                    rows.push(TipRow::new(EXACT_VALUE, TipValue::Exact(t.exact.clone())));
                }
                rows.extend(f.prefix.as_ref().map(Item::row));
                rows.push(tone(f.value.row()));
                rows.extend(f.of.as_ref().map(Item::row));
                rows.extend(f.note.as_ref().map(Item::row));
                rows.extend(self.tips.iter().map(tip_line));
            }
            Shape::Text { value, note, .. } => {
                let t = value.text();
                if !exact(t) || t.drawn != title {
                    rows.push(tone(value.row()));
                }
                rows.extend(note.as_ref().map(Item::row));
            }
            Shape::List(l) => {
                for (k, i) in l.items.iter().enumerate() {
                    let mut row = i.tip(if k == 0 { self.label } else { "" });
                    row.indent = k > 0;
                    rows.push(row);
                }
                if l.items.is_empty() || !exact(l.list.text()) {
                    let t = l.list.text();
                    let value = match t.look {
                        Look::Partial => TipValue::Partial { exact: if l.items.is_empty() { NONE.to_owned() } else { format!("{} listed", l.items.len()) }, reason: t.reason.as_ref().map(|r| r.as_str().to_owned()).unwrap_or_default() },
                        _ => TipValue::Exact(t.exact.clone()),
                    };
                    rows.push(TipRow::new(self.label, value));
                }
            }
            Shape::Absent(i) | Shape::Date(i, _) => rows.push(tone(i.row())),
            Shape::WinRate { won, lost, rate } => rows.extend([won.row(), lost.row(), tone(rate.row())]),
            Shape::Stock { operands, ranked, .. } => {
                rows.extend(operands.iter().map(Item::row));
                rows.extend(ranked.iter().map(Item::row));
                if let Some(last) = rows.pop() {
                    rows.push(tone(last));
                }
            }
            Shape::Pair { a, b, .. } => rows.extend([a.row(), b.row()]),
        }
        rows.extend(self.art.iter().map(|(_, a)| TipRow::new(PICTURE, TipValue::NotRecorded(format!("{a} {ART_UNSHOWN}")))));
        rows
    }
}

pub fn rank_row(rank: u32, unranked: Option<&str>) -> Option<TipRow> {
    match (rank, unranked) {
        (_, Some(why)) => Some(TipRow::new(RANK, TipValue::NotApplicable(why.to_owned()))),
        (0, None) => None,
        (n, None) => Some(TipRow::new(RANK, TipValue::Exact(n.to_string()))),
    }
}
