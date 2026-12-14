use std::borrow::Cow;
use std::sync::Arc;

use widget_data::date::format_day;
use widget_data::tooltip::Of;

pub const FACT_DATE: &str = "date";
pub const FACT_PLACE: &str = "place";
pub const FACT_FIGURE: &str = "row figure";
pub const FACT_STATE: &str = "state";
pub const FACT_HERO_FIGURE: &str = "figure";
pub const FACT_CHANGE: &str = "change";
use widget_data::fact::printed;
use widget_data::format::{FormatOptions, format_text};
use widget_data::model::{Cell, Scalars, Table};
use widget_data::tooltip::{TipRow, TipValue};
use widget_data::value::{Reason, Text};
use widget_data::{Art, Fact, Format, Formatted, Look, TextValue, Value};
use crate::meter::MeterModel;

use super::model::{CardSpec, FLAG_KEY, Hero, HeroLook, ItemLook, RowKind, StateMark, col, profile, then_key, tip};

pub const CHANGE_PARTIAL: &str = "The change is not shown as a figure, because a reading it compares is only partly recorded:";
pub const CHANGE_TOO_LARGE: &str = "The change is too large to work out exactly.";
pub const NO_READING: &str = "This reading holds no value for this figure.";
pub const EARLIER: &str = "Earlier reading";
pub const CHANGE: &str = "Change";
pub const MORE: &str = "more";
const PICTURE: &str = "Picture";
pub const SUB_JOIN: &str = " \u{00b7} ";
pub const LEAD_PROBE: &str = "100%";

fn fixed(text: &'static str) -> Reason {
    Reason::new(text).expect("a fixed reason")
}

pub fn text_of(t: &TextValue, figure: &str) -> Formatted {
    format_text(t, &FormatOptions { figure: Some(figure), ..FormatOptions::default() })
}

pub fn words(t: &TextValue) -> Option<&str> {
    t.text().map(Text::as_str)
}

#[derive(Clone, Debug, Default)]
pub struct Cols {
    pub kind: Option<usize>,
    pub title: Option<usize>,
    pub count: Option<usize>,
    pub sub: Option<usize>,
    pub sub_art: Option<usize>,
    pub flag: Option<usize>,
    pub art: Option<usize>,
    pub date: Option<usize>,
    pub place: Option<usize>,
    pub meter: Option<usize>,
    pub figure: Option<usize>,
    pub figure_label: Option<usize>,
    pub figure_led: Option<usize>,
    pub state: Option<usize>,
    pub state_mark: Option<usize>,
    pub gutter: Option<usize>,
    pub none: Option<usize>,
    pub detail: Option<usize>,
    pub look: Option<usize>,
    pub tip: Option<usize>,
    pub items: Vec<usize>,
}

impl Cols {
    pub fn of(t: &Table) -> Self {
        let c = |k: &str| t.column(k);
        let mut items: Vec<(usize, usize)> = t.columns().iter().enumerate().filter_map(|(i, c)| Some((col::item_at(&c.key)?, i))).collect();
        items.sort_unstable();
        Cols {
            kind: c(col::KIND),
            title: c(col::TITLE),
            count: c(col::COUNT),
            sub: c(col::SUB),
            sub_art: c(col::SUB_ART),
            flag: c(col::FLAG),
            art: c(col::ART),
            date: c(col::DATE),
            place: c(col::PLACE),
            meter: c(col::METER),
            figure: c(col::FIGURE),
            figure_label: c(col::FIGURE_LABEL),
            figure_led: c(col::FIGURE_LED),
            state: c(col::STATE),
            state_mark: c(col::STATE_MARK),
            gutter: c(col::GUTTER),
            none: c(col::NONE),
            detail: c(col::DETAIL),
            look: c(col::LOOK),
            tip: c(col::TIP),
            items: items.into_iter().map(|(_, i)| i).collect(),
        }
    }
}

pub fn cell<'a>(t: &'a Table, row: usize, column: Option<usize>) -> &'a Cell {
    static EMPTY: Cell = Cell::Empty;
    column.map_or(&EMPTY, |c| t.cell(row, c))
}

pub fn kind(t: &Table, cols: &Cols, row: usize) -> RowKind {
    cell(t, row, cols.kind).int().and_then(RowKind::of).unwrap_or(RowKind::Section)
}

