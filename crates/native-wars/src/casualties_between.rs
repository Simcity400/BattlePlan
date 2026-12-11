use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::rows::reason;
use dataset::{ART, NAME, PAINT, State, TAG};
use game_model::casualties::{LabelEntry, disambiguate_labels};
use views::common::{COUNTRIES, COUNTRY, FOLLOW, TOP};
use views::matrix::{ORDER, arranged};
use views::series::LABELS;
use views::{Beside, Choose, Family, OptionKind, OptionSpec, Options, Population, Program, Read, View};
use widget_models::bars::{BarsBuilder, BarsModel, Who};
use widget_data::date::format_day;
use widget_data::model::{Cell, Paint, RowKey, Valid};
use widget_data::value::{Direction, Place, compare_shown, keep_places, ranks_zero};
use widget_data::{Art, Bound, Format, Text, TextValue, Value};
use widget_models::heat::{Entry, Head, MatrixBuilder, MatrixModel, Part, Scale};

use crate::casualty_pairs::{CASUALTY_PAIRS, DEALT, FROM, NOT_AT_WAR, TO};
use crate::casualty_totals::LAST_HOUR;

pub const NOT_READ: &str = "This country's casualties were not read at this hour";
pub const UNHELD: &str = "This country was not held at this hour.";
pub const NONE_YET: &str = "No country has taken war casualties from another yet";
pub const OUTSIDE_SELECTION: &str = "Outside selected group";
pub const NO_COUNTRY: &str = "Choose a country to see its casualties with each opponent";
pub const NO_OPPONENT: &str = "No Casualties Yet";
pub const TAKEN_SIDE: &str = "Taken From Them";
pub const DEALT_SIDE: &str = "Dealt To Them";
const NO_NAME: &str = "The recording holds no name for this country.";

pub const BETWEEN: OptionSpec = OptionSpec {
    name: "between",
    label: "With Chosen Countries, Show",
    kind: OptionKind::Choice {
        choices: &[("touching", "Their Casualties With Anyone"), ("between", "Only Casualties Between Them")],
        default: "touching",
    },
};

pub const MATRIX_OPTIONS: &[OptionSpec] = &[BETWEEN, TOP, FOLLOW, COUNTRIES, ORDER, views::chart::LEGEND, views::chart::HIDDEN];
const MATRIX_READS: &[Read] = &[
    Read { dataset: &CASUALTY_PAIRS, params: &[] },
    LABELS,
    Read { dataset: &crate::casualty_breakdown::CASUALTY_BREAKDOWN, params: &[] },
];
const TOTAL: &str = "Total";
const PAIR: &str = "{row} \u{2192} {column}";
const TITLE: &str = "Casualties Between Countries";
const CASUALTIES: &str = "Casualties";
const WAR_LABEL: &str = "War";
const NONE: &str = "None";
const OPPONENT_READS: &[Read] = &[Read { dataset: &CASUALTY_PAIRS, params: &[] }];

fn scale() -> Scale {
    Scale::sequential(Format::Integer)
}

fn data_paint(paint: Option<Paint>) -> Option<Paint> {
    match paint {
        Some(Paint::Role(_)) | None => None,
        Some(other) => Some(other),
    }
}

fn u64_cell(cell: &Cell) -> Option<u64> {
    let v = cell.value()?.measured()?;
    (v.scale() == 0).then(|| u64::try_from(v.trunc()).ok()).flatten()
}

fn i32_cell(cell: &Cell) -> Option<i32> {
    let v = cell.value()?.measured()?;
    (v.scale() == 0).then(|| i32::try_from(v.trunc()).ok()).flatten()
}

#[derive(Clone)]
pub(crate) struct Owner {
    pub(crate) entity: u64,
    pub(crate) key: RowKey,
    pub(crate) tag: String,
    pub(crate) name: TextValue,
    pub(crate) paint: Option<Paint>,
    pub(crate) art: Option<Art>,
    pub(crate) last_hour: Option<i32>,
    absent: Value,
}

