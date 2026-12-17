use std::sync::Arc;

use dataset::State;
use dataset::countries::COUNTRIES;
use dataset::rows::reason;
use dataset::stat_panels::{DIVISION_ROW, STAT_PANELS};
use views::compare::{self, Item, Sheet, Shows, Stat};
use views::series::Labels;
use views::{Beside, Choices, Choose, Family, Followed, OptionKind, OptionSpec, Options, Population, Program, Read, Side, Unset, View};
use widget_data::model::{Cell, RowKey, Valid};
use widget_data::{TextValue, Value};
use widget_models::table::TableModel;

use crate::chosen;
use crate::template_view::NO_DESIGNER_STATS;
use crate::templates::{COUNTER, COUNTRY, FIELDED, NAME, ORDINAL, TEMPLATES};

pub const KIND: &str = "template-comparison";
const CHOOSE: &str = "Choose Templates";
const NOT_READ: &str = "The division templates were not read at this hour";
pub const NONE_FIELDED: &str = "None of this country\u{2019}s templates fields a division at this hour";
const LEADING: usize = 2;

static TEMPLATE_CHOICES: Choices = Choices { dataset: &TEMPLATES, key: "", label: NAME.key, art: Some(COUNTER.key), group: Some(COUNTRY.key), choose: CHOOSE, find: "Find A Template", every: None, unset: Unset::Lead(most_fielded_of) };

fn base_tag(text: &str) -> &str {
    text.split_once('#').map_or(text, |(tag, _)| tag)
}

pub fn most_fielded_of(country: &str, state: &State, _: &Beside<'_>) -> Result<Followed<Vec<String>>, String> {
    if let Some(why) = &state.missing {
        return Err(why.to_string());
    }
    let t = &state.table;
    let at = |key: &str| t.column(key).ok_or_else(|| format!("land.templates holds no {key} column"));
    let (country_c, fielded_c, ordinal_c) = (at(COUNTRY.key)?, at(FIELDED.key)?, at(ORDINAL.key)?);
    let wanted = base_tag(country);
    let mut fielded = Vec::new();
    for row in 0..t.len() {
        if !matches!(t.cell(row, country_c), Cell::Text(TextValue::Known(tag)) if base_tag(tag.as_str()) == wanted) {
            continue;
        }
        let Some(count) = chosen::number(t, row, fielded_c) else {
            let why = t.cell(row, fielded_c).value().and_then(Value::reason);
            return Err(why.map_or(chosen::ABSENT, |why| why.as_str()).to_owned());
        };
        if count > 0 {
            let ordinal = chosen::number(t, row, ordinal_c).unwrap_or(i128::MAX);
            fielded.push((count, ordinal, t.rows()[row].key.as_str()));
        }
    }
    fielded.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(b.2)));
    if fielded.is_empty() {
        return Ok(Followed::Absent(widget_data::body::Why::sentence(NONE_FIELDED)));
    }
    Ok(Followed::Row(fielded.into_iter().take(LEADING).map(|(.., key)| key.to_owned()).collect()))
}

pub const TEMPLATES_OPTION: OptionSpec = OptionSpec { name: "templates", label: "Templates", kind: OptionKind::Rows(&TEMPLATE_CHOICES) };

const READS: &[Read] = &[Read { dataset: &STAT_PANELS, params: &[] }, Read { dataset: &TEMPLATES, params: &[] }, Read { dataset: &COUNTRIES, params: &[] }];

fn read<'s>(beside: &Beside<'s>) -> Result<&'s State, widget_data::missing::Missing> {
    match beside.of(&TEMPLATES) {
        Some(Side::Read(state)) => state.missing.as_ref().map_or(Ok(state.as_ref()), |why| Err(why.clone())),
        Some(Side::Without(why)) => Err(why.clone()),
        None => Err(NOT_READ.into()),
    }
}

pub fn item(templates: &State, labels: &Labels, key: &str) -> Item {
    let t = &templates.table;
    let row = t.position(&RowKey::from(key));
    let cell = |column: &str| row.and_then(|row| t.column(column).map(|c| t.cell(row, c)));
    let name = match cell(NAME.key) {
        Some(Cell::Text(text)) => text.clone(),
        _ => TextValue::NotRecorded(reason(NOT_READ)),
    };
    let art = match cell(COUNTER.key) {
        Some(Cell::Art(art)) => Some(art.clone()),
        _ => None,
    };
    let country = match cell(COUNTRY.key) {
        Some(Cell::Text(TextValue::Known(tag))) => Some(Arc::from(tag.as_str())),
        _ => None,
    };
    let tag = country.as_deref().map(|held: &str| held.split('#').next().unwrap_or(held));
    let (held, flag) = tag.map_or((None, None), |tag| match labels.slots(tag).as_slice() {
        [slot] => {
            let (name, _, flag) = labels.who(*slot);
            (name.text().map(|name| Arc::from(name.as_str())), flag)
        }
        _ => (None, None),
    });
    Item { key: Arc::from(key), name, art, flag, tag: tag.map(Arc::from), country: held.or_else(|| tag.map(Arc::from)), present: row.is_some() }
}

fn comparison(options: &Options, panels: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let templates = read(beside).map_err(views::not_recorded)?;
    let labels = Labels::of(beside);
    let saved = options.rows(TEMPLATES_OPTION.name);
    let keys: Vec<Arc<str>> = if saved.is_empty() { views::choices::any(options, beside, &TEMPLATES_OPTION)?.keys.into_iter().map(Arc::from).collect() } else { saved.to_vec() };
    let items: Vec<Item> = keys.iter().map(|key| item(templates, &labels, key)).collect();
    let t = &templates.table;
    let rows: Vec<Stat> = compare::stats(panels, DIVISION_ROW).map_err(views::not_recorded)?.into_iter().map(|stat| Stat { format: t.column(&stat.key).map(|column| t.columns()[column].format.clone()), ..stat }).collect();
    let keys: Vec<Arc<str>> = items.iter().map(|item| Arc::clone(&item.key)).collect();
    let value = |i: usize, stat: &Stat| -> Value {
        let Some(row) = t.position(&RowKey::from(&*keys[i])) else { return Value::NotRecorded(reason(NOT_READ)) };
        match t.column(&stat.key) {
            Some(column) => t.cell(row, column).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(NOT_READ))),
            None => Value::NotRecorded(reason(NO_DESIGNER_STATS)),
        }
    };
    compare::build(&Sheet { hour, option: TEMPLATES_OPTION.name, noun: ("Template", "Templates"), choose: CHOOSE, items, stats: rows, shows: Shows::Every, value: &value })
}

pub static DEFAULT: View = View {
    kind: KIND,
    view: "default",
    title: "Template Comparison",
    group: "Army",
    label: "Table",
    family: Family::Table,
    reads: READS,
    options: &[views::common::COUNTRY, TEMPLATES_OPTION],
    choose: Some(Choose { option: TEMPLATES_OPTION.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Table(comparison)),
};
