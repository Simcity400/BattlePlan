use std::sync::Arc;

use dataset::State;
use dataset::countries::COUNTRIES;
use dataset::rows::reason;
use dataset::stat_panels::{DIVISION_ROW, STAT_PANELS};
use views::compare::{self, Item, Sheet, Shows, Stat};
use views::series::Labels;
use views::{Beside, Choices, Family, OptionKind, OptionSpec, Options, Population, Program, Read, Side, Unset, View};
use widget_data::model::{Cell, RowKey, Valid};
use widget_data::{TextValue, Value};
use widget_models::table::TableModel;

use crate::template_view::NO_DESIGNER_STATS;
use crate::templates::{COUNTER, COUNTRY, NAME, TEMPLATES};

pub const KIND: &str = "template-comparison";
const CHOOSE: &str = "Choose Templates";
const NOT_READ: &str = "The division templates were not read at this hour";

static TEMPLATE_CHOICES: Choices = Choices { dataset: &TEMPLATES, key: "", label: NAME.key, art: Some(COUNTER.key), group: Some(COUNTRY.key), choose: CHOOSE, find: "Find A Template", every: None, unset: Unset::Choose };

pub const TEMPLATES_OPTION: OptionSpec = OptionSpec { name: "templates", label: "Templates", kind: OptionKind::Rows(&TEMPLATE_CHOICES) };

const READS: &[Read] = &[Read { dataset: &STAT_PANELS, params: &[] }, Read { dataset: &TEMPLATES, params: &[] }, Read { dataset: &COUNTRIES, params: &[] }];

