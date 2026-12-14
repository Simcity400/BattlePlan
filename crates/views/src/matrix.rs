use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::rows::reason;
use dataset::{Descriptor, State};
use widget_data::model::{Cell, RowKey, Valid};
use widget_data::body::Empty;
use widget_data::value::{Bound, Direction, Place, keep_places, ranks_zero};
use widget_data::{Fixed, Format, TextValue, Value};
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
    pub axes: (&'static str, &'static str),
}

pub const OTHERS: &str = "Others";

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

fn ranks(rank: &Rank, beside: &Beside<'_>) -> Result<HashMap<u64, Value>, widget_data::missing::Missing> {
    let state = match beside.of(rank.by) {
        Some(Side::Read(state)) => state,
        Some(Side::Without(why)) => return Err(why.clone()),
        None => return Err(rank.none.into()),
    };
    if let Some(_) = &state.missing {
        return Err("Top countries cannot be ranked at this hour".into());
    }
    let Some(column) = state.table.column(rank.column) else { return Ok(HashMap::new()) };
    let mut out: HashMap<u64, Value> = HashMap::with_capacity(state.table.len());
    for (at, row) in state.table.rows().iter().enumerate() {
        let Some(slot) = slot_of(&row.key) else { continue };
        if let Some(v) = state.table.cell(at, column).value() {
            out.entry(slot).and_modify(|held| *held = most(held, v)).or_insert_with(|| v.clone());
        }
    }
    Ok(out)
}

fn most(held: &Value, v: &Value) -> Value {
    if v.compare(held, Direction::Descending).is_lt() { v.clone() } else { held.clone() }
}

fn traffic(state: &State, read: &Pairs, at: usize, unread: &str) -> HashMap<u64, Value> {
    let mut each: HashMap<u64, Vec<Value>> = HashMap::new();
    for (&(from, to), &row) in &read.pairs {
        let amount = pairs::value(state, row, at, unread);
        each.entry(from).or_default().push(amount.clone());
        each.entry(to).or_default().push(amount);
    }
    each.into_iter().map(|(slot, amounts)| (slot, traffic_of(&amounts, unread))).collect()
}

pub fn traffic_of(amounts: &[Value], unread: &str) -> Value {
    let read: Vec<Value> = amounts.iter().filter(|v| v.measured().is_some()).map(|v| if v.is_below_zero() { Value::Zero } else { v.clone() }).collect();
    let sum = Value::sum(&read).unwrap_or_else(|_| Value::NotRecorded(reason(unread)));
    let missing = amounts.iter().find_map(|v| match v {
        Value::NotRecorded(why) | Value::Pending(why) => Some(why),
        _ => None,
    });
    match (missing, sum.measured()) {
        (None, _) | (Some(_), None) => sum,
        (Some(why), Some(known)) if known > Fixed::ZERO => Value::partial(known, why.clone(), Bound::AtLeast),
        (Some(why), Some(_)) => Value::NotRecorded(why.clone()),
    }
}

pub fn grown(b: &mut MatrixBuilder, options: &Options) {
    let ranked = options.countries(COUNTRIES.name).is_empty();
    if let Some(chosen) = options.count(TOP.name).filter(|&chosen| ranked && options.room().is_some_and(|rows| rows > chosen)) {
        b.chosen(chosen);
    }
}

