use dataset::State;
use views::common::COUNTRY;
use views::table::{Shown, TableLook, table};
use views::{Beside, Choose, Family, OptionSpec, Options, Population, Program, Read, View};
use widget_core::Direction;
use widget_core::model::Valid;
use widget_table::TableModel;

use crate::designs::{DESIGNS, EQUIPMENT, STATE};
use crate::organisations::filter_country_rows;

const OPTIONS: &[OptionSpec] = &[COUNTRY];
const READS: &[Read] = &[Read { dataset: &DESIGNS, params: &[] }];
const CHOOSE: &str = "Choose a country to see its designs.";

const LOOK: TableLook = TableLook {
    who: "Design",
    countries: false,
    shown: &[Shown::Text(EQUIPMENT.key), Shown::Text(STATE.key)],
    sort: Some((STATE.key, Direction::Ascending)),
    ranked: false,
    absent: "The recording holds no reading for this design at this hour.",
    missing: "The dataset holds no equipment design readings",
    empty: "No equipment designs at this date.",
};

fn designs_table(options: &Options, state: &State, _: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, String> {
    let tag = options.country(COUNTRY.name).ok_or_else(|| CHOOSE.to_owned())?;
    let filtered = filter_country_rows(state, tag)?;
    table(&LOOK, options, &filtered, &Population::default(), hour)
}

pub static DEFAULT: View = View {
    kind: "equipment-designs",
    view: "default",
    title: "Equipment designs",
    group: "Economy",
    label: "Table",
    family: Family::Table,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Table(designs_table)),
};
