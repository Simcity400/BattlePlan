use std::collections::BTreeSet;

use dataset::State;
use dataset::rows::reason;
use game_model::resources::DECIMALS;
use views::common::COUNTRY;
use views::common::{COUNTRIES, FOLLOW};
use views::flow::{Chosen, FlowLook, Flows, Heads, Pair, Period, between};
use views::matrix::{self, MatrixLook, Ranking};
use views::pairs;
use views::common::TOP;
use views::series::{LABELS, Labels};
use views::{Beside, Choose, Family, OptionKind, OptionSpec, Options, Population, Program, Read, Side, View};
use widget_data::model::{Paint, Valid};
use widget_data::{Direction, Fixed, Format, NumberFormat, TextValue, Value};
use widget_models::flow::FlowModel;
use widget_models::heat::{MatrixModel, Scale};
use widget_models::table::{TableBuilder, TableModel, Who};

use crate::trade::{COL_DELIVERED, COL_IC, IC_PART, PART, TRADE, TRADE_TOTALS, TRADE_UNREAD};

pub const NO_COUNTRY: &str = "Choose a country to see its trade by partner and resource";
pub const UNITS: &str = "units";
pub const IC: &str = "ic";
pub const UNITS_PER_DAY: &str = "Units Per Day";
pub const IC_PER_DAY: &str = "IC Per Day";
pub const IC_TOTAL: &str = "IC";

pub const MEASURE: OptionSpec = OptionSpec { name: "measure", label: views::MEASURE, kind: OptionKind::Choice { choices: &[(UNITS, "Resources"), (IC, "IC")], default: UNITS } };

const OUT_OF_RANGE: &str = "The recorded trade balance is out of range";
const UNHELD: &str = "This country was not held at this hour.";
const FLOW_READS: &[Read] = &[Read { dataset: &TRADE, params: &[] }, LABELS, Read { dataset: &TRADE_TOTALS, params: &[] }, Read { dataset: &TRADE_TOTALS, params: &[("at", views::Param::RangeStart)] }];
const TABLE_READS: &[Read] = &[Read { dataset: &TRADE, params: &[] }, LABELS];
const MATRIX_READS: &[Read] = &[Read { dataset: &TRADE, params: &[] }, LABELS];
const TABLE_OPTIONS: &[OptionSpec] = &[COUNTRY, MEASURE];
const MATRIX_OPTIONS: &[OptionSpec] = &[MEASURE, TOP, FOLLOW, COUNTRIES, matrix::ORDER, views::chart::LEGEND, views::chart::HIDDEN];

struct Measure {
    value: &'static str,
    parts: &'static str,
    unit: &'static str,
    matrix: MatrixLook,
}

const FLOW_LOOK: FlowLook = FlowLook {
    names: &dataset::countries::COUNTRIES,
    heads: Heads { left: "Exporters", right: "Importers", out: "Exported", into: "Imported" },
    unread: TRADE_UNREAD,
    tint: widget_models::flow::Tint::Own,
    drill: Some("Trade"),
    legend: true,
    none: "No country trades resources with another at this date",
};


fn trade_format() -> Format {
    Format::Number(NumberFormat::new(DECIMALS))
}

fn whole_units(v: &Value) -> Value {
    let Some(f) = v.measured() else { return v.clone() };
    let fixed5 = match DECIMALS.checked_sub(f.scale()) {
        Some(up) => f.units().checked_mul(10_i128.pow(u32::from(up))),
        None => f.units().checked_div(10_i128.pow(u32::from(f.scale() - DECIMALS))),
    };
    let Some(units) = fixed5.map(game_model::resources::whole) else { return v.clone() };
    let whole = Fixed::integer(units);
    match v {
        Value::Partial { reason, bound, .. } => Value::partial(whole, reason.clone(), *bound),
        _ if units == 0 => Value::Zero,
        _ => Value::known(whole),
    }
}

const fn matrix_look(value: &'static str, parts: &'static str, unit: &'static str, scale: fn() -> Scale, round: Option<fn(&Value) -> Value>) -> MatrixLook {
    MatrixLook {
        value,
        names: &dataset::countries::COUNTRIES,
        scale,
        unread: TRADE_UNREAD,
        unheld: UNHELD,
        rank: None,
        facts: &[],
        figure: None,
        reverse: None,
        total: Some(matrix::Total { header: "Total", format: trade_format }),
        drill: Some(matrix::Drill { title: "Trade Flows", noun: "Trade", unit, prefix: parts }),
        status: None,
        round,
    }
}

fn units_scale() -> Scale {
    Scale::sequential(Format::Number(NumberFormat::new(DECIMALS))).unit(UNITS_PER_DAY)
}

fn ic_scale() -> Scale {
    Scale::sequential(Format::Number(NumberFormat::new(DECIMALS))).unit(IC_PER_DAY)
}

