use std::sync::Arc;

use dataset::State;
use dataset::countries::COUNTRIES;
use dataset::rows::reason;
use dataset::stat_panels::{DIVISION_ROW, STAT_PANELS};
use views::compare::{self, Detail, Item, Presentation, Sheet, Shows, Stat};
use views::series::Labels;
use views::{Beside, Choices, Choose, Family, Followed, OptionKind, OptionSpec, Options, Population, Program, Read, Side, Unset, View};
use widget_data::format::{NumberFormat, Percent};
use widget_data::model::{Cell, RowKey, Table, Valid};
use widget_data::{Format, TextValue, Value};
use widget_models::table::TableModel;

use crate::chosen;
use crate::template::known;
use crate::template_equipment as equipment;
use crate::templates::{COUNTER, COUNTRY, FIELDED, LINE, MANPOWER, NAME, ORDINAL, PRIORITY, SUPPORT, TEMPLATES, TRAINING_TIME, WIDTH};
use crate::leader_choices::base_tag;

pub const KIND: &str = "template-comparison";
const CHOOSE: &str = "Choose Templates";
const NOT_READ: &str = "The division templates were not read at this hour";
pub const NONE_FIELDED: &str = "None of this country\u{2019}s templates fields a division at this hour";
const LEADING: usize = 2;

static TEMPLATE_CHOICES: Choices = Choices { dataset: &TEMPLATES, key: "", label: NAME.key, art: Some(COUNTER.key), group: Some(COUNTRY.key), choose: CHOOSE, find: "Find A Template", every: None, unset: Unset::Lead(most_fielded_of) };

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

const READS: &[Read] = &[
    Read { dataset: &STAT_PANELS, params: &[] },
    Read { dataset: &TEMPLATES, params: &[] },
    Read { dataset: &COUNTRIES, params: &[] },
    Read { dataset: &equipment::TEMPLATE_EQUIPMENT, params: &[] },
];

fn read<'s>(beside: &Beside<'s>) -> Result<&'s State, widget_data::missing::Missing> {
    match beside.of(&TEMPLATES) {
        Some(Side::Read(state)) => state.missing.as_ref().map_or(Ok(state.as_ref()), |why| Err(why.clone())),
        Some(Side::Without(why)) => Err(why.clone()),
        None => Err(NOT_READ.into()),
    }
}

fn owner(labels: &Labels, tag: &str) -> Option<u64> {
    if let Some((_, slot)) = tag.rsplit_once('#') {
        return slot.parse().ok();
    }
    match labels.slots(tag).as_slice() {
        [slot] => Some(*slot),
        _ => None,
    }
}

fn item(t: &Table, row: Option<usize>, labels: &Labels, key: &str) -> (Item, Option<u64>) {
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
        Some(Cell::Text(TextValue::Known(tag))) => Some(tag.as_str()),
        _ => None,
    };
    let slot = country.and_then(|tag| owner(labels, tag));
    let tag = country.map(base_tag).map(Arc::from);
    let (held, flag) = slot.map_or((None, None), |slot| {
        let (name, _, flag) = labels.who(slot);
        (name.text().map(|name| Arc::from(name.as_str())), flag)
    });
    (Item { key: Arc::from(key), name, art, flag, country: held.or_else(|| tag.clone()), tag, present: row.is_some() }, slot)
}

fn stat(key: &str, name: &str, panel: &str, higher: Option<bool>, format: Format) -> Stat {
    Stat { key: key.to_owned(), name: known(name), panel: known(panel), order: 0, higher, percent: format.is_percent(), format: Some(format) }
}

fn composition(t: &Table, rows: &[Option<usize>]) -> Vec<Detail> {
    [PRIORITY, LINE, SUPPORT].into_iter().filter_map(|spec| {
        let column = t.column(spec.key)?;
        let values: Vec<_> = rows.iter().map(|row| match row {
            None => TextValue::NotApplicable(reason(compare::NOT_AT_THIS_DATE)),
            Some(row) => match chosen::text(t, *row, column) {
                TextValue::NotApplicable(_) if spec.key != PRIORITY.key => known("None"),
                value => value,
            },
        }).collect();
        values.iter().any(|v| v.text().is_some()).then_some(Detail { key: spec.key, label: spec.label, values })
    }).collect()
}

