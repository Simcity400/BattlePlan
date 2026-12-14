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

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use dataset::State;
    use dataset::stat_panels::{HIGHER, NAME as STAT_NAME, ORDER, PANEL, PERCENT};
    use views::{OptionValue, Side};
    use widget_data::format::format_shown;
    use widget_data::model::{Cell, Column, RowKey, Table};
    use widget_data::{Fixed, Format, Reason, Text, TextValue, Value};
    use widget_models::table::{BandPart, TableCell, Tone};

    use super::*;
    use crate::template_stats;

    const DESIGNER: [&str; 5] = ["speed", "hardness", "soft-attack", "production-cost", "fuel-usage"];

    fn text(s: &str) -> Cell {
        Cell::Text(TextValue::Known(Text::new(s).unwrap()))
    }

    fn number(n: i64) -> Cell {
        Cell::Value(Value::known(Fixed::from(n)))
    }

    fn fixed(raw: i64) -> Cell {
        Cell::Value(Value::known(Fixed::from_i64(raw, 5).unwrap()))
    }

    fn missing() -> Cell {
        Cell::Value(Value::NotRecorded(Reason::new("The template needs equipment its owner has no design of").unwrap()))
    }

    fn panels() -> State {
        let mut t = Table::new([STAT_NAME, PANEL, ORDER, HIGHER, PERCENT].iter().map(|c| Column::new(c.key, c.label)).collect());
        let rows: [(&str, &str, &str, i64, Option<i64>, i64); 6] = [
            ("speed", "Speed", "Base Stats", 0, Some(1), 0),
            ("hardness", "Hardness", "Combat Stats", 12, Some(1), 1),
            ("soft-attack", "Soft Attack", "Combat Stats", 13, Some(1), 0),
            ("production-cost", "Production Cost", "Equipment Cost", 24, Some(0), 0),
            ("manpower", "Manpower", "Equipment Cost", 25, None, 0),
            ("fuel-usage", "Fuel Usage", "Equipment Cost", 28, Some(0), 0),
        ];
        for (key, name, panel, order, higher, percent) in rows {
            let higher = higher.map_or_else(|| Cell::Value(Value::NotApplicable(Reason::new("no direction").unwrap())), number);
            t.push(RowKey::new(format!("{DIVISION_ROW}{key}")), vec![text(name), text(panel), number(order), higher, number(percent)]).unwrap();
        }
        State::new(t)
    }

    fn templates() -> State {
        let formats: Vec<(&str, Format)> = template_stats::formats().collect();
        let format = |key: &str| formats.iter().find(|(shown, _)| *shown == key).map(|(_, format)| format.clone()).unwrap();
        let mut columns = vec![Column::new(COUNTRY.key, COUNTRY.label), Column::new(NAME.key, NAME.label), Column::new(COUNTER.key, "counter"), Column::new("manpower", "Manpower")];
        columns.extend(DESIGNER.map(|key| Column::new(key, key).format(format(key))));
        let mut t = Table::new(columns);
        let row = |tag: &str, name: &str, manpower: i64, designer: [Cell; 5]| [vec![text(tag), text(name), Cell::Empty, number(manpower)], designer.to_vec()].concat();
        t.push(RowKey::from("101"), row("KQA", "Infantry Division", 10_000, [fixed(400_000), fixed(4_500), fixed(6_176_470), missing(), missing()])).unwrap();
        t.push(RowKey::from("202"), row("KQB", "Panzer Division", 12_000, [fixed(800_000), fixed(79_012), fixed(5_512_345), fixed(123_456_789), missing()])).unwrap();
        t.push(RowKey::from("303"), row("D01", "Dynamic Division", 9_000, [missing(), missing(), missing(), missing(), missing()])).unwrap();
        State::new(t)
    }

    fn project() -> widget_data::model::Valid<TableModel> {
        let sides = [Side::Read(Arc::new(templates())), Side::Without("no countries".into())];
        let beside = Beside::new(DEFAULT.beside(), &sides);
        let picked = ["101", "202", "303", "404"].map(Arc::from).to_vec();
        let options = DEFAULT.options([(TEMPLATES_OPTION.name.to_owned(), OptionValue::Rows(picked))]).unwrap();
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

    fn shown(figure: &widget_models::table::Figure) -> String {
        format_shown(figure.value.measured().unwrap(), figure.format.as_ref().unwrap()).unwrap()
    }

    fn rostered() -> State {
        let mut t = Table::new(vec![Column::new(COUNTRY.key, COUNTRY.label), Column::new(NAME.key, NAME.label), Column::new(COUNTER.key, "counter"), Column::new(FIELDED.key, FIELDED.label), Column::new(ORDINAL.key, ORDINAL.label)]);
        for (key, tag, name, fielded, ordinal) in [("11", "KQA", "Line", 3, 0), ("12", "KQA#2", "Armour", 9, 2), ("13", "KQA", "Garrison", 0, 1), ("14", "KQA", "Mountain", 9, 1), ("21", "KQB", "Marines", 40, 0), ("31", "KQC", "Reserve", 0, 0)] {
            t.push(RowKey::from(key), vec![text(tag), text(name), Cell::Empty, number(fielded), number(ordinal)]).unwrap();
        }
        for (key, tag) in [("22", "KQB"), ("41", "KQD")] {
            let count = Cell::Value(Value::NotRecorded(reason(crate::templates::UNLINKED_DIVISION)));
            t.push(RowKey::from(key), vec![text(tag), text("Infantry"), Cell::Empty, count, number(1)]).unwrap();
        }
        State::new(t)
    }

    #[test]
    fn with_a_country_followed_the_comparison_starts_on_its_two_most_fielded_templates_and_says_why_when_it_fields_none() {
        for tag in ["KQD", "KQB"] {
            assert_eq!(most_fielded_of(tag, &rostered(), &Beside::NONE), Err(crate::templates::UNLINKED_DIVISION.to_owned()), "unknown counts prevent ranking the country's templates");
        }
        assert_eq!(most_fielded_of("KQA", &rostered(), &Beside::NONE), Ok(Followed::Row(vec!["14".to_owned(), "12".to_owned()])), "most fielded first, a tie broken by roster order, any slot of the tag");
        assert_eq!(most_fielded_of("KQC", &rostered(), &Beside::NONE), Ok(Followed::Absent(widget_data::body::Why::sentence(NONE_FIELDED))), "a country fielding none says so rather than guessing");
        let followed = DEFAULT.options([(views::common::COUNTRY.name.to_owned(), OptionValue::Country(Some("KQA".into())))]).unwrap();
        assert_eq!(DEFAULT.prompt(&followed), None, "with a country followed the body does not ask");
        let sides = [Side::Read(Arc::new(rostered())), Side::Without("no countries".into())];
        let beside = Beside::new(DEFAULT.beside(), &sides);
        let Program::Stamped(views::Stamped::Table(f)) = DEFAULT.program else { panic!("a table view") };
        let model = f(&followed, &panels(), &Population::default(), &beside, 0).unwrap();
        let shown: Vec<&str> = model.columns().iter().map(|column| &*column.key).filter(|key| ["11", "12", "13", "14", "21"].contains(key)).collect();
        assert_eq!(shown, ["14", "12"], "the two most-fielded templates are compared");
    }

    #[test]
    fn designer_stats_run_in_the_games_panels_and_read_as_the_game_shows_them() {
        let unset = DEFAULT.options(Vec::new()).unwrap();
        assert_eq!(DEFAULT.prompt(&unset), Some(widget_data::body::Choice::Row { prompt: None, action: CHOOSE }), "with no country followed and no template picked the body is the one Choose Templates button");
        let model = project();
        let at = |row: &str| model.rows().position(&RowKey::new(row)).unwrap_or_else(|| panic!("no row {row}"));
        assert!(at("stat:speed") < at("stat:hardness") && at("stat:soft-attack") < at("stat:production-cost") && at("stat:production-cost") < at("stat:manpower"), "base, combat, then equipment cost, as the designer lists them");
        let (line, panzer) = (figure(&model, "stat:soft-attack", "101"), figure(&model, "stat:soft-attack", "202"));
        assert_eq!(shown(&line), "61.7", "five recorded decimals are cut to the one the game shows");
        assert!(line.strong && !panzer.strong, "higher soft attack wins");
        assert_eq!((panzer.note.as_ref().map(|n| n.as_str()), panzer.note_tone), (Some("\u{2212}6.6"), Tone::Negative));
        assert_eq!(figure(&model, "stat:hardness", "202").note.as_ref().map(|n| n.as_str()), Some("+74.5 pp"), "a percent stat's difference is shown in points");
        let manpower = figure(&model, "stat:manpower", "202");
        assert_eq!(manpower.note_tone, Tone::Secondary, "a stat the game gives no direction has a neutral difference");
        assert!(!figure(&model, "stat:manpower", "101").strong && !manpower.strong, "and no best");
        assert!(matches!(figure(&model, "stat:manpower", "404").value, Value::NotApplicable(_)), "a template not in the recording at the hour reads Not At This Date");
    }

    #[test]
    fn stats_the_recording_lacks_fold_into_not_recorded_bands_and_never_read_zero() {
        let model = project();
        let cost = figure(&model, "stat:production-cost", "101");
        assert!(matches!(cost.value, Value::NotRecorded(_)) && cost.band.map(|band| band.part) == Some(BandPart::Single), "a cost with an undesigned equipment type is a band of one");
        assert!(figure(&model, "stat:production-cost", "202").note.is_none(), "nothing is subtracted from a missing baseline");
        let dynamic = ["stat:hardness", "stat:soft-attack"].map(|row| figure(&model, row, "303").band.map(|band| band.part));
        assert_eq!(dynamic, [Some(BandPart::First), Some(BandPart::Last)], "a dynamic template's combat stats fold into one column band");
        assert!(matches!(figure(&model, "stat:speed", "303").value, Value::NotRecorded(_)));
        assert!(figure(&model, "stat:manpower", "303").band.is_none(), "its recorded manpower is still compared");
        assert!(model.rows().position(&RowKey::new("stat:fuel-usage")).is_none(), "a stat no template records is never a row of zeros");
        assert_eq!(model.spec().end_note.as_deref(), Some("4 Templates \u{b7} 1 Not At This Date \u{b7} Fuel Usage Not Recorded"), "it is said once, in the foot");
    }
}
