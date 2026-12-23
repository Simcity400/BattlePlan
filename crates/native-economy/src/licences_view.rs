use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::State;
use dataset::rows::reason;
use views::common::{COUNTRIES, FOLLOW, TOP};
use views::flow::{Chosen, FlowLook, Flows, Heads, Pair, Part, Period, Unlinked, between};
use views::series::LABELS;
use views::{Beside, Family, OptionKind, OptionSpec, Options, Population, Program, Read, View};
use widget_data::model::{Cell, Valid};
use widget_data::{Format, TextValue, Value};
use widget_models::flow::{FlowModel, Tint};

use crate::licences::{COL_ART, COL_DESIGN, COL_LICENCES, COL_PAID, COL_PAID_IC, COL_PRODUCTION, COL_UNLINKED, LICENCE_TOTALS, LICENCES, UNREAD, amount_format};

pub const PRODUCTION: &str = "production";
pub const PAYMENTS: &str = "payments";
pub const COUNT: &str = "licences";
pub(crate) const IC_PER_DAY: &str = "IC Per Day";
pub const IC: &str = "IC";
pub const FACTORIES: &str = "Civilian Factories";
pub(crate) const LICENCES_UNIT: &str = "Licences";

pub const MEASURE: OptionSpec = OptionSpec {
    name: "measure",
    label: views::MEASURE,
    kind: OptionKind::Measure { choices: &[(PRODUCTION, "Licensed Production"), (PAYMENTS, "Licence Payments"), (COUNT, "Licences")], default: PRODUCTION },
};

const BETWEEN: OptionSpec = between(&[("touching", "Their Licences With Anyone"), ("between", "Only Licences Between Them")]);

const LOOK: FlowLook = FlowLook {
    names: &dataset::countries::COUNTRIES,
    heads: Heads { left: "Licensed From", right: "Licensed To", out: "Licensed Out", into: "Licensed In" },
    unread: UNREAD,
    tint: Tint::Sender,
    drill: None,
    legend: false,
    none: "No country holds a production licence from another at this date",
};

const READS: &[Read] = &[Read { dataset: &LICENCES, params: &[] }, LABELS, Read { dataset: &LICENCE_TOTALS, params: &[] }, Read { dataset: &LICENCE_TOTALS, params: &[("at", views::Param::RangeStart)] }];

fn slot(cell: &Cell) -> Option<u64> {
    let v = cell.value()?.measured()?;
    u64::try_from(v.trunc()).ok()
}

fn design(state: &State, row: usize, key: &str) -> Part {
    let t = &state.table;
    let label = t.column(COL_DESIGN).and_then(|c| t.cell(row, c).text().cloned()).unwrap_or_else(|| TextValue::NotRecorded(reason(UNREAD)));
    let art = t.column(COL_ART).and_then(|c| t.cell(row, c).art().cloned());
    Part { key: key.to_owned(), label, paint: None, art }
}

