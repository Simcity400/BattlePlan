use views::common::{COUNTRIES, FOLLOW, TOP};
use views::{Family, OptionKind, OptionSpec, Program, Read, View};
use widget_models::bars::{Bind, RatioTone};

use crate::lend_lease_balance::{FUEL_RECEIVED, FUEL_SENT, INDUSTRY_RECEIVED, INDUSTRY_SENT, LEND_LEASE_BALANCE};

pub const MEASURE: OptionSpec = OptionSpec { name: "measure", label: views::MEASURE, kind: OptionKind::Measure { choices: &[("industry", "Industry"), ("fuel", "Fuel")], default: "industry" } };

pub(crate) const AMOUNT_DECIMALS: u8 = 2;
pub const COUNTRY_HEAD: &str = "Country";
pub(crate) const OFF_THE_ROSTERS: &str = "The recording keeps lend-lease totals only for countries in a war, and this country is in none at this hour.";

pub(crate) static BALANCE_VIEW: View = View {
    kind: "lend-lease-balance",
    view: "default",
    title: "Lend-Lease Balance",
    label: "Butterfly",
    family: Family::Bars,
    reads: &[Read { dataset: &LEND_LEASE_BALANCE, params: &[] }],
    options: &[MEASURE, TOP, FOLLOW, COUNTRIES, views::chart::RATIO],
    choose: None,
    program: Program::Bars(|o| {
        let (received, sent, unit) = match o.choice(MEASURE.name) {
            "fuel" => (FUEL_RECEIVED, FUEL_SENT, "Fuel"),
            _ => (INDUSTRY_RECEIVED, INDUSTRY_SENT, "Industry"),
        };
        let bind = Bind {
            ratio: o.toggle(views::chart::RATIO.name).then_some((RatioTone::Neutral, views::chart::RATIO_DECIMALS)),
            absent: Some(OFF_THE_ROSTERS),
            name_header: Some(COUNTRY_HEAD.into()),
            format: Some(widget_data::Format::Number(widget_data::format::NumberFormat::new(AMOUNT_DECIMALS).fixed())),
            unit: Some(unit.into()),
            ..Bind::paired(received, sent)
        };
        views::common::countries(bind, o)
    }),
};