pub(crate) struct ReadPairs {
    pub(crate) owners: BTreeMap<u64, Owner>,
    pub(crate) pairs: BTreeMap<(u64, u64), Value>,
}

pub(crate) fn read_pairs(state: &State) -> Result<ReadPairs, String> {
    if let Some(why) = &state.missing {
        return Err(why.to_string());
    }
    let t = &state.table;
    let col = |key: &str| t.column(key).ok_or_else(|| format!("wars.casualty-pairs holds no column {key}"));
    let (from_col, to_col, dealt_col) = (col(FROM.key)?, col(TO.key)?, col(DEALT.key)?);
    let (name_col, paint_col, art_col, tag_col, last_col) = (t.column(NAME.key), t.column(PAINT.key), t.column(ART.key), t.column(TAG.key), t.column(LAST_HOUR.key));
    let mut owners = BTreeMap::new();
    let mut pairs = BTreeMap::new();
    for (row, r) in t.rows().iter().enumerate() {
        let Some(from) = u64_cell(t.cell(row, from_col)) else { continue };
        let value = t.cell(row, dealt_col).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(NOT_READ)));
        match t.cell(row, to_col) {
            Cell::Empty => {
                let name = name_col.and_then(|c| t.cell(row, c).text().cloned()).unwrap_or_else(|| TextValue::NotRecorded(reason(NO_NAME)));
                let paint = paint_col.and_then(|c| t.cell(row, c).paint());
                let art = art_col.and_then(|c| t.cell(row, c).art().cloned());
                let tag = tag_col
                    .and_then(|c| t.cell(row, c).text())
                    .and_then(TextValue::text)
                    .map(|s| s.as_str().to_owned())
                    .unwrap_or_else(|| r.key.as_str().split_once('#').map_or_else(|| r.key.as_str().to_owned(), |(tag, _)| tag.to_owned()));
                let last_hour = last_col.and_then(|c| i32_cell(t.cell(row, c)));
                owners.insert(from, Owner { entity: from, key: r.key.clone(), tag, name, paint, art, last_hour, absent: value });
            }
            other => {
                if let Some(to) = u64_cell(other) {
                    pairs.insert((from, to), value);
                }
            }
        }
    }
    Ok(ReadPairs { owners, pairs })
}

fn matches_owner(owner: &Owner, want: &str) -> bool {
    if owner.key.as_str() == want {
        return true;
    }
    if want.contains('#') {
        return owner.key.as_str().split_once('@').is_some_and(|(base, _)| base == want);
    }
    owner.tag.split_once('#').map_or(owner.tag.as_str(), |(base, _)| base) == want
}

fn with_label(original: &TextValue, shown: String) -> TextValue {
    let Ok(text) = Text::new(shown) else { return original.clone() };
    match original {
        TextValue::Known(_) => TextValue::Known(text),
        TextValue::Partial { reason: why, bound, .. } => TextValue::Partial { text, reason: why.clone(), bound: *bound },
        other => other.clone(),
    }
}

fn base_label(owner: &Owner) -> String {
    owner.name.text().map_or_else(|| owner.tag.clone(), |t| t.as_str().to_owned())
}

fn add_values(a: &Value, b: &Value) -> Value {
    if matches!(a, Value::NotRecorded(_) | Value::NotApplicable(_) | Value::Pending(_)) {
        return a.clone();
    }
    if matches!(b, Value::NotRecorded(_) | Value::NotApplicable(_) | Value::Pending(_)) {
        return b.clone();
    }
    let Some(fa) = a.measured() else { return Value::NotRecorded(reason(NOT_READ)) };
    let Some(fb) = b.measured() else { return Value::NotRecorded(reason(NOT_READ)) };
    let Ok(sum) = fa.checked_add(fb) else { return Value::NotRecorded(reason(NOT_READ)) };
    match (a, b) {
        (Value::Partial { reason: why, bound: Bound::AtLeast, .. }, _) | (_, Value::Partial { reason: why, bound: Bound::AtLeast, .. }) => Value::partial(sum, why.clone(), Bound::AtLeast),
        (Value::Partial { reason: why, bound, .. }, _) | (_, Value::Partial { reason: why, bound, .. }) => Value::partial(sum, why.clone(), *bound),
        _ => Value::known(sum),
    }
}

