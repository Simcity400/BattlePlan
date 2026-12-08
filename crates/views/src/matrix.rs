use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::rows::reason;
use dataset::{Descriptor, State};
use widget_data::model::{Cell, RowKey, Valid};
use widget_data::{Format, TextValue, Value};
use widget_models::heat::{Category, Entry, Head, MatrixBuilder, MatrixModel, Part, Scale};

use crate::common::{COUNTRIES, FOLLOW, TOP};
use crate::pairs::{self, Pairs};
use crate::series::Labels;
use crate::{Beside, Choices, OptionKind, OptionSpec, Options, Side, Unset};

pub static ORDER_CHOICES: Choices = Choices {
    dataset: &dataset::countries::COUNTRIES,
    key: "",
    label: "name",
    art: Some("art"),
    group: None,
    choose: "Choose Countries",
    find: "Find A Country",
    every: None,
    unset: Unset::Every,
};

pub const ORDER: OptionSpec = OptionSpec { name: widget_models::heat::MATRIX_ORDER, label: "Country Order", kind: OptionKind::Rows(&ORDER_CHOICES) };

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
pub struct Total {
    pub header: &'static str,
    pub format: fn() -> Format,
}

#[derive(Clone, Copy, Debug)]
pub struct Drill {
    pub title: &'static str,
    pub noun: &'static str,
    pub unit: &'static str,
    pub prefix: &'static str,
}

#[derive(Clone, Copy, Debug)]
pub struct Status {
    pub categories: fn() -> Vec<Category>,
    pub of: fn(&State, usize) -> Option<&'static str>,
    pub value: &'static str,
}

#[derive(Clone, Copy, Debug)]
pub struct MatrixLook {
    pub value: &'static str,
    pub names: &'static Descriptor,
    pub scale: fn() -> Scale,
    pub unread: &'static str,
    pub unheld: &'static str,
    pub rank: Option<Rank>,
    pub facts: &'static [&'static str],
    pub figure: Option<&'static str>,
    pub reverse: Option<&'static str>,
    pub total: Option<Total>,
    pub drill: Option<Drill>,
    pub status: Option<Status>,
    pub round: Option<fn(&Value) -> Value>,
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

