use dataset::State;
use views::breakdown::{FORM, NAMES_IN_RING, RingLook, laid_out};
use views::common::COUNTRY;
use views::{Beside, Choose, Family, OptionKind, OptionSpec, Options, Param, Population, Program, Read, View};
use widget_breakdown::BreakdownModel;
use widget_core::model::Valid;

use crate::bombing::BOMBING;

pub const DIRECTION: OptionSpec = OptionSpec {
    name: "direction",
    label: "Damage",
    kind: OptionKind::Choice { choices: &[("taken", "Suffered"), ("dealt", "Inflicted")], default: "taken" },
};

const OPTIONS: &[OptionSpec] = &[COUNTRY, DIRECTION, FORM, NAMES_IN_RING];
const READS: &[Read] = &[Read { dataset: &BOMBING, params: &[("direction", Param::Option("direction"))] }];
const CHOOSE: &str = "Choose a country to see its bombing damage.";
const NONE: &str = "The recording holds no bombing damage for";

const SUFFERED: RingLook = RingLook { label: "Suffered", choose: CHOOSE, none: NONE };
const INFLICTED: RingLook = RingLook { label: "Inflicted", choose: CHOOSE, none: NONE };

fn bombing_ring(options: &Options, state: &State, _: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    let look = if options.choice(DIRECTION.name) == "dealt" { &INFLICTED } else { &SUFFERED };
    laid_out(look, options, state, hour)
}

pub static DEFAULT: View = View {
    kind: "bombing-damage-breakdown",
    view: "default",
    title: "Bombing damage breakdown",
    group: "Air",
    label: "Ring",
    family: Family::Breakdown,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Breakdown(bombing_ring)),
};
