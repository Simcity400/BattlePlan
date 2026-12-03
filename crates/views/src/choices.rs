use dataset::State;
use widget_core::model::Cell;
use widget_core::{Art, TextValue};

use crate::common::COUNTRY;
use crate::{Beside, Choices, Followed, OptionKind, OptionSpec, Options, Side, Unset};

pub struct Picked<'s> {
    pub key: String,
    pub state: &'s State,
    pub row: usize,
    pub followed: bool,
}

impl Picked<'_> {
    pub fn label(&self, choices: &Choices) -> TextValue {
        label_of(choices, self.state, self.row)
    }
}

pub struct Picks<'s> {
    pub state: &'s State,
    pub every: bool,
    pub keys: Vec<String>,
    pub rows: Vec<usize>,
    pub gone: Option<String>,
}

impl Picks<'_> {
    pub fn holds(&self, key: &str) -> bool {
        self.every || self.keys.iter().any(|k| k == key)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub key: String,
    pub label: String,
    pub art: Option<Art>,
    pub group: Option<String>,
}

pub fn absent(option: &OptionSpec, keys: &[&str]) -> String {
    match keys {
        [one] => format!("{} {one} is not in this recording at this hour", option.label),
        many => format!("{} {} are not in this recording at this hour", option.label, many.join(", ")),
    }
}

pub fn gone(option: &OptionSpec, key: &str) -> String {
    format!("{}, so this view draws nothing", absent(option, &[key]))
}

fn spec(option: &OptionSpec) -> Result<&'static Choices, String> {
    option.kind.choices().ok_or_else(|| format!("The option {} is not a choice of the recording's rows", option.name))
}

fn rows<'s>(option: &OptionSpec, choices: &Choices, beside: &Beside<'s>) -> Result<&'s State, String> {
    match beside.of(choices.dataset) {
        Some(Side::Read(state)) => match &state.missing {
            Some(why) => Err(why.to_string()),
            None => Ok(state.as_ref()),
        },
        Some(Side::Without(why)) => Err(why.to_string()),
        None => Err(format!("This view takes its {} choices from {}, and it was not read", option.label.to_lowercase(), choices.dataset.name)),
    }
}

fn has_label(choices: &Choices, state: &State, row: usize) -> bool {
    let t = &state.table;
    t.column(choices.label).is_none_or(|c| !matches!(t.cell(row, c), Cell::Empty))
}

fn key_at<'s>(choices: &Choices, state: &'s State, row: usize) -> Option<&'s str> {
    if !has_label(choices, state, row) {
        return None;
    }
    let t = &state.table;
    if choices.key.is_empty() {
        return t.rows().get(row).map(|r| r.key.as_str());
    }
    match t.column(choices.key).map(|c| t.cell(row, c)) {
        Some(Cell::Text(TextValue::Known(key))) => Some(key.as_str()),
        _ => None,
    }
}

fn find(choices: &Choices, state: &State, key: &str) -> Option<usize> {
    (0..state.table.len()).find(|&row| key_at(choices, state, row) == Some(key))
}

fn label_of(choices: &Choices, state: &State, row: usize) -> TextValue {
    let t = &state.table;
    match t.column(choices.label).map(|c| t.cell(row, c)) {
        Some(Cell::Text(text)) => text.clone(),
        _ => TextValue::from_option(key_at(choices, state, row), widget_core::Reason::new("The recording holds no name for this choice").expect("fixed reason")),
    }
}

fn followed(choices: &Choices, options: &Options, state: &State) -> Result<Followed<String>, String> {
    let Unset::Follow(rule) = choices.unset else { return Err(choices.choose.to_owned()) };
    let country = options.country(COUNTRY.name).ok_or_else(|| format!("Choose a country, or {}", choices.choose.to_lowercase()))?;
    rule(country, state)
}

pub fn one_followed<'s>(options: &Options, beside: &Beside<'s>, option: &OptionSpec) -> Result<Followed<Picked<'s>>, String> {
    let choices = spec(option)?;
    let state = rows(option, choices, beside)?;
    let (key, followed) = match options.row(option.name) {
        Some(key) => (key.to_owned(), false),
        None => match followed(choices, options, state)? {
            Followed::Row(key) => (key, true),
            Followed::Absent(why) => return Ok(Followed::Absent(why)),
        },
    };
    let row = find(choices, state, &key).ok_or_else(|| gone(option, &key))?;
    Ok(Followed::Row(Picked { key, state, row, followed }))
}

pub fn one<'s>(options: &Options, beside: &Beside<'s>, option: &OptionSpec) -> Result<Picked<'s>, String> {
    match one_followed(options, beside, option)? {
        Followed::Row(picked) => Ok(picked),
        Followed::Absent(why) => Err(why),
    }
}

pub fn any<'s>(options: &Options, beside: &Beside<'s>, option: &OptionSpec) -> Result<Picks<'s>, String> {
    let choices = spec(option)?;
    let state = rows(option, choices, beside)?;
    let saved = options.rows(option.name);
    let wanted: Vec<String> = match (saved.is_empty(), choices.unset) {
        (false, _) => saved.iter().map(|key| key.to_string()).collect(),
        (true, Unset::Every) => return Ok(Picks { state, every: true, keys: Vec::new(), rows: (0..state.table.len()).collect(), gone: None }),
        (true, Unset::Follow(_)) => match followed(choices, options, state)? {
            Followed::Row(key) => vec![key],
            Followed::Absent(why) => return Err(why),
        },
        (true, Unset::Choose) => return Err(choices.choose.to_owned()),
    };
    let held: Vec<usize> = (0..state.table.len()).filter(|&row| key_at(choices, state, row).is_some_and(|key| wanted.iter().any(|w| w == key))).collect();
    let (keys, missing): (Vec<String>, Vec<String>) = wanted.into_iter().partition(|key| held.iter().any(|&row| key_at(choices, state, row) == Some(key.as_str())));
    let missing: Vec<&str> = missing.iter().map(String::as_str).collect();
    if keys.is_empty() {
        return Err(format!("{}, so this view draws nothing", absent(option, &missing)));
    }
    let gone = (!missing.is_empty()).then(|| absent(option, &missing));
    Ok(Picks { state, every: false, keys, rows: held, gone })
}

