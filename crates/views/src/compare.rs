use std::sync::Arc;

use dataset::stat_panels::{HIGHER, NAME, ORDER, PANEL, PERCENT, STAT_PANELS};
use widget_data::format::{NumberFormat, Percent, format_shown};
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

pub struct Sheet<'a> {
    pub hour: i32,
    pub option: &'static str,
    pub noun: (&'static str, &'static str),
    pub choose: &'static str,
    pub items: Vec<Item>,
    pub stats: Vec<Stat>,
    pub shows: Shows,
    pub value: &'a dyn Fn(usize, &Stat) -> Value,
}

pub fn panels<'s>(beside: &Beside<'s>) -> Result<&'s dataset::State, String> {
    match beside.of(&STAT_PANELS) {
        Some(Side::Read(state)) => Ok(state.as_ref()),
        Some(Side::Without(why)) => Err(why.to_string()),
        None => Err(format!("This view reads no stat names from {}", STAT_PANELS.name)),
    }
}

pub fn stats(state: &dataset::State, prefix: &str) -> Result<Vec<Stat>, String> {
    if let Some(why) = &state.missing {
        return Err(why.to_string());
    }
    let t = &state.table;
    let column = |key: &str| t.column(key).ok_or_else(|| format!("{} holds no {key} column", STAT_PANELS.name));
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

pub fn row_facts(values: &[Value], higher: Option<bool>) -> RowFacts {
    let known: Vec<Fixed> = values.iter().filter_map(Value::measured).collect();
    let equal = known.len() == values.len() && known.windows(2).all(|pair| pair[0] == pair[1]);
    let target = match higher {
        Some(higher) if !equal && known.len() > 1 => known.iter().copied().reduce(|a, b| if (b.approx_f64() > a.approx_f64()) == higher { b } else { a }),
        _ => None,
    };
    RowFacts { best: values.iter().map(|v| target.is_some() && v.measured() == target).collect(), equal }
}

pub fn difference(value: &Value, baseline: &Value) -> Option<Fixed> {
    value.measured()?.checked_sub(baseline.measured()?).ok().filter(|d| !d.is_zero())
}

pub fn signed(difference: Fixed, format: &Format) -> Option<String> {
    let shown = format_shown(difference.abs().ok()?, format).ok()?;
    let magnitude = shown.strip_suffix('%').map_or_else(|| shown.clone(), |points| format!("{points} {POINTS}"));
    Some(if difference.is_negative() { format!("{MINUS}{magnitude}") } else { format!("+{magnitude}") })
}

const POINTS: &str = "pp";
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

fn unrecorded(values: &[Value]) -> bool {
    values.iter().any(|v| matches!(v, Value::NotRecorded(_) | Value::Pending(_)))
}

fn text(value: &TextValue) -> String {
    value.text().map_or_else(String::new, |t| t.as_str().to_owned())
}

struct Line<'s> {
    stat: &'s Stat,
    figures: Vec<Figure>,
    equal: bool,
}

