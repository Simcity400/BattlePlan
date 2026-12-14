use dataset::State;
use dataset::rows::{label, reason};
use views::series::Labels;
use views::{Beside, Family, Options, Population, Program, Read, View};
use widget_data::model::{Cell, Valid};
use widget_data::{Format, TextValue, Value};
use widget_models::table::{TableBuilder, TableModel, Who};

use crate::clock_log::{CHANGE, CLOCK_CHANGES, DATE, PLAYER, SLOT, SPEED_UNRECORDED, TIME};

pub const EMPTY: &str = "No Pause & Speed Changes In The Last Seven Days";
pub const NO_PAUSES: &str = "No Pauses In The Last Seven Days";
pub const EMPTY_DETAIL: &str = "This table lists the seven game days up to the hour shown. The Campaign Clock counts every pause and speed change since the stretch began.";
const NOT_STORED: &str = "Not recorded";

const READS: &[Read] = &[Read { dataset: &CLOCK_CHANGES, params: &[] }, views::series::HOLDERS];

fn text(cell: &Cell) -> TextValue {
    match cell {
        Cell::Text(text) => text.clone(),
        _ => TextValue::NotRecorded(label(NOT_STORED)),
    }
}

fn value(cell: &Cell) -> Value {
    cell.value().cloned().unwrap_or_else(|| Value::NotRecorded(label(NOT_STORED)))
}

fn country(labels: &Labels, cell: &Cell, hour: i32) -> Who {
    let held = value(cell);
    match held.measured().and_then(|slot| u64::try_from(slot.trunc()).ok()) {
        Some(slot) => {
            let (name, _, art) = labels.who_at(slot, hour);
            let who = Who::new(name);
            match art {
                Some(art) => who.art(art),
                None => who,
            }
        }
        None => Who::new(match held {
            Value::NotApplicable(why) => TextValue::NotApplicable(why),
            Value::NotRecorded(why) => TextValue::NotRecorded(why),
            _ => TextValue::NotRecorded(label(NOT_STORED)),
        }),
    }
}

pub fn clock_table(_: &Options, state: &State, population: &Population, beside: &Beside<'_>, hour: i32) -> Result<Valid<TableModel>, views::Blocked> {
    if let Some(why) = &state.missing {
        return Err(views::not_recorded(why));
    }
    let table = &state.table;
    let at = |key: &str| table.column(key).ok_or_else(|| format!("the pause and speed changes hold no {key} column"));
    let (date_at, time_at, change_at, player_at, slot_at) = (at(DATE.key).map_err(views::not_recorded)?, at(TIME.key).map_err(views::not_recorded)?, at(CHANGE.key).map_err(views::not_recorded)?, at(PLAYER.key).map_err(views::not_recorded)?, at(SLOT.key).map_err(views::not_recorded)?);
    let labels = Labels::of(beside);
    let mut t = TableBuilder::new(hour);
    let date = t.date(DATE.key, DATE.label).id();
    let time = t.figure(TIME.key, TIME.label, Format::ClockSeconds).id();
    let change = t.text(CHANGE.key, CHANGE.label).id();
    let player = t.text(PLAYER.key, PLAYER.label).id();
    let nation = t.who(SLOT.key, SLOT.label).id();
    t.title(CLOCK_CHANGES.title);
    if let Some(why) = &population.refused {
        t.warn(why.as_str());
    }
    for (row, stored) in table.rows().iter().enumerate() {
        let born = value(table.cell(row, date_at)).measured().and_then(|at| i32::try_from(at.trunc()).ok()).unwrap_or(hour);
        t.row(stored.key.as_str())
            .hour(born)
            .at(date, born)
            .value(time, value(table.cell(row, time_at)))
            .text(change, text(table.cell(row, change_at)))
            .text(player, text(table.cell(row, player_at)))
            .who(nation, country(&labels, table.cell(row, slot_at), born));
    }
    t.noun("Change", "Changes");
    if table.is_empty() {
        match population.refused.as_ref().map(|why| why.as_str()) {
            None => t.empty(EMPTY, Some(EMPTY_DETAIL)),
            Some(why) if why.starts_with(SPEED_UNRECORDED) => t.empty(NO_PAUSES, Some(why)),
            Some(why) => {
                let seen = Value::partial(widget_data::Fixed::ZERO, reason(why), widget_data::Bound::AtLeast);
                let said = widget_data::body::nothing(EMPTY, [&seen]);
                t.empty(said.label(), said.why())
            }
        };
    }
    t.build().map_err(views::not_built)
}

pub static DEFAULT: View = View {
    kind: "clock-changes",
    view: "default",
    title: "Pauses & Speed",
    group: "Overview",
    label: "Table",
    family: Family::Table,
    reads: READS,
    options: &[],
    choose: None,
    program: Program::Stamped(views::Stamped::Table(clock_table)),
};
