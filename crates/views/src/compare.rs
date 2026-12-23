use std::sync::Arc;

use widget_data::missing::Missing;
use dataset::stat_panels::{HIGHER, NAME, ORDER, PANEL, PERCENT, STAT_PANELS};
use widget_data::format::{NumberFormat, Percent, format_points, format_shown};
use widget_data::model::{Cell, Valid};
use widget_data::{Art, Fixed, Format, TextValue, Value};
use widget_models::table::{Band, BarsMode, Figure, Subject, TableBuilder, TableModel, Tone, Who};

use crate::{Beside, Side};

pub const BASELINE: &str = "Baseline";
pub const NOT_AT_THIS_DATE: &str = "Not At This Date";
pub const STAT: &str = "Stat";
const MINUS: char = '\u{2212}';

pub struct Item {
    pub key: Arc<str>,
    pub name: TextValue,
    pub art: Option<Art>,
    pub flag: Option<Art>,
    pub tag: Option<Arc<str>>,
    pub country: Option<Arc<str>>,
    pub detail: Option<widget_models::table::Detail>,
    pub present: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stat {
    pub key: String,
    pub name: TextValue,
    pub panel: TextValue,
    pub order: i64,
    pub higher: Option<bool>,
    pub percent: bool,
    pub format: Option<Format>,
}

impl Stat {
    pub fn shown(&self) -> Format {
        self.format.clone().unwrap_or_else(|| if self.percent { Format::Number(NumberFormat::new(1).percent(Percent::Fraction)) } else { Format::Amount })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shows {
    NonZero,
    Every,
}

pub struct Detail {
    pub key: &'static str,
    pub label: &'static str,
    pub values: Vec<TextValue>,
}

pub enum Presentation {
    Bars,
    Values { heading: TextValue, details: Vec<Detail>, note: Option<&'static str> },
}

pub struct Sheet<'a> {
    pub hour: i32,
    pub option: &'static str,
    pub noun: (&'static str, &'static str),
    pub choose: &'static str,
    pub items: Vec<Item>,
    pub stats: Vec<Stat>,
    pub presentation: Presentation,
    pub shows: Shows,
    pub value: &'a dyn Fn(usize, &Stat) -> Value,
}

pub fn panels<'s>(beside: &Beside<'s>) -> Result<&'s dataset::State, Missing> {
    match beside.of(&STAT_PANELS) {
        Some(Side::Read(state)) => Ok(state.as_ref()),
        Some(Side::Without(why)) => Err(why.clone()),
        None => Err(format!("This view reads no stat names from {}", STAT_PANELS.name).into()),
    }
}

pub fn stats(state: &dataset::State, prefix: &str) -> Result<Vec<Stat>, Missing> {
    if let Some(why) = &state.missing {
        return Err(why.clone());
    }
    let t = &state.table;
    let column = |key: &str| t.column(key).ok_or_else(|| Missing::from(format!("{} holds no {key} column", STAT_PANELS.name)));
    let (name, panel, order, higher, percent) = (column(NAME.key)?, column(PANEL.key)?, column(ORDER.key)?, column(HIGHER.key)?, column(PERCENT.key)?);
    let text = |row: usize, at: usize| match t.cell(row, at) {
        Cell::Text(text) => text.clone(),
        _ => TextValue::Known(widget_data::Text::new(t.rows()[row].key.as_str()).expect("a row key is text")),
    };
    let number = |row: usize, at: usize| t.cell(row, at).value().and_then(Value::measured);
    let mut out: Vec<Stat> = (0..t.len())
        .filter_map(|row| {
            let key = t.rows()[row].key.as_str().strip_prefix(prefix)?;
            Some(Stat {
                key: key.to_owned(),
                name: text(row, name),
                panel: text(row, panel),
                order: number(row, order).map_or(i64::MAX, |n| n.approx_f64() as i64),
                higher: number(row, higher).map(|n| !n.is_zero()),
                percent: number(row, percent).is_some_and(|n| !n.is_zero()),
                format: None,
            })
        })
        .collect();
    out.sort_by_key(|stat| stat.order);
    Ok(out)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowFacts {
    pub best: Vec<bool>,
    pub equal: bool,
}

pub(crate) fn row_facts(values: &[Value], higher: Option<bool>) -> RowFacts {
    let known: Vec<Fixed> = values.iter().filter_map(Value::exact).collect();
    let equal = known.len() == values.len() && known.windows(2).all(|pair| pair[0] == pair[1]);
    let target = match higher {
        Some(higher) if !equal && known.len() > 1 => known.iter().copied().reduce(|a, b| if (b.approx_f64() > a.approx_f64()) == higher { b } else { a }),
        _ => None,
    };
    RowFacts { best: values.iter().map(|v| target.is_some() && v.exact() == target).collect(), equal }
}

pub fn difference(value: &Value, baseline: &Value) -> Option<Fixed> {
    value.exact()?.checked_sub(baseline.exact()?).ok().filter(|d| !d.is_zero())
}

pub fn signed(difference: Fixed, format: &Format) -> Option<String> {
    let magnitude = format_points(difference.abs().ok()?, format).ok()?;
    Some(if difference.is_negative() { format!("{MINUS}{magnitude}") } else { format!("+{magnitude}") })
}

const NOTHING_TO_COMPARE: &str = "There is no other value to compare";

pub fn tone(difference: Fixed, higher: Option<bool>) -> Tone {
    match higher {
        Some(higher) if (!difference.is_negative()) == higher => Tone::Positive,
        Some(_) => Tone::Negative,
        None => Tone::Secondary,
    }
}

fn largest(values: &[Value]) -> Option<f64> {
    values.iter().filter_map(Value::measured).map(|v| v.approx_f64().abs()).reduce(f64::max).filter(|&m| m > 0.0)
}

fn shown(values: &[Value], shows: Shows) -> bool {
    shows == Shows::Every || values.iter().any(|v| v.measured().is_some_and(|v| !v.is_zero()))
}

fn text(value: &TextValue) -> String {
    value.text().map_or_else(String::new, |t| t.as_str().to_owned())
}

struct Line<'s> {
    stat: &'s Stat,
    figures: Vec<Figure>,
    equal: bool,
}

fn figures(stat: &Stat, values: &[Value], present: &[usize], banded: &[Option<Band>], bars: bool) -> (Vec<Figure>, bool) {
    let facts = row_facts(&present.iter().map(|&i| values[i].clone()).collect::<Vec<_>>(), stat.higher);
    let equal = facts.equal && present.len() > 1;
    let baseline = present.first().copied();
    let scale = if bars && present.len() > 1 && !equal { largest(values) } else { None };
    let format = stat.shown();
    let figures = values
        .iter()
        .enumerate()
        .map(|(i, value)| {
            let mut figure = Figure::of(value.clone()).formatted(format.clone());
            if let Some(band) = banded[i] {
                return figure.banded(band);
            }
            let Some(m) = value.measured() else { return figure };
            if bars && scale.is_none() {
                return figure.bar(Value::NotApplicable(widget_data::Reason::new(NOTHING_TO_COMPARE).expect("fixed reason")));
            }
            let best = present.iter().position(|&p| p == i).is_some_and(|at| facts.best[at]);
            if let Some(max) = scale {
                figure = figure.bar(Value::known(Fixed::from_f64(m.approx_f64().abs() / max).unwrap_or(Fixed::ZERO)));
            }
            if bars && stat.higher.is_some() {
                figure = figure.marked(if best { Tone::Accent } else { Tone::Grey });
            }
            if best {
                figure = figure.strong();
            }
            if let (Some(base), false) = (baseline.filter(|&base| base != i), facts.equal)
                && let Some(d) = difference(value, &values[base])
                && let Some(words) = signed(d, &format)
            {
                let direction = if bars { stat.higher } else { stat.higher.or(Some(true)) };
                figure = figure.toned_note(&words, tone(d, direction));
            }
            figure
        })
        .collect();
    (figures, equal)
}

fn runs(block: &[(&Stat, Vec<Value>)], present: &[usize], items: usize) -> Vec<Vec<Option<Band>>> {
    let mut banded = vec![vec![None; items]; block.len()];
    for &i in present {
        let mut at = 0;
        while at < block.len() {
            let end = (at..block.len()).find(|&k| !matches!(block[k].1[i], Value::NotRecorded(_))).unwrap_or(block.len());
            for (k, band) in Band::run(end - at).into_iter().enumerate() {
                banded[at + k][i] = Some(band);
            }
            at = end + 1;
        }
    }
    banded
}

fn printed(figure: &Figure, format: &Format) -> String {
    let value = figure.value.measured().and_then(|m| format_shown(m, figure.format.as_ref().unwrap_or(format)).ok()).unwrap_or_default();
    match &figure.note {
        Some(note) => format!("{value} {}", note.as_str()),
        None => value,
    }
}

pub fn build(sheet: &Sheet<'_>) -> Result<Valid<TableModel>, crate::Blocked> {
    let mut b = TableBuilder::new(sheet.hour);
    b.noun(sheet.noun.0, sheet.noun.1);
    b.picks(sheet.option);
    b.product_order();
    let bars = matches!(sheet.presentation, Presentation::Bars);
    if bars {
        b.bars(BarsMode::All);
    }
    b.scroll_when_narrow();
    let present: Vec<usize> = (0..sheet.items.len()).filter(|&i| sheet.items[i].present).collect();
    let mut panels: Vec<(TextValue, Vec<(&Stat, Vec<Value>)>)> = Vec::new();
    for stat in &sheet.stats {
        let values: Vec<Value> = (0..sheet.items.len()).map(|i| if sheet.items[i].present { (sheet.value)(i, stat) } else { Value::NotApplicable(widget_data::Reason::new(NOT_AT_THIS_DATE).expect("fixed reason")) }).collect();
        let live: Vec<Value> = present.iter().map(|&i| values[i].clone()).collect();
        if !shown(&live, sheet.shows) {
            continue;
        }
        match panels.last_mut() {
            Some((panel, rows)) if *panel == stat.panel => rows.push((stat, values)),
            _ => panels.push((stat.panel.clone(), vec![(stat, values)])),
        }
    }
    let none = |values: &[Value]| !present.is_empty() && present.iter().all(|&i| values[i].measured().is_none());
    let mut lines: Vec<(usize, Line<'_>)> = Vec::new();
    for (p, (_, rows)) in panels.iter().enumerate() {
        let mut at = 0;
        while at < rows.len() {
            if none(&rows[at].1) {
                let end = (at..rows.len()).find(|&k| !none(&rows[k].1)).unwrap_or(rows.len());
                at = end;
                continue;
            }
            let end = (at..rows.len()).find(|&k| none(&rows[k].1)).unwrap_or(rows.len());
            let block = &rows[at..end];
            let banded = runs(block, &present, sheet.items.len());
            for (k, (stat, values)) in block.iter().enumerate() {
                let (figures, equal) = figures(stat, values, &present, &banded[k], bars);
                lines.push((p, Line { stat, figures, equal }));
            }
            at = end;
        }
    }
    let who = b.who("stat", STAT).pinned().unsortable().fixed().id();
    let baseline = present.first().copied();
    let mut columns = Vec::with_capacity(sheet.items.len());
    for (i, item) in sheet.items.iter().enumerate() {
        let label = if item.present { text(&item.name) } else { NOT_AT_THIS_DATE.to_owned() };
        let widest = lines.iter().map(|(_, line)| printed(&line.figures[i], &line.stat.shown())).max_by_key(|text| text.chars().count()).unwrap_or_default();
        let subject = Subject {
            art: item.art.clone().filter(|_| item.present),
            flag: item.flag.clone(),
            sub: item.country.clone(),
            short: item.tag.clone(),
            mark: (Some(i) == baseline && present.len() > 1).then(|| Arc::from(BASELINE)),
            detail: item.detail.clone(),
        };
        let column = b.figure(&item.key, &label, Format::Amount).subject(subject).unsortable().grow().widest(&[&widest, &label]);
        columns.push(if bars { column.bars() } else { column }.id());
    }
    if sheet.items.is_empty() {
        b.empty(sheet.choose);
        return b.build().map_err(crate::not_built);
    }
    let mut counted = lines.len();
    let (same, differing): (Vec<_>, Vec<_>) = lines.into_iter().partition(|(_, line)| line.equal);
    let mut groups = std::collections::BTreeMap::new();
    for (p, Line { stat, figures, .. }) in differing {
        let group = *groups.entry(p).or_insert_with(|| b.group(&format!("panel:{p}"), panels[p].0.clone(), p as i64));
        stat_row(&mut b, (who, &columns), group, stat, figures);
    }
    if let Presentation::Values { heading, details, .. } = &sheet.presentation
        && !details.is_empty()
    {
        let group = b.group("details", heading.clone(), panels.len() as i64);
        for detail in details {
            let mut row = b.row(detail.key).who(who, Who::named(detail.label)).group(group);
            for (&column, value) in columns.iter().zip(&detail.values) {
                row = row.subject_text(column, value.clone());
            }
        }
        counted += details.len();
    }
    if !same.is_empty() {
        let label = if present.len() == 2 { SAME_IN_BOTH } else { SAME_IN_ALL };
        let group = b.group(SAME, TextValue::Known(widget_data::Text::new(label).expect("fixed label")), panels.len() as i64 + 1);
        for (_, Line { stat, figures, .. }) in same {
            stat_row(&mut b, (who, &columns), group, stat, figures).muted();
        }
    }
    let absent = sheet.items.len() - present.len();
    let mut notes = Vec::new();
    if absent > 0 {
        notes.push(format!("{absent} {NOT_AT_THIS_DATE}"));
    }
    if let Presentation::Values { note: Some(note), .. } = &sheet.presentation {
        notes.push(note.to_string());
    }
    if !notes.is_empty() {
        b.end_note(&notes.join(" \u{b7} "));
    }
    if counted == 0 {
        b.empty(NO_STATS);
    }
    b.build().map_err(crate::not_built)
}

pub const SAME: &str = "same";
const SAME_IN_BOTH: &str = "Same In Both";
const SAME_IN_ALL: &str = "Same In All";
const NO_STATS: &str = "No Stats";


type Columns<'c> = (widget_models::table::Col<widget_models::table::kind::Who>, &'c [widget_models::table::Col<widget_models::table::kind::Figure>]);

fn stat_row<'b>(b: &'b mut TableBuilder, (who, columns): Columns<'_>, group: widget_models::table::GroupId, stat: &Stat, figures: Vec<Figure>) -> widget_models::table::RowMut<'b> {
    let mut row = b.row(&format!("stat:{}", stat.key)).who(who, Who::new(stat.name.clone())).group(group);
    for (&column, figure) in columns.iter().zip(figures) {
        row = row.figure(column, figure);
    }
    row
}
