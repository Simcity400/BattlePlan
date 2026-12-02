use dataset::State;
use views::breakdown::{self, Look, Part, Parts};
use views::common::COUNTRY;
use views::{Beside, Choose, Family, OptionKind, OptionSpec, Options, Param, Population, Program, Read, Side, View};
use widget_breakdown::{BreakdownModel, Form, Who};
use widget_core::Value;
use widget_core::model::{Paint, Valid};

use crate::construction::CONSTRUCTION;
use crate::repairs::REPAIRS;
use crate::spending::SPENDING;
use crate::tree::{Sum, known_text};

pub(crate) const GROUP: &str = "Economy";

pub const FACTORIES: OptionSpec = OptionSpec { name: "factories", label: "Factories", kind: OptionKind::Choice { choices: &[("military", "Military factories"), ("dockyards", "Dockyards")], default: "military" } };
pub const EQUIPMENT: OptionSpec = OptionSpec { name: "equipment", label: "Equipment", kind: OptionKind::Choice { choices: &[("air", "Air"), ("land", "Land")], default: "air" } };

const PRODUCTION_CHOOSE: &str = "Choose a country to see its production spending.";
pub(crate) const FACTORY_CHOOSE: &str = "Choose a country to see its military factory spending.";
pub(crate) const DOCKYARD_CHOOSE: &str = "Choose a country to see its dockyard spending.";
const BUILDING_CHOOSE: &str = "Choose a country to see its construction spending.";
const REPAIR_NONE: &str = "The recording holds no dockyard repairs for";

const PRODUCTION: Look = Look::country("Used", PRODUCTION_CHOOSE, "The recording holds no production spending for").unit("IC");
const FACTORY: Look = Look::country("Used", FACTORY_CHOOSE, "The recording holds no military factory spending for").unit("IC");
const DOCKYARD: Look = Look::country("Used", DOCKYARD_CHOOSE, "The recording holds no dockyard spending for").unit("IC");
const REPAIR: Look = Look::country("Used", DOCKYARD_CHOOSE, REPAIR_NONE).unit("IC");
const BUILDING: Look = Look::country("Used", BUILDING_CHOOSE, "The recording holds no construction spending for").unit("IC");

pub(crate) const FACTORY_READS: &[Read] = &[Read { dataset: &SPENDING, params: &[("scope", Param::Option("equipment"))] }];
pub(crate) const DOCKYARD_READS: &[Read] = &[Read { dataset: &SPENDING, params: &[("scope", Param::Fixed("dockyard-purposes"))] }, Read { dataset: &REPAIRS, params: &[] }];

fn sum(values: &[&Value]) -> Value {
    let mut sum = Sum::default();
    for value in values {
        sum.add(value);
    }
    sum.value()
}

pub(crate) fn factory_form(form: Form, options: &Options, state: &State, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    breakdown::project(&FACTORY, form, options, state, hour)
}

pub(crate) fn dockyard_form(form: Form, options: &Options, state: &State, beside: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    let mut built = breakdown::read(&DOCKYARD, options, state)?;
    let repaired = match beside.of(&REPAIRS) {
        Some(Side::Read(state)) => breakdown::read(&REPAIR, options, state).unwrap_or_else(|why| Parts::unrecorded(built.format.clone(), &why)),
        Some(Side::Without(why)) => Parts::unrecorded(built.format.clone(), why),
        None => Parts::unrecorded(built.format.clone(), REPAIR_NONE),
    };
    let whole = if built.parts.is_empty() { repaired.whole.clone() } else { sum(&[&built.whole, &repaired.whole]) };
    let at = built.parts.iter().position(|part| part.key != "new" && part.key != "refit").unwrap_or(built.parts.len());
    built.parts.insert(at, Part { key: "repair".to_owned(), who: Who::new(known_text("Repairs"), Paint::Series(2)), value: repaired.whole, note: None, children: repaired.parts });
    built.whole = whole;
    built.unsplit = None;
    breakdown::build(&DOCKYARD, form, built, hour)
}

fn production(options: &Options, state: &State, _: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    breakdown::project(&PRODUCTION, Form::Ring, options, state, hour)
}

fn factory(options: &Options, state: &State, _: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    factory_form(Form::Ring, options, state, hour)
}

fn construction(options: &Options, state: &State, _: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    breakdown::project(&BUILDING, Form::Ring, options, state, hour)
}

fn dockyard(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    dockyard_form(Form::Ring, options, state, beside, hour)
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
    choose: Some(Choose { option: COUNTRY.name, prompt: PRODUCTION_CHOOSE }),
    program: Program::Stamped(views::Stamped::Breakdown(production)),
};

pub static MILITARY_FACTORY: View = View {
    kind: "military-factory-spending",
    view: "ring",
    title: "Military factory spending",
    group: GROUP,
    label: "Ring",
    family: Family::Breakdown,
    reads: FACTORY_READS,
    options: &[COUNTRY, EQUIPMENT],
    choose: Some(Choose { option: COUNTRY.name, prompt: FACTORY_CHOOSE }),
    program: Program::Stamped(views::Stamped::Breakdown(factory)),
};

pub static DOCKYARDS: View = View {
    kind: "dockyard-spending",
    view: "ring",
    title: "Dockyard spending",
    group: GROUP,
    label: "Ring",
    family: Family::Breakdown,
    reads: DOCKYARD_READS,
    options: &[COUNTRY],
    choose: Some(Choose { option: COUNTRY.name, prompt: DOCKYARD_CHOOSE }),
    program: Program::Stamped(views::Stamped::Breakdown(dockyard)),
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
    choose: Some(Choose { option: COUNTRY.name, prompt: BUILDING_CHOOSE }),
    program: Program::Stamped(views::Stamped::Breakdown(construction)),
};