pub fn listed(choices: &Choices, state: &State) -> Vec<Listed> {
    let t = &state.table;
    let text = |row: usize, column: Option<&str>| match column.and_then(|c| t.column(c)).map(|c| t.cell(row, c)) {
        Some(Cell::Text(text)) => text.text().map(|text| text.as_str().to_owned()),
        _ => None,
    };
    let mut out: Vec<Listed> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for row in 0..t.len() {
        let Some(key) = key_at(choices, state, row) else { continue };
        if !seen.insert(key) {
            continue;
        }
        let art = match choices.art.and_then(|c| t.column(c)).map(|c| t.cell(row, c)) {
            Some(Cell::Art(art)) => Some(art.clone()),
            _ => None,
        };
        out.push(Listed { key: key.to_owned(), label: text(row, Some(choices.label)).unwrap_or_else(|| key.to_owned()), art, group: text(row, choices.group) });
    }
    out.sort_by(|a, b| (&a.group, &a.label, &a.key).cmp(&(&b.group, &b.label, &b.key)));
    out
}

pub fn hosted(view: &crate::View, option: &OptionSpec) -> Result<(), &'static str> {
    let Some(choices) = option.kind.choices() else { return Ok(()) };
    if !view.beside().iter().any(|read| read.dataset.name == choices.dataset.name) {
        return Err("its choices dataset is not one of the view's reads beside its first");
    }
    if choices.dataset.shape != dataset::Shape::Table {
        return Err("its choices dataset is not a table");
    }
    if matches!(choices.unset, Unset::Follow(_)) && !view.options.iter().any(|o| o.name == COUNTRY.name && o.kind == OptionKind::Country) {
        return Err("it follows the header country, and the view has no country option to follow it with");
    }
    if matches!(option.kind, OptionKind::Row(_)) && matches!(choices.unset, Unset::Every) {
        return Err("a single choice cannot stand for every row when unset");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape, State};
    use widget_core::model::{Cell, Column, RowKey, Table};
    use widget_core::{Reason, Text, TextValue};

    use super::*;
    use crate::{OptionValue, Read};

    static MIXED: Descriptor = Descriptor {
        name: "test.mixed-choices",
        version: 1,
        title: "Mixed",
        shape: Shape::Table,
        key: "row key",
        columns: &[ColumnSpec::new("id", CellKind::Text, "choice key"), ColumnSpec::new("label", CellKind::Text, "choice label")],
        cadence: Cadence::Hourly,
        content: false,
        params: &[],
        missing: "",
    };

    static MIXED_CHOICES: Choices = Choices {
        dataset: &MIXED,
        key: "id",
        label: "label",
        art: None,
        group: None,
        choose: "Choose an item",
        find: "Find an item",
        unset: Unset::Choose,
    };

    const ITEM: OptionSpec = OptionSpec { name: "item", label: "Item", kind: OptionKind::Row(&MIXED_CHOICES) };

    #[test]
    fn choices_skip_rows_with_an_empty_label_cell_and_keep_unrecorded_labels() {
        let mut table = Table::new(vec![Column::new("id", "Id"), Column::new("label", "Label")]);
        let known = |s: &str| Cell::Text(TextValue::Known(Text::new(s).unwrap()));
        table.push(RowKey::from("c:10.0"), vec![known("10.0"), Cell::Empty]).unwrap();
        table.push(RowKey::from("w:10.0"), vec![known("10.0"), known("First conflict")]).unwrap();
        table.push(RowKey::from("w:20.0"), vec![known("20.0"), Cell::Text(TextValue::NotRecorded(Reason::new("unnamed").unwrap()))]).unwrap();
        let state = Arc::new(State::new(table));
        let rows = listed(&MIXED_CHOICES, &state);
        assert_eq!(rows.iter().map(|r| (r.key.as_str(), r.label.as_str())).collect::<Vec<_>>(), [("20.0", "20.0"), ("10.0", "First conflict")]);
        let reads = [Read { dataset: &MIXED, params: &[] }];
        let sides = [Side::Read(Arc::clone(&state))];
        let beside = Beside::new(&reads, &sides);
        let options = Options::of(&[ITEM], [("item".to_owned(), OptionValue::Row(Some(Arc::from("10.0"))))]).unwrap();
        let picked = one(&options, &beside, &ITEM).unwrap();
        assert_eq!(picked.row, 1);
        assert_eq!(picked.label(&MIXED_CHOICES).text().map(Text::as_str), Some("First conflict"));
        let unnamed = Options::of(&[ITEM], [("item".to_owned(), OptionValue::Row(Some(Arc::from("20.0"))))]).unwrap();
        let picked = one(&unnamed, &beside, &ITEM).unwrap();
        assert!(matches!(picked.label(&MIXED_CHOICES), TextValue::NotRecorded(_)));
    }
}