pub fn look(t: &Table, cols: &Cols, row: usize) -> ItemLook {
    cell(t, row, cols.look).int().and_then(ItemLook::of).unwrap_or_default()
}

fn text_at<'a>(t: &'a Table, i: usize, c: Option<usize>) -> Option<&'a TextValue> {
    cell(t, i, c).text()
}

fn art_at<'a>(t: &'a Table, i: usize, c: Option<usize>) -> Option<&'a Art> {
    cell(t, i, c).art()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Up,
    Down,
    Flat,
}

pub struct Change {
    pub label: Arc<str>,
    pub value: Value,
    pub format: Format,
    text: Formatted,
}

impl Change {
    pub fn text(&self) -> &Formatted {
        &self.text
    }

    pub fn way(&self) -> Way {
        match self.value.exact() {
            Some(v) if v.is_negative() => Way::Down,
            Some(v) if !v.is_zero() => Way::Up,
            _ => Way::Flat,
        }
    }

    pub fn spoken(&self) -> String {
        let t = &self.text;
        if t.look.is_missing() { format!("{CHANGE} {}: {}", self.label, t.spoken) } else { format!("{} {}", t.spoken, self.label) }
    }
}

pub fn change_of(now: &Value, then: &Value) -> Value {
    let partial = [now, then].into_iter().find_map(|v| match v {
        Value::Partial { reason, .. } => Some(reason),
        _ => None,
    });
    let difference = now.difference(then).unwrap_or_else(|_| Value::NotApplicable(fixed(CHANGE_TOO_LARGE)));
    match (partial, &difference) {
        (Some(r), Value::Partial { .. }) => Value::NotApplicable(Reason::new(format!("{CHANGE_PARTIAL} {r}")).expect("a reason with words")),
        _ => difference,
    }
}

pub struct HeroFacts<'a> {
    pub key: &'a str,
    pub label: &'a str,
    pub look: HeroLook,
    pub art: Option<&'a Art>,
    pub value: Fact<'a>,
    pub then: Option<Fact<'a>>,
    pub change: Option<Change>,
}

pub struct ProfileFacts<'a> {
    pub art: Option<&'a Art>,
    pub name: &'a TextValue,
    pub sub: Option<&'a TextValue>,
    pub sub_art: Option<&'a Art>,
    pub state: Option<(StateMark, &'a TextValue)>,
    pub line: Option<&'a TextValue>,
    pub meter: Option<&'a widget_data::model::RowKey>,
}

pub fn profile_of(head: &Scalars) -> Option<ProfileFacts<'_>> {
    let name = head.get(profile::NAME).text()?;
    let state = head.get(profile::STATE_MARK).int().and_then(StateMark::of).zip(head.get(profile::STATE).text());
    Some(ProfileFacts { art: head.get(profile::ART).art(), name, sub: head.get(profile::SUB).text(), sub_art: head.get(profile::SUB_ART).art(), state, line: head.get(profile::LINE).text(), meter: head.get(profile::METER).key() })
}

impl ProfileFacts<'_> {
    pub fn speech(&self) -> String {
        let mut said = vec![text_of(self.name, "Name").spoken];
        said.extend(self.sub.map(|s| text_of(s, "Detail").spoken));
        said.extend(self.state.map(|(_, s)| text_of(s, "State").spoken));
        said.extend(self.line.map(|l| text_of(l, "Detail").spoken));
        join(said)
    }
}

fn reading(head: &Scalars, key: &str) -> Cow<'static, Value> {
    match head.get(key) {
        Cell::Value(v) => Cow::Owned(v.clone()),
        _ => Cow::Owned(Value::NotRecorded(fixed(NO_READING))),
    }
}

pub fn hero<'a>(spec: &'a CardSpec, head: &'a Scalars, h: &'a Hero) -> HeroFacts<'a> {
    let value = Fact::new(&h.label, borrow(head, &h.key), &h.format);
    let then = h.change.as_ref().map(|_| Fact::new(EARLIER, reading(head, &then_key(&h.key)), &h.format));
    let change = match (&h.change, &then) {
        (Some(format), Some(t)) => {
            let v = change_of(value.value(), t.value());
            let text = printed(&v, format);
            Some(Change { label: spec.change.clone(), value: v, format: format.clone(), text })
        }
        _ => None,
    };
    HeroFacts { key: &h.key, label: &h.label, look: h.look, art: h.art.as_ref(), value, then, change }
}

