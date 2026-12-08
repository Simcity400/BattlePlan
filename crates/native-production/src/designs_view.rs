use dataset::State;
use views::common::COUNTRY;
use views::table::{Link, Shown, Subject, TableLook, linked};
use views::{Beside, Choose, Family, OptionSpec, Options, Population, Program, Read, View};
use widget_data::Direction;
use widget_data::model::Valid;
use widget_models::table::TableModel;

use crate::designs::{CURRENT, DESIGNS, EQUIPMENT, STATE};
use crate::organisations::filter_country_rows;

const OPTIONS: &[OptionSpec] = &[COUNTRY];
const READS: &[Read] = &[Read { dataset: &DESIGNS, params: &[] }];
const CHOOSE: &str = "Choose a country to see its designs.";

pub const DETAIL: &str = "game:equipment-designer";
pub const SUBJECT: &str = "design:";
pub const LINK: Link = Link { detail: DETAIL, subject: Subject::Key(|key| crate::organisations::id_after_slot(key).map(|id| format!("{SUBJECT}{id}"))) };

const LOOK: TableLook = TableLook {
    who: "Design",
    countries: false,
    shown: &[Shown::Text(EQUIPMENT.key), Shown::Status { key: STATE.key, running: CURRENT }],
    sort: Some((STATE.key, Direction::Ascending)),
    ranked: false,
    absent: "The recording holds no reading for this design at this hour.",
    missing: "The dataset holds no equipment design readings",
    empty: "No Equipment Designs",
    noun: Some(("Design", "Designs")),
};

fn designs_table(options: &Options, state: &State, _: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, String> {
    let tag = options.country(COUNTRY.name).ok_or_else(|| CHOOSE.to_owned())?;
    let filtered = filter_country_rows(state, tag)?;
    linked(&LOOK, &LINK, options, &filtered, &Population::default(), hour)
}

pub static DEFAULT: View = View {
    kind: "equipment-designs",
    view: "default",
    title: "Equipment Designs",
    group: "Economy",
    label: "Table",
    family: Family::Table,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Table(designs_table)),
};
