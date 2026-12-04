use dataset::State;
use views::common::{COUNTRIES, FOLLOW};
use views::table::{Shown, TableLook, table};
use views::{Beside, Family, OptionKind, OptionSpec, Options, Population, Program, Read, View};
use widget_core::Direction;
use widget_core::model::Valid;
use widget_table::TableModel;

use crate::agencies::AGENCIES;

pub const TOP: OptionSpec = OptionSpec { name: "top", label: "Countries shown", kind: OptionKind::Count { min: 1, max: 1_500, default: None } };
pub const RANK: OptionSpec = OptionSpec {
    name: "rank",
    label: "Top countries by",
    kind: OptionKind::Choice { choices: &[("defense", "Counter-intelligence"), ("active", "Active operatives"), ("maximum", "Maximum operatives")], default: "defense" },
};
const OPTIONS: &[OptionSpec] = &[TOP, RANK, FOLLOW, COUNTRIES];
const READS: &[Read] = &[Read { dataset: &AGENCIES, params: &[] }];

const TABLE_LOOK: TableLook = TableLook {
    who: "Country",
    countries: true,
    shown: &[
        Shown::Text("agency"),
        Shown::Figure("upgrades"),
        Shown::Sorted { shown: &Shown::Text("defense"), by: "defense-level" },
        Shown::Figure("active"),
        Shown::Figure("maximum"),
    ],
    sort: Some(("defense", Direction::Descending)),
    ranked: false,
    absent: "The recording holds no agency reading for this country at this hour.",
    missing: "The dataset holds no intelligence agency readings",
    empty: "No intelligence agencies at this date.",
};

const BY_ACTIVE: TableLook = TableLook { sort: Some(("active", Direction::Descending)), ..TABLE_LOOK };
const BY_MAXIMUM: TableLook = TableLook { sort: Some(("maximum", Direction::Descending)), ..TABLE_LOOK };

fn agencies_table(options: &Options, state: &State, population: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, String> {
    let look = match options.choice(RANK.name) {
        "active" => &BY_ACTIVE,
        "maximum" => &BY_MAXIMUM,
        _ => &TABLE_LOOK,
    };
    table(look, options, state, population, hour)
}


pub static DEFAULT: View = View {
    kind: "agency-comparison",
    view: "default",
    title: "Agency comparison",
    group: "Intelligence",
    label: "Table",
    family: Family::Table,
    reads: READS,
    options: OPTIONS,
    choose: None,
    program: Program::Stamped(views::Stamped::Table(agencies_table)),
};