fn borrow<'a>(head: &'a Scalars, key: &str) -> Cow<'a, Value> {
    match head.get(key) {
        Cell::Value(v) => Cow::Borrowed(v),
        _ => Cow::Owned(Value::NotRecorded(fixed(NO_READING))),
    }
}

pub fn flag_of(head: &Scalars) -> Option<&Art> {
    head.get(FLAG_KEY).art()
}

impl HeroFacts<'_> {
    pub fn speech(&self) -> String {
        let mut said = format!("{}: {}", self.label, self.value.text().spoken);
        if let Some(c) = &self.change {
            said.push_str(", ");
            said.push_str(&c.spoken());
        }
        said
    }

    pub fn title(&self) -> String {
        match self.look {
            HeroLook::Figure => self.label.to_owned(),
            HeroLook::Skill | HeroLook::Badge => format!("{} {}", self.label, self.value.text().drawn),
        }
    }

    pub fn tip_rows(&self) -> Vec<TipRow> {
        if self.look != HeroLook::Figure {
            let mut rows = Vec::new();
            if self.value.text().look.is_missing() {
                rows.push(TipRow::of(self.label, self.value.text()).about(Of::field(FACT_HERO_FIGURE)));
            }
            return rows;
        }
        let mut rows = vec![TipRow::of(self.label, self.value.text()).about(Of::field(FACT_HERO_FIGURE))];
        if let Some(t) = &self.then {
            rows.push(TipRow::of(t.label, t.text()));
        }
        if let Some(c) = &self.change {
            rows.push(TipRow::of(format!("{CHANGE} {}", c.label), c.text()).about(Of::field(FACT_CHANGE)));
        }
        rows
    }
}

#[derive(Clone, Copy, Debug)]
pub enum DateFact<'a> {
    Hour(i32),
    Missing(&'a TextValue),
}

impl DateFact<'_> {
    pub fn text(&self) -> Formatted {
        match self {
            DateFact::Hour(h) => {
                let day = format_day(*h);
                Formatted { look: Look::Figure, drawn: day.clone(), unabbreviated: day.clone(), exact: day.clone(), spoken: day, reason: None, at_least: false }
            }
            DateFact::Missing(t) => text_of(t, "Date"),
        }
    }

    pub fn short(&self) -> Formatted {
        match self {
            DateFact::Hour(h) => match widget_data::date::clock(*h) {
                Some(d) => Formatted { drawn: format!("{} {}", widget_data::date::short_month(d.month), widget_data::date::short_year(d.year)), ..self.text() },
                None => self.text(),
            },
            DateFact::Missing(_) => self.text(),
        }
    }

    pub fn hour(&self) -> Option<i32> {
        match self {
            DateFact::Hour(h) => Some(*h),
            DateFact::Missing(_) => None,
        }
    }
}

pub struct ItemFacts<'a> {
    pub title: &'a TextValue,
    pub sub: Option<&'a TextValue>,
    pub sub_art: Option<&'a Art>,
    pub flag: Option<&'a Art>,
    pub art: Option<&'a Art>,
    pub date: Option<DateFact<'a>>,
    pub place: Option<&'a TextValue>,
    pub meter: Option<crate::meter::Facts<'a>>,
    pub figure: Option<(&'a TextValue, &'a TextValue)>,
    pub figure_led: bool,
    pub state: Option<(StateMark, &'a TextValue)>,
    pub detail: Option<&'a Text>,
    pub look: ItemLook,
    pub tip: Option<&'a TextValue>,
    pub unshown: Vec<(&'static str, Arc<str>)>,
}

pub struct ListFacts<'a> {
    pub gutter: Option<&'a TextValue>,
    pub items: Vec<&'a TextValue>,
    pub none: &'a TextValue,
}

pub struct MeterRowFacts<'a> {
    pub gutter: Option<&'a TextValue>,
    pub meter: crate::meter::Facts<'a>,
    pub detail: Option<&'a Text>,
}