fn grouped(state: &State, value: impl Fn(usize, &widget_data::model::RowKey) -> Value, format: Format, label: &str, unlinked: bool) -> Result<Flows, String> {
    if let Some(why) = &state.missing {
        return Err(why.to_string());
    }
    let t = &state.table;
    let (from_c, to_c) = (t.column(views::pairs::FROM).ok_or("This was not recorded")?, t.column(views::pairs::TO).ok_or("This was not recorded")?);
    let why_c = t.column(COL_UNLINKED);
    let mut parts: Vec<Part> = Vec::new();
    let mut at: BTreeMap<String, usize> = BTreeMap::new();
    let mut pairs: BTreeMap<(u64, u64), Vec<Value>> = BTreeMap::new();
    let mut loose: BTreeMap<u64, Unlinked> = BTreeMap::new();
    for (row, r) in t.rows().iter().enumerate() {
        let Some(to) = slot(&r.cells[to_c]) else { continue };
        let v = value(row, &r.key);
        let Some(from) = slot(&r.cells[from_c]) else {
            if unlinked && !matches!(v, Value::Zero) {
                let said = why_c.and_then(|c| r.cells[c].text()).and_then(TextValue::text).map_or_else(|| Arc::from(crate::licences::NO_LICENCE), |t| Arc::from(t.as_str()));
                let entry = loose.entry(to).or_insert_with(|| Unlinked { amount: Value::Zero, label: said });
                entry.amount = Value::sum([&entry.amount, &v]).unwrap_or(entry.amount.clone());
            }
            continue;
        };
        if matches!(v, Value::Zero) {
            continue;
        }
        let key = r.key.as_str().rsplit_once('>').map_or(r.key.as_str(), |(_, d)| d).to_owned();
        let n = *at.entry(key.clone()).or_insert_with(|| {
            parts.push(design(state, row, &key));
            parts.len() - 1
        });
        let values = pairs.entry((from, to)).or_default();
        values.resize(parts.len(), Value::Zero);
        values[n] = v;
    }
    let pairs = pairs
        .into_iter()
        .map(|((from, to), mut values)| {
            values.resize(parts.len(), Value::Zero);
            let amount = Value::sum(values.iter()).unwrap_or_else(|_| Value::NotRecorded(reason("The licensed total is too large to show")));
            Pair { from, to, amount, parts: values }
        })
        .collect();
    Ok(Flows { format, label: label.to_owned(), parts, pairs, unlinked: loose })
}

fn rates(state: &State, measure: &str) -> Result<(Flows, &'static str), String> {
    let t = &state.table;
    let column = |key: &str| t.column(key).ok_or_else(|| "This was not recorded".to_owned());
    let (c, format, label, unit, unlinked) = match measure {
        PAYMENTS => (column(COL_PAID)?, Format::Integer, "Licence Payments", FACTORIES, false),
        COUNT => (column(COL_LICENCES)?, Format::Integer, "Licences", LICENCES_UNIT, false),
        _ => (column(COL_PRODUCTION)?, amount_format(), "Licensed Production", IC_PER_DAY, true),
    };
    let value = |row: usize, _: &widget_data::model::RowKey| t.cell(row, c).value().cloned().unwrap_or(Value::Zero);
    Ok((grouped(state, value, format, label, unlinked)?, unit))
}

fn totals(beside: &Beside<'_>, measure: &str, since: Option<i32>, until: Option<i32>) -> Result<Flows, widget_data::missing::Missing> {
    let period = crate::totals::Period::of(beside, &LICENCE_TOTALS, since, until)?;
    let (column, label, unlinked) = if measure == PAYMENTS { (COL_PAID_IC, "Licence Payments", false) } else { (COL_PRODUCTION, "Licensed Production", true) };
    Ok(grouped(period.end, |_, key| period.value(key, column), amount_format(), label, unlinked)?)
}

fn project(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<FlowModel>, views::Blocked> {
    let measure = options.choice(MEASURE.name);
    let chosen = Chosen::of(options);
    let (flows, unit) = match Period::of(options) {
        Period::Total { since, until } if measure != COUNT => (totals(beside, measure, since, until).map_err(views::not_recorded)?, IC),
        _ => rates(state, measure).map_err(views::not_recorded)?,
    };
    views::flow::project(&LOOK, &chosen, flows, beside, hour, unit)
}

pub(crate) static LICENCES_VIEW: View = View {
    kind: "production-licences",
    view: "default",
    title: "Production Licences",
    label: "Flow",
    family: Family::Flow,
    reads: READS,
    options: &[MEASURE, views::flow::period(views::When::one_of(MEASURE.name, &[PRODUCTION, PAYMENTS])), views::flow::SINCE, views::flow::UNTIL, TOP, FOLLOW, COUNTRIES, BETWEEN],
    choose: None,
    program: Program::Stamped(views::Stamped::Flow(project)),
};
