use dataset::State;
use views::common::COUNTRY;
use views::table::{Link, Shown, Subject, TableLook, linked};
use views::{Beside, Choose, Family, OptionSpec, Options, Population, Program, Read, View};
use widget_core::Direction;
use widget_core::model::Valid;
use widget_table::TableModel;

use crate::lines::{ACTIVE, COST, EFFICIENCY, LINES, MAX, MIO, MIO_ART, OUTPUT, PRIORITY, PRODUCED, REQUESTED};
use crate::organisations::filter_country_rows;

pub const DETAIL: &str = "production:line";
pub const LINK: Link = Link { detail: DETAIL, subject: Subject::Key(|key| Some(key.to_owned())) };

const OPTIONS: &[OptionSpec] = &[COUNTRY];
const READS: &[Read] = &[Read { dataset: &LINES, params: &[] }];
const CHOOSE: &str = "Choose a country to see its production lines.";

const LOOK: TableLook = TableLook {
    who: "Equipment",
    countries: false,
    shown: &[
        Shown::Figure(ACTIVE.key),
        Shown::Figure(MAX.key),
        Shown::Figure(REQUESTED.key),
        Shown::Figure(EFFICIENCY.key),
        Shown::Figure(OUTPUT.key),
        Shown::Figure(PRODUCED.key),
        Shown::Figure(PRIORITY.key),
        Shown::Figure(COST.key),
        Shown::Who { name: MIO.key, art: MIO_ART.key },
    ],
    sort: Some((ACTIVE.key, Direction::Descending)),
    ranked: false,
    absent: "The recording holds no reading for this production line at this hour.",
    missing: "The dataset holds no production line readings",
    empty: "No production lines at this date.",
};

fn lines_table(options: &Options, state: &State, _: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, String> {
    let tag = options.country(COUNTRY.name).ok_or_else(|| CHOOSE.to_owned())?;
    let filtered = filter_country_rows(state, tag)?;
    linked(&LOOK, &LINK, options, &filtered, &Population::default(), hour)
}

pub static DEFAULT: View = View {
    kind: "production-lines",
    view: "default",
    title: "Production lines",
    group: "Economy",
    label: "Table",
    family: Family::Table,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Table(lines_table)),
};
