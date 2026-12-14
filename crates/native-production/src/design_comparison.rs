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

use crate::design_stats::{DESIGN_STATS, VALUE};
use crate::designs::{COUNTRY, DESIGN_ART, DESIGN_NAME, DESIGNS, FLAG};
use crate::detail::produced::{PAYLOAD, PRODUCED_MODELS, TYPE_KEY};

pub const KIND: &str = "design-comparison";
const CHOOSE: &str = "Choose Designs";
const NOT_READ: &str = "The equipment designs were not read at this hour";
const NOT_A_STAT: &str = "This design's equipment has no such stat";

static DESIGN_CHOICES: Choices = Choices { dataset: &DESIGNS, key: "", label: DESIGN_NAME.key, art: Some(FLAG.key), group: Some(COUNTRY.key), choose: CHOOSE, find: "Find A Design", every: None, unset: Unset::Lead(most_produced_of) };

pub const DESIGNS_OPTION: OptionSpec = OptionSpec { name: "designs", label: "Designs", kind: OptionKind::Rows(&DESIGN_CHOICES) };

const READS: &[Read] = &[Read { dataset: &DESIGN_STATS, params: &[] }, Read { dataset: &DESIGNS, params: &[] }, Read { dataset: &STAT_PANELS, params: &[] }, Read { dataset: &COUNTRIES, params: &[] }, Read { dataset: &PRODUCED_MODELS, params: &[] }];

pub const NONE_PRODUCED: &str = "This country has produced no equipment design yet";
pub const NO_PAIR: &str = "This country has not yet produced two designs of one kind of equipment";
const LEADING: usize = 2;

pub fn most_produced_of(country: &str, designs: &State, beside: &Beside<'_>) -> Result<Followed<Vec<String>>, String> {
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
    Item { key: Arc::from(key), name, art: art(DESIGN_ART.key), flag: flag.or_else(|| art(FLAG.key)), tag: Some(Arc::from(tag)), country: Some(country), present: row.is_some() }
}

fn has_stats(t: &widget_data::model::Table, design: &str) -> bool {
    t.rows().iter().any(|row| row.key.as_str().strip_prefix(design).is_some_and(|rest| rest.starts_with('/')))
}

fn stat_value(t: &widget_data::model::Table, value_col: Option<usize>, design: &str, statted: bool, stat: &str) -> Value {
    match (value_col, t.position(&RowKey::new(format!("{design}/{stat}")))) {
        (Some(column), Some(row)) => t.cell(row, column).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(NOT_READ))),
        (Some(_), None) if statted => Value::NotApplicable(reason(NOT_A_STAT)),
        _ => Value::NotRecorded(reason(NOT_READ)),
    }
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
    let value_col = t.column(VALUE.key);
    let keys: Vec<Arc<str>> = items.iter().map(|item| Arc::clone(&item.key)).collect();
    let statted: Vec<bool> = keys.iter().map(|key| has_stats(t, key)).collect();
    let value = |i: usize, stat: &Stat| stat_value(t, value_col, &keys[i], statted[i], &stat.key);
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
    options: &[views::common::COUNTRY, DESIGNS_OPTION],
    choose: Some(Choose { option: DESIGNS_OPTION.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Table(comparison)),
};

#[cfg(test)]
mod tests {
    use game_model::production_detail::{DesignRow, PURPOSE_NEW, encode_design_rows};
    use views::OptionValue;
    use widget_data::Text;
    use widget_data::model::{Column, Table};

    use super::*;

    fn text(s: &str) -> Cell {
        Cell::Text(TextValue::Known(Text::new(s).unwrap()))
    }

    fn designs() -> State {
        let mut t = Table::new(vec![Column::new(DESIGN_NAME.key, DESIGN_NAME.label), Column::new(COUNTRY.key, COUNTRY.label)]);
        for (key, name, tag) in [("KQA#1/501", "Rifle I", "KQA"), ("KQB#2/502", "Field Gun", "KQB"), ("KQA#1/503", "Rifle II", "KQA"), ("KQA#1/504", "Rifle III", "KQA")] {
            t.push(RowKey::from(key), vec![text(name), text(tag)]).unwrap();
        }
        State::new(t)
    }

