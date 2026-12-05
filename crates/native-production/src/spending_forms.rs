use dataset::State;
use views::common::COUNTRY;
use views::{Beside, Choose, Family, Options, Population, Program, View};
use widget_breakdown::{BreakdownModel, Form};
use widget_core::model::Valid;

use crate::rings::{
    BUILDING_CHOOSE, BUILDING_READS, DOCKYARD_CHOOSE, DOCKYARD_READS, EQUIPMENT, FACTORIES, FACTORY_CHOOSE, FACTORY_READS, GROUP, IC_DECIMALS, PRODUCTION_CHOOSE, PRODUCTION_READS, REFITS, building_form,
    dockyard_form, factory_form, production_form,
};

fn dockyard_mosaic(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    dockyard_form(Form::Mosaic, options, state, beside, hour)
}

fn dockyard_parts(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    dockyard_form(Form::Parts, options, state, beside, hour)
}

fn factory_mosaic(options: &Options, state: &State, _: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    factory_form(Form::Mosaic, options, state, hour)
}

fn factory_parts(options: &Options, state: &State, _: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    factory_form(Form::Parts, options, state, hour)
}

fn production_mosaic(options: &Options, state: &State, _: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    production_form(Form::Mosaic, options, state, hour)
}

fn production_parts(options: &Options, state: &State, _: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    production_form(Form::Parts, options, state, hour)
}

fn building_mosaic(options: &Options, state: &State, _: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    building_form(Form::Mosaic, options, state, hour)
}

fn building_parts(options: &Options, state: &State, _: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    building_form(Form::Parts, options, state, hour)
}

pub static PRODUCTION_PARTS: View = View {
    kind: "production-spending",
    view: "parts",
    title: "Military Production Spending",
    group: GROUP,
    label: "Parts",
    family: Family::Breakdown,
    reads: PRODUCTION_READS,
    options: &[COUNTRY, FACTORIES, REFITS, IC_DECIMALS],
    choose: Some(Choose { option: COUNTRY.name, prompt: PRODUCTION_CHOOSE }),
    program: Program::Stamped(views::Stamped::Breakdown(production_parts)),
};

pub static PRODUCTION_MOSAIC: View = View {
    kind: "production-spending",
    view: "mosaic",
    title: "Military Production Spending",
    group: GROUP,
    label: "Mosaic",
    family: Family::Breakdown,
    reads: PRODUCTION_READS,
    options: &[COUNTRY, FACTORIES, REFITS, IC_DECIMALS],
    choose: Some(Choose { option: COUNTRY.name, prompt: PRODUCTION_CHOOSE }),
    program: Program::Stamped(views::Stamped::Breakdown(production_mosaic)),
};

pub static CONSTRUCTION_PARTS: View = View {
    kind: "construction-spending",
    view: "parts",
    title: "Construction Spending",
    group: GROUP,
    label: "Parts",
    family: Family::Breakdown,
    reads: BUILDING_READS,
    options: &[COUNTRY, IC_DECIMALS],
    choose: Some(Choose { option: COUNTRY.name, prompt: BUILDING_CHOOSE }),
    program: Program::Stamped(views::Stamped::Breakdown(building_parts)),
};

pub static CONSTRUCTION_MOSAIC: View = View {
    kind: "construction-spending",
    view: "mosaic",
    title: "Construction Spending",
    group: GROUP,
    label: "Mosaic",
    family: Family::Breakdown,
    reads: BUILDING_READS,
    options: &[COUNTRY, IC_DECIMALS],
    choose: Some(Choose { option: COUNTRY.name, prompt: BUILDING_CHOOSE }),
    program: Program::Stamped(views::Stamped::Breakdown(building_mosaic)),
};

pub static DOCKYARDS_MOSAIC: View = View {
    kind: "dockyard-spending",
    view: "mosaic",
    title: "Dockyard Spending",
    group: GROUP,
    label: "Mosaic",
    family: Family::Breakdown,
    reads: DOCKYARD_READS,
    options: &[COUNTRY, IC_DECIMALS],
    choose: Some(Choose { option: COUNTRY.name, prompt: DOCKYARD_CHOOSE }),
    program: Program::Stamped(views::Stamped::Breakdown(dockyard_mosaic)),
};

pub static DOCKYARDS_PARTS: View = View {
    kind: "dockyard-spending",
    view: "parts",
    title: "Dockyard Spending",
    group: GROUP,
    label: "Parts",
    family: Family::Breakdown,
    reads: DOCKYARD_READS,
    options: &[COUNTRY, IC_DECIMALS],
    choose: Some(Choose { option: COUNTRY.name, prompt: DOCKYARD_CHOOSE }),
    program: Program::Stamped(views::Stamped::Breakdown(dockyard_parts)),
};

pub static MILITARY_FACTORY_MOSAIC: View = View {
    kind: "military-factory-spending",
    view: "mosaic",
    title: "Military Factory Spending",
    group: GROUP,
    label: "Mosaic",
    family: Family::Breakdown,
    reads: FACTORY_READS,
    options: &[COUNTRY, EQUIPMENT, IC_DECIMALS],
    choose: Some(Choose { option: COUNTRY.name, prompt: FACTORY_CHOOSE }),
    program: Program::Stamped(views::Stamped::Breakdown(factory_mosaic)),
};

pub static MILITARY_FACTORY_PARTS: View = View {
    kind: "military-factory-spending",
    view: "parts",
    title: "Military Factory Spending",
    group: GROUP,
    label: "Parts",
    family: Family::Breakdown,
    reads: FACTORY_READS,
    options: &[COUNTRY, EQUIPMENT, IC_DECIMALS],
    choose: Some(Choose { option: COUNTRY.name, prompt: FACTORY_CHOOSE }),
    program: Program::Stamped(views::Stamped::Breakdown(factory_parts)),
};
