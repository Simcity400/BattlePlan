use dataset::State;
use views::common::COUNTRY;
use views::{Beside, Choose, Family, Options, Population, Program, View};
use widget_breakdown::{BreakdownModel, Form};
use widget_core::model::Valid;

use crate::rings::{DOCKYARD_CHOOSE, DOCKYARD_READS, EQUIPMENT, FACTORY_CHOOSE, FACTORY_READS, GROUP, dockyard_form, factory_form};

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

pub static DOCKYARDS_MOSAIC: View = View {
    kind: "dockyard-spending",
    view: "mosaic",
    title: "Dockyard spending",
    group: GROUP,
    label: "Mosaic",
    family: Family::Breakdown,
    reads: DOCKYARD_READS,
    options: &[COUNTRY],
    choose: Some(Choose { option: COUNTRY.name, prompt: DOCKYARD_CHOOSE }),
    program: Program::Stamped(views::Stamped::Breakdown(dockyard_mosaic)),
};

pub static DOCKYARDS_PARTS: View = View {
    kind: "dockyard-spending",
    view: "parts",
    title: "Dockyard spending",
    group: GROUP,
    label: "Parts",
    family: Family::Breakdown,
    reads: DOCKYARD_READS,
    options: &[COUNTRY],
    choose: Some(Choose { option: COUNTRY.name, prompt: DOCKYARD_CHOOSE }),
    program: Program::Stamped(views::Stamped::Breakdown(dockyard_parts)),
};

pub static MILITARY_FACTORY_MOSAIC: View = View {
    kind: "military-factory-spending",
    view: "mosaic",
    title: "Military factory spending",
    group: GROUP,
    label: "Mosaic",
    family: Family::Breakdown,
    reads: FACTORY_READS,
    options: &[COUNTRY, EQUIPMENT],
    choose: Some(Choose { option: COUNTRY.name, prompt: FACTORY_CHOOSE }),
    program: Program::Stamped(views::Stamped::Breakdown(factory_mosaic)),
};

pub static MILITARY_FACTORY_PARTS: View = View {
    kind: "military-factory-spending",
    view: "parts",
    title: "Military factory spending",
    group: GROUP,
    label: "Parts",
    family: Family::Breakdown,
    reads: FACTORY_READS,
    options: &[COUNTRY, EQUIPMENT],
    choose: Some(Choose { option: COUNTRY.name, prompt: FACTORY_CHOOSE }),
    program: Program::Stamped(views::Stamped::Breakdown(factory_parts)),
};