fn figures(stat: &Stat, values: &[Value], present: &[usize], banded: &[Option<Band>]) -> (Vec<Figure>, bool) {
    let facts = row_facts(&present.iter().map(|&i| values[i].clone()).collect::<Vec<_>>(), stat.higher);
    let equal = facts.equal && present.len() > 1;
    let baseline = present.first().copied();
    let scale = largest(values).filter(|_| present.len() > 1 && !equal);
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
            if scale.is_none() {
                return figure.bar(Value::NotApplicable(widget_data::Reason::new(NOTHING_TO_COMPARE).expect("fixed reason")));
            }
            let best = present.iter().position(|&p| p == i).is_some_and(|at| facts.best[at]);
            if let Some(max) = scale {
                figure = figure.bar(Value::known(Fixed::from_f64(m.approx_f64().abs() / max).unwrap_or(Fixed::ZERO)));
            }
            figure = figure.marked(if best { Tone::Accent } else { Tone::Grey });
            if best {
                figure = figure.strong();
            }
            if let (Some(base), false) = (baseline.filter(|&base| base != i), facts.equal)
                && let Some(d) = difference(value, &values[base])
                && let Some(words) = signed(d, &format)
            {
                figure = figure.toned_note(&words, tone(d, stat.higher));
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
    b.bars(BarsMode::All);
    b.scroll_when_narrow();
    let present: Vec<usize> = (0..sheet.items.len()).filter(|&i| sheet.items[i].present).collect();
    let mut unshown: Vec<&Stat> = Vec::new();
    let mut panels: Vec<(TextValue, Vec<(&Stat, Vec<Value>)>)> = Vec::new();
    for stat in &sheet.stats {
        let values: Vec<Value> = (0..sheet.items.len()).map(|i| if sheet.items[i].present { (sheet.value)(i, stat) } else { Value::NotApplicable(widget_data::Reason::new(NOT_AT_THIS_DATE).expect("fixed reason")) }).collect();
        let live: Vec<Value> = present.iter().map(|&i| values[i].clone()).collect();
        if !shown(&live, sheet.shows) {
            if unrecorded(&live) {
                unshown.push(stat);
            }
            continue;
        }
        match panels.last_mut() {
            Some((panel, rows)) if *panel == stat.panel => rows.push((stat, values)),
            _ => panels.push((stat.panel.clone(), vec![(stat, values)])),
        }
    }
    let none = |values: &[Value]| !present.is_empty() && present.iter().all(|&i| values[i].measured().is_none());
    let mut lines: Vec<(usize, Line<'_>)> = Vec::new();
    let mut folded: Vec<(&Stat, Vec<Value>)> = Vec::new();
    for (p, (_, rows)) in panels.iter().enumerate() {
        let mut at = 0;
        while at < rows.len() {
            if none(&rows[at].1) {
                let end = (at..rows.len()).find(|&k| !none(&rows[k].1)).unwrap_or(rows.len());
                folded.extend(rows[at..end].iter().cloned());
                at = end;
                continue;
            }
            let end = (at..rows.len()).find(|&k| none(&rows[k].1)).unwrap_or(rows.len());
            let block = &rows[at..end];
            let banded = runs(block, &present, sheet.items.len());
            for (k, (stat, values)) in block.iter().enumerate() {
                let (figures, equal) = figures(stat, values, &present, &banded[k]);
                lines.push((p, Line { stat, figures, equal }));
            }
            at = end;
        }
    }
    folded.extend(unshown.iter().map(|stat| (*stat, Vec::new())));
    let named: std::collections::BTreeSet<String> = lines.iter().map(|(_, line)| text(&line.stat.name)).collect();
    folded.retain(|(stat, _)| !named.contains(&text(&stat.name)));
    let who = b.who("stat", STAT).pinned().unsortable().fixed().id();
    let baseline = present.first().copied();
    let mut columns = Vec::with_capacity(sheet.items.len());
    for (i, item) in sheet.items.iter().enumerate() {
        let label = if item.present { text(&item.name) } else { NOT_AT_THIS_DATE.to_owned() };
        let widest = lines.iter().map(|(_, line)| printed(&line.figures[i], &line.stat.shown())).max_by_key(|text| text.chars().count()).unwrap_or_default();
        let subject = Subject { art: item.art.clone().filter(|_| item.present), flag: item.flag.clone(), sub: item.country.clone(), short: item.tag.clone(), mark: (Some(i) == baseline && present.len() > 1).then(|| Arc::from(BASELINE)) };
        columns.push(b.figure(&item.key, &label, Format::Amount).subject(subject).unsortable().bars().grow().widest(&[&widest, &label]).id());
    }
    if sheet.items.is_empty() {
        b.empty(sheet.choose, None);
        return b.build().map_err(crate::not_built);
    }
    let counted = lines.len();
    let (same, differing): (Vec<_>, Vec<_>) = lines.into_iter().partition(|(_, line)| line.equal);
    let mut groups = std::collections::BTreeMap::new();
    for (p, Line { stat, figures, .. }) in differing {
        let group = *groups.entry(p).or_insert_with(|| b.group(&format!("panel:{p}"), panels[p].0.clone(), p as i64));
        stat_row(&mut b, (who, &columns), group, stat, figures);
    }
    if !same.is_empty() {
        let label = if present.len() == 2 { SAME_IN_BOTH } else { SAME_IN_ALL };
        let group = b.group(SAME, TextValue::Known(widget_data::Text::new(label).expect("fixed label")), panels.len() as i64);
        for (_, Line { stat, figures, .. }) in same {
            stat_row(&mut b, (who, &columns), group, stat, figures).muted();
        }
    }
    let absent = sheet.items.len() - present.len();
    let mut foot = format!("{} {}", sheet.items.len(), if sheet.items.len() == 1 { sheet.noun.0 } else { sheet.noun.1 });
    if absent > 0 {
        foot.push_str(&format!(" \u{b7} {absent} {NOT_AT_THIS_DATE}"));
    }
    match folded.len() {
        0 => {}
        1 => foot.push_str(&format!(" \u{b7} {} {}", text(&folded[0].0.name), widget_data::body::STATE_NOT_RECORDED)),
        n => foot.push_str(&format!(" \u{b7} {n} {STATS} {}", widget_data::body::STATE_NOT_RECORDED)),
    }
    if counted == 0 {
        b.empty(NO_STATS, None);
    }
    b.end_note(&foot);
    b.build().map_err(crate::not_built)
}

pub const SAME: &str = "same";
const SAME_IN_BOTH: &str = "Same In Both";
const SAME_IN_ALL: &str = "Same In All";
const NO_STATS: &str = "No Stats Recorded";
const STATS: &str = "Stats";

type Columns<'c> = (widget_models::table::Col<widget_models::table::kind::Who>, &'c [widget_models::table::Col<widget_models::table::kind::Figure>]);

fn stat_row<'b>(b: &'b mut TableBuilder, (who, columns): Columns<'_>, group: widget_models::table::GroupId, stat: &Stat, figures: Vec<Figure>) -> widget_models::table::RowMut<'b> {
    let mut row = b.row(&format!("stat:{}", stat.key)).who(who, Who::new(stat.name.clone())).group(group);
    for (&column, figure) in columns.iter().zip(figures) {
        row = row.figure(column, figure);
    }
    row
}

#[cfg(test)]
mod tests {
    use widget_models::table::BandPart;

    use super::*;

    fn v(raw: i64) -> Value {
        Value::known(Fixed::from_i64(raw, 5).unwrap())
    }

    fn nr() -> Value {
        Value::NotRecorded(widget_data::Reason::new("not recorded").unwrap())
    }

    #[test]
    fn the_best_value_follows_the_games_polarity_and_ties_all_count() {
        let row = [v(3_000_000), v(2_205_000), v(3_622_500)];
        assert_eq!(row_facts(&row, Some(true)).best, [false, false, true], "higher is better: the largest wins");
        assert_eq!(row_facts(&row, Some(false)).best, [false, true, false], "lower is better: the smallest wins");
        assert_eq!(row_facts(&row, None).best, [false, false, false], "a stat the game gives no direction has no best");
        let tied = [v(95_000), v(95_000), v(89_300)];
        assert_eq!(row_facts(&tied, Some(true)).best, [true, true, false], "every value equal to the best is marked");
        let equal = [v(95_000), v(95_000)];
        assert!(row_facts(&equal, Some(true)).equal);
        assert_eq!(row_facts(&equal, Some(true)).best, [false, false], "when all agree there is no best");
    }

    #[test]
    fn a_not_recorded_value_never_wins_and_is_never_zero() {
        let row = [nr(), v(0), v(100_000)];
        assert_eq!(row_facts(&row, Some(false)).best, [false, true, false], "a recorded zero can be the best; a missing value is not a zero");
        assert!(!row_facts(&[nr(), nr()], Some(true)).equal, "two missing values do not agree");
        assert_eq!(row_facts(&[nr(), v(5)], Some(true)).best, [false, false], "one recorded value has nothing to beat");
        let unlisted = Value::NotApplicable(widget_data::Reason::new("not listed").unwrap());
        assert!(!unrecorded(&[unlisted.clone(), Value::Zero]), "a stat no item lists is left out, never banded as not recorded");
        assert!(unrecorded(&[unlisted, nr()]), "but a missing value among them still is");
    }

    #[test]
    fn a_difference_is_signed_in_the_stats_own_format_and_toned_by_polarity() {
        let d = difference(&v(2_205_000), &v(3_036_000)).unwrap();
        assert_eq!(signed(d, &Format::Amount).as_deref(), Some("\u{2212}8.31"));
        assert_eq!(tone(d, Some(true)), Tone::Negative);
        assert_eq!(tone(d, Some(false)), Tone::Positive);
        assert_eq!(tone(d, None), Tone::Secondary, "a difference the game gives no direction stays neutral");
        let pct = Stat { key: "reliability".into(), name: TextValue::Known(widget_data::Text::new("Reliability").unwrap()), panel: TextValue::Known(widget_data::Text::new("Base Stats").unwrap()), order: 0, higher: Some(true), percent: true, format: None };
        assert_eq!(signed(difference(&v(72_775), &v(54_037)).unwrap(), &pct.shown()).as_deref(), Some("+18.7 pp"), "a percentage's difference is in points, never a relative change");
        assert_eq!(difference(&v(5), &v(5)), None, "an equal value has no difference");
        assert_eq!(difference(&nr(), &v(5)), None, "nothing is subtracted from a missing value");
    }

    fn stat(key: &str) -> Stat {
        let name = TextValue::Known(widget_data::Text::new(key).unwrap());
        Stat { key: key.into(), name, panel: TextValue::Known(widget_data::Text::new("Base Stats").unwrap()), order: 0, higher: Some(true), percent: false, format: None }
    }

    fn item(key: &str) -> Item {
        Item { key: key.into(), name: TextValue::Known(widget_data::Text::new(key).unwrap()), art: None, flag: None, tag: None, country: None, present: true }
    }

    fn keys(model: &TableModel) -> Vec<&str> {
        (0..model.rows().len()).map(|row| model.rows().key(row).as_str()).collect()
    }

    fn cell(model: &TableModel, row: &str, item: &str) -> Figure {
        let r = model.rows().position(&widget_data::model::RowKey::new(row)).unwrap();
        let c = model.columns().iter().position(|c| &*c.key == item).unwrap();
        match model.rows().cell(r, c) {
            widget_models::table::TableCell::Figure(f) => (**f).clone(),
            other => panic!("expected a figure, got {other:?}"),
        }
    }

    #[test]
    fn a_lone_items_recorded_stats_read_plainly_and_the_ones_the_recording_lacks_are_counted_once_in_the_foot() {
        let stats = [stat("speed"), stat("hp"), stat("width"), stat("manpower")];
        let value = |_: usize, stat: &Stat| if ["width", "manpower"].contains(&stat.key.as_str()) { v(200_000) } else { nr() };
        let sheet = Sheet { hour: 0, option: "templates", noun: ("Template", "Templates"), choose: "Choose", items: vec![item("t1")], stats: stats.to_vec(), shows: Shows::Every, value: &value };
        let model = build(&sheet).unwrap();
        assert_eq!(keys(&model), ["stat:width", "stat:manpower"], "the recorded values are the rows; the stats the recording lacks are no hatched row");
        assert_eq!(model.spec().end_note.as_deref(), Some("1 Template \u{b7} 2 Stats Not Recorded"), "said once, in the foot");
        let width = cell(&model, "stat:width", "t1");
        assert!(width.bar.as_ref().is_some_and(|bar| bar.measured().is_none()) && width.mark.is_none() && !width.strong, "one item compares with nothing: no bar, not even the column's, and no best");
        assert!(!model.rows().info(model.rows().position(&widget_data::model::RowKey::new("stat:width")).unwrap()).muted, "nor does it agree with anything");
        let twin = Stat { key: "naval_width".into(), ..stat("width") };
        let sheet = Sheet { stats: vec![stat("width"), twin, stat("speed")], ..sheet };
        let value = |_: usize, stat: &Stat| if stat.key == "width" { v(200_000) } else { nr() };
        let model = build(&Sheet { value: &value, ..sheet }).unwrap();
        assert_eq!(model.spec().end_note.as_deref(), Some("1 Template \u{b7} speed Not Recorded"), "a stat sharing the name of one compared above is not counted as not recorded beside it");
    }

    #[test]
    fn stats_that_differ_lead_in_their_panels_and_the_ones_both_items_share_close_the_sheet_as_one_group() {
        let stats = [stat("speed"), stat("hp"), stat("width")];
        let value = |i: usize, stat: &Stat| match (stat.key.as_str(), i) {
            ("hp", 1) => v(300_000),
            _ => v(200_000),
        };
        let sheet = Sheet { hour: 0, option: "designs", noun: ("Design", "Designs"), choose: "Choose", items: vec![item("a"), item("b")], stats: stats.to_vec(), shows: Shows::Every, value: &value };
        let model = build(&sheet).unwrap();
        assert_eq!(keys(&model), ["stat:hp", "stat:speed", "stat:width"], "the one difference leads");
        let group = |row: &str| model.rows().info(model.rows().position(&widget_data::model::RowKey::new(row)).unwrap()).group.map(|g| model.spec().groups[usize::from(g)].clone());
        assert_eq!(group("stat:speed").map(|g| g.label.text().map(|t| t.as_str().to_owned())), Some(Some(SAME_IN_BOTH.to_owned())));
        assert_eq!(group("stat:speed"), group("stat:width"), "every shared stat sits in the one closing group");
        let (hp, speed) = (cell(&model, "stat:hp", "b"), cell(&model, "stat:speed", "b"));
        assert!(hp.bar.is_some() && hp.note.as_ref().map(|n| n.as_str()) == Some("+1"), "a difference keeps its bar and signed change");
        assert!(speed.bar.as_ref().is_some_and(|bar| bar.measured().is_none()) && speed.note.is_none(), "a shared value draws no bar to compare");
        assert_eq!(model.spec().end_note.as_deref(), Some("2 Designs"));
    }

    #[test]
    fn every_unrecorded_run_of_an_item_folds_into_one_column_band() {
        let stat = Stat { key: String::new(), name: TextValue::Known(widget_data::Text::new("Speed").unwrap()), panel: TextValue::Known(widget_data::Text::new("Base Stats").unwrap()), order: 0, higher: None, percent: false, format: None };
        let block = [(&stat, vec![v(1), nr()]), (&stat, vec![nr(), nr()]), (&stat, vec![v(1), v(0)]), (&stat, vec![v(1), nr()])];
        let banded = runs(&block, &[0, 1], 2);
        let parts = |i: usize| banded.iter().map(|row| row[i].map(|band| band.part)).collect::<Vec<_>>();
        assert_eq!(parts(0), [None, Some(BandPart::Single), None, None], "a lone missing cell is a band of one");
        assert_eq!(parts(1), [Some(BandPart::First), Some(BandPart::Last), None, Some(BandPart::Single)], "a recorded zero breaks the run");
        assert_eq!(runs(&block, &[0], 2)[0][1], None, "an absent item reads Not At This Date, not a band");
    }
}