fn size(value: &Value) -> i128 {
    value.measured().map_or(0, |v| v.trunc())
}

fn totals_by_entity(pairs: &BTreeMap<(u64, u64), Value>) -> (HashMap<u64, Value>, HashMap<u64, Value>) {
    let mut dealt: HashMap<u64, Value> = HashMap::new();
    let mut taken: HashMap<u64, Value> = HashMap::new();
    for (&(from, to), value) in pairs {
        dealt
            .entry(from)
            .and_modify(|sum| *sum = add_values(sum, value))
            .or_insert_with(|| value.clone());
        taken
            .entry(to)
            .and_modify(|sum| *sum = add_values(sum, value))
            .or_insert_with(|| value.clone());
    }
    (dealt, taken)
}

/// The top count's rule (ADR 1397), ranked by casualties dealt: a country keeps its place while it dealt or took something, as in the casualty butterfly, and an unread total is no zero.
fn topped(mut candidates: Vec<u64>, owners: &BTreeMap<u64, Owner>, (dealt, taken): (&HashMap<u64, Value>, &HashMap<u64, Value>), limit: Option<u32>) -> (Vec<u64>, Option<widget_data::body::Empty>) {
    let Some(limit) = limit else { return (candidates, None) };
    let side = |totals: &HashMap<u64, Value>, entity: &u64| totals.get(entity).cloned().unwrap_or(Value::Zero);
    let both = |entity: &u64| [side(dealt, entity), side(taken, entity)];
    let ranked: Vec<Value> = candidates.iter().map(|e| side(dealt, e)).collect();
    let mut nothing = None;
    if !ranks_zero(Direction::Descending, &ranked) {
        nothing = keep_places(&mut candidates, widget_data::body::NOTHING_RANKED, |_| false, |e| Place::of(&both(e)));
    }
    candidates.sort_by(|a, b| compare_shown((&both(a), owners[a].tag.as_str(), &owners[a].key), (&both(b), owners[b].tag.as_str(), &owners[b].key), Direction::Descending));
    candidates.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
    (candidates, nothing)
}

#[derive(Clone)]
enum Axis {
    Entity(u64),
    Unheld,
}

struct AxisEnd {
    key: String,
    axis: Axis,
    tag: String,
    base_name: TextValue,
    art: Option<Art>,
    last_hour: Option<i32>,
    dealt: Value,
}

