use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use dataset::{State, TAG};
use views::common::COUNTRIES;
use views::series::Labels;
use views::{Beside, Options};
use widget_data::TextValue;
use widget_data::model::{Cell, Table};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Party {
    Own,
    Partner { name: &'static str, art: &'static str },
}

fn plain(tag: &str) -> &str {
    tag.split_once('#').map_or(tag, |(tag, _)| tag)
}

fn written(cell: &Cell) -> Option<&str> {
    match cell {
        Cell::Text(TextValue::Known(text) | TextValue::Partial { text, .. }) => Some(text.as_str()),
        _ => None,
    }
}

fn art_of(cell: &Cell) -> Option<&widget_data::Art> {
    match cell {
        Cell::Art(art) => Some(art),
        _ => None,
    }
}

pub fn kept<'a>(state: &'a State, options: &Options, beside: &Beside<'_>, parties: &[Party]) -> Cow<'a, State> {
    let chosen: HashSet<&str> = options.countries(COUNTRIES.name).iter().map(|tag| plain(tag)).collect();
    if chosen.is_empty() {
        return Cow::Borrowed(state);
    }
    let t = &state.table;
    let mut looks: HashMap<(String, Option<Arc<str>>), Vec<String>> = HashMap::new();
    if parties.iter().any(|party| matches!(party, Party::Partner { .. })) {
        for (tag, name, art) in Labels::of(beside).looks() {
            looks.entry((name, art)).or_default().push(tag);
        }
    }
    let own = t.column(TAG.key);
    let holds = |row: usize, party: &Party| match *party {
        Party::Own => own.and_then(|c| written(t.cell(row, c))).is_some_and(|tag| chosen.contains(plain(tag))),
        Party::Partner { name, art } => {
            let art = t.column(art).and_then(|c| art_of(t.cell(row, c)));
            match art.map(|art| &*art.short).filter(|tag| !tag.is_empty()) {
                Some(tag) => chosen.contains(plain(tag)),
                None => {
                    let name = t.column(name).and_then(|c| written(t.cell(row, c)));
                    name.and_then(|name| looks.get(&(name.to_owned(), art.map(|art| Arc::clone(&art.handle))))).is_some_and(|tags| tags.iter().any(|tag| chosen.contains(plain(tag))))
                }
            }
        }
    };
    let mut out = Table::new(t.columns().to_vec());
    for (row, held) in t.rows().iter().enumerate() {
        if parties.iter().any(|party| holds(row, party)) {
            let _ = out.push(held.key.clone(), held.cells.clone());
        }
    }
    Cow::Owned(State { table: out, missing: state.missing.clone(), population: state.population.clone() })
}