fn read<'s>(beside: &Beside<'s>) -> Result<&'s State, String> {
    match beside.of(&TEMPLATES) {
        Some(Side::Read(state)) => state.missing.as_ref().map_or(Ok(state.as_ref()), |why| Err(why.to_string())),
        Some(Side::Without(why)) => Err(why.to_string()),
        None => Err(NOT_READ.to_owned()),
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

fn comparison(options: &Options, panels: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, String> {
    let templates = read(beside)?;
    let labels = Labels::of(beside);
    let items: Vec<Item> = options.rows(TEMPLATES_OPTION.name).iter().map(|key| item(templates, &labels, key)).collect();
    let rows = compare::stats(panels, DIVISION_ROW)?;
    let t = &templates.table;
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
    options: &[TEMPLATES_OPTION],
    choose: None,
    program: Program::Stamped(views::Stamped::Table(comparison)),
};

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use dataset::State;
    use dataset::stat_panels::{HIGHER, NAME as STAT_NAME, ORDER, PANEL, PERCENT};
    use views::{OptionValue, Side};
    use widget_data::model::{Cell, Column, RowKey, Table};
    use widget_data::{Fixed, Reason, Text, TextValue, Value};
    use widget_models::table::{TableCell, Tone};

    use super::*;

    fn text(s: &str) -> Cell {
        Cell::Text(TextValue::Known(Text::new(s).unwrap()))
    }

    fn number(n: i64) -> Cell {
        Cell::Value(Value::known(Fixed::from(n)))
    }

    fn panels() -> State {
        let mut t = Table::new([STAT_NAME, PANEL, ORDER, HIGHER, PERCENT].iter().map(|c| Column::new(c.key, c.label)).collect());
        let rows: [(&str, &str, &str, Option<i64>, i64); 4] = [("production-cost", "Production Cost", "Equipment Cost", Some(0), 0), ("manpower", "Manpower", "Base Stats", None, 0), ("soft-attack", "Soft Attack", "Combat Stats", Some(1), 0), ("hardness", "Hardness", "Combat Stats", Some(1), 1)];
        for (order, (key, name, panel, higher, percent)) in rows.into_iter().enumerate() {
            let higher = higher.map_or_else(|| Cell::Value(Value::NotApplicable(Reason::new("no direction").unwrap())), number);
            t.push(RowKey::new(format!("{DIVISION_ROW}{key}")), vec![text(name), text(panel), number(order as i64), higher, number(percent)]).unwrap();
        }
        State::new(t)
    }

    fn templates(filled: bool) -> State {
        let mut columns = vec![Column::new(COUNTRY.key, COUNTRY.label), Column::new(NAME.key, NAME.label), Column::new(COUNTER.key, "counter"), Column::new("manpower", "Manpower")];
        if filled {
            columns.extend([Column::new("production-cost", "Production Cost"), Column::new("soft-attack", "Soft Attack"), Column::new("hardness", "Hardness")]);
        }
        let mut t = Table::new(columns);
        let row = |tag: &str, name: &str, manpower: i64, cost: i64, soft: i64, hard: i64| {
            let mut cells = vec![text(tag), text(name), Cell::Empty, number(manpower)];
            if filled {
                cells.extend([number(cost), number(soft), Cell::Value(Value::known(Fixed::from_i64(hard, 2).unwrap()))]);
            }
            cells
        };
        t.push(RowKey::from("101"), row("KQA", "Line Division", 17_200, 4_186, 512, 79)).unwrap();
        t.push(RowKey::from("202"), row("KQB", "Panzer Division", 17_040, 4_812, 455, 81)).unwrap();
        State::new(t)
    }

    fn project(filled: bool) -> widget_data::model::Valid<TableModel> {
        let sides = [Side::Read(Arc::new(templates(filled))), Side::Without(Arc::from("no countries"))];
        let beside = Beside::new(DEFAULT.beside(), &sides);
        let options = DEFAULT.options([(TEMPLATES_OPTION.name.to_owned(), OptionValue::Rows(vec![Arc::from("101"), Arc::from("202"), Arc::from("303")]))]).unwrap();
        let Program::Stamped(views::Stamped::Table(f)) = DEFAULT.program else { panic!("a table view") };
        f(&options, &panels(), &Population::default(), &beside, 0).unwrap()
    }

    fn figure(model: &TableModel, row: &str, column: &str) -> widget_models::table::Figure {
        let r = model.rows().position(&RowKey::new(row)).unwrap_or_else(|| panic!("no row {row}"));
        let c = model.columns().iter().position(|col| &*col.key == column).unwrap();
        match model.rows().cell(r, c) {
            TableCell::Figure(f) => (**f).clone(),
            other => panic!("expected a figure, got {other:?}"),
        }
    }

    #[test]
    fn designer_stats_the_recording_lacks_fold_into_one_not_recorded_band() {
        let model = project(false);
        let band = model.rows().position(&RowKey::new("band:production-cost")).expect("the unrecorded stats fold into a band row");
        assert!(model.rows().info(band).band.is_some());
        assert!(model.rows().position(&RowKey::new("stat:production-cost")).is_none(), "never a row of zeros");
        let manpower = figure(&model, "stat:manpower", "202");
        assert_eq!(manpower.note_tone, Tone::Secondary, "a stat the game gives no direction has a neutral difference");
        assert!(!figure(&model, "stat:manpower", "101").strong && !manpower.strong, "and no best");
        assert!(matches!(figure(&model, "stat:manpower", "303").value, Value::NotApplicable(_)), "a template not in the recording at the hour reads Not At This Date");
    }

    #[test]
    fn designer_stats_drop_into_the_columns_the_recorder_writes() {
        let model = project(true);
        assert!(model.rows().position(&RowKey::new("band:production-cost")).is_none(), "recorded stats are no longer banded");
        let (line, panzer) = (figure(&model, "stat:soft-attack", "101"), figure(&model, "stat:soft-attack", "202"));
        assert!(line.strong && !panzer.strong, "higher soft attack wins");
        assert_eq!(panzer.note_tone, Tone::Negative);
        assert_eq!(panzer.note.as_ref().map(|n| n.as_str()), Some("\u{2212}57"));
        let cost = figure(&model, "stat:production-cost", "101");
        assert!(cost.strong, "lower production cost wins");
        assert_eq!(figure(&model, "stat:hardness", "202").note.as_ref().map(|n| n.as_str()), Some("+2%"), "a percent stat's difference is shown in percent");
    }
}