    fn produced() -> State {
        let made = |purpose, units| text(&encode_design_rows(&[DesignRow { purpose, units, inexact_rows: 0, spent: Some(0), spent_reason: 0 }]));
        let mut t = Table::new(vec![Column::new(TYPE_KEY.key, TYPE_KEY.label), Column::new(PAYLOAD.key, PAYLOAD.label)]);
        for (key, kind, payload) in [
            ("M/KQA#1/d:501", "rifle_kind", made(PURPOSE_NEW, 500)),
            ("M/KQA#1/d:503", "rifle_kind", made(PURPOSE_NEW, 200)),
            ("M/KQA#1/d:504", "rifle_kind", made(PURPOSE_REFIT, 1_000)),
            ("M/KQA#1/d:502", "gun_kind", made(PURPOSE_NEW, 900)),
            ("M/KQA#1/r:9", "rocket_kind", made(PURPOSE_NEW, 5_000)),
            ("M/KQB#2/d:502", "gun_kind", made(PURPOSE_NEW, 50)),
        ] {
            t.push(RowKey::from(key), vec![text(kind), payload]).unwrap();
        }
        State::new(t)
    }

    #[test]
    fn a_stat_a_designs_equipment_does_not_have_does_not_apply_and_a_design_with_no_stats_read_is_not_recorded() {
        let mut t = Table::new(vec![Column::new(VALUE.key, VALUE.label)]);
        t.push(RowKey::from("KQA#1/501/maximum_speed"), vec![Cell::Value(Value::known(widget_data::Fixed::integer(4)))]).unwrap();
        let at = Some(0);
        assert!(has_stats(&t, "KQA#1/501") && !has_stats(&t, "KQA#1/50"), "a design's stats are its own rows, never a longer id's");
        assert_eq!(stat_value(&t, at, "KQA#1/501", true, "maximum_speed"), Value::known(widget_data::Fixed::integer(4)));
        assert!(matches!(stat_value(&t, at, "KQA#1/501", true, "naval_speed"), Value::NotApplicable(_)), "the design table holds every stat a design has, so one it lacks is not its stat, never Not Recorded beside its own Max Speed");
        assert!(matches!(stat_value(&t, at, "KQA#1/503", false, "maximum_speed"), Value::NotRecorded(_)), "a design with no stats read at all is not recorded");
    }

    #[test]
    fn with_a_country_followed_the_comparison_starts_on_its_two_most_produced_designs_of_one_kind() {
        let reads = [Read { dataset: &PRODUCED_MODELS, params: &[] }];
        let sides = [Side::Read(Arc::new(produced()))];
        let beside = Beside::new(&reads, &sides);
        assert_eq!(most_produced_of("KQA", &designs(), &beside), Ok(Followed::Row(vec!["KQA#1/501".to_owned(), "KQA#1/503".to_owned()])), "the kind with one produced design gives way to the most produced kind with two; refits and rockets are not produced designs");
        assert_eq!(most_produced_of("KQB", &designs(), &beside), Ok(Followed::Absent(widget_data::body::Why::sentence(NO_PAIR))), "one produced design is not a comparison");
        assert_eq!(most_produced_of("KQC", &designs(), &beside), Ok(Followed::Absent(widget_data::body::Why::sentence(NONE_PRODUCED))), "a country that produced nothing says so");
        assert_eq!(most_produced_of("KQA", &designs(), &Beside::NONE), Ok(Followed::Row(Vec::new())), "without what was produced nothing is guessed");
        let without = [Side::Without("This recording was made before the recorder kept production by design".into())];
        assert_eq!(most_produced_of("KQA", &designs(), &Beside::new(&reads, &without)), Ok(Followed::Row(Vec::new())));

        let followed = DEFAULT.options([(views::common::COUNTRY.name.to_owned(), OptionValue::Country(Some("KQA".into())))]).unwrap();
        assert_eq!(DEFAULT.prompt(&followed), None, "with a country followed the body does not ask");
        assert!(DEFAULT.prompt(&DEFAULT.options(Vec::new()).unwrap()).is_some(), "with no country followed it keeps its choice");
        let sides = [Side::Read(Arc::new(designs())), Side::Read(Arc::new(produced()))];
        let both = [Read { dataset: &DESIGNS, params: &[] }, Read { dataset: &PRODUCED_MODELS, params: &[] }];
        let beside = Beside::new(&both, &sides);
        let picks = views::choices::any(&followed, &beside, &DESIGNS_OPTION).unwrap();
        assert_eq!(picks.keys, ["KQA#1/501", "KQA#1/503"]);
        assert!(followed.rows(DESIGNS_OPTION.name).is_empty(), "the start is never saved as the player's choice");
        let empty = Beside::new(&both[..1], &sides[..1]);
        assert!(matches!(views::choices::any(&followed, &empty, &DESIGNS_OPTION), Err(views::Blocked::Choose(_))), "an older recording keeps the choice");
    }
}
