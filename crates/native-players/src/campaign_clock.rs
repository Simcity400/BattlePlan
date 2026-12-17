use dataset::State;
use dataset::rows::reason;
use views::{Beside, Family, Options, Population, Program, Read, View};
use widget_data::model::Valid;
use widget_data::Value;
use widget_models::card::{CardBuilder, CardModel};

use crate::clock::{CLOCK, PAUSED, PAUSES, PLAYING, RECORDED};

const READS: &[Read] = &[Read { dataset: &CLOCK, params: &[] }];
const FIGURES: [&dataset::ColumnSpec; 4] = [&RECORDED, &PLAYING, &PAUSED, &PAUSES];
const ABSENT: &str = "No campaign clock figure was recorded in this history.";
const MISSING: &str = "The dataset holds no campaign clock";
const EMPTY: &str = "No Player Clock Entries";

fn campaign_clock(_: &Options, state: &State, _: &Population, _: &Beside<'_>, hour: i32) -> Result<Valid<CardModel>, views::Blocked> {
    if let Some(why) = &state.missing {
        return Err(views::not_recorded(why));
    }
    let t = &state.table;
    let mut b = CardBuilder::new(hour, RECORDED.label, widget_data::Format::ClockSeconds);
    let Some(row) = t.len().checked_sub(1) else {
        b.empty(EMPTY);
        return b.build().map_err(views::not_built);
    };
    for spec in FIGURES {
        let at = t.column(spec.key).ok_or(MISSING).map_err(views::not_recorded)?;
        let value = t.cell(row, at).value().cloned().unwrap_or_else(|| Value::NotRecorded(reason(ABSENT)));
        b.hero(spec.key, spec.label, t.columns()[at].format.clone(), value);
    }
    b.build().map_err(views::not_built)
}

pub static DEFAULT: View = View {
    kind: "campaign-clock",
    view: "default",
    title: "Campaign Clock",
    group: "Overview",
    label: "Figures",
    family: Family::Card,
    reads: READS,
    options: &[],
    choose: None,
    program: Program::Stamped(views::Stamped::Card(campaign_clock)),
};
