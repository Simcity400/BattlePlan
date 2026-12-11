use dataset::State;
use views::table::{Shown, TableLook, table};
use views::{Beside, Family, Options, Population, Program, Read, View};
use widget_data::model::Valid;
use widget_models::table::TableModel;

use crate::clock::{CLOCK, COVERAGE, PAUSED, PAUSES, PLAYING, RECORDED, SPEED_CHANGES};

const READS: &[Read] = &[Read { dataset: &CLOCK, params: &[] }];

const LOOK: TableLook = TableLook {
    who: "Stretch",
    countries: false,
    shown: &[
        Shown::Figure(RECORDED.key),
        Shown::Figure(PLAYING.key),
        Shown::Figure(PAUSED.key),
        Shown::Figure(PAUSES.key),
        Shown::Figure(SPEED_CHANGES.key),
        Shown::Text(COVERAGE.key),
    ],
    sort: None,
    ranked: false,
    absent: "No campaign clock figure was recorded for this stretch.",
    missing: "The dataset holds no campaign clock",
    empty: "No Player Clock Entries",
    hints: &[],
    noun: Some(("Stretch", "Stretches")),
    words: &[],
    why: None,
};

fn campaign_clock(options: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    if let Some(why) = &state.missing {
        return Err(views::not_recorded(why));
    }
    table(&LOOK, options, state, population, beside, hour)
}

pub static DEFAULT: View = View {
    kind: "campaign-clock",
    view: "default",
    title: "Campaign Clock",
    group: "Overview",
    label: "Table",
    family: Family::Table,
    reads: READS,
    options: &[],
    choose: None,
    program: Program::Stamped(views::Stamped::Table(campaign_clock)),
};
