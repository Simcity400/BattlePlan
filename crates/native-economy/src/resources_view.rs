use dataset::State;
use dataset::rows::reason;
use game_model::resources::{DECIMALS, balance_order};
use views::common::COUNTRY;
use views::series::LABELS;
use views::{Beside, Choose, Family, Options, Population, Program, Read, View};
use widget_models::bars::{BarsBuilder, BarsModel, Who};
use widget_data::model::{Cell, Paint, RowKey, Valid};
use widget_data::{Fixed, Format, NumberFormat, TextValue, Value};

use crate::resources::{COL_EXPORTED, COL_IMPORTED, COL_NET, COL_PRODUCED, COL_PRODUCTION, COL_PROJECTS, COL_RESOURCE, COL_SLOT, FIGURES, RESOURCES};
use views::common::chosen_slot;

pub const NO_COUNTRY: &str = "Choose a country to see its resource balance";
pub const NO_ROW: &str = "This resource was not recorded for this country at this hour";

const NO_NAME: &str = "Resource name not recorded";
const READS: &[Read] = &[Read { dataset: &RESOURCES, params: &[] }, LABELS];
pub const HIDE_UNUSED: views::OptionSpec = views::OptionSpec { name: "hideEmpty", label: "Hide Unused Resources", kind: views::OptionKind::Toggle { default: true } };
pub const RESOURCE_HEAD: &str = "Resource";
pub const BALANCE_HEAD: (&str, &str) = ("Surplus Or Shortage", "Balance");
pub const NET_HEAD: &str = "Net/Day";
pub const UNIT: &str = "Units Per Day";
const OPTIONS: &[views::OptionSpec] = &[COUNTRY, HIDE_UNUSED];

fn scaled(value: &Value) -> Option<i128> {
    match value {
        Value::Zero => Some(0),
        Value::Known(n) => {
            let f = n.get();
            Some(f.units() * 10_i128.pow(u32::from(DECIMALS.saturating_sub(f.scale()))))
        }
        Value::Partial { value, .. } => Some(value.units() * 10_i128.pow(u32::from(DECIMALS.saturating_sub(value.scale())))),
        Value::NotRecorded(_) | Value::NotApplicable(_) | Value::Pending(_) => None,
    }
}

fn summary(short: usize, unrecorded: usize) -> Vec<widget_data::frame::Phrase> {
    use widget_data::frame::Phrase;
    match (short, unrecorded) {
        (0, 0) => vec![Phrase::said("No Shortages")],
        (s, 0) => vec![Phrase::said(format!("{s} Short"))],
        (0, n) => vec![Phrase::said(format!("{n} Not Recorded"))],
        (s, n) => vec![Phrase::said(format!("{s} Short")), Phrase::said(format!("{n} Not Recorded"))],
    }
}

fn value_at(state: &State, row: usize, col: usize) -> Value {
    state.table.cell(row, col).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(NO_ROW)))
}

fn summed(terms: &[&Value], sign: i128) -> Value {
    let mut sum = 0i128;
    for term in terms {
        match term.measured() {
            Some(units) => sum += units.trunc(),
            None => return (*term).clone(),
        }
    }
    Value::known(Fixed::integer(sign * sum))
}

fn resource_bars(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, views::Blocked> {
    if let Some(why) = &state.missing {
        return Err(views::not_recorded(why));
    }
    let (slot, _) = chosen_slot(options, beside)?;
    let t = &state.table;
    let col = |key: &str| t.column(key).ok_or_else(|| format!("economy.resources holds no {key} column"));
    let (slot_col, res_col, name_col, paint_col, art_col) = (col(COL_SLOT).map_err(views::not_recorded)?, col(COL_RESOURCE).map_err(views::not_recorded)?, col(dataset::NAME.key).map_err(views::not_recorded)?, col(dataset::PAINT.key).map_err(views::not_recorded)?, col(dataset::ART.key).map_err(views::not_recorded)?);
    let figure_cols = FIGURES.iter().map(|&(key, _)| col(key)).collect::<Result<Vec<usize>, String>>().map_err(views::not_recorded)?;
    let at = |key: &str| FIGURES.iter().position(|&(k, _)| k == key).unwrap_or(0);
    let (net_at, produced_at, imported_at, exported_at, projects_at, production_at) = (at(COL_NET), at(COL_PRODUCED), at(COL_IMPORTED), at(COL_EXPORTED), at(COL_PROJECTS), at(COL_PRODUCTION));

    let mut rows: Vec<(usize, u32, Who, Vec<Value>)> = Vec::new();
    for at in 0..t.len() {
        if !matches!(t.cell(at, slot_col), Cell::Empty) {
            continue;
        }
        let Some(res_id) = t.cell(at, res_col).value().and_then(Value::measured).and_then(|v| u32::try_from(v.trunc()).ok()) else {
            continue;
        };
        let name = t.cell(at, name_col).text().cloned().unwrap_or_else(|| TextValue::NotRecorded(reason(NO_NAME)));
        let paint = t.cell(at, paint_col).paint().unwrap_or_else(|| Paint::Series(u8::try_from(res_id % 256).unwrap_or(0)));
        let who = match t.cell(at, art_col).art().cloned() {
            Some(art) => Who::new(name, paint).art(art),
            None => Who::new(name, paint),
        };
        let figures: Vec<Value> = match t.position(&RowKey::from(format!("{slot}/{res_id}").as_str())) {
            Some(r) => figure_cols.iter().map(|&c| value_at(state, r, c)).collect(),
            None => vec![Value::NotRecorded(reason(NO_ROW)); FIGURES.len()],
        };
        if options.toggle(HIDE_UNUSED.name) && figures.iter().enumerate().all(|(i, v)| i == net_at || v.is_zero()) {
            continue;
        }
        rows.push((rows.len(), res_id, who, figures));
    }

    rows.sort_by_key(|(pos, _, _, figures)| balance_order(scaled(&figures[net_at]), *pos));

    let short = rows.iter().filter(|(_, _, _, figures)| scaled(&figures[net_at]).is_some_and(|v| v < 0)).count();
    let unrecorded = rows.iter().filter(|(_, _, _, figures)| scaled(&figures[net_at]).is_none()).count();

    let net_fmt = Format::Number(NumberFormat::new(0).signed());
    let flow_fmt = Format::Number(NumberFormat::new(0));
    let mut b = BarsBuilder::net(hour, NET_HEAD, net_fmt.clone(), ("In/Day", "Out/Day"), flow_fmt);
    b.unit(UNIT).name_header(RESOURCE_HEAD).bar_header(BALANCE_HEAD.0, BALANCE_HEAD.1).balance().foot(summary(short, unrecorded));
    if let Some(why) = &population.refused {
        b.warn(why.as_str());
    }
    for (_, res_id, who, figures) in rows {
        let inflow = summed(&[&figures[produced_at], &figures[imported_at]], 1);
        let outflow = summed(&[&figures[exported_at], &figures[projects_at], &figures[production_at]], -1);
        let mut row = b.row(&res_id.to_string(), who, figures[net_at].clone()).in_out(inflow, outflow);
        for (i, &(_, label)) in FIGURES.iter().enumerate().filter(|&(i, _)| i != net_at) {
            row = row.fact_value(label, figures[i].clone(), net_fmt.clone());
        }
    }
    b.build().map_err(views::not_built)
}

pub static BARS_VIEW: View = View {
    kind: "resource-balance",
    view: "bars",
    title: "Resource Balance",
    group: "Economy",
    label: "Bars",
    family: Family::Bars,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: NO_COUNTRY }),
    program: Program::Stamped(views::Stamped::Bars(resource_bars)),
};
