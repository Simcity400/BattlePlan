use dataset::State;
use dataset::rows::reason;
use views::common::COUNTRY;
use views::{Beside, Choose, Family, OptionKind, OptionSpec, Options, Param, Population, Program, Read, View};
use widget_data::date::format_day;
use widget_data::model::{Cell, Table, Valid};
use widget_data::{Format, TextValue, Value};
use widget_models::table::{TableBuilder, TableModel, TipLine, Who};

use crate::chosen;
use crate::template::known;
use crate::templates::TEMPLATES;

pub const COUNT_FOR: OptionSpec = OptionSpec {
    name: "countFor",
    label: "Expeditionary Forces Count For",
    kind: OptionKind::Choice { choices: &[("owner", "Owner"), ("host", "Host")], default: "owner" },
};

const CHOOSE: &str = "Choose a country to see its templates.";
const MISSING: &str = "The dataset holds no division templates";
const OBSOLETE: &str = "Summary row for obsolete templates";
const UNKNOWN: &str = "Summary row for templates with unrecorded status";

enum Status {
    Current,
    Obsolete,
    Unknown(String),
}

const DETAILS: [(&str, &str); 8] = [
    ("line", "Line Battalions"),
    ("support", "Support Companies"),
    ("locked", "Locked"),
    ("recruits", "Recruits Regardless Of Manpower"),
    ("new-equipment", "Accepts New Equipment"),
    ("foreign-equipment", "Accepts Foreign Equipment"),
    ("manpower", "Manpower"),
    ("obsolete-since", "Obsolete Since"),
];
const YES: &str = "Yes";
const NO: &str = "No";

fn tips(t: &Table, row: usize, details: &[usize]) -> Vec<TipLine> {
    let mut tips = Vec::with_capacity(details.len());
    for (at, (&column, (_, label))) in details.iter().zip(DETAILS).enumerate() {
        let line = match at {
            0 | 1 => match chosen::text(t, row, column) {
                TextValue::NotApplicable(_) => continue,
                text => TipLine::text(label, text).strong(),
            },
            2..=5 => match chosen::value(t, row, column) {
                Value::Zero => TipLine::text(label, known(NO)),
                value if value.measured().is_some() => TipLine::text(label, known(YES)),
                value => TipLine::value(label, value, Format::Integer),
            },
            6 => TipLine::value(label, chosen::value(t, row, column), Format::Integer),
            _ => match chosen::number(t, row, column).and_then(|hour| i32::try_from(hour).ok()) {
                Some(hour) => TipLine::text(label, known(&format_day(hour))),
                None => match chosen::value(t, row, column) {
                    Value::NotApplicable(_) => continue,
                    value => TipLine::value(label, value, Format::Integer),
                },
            },
        };
        tips.push(if at == 0 || at == 2 { line.divider() } else { line });
    }
    tips
}

pub fn templates(options: &Options, state: &State, population: &Population, hour: i32) -> Result<Valid<TableModel>, String> {
    let tag = chosen::tag(options, CHOOSE)?;
    let t = &state.table;
    let at = |key: &str| t.column(key).ok_or_else(|| MISSING.to_owned());
    let (country, name, counter, fielded, battalions, width, priority, ordinal, obsolete) = (at("country")?, at("name")?, at("counter")?, at("fielded")?, at("battalions")?, at("width")?, at("priority")?, at("ordinal")?, at("obsolete")?);
    let details = DETAILS.map(|(key, _)| at(key)).into_iter().collect::<Result<Vec<_>, _>>()?;
    let mut rows = chosen::rows(t, country, tag)?;
    rows.sort_by_key(|&row| (chosen::number(t, row, ordinal).is_none(), chosen::number(t, row, ordinal), t.rows()[row].key.as_str().parse::<u64>().ok()));
    let mut b = TableBuilder::new(hour);
    b.noun("Template", "Templates");
    let who = b.who("template", "Template").pinned().hint("Sorted by the game\u{2019}s roster order").id();
    let fielded_col = b.figure("fielded", "Fielded", Format::Integer).absent(chosen::absent()).id();
    let battalions_col = b.text("battalions", "Battalions").id();
    let width_col = b.figure("width", "Base Combat Width", Format::Width).absent(chosen::absent()).id();
    let priority_col = b.text("priority", "Priority").id();
    b.product_order();
    if let Some(why) = chosen::withheld(population, "template") {
        b.warn(&why);
    }
    if rows.is_empty() {
        b.empty("No Division Templates", None);
    }
    let status = |row: usize| match t.cell(row, obsolete).value() {
        Some(Value::Known(_)) => Status::Obsolete,
        Some(Value::Zero) => Status::Current,
        other => Status::Unknown(other.and_then(Value::reason).map_or_else(|| "Template status was not recorded.".to_owned(), |r| r.as_str().to_owned())),
    };
    let (mut current, mut old, mut unknown, mut unknown_why) = (Vec::new(), Vec::new(), Vec::new(), None);
    for row in rows {
        match status(row) {
            Status::Current => current.push(row),
            Status::Obsolete => old.push(row),
            Status::Unknown(why) => {
                unknown_why.get_or_insert(why);
                unknown.push(row);
            }
        }
    }
    let template = |b: &mut TableBuilder, row: usize, parent: Option<&str>| {
        let mut who_cell = Who::new(chosen::text(t, row, name));
        if let Cell::Art(art) = t.cell(row, counter) {
            who_cell = who_cell.art(art.clone());
        }
        let mut r = b.row(t.rows()[row].key.as_str()).who(who, who_cell).value(fielded_col, chosen::value(t, row, fielded)).text(battalions_col, chosen::text(t, row, battalions)).value(width_col, chosen::value(t, row, width)).text(priority_col, chosen::text(t, row, priority)).tips(tips(t, row, &details));
        if let Some(parent) = parent {
            r = r.parent(parent);
        }
        r.country(tag);
    };
    for &row in &current {
        template(&mut b, row, None);
    }
    let summary = |b: &mut TableBuilder, key: &str, label: String, why: &str, children: &[usize]| {
        if children.is_empty() {
            return;
        }
        let na = || Value::NotApplicable(reason(why));
        let text = TextValue::NotApplicable(reason(why));
        b.row(key).who(who, Who::new(known(&label))).value(fielded_col, na()).text(battalions_col, text.clone()).value(width_col, na()).text(priority_col, text).branch();
        for &row in children {
            template(b, row, Some(key));
        }
    };
    let unknown_label = format!("Status not recorded ({})", unknown.len());
    summary(&mut b, "status-unknown", unknown_label, unknown_why.as_deref().unwrap_or(UNKNOWN), &unknown);
    summary(&mut b, "obsolete", format!("Obsolete templates ({})", old.len()), OBSOLETE, &old);
    b.build().map_err(|e| e.to_string())
}

fn program(options: &Options, state: &State, population: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, String> {
    templates(options, state, population, hour)
}

pub static TABLE: View = View {
    kind: "division-template",
    view: "default",
    title: "Division Template",
    group: "Army",
    label: "Table",
    family: Family::Table,
    reads: &[Read { dataset: &TEMPLATES, params: &[("count", Param::Option("countFor"))] }],
    options: &[COUNTRY, COUNT_FOR],
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Table(program)),
};