pub struct SectionFacts<'a> {
    pub title: &'a TextValue,
    pub count: Option<&'a TextValue>,
}

pub enum RowFacts<'a> {
    Section(SectionFacts<'a>),
    Item(Box<ItemFacts<'a>>),
    List(ListFacts<'a>),
    Meter(Box<MeterRowFacts<'a>>),
}

pub struct Meters<'a> {
    pub model: &'a MeterModel,
    pub cols: &'a crate::meter::Cols,
}

fn meter_facts<'a>(t: &'a Table, cols: &Cols, i: usize, meters: &Meters<'a>) -> Option<crate::meter::Facts<'a>> {
    let key = cell(t, i, cols.meter).key()?;
    let j = meters.model.rows.position(key)?;
    Some(crate::meter::compose(&meters.model.rows, meters.cols, &meters.model.spec.0, j))
}

static UNNAMED: std::sync::LazyLock<TextValue> = std::sync::LazyLock::new(|| TextValue::NotRecorded(fixed(super::model::NO_NAME)));

pub fn compose<'a>(t: &'a Table, cols: &Cols, i: usize, meters: &Meters<'a>) -> RowFacts<'a> {
    let title = || text_at(t, i, cols.title).unwrap_or(&UNNAMED);
    match kind(t, cols, i) {
        RowKind::Section => RowFacts::Section(SectionFacts { title: title(), count: text_at(t, i, cols.count) }),
        RowKind::Item => {
            let date = match cell(t, i, cols.date) {
                Cell::Int(h) => i32::try_from(*h).ok().map(DateFact::Hour),
                Cell::Text(r) => Some(DateFact::Missing(r)),
                _ => None,
            };
            let figure = text_at(t, i, cols.figure).map(|f| (text_at(t, i, cols.figure_label).unwrap_or(&UNNAMED), f));
            let figure_led = led(t, cols, i);
            let state = cell(t, i, cols.state_mark).int().and_then(StateMark::of).zip(text_at(t, i, cols.state));
            RowFacts::Item(Box::new(ItemFacts {
                title: title(),
                sub: text_at(t, i, cols.sub),
                sub_art: art_at(t, i, cols.sub_art),
                flag: art_at(t, i, cols.flag),
                art: art_at(t, i, cols.art),
                date,
                place: text_at(t, i, cols.place),
                meter: meter_facts(t, cols, i, meters),
                figure,
                figure_led,
                state,
                detail: text_at(t, i, cols.detail).and_then(TextValue::text),
                look: look(t, cols, i),
                tip: text_at(t, i, cols.tip),
                unshown: Vec::new(),
            }))
        }
        RowKind::List => RowFacts::List(ListFacts {
            gutter: text_at(t, i, cols.gutter),
            items: cols.items.iter().map_while(|&c| t.cell(i, c).text()).collect(),
            none: text_at(t, i, cols.none).unwrap_or(&UNNAMED),
        }),
        RowKind::Meter => match meter_facts(t, cols, i, meters) {
            Some(meter) => RowFacts::Meter(Box::new(MeterRowFacts { gutter: text_at(t, i, cols.gutter), meter, detail: text_at(t, i, cols.detail).and_then(TextValue::text) })),
            None => RowFacts::Section(SectionFacts { title: title(), count: None }),
        },
    }
}

fn figure_label<'a>(t: &'a Table, cols: &Cols, i: usize) -> Option<(&'a str, &'a TextValue)> {
    let f = text_at(t, i, cols.figure)?;
    Some((text_at(t, i, cols.figure_label).and_then(words).unwrap_or("Figure"), f))
}

fn led(t: &Table, cols: &Cols, i: usize) -> bool {
    cell(t, i, cols.figure_led).int() == Some(1)
}

pub fn figure_heads(t: &Table, cols: &Cols) -> Vec<Option<Arc<str>>> {
    let mut heads = vec![None; t.len()];
    let mut start = 0;
    while start < t.len() {
        let end = (start + 1..t.len()).find(|&j| kind(t, cols, j) == RowKind::Section).unwrap_or(t.len());
        if kind(t, cols, start) == RowKind::Section {
            let figures: Vec<(usize, &str, &TextValue)> = (start + 1..end).filter(|&j| kind(t, cols, j) == RowKind::Item && look(t, cols, j) == ItemLook::Row).filter_map(|j| figure_label(t, cols, j).map(|(l, f)| (j, l, f))).collect();
            let label = figures.first().map(|(_, l, _)| *l);
            if let Some(label) = label.filter(|l| figures.iter().all(|&(j, other, _)| other == *l && led(t, cols, j)) && figures.iter().any(|(_, _, f)| f.text().is_some())) {
                let head: Arc<str> = Arc::from(label);
                heads[start] = Some(head.clone());
                for (j, ..) in figures {
                    heads[j] = Some(head.clone());
                }
            }
        }
        start = end;
    }
    heads
}

pub fn led_by(f: Formatted, label: &str) -> Formatted {
    if f.look.is_missing() {
        return f;
    }
    let said = |s: &str| format!("{label} {s}");
    Formatted { drawn: said(&f.drawn), unabbreviated: said(&f.unabbreviated), exact: said(&f.exact), spoken: said(&f.spoken), ..f }
}

pub fn figure_shown(t: &Table, cols: &Cols, i: usize, headed: bool) -> Option<Formatted> {
    let (label, f) = figure_label(t, cols, i)?;
    let shown = text_of(f, label);
    Some(if led(t, cols, i) && !headed { led_by(shown, label) } else { shown })
}

pub fn detail_of<'a>(f: &RowFacts<'a>) -> Option<&'a Text> {
    match f {
        RowFacts::Item(i) => i.detail,
        RowFacts::Meter(m) => m.detail,
        _ => None,
    }
}

