use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use dataset::rows::reason;
use dataset::{Descriptor, State};
use widget_core::model::{Cell, Paint, RowKey, Valid};
use widget_core::{TextValue, Value};
use widget_heat::{Entry, Head, MatrixBuilder, MatrixModel, Scale};

use crate::common::{COUNTRIES, FOLLOW, TOP};
use crate::pairs::{self, Pairs};
use crate::series::Labels;
use crate::{Beside, Options, Side};

#[derive(Clone, Copy, Debug)]
pub struct Rank {
    pub by: &'static Descriptor,
    pub column: &'static str,
    pub none: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ranking {
    Look,
    Traffic,
}

#[derive(Clone, Copy, Debug)]
pub struct MatrixLook {
    pub value: &'static str,
    pub names: &'static Descriptor,
    pub corner: &'static str,
    pub own: &'static str,
    pub scale: fn() -> Scale,
    pub unread: &'static str,
    pub unheld: &'static str,
    pub rank: Option<Rank>,
    pub facts: &'static [&'static str],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chosen {
    Both,
    Rows,
    Columns,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Axis {
    Held(u64),
    Unheld(Arc<str>),
}

struct End {
    key: String,
    axis: Axis,
    head: Head,
    sort: String,
}

fn slot_of(key: &RowKey) -> Option<u64> {
    key.as_str().rsplit_once('#').and_then(|(_, s)| s.parse().ok())
}

fn data_paint(paint: Option<Paint>) -> Option<Paint> {
    match paint {
        Some(Paint::Role(_)) | None => None,
        Some(other) => Some(other),
    }
}

fn meta(look: &MatrixLook, beside: &Beside<'_>) -> HashMap<u64, (String, Option<String>)> {
    let Some(Side::Read(state)) = beside.of(look.names) else { return HashMap::new() };
    if state.missing.is_some() {
        return HashMap::new();
    }
    let tag = state.table.column(dataset::TAG.key);
    state
        .table
        .rows()
        .iter()
        .enumerate()
        .filter_map(|(at, row)| {
            let short = tag.and_then(|c| state.table.cell(at, c).text()).and_then(TextValue::text).map(|t| t.as_str().to_owned());
            Some((slot_of(&row.key)?, (row.key.as_str().to_owned(), short)))
        })
        .collect()
}

fn ranks(rank: &Rank, beside: &Beside<'_>) -> Result<HashMap<u64, i64>, String> {
    let state = match beside.of(rank.by) {
        Some(Side::Read(state)) => state,
        Some(Side::Without(why)) => return Err(why.to_string()),
        None => return Err(rank.none.to_owned()),
    };
    if let Some(why) = &state.missing {
        return Err(format!("Top countries cannot be ranked at this hour: {why}"));
    }
    let Some(column) = state.table.column(rank.column) else { return Ok(HashMap::new()) };
    let mut out: HashMap<u64, i64> = HashMap::with_capacity(state.table.len());
    for (at, row) in state.table.rows().iter().enumerate() {
        let Some(slot) = slot_of(&row.key) else { continue };
        if let Some(v) = state.table.cell(at, column).value().and_then(Value::measured) {
            let total = i64::try_from(v.trunc()).unwrap_or(i64::MAX);
            let held = out.entry(slot).or_insert(0);
            *held = (*held).max(total);
        }
    }
    Ok(out)
}

fn traffic(state: &State, read: &Pairs, at: usize, unread: &str) -> HashMap<u64, f64> {
    let mut out: HashMap<u64, f64> = HashMap::new();
    for (&(from, to), &row) in &read.pairs {
        let amount = pairs::value(state, row, at, unread).measured().map_or(0.0, |v| v.approx_f64().max(0.0));
        *out.entry(from).or_insert(0.0) += amount;
        *out.entry(to).or_insert(0.0) += amount;
    }
    out
}

fn held(slot: u64, labels: &Labels, meta: &HashMap<u64, (String, Option<String>)>) -> End {
    let (name, paint, art) = labels.who(slot);
    let (key, short) = meta.get(&slot).cloned().unwrap_or_else(|| (format!("#{slot}"), None));
    let sort = name.text().map(|t| t.as_str().to_owned()).or_else(|| short.clone()).unwrap_or_else(|| key.clone());
    let mut head = Head::new(name);
    if let Some(art) = art {
        head = head.art(art);
    }
    if let Some(paint) = data_paint(paint) {
        head = head.paint(paint);
    }
    if let Some(short) = short.as_deref() {
        head = head.short(short);
    }
    End { key, axis: Axis::Held(slot), head, sort }
}

fn unheld(look: &MatrixLook, tag: &str) -> End {
    let head = Head::new(TextValue::from_option(Some(tag), reason(look.unheld))).short(tag);
    End { key: format!("unheld:{tag}"), axis: Axis::Unheld(Arc::from(tag)), head, sort: tag.to_owned() }
}

fn sorted(mut ends: Vec<End>) -> Vec<End> {
    ends.sort_by(|a, b| a.sort.cmp(&b.sort).then_with(|| a.key.cmp(&b.key)));
    ends
}

fn partners(ends: &[End], read: &Pairs, labels: &Labels, meta: &HashMap<u64, (String, Option<String>)>, across: bool) -> Vec<End> {
    let picked: BTreeSet<u64> = ends.iter().filter_map(|end| if let Axis::Held(slot) = end.axis { Some(slot) } else { None }).collect();
    let found: BTreeSet<u64> = read
        .pairs
        .keys()
        .filter_map(|&(from, to)| {
            let (mine, other) = if across { (from, to) } else { (to, from) };
            picked.contains(&mine).then_some(other)
        })
        .collect();
    sorted(found.into_iter().map(|slot| held(slot, labels, meta)).collect())
}

fn axis(look: &MatrixLook, options: &Options, beside: &Beside<'_>, labels: &Labels, owners: &std::collections::BTreeMap<u64, Value>, meta: &HashMap<u64, (String, Option<String>)>, traffic: Option<&HashMap<u64, f64>>) -> Result<Vec<End>, String> {
    let chosen = options.countries(COUNTRIES.name);
    let mut slots: BTreeSet<u64> = BTreeSet::new();
    let mut tags: BTreeSet<Arc<str>> = BTreeSet::new();
    let add = |tag: &str, slots: &mut BTreeSet<u64>, tags: &mut BTreeSet<Arc<str>>| match labels.slots(tag).as_slice() {
        [] => {
            tags.insert(Arc::from(tag));
        }
        held => slots.extend(held),
    };
    if chosen.is_empty() {
        let mut candidates: Vec<u64> = owners.keys().copied().collect();
        match (options.count(TOP.name), traffic, &look.rank) {
            (Some(limit), Some(totals), _) => {
                let of = |slot: &u64| totals.get(slot).copied().unwrap_or(0.0);
                candidates.sort_by(|a, b| of(b).total_cmp(&of(a)).then_with(|| a.cmp(b)));
                candidates.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
            }
            (Some(limit), None, Some(rank)) => {
                let totals = ranks(rank, beside)?;
                candidates.sort_by(|a, b| totals.get(b).copied().unwrap_or(0).cmp(&totals.get(a).copied().unwrap_or(0)).then_with(|| a.cmp(b)));
                candidates.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
            }
            _ => {}
        }
        slots.extend(candidates);
    } else {
        chosen.iter().for_each(|tag| add(tag, &mut slots, &mut tags));
    }
    if let Some(tag) = options.country(FOLLOW.name) {
        add(tag, &mut slots, &mut tags);
    }
    Ok(sorted(slots.into_iter().map(|slot| held(slot, labels, meta)).chain(tags.iter().map(|tag| unheld(look, tag))).collect()))
}

pub fn matrix(look: &MatrixLook, options: &Options, state: &State, beside: &Beside<'_>, hour: i32) -> Result<Valid<MatrixModel>, String> {
    matrix_of(look, Chosen::Both, Ranking::Look, options, state, beside, hour)
}

pub fn matrix_of(look: &MatrixLook, chosen: Chosen, ranking: Ranking, options: &Options, state: &State, beside: &Beside<'_>, hour: i32) -> Result<Valid<MatrixModel>, String> {
    let picked = !options.countries(COUNTRIES.name).is_empty();
    let fast_owners = if ranking == Ranking::Look && (chosen == Chosen::Both || !picked) {
        pairs::indexed_owners(state, look.value, look.unread)?
    } else {
        None
    };
    let read = if fast_owners.is_none() { Some(pairs::read(state, look.value, look.unread)?) } else { None };
    let owners = fast_owners.as_ref().map(|f| &f.owners).unwrap_or_else(|| &read.as_ref().unwrap().owners);
    let at = pairs::column(state, look.value)?;
    let labels = Labels::from(beside, look.names);
    let meta = meta(look, beside);
    let traffic = (ranking == Ranking::Traffic).then(|| traffic(state, read.as_ref().unwrap(), at, look.unread));
    let ends = axis(look, options, beside, &labels, owners, &meta, traffic.as_ref())?;
    let (rows, columns) = match (chosen, picked) {
        (Chosen::Rows, true) => {
            let across = partners(&ends, read.as_ref().unwrap(), &labels, &meta, true);
            (ends, Some(across))
        }
        (Chosen::Columns, true) => {
            let down = partners(&ends, read.as_ref().unwrap(), &labels, &meta, false);
            (down, Some(ends))
        }
        _ => (ends, None),
    };
    let columns = columns.as_ref().unwrap_or(&rows);
    let facts: Vec<usize> = look.facts.iter().filter(|key| **key != look.value).map(|key| pairs::column(state, key)).collect::<Result<_, _>>()?;
    let mut b = MatrixBuilder::new(hour, (look.scale)());
    b.corner(look.corner).own(look.own);
    b.placed(crate::chart::legend_at(options)).hidden(&crate::chart::hidden(options));
    for end in columns {
        b.column(&end.key, end.head.clone());
    }
    for from in &rows {
        let mut row = b.row(&from.key, from.head.clone());
        let absent = match &from.axis {
            Axis::Held(slot) => owners.get(slot).cloned().unwrap_or_else(|| Value::NotRecorded(reason(look.unread))),
            Axis::Unheld(_) => Value::NotRecorded(reason(look.unheld)),
        };
        row = row.absent(Entry::value(absent));
        for to in columns.iter().filter(|to| to.key != from.key) {
            match (&from.axis, &to.axis) {
                (Axis::Held(_), Axis::Unheld(_)) => row = row.cell(&to.key, Entry::value(Value::NotRecorded(reason(look.unheld)))),
                (Axis::Held(a), Axis::Held(z)) => {
                    let pair = match (&read, &fast_owners) {
                        (Some(read), _) => read.pairs.get(&(*a, *z)).copied(),
                        (None, Some(fast)) => fast.pair(state, *a, *z),
                        (None, None) => None,
                    };
                    if let Some(pair) = pair {
                        row = row.cell(&to.key, Entry::value(pairs::value(state, pair, at, look.unread)));
                        for &c in &facts {
                            let spec = &state.table.columns()[c];
                            row = match state.table.cell(pair, c) {
                                Cell::Empty => row,
                                Cell::Text(text) => row.fact(&to.key, &spec.label, text.clone()),
                                _ => row.fact_value(&to.key, &spec.label, pairs::value(state, pair, c, look.unread), spec.format.clone()),
                            };
                        }
                    }
                }
                (Axis::Unheld(_), _) => {}
            }
        }
    }
    b.build().map_err(|e| e.to_string())
}