pub fn topped(mut candidates: Vec<u64>, score: &HashMap<u64, Value>, limit: Option<u32>, room: Option<u32>) -> (Vec<u64>, Option<Empty>) {
    let Some(limit) = limit.map(|chosen| room.map_or(chosen, |rows| chosen.max(rows))) else { return (candidates, None) };
    let of = |slot: &u64| score.get(slot).unwrap_or(&Value::Zero);
    let mut nothing = None;
    if !ranks_zero(Direction::Descending, candidates.iter().map(of)) {
        nothing = keep_places(&mut candidates, widget_data::body::NOTHING_RANKED, |_| false, |slot| Place::of([of(slot)]));
    }
    candidates.sort_by(|a, b| of(a).compare(of(b), Direction::Descending).then_with(|| a.cmp(b)));
    candidates.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
    (candidates, nothing)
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

fn axis(look: &MatrixLook, options: &Options, labels: &Labels, owners: &BTreeMap<u64, Value>, meta: &HashMap<u64, (String, Option<String>)>, score: &HashMap<u64, Value>) -> (Vec<End>, Option<Empty>) {
    let chosen = options.countries(COUNTRIES.name);
    let mut slots: BTreeSet<u64> = BTreeSet::new();
    let mut tags: BTreeSet<Arc<str>> = BTreeSet::new();
    let add = |tag: &str, slots: &mut BTreeSet<u64>, tags: &mut BTreeSet<Arc<str>>| match labels.slots(tag).as_slice() {
        [] => {
            tags.insert(Arc::from(tag));
        }
        held => slots.extend(held),
    };
    let of = |slot: &u64| score.get(slot).unwrap_or(&Value::Zero);
    let mut nothing = None;
    if chosen.is_empty() {
        let (kept, empty) = topped(owners.keys().copied().collect(), score, options.count(TOP.name), options.room());
        slots.extend(kept);
        nothing = empty;
    } else {
        chosen.iter().for_each(|tag| add(tag, &mut slots, &mut tags));
    }
    if let Some(tag) = options.country(FOLLOW.name).filter(|_| nothing.is_none()) {
        add(tag, &mut slots, &mut tags);
    }
    let mut ends: Vec<End> = slots.into_iter().map(|slot| held(slot, labels, meta)).collect();
    let rank = |e: &End| match e.axis {
        Axis::Held(slot) => Some(of(&slot)),
        Axis::Unheld(_) => None,
    };
    let ranked = |a: &End, b: &End| match (rank(a), rank(b)) {
        (Some(x), Some(y)) => x.compare(y, Direction::Descending),
        (x, y) => y.is_some().cmp(&x.is_some()),
    };
    ends.sort_by(|a, b| ranked(a, b).then_with(|| a.sort.cmp(&b.sort)).then_with(|| a.key.cmp(&b.key)));
    ends.extend(tags.iter().map(|tag| unheld(look, tag)));
    (arranged(ends, |e| e.key.as_str(), options.rows(ORDER.name)), nothing)
}

pub fn followed<'a>(mut matching: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let one = matching.next()?;
    matching.next().is_none().then_some(one)
}

