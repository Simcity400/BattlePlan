use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use dataset::State;
use dataset::countries::COUNTRIES;
use dataset::rows::reason;
use dataset::stat_panels::{EQUIPMENT as STAT_ROWS, STAT_PANELS};
use views::compare::{self, Item, Sheet, Shows, Stat};
use views::series::Labels;
use game_model::production_detail::{PURPOSE_CONVERTED, PURPOSE_REFIT, decode_design_rows};
use views::{Beside, Choices, Choose, Family, Followed, OptionKind, OptionSpec, Options, Population, Program, Read, Side, Unset, View};
use widget_data::model::{Cell, RowKey, Valid};
use widget_data::{TextValue, Value};
use widget_models::table::TableModel;

use crate::design_stats::{DESIGN_STATS, DesignStatRow, STATS, StatIndex};
use crate::designs::{COUNTRY, DESIGN_ART, DESIGN_NAME, DESIGNS, FLAG};
use crate::detail::produced::{PAYLOAD, PRODUCED_MODELS, TYPE_KEY};

pub const KIND: &str = "design-comparison";
const CHOOSE: &str = "Choose Designs";
const NOT_READ: &str = "The equipment designs were not read at this hour";

static DESIGN_CHOICES: Choices = Choices { dataset: &DESIGNS, key: "", label: DESIGN_NAME.key, art: Some(FLAG.key), group: Some(COUNTRY.key), choose: CHOOSE, find: "Find A Design", every: None, unset: Unset::Lead(most_produced_of) };

pub(crate) const DESIGNS_OPTION: OptionSpec = OptionSpec { name: "designs", label: "Designs", kind: OptionKind::Rows(&DESIGN_CHOICES) };

const READS: &[Read] = &[Read { dataset: &DESIGN_STATS, params: &[] }, Read { dataset: &DESIGNS, params: &[] }, Read { dataset: &STAT_PANELS, params: &[] }, Read { dataset: &COUNTRIES, params: &[] }, Read { dataset: &PRODUCED_MODELS, params: &[] }];

pub(crate) const NONE_PRODUCED: &str = "This country has produced no equipment design yet";
pub(crate) const NO_PAIR: &str = "This country has not yet produced two designs of one kind of equipment";
const LEADING: usize = 2;

pub(crate) fn most_produced_of(country: &str, designs: &State, beside: &Beside<'_>) -> Result<Followed<Vec<String>>, String> {
    let produced = match beside.of(&PRODUCED_MODELS) {
        Some(Side::Read(state)) if state.missing.is_none() => state,
        _ => return Ok(Followed::Row(Vec::new())),
    };
    if let Some(why) = &designs.missing {
        return Err(why.to_string());
    }
    let p = &produced.table;
    let (Some(kind_c), Some(payload_c)) = (p.column(TYPE_KEY.key), p.column(PAYLOAD.key)) else { return Ok(Followed::Row(Vec::new())) };
    let base = |tag: &str| tag.split_once('#').map_or(tag, |(tag, _)| tag).to_owned();
    let wanted = base(country);
    let by_variant: HashMap<&str, (usize, &str)> = designs.table.rows().iter().enumerate().filter_map(|(at, row)| row.key.as_str().rsplit_once('/').map(|(_, variant)| (variant, (at, row.key.as_str())))).collect();
    let mut kinds: BTreeMap<&str, (i64, Vec<(i64, usize, &str)>)> = BTreeMap::new();
    for (at, row) in p.rows().iter().enumerate() {
        let Some((owner, model)) = row.key.as_str().strip_prefix("M/").and_then(|rest| rest.rsplit_once('/')) else { continue };
        let (Some(variant), true) = (model.strip_prefix("d:"), base(owner) == wanted) else { continue };
        let (Cell::Text(TextValue::Known(kind)), Some(&(order, key))) = (p.cell(at, kind_c), by_variant.get(variant)) else { continue };
        let Some(payload) = p.cell(at, payload_c).text().and_then(TextValue::text) else { continue };
        let units: i64 = decode_design_rows(payload.as_str())?.iter().filter(|row| row.purpose != PURPOSE_REFIT && row.purpose != PURPOSE_CONVERTED).map(|row| row.units).sum();
        if units > 0 {
            let (total, made) = kinds.entry(kind.as_str()).or_default();
            *total += units;
            made.push((units, order, key));
        }
    }
    if kinds.is_empty() {
        return Ok(Followed::Absent(widget_data::body::Why::sentence(NONE_PRODUCED)));
    }
    let mut ranked: Vec<(i64, &str, Vec<(i64, usize, &str)>)> = kinds.into_iter().map(|(kind, (total, made))| (total, kind, made)).collect();
    ranked.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)));
    let Some((_, _, mut made)) = ranked.into_iter().find(|(_, _, made)| made.len() >= LEADING) else { return Ok(Followed::Absent(widget_data::body::Why::sentence(NO_PAIR))) };
    made.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    Ok(Followed::Row(made.into_iter().take(LEADING).map(|(.., key)| key.to_owned()).collect()))
}

fn read<'s>(beside: &Beside<'s>, dataset: &dataset::Descriptor) -> Result<&'s State, widget_data::missing::Missing> {
    match beside.of(dataset) {
        Some(Side::Read(state)) => state.missing.as_ref().map_or(Ok(state.as_ref()), |why| Err(why.clone())),
        Some(Side::Without(why)) => Err(why.clone()),
        None => Err(NOT_READ.into()),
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
    Item { key: Arc::from(key), name, art: art(DESIGN_ART.key), flag: flag.or_else(|| art(FLAG.key)), tag: Some(Arc::from(tag)), country: Some(country), detail: None, present: row.is_some() }
}

fn comparison(options: &Options, stats: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let designs = read(beside, &DESIGNS).map_err(views::not_recorded)?;
    let labels = Labels::of(beside);
    let saved = options.rows(DESIGNS_OPTION.name);
    let keys: Vec<Arc<str>> = if saved.is_empty() { views::choices::any(options, beside, &DESIGNS_OPTION)?.keys.into_iter().map(Arc::from).collect() } else { saved.to_vec() };
    let items: Vec<Item> = keys.iter().map(|key| item(designs, &labels, key)).collect();
    let rows = compare::stats(compare::panels(beside).map_err(views::not_recorded)?, STAT_ROWS).map_err(views::not_recorded)?;
    if let Some(why) = &stats.missing {
        return Err(views::not_recorded(why));
    }
    let t = &stats.table;
    let stats_col = t.column(STATS.key);
    let stat_index = StatIndex::from_table(t);
    let decoded: Vec<Option<DesignStatRow<'_>>> = items
        .iter()
        .map(|item| stats_col.and_then(|col| DesignStatRow::from_table(t, col, &item.key)))
        .collect();
    let value = |i: usize, stat: &Stat| match (&stat_index, &decoded[i]) {
        (Some(index), Some(row)) => row.value(index, &stat.key),
        _ => Value::NotRecorded(reason(NOT_READ)),
    };
    compare::build(&Sheet { hour, option: DESIGNS_OPTION.name, noun: ("Design", "Designs"), choose: CHOOSE, items, stats: rows, presentation: compare::Presentation::Bars, shows: Shows::NonZero, value: &value })
}

pub static DEFAULT: View = View {
    kind: KIND,
    view: "default",
    title: "Design Comparison",
    label: "Table",
    family: Family::Table,
    reads: READS,
    options: &[views::common::COUNTRY, DESIGNS_OPTION],
    choose: Some(Choose { option: DESIGNS_OPTION.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Table(comparison)),
};
