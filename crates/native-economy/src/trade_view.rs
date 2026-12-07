use std::collections::BTreeSet;

use dataset::State;
use dataset::rows::reason;
use game_model::resources::DECIMALS;
use views::common::COUNTRY;
use views::common::{COUNTRIES, FOLLOW};
use views::flow::{Chosen, FlowLook, SHOWN, between, chosen_flow};
use views::matrix::{self, MatrixLook, Ranking};
use views::pairs;
use views::common::TOP;
use views::series::{LABELS, Labels};
use views::{Beside, Choose, Family, Options, Population, Program, Read, Side, View};
use widget_core::model::{Paint, Valid};
use widget_core::{Direction, Fixed, Format, NumberFormat, TextValue, Value};
use widget_flow::FlowModel;
use widget_heat::{MatrixModel, Scale};
use widget_table::{TableBuilder, TableModel, Who};

use crate::trade::{COL_DELIVERED, PART, TRADE, TRADE_UNREAD};

pub const NO_COUNTRY: &str = "Choose a country to see its trade by partner and resource";

const OUT_OF_RANGE: &str = "The recorded trade balance is out of range";
const UNHELD: &str = "No country holds this tag at this hour.";
const FLOW_READS: &[Read] = &[Read { dataset: &TRADE, params: &[] }, LABELS];
const MATRIX_READS: &[Read] = &[Read { dataset: &TRADE, params: &[] }, LABELS];
const TABLE_OPTIONS: &[views::OptionSpec] = &[COUNTRY];

const FLOW_LOOK: FlowLook = FlowLook {
    value: COL_DELIVERED,
    parts: Some(PART),
    names: &dataset::countries::COUNTRIES,
    label: "Trade",
    headers: ("Exporters", "Importers"),
    unread: TRADE_UNREAD,
};

fn trade_scale() -> Scale {
    Scale::sequential(Format::Number(NumberFormat::new(DECIMALS))).unit("Units Per Day")
}

fn trade_format() -> Format {
    Format::Number(NumberFormat::new(DECIMALS))
}

const MATRIX_LOOK: MatrixLook = MatrixLook {
    value: COL_DELIVERED,
    names: &dataset::countries::COUNTRIES,
    scale: trade_scale,
    unread: TRADE_UNREAD,
    unheld: UNHELD,
    rank: None,
    facts: &[],
    figure: None,
    reverse: None,
    total: Some(matrix::Total { header: "Total", format: trade_format }),
    drill: Some(matrix::Drill { title: "Trade Flows", noun: "Trade", unit: "Units Per Day", prefix: PART }),
    status: None,
};

const MATRIX_OPTIONS: &[views::OptionSpec] = &[TOP, FOLLOW, COUNTRIES, matrix::ORDER, views::chart::LEGEND];

pub(crate) fn chosen_slot(options: &Options, beside: &Beside<'_>, prompt: &str) -> Result<(u64, TextValue), String> {
    let tag = options.country(COUNTRY.name).ok_or_else(|| prompt.to_owned())?;
    let countries = match beside.of(&dataset::countries::COUNTRIES) {
        Some(Side::Read(state)) => state,
        Some(Side::Without(why)) => return Err(why.to_string()),
        None => return Err("This view reads no country names (world.countries) at this hour".to_owned()),
    };
    if let Some(why) = &countries.missing {
        return Err(why.to_string());
    }
    let labels = Labels::of(beside);
    let slots = labels.slots(tag);
    match slots.as_slice() {
        [slot] => Ok((*slot, labels.who(*slot).0)),
        [] => Err(format!("No country holds {tag} at this hour")),
        many => Err(format!("{tag} is held by {} countries at this hour; choose one of them", many.len())),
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

fn trade_flow(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<FlowModel>, String> {
    chosen_flow(&FLOW_LOOK, &Chosen::of(options), state, beside, hour)
}

fn trade_table(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, String> {
    let (subject, _) = chosen_slot(options, beside, NO_COUNTRY)?;
    let read = pairs::read(state, COL_DELIVERED, TRADE_UNREAD)?;
    let total_col = pairs::column(state, COL_DELIVERED)?;
    let t = &state.table;
    let part_cols: Vec<usize> = (0..t.columns().len()).filter(|&c| t.columns()[c].key.starts_with(PART) && t.columns()[c].key.len() > PART.len()).collect();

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
            (at, b.figure(&spec.key, &spec.label, signed_fmt.clone()).id())
        })
        .collect();
    let net_id = b.figure("net", "Net", signed_fmt).keep().id();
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
    b.empty("No resource trade at this date.", None);
    b.build().map_err(|e| e.to_string())
}

pub static FLOW_VIEW: View = View {
    kind: "trade-flows",
    view: "flow",
    title: "Trade Flows",
    group: "Economy",
    label: "Flow",
    family: Family::Flow,
    reads: FLOW_READS,
    options: &[SHOWN, FOLLOW, COUNTRIES, BETWEEN],
    choose: None,
    program: Program::Stamped(views::Stamped::Flow(trade_flow)),
};

fn trade_matrix(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<MatrixModel>, String> {
    matrix::matrix(&MATRIX_LOOK, Ranking::Traffic, options, state, beside, hour)
}

pub static TABLE_VIEW: View = View {
    kind: "trade-flows",
    view: "table",
    title: "Trade Flows",
    group: "Economy",
    label: "Table",
    family: Family::Table,
    reads: FLOW_READS,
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