const UNITS_MEASURE: Measure = Measure { value: COL_DELIVERED, parts: PART, unit: UNITS_PER_DAY, matrix: matrix_look(COL_DELIVERED, PART, UNITS_PER_DAY, units_scale, Some(whole_units)) };
const IC_MEASURE: Measure = Measure { value: COL_IC, parts: IC_PART, unit: IC_PER_DAY, matrix: matrix_look(COL_IC, IC_PART, IC_PER_DAY, ic_scale, None) };

fn measure(options: &Options) -> &'static Measure {
    if options.choice(MEASURE.name) == IC { &IC_MEASURE } else { &UNITS_MEASURE }
}


pub(crate) fn chosen_slot(options: &Options, beside: &Beside<'_>) -> Result<(u64, TextValue), views::Blocked> {
    let tag = options.country(COUNTRY.name).ok_or_else(views::common::choose_country)?;
    let countries = match beside.of(&dataset::countries::COUNTRIES) {
        Some(Side::Read(state)) => state,
        Some(Side::Without(why)) => return Err(views::not_recorded(why)),
        None => return Err(views::not_recorded("This view reads no country names (world.countries) at this hour".to_owned())),
    };
    if let Some(why) = &countries.missing {
        return Err(views::not_recorded(why));
    }
    let labels = Labels::of(beside);
    let slots = labels.slots(tag);
    match slots.as_slice() {
        [slot] => Ok((*slot, labels.who(*slot).0)),
        [] => Err(views::common::country_absent()),
        _ => Err(views::common::shared_tag()),
    }
}

fn signed_diff(inbound: Value, outbound: Value) -> Value {
    match (inbound, outbound) {
        (Value::NotRecorded(why), _) | (_, Value::NotRecorded(why)) => Value::NotRecorded(why),
        (Value::NotApplicable(why), _) | (_, Value::NotApplicable(why)) => Value::NotApplicable(why),
        (a, b) => {
            let lhs = a.measured().unwrap_or(Fixed::ZERO);
            let rhs = b.measured().unwrap_or(Fixed::ZERO);
            lhs.checked_sub(rhs).map_or_else(|_| Value::NotRecorded(reason(OUT_OF_RANGE)), Value::known)
        }
    }
}

fn partner_who(labels: &Labels, slot: u64) -> Who {
    let (name, paint, art) = labels.who(slot);
    let who = match paint {
        Some(Paint::Role(_)) | None => Who::new(name),
        Some(paint) => Who::new(name).paint(paint),
    };
    match art {
        Some(art) => who.art(art),
        None => who,
    }
}

const BETWEEN: views::OptionSpec = between(&[("touching", "Their Trade With Anyone"), ("between", "Only Trade Between Them")]);

fn rounded(mut flows: Flows) -> Flows {
    for pair in &mut flows.pairs {
        let parts: Vec<Value> = pair.parts.iter().map(whole_units).collect();
        pair.amount = match pair.amount.measured() {
            None => pair.amount.clone(),
            Some(_) if !parts.is_empty() => Value::sum(parts.iter()).unwrap_or_else(|_| whole_units(&pair.amount)),
            Some(_) => whole_units(&pair.amount),
        };
        pair.parts = parts;
    }
    flows.format = Format::Number(NumberFormat::new(0));
    flows
}

fn trade_totals(named: &State, beside: &Beside<'_>, since: Option<i32>, until: Option<i32>) -> Result<Flows, String> {
    let period = crate::totals::Period::of(beside, &TRADE_TOTALS, since, until)?;
    let state = period.end;
    let read = views::pairs::read(state, COL_IC, TRADE_UNREAD)?;
    let columns = views::flow::parts_of(state, IC_PART);
    let parts = columns
        .iter()
        .map(|&c| {
            let column = &state.table.columns()[c];
            let shown = named.table.column(&column.key).map_or(column, |n| &named.table.columns()[n]);
            views::flow::part_of(&column.key, &shown.label, shown.paint, TRADE_UNREAD)
        })
        .collect();
    let pairs = read
        .pairs
        .iter()
        .map(|(&(from, to), &row)| {
            let key = &state.table.rows()[row].key;
            let parts: Vec<Value> = columns.iter().map(|&c| period.value(key, &state.table.columns()[c].key)).collect();
            let amount = match period.value(key, COL_IC) {
                amount if amount.measured().is_none() || parts.is_empty() => amount,
                amount => Value::sum(parts.iter()).unwrap_or(amount),
            };
            Pair { from, to, amount, parts }
        })
        .filter(|p| !matches!(p.amount, Value::Zero))
        .collect();
    Ok(Flows { format: Format::Number(NumberFormat::new(DECIMALS)), label: "Paid".to_owned(), parts, pairs, unlinked: std::collections::BTreeMap::new() })
}