pub fn matrix(look: &MatrixLook, ranking: Ranking, options: &Options, state: &State, beside: &Beside<'_>, hour: i32) -> Result<Valid<MatrixModel>, crate::Blocked> {
    let fast_owners = if ranking == Ranking::Look && look.total.is_none() && look.drill.is_none() { pairs::indexed_owners(state, look.value, look.unread).map_err(crate::not_recorded)? } else { None };
    let read = if fast_owners.is_none() { Some(pairs::read(state, look.value, look.unread).map_err(crate::not_recorded)?) } else { None };
    let owners = match (&fast_owners, &read) {
        (Some(f), _) => &f.owners,
        (None, Some(r)) => &r.owners,
        (None, None) => return Err(crate::not_recorded(format!("The pairs table holds no column {}", look.value))),
    };
    let at = pairs::column(state, look.value).map_err(crate::not_recorded)?;
    let labels = Labels::from(beside, look.names);
    let meta = meta(look, beside);
    let topped = options.count(TOP.name).is_some() && options.countries(COUNTRIES.name).is_empty();
    let score = match (ranking, &read, &look.rank) {
        (Ranking::Traffic, Some(read), _) => traffic(state, read, at, look.unread),
        (_, _, Some(rank)) if topped => ranks(rank, beside).map_err(crate::not_recorded)?,
        (_, _, Some(rank)) => ranks(rank, beside).unwrap_or_default(),
        _ => HashMap::new(),
    };
    let (ends, nothing) = axis(look, options, &labels, owners, &meta, &score);
    let pair = |a: u64, z: u64| match (&read, &fast_owners) {
        (Some(read), _) => read.pairs.get(&(a, z)).copied(),
        (None, Some(fast)) => fast.pair(state, a, z),
        (None, None) => None,
    };
    let facts: Vec<usize> = look.facts.iter().filter(|key| **key != look.value).map(|key| pairs::column(state, key)).collect::<Result<_, _>>().map_err(crate::not_recorded)?;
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
    if let Some(nothing) = nothing {
        b.empty_state(nothing);
    }
    grown(&mut b, options);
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
        b.total(t.header, (t.format)(), OTHERS);
    }
    b.axes(look.axes.0, look.axes.1);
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
    for from in &ends {
        let mut row = b.row(&from.key, from.head.clone());
        if let (Axis::Held(slot), false) = (&from.axis, manual) {
            row = row.tie(score.get(slot).cloned().unwrap_or(Value::Zero));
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
    b.build().map_err(crate::not_built)
}

#[cfg(test)]
mod tests {
    use super::{arranged, topped, traffic_of};
    use std::collections::HashMap;
    use std::sync::Arc;
    use widget_data::value::Bound;
    use widget_data::{Fixed, Reason, Value};

    #[test]
    fn an_unread_pair_is_carried_through_the_traffic_and_holds_its_place_in_a_top() {
        let why = Reason::new("The deal's amount was not recorded").unwrap();
        let unread = Value::NotRecorded(why.clone());
        let n = |v: i64| Value::known(Fixed::integer(i128::from(v)));
        assert_eq!(traffic_of(&[n(5), n(4)], "x"), n(9));
        assert_eq!(traffic_of(&[n(5), n(-2)], "x"), n(5), "a pair counts no less than zero");
        assert_eq!(traffic_of(&[Value::Zero, unread.clone()], "x"), unread, "an unread pair beside nothing read is not a zero");
        assert_eq!(traffic_of(&[n(5), unread.clone()], "x"), Value::partial(Fixed::integer(5), why, Bound::AtLeast), "and beside a read one leaves the sum a lower bound");

        let gaps = Value::partial(Fixed::ZERO, Reason::new("Hours missed").unwrap(), Bound::AtLeast);
        let score: HashMap<u64, Value> = [(1, n(9)), (2, unread), (3, Value::Zero), (4, gaps), (6, n(9))].into_iter().collect();
        assert_eq!(topped(vec![1, 2, 3, 4, 5, 6], &score, Some(10), None).0, [1, 6, 2], "a zero, a lower bound of zero and a country with nothing read hold no place; the unread one follows those that were read; a tie goes to the lower slot");
        assert_eq!(topped(vec![1, 2, 3, 4, 5, 6], &score, Some(1), None).0, [1]);
        assert_eq!(topped(vec![3, 1, 5], &score, None, None).0, [3, 1, 5], "without a top every country is listed");
        let empty = |slots: Vec<u64>| topped(slots, &score, Some(10), None).1.map(|e| (e.label().to_owned(), e.why().is_some()));
        assert_eq!(empty(vec![3]), Some(("No Country Above Zero".to_owned(), false)), "a top in which no country holds a place says so, and pins no followed country");
        assert_eq!(empty(vec![3, 4]), Some(("Nothing Seen".to_owned(), true)), "with a lower bound of zero among them it says what is known, with the reason");
    }

    #[test]
    fn the_rows_a_room_holds_grow_a_top_without_saving_it_and_never_past_the_countries_ranked() {
        let n = |v: i64| Value::known(Fixed::integer(i128::from(v)));
        let score: HashMap<u64, Value> = (1..=30u64).map(|slot| (slot, n(100 - i64::try_from(slot).unwrap()))).collect();
        let slots = || (1..=30u64).collect::<Vec<_>>();
        assert_eq!(topped(slots(), &score, Some(10), None).0.len(), 10, "a tile keeps the chosen top");
        assert_eq!(topped(slots(), &score, Some(10), Some(18)).0, (1..=18).collect::<Vec<_>>(), "a room that holds 18 rows draws the top 18, still in rank order");
        assert_eq!(topped(slots(), &score, Some(10), Some(6)).0.len(), 10, "a room smaller than the chosen top never cuts it");
        assert_eq!(topped(slots(), &score, Some(10), Some(400)).0.len(), 30, "and no room lists more countries than are ranked");
        assert_eq!(topped(slots(), &score, None, Some(18)).0.len(), 30, "without a top every country is listed, as before");
    }

    #[test]
    fn a_manual_order_keeps_its_countries_in_place_and_newcomers_follow_at_the_end() {
        let ranked = vec!["GER#1", "SOV#2", "ENG#3", "ITA#4"];
        let manual: Vec<Arc<str>> = ["ITA#4", "GONE#9", "GER#1"].into_iter().map(Arc::from).collect();
        assert_eq!(arranged(ranked, |k| k, &manual), ["ITA#4", "GER#1", "SOV#2", "ENG#3"]);
        assert_eq!(arranged(vec!["A", "B"], |k| k, &[]), ["A", "B"], "no manual order keeps the ranking");
    }
}
