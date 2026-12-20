use std::cmp::Reverse;
use std::collections::BTreeSet;
use std::sync::Arc;

use dataset::State;
use dataset::countries::COUNTRIES;
use dataset::rows::reason;
use dataset::stat_panels::{DIVISION_ROW, STAT_PANELS};
use views::compare::{self, Detail, Item, Presentation, Sheet, Shows, Stat};
use views::series::Labels;
use views::{Beside, Choices, Family, OptionKind, OptionSpec, Options, Population, Program, Read, Side, Unset, View};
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

static TEMPLATE_CHOICES: Choices = Choices {
    dataset: &TEMPLATES, key: "", label: NAME.key, art: Some(COUNTER.key), group: Some(COUNTRY.key),
    choose: CHOOSE, find: "Find A Template", every: Some(("Top Templates", "Automatic")), unset: Unset::Every,
};

fn leaders(t: &Table, metric: &str) -> Vec<Arc<str>> {
    let (Some(country), Some(value)) = (t.column(COUNTRY.key), t.column(metric)) else { return Vec::new() };
    let ordinal = t.column(ORDINAL.key);
    let mut ranked = Vec::new();
    for row in 0..t.len() {
        let Cell::Text(TextValue::Known(tag)) = t.cell(row, country) else { continue };
        let Some(score) = t.cell(row, value).value().and_then(Value::exact) else { continue };
        if metric == FIELDED.key && score.is_zero() {
            continue;
        }
        let order = ordinal.and_then(|c| chosen::number(t, row, c)).unwrap_or(i128::MAX);
        ranked.push((Reverse(score), order, tag.as_str(), t.rows()[row].key.as_str()));
    }
    ranked.sort_unstable();
    // The country column already disambiguates simultaneous holders as TAG#slot.
    let mut seen = BTreeSet::new();
    ranked.into_iter()
        .filter(|(_, _, country, _)| seen.insert(*country))
        .take(widget_data::family::TEMPLATE_COMPARISON_LIMIT)
        .map(|(_, _, _, key)| Arc::from(key))
        .collect()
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

fn item(t: &Table, row: Option<usize>, labels: &Labels, key: &str, hour: i32) -> (Item, Option<u64>) {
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
    let detail = row.and_then(|row| crate::template_view::designer(t, row, hour));
    (Item { key: Arc::from(key), name, art, flag, country: held.or_else(|| tag.clone()), tag, detail, present: row.is_some() }, slot)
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
    let t = &templates.table;
    let mut keys = if saved.is_empty() { leaders(t, "soft-attack") } else { saved.to_vec() };
    let by_deployment = keys.is_empty();
    if by_deployment {
        keys = leaders(t, FIELDED.key);
        if keys.is_empty() {
            return Err(views::choices::not_here(&TEMPLATES_OPTION));
        }
    }
    let equipment = match beside.of(&equipment::TEMPLATE_EQUIPMENT) {
        Some(Side::Read(state)) if state.missing.is_none() => Some(&state.table),
        _ => None,
    };
    let rows: Vec<_> = keys.iter().map(|key| t.position(&RowKey::from(&**key))).collect();
    let (items, equipped): (Vec<_>, Vec<_>) = keys.iter().zip(&rows).map(|(key, &row)| {
        let (item, slot) = item(t, row, &labels, key, hour);
        let position = slot.and_then(|slot| equipment?.position(&RowKey::new(format!("s{slot}/{key}"))));
        (item, position)
    }).unzip();
    let mut stats = vec![
        stat(WIDTH.key, "Combat Width", "Per Division", None, Format::Width),
        stat(MANPOWER.key, MANPOWER.label, "Per Division", Some(false), Format::Integer),
        stat(TRAINING_TIME.key, "Training Days", "Per Division", Some(false), Format::Integer),
    ];
    let panels = compare::stats(panels, DIVISION_ROW).map_err(views::not_recorded)?;
    let mut designer = false;
    for spec in crate::template_stats::COLUMNS {
        let Some(column) = t.column(spec.key) else { continue };
        if !rows.iter().flatten().any(|&row| t.cell(row, column).value().and_then(Value::measured).is_some()) {
            continue;
        }
        designer = true;
        let format = t.columns()[column].format.clone();
        let mut line = panels.iter().find(|line| line.key == spec.key).cloned()
            .unwrap_or_else(|| stat(spec.key, spec.label, "Designer", None, format.clone()));
        line.format = Some(format);
        if spec.key == "soft-attack" {
            line.panel = known("Per Division");
            stats.insert(0, line);
        } else {
            stats.push(line);
        }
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
        note: if by_deployment { Some("Most fielded · Soft attack unavailable") } else { (!designer && rows.iter().any(Option::is_some)).then_some("Designer stats unavailable") },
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
    options: &[TEMPLATES_OPTION],
    choose: None,
    program: Program::Stamped(views::Stamped::Table(comparison)),
};
