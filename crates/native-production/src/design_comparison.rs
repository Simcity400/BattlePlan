use std::sync::Arc;

use dataset::State;
use dataset::countries::COUNTRIES;
use dataset::rows::reason;
use dataset::stat_panels::{EQUIPMENT as STAT_ROWS, STAT_PANELS};
use views::compare::{self, Item, Sheet, Shows, Stat};
use views::series::Labels;
use views::{Beside, Choices, Choose, Family, OptionKind, OptionSpec, Options, Population, Program, Read, Side, Unset, View};
use widget_data::model::{Cell, RowKey, Valid};
use widget_data::{TextValue, Value};
use widget_models::table::TableModel;

use crate::design_stats::{DESIGN_STATS, VALUE};
use crate::designs::{COUNTRY, DESIGN_ART, DESIGN_NAME, DESIGNS, FLAG};

pub const KIND: &str = "design-comparison";
const CHOOSE: &str = "Choose Designs";
const NOT_READ: &str = "The equipment designs were not read at this hour";

static DESIGN_CHOICES: Choices = Choices { dataset: &DESIGNS, key: "", label: DESIGN_NAME.key, art: Some(FLAG.key), group: Some(COUNTRY.key), choose: CHOOSE, find: "Find A Design", every: None, unset: Unset::Choose };

pub const DESIGNS_OPTION: OptionSpec = OptionSpec { name: "designs", label: "Designs", kind: OptionKind::Rows(&DESIGN_CHOICES) };

const READS: &[Read] = &[Read { dataset: &DESIGN_STATS, params: &[] }, Read { dataset: &DESIGNS, params: &[] }, Read { dataset: &STAT_PANELS, params: &[] }, Read { dataset: &COUNTRIES, params: &[] }];

fn read<'s>(beside: &Beside<'s>, dataset: &dataset::Descriptor) -> Result<&'s State, String> {
    match beside.of(dataset) {
        Some(Side::Read(state)) => state.missing.as_ref().map_or(Ok(state.as_ref()), |why| Err(why.to_string())),
        Some(Side::Without(why)) => Err(why.to_string()),
        None => Err(NOT_READ.to_owned()),
    }
}

pub fn item(designs: &State, labels: &Labels, key: &str) -> Item {
    let t = &designs.table;
    let row = t.position(&RowKey::from(key));
    let owner = key.split('/').next().unwrap_or(key);
    let tag = owner.split('#').next().unwrap_or(owner);
    let slot = owner.split_once('#').and_then(|(_, slot)| slot.parse::<u64>().ok());
    let (held, _, flag) = slot.map_or((TextValue::NotRecorded(reason(NOT_READ)), None, None), |slot| labels.who(slot));
    let cell = |column: &str| row.and_then(|row| t.column(column).map(|c| t.cell(row, c)));
    let name = match cell(DESIGN_NAME.key) {
        Some(Cell::Text(text)) => text.clone(),
        _ => TextValue::NotRecorded(reason(NOT_READ)),
    };
    let art = |column: &str| match cell(column) {
        Some(Cell::Art(art)) => Some(art.clone()),
        _ => None,
    };
    let country = held.text().map_or_else(|| Arc::from(tag), |name| Arc::from(name.as_str()));
    Item { key: Arc::from(key), name, art: art(DESIGN_ART.key), flag: flag.or_else(|| art(FLAG.key)), tag: Some(Arc::from(tag)), country: Some(country), present: row.is_some() }
}

fn comparison(options: &Options, stats: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let designs = read(beside, &DESIGNS).map_err(views::not_recorded)?;
    let labels = Labels::of(beside);
    let items: Vec<Item> = options.rows(DESIGNS_OPTION.name).iter().map(|key| item(designs, &labels, key)).collect();
    let rows = compare::stats(compare::panels(beside).map_err(views::not_recorded)?, STAT_ROWS).map_err(views::not_recorded)?;
    if let Some(why) = &stats.missing {
        return Err(views::not_recorded(why));
    }
    let t = &stats.table;
    let value_col = t.column(VALUE.key);
    let keys: Vec<Arc<str>> = items.iter().map(|item| Arc::clone(&item.key)).collect();
    let value = |i: usize, stat: &Stat| -> Value {
        let key = RowKey::new(format!("{}/{}", keys[i], stat.key));
        match (value_col, t.position(&key)) {
            (Some(column), Some(row)) => t.cell(row, column).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(NOT_READ))),
            _ => Value::NotRecorded(reason(NOT_READ)),
        }
    };
    compare::build(&Sheet { hour, option: DESIGNS_OPTION.name, noun: ("Design", "Designs"), choose: CHOOSE, items, stats: rows, shows: Shows::NonZero, value: &value })
}

pub static DEFAULT: View = View {
    kind: KIND,
    view: "default",
    title: "Design Comparison",
    group: "Economy",
    label: "Table",
    family: Family::Table,
    reads: READS,
    options: &[DESIGNS_OPTION],
    choose: Some(Choose { option: DESIGNS_OPTION.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Table(comparison)),
};
