use views::common::COUNTRIES;
use views::flow::{Chosen, FlowLook, SHOWN, between, chosen_flow};
use views::series::LABELS;
use views::{Family, Program, Read, View};

use crate::licences::{COL_LICENCES, LICENCES, UNREAD};

const BETWEEN: views::OptionSpec = between(&[("touching", "Their licences with anyone"), ("between", "Only licences between them")]);
const LOOK: FlowLook = FlowLook { value: COL_LICENCES, parts: None, names: &dataset::countries::COUNTRIES, label: "Licences", headers: ("Licensed from", "Licensed to"), unread: UNREAD };

pub static LICENCES_VIEW: View = View {
    kind: "production-licences",
    view: "default",
    title: "Production licences",
    group: "Economy",
    label: "Flow",
    family: Family::Flow,
    reads: &[Read { dataset: &LICENCES, params: &[] }, LABELS],
    options: &[SHOWN, COUNTRIES, BETWEEN],
    choose: None,
    program: Program::Stamped(views::Stamped::Flow(|o, s, _, b, h| chosen_flow(&LOOK, &Chosen::of(o), s, b, h))),
};
