use dataset::{Instance, State};
use views::{Base, Slice};
use widget_data::model::Cell;
use widget_data::{TextValue, Value};

use crate::live::{Answer, Refusal, WindowAnswer};

pub const NOT_GIVEN: &str = "is not given by this recording format yet";

pub fn not_read_yet(text: &str) -> Option<&'static str> {
    let why = recording_facts::definitions::NO_DEFINITIONS;
    text.contains(why).then_some(why)
}

pub fn cell_reason(cell: &Cell) -> Option<&str> {
    match cell {
        Cell::Value(Value::Partial { reason, .. } | Value::NotRecorded(reason) | Value::NotApplicable(reason) | Value::Pending(reason))
        | Cell::Text(TextValue::Partial { reason, .. } | TextValue::NotRecorded(reason) | TextValue::NotApplicable(reason) | TextValue::Pending(reason)) => Some(reason.as_str()),
        _ => None,
    }
}

fn in_cells<'c>(cells: impl IntoIterator<Item = &'c Cell>) -> Option<&'static str> {
    cells.into_iter().find_map(|cell| cell_reason(cell).and_then(not_read_yet))
}

pub fn in_state(state: &State) -> Option<&'static str> {
    let population = &state.population;
    let mut notes = state.missing.as_deref().into_iter().chain(population.refused.iter().chain(&population.breakdown).map(|reason| reason.as_str()));
    notes.find_map(not_read_yet).or_else(|| state.table.rows().iter().find_map(|row| in_cells(&row.cells)))
}

pub fn in_slice(slice: &Slice) -> Option<&'static str> {
    match &slice.window.base {
        Base::Log(page) => page.rows.iter().find_map(|row| {
            let occurrence = &row.occurrence;
            in_cells(&occurrence.cells).or_else(|| occurrence.children.iter().find_map(|child| in_cells(&child.cells)))
        }),
        Base::Series(_) | Base::History { .. } => None,
    }
}

pub fn not_given(instance: &Instance, why: &str) -> String {
    format!("{instance} {NOT_GIVEN}: {why}")
}

fn refused(instance: &Instance, why: &str) -> Refusal {
    Refusal::Refused { name: NOT_GIVEN, detail: not_given(instance, why).into() }
}

pub fn table(instance: &Instance, answer: Result<Answer, Refusal>) -> Result<Answer, Refusal> {
    match answer {
        Ok(answer) => match in_state(&answer.state) {
            Some(why) => Err(refused(instance, why)),
            None => Ok(answer),
        },
        refusal => refusal,
    }
}

pub fn gapped(instance: &Instance, state: Option<std::sync::Arc<State>>) -> Result<Option<std::sync::Arc<State>>, Refusal> {
    match state.as_deref().and_then(in_state) {
        Some(why) => Err(refused(instance, why)),
        None => Ok(state),
    }
}

pub fn window(instance: &Instance, answer: Result<WindowAnswer, Refusal>) -> Result<WindowAnswer, Refusal> {
    match answer {
        Ok(answer) => match in_slice(&answer.slice) {
            Some(why) => Err(refused(instance, why)),
            None => Ok(answer),
        },
        refusal => refusal,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use dataset::State;
    use dataset::live::{At, LineId, Revision, Standing};
    use widget_data::model::{Cell, Column, RowKey, Table};
    use widget_data::{Reason, TextValue, Value};

    use super::{NOT_GIVEN, table};
    use crate::live::{Answer, Refusal};

    fn answer(name: Cell) -> Result<Answer, Refusal> {
        let mut grid = Table::new(vec![Column::new("name", "Name"), Column::new("value", "Value")]);
        grid.push(RowKey::from("ZQA#1"), vec![name, Cell::Value(Value::Zero)]).unwrap();
        let at = At { revision: Revision { number: 0, length: 0, root: [0; 16] }, line: LineId(0), hour: 0 };
        Ok(Answer { at, generation: 0, standing: Standing::Complete, sampled: None, frontier: None, state: Arc::new(State::new(grid)) })
    }

    #[test]
    fn a_reading_holding_a_fact_this_format_does_not_give_is_refused_by_name_as_the_data_command_refuses_it() {
        let instance = dataset::holders::HOLDERS.instance(dataset::holders::HOLDERS.defaults());
        let unread = TextValue::NotRecorded(Reason::new(recording_facts::definitions::NO_DEFINITIONS).unwrap());
        let refused = table(&instance, answer(Cell::Text(unread)));
        let want = format!("{instance} is not given by this recording format yet: {}", recording_facts::definitions::NO_DEFINITIONS);
        assert!(matches!(&refused, Err(Refusal::Refused { name: NOT_GIVEN, detail }) if **detail == *want), "{refused:?}");
        let honest = TextValue::NotRecorded(Reason::new("No item token was recorded for this spending item").unwrap());
        assert!(table(&instance, answer(Cell::Text(honest))).is_ok(), "a reading whose missing facts are named as not recorded is drawn");
        let unresolved = dataset::art::equipment(dataset::art::EquipmentIcon::Unresolved(recording_facts::definitions::NO_DEFINITIONS), "Equipment");
        let drawn = table(&instance, answer(Cell::Art(unresolved)));
        assert!(drawn.is_ok_and(|drawn| drawn.state.table.rows().len() == 1), "art that cannot be resolved stands in as the named placeholder and never refuses the reading's rows");
    }
}
