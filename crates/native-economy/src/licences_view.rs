use views::common::{COUNTRIES, FOLLOW};
use views::flow::{Chosen, FlowLook, SHOWN, between, chosen_flow};
use views::series::LABELS;
use views::{Family, Program, Read, View};

use crate::licences::{COL_LICENCES, LICENCES, UNREAD};

const BETWEEN: views::OptionSpec = between(&[("touching", "Their Licences With Anyone"), ("between", "Only Licences Between Them")]);
const LOOK: FlowLook = FlowLook { value: COL_LICENCES, parts: None, names: &dataset::countries::COUNTRIES, label: "Licences", headers: ("Licensed From", "Licensed To"), unread: UNREAD, unit: None };

pub static LICENCES_VIEW: View = View {
    kind: "production-licences",
    view: "default",
    title: "Production Licences",
    group: "Economy",
    label: "Flow",
    family: Family::Flow,
    reads: &[Read { dataset: &LICENCES, params: &[] }, LABELS],
    options: &[SHOWN, FOLLOW, COUNTRIES, BETWEEN],
    choose: None,
    program: Program::Stamped(views::Stamped::Flow(|o, s, _, b, h| chosen_flow(&LOOK, &Chosen::of(o), s, b, h))),
};