fn trade_flow(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<FlowModel>, views::Blocked> {
    let chosen = Chosen::of(options);
    let ic = options.choice(MEASURE.name) == IC;
    let (flows, unit) = match Period::of(options) {
        Period::Total { since, until } if ic => (trade_totals(state, beside, since, until).map_err(views::not_recorded)?, IC_TOTAL),
        _ if ic => (views::flow::rates(state, COL_IC, Some(IC_PART), TRADE_UNREAD).map_err(views::not_recorded)?, IC_PER_DAY),
        _ => (rounded(views::flow::rates(state, COL_DELIVERED, Some(PART), TRADE_UNREAD).map_err(views::not_recorded)?), UNITS_PER_DAY),
    };
    views::flow::project(&FLOW_LOOK, &chosen, flows, beside, hour, unit)
}

fn trade_table(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let (subject, subject_name) = chosen_slot(options, beside)?;
    let chosen = measure(options);
    let read = pairs::read(state, chosen.value, TRADE_UNREAD).map_err(views::not_recorded)?;
    let total_col = pairs::column(state, chosen.value).map_err(views::not_recorded)?;
    let t = &state.table;
    let part_cols: Vec<usize> = (0..t.columns().len()).filter(|&c| t.columns()[c].key.starts_with(chosen.parts) && t.columns()[c].key.len() > chosen.parts.len()).collect();

    let mut partners: BTreeSet<u64> = BTreeSet::new();
    for &(from, to) in read.pairs.keys() {
        if from == subject && to != subject {
            partners.insert(to);
        } else if to == subject && from != subject {
            partners.insert(from);
        }
    }

    let cell_of = |pair: (u64, u64), col: usize| -> Value {
        read.pairs.get(&pair).map_or(Value::Zero, |&row| pairs::value(state, row, col, TRADE_UNREAD))
    };

    let rows: Vec<(u64, Vec<Value>, Value)> = partners
        .into_iter()
        .map(|partner| {
            let parts: Vec<Value> = part_cols
                .iter()
                .map(|&col| signed_diff(cell_of((partner, subject), col), cell_of((subject, partner), col)))
                .collect();
            let net = signed_diff(cell_of((partner, subject), total_col), cell_of((subject, partner), total_col));
            (partner, parts, net)
        })
        .collect();

    let used: Vec<(usize, usize)> = part_cols
        .iter()
        .enumerate()
        .filter(|&(at, _)| rows.iter().any(|(_, parts, _)| !matches!(parts[at], Value::Zero)))
        .map(|(at, &col)| (at, col))
        .collect();

    let signed_fmt = Format::Number(NumberFormat::new(DECIMALS).signed());
    let mut b = TableBuilder::new(hour);
    let partner_id = b.who("partner", "Partner").pinned().id();
    let part_ids: Vec<_> = used
        .iter()
        .map(|&(at, col)| {
            let spec = &t.columns()[col];
            (at, b.figure(&spec.key, &spec.label, signed_fmt.clone()).unit(chosen.unit).id())
        })
        .collect();
    let net_id = b.figure("net", "Net", signed_fmt).unit(chosen.unit).keep().id();
    b.sort(net_id, Direction::Descending);
    if let Some(why) = &population.refused {
        b.warn(why.as_str());
    }

    let labels = Labels::of(beside);
    for (partner, parts, net) in rows {
        let key = labels.row_key(partner).map_or_else(|| format!("#{partner}"), |k| k.as_str().to_owned());
        let mut r = b.row(&key).who(partner_id, partner_who(&labels, partner));
        for &(at, col_id) in &part_ids {
            r = r.value(col_id, parts[at].clone());
        }
        r = r.value(net_id, net);
        if let Some((tag, _)) = key.split_once('#') {
            r.country(tag);
        }
    }
    let why = subject_name.text().map(|name| format!("{} trades no resources at this date", name.as_str()));
    b.empty("No Resource Trade", why.as_deref());
    b.build().map_err(views::not_built)
}

pub static FLOW_VIEW: View = View {
    kind: "trade-flows",
    view: "flow",
    title: "Trade Flows",
    group: "Economy",
    label: "Flows",
    family: Family::Flow,
    reads: FLOW_READS,
    options: &[MEASURE, views::flow::period(views::When::equal(MEASURE.name, IC)), views::flow::SINCE, views::flow::UNTIL, TOP, FOLLOW, COUNTRIES, BETWEEN, views::chart::LEGEND, views::chart::HIDDEN],
    choose: None,
    program: Program::Stamped(views::Stamped::Flow(trade_flow)),
};

fn trade_matrix(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<MatrixModel>, views::Blocked> {
    matrix::matrix(&measure(options).matrix, Ranking::Traffic, options, state, beside, hour)
}

pub static TABLE_VIEW: View = View {
    kind: "trade-flows",
    view: "table",
    title: "Trade Flows",
    group: "Economy",
    label: "Table",
    family: Family::Table,
    reads: TABLE_READS,
    options: TABLE_OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: NO_COUNTRY }),
    program: Program::Stamped(views::Stamped::Table(trade_table)),
};

pub static MATRIX_VIEW: View = View {
    kind: "trade-flows",
    view: "matrix",
    title: "Trade Flows",
    group: "Economy",
    label: "Matrix",
    family: Family::HeatMatrix,
    reads: MATRIX_READS,
    options: MATRIX_OPTIONS,
    choose: None,
    program: Program::Stamped(views::Stamped::HeatMatrix(trade_matrix)),
};
