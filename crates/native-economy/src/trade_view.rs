use dataset::State;
use views::flow::{FlowLook, flow};
use views::series::LABELS;
use views::{Beside, Family, Options, Population, Program, Read, View};
use widget_core::model::Valid;
use widget_flow::FlowModel;

use crate::trade::{COL_DELIVERED, PART, TRADE, TRADE_UNREAD};

const FLOW_READS: &[Read] = &[Read { dataset: &TRADE, params: &[] }, LABELS];

const FLOW_LOOK: FlowLook = FlowLook {
    value: COL_DELIVERED,
    parts: Some(PART),
    names: &dataset::countries::COUNTRIES,
    label: "Trade",
    headers: ("Exporters", "Importers"),
    unread: TRADE_UNREAD,
};

fn trade_flow(_: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<FlowModel>, String> {
    flow(&FLOW_LOOK, state, beside, hour)
}

pub static FLOW_VIEW: View = View {
    kind: "trade-flows",
    view: "flow",
    title: "Trade flows",
    group: "Economy",
    label: "Flow",
    family: Family::Flow,
    reads: FLOW_READS,
    options: &[],
    choose: None,
    program: Program::Flow(trade_flow),
};
