use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::rows::reason;
use dataset::{ART, NAME, PAINT, State, TAG};
use game_model::casualties::{LabelEntry, disambiguate_labels};
use views::common::{COUNTRIES, COUNTRY, FOLLOW, TOP};
use views::{Beside, Choose, Family, OptionKind, OptionSpec, Options, Population, Program, Read, Side, View};
use widget_bars::{BarsBuilder, BarsModel, Who};
use widget_core::date::format_day;
use widget_core::model::{Cell, Paint, RowKey, Valid};
use widget_core::{Art, Bound, Format, Text, TextValue, Value};
use widget_heat::{Entry, Head, MatrixBuilder, MatrixModel, Scale};

use crate::casualty_pairs::{CASUALTY_PAIRS, DEALT, FROM, NOT_AT_WAR, TO};
use crate::casualty_totals::LAST_HOUR;
use crate::factions::{FACTION, FACTION_NAME, FACTIONS};

pub const NOT_READ: &str = "This country's casualties were not read at this hour";
pub const UNHELD: &str = "No country holds this tag at this hour.";
pub const NONE_YET: &str = "No casualties between these countries yet.";
pub const OUTSIDE_SELECTION: &str = "Outside selected group";
pub const NO_COUNTRY: &str = "Choose a country to see its casualties with each opponent";
pub const NO_OPPONENT: &str = "No casualties with any opponent yet.";
pub const TAKEN_SIDE: &str = "Taken From Them";
pub const DEALT_SIDE: &str = "Dealt To Them";
const NO_NAME: &str = "The recording holds no name for this country.";

pub const BETWEEN: OptionSpec = OptionSpec {
    name: "between",
    label: "With Countries Chosen, Show",
    kind: OptionKind::Choice {
        choices: &[("touching", "Their Casualties With Anyone"), ("between", "Only Casualties Between Them")],
        default: "touching",
    },
};

pub const MATRIX_OPTIONS: &[OptionSpec] = &[BETWEEN, TOP, FOLLOW, COUNTRIES, views::chart::LEGEND, views::chart::HIDDEN];
const MATRIX_READS: &[Read] = &[Read { dataset: &CASUALTY_PAIRS, params: &[] }, Read { dataset: &FACTIONS, params: &[] }];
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

fn read_factions(beside: &Beside<'_>) -> HashMap<String, (String, String)> {
    let Some(Side::Read(state)) = beside.of(&FACTIONS) else { return HashMap::new() };
    if state.missing.is_some() {
        return HashMap::new();
    }
    let t = &state.table;
    let (Some(fac_col), Some(name_col)) = (t.column(FACTION.key), t.column(FACTION_NAME.key)) else {
        return HashMap::new();
    };
    let mut out = HashMap::with_capacity(t.len());
    for (row, r) in t.rows().iter().enumerate() {
        let Some(fid) = t.cell(row, fac_col).text().and_then(TextValue::text) else { continue };
        let label = t.cell(row, name_col).text().and_then(TextValue::text).map_or_else(|| fid.as_str().to_owned(), |s| s.as_str().to_owned());
        out.insert(r.key.as_str().to_owned(), (fid.as_str().to_owned(), label));
    }
    out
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
    paint: Option<Paint>,
    art: Option<Art>,
    last_hour: Option<i32>,
    faction: Option<(String, String)>,
    dealt: Value,
}

