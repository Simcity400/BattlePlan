use dataset::State;
use views::common::COUNTRY;
use views::table::{Link, Shown, Subject, TableLook, linked};
use views::{Beside, Choose, Family, OptionSpec, Options, Population, Program, Read, View};
use widget_data::Direction;
use widget_data::model::Valid;
use widget_models::table::TableModel;

use crate::organisations::{COOLDOWN, FUNDS, ORGANISATIONS, POINTS, POLICY, SIZE, TRAITS, filter_country_rows};

const OPTIONS: &[OptionSpec] = &[COUNTRY];
const READS: &[Read] = &[Read { dataset: &ORGANISATIONS, params: &[("rows", views::Param::Owned(COUNTRY.name))] }];
const CHOOSE: &str = "Choose a country to see its organisations.";

pub const DETAIL: &str = "game:industrial-organisation";
pub const SUBJECT: &str = "mio:";
pub const LINK: Link = Link { detail: DETAIL, name: "Military Industrial Organisation", subject: Subject::Key(|key| crate::organisations::id_after_slot(key).map(|id| format!("{SUBJECT}{id}"))) };

const LOOK: TableLook = TableLook {
    who: "Organisation",
    countries: false,
    shown: &[Shown::Figure(SIZE.key), Shown::Figure(FUNDS.key), Shown::Measured { key: POINTS.key, unit: None, short: Some("Points") }, Shown::Figure(TRAITS.key), Shown::Text(POLICY.key), Shown::Figure(COOLDOWN.key)],
    sort: Some((SIZE.key, Direction::Descending)),
    ranked: false,
    absent: "The recording holds no reading for this organisation at this hour.",
    missing: "The dataset holds no industrial organisation readings",
    empty: "No Industrial Organisations",
    noun: Some(("Organisation", "Organisations")),
    words: &[],
    tones: &[],
    every_bar: false,
};

const UNSET: TableLook = TableLook { shown: &[Shown::Figure(SIZE.key), Shown::Figure(FUNDS.key), Shown::Measured { key: POINTS.key, unit: None, short: Some("Points") }, Shown::Figure(TRAITS.key), Shown::Figure(COOLDOWN.key)], ..LOOK };
const NO_POLICY: &str = "None";

fn none_set(state: &State) -> bool {
    let t = &state.table;
    t.column(POLICY.key).is_some_and(|c| t.len() > 0 && (0..t.len()).all(|row| matches!(t.cell(row, c), widget_data::model::Cell::Text(widget_data::TextValue::Known(text)) if text.as_str() == NO_POLICY)))
}

fn organisations_table(options: &Options, state: &State, _: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    let tag = options.country(COUNTRY.name).ok_or_else(views::common::choose_country)?;
    let filtered = filter_country_rows(state, tag)?;
    let look = if none_set(&filtered) { &UNSET } else { &LOOK };
    linked(look, &LINK, options, &filtered, &Population::default(), beside, hour)
}

pub static DEFAULT: View = View {
    kind: "industrial-organisations",
    view: "default",
    title: "Industrial Organisations",
    label: "Table",
    family: Family::Table,
    reads: READS,
    options: OPTIONS,
    choose: Some(Choose { option: COUNTRY.name, prompt: CHOOSE }),
    program: Program::Stamped(views::Stamped::Table(organisations_table)),
};
