use dataset::State;
use dataset::rows::reason;
use game_model::resources::{DECIMALS, balance_order};
use views::common::COUNTRY;
use views::series::LABELS;
use views::{Beside, Choose, Family, Options, Population, Program, Read, View};
use widget_bars::{BarsBuilder, BarsModel, Who};
use widget_core::model::{Cell, Paint, RowKey, Valid};
use widget_core::{Format, NumberFormat, TextValue, Value};

use crate::resources::{COL_DEMAND, COL_NET, COL_RESOURCE, COL_SLOT, COL_SUPPLY, RESOURCES};
use crate::trade_view::chosen_slot;

pub const NO_COUNTRY: &str = "Choose a country to see its resource balance";
pub const NO_ROW: &str = "No row of this resource was recorded for this country at this hour";

const NO_NAME: &str = "Resource name not recorded";
const READS: &[Read] = &[Read { dataset: &RESOURCES, params: &[] }, LABELS];
pub const HIDE_UNUSED: views::OptionSpec = views::OptionSpec { name: "hideEmpty", label: "Hide Unused Resources", kind: views::OptionKind::Toggle { default: true } };
pub const RESOURCE_HEAD: &str = "Resource";
pub const BALANCE_HEAD: (&str, &str) = ("Surplus Or Shortage", "Balance");
pub const NET_HEAD: &str = "Net";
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

fn summary(short: usize, unrecorded: usize) -> String {
    match (short, unrecorded) {
        (0, 0) => "No Shortages".to_owned(),
        (s, 0) => format!("{s} Short"),
        (0, n) => format!("{n} Not Recorded"),
        (s, n) => format!("{s} Short \u{b7} {n} Not Recorded"),
    }
}

fn value_at(state: &State, row: usize, col: usize) -> Value {
    state.table.cell(row, col).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(NO_ROW)))
}

fn resource_bars(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BarsModel>, String> {
    if let Some(why) = &state.missing {
        return Err(why.to_string());
    }
    let (slot, _) = chosen_slot(options, beside, NO_COUNTRY)?;
    let t = &state.table;
    let col = |key: &str| t.column(key).ok_or_else(|| format!("economy.resources holds no {key} column"));
    let (slot_col, res_col, name_col, paint_col, art_col, net_col, supply_col, demand_col) = (
        col(COL_SLOT)?,
        col(COL_RESOURCE)?,
        col(dataset::NAME.key)?,
        col(dataset::PAINT.key)?,
        col(dataset::ART.key)?,
        col(COL_NET)?,
        col(COL_SUPPLY)?,
        col(COL_DEMAND)?,
    );

    let mut rows: Vec<(usize, u32, Who, Value, Value, Value)> = Vec::new();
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
        let (net, supply, demand) = match t.position(&RowKey::from(format!("{slot}/{res_id}").as_str())) {
            Some(r) => (value_at(state, r, net_col), value_at(state, r, supply_col), value_at(state, r, demand_col)),
            None => {
                let missing = Value::NotRecorded(reason(NO_ROW));
                (missing.clone(), missing.clone(), missing)
            }
        };
        if options.toggle(HIDE_UNUSED.name) && supply.is_zero() && demand.is_zero() {
            continue;
        }
        rows.push((rows.len(), res_id, who, net, supply, demand));
    }

    rows.sort_by_key(|(pos, _, _, net, _, _)| balance_order(scaled(net), *pos));

    let short = rows.iter().filter(|(_, _, _, net, _, _)| scaled(net).is_some_and(|v| v < 0)).count();
    let unrecorded = rows.iter().filter(|(_, _, _, net, _, _)| scaled(net).is_none()).count();

    let net_fmt = Format::Number(NumberFormat::new(2).signed());
    let flow_fmt = Format::Number(NumberFormat::new(2));
    let mut b = BarsBuilder::net(hour, NET_HEAD, net_fmt, ("In", "Out"), flow_fmt);
    b.unit(UNIT).name_header(RESOURCE_HEAD).bar_header(BALANCE_HEAD.0, BALANCE_HEAD.1).balance().foot(&summary(short, unrecorded));
    if let Some(why) = &population.refused {
        b.warn(why.as_str());
    }
    for (_, res_id, who, net, supply, demand) in rows {
        b.row(&res_id.to_string(), who, net).in_out(supply, demand);
    }
    b.build().map_err(|e| e.to_string())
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