fn project_matrix(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<MatrixModel>, String> {
    let read = read_pairs(state)?;
    let factions = read_factions(beside);
    let (dealt_totals, taken_totals) = totals_by_entity(&read.pairs);
    let volume = |entity: u64| dealt_totals.get(&entity).map_or(0, size) + taken_totals.get(&entity).map_or(0, size);
    let everyone: BTreeSet<u64> = read.pairs.keys().flat_map(|&(a, b)| [a, b]).filter(|id| read.owners.contains_key(id)).collect();
    let chosen_tags = options.countries(COUNTRIES.name);
    let follow_tag = options.country(FOLLOW.name);
    let between_only = options.choice(BETWEEN.name) == "between";

    let mut chosen_entities: BTreeSet<u64> = BTreeSet::new();
    let mut unheld_tags: BTreeSet<Arc<str>> = BTreeSet::new();
    let resolve_tag = |tag: &str, entities: &mut BTreeSet<u64>, missing: &mut BTreeSet<Arc<str>>| {
        let matched: Vec<u64> = read.owners.values().filter(|owner| matches_owner(owner, tag)).map(|owner| owner.entity).collect();
        if matched.is_empty() {
            missing.insert(Arc::from(tag));
        } else {
            entities.extend(matched);
        }
    };

    let mut shown_entities: BTreeSet<u64> = BTreeSet::new();
    if chosen_tags.is_empty() {
        if everyone.is_empty() {
            return Err(NONE_YET.to_owned());
        }
        let mut candidates: Vec<u64> = everyone.iter().copied().collect();
        if let Some(limit) = options.count(TOP.name) {
            candidates.sort_by(|a, b| {
                volume(*b)
                    .cmp(&volume(*a))
                    .then_with(|| read.owners[a].tag.cmp(&read.owners[b].tag))
                    .then_with(|| read.owners[a].key.cmp(&read.owners[b].key))
            });
            candidates.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
        }
        shown_entities.extend(candidates);
        if let Some(tag) = follow_tag {
            resolve_tag(tag, &mut shown_entities, &mut unheld_tags);
        }
    } else {
        for tag in chosen_tags {
            resolve_tag(tag, &mut chosen_entities, &mut unheld_tags);
        }
        if let Some(tag) = follow_tag {
            resolve_tag(tag, &mut chosen_entities, &mut unheld_tags);
        }
        shown_entities.extend(chosen_entities.iter().copied());
        if !between_only {
            for &(from, to) in read.pairs.keys() {
                if (chosen_entities.contains(&from) || chosen_entities.contains(&to)) && read.owners.contains_key(&from) && read.owners.contains_key(&to) {
                    shown_entities.insert(from);
                    shown_entities.insert(to);
                }
            }
        }
    }

    let mut ends: Vec<AxisEnd> = Vec::with_capacity(shown_entities.len() + unheld_tags.len());
    for entity in shown_entities {
        let Some(owner) = read.owners.get(&entity) else { continue };
        let faction = owner.last_hour.is_none().then(|| factions.get(owner.key.as_str()).cloned()).flatten();
        let dealt = dealt_totals.get(&entity).cloned().unwrap_or(Value::Zero);
        ends.push(AxisEnd {
            key: owner.key.as_str().to_owned(),
            axis: Axis::Entity(entity),
            tag: owner.tag.clone(),
            base_name: owner.name.clone(),
            paint: owner.paint,
            art: owner.art.clone(),
            last_hour: owner.last_hour,
            faction,
            dealt,
        });
    }
    for tag in unheld_tags {
        ends.push(AxisEnd {
            key: format!("unheld:{tag}"),
            axis: Axis::Unheld,
            tag: tag.to_string(),
            base_name: TextValue::from_option(Some(&*tag), reason(UNHELD)),
            paint: None,
            art: None,
            last_hour: None,
            faction: None,
            dealt: Value::NotRecorded(reason(UNHELD)),
        });
    }

    fn axis_group(end: &AxisEnd) -> (u8, &str, &str) {
        match &end.faction {
            Some((id, name)) => (0u8, name.as_str(), id.as_str()),
            None => (1u8, "", ""),
        }
    }
    ends.sort_by(|a, b| {
        axis_group(a)
            .cmp(&axis_group(b))
            .then_with(|| size(&b.dealt).cmp(&size(&a.dealt)))
            .then_with(|| a.tag.cmp(&b.tag))
            .then_with(|| a.key.cmp(&b.key))
    });

    let base_labels: Vec<String> = ends.iter().map(|end| end.base_name.text().map_or_else(|| end.tag.clone(), |t| t.as_str().to_owned())).collect();
    let dates: Vec<Option<String>> = ends.iter().map(|end| end.last_hour.map(format_day)).collect();
    let label_entries: Vec<LabelEntry<'_>> = ends
        .iter()
        .enumerate()
        .map(|(i, end)| LabelEntry { label: base_labels[i].as_str(), departed_date: dates[i].as_deref(), fallback_suffix: end.key.as_str() })
        .collect();
    let labels = disambiguate_labels(&label_entries);

    let heads: Vec<Head> = ends
        .iter()
        .zip(labels)
        .map(|(end, label)| {
            let mut head = Head::new(with_label(&end.base_name, label)).short(&end.tag);
            if let Some(art) = &end.art {
                head = head.art(art.clone());
            }
            if let Some(paint) = data_paint(end.paint) {
                head = head.paint(paint);
            }
            if let Some((fid, fname)) = &end.faction {
                head = head.group(fid, fname);
            }
            head
        })
        .collect();

    let mut b = MatrixBuilder::new(hour, scale());
    b.placed(views::chart::legend_at(options)).hidden(&views::chart::hidden(options));
    b.corner("Dealt by ↓ · to →").own("—").wide().margin("Dealt in total", Format::Integer);
    for (end, head) in ends.iter().zip(&heads) {
        b.column(&end.key, head.clone());
    }
    let filtered = !chosen_tags.is_empty();
    for (from, head) in ends.iter().zip(&heads) {
        let mut row = b.row(&from.key, head.clone());
        let absent = match &from.axis {
            Axis::Entity(entity) => read.owners.get(entity).map_or_else(|| Value::NotRecorded(reason(NOT_READ)), |o| o.absent.clone()),
            Axis::Unheld => Value::NotRecorded(reason(UNHELD)),
        };
        row = row.absent(Entry::value(absent)).margin(from.dealt.clone());
        for to in ends.iter().filter(|to| to.key != from.key) {
            match (&from.axis, &to.axis) {
                (Axis::Entity(_), Axis::Unheld) => row = row.cell(&to.key, Entry::value(Value::NotRecorded(reason(UNHELD)))),
                (Axis::Entity(a), Axis::Entity(z)) => {
                    let in_scope = !filtered
                        || if between_only {
                            chosen_entities.contains(a) && chosen_entities.contains(z)
                        } else {
                            chosen_entities.contains(a) || chosen_entities.contains(z)
                        };
                    if !in_scope {
                        row = row.cell(&to.key, Entry::value(Value::NotApplicable(reason(OUTSIDE_SELECTION))));
                    } else if let Some(value) = read.pairs.get(&(*a, *z)) {
                        row = row.cell(&to.key, Entry::value(value.clone()));
                    }
                }
                (Axis::Unheld, _) => {}
            }
        }
    }
    b.build().map_err(|e| e.to_string())
}

pub(crate) fn resolve_subject(owners: &BTreeMap<u64, Owner>, tag: &str) -> Result<u64, String> {
    if let Some(owner) = owners.values().find(|o| o.key.as_str() == tag) {
        return Ok(owner.entity);
    }
    let matched: Vec<&Owner> = owners.values().filter(|o| matches_owner(o, tag)).collect();
    if matched.is_empty() {
        return Err(format!("No country holds {tag} at this hour"));
    }
    let live: Vec<&Owner> = matched.iter().copied().filter(|o| o.last_hour.is_none()).collect();
    match live.as_slice() {
        [one] => return Ok(one.entity),
        many if many.len() > 1 => return Err(format!("{tag} names more than one country at this hour, so its opponents cannot be told apart")),
        _ => {}
    }
    let latest_hour = matched.iter().filter_map(|o| o.last_hour).max();
    let latest: Vec<&Owner> = matched.into_iter().filter(|o| o.last_hour == latest_hour).collect();
    match latest.as_slice() {
        [one] => Ok(one.entity),
        _ => Err(format!("{tag} names more than one departed country, so its opponents cannot be told apart")),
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

pub fn opponents(options: &Options, state: &State, _: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, String> {
    let tag = options.country(COUNTRY.name).ok_or(NO_COUNTRY)?;
    let read = read_pairs(state)?;
    let subject = resolve_subject(&read.owners, tag)?;
    let opponents: BTreeSet<u64> = read
        .pairs
        .keys()
        .filter_map(|&(from, to)| (from == subject).then_some(to).or_else(|| (to == subject).then_some(from)))
        .filter(|id| read.owners.contains_key(id))
        .collect();
    if opponents.is_empty() {
        let mut b = BarsBuilder::butterfly(hour, TAKEN_SIDE, DEALT_SIDE, Format::Integer);
        b.empty(NO_OPPONENT);
        return b.build().map_err(|e| e.to_string());
    }
    let side = |from: u64, to: u64| read.pairs.get(&(from, to)).cloned().unwrap_or_else(|| Value::NotApplicable(reason(NOT_AT_WAR)));
    let mut rows: Vec<(&Owner, Value, Value)> = opponents.into_iter().map(|id| (&read.owners[&id], side(id, subject), side(subject, id))).collect();
    rows.sort_by(|a, b| (size(&b.1) + size(&b.2)).cmp(&(size(&a.1) + size(&a.2))).then_with(|| a.0.tag.cmp(&b.0.tag)).then_with(|| a.0.key.cmp(&b.0.key)));

    let base_labels: Vec<String> = rows.iter().map(|(owner, _, _)| base_label(owner)).collect();
    let dates: Vec<Option<String>> = rows.iter().map(|(owner, _, _)| owner.last_hour.map(format_day)).collect();
    let label_entries: Vec<LabelEntry<'_>> = rows
        .iter()
        .enumerate()
        .map(|(i, (owner, _, _))| LabelEntry { label: base_labels[i].as_str(), departed_date: dates[i].as_deref(), fallback_suffix: owner.key.as_str() })
        .collect();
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
    b.build().map_err(|e| e.to_string())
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
