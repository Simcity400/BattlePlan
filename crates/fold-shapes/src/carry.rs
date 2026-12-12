use std::collections::BTreeMap;

use crate::spans::Open;
use crate::table::{Numeric, Table};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Carry {
    None,
    Local,
    Union,
    Add,
    Concatenate,
    Continue,
}

impl Carry {
    pub fn name(self) -> &'static str {
        match self {
            Carry::None => "none (a join shows the run's own value, named)",
            Carry::Local => "local (nothing carries)",
            Carry::Union => "union (earlier rows kept, the run's own rows win)",
            Carry::Add => "add (numbers on the same row add)",
            Carry::Concatenate => "concatenate",
            Carry::Continue => "concatenate, a span open across the join continues",
        }
    }
}

pub fn by_key<K: Ord + Clone, C: Clone, A: Clone>(table: &Table<K, C, A>) -> Table<K, C, A> {
    let mut rows = table.rows.clone();
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    Table { attrs: table.attrs.clone(), rows }
}

fn merged<K: Ord + Clone, C: Clone, A: Clone>(prior: &Table<K, C, A>, local: &Table<K, C, A>, both: impl Fn(&[C], &[C]) -> Vec<C>) -> Table<K, C, A> {
    let mut rows: BTreeMap<K, Vec<C>> = prior.rows.iter().cloned().collect();
    for (key, cells) in &local.rows {
        let cells = match rows.get(key) {
            Some(before) => both(before, cells),
            None => cells.clone(),
        };
        rows.insert(key.clone(), cells);
    }
    Table { attrs: local.attrs.clone(), rows: rows.into_iter().collect() }
}

pub fn union<K: Ord + Clone, C: Clone, A: Clone>(prior: &Table<K, C, A>, local: &Table<K, C, A>) -> Table<K, C, A> {
    merged(prior, local, |_, now| now.to_vec())
}

pub fn add<K: Ord + Clone, C: Numeric, A: Clone>(prior: &Table<K, C, A>, local: &Table<K, C, A>) -> Table<K, C, A> {
    merged(prior, local, |before, now| {
        now.iter()
            .enumerate()
            .map(|(at, cell)| match (before.get(at).and_then(Numeric::split), cell.split()) {
                (Some((a, _)), Some((b, rest))) => C::join(a + b, &rest),
                _ => cell.clone(),
            })
            .collect()
    })
}

pub fn table<K: Ord + Clone, C: Numeric, A: Clone>(carry: Carry, prior: &Table<K, C, A>, local: &Table<K, C, A>) -> Table<K, C, A> {
    match carry {
        Carry::Union => union(prior, local),
        Carry::Add => add(prior, local),
        Carry::None | Carry::Local | Carry::Concatenate | Carry::Continue => by_key(local),
    }
}

pub fn continued<K: Ord + Clone, P: Clone + PartialEq, D: Clone>(before_join: &Open<K, P, D>, at_join: &Open<K, P, D>) -> Open<K, P, D> {
    let held: BTreeMap<&K, &P> = before_join.open.iter().map(|(key, value, _)| (key, value)).collect();
    let open = at_join.open.iter().map(|(key, value, began)| (key.clone(), value.clone(), *began && held.get(key) != Some(&value))).collect();
    Open { light: at_join.light.clone(), open }
}

pub fn not_carried(title: &str) -> String {
    format!("{title} counts from the start of this session, not of the branch: what the branch held before the load is not carried into it")
}
