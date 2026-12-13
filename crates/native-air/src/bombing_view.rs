use dataset::State;
use views::breakdown::{self, LABELS_ON_BAR, LABELS_ON_RING, Look, Setup};
use views::common::COUNTRY;
use views::{Beside, Choose, Family, OptionKind, OptionSpec, Options, Param, Population, Program, Read, View};
use widget_models::breakdown::{BreakdownModel, Form};
use widget_data::model::Valid;
use widget_data::{Fixed, Format, NumberFormat, Value};

use crate::bombing::BOMBING;

pub const DIRECTION: OptionSpec = OptionSpec {
    name: "direction",
    label: views::MEASURE,
    kind: OptionKind::Choice { choices: &[("taken", "Damage Suffered"), ("dealt", "Damage Inflicted")], default: "taken" },
};

const PARTS_OPTIONS: &[OptionSpec] = &[COUNTRY, DIRECTION, LABELS_ON_BAR];
const RING_OPTIONS: &[OptionSpec] = &[COUNTRY, DIRECTION, LABELS_ON_RING];
const MOSAIC_OPTIONS: &[OptionSpec] = &[COUNTRY, DIRECTION, views::chart::LEGEND, views::chart::HIDDEN];
const READS: &[Read] = &[Read { dataset: &BOMBING, params: &[("direction", Param::Option("direction"))] }, views::series::HOLDERS];
const CHOOSE: &str = "Choose a country to see its bombing damage.";
const NONE: &str = "The recording holds no bombing damage for";
const TITLE: &str = "Bombing Damage Breakdown";

const NOTHING: &str = "No Bombing Damage";
pub const NOTHING_SEEN_SUFFERED: &str = "Nothing Seen \u{b7} Damage Suffered";
pub const NOTHING_SEEN_INFLICTED: &str = "Nothing Seen \u{b7} Damage Inflicted";

const SUFFERED: Look = Look::country(TITLE, "Suffered", CHOOSE, NONE).unit("Building Levels").nothing(NOTHING);
const INFLICTED: Look = Look::country(TITLE, "Inflicted", CHOOSE, NONE).unit("Building Levels").nothing(NOTHING);

fn unseen(parts: &breakdown::Parts) -> bool {
    parts.parts.is_empty() && parts.empty.is_none() && matches!(parts.whole, Value::Partial { .. }) && parts.whole.measured().is_some_and(Fixed::is_zero)
}

pub fn bombing(form: Form, options: &Options, state: &State, beside: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, views::Blocked> {
    let dealt = options.choice(DIRECTION.name) == "dealt";
    let look = if dealt { &INFLICTED } else { &SUFFERED };
    let mut parts = breakdown::read(look, options, state)?;
    parts.format = Format::Number(NumberFormat::new(2));
    if unseen(&parts) {
        parts.empty = Some((if dealt { NOTHING_SEEN_INFLICTED } else { NOTHING_SEEN_SUFFERED }).to_owned());
    } else {
        parts.why = options.country(COUNTRY.name).and_then(|tag| views::series::Labels::of(beside).tag_name(tag));
    }
    let basis = format!("{}:{}", options.country(COUNTRY.name).unwrap_or(""), options.choice(DIRECTION.name));
    breakdown::build(look, &Setup { form, basis: &basis, hierarchy: "building" }, options, parts, hour)
}

fn parts(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, views::Blocked> {
    bombing(Form::Parts, options, state, beside, hour)
}

fn ring(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, views::Blocked> {
    bombing(Form::Ring, options, state, beside, hour)
}

fn mosaic(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, views::Blocked> {
    bombing(Form::Mosaic, options, state, beside, hour)
}

const BASE: View = View {
    kind: "bombing-damage-breakdown",
    view: "parts",
    title: TITLE,
    group: "Air",
    label: "Parts",
    family: Family::Breakdown,
    reads: READS,
    options: PARTS_OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Breakdown(parts)),
};

pub static PARTS: View = BASE;

pub static RING: View = View { view: "ring", label: "Ring", options: RING_OPTIONS, program: Program::Stamped(views::Stamped::Breakdown(ring)), ..BASE };

pub static MOSAIC: View = View { view: "mosaic", label: "Mosaic", options: MOSAIC_OPTIONS, program: Program::Stamped(views::Stamped::Breakdown(mosaic)), ..BASE };

#[cfg(test)]
mod tests {
    use widget_data::Bound;

    use super::*;

    #[test]
    fn damage_none_of_which_was_seen_says_so_once_and_briefly() {
        let format = Format::Number(NumberFormat::new(2));
        let missed = Value::partial(Fixed::ZERO, dataset::rows::reason("Bombing while paused was not recorded"), Bound::AtLeast);
        assert!(unseen(&breakdown::Parts::new(format.clone(), missed)), "a lower bound of zero with no parts is nothing seen");
        assert!(!unseen(&breakdown::Parts::new(format.clone(), Value::Zero)), "a recorded zero is no damage, not nothing seen");
        assert!(!unseen(&breakdown::Parts::new(format, Value::known(Fixed::integer(2)))));
    }
}