fn join(parts: Vec<String>) -> String {
    parts.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ")
}

impl SectionFacts<'_> {
    pub fn name(&self) -> String {
        text_of(self.title, "Title").spoken
    }

    pub fn speech(&self) -> String {
        join(vec![self.name(), self.count.map(|c| text_of(c, "Count").spoken).unwrap_or_default()])
    }
}

impl ItemFacts<'_> {
    pub fn name(&self) -> String {
        text_of(self.title, "Name").spoken
    }

    pub fn figure_text(&self) -> Option<Formatted> {
        self.figure_shown(false)
    }

    pub fn figure_shown(&self, headed: bool) -> Option<Formatted> {
        self.figure.map(|(label, f)| {
            let label = words(label).unwrap_or("Figure");
            let shown = text_of(f, label);
            if self.figure_led && !headed { led_by(shown, label) } else { shown }
        })
    }

    pub fn state_text(&self) -> Option<Formatted> {
        self.state.map(|(_, s)| text_of(s, "State"))
    }

    pub fn speech(&self) -> String {
        let mut said = vec![self.name()];
        said.extend(self.date.map(|d| d.text().spoken));
        said.extend(self.sub.map(|s| text_of(s, "Detail").spoken));
        said.extend(self.place.map(|p| text_of(p, "Place").spoken));
        if let Some(m) = &self.meter {
            said.push(m.printed().spoken);
            said.extend(m.fill_text().map(|f| f.spoken));
        }
        said.extend(self.figure_text().map(|f| f.spoken));
        said.extend(self.state_text().map(|s| s.spoken));
        join(said)
    }

    pub fn tip_rows(&self) -> Vec<TipRow> {
        let mut rows = Vec::new();
        let name = text_of(self.title, "Name");
        if name.look.is_missing() || name.reason.is_some() {
            rows.push(TipRow::of("Name", &name).about(Of::name()));
        }
        if let Some(d) = self.date {
            rows.push(TipRow::of("Date", &d.text()).about(Of::field(FACT_DATE)));
        }
        if let Some(p) = self.place {
            rows.push(TipRow::new("Place", shown_text(p, "Place")).about(Of::field(FACT_PLACE)));
        }
        if let Some(m) = &self.meter {
            rows.extend(m.tip_rows());
        }
        if let Some((label, f)) = self.figure {
            let label = words(label).unwrap_or("Figure");
            rows.push(TipRow::new(label, shown_text(f, label)).about(Of::field(FACT_FIGURE)));
        }
        if let Some((_, s)) = self.state {
            rows.push(TipRow::new("State", shown_text(s, "State")).about(Of::field(FACT_STATE)));
        }
        rows
    }
}