fn project_matrix(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<MatrixModel>, views::Blocked> {
    let read = read_pairs(state).map_err(views::not_recorded)?;
    let (dealt_totals, taken_totals) = totals_by_entity(&read.pairs);
    let everyone: BTreeSet<u64> = read.pairs.keys().flat_map(|&(a, b)| [a, b]).filter(|id| read.owners.contains_key(id)).collect();
    let chosen_tags = options.countries(COUNTRIES.name);
    let between_only = options.choice(BETWEEN.name) == "between";

    let mut shown: BTreeSet<u64> = BTreeSet::new();
    let mut nothing = None;
    let mut unheld_tags: BTreeSet<Arc<str>> = BTreeSet::new();
    let resolve_tag = |tag: &str, entities: &mut BTreeSet<u64>, missing: &mut BTreeSet<Arc<str>>| {
        let matched: Vec<u64> = read.owners.values().filter(|owner| matches_owner(owner, tag)).map(|owner| owner.entity).collect();
        if matched.is_empty() {
            missing.insert(Arc::from(tag));
        } else {
            entities.extend(matched);
        }
    };
    if chosen_tags.is_empty() {
        if everyone.is_empty() {
            let mut b = MatrixBuilder::new(hour, scale());
            b.empty_because(NO_OPPONENT, NONE_YET);
            return b.build().map_err(views::not_built);
        }
        let (kept, empty) = topped(everyone.iter().copied().collect(), &read.owners, (&dealt_totals, &taken_totals), options.count(TOP.name));
        shown.extend(kept);
        nothing = empty;
    } else {
        for tag in chosen_tags {
            resolve_tag(tag, &mut shown, &mut unheld_tags);
        }
    }
    if let Some(tag) = options.country(FOLLOW.name).filter(|_| nothing.is_none()) {
        resolve_tag(tag, &mut shown, &mut unheld_tags);
    }

    let mut ends: Vec<AxisEnd> = Vec::with_capacity(shown.len() + unheld_tags.len());
    for &entity in &shown {
        let Some(owner) = read.owners.get(&entity) else { continue };
        let total = if between_only && !chosen_tags.is_empty() {
            let inside: Vec<&Value> = read.pairs.iter().filter(|((from, to), _)| *from == entity && shown.contains(to)).map(|(_, v)| v).collect();
            Value::sum(inside).unwrap_or_else(|_| Value::NotRecorded(reason(NOT_READ)))
        } else {
            dealt_totals.get(&entity).cloned().unwrap_or(Value::Zero)
        };
        ends.push(AxisEnd { key: owner.key.as_str().to_owned(), axis: Axis::Entity(entity), tag: owner.tag.clone(), base_name: owner.name.clone(), art: owner.art.clone(), last_hour: owner.last_hour, dealt: total });
    }
    ends.sort_by(|a, b| a.dealt.compare(&b.dealt, Direction::Descending).then_with(|| a.tag.cmp(&b.tag)).then_with(|| a.key.cmp(&b.key)));
    for tag in unheld_tags {
        ends.push(AxisEnd { key: format!("unheld:{tag}"), axis: Axis::Unheld, tag: tag.to_string(), base_name: TextValue::from_option(Some(&*tag), reason(UNHELD)), art: None, last_hour: None, dealt: Value::NotRecorded(reason(UNHELD)) });
    }
    let ends = arranged(ends, |e| e.key.as_str(), options.rows(ORDER.name));

    let base_labels: Vec<String> = ends.iter().map(|end| end.base_name.text().map_or_else(|| end.tag.clone(), |t| t.as_str().to_owned())).collect();
    let dates: Vec<Option<String>> = ends.iter().map(|end| end.last_hour.map(format_day)).collect();
    let ordinals: Vec<String> = (1..=ends.len()).map(|n| n.to_string()).collect();
    let label_entries: Vec<LabelEntry<'_>> = (0..ends.len()).map(|i| LabelEntry { label: base_labels[i].as_str(), departed_date: dates[i].as_deref(), fallback_suffix: ordinals[i].as_str() }).collect();
    let labels = disambiguate_labels(&label_entries);
    let heads: Vec<Head> = ends
        .iter()
        .zip(&labels)
        .map(|(end, label)| {
            let mut head = Head::new(with_label(&end.base_name, label.clone())).short(&end.tag);
            if let Some(art) = &end.art {
                head = head.art(art.clone());
            }
            head
        })
        .collect();
    let wars = crate::casualty_breakdown::pair_wars(beside);

    let manual = !options.rows(ORDER.name).is_empty();
    let tied = views::matrix::ties(&ends, |e| match e.axis {
        Axis::Entity(_) if !manual => e.dealt.measured().map(|v| v.trunc() as f64),
        _ => None,
    });
    let mut b = MatrixBuilder::new(hour, scale());
    if let Some(nothing) = nothing {
        b.empty_state(nothing);
    }
    b.margin(TOTAL, Format::Integer).figure(PAIR).drill(TITLE, CASUALTIES, CASUALTIES).legend(views::chart::legend_at(options)).hidden(&views::chart::hidden(options));
    if let Some(key) = options.country(FOLLOW.name).and_then(|tag| views::matrix::followed(ends.iter().filter(|e| e.tag == tag).map(|e| e.key.as_str()))) {
        b.follow(key);
    }
    for (end, head) in ends.iter().zip(&heads) {
        b.column(&end.key, head.clone());
    }
    for (i, (from, head)) in ends.iter().zip(&heads).enumerate() {
        let mut row = b.row(&from.key, head.clone());
        if let Some(t) = tied[i] {
            row = row.tie(t);
        }
        let absent = match &from.axis {
            Axis::Entity(entity) => read.owners.get(entity).map_or(Value::Zero, |o| o.absent.clone()),
            Axis::Unheld => Value::NotRecorded(reason(UNHELD)),
        };
        row = row.absent(Entry::value(absent)).margin(from.dealt.clone());
        for (j, to) in ends.iter().enumerate().filter(|(_, to)| to.key != from.key) {
            match (&from.axis, &to.axis) {
                (Axis::Entity(_), Axis::Unheld) => row = row.cell(&to.key, Entry::value(Value::NotRecorded(reason(UNHELD)))),
                (Axis::Entity(a), Axis::Entity(z)) => {
                    let Some(value) = read.pairs.get(&(*a, *z)) else { continue };
                    row = row.cell(&to.key, Entry::value(value.clone()));
                    let back = format!("{} \u{2192} {}", labels[j], labels[i]);
                    row = match read.pairs.get(&(*z, *a)) {
                        Some(v) => row.fact_value(&to.key, &back, v.clone(), Format::Integer),
                        None => row.fact(&to.key, &back, TextValue::Known(Text::new(NONE).expect("a fixed word"))),
                    };
                    match wars.get(&(from.key.clone(), to.key.clone())).map(Vec::as_slice) {
                        Some([one]) => row = row.fact(&to.key, WAR_LABEL, TextValue::Known(Text::new(one.name.as_str()).unwrap_or_else(|_| Text::new(NONE).expect("a fixed word")))),
                        Some(many) if many.len() > 1 => {
                            let parts = many.iter().map(|w| Part { key: Arc::from(w.key.as_str()), name: TextValue::Known(Text::new(w.name.as_str()).unwrap_or_else(|_| Text::new(NONE).expect("a fixed word"))), value: w.value.clone() }).collect();
                            row = row.parts(&to.key, parts);
                        }
                        _ => {}
                    }
                }
                (Axis::Unheld, _) => {}
            }
        }
    }
    b.build().map_err(views::not_built)
}

pub(crate) fn resolve_subject(owners: &BTreeMap<u64, Owner>, tag: &str) -> Result<u64, views::Blocked> {
    if let Some(owner) = owners.values().find(|o| o.key.as_str() == tag) {
        return Ok(owner.entity);
    }
    let matched: Vec<&Owner> = owners.values().filter(|o| matches_owner(o, tag)).collect();
    if matched.is_empty() {
        return Err(views::common::country_absent());
    }
    let live: Vec<&Owner> = matched.iter().copied().filter(|o| o.last_hour.is_none()).collect();
    match live.as_slice() {
        [one] => return Ok(one.entity),
        many if many.len() > 1 => return Err(views::common::shared_tag()),
        _ => {}
    }
    let latest_hour = matched.iter().filter_map(|o| o.last_hour).max();
    let latest: Vec<&Owner> = matched.into_iter().filter(|o| o.last_hour == latest_hour).collect();
    match latest.as_slice() {
        [one] => Ok(one.entity),
        _ => Err(views::not_recorded(format!("{tag} names more than one departed country, so its opponents cannot be told apart"))),
    }
}

fn format_integer(value: i128) -> String {
    let negative = value < 0;
    let digits = value.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + usize::from(negative));
    if negative {
        out.push('-');
    }
    for (i, ch) in digits.chars().enumerate() {
        let left = digits.len() - i;
        if i > 0 && left % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

pub fn opponents(options: &Options, state: &State, _: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, views::Blocked> {
    let tag = options.country(COUNTRY.name).ok_or_else(views::common::choose_country)?;
    let read = read_pairs(state).map_err(views::not_recorded)?;
    let subject = resolve_subject(&read.owners, tag)?;
    let opponents: BTreeSet<u64> = read
        .pairs
        .keys()
        .filter_map(|&(from, to)| (from == subject).then_some(to).or_else(|| (to == subject).then_some(from)))
        .filter(|id| read.owners.contains_key(id))
        .collect();
    if opponents.is_empty() {
        let mut b = BarsBuilder::butterfly(hour, TAKEN_SIDE, DEALT_SIDE, Format::Integer);
        match read.owners.get(&subject).and_then(|owner| owner.name.text()) {
            Some(name) => b.empty_because(NO_OPPONENT, &format!("{} has taken and dealt no war casualties yet", name.as_str())),
            None => b.empty(NO_OPPONENT),
        };
        return b.build().map_err(views::not_built);
    }
    let side = |from: u64, to: u64| read.pairs.get(&(from, to)).cloned().unwrap_or_else(|| Value::NotApplicable(reason(NOT_AT_WAR)));
    let mut rows: Vec<(&Owner, Value, Value)> = opponents.into_iter().map(|id| (&read.owners[&id], side(id, subject), side(subject, id))).collect();
    rows.sort_by(|a, b| (size(&b.1) + size(&b.2)).cmp(&(size(&a.1) + size(&a.2))).then_with(|| a.0.tag.cmp(&b.0.tag)).then_with(|| a.0.key.cmp(&b.0.key)));

    let base_labels: Vec<String> = rows.iter().map(|(owner, _, _)| base_label(owner)).collect();
    let dates: Vec<Option<String>> = rows.iter().map(|(owner, _, _)| owner.last_hour.map(format_day)).collect();
    let ordinals: Vec<String> = (1..=rows.len()).map(|n| n.to_string()).collect();
    let label_entries: Vec<LabelEntry<'_>> = (0..rows.len()).map(|i| LabelEntry { label: base_labels[i].as_str(), departed_date: dates[i].as_deref(), fallback_suffix: ordinals[i].as_str() }).collect();
    let labels = disambiguate_labels(&label_entries);

    let (dealt_totals, _) = totals_by_entity(&read.pairs);
    let mut b = BarsBuilder::butterfly(hour, TAKEN_SIDE, DEALT_SIDE, Format::Integer);
    b.unit("Casualties");
    if let Some(total_dealt) = dealt_totals.get(&subject).and_then(Value::measured)
        && let Ok(text) = Text::new(format!("Dealt in total: {}", format_integer(total_dealt.trunc())))
    {
        b.caption(TextValue::Known(text), None);
    }
    for ((owner, taken, dealt), label) in rows.into_iter().zip(labels) {
        let name = with_label(&owner.name, label);
        let who = match data_paint(owner.paint) {
            Some(paint) => Who::new(name, paint),
            None => Who::unpainted(name),
        };
        let who = match &owner.art {
            Some(art) => who.art(art.clone()),
            None => who,
        };
        b.sides_row(owner.key.as_str(), who, taken, dealt).country(owner.tag.split_once('#').map_or(owner.tag.as_str(), |(base, _)| base));
    }
    b.build().map_err(views::not_built)
}

pub static MATRIX: View = View {
    kind: "casualties-between",
    view: "matrix",
    title: "Casualties Between Countries",
    group: "Army",
    label: "Matrix",
    family: Family::HeatMatrix,
    reads: MATRIX_READS,
    options: MATRIX_OPTIONS,
    choose: None,
    program: Program::HeatMatrix(project_matrix),
};

pub static OPPONENTS: View = View {
    kind: "casualties-between",
    view: "opponents",
    title: "Casualties Between Countries",
    group: "Army",
    label: "By Opponent",
    family: Family::Bars,
    reads: OPPONENT_READS,
    options: &[COUNTRY],
    choose: Some(Choose { option: COUNTRY.name, prompt: NO_COUNTRY }),
    program: Program::BarsAt(opponents),
};
