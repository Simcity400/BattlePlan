use dataset::State;
use dataset::rows::reason;
use views::common::COUNTRY;
use views::{Beside, Choose, Family, Options, Population, Program, Read, View};
use widget_core::model::{Cell, Valid};
use widget_core::{Format, TextValue, Value};
use widget_table::{TableBuilder, TableModel, Who};

use crate::chosen;
use crate::template::known;
use crate::templates::TEMPLATES;

const CHOOSE: &str = "Choose a country to see its templates.";
const MISSING: &str = "The dataset holds no division templates";
const OBSOLETE: &str = "Summary row for obsolete templates";
const UNKNOWN: &str = "Summary row for templates with unrecorded status";

enum Status {
    Current,
    Obsolete,
    Unknown(String),
}

pub fn templates(options: &Options, state: &State, population: &Population, hour: i32) -> Result<Valid<TableModel>, String> {
    let tag = chosen::tag(options, CHOOSE)?;
    let t = &state.table;
    let at = |key: &str| t.column(key).ok_or_else(|| MISSING.to_owned());
    let (country, name, counter, fielded, battalions, width, priority, ordinal, obsolete) = (at("country")?, at("name")?, at("counter")?, at("fielded")?, at("battalions")?, at("width")?, at("priority")?, at("ordinal")?, at("obsolete")?);
    let mut rows = chosen::rows(t, country, tag)?;
    rows.sort_by_key(|&row| (chosen::number(t, row, ordinal).is_none(), chosen::number(t, row, ordinal), t.rows()[row].key.as_str().parse::<u64>().ok()));
    let mut b = TableBuilder::new(hour);
    let who = b.who("template", "Template").pinned().hint("Sorted by the game\u{2019}s roster order").id();
    let fielded_col = b.figure("fielded", "Fielded", Format::Integer).absent(chosen::absent()).id();
    let battalions_col = b.text("battalions", "Battalions").id();
    let width_col = b.figure("width", "Base combat width", Format::Width).absent(chosen::absent()).id();
    let priority_col = b.text("priority", "Priority").id();
    b.product_order();
    if let Some(why) = chosen::withheld(population, "template") {
        b.warn(&why);
    }
    if rows.is_empty() {
        b.empty(&format!("{tag} has no division templates at this date."), None);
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
        let mut r = b.row(t.rows()[row].key.as_str()).who(who, who_cell).value(fielded_col, chosen::value(t, row, fielded)).text(battalions_col, chosen::text(t, row, battalions)).value(width_col, chosen::value(t, row, width)).text(priority_col, chosen::text(t, row, priority));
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
    title: "Division template",
    group: "Army",
    label: "Table",
    family: Family::Table,
    reads: &[Read { dataset: &TEMPLATES, params: &[] }],
    options: &[COUNTRY],
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Table(program)),
};