fn comparison(options: &Options, panels: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let templates = read(beside).map_err(views::not_recorded)?;
    let labels = Labels::of(beside);
    let saved = options.rows(TEMPLATES_OPTION.name);
    let keys: Vec<Arc<str>> = if saved.is_empty() { views::choices::any(options, beside, &TEMPLATES_OPTION)?.keys.into_iter().map(Arc::from).collect() } else { saved.to_vec() };
    let t = &templates.table;
    let equipment = match beside.of(&equipment::TEMPLATE_EQUIPMENT) {
        Some(Side::Read(state)) if state.missing.is_none() => Some(&state.table),
        _ => None,
    };
    let rows: Vec<_> = keys.iter().map(|key| t.position(&RowKey::from(&**key))).collect();
    let (items, equipped): (Vec<_>, Vec<_>) = keys.iter().zip(&rows).map(|(key, &row)| {
        let (item, slot) = item(t, row, &labels, key);
        let position = slot.and_then(|slot| equipment?.position(&RowKey::new(format!("s{slot}/{key}"))));
        (item, position)
    }).unzip();
    let mut stats = vec![
        stat(WIDTH.key, "Combat Width", "Per Division", None, Format::Width),
        stat(MANPOWER.key, MANPOWER.label, "Per Division", Some(false), Format::Integer),
        stat(TRAINING_TIME.key, "Training Days", "Per Division", Some(false), Format::Integer),
    ];
    let mut designer = false;
    for mut line in compare::stats(panels, DIVISION_ROW).map_err(views::not_recorded)? {
        if [WIDTH.key, MANPOWER.key, TRAINING_TIME.key].contains(&line.key.as_str()) {
            continue;
        }
        let Some(column) = t.column(&line.key) else { continue };
        designer |= rows.iter().flatten().any(|&row| t.cell(row, column).value().and_then(Value::measured).is_some());
        line.format = Some(t.columns()[column].format.clone());
        stats.push(line);
    }
    let deployed = "Deployment";
    stats.push(stat(FIELDED.key, "Divisions Fielded", deployed, None, Format::Integer));
    for (spec, label) in [(equipment::STRENGTH, "Strength"), (equipment::MANPOWER, "Manpower Fill"), (equipment::FILL, "Equipment Fill"), (equipment::SHORT, "Types Short")] {
        let shortage = spec.key == equipment::SHORT.key;
        let format = if shortage { Format::Integer } else { Format::Number(NumberFormat::new(1).percent(Percent::Points)) };
        stats.push(stat(&format!("fielded:{}", spec.key), label, deployed, Some(!shortage), format));
    }
    let value = |i: usize, stat: &Stat| -> Value {
        if let Some(key) = stat.key.strip_prefix("fielded:") {
            if let (Some(e), Some(row)) = (equipment, equipped[i])
                && let Some(column) = e.column(key)
            {
                return chosen::value(e, row, column);
            }
            if rows[i].zip(t.column(FIELDED.key)).and_then(|(r, c)| chosen::number(t, r, c)) == Some(0) {
                return Value::NotApplicable(reason("No fielded divisions"));
            }
            return Value::NotRecorded(chosen::absent());
        }
        let Some(row) = rows[i] else { return Value::NotRecorded(reason(NOT_READ)) };
        t.column(&stat.key).map_or_else(|| Value::NotRecorded(chosen::absent()), |column| chosen::value(t, row, column))
    };
    let presentation = Presentation::Values {
        heading: known("Composition"),
        details: composition(t, &rows),
        note: (!designer && rows.iter().any(Option::is_some)).then_some("Designer stats unavailable"),
    };
    compare::build(&Sheet { hour, option: TEMPLATES_OPTION.name, noun: ("Template", "Templates"), choose: CHOOSE, items, stats, presentation, shows: Shows::Every, value: &value })
}

pub static DEFAULT: View = View {
    kind: KIND,
    view: "default",
    title: "Template Comparison",
    label: "Table",
    family: Family::Table,
    reads: READS,
    options: &[views::common::COUNTRY, TEMPLATES_OPTION],
    choose: Some(Choose { option: TEMPLATES_OPTION.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Table(comparison)),
};
