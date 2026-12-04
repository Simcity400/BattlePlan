use dataset::State;
use views::common::{COUNTRIES, FOLLOW, TOP};
use views::table::{Link, Shown, Subject, TableLook, linked};
use views::{Beside, Family, OptionSpec, Options, Population, Program, Read, View};
use widget_core::{Direction, Value};
use widget_core::model::Valid;
use widget_table::TableModel;

use crate::agencies::{AGENCIES, COUNTRY_ID};

pub const DETAIL: &str = "game:intelligence-agency";
pub const SUBJECT: &str = "agency:";
pub const LINK: Link = Link { detail: DETAIL, subject: Subject::Cell(COUNTRY_ID, |cell| cell.value().and_then(Value::exact).and_then(|id| u32::try_from(id.trunc()).ok()).map(|id| format!("{SUBJECT}{id}"))) };

const OPTIONS: &[OptionSpec] = &[TOP, FOLLOW, COUNTRIES];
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

fn agencies_table(options: &Options, state: &State, population: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, String> {
    linked(&TABLE_LOOK, &LINK, options, state, population, hour)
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
