use views::common::{COUNTRIES, FOLLOW, TOP};
use views::{Family, OptionKind, OptionSpec, Program, Read, View};
use widget_bars::Bind;

use crate::lend_lease_balance::{FUEL_RECEIVED, FUEL_SENT, INDUSTRY_RECEIVED, INDUSTRY_SENT, LEND_LEASE_BALANCE};

pub const MEASURE: OptionSpec = OptionSpec { name: "measure", label: "Measure", kind: OptionKind::Choice { choices: &[("industry", "Industry"), ("fuel", "Fuel")], default: "industry" } };

pub static BALANCE_VIEW: View = View {
    kind: "lend-lease-balance",
    view: "default",
    title: "Lend-lease balance",
    group: "Economy",
    label: "Bars",
    family: Family::Bars,
    reads: &[Read { dataset: &LEND_LEASE_BALANCE, params: &[] }],
    options: &[MEASURE, TOP, FOLLOW, COUNTRIES],
    choose: None,
    program: Program::Bars(|o| {
        let (received, sent) = match o.choice(MEASURE.name) {
            "fuel" => (FUEL_RECEIVED, FUEL_SENT),
            _ => (INDUSTRY_RECEIVED, INDUSTRY_SENT),
        };
        views::common::countries(Bind::paired(received, sent), o)
    }),
};