pub fn tip_rows(tips: &Table, target: &str) -> Vec<TipRow> {
    let (Some(t), Some(l), Some(v), Some(k)) = (tips.column(tip::TARGET), tips.column(tip::LABEL), tips.column(tip::VALUE), tips.column(tip::TONE)) else { return Vec::new() };
    let prefix = format!("{target}/");
    tips.rows()
        .iter()
        .enumerate()
        .filter(|(i, r)| r.key.as_str().starts_with(&prefix) && tips.cell(*i, t).text().and_then(words) == Some(target))
        .map(|(i, _)| {
            let label = tips.cell(i, l).text().map(|tv| text_of(tv, "Label").drawn).unwrap_or_default();
            let value = tips.cell(i, v).text().map_or(TipValue::Text(String::new()), |tv| shown_text(tv, &label));
            let tone = tips.cell(i, k).int().and_then(|n| usize::try_from(n).ok()).and_then(|n| tip::TONES.get(n)).copied().unwrap_or_default();
            TipRow::new(label, value).tone(tone)
        })
        .collect()
}

pub fn tip_rows_of(model: &super::model::CardModel, target: &str) -> Vec<(String, String)> {
    tip_rows(&model.tips, target)
        .into_iter()
        .map(|row| {
            let value = match row.value {
                TipValue::Figure(text) | TipValue::Text(text) => text,
                other => format!("{other:?}"),
            };
            (row.label, value)
        })
        .collect()
}

pub fn shown_text(t: &TextValue, label: &str) -> TipValue {
    match t {
        TextValue::Known(text) => TipValue::Text(text.as_str().to_owned()),
        _ => TipValue::of(&text_of(t, label)),
    }
}

impl ListFacts<'_> {
    pub fn label(&self) -> String {
        self.gutter.and_then(words).unwrap_or("List").to_owned()
    }

    pub fn missing(&self) -> Option<Formatted> {
        let f = text_of(self.none, &self.label());
        f.look.is_missing().then_some(f)
    }

    pub fn items_text(&self, shown: usize) -> String {
        let n = self.items.len();
        let mut s = self.items.iter().take(shown).map(|t| text_of(t, "Item").drawn).collect::<Vec<_>>().join(", ");
        if shown < n {
            s.push_str(&format!(" +{} {MORE}", n - shown));
        }
        s
    }

    pub fn speech(&self) -> String {
        let mut said = vec![self.gutter.map(|g| text_of(g, "Label").spoken).unwrap_or_default()];
        said.extend(self.items.iter().map(|t| text_of(t, "Item").spoken));
        match self.missing() {
            Some(m) => said.push(m.spoken),
            None if self.items.is_empty() => said.push(text_of(self.none, "None").spoken),
            None => {}
        }
        join(said)
    }

    pub fn tip_rows(&self) -> Vec<TipRow> {
        let mut rows: Vec<TipRow> = self
            .items
            .iter()
            .map(|t| match t {
                TextValue::Known(known) => TipRow::new(known.as_str(), TipValue::Text(String::new())),
                _ => TipRow::of(self.label(), &text_of(t, "Item")),
            })
            .collect();
        match self.missing() {
            Some(m) => rows.push(TipRow::of(self.label(), &m)),
            None if self.items.is_empty() => rows.push(TipRow::new(self.label(), shown_text(self.none, "None"))),
            None => {}
        }
        rows
    }
}

impl MeterRowFacts<'_> {
    pub fn name(&self) -> String {
        let id = self.meter.identity();
        match self.gutter {
            Some(g) if id.is_empty() => text_of(g, "Label").spoken,
            _ => id,
        }
    }

    pub fn speech(&self) -> String {
        join(vec![self.gutter.map(|g| text_of(g, "Label").spoken).unwrap_or_default(), self.meter.speech()])
    }
}

impl RowFacts<'_> {
    pub fn name(&self) -> String {
        match self {
            RowFacts::Section(s) => s.name(),
            RowFacts::Item(i) => i.name(),
            RowFacts::List(l) => l.label(),
            RowFacts::Meter(m) => m.name(),
        }
    }
}

pub fn picture_label() -> &'static str {
    PICTURE
}