fn ranks(rank: &Rank, beside: &Beside<'_>) -> Result<HashMap<u64, f64>, String> {
    let state = match beside.of(rank.by) {
        Some(Side::Read(state)) => state,
        Some(Side::Without(why)) => return Err(why.to_string()),
        None => return Err(rank.none.to_owned()),
    };
    if let Some(why) = &state.missing {
        return Err(format!("Top countries cannot be ranked at this hour: {why}"));
    }
    let Some(column) = state.table.column(rank.column) else { return Ok(HashMap::new()) };
    let mut out: HashMap<u64, f64> = HashMap::with_capacity(state.table.len());
    for (at, row) in state.table.rows().iter().enumerate() {
        let Some(slot) = slot_of(&row.key) else { continue };
        if let Some(v) = state.table.cell(at, column).value().and_then(Value::measured) {
            let held = out.entry(slot).or_insert(0.0);
            *held = held.max(v.approx_f64());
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
    let (name, _, art) = labels.who(slot);
    let (key, short) = meta.get(&slot).cloned().unwrap_or_else(|| (format!("#{slot}"), None));
    let sort = name.text().map(|t| t.as_str().to_owned()).or_else(|| short.clone()).unwrap_or_else(|| key.clone());
    let mut head = Head::new(name);
    if let Some(art) = art {
        head = head.art(art);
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

pub fn arranged<T>(ends: Vec<T>, key: impl Fn(&T) -> &str, manual: &[Arc<str>]) -> Vec<T> {
    let mut rest: Vec<Option<T>> = ends.into_iter().map(Some).collect();
    let mut out = Vec::with_capacity(rest.len());
    for want in manual {
        if let Some(found) = rest.iter_mut().find(|e| e.as_ref().is_some_and(|e| key(e) == &**want)) {
            out.extend(found.take());
        }
    }
    out.extend(rest.into_iter().flatten());
    out
}

fn axis(look: &MatrixLook, options: &Options, labels: &Labels, owners: &BTreeMap<u64, Value>, meta: &HashMap<u64, (String, Option<String>)>, score: &HashMap<u64, f64>) -> Vec<End> {
    let chosen = options.countries(COUNTRIES.name);
    let mut slots: BTreeSet<u64> = BTreeSet::new();
    let mut tags: BTreeSet<Arc<str>> = BTreeSet::new();
    let add = |tag: &str, slots: &mut BTreeSet<u64>, tags: &mut BTreeSet<Arc<str>>| match labels.slots(tag).as_slice() {
        [] => {
            tags.insert(Arc::from(tag));
        }
        held => slots.extend(held),
    };
    let of = |slot: &u64| score.get(slot).copied().unwrap_or(0.0);
    if chosen.is_empty() {
        let mut candidates: Vec<u64> = owners.keys().copied().collect();
        if let Some(limit) = options.count(TOP.name) {
            candidates.sort_by(|a, b| of(b).total_cmp(&of(a)).then_with(|| a.cmp(b)));
            candidates.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
        }
        slots.extend(candidates);
    } else {
        chosen.iter().for_each(|tag| add(tag, &mut slots, &mut tags));
    }
    if let Some(tag) = options.country(FOLLOW.name) {
        add(tag, &mut slots, &mut tags);
    }
    let mut ends: Vec<End> = slots.into_iter().map(|slot| held(slot, labels, meta)).collect();
    let rank = |e: &End| match e.axis {
        Axis::Held(slot) => of(&slot),
        Axis::Unheld(_) => f64::NEG_INFINITY,
    };
    ends.sort_by(|a, b| rank(b).total_cmp(&rank(a)).then_with(|| a.sort.cmp(&b.sort)).then_with(|| a.key.cmp(&b.key)));
    ends.extend(tags.iter().map(|tag| unheld(look, tag)));
    arranged(ends, |e| e.key.as_str(), options.rows(ORDER.name))
}

pub fn followed<'a>(mut matching: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let one = matching.next()?;
    matching.next().is_none().then_some(one)
}

pub fn ties<T>(ends: &[T], score: impl Fn(&T) -> Option<f64>) -> Vec<Option<u32>> {
    let mut group = 0u32;
    let mut last: Option<f64> = None;
    ends.iter()
        .map(|e| {
            let s = score(e)?;
            if last != Some(s) {
                group += 1;
                last = Some(s);
            }
            Some(group)
        })
        .collect()
}

pub fn matrix(look: &MatrixLook, ranking: Ranking, options: &Options, state: &State, beside: &Beside<'_>, hour: i32) -> Result<Valid<MatrixModel>, String> {
    let fast_owners = if ranking == Ranking::Look && look.total.is_none() && look.drill.is_none() { pairs::indexed_owners(state, look.value, look.unread)? } else { None };
    let read = if fast_owners.is_none() { Some(pairs::read(state, look.value, look.unread)?) } else { None };
    let owners = match (&fast_owners, &read) {
        (Some(f), _) => &f.owners,
        (None, Some(r)) => &r.owners,
        (None, None) => return Err(format!("The pairs table holds no column {}", look.value)),
    };
    let at = pairs::column(state, look.value)?;
    let labels = Labels::from(beside, look.names);
    let meta = meta(look, beside);
    let topped = options.count(TOP.name).is_some() && options.countries(COUNTRIES.name).is_empty();
    let score = match (ranking, &read, &look.rank) {
        (Ranking::Traffic, Some(read), _) => traffic(state, read, at, look.unread),
        (_, _, Some(rank)) if topped => ranks(rank, beside)?,
        (_, _, Some(rank)) => ranks(rank, beside).unwrap_or_default(),
        _ => HashMap::new(),
    };
    let ends = axis(look, options, &labels, owners, &meta, &score);
    let pair = |a: u64, z: u64| match (&read, &fast_owners) {
        (Some(read), _) => read.pairs.get(&(a, z)).copied(),
        (None, Some(fast)) => fast.pair(state, a, z),
        (None, None) => None,
    };
    let facts: Vec<usize> = look.facts.iter().filter(|key| **key != look.value).map(|key| pairs::column(state, key)).collect::<Result<_, _>>()?;
    let parts: Vec<usize> = match look.drill {
        Some(d) => (0..state.table.columns().len()).filter(|&c| state.table.columns()[c].key.len() > d.prefix.len() && state.table.columns()[c].key.starts_with(d.prefix)).collect(),
        None => Vec::new(),
    };
    let rounded = |v: Value| look.round.map_or_else(|| v.clone(), |r| r(&v));
    let parts_of = |pair: usize| -> Vec<Part> {
        parts
            .iter()
            .map(|&c| {
                let spec = &state.table.columns()[c];
                Part { key: Arc::from(&*spec.key), name: TextValue::from_option(Some(&spec.label), reason(look.unread)), value: rounded(pairs::value(state, pair, c, look.unread)) }
            })
            .filter(|p| !p.value.exact().is_some_and(widget_data::Fixed::is_zero))
            .collect()
    };
    let figure_of = |pair: usize, found: &[Part]| -> Value {
        let value = pairs::value(state, pair, at, look.unread);
        match (look.round, found.is_empty()) {
            (Some(_), false) if value.measured().is_some() => Value::sum(found.iter().map(|p| &p.value)).unwrap_or_else(|_| Value::NotRecorded(reason(look.unread))),
            _ => rounded(value),
        }
    };
    let totals: HashMap<u64, Value> = match (&look.total, &read) {
        (Some(_), Some(read)) => {
            let mut sums: HashMap<u64, Vec<Value>> = HashMap::new();
            for (&(from, _), &row) in &read.pairs {
                sums.entry(from).or_default().push(figure_of(row, &parts_of(row)));
            }
            sums.into_iter().map(|(k, v)| (k, Value::sum(v.iter()).unwrap_or_else(|_| Value::NotRecorded(reason(look.unread))))).collect()
        }
        _ => HashMap::new(),
    };
    let mut b = MatrixBuilder::new(hour, (look.scale)());
    b.legend(crate::chart::legend_at(options)).hidden(&crate::chart::hidden(options));
    if let Some(tag) = options.country(FOLLOW.name) {
        let slots = labels.slots(tag);
        if let Some(key) = followed(ends.iter().filter(|e| match &e.axis {
            Axis::Held(slot) => slots.contains(slot),
            Axis::Unheld(unheld) => &**unheld == tag,
        }).map(|e| e.key.as_str()))
        {
            b.follow(key);
        }
    }
    if let Some(f) = look.figure {
        b.figure(f);
    }
    if let Some(t) = &look.total {
        b.margin(t.header, (t.format)());
    }
    if let Some(d) = &look.drill {
        b.drill(d.title, d.noun, d.unit);
    }
    if let Some(st) = &look.status {
        for c in (st.categories)() {
            b.category(c);
        }
    }
    for end in &ends {
        b.column(&end.key, end.head.clone());
    }
    let manual = !options.rows(ORDER.name).is_empty();
    let tied = ties(&ends, |e| match e.axis {
        Axis::Held(slot) if !manual => Some(score.get(&slot).copied().unwrap_or(0.0)),
        _ => None,
    });
    for (from, tie) in ends.iter().zip(tied) {
        let mut row = b.row(&from.key, from.head.clone());
        if let Some(t) = tie {
            row = row.tie(t);
        }
        let absent = match &from.axis {
            Axis::Held(slot) => owners.get(slot).cloned().unwrap_or(Value::Zero),
            Axis::Unheld(_) => Value::NotRecorded(reason(look.unheld)),
        };
        row = row.absent(Entry::value(absent));
        if look.total.is_some() {
            row = row.margin(match &from.axis {
                Axis::Held(slot) => totals.get(slot).cloned().unwrap_or(Value::Zero),
                Axis::Unheld(_) => Value::NotRecorded(reason(look.unheld)),
            });
        }
        for to in ends.iter().filter(|to| to.key != from.key) {
            match (&from.axis, &to.axis) {
                (Axis::Held(_), Axis::Unheld(_)) => row = row.cell(&to.key, Entry::value(Value::NotRecorded(reason(look.unheld)))),
                (Axis::Held(a), Axis::Held(z)) => {
                    if let Some(template) = look.reverse {
                        let back = pair(*z, *a).map_or(Value::Zero, |p| figure_of(p, &parts_of(p)));
                        let name = |e: &End| e.head.name.text().map_or_else(|| e.sort.clone(), |t| t.as_str().to_owned());
                        let label = template.replace("{row}", &name(from)).replace("{column}", &name(to));
                        row = row.fact_value(&to.key, &label, back, state.table.columns()[at].format.clone());
                    }
                    let Some(pair) = pair(*a, *z) else { continue };
                    let found = parts_of(pair);
                    let value = figure_of(pair, &found);
                    row = match look.status.and_then(|st| (st.of)(state, pair).map(|k| (st, k))) {
                        Some((st, k)) => row.cell(&to.key, Entry::category(k)).fact_value(&to.key, st.value, value, state.table.columns()[at].format.clone()),
                        None => row.cell(&to.key, Entry::value(value)),
                    };
                    for &c in &facts {
                        let spec = &state.table.columns()[c];
                        row = match state.table.cell(pair, c) {
                            Cell::Empty => row,
                            Cell::Text(text) => row.fact(&to.key, &spec.label, text.clone()),
                            _ => row.fact_value(&to.key, &spec.label, pairs::value(state, pair, c, look.unread), spec.format.clone()),
                        };
                    }
                    for p in found.iter().filter(|p| p.value.measured().is_some()) {
                        row = row.fact_value(&to.key, &p.name.text().map_or_else(String::new, |t| t.as_str().to_owned()), p.value.clone(), state.table.columns()[at].format.clone());
                    }
                    if !found.is_empty() {
                        row = row.parts(&to.key, found);
                    }
                }
                (Axis::Unheld(_), _) => {}
            }
        }
    }
    b.build().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::arranged;
    use std::sync::Arc;

    #[test]
    fn a_manual_order_keeps_its_countries_in_place_and_newcomers_follow_at_the_end() {
        let ranked = vec!["GER#1", "SOV#2", "ENG#3", "ITA#4"];
        let manual: Vec<Arc<str>> = ["ITA#4", "GONE#9", "GER#1"].into_iter().map(Arc::from).collect();
        assert_eq!(arranged(ranked, |k| k, &manual), ["ITA#4", "GER#1", "SOV#2", "ENG#3"]);
        assert_eq!(arranged(vec!["A", "B"], |k| k, &[]), ["A", "B"], "no manual order keeps the ranking");
    }
}
