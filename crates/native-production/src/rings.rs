use dataset::State;
use views::common::COUNTRY;
use views::{Beside, Choose, Family, OptionKind, OptionSpec, Options, Param, Population, Program, Read, View};
use widget_breakdown::{BreakdownModel, Who};
use widget_core::model::{Paint, Valid};

use crate::construction::CONSTRUCTION;
use crate::repairs::REPAIRS;
use crate::ring::{self, Look, Node, Owned};
use crate::spending::SPENDING;
use crate::tree::known_text;

const GROUP: &str = "Economy";

pub const FACTORIES: OptionSpec = OptionSpec { name: "factories", label: "Factories", kind: OptionKind::Choice { choices: &[("military", "Military factories"), ("dockyards", "Dockyards")], default: "military" } };
pub const EQUIPMENT: OptionSpec = OptionSpec { name: "equipment", label: "Equipment", kind: OptionKind::Choice { choices: &[("air", "Air"), ("land", "Land")], default: "air" } };

const PRODUCTION: Look = Look { label: "Used", unit: "IC", choose: "Choose a country to see its production spending.", none: "The recording holds no production spending for" };
const FACTORY: Look = Look { label: "Used", unit: "IC", choose: "Choose a country to see its military factory spending.", none: "The recording holds no military factory spending for" };
const DOCKYARD: Look = Look { label: "Used", unit: "IC", choose: "Choose a country to see its dockyard spending.", none: "The recording holds no dockyard spending for" };
const REPAIR: Look = Look { label: "Used", unit: "IC", choose: "Choose a country to see its dockyard spending.", none: "The recording holds no dockyard repairs for" };
const BUILDING: Look = Look { label: "Used", unit: "IC", choose: "Choose a country to see its construction spending.", none: "The recording holds no construction spending for" };

fn production(options: &Options, state: &State, _: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    ring::ring(&PRODUCTION, options, state, hour)
}

fn factory(options: &Options, state: &State, _: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    ring::ring(&FACTORY, options, state, hour)
}

fn construction(options: &Options, state: &State, _: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    ring::ring(&BUILDING, options, state, hour)
}

fn dockyard(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    let tag = ring::tag(&DOCKYARD, options)?;
    let built = ring::owned(&DOCKYARD, state, tag)?;
    let repaired = ring::beside(&REPAIR, beside.of(&REPAIRS), tag);
    let whole = if built.tops.is_empty() { repaired.whole.clone() } else { ring::sum(&[&built.whole, &repaired.whole]) };
    let mut tops = built.tops;
    let at = tops.iter().position(|node| node.key() != "new" && node.key() != "refit").unwrap_or(tops.len());
    tops.insert(at, Node::new("repair", Who::new(known_text("Repairs"), Paint::Series(2)), repaired.whole, repaired.tops));
    ring::build(&DOCKYARD, ring::format(state), Owned { whole, why: None, tops }, hour)
}

pub static MILITARY_PRODUCTION: View = View {
    kind: "production-spending",
    view: "default",
    title: "Military production spending",
    group: GROUP,
    label: "Ring",
    family: Family::Breakdown,
    reads: &[Read { dataset: &SPENDING, params: &[("scope", Param::Option("factories"))] }],
    options: &[COUNTRY, FACTORIES],
    choose: Some(Choose { option: COUNTRY.name, prompt: PRODUCTION.choose }),
    program: Program::Breakdown(production),
};

pub static MILITARY_FACTORY: View = View {
    kind: "military-factory-spending",
    view: "ring",
    title: "Military factory spending",
    group: GROUP,
    label: "Ring",
    family: Family::Breakdown,
    reads: &[Read { dataset: &SPENDING, params: &[("scope", Param::Option("equipment"))] }],
    options: &[COUNTRY, EQUIPMENT],
    choose: Some(Choose { option: COUNTRY.name, prompt: FACTORY.choose }),
    program: Program::Breakdown(factory),
};

pub static DOCKYARDS: View = View {
    kind: "dockyard-spending",
    view: "ring",
    title: "Dockyard spending",
    group: GROUP,
    label: "Ring",
    family: Family::Breakdown,
    reads: &[Read { dataset: &SPENDING, params: &[("scope", Param::Fixed("dockyard-purposes"))] }, Read { dataset: &REPAIRS, params: &[] }],
    options: &[COUNTRY],
    choose: Some(Choose { option: COUNTRY.name, prompt: DOCKYARD.choose }),
    program: Program::Breakdown(dockyard),
};

pub static CONSTRUCTION_SPENDING: View = View {
    kind: "construction-spending",
    view: "default",
    title: "Construction spending",
    group: GROUP,
    label: "Ring",
    family: Family::Breakdown,
    reads: &[Read { dataset: &CONSTRUCTION, params: &[] }],
    options: &[COUNTRY],
    choose: Some(Choose { option: COUNTRY.name, prompt: BUILDING.choose }),
    program: Program::Breakdown(construction),
};
