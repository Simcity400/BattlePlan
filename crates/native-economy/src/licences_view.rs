use views::flow::{FlowLook, flow};
use views::series::LABELS;
use views::{Family, Program, Read, View};

use crate::licences::{COL_LICENCES, LICENCES, UNREAD};

const LOOK: FlowLook = FlowLook { value: COL_LICENCES, parts: None, names: &dataset::countries::COUNTRIES, label: "Licences", headers: ("Licensed from", "Licensed to"), unread: UNREAD };

pub static LICENCES_VIEW: View = View {
    kind: "production-licences",
    view: "default",
    title: "Production licences",
    group: "Economy",
    label: "Flow",
    family: Family::Flow,
    reads: &[Read { dataset: &LICENCES, params: &[] }, LABELS],
    options: &[],
    choose: None,
    program: Program::Stamped(views::Stamped::Flow(|_, s, _, b, h| flow(&LOOK, s, b, h))),
};
