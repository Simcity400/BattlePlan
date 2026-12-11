use std::sync::Arc;
use std::time::Instant;

use recording::{At, Cell, ColumnId, Field, FormId, Generation, Keys, Line, Reader, Standing, TableId};
use replay_data::{BranchId, Hour};
use viewer_engagements::engagement_history::History;
use viewer_engagements::form::{self, AtHour};

use super::at_hour::Unread;

pub struct EngagedForm {
    history: Arc<History>,
    form: FormId,
}

impl EngagedForm {
    pub fn of(reader: &Reader) -> Option<Self> {
        let form = reader.form(form::NAME, form::VERSION).current()?;
        Some(Self { history: Arc::new(History::recorded()), form })
    }

    pub fn history(&self) -> &Arc<History> {
        &self.history
    }

    pub fn fill(&self, reader: &Reader, line: &Line, branch: BranchId, hour: Hour, generation: &Generation, deadline: Option<Instant>) -> Result<(), Unread> {
        let at = At { revision: reader.revision(), line: line.id, hour };
        let table = TableId::Form(self.form);
        let mut batch = reader.batch(generation);
        batch.follow(recording::Follow::Own);
        let alive = batch.alive(&at, table, Keys::All);
        let values = batch.column(&at, ColumnId { table, field: Field::Value(form::VALUE) }, Keys::All);
        let mut answers = batch.run(deadline);
        let (alive, values) = (answers.take(alive), answers.take(values));
        if [alive.as_ref().err(), values.as_ref().err()].into_iter().flatten().any(|refusal| refusal.is_reading_withheld()) {
            return Err(Unread::NotReady);
        }
        let read = match (alive, values) {
            (Ok(alive), Ok(values)) if matches!(alive.standing, Standing::Complete) && matches!(values.standing, Standing::Complete) => {
                let mut rows = Vec::new();
                let mut whole = true;
                for (key, _) in alive.keys.iter() {
                    match values.values.get(key) {
                        Cell::Value(scalar) => match scalar.number().and_then(|number| i64::try_from(number).ok()) {
                            Some(number) => rows.push((key, number)),
                            None => whole = false,
                        },
                        Cell::Missing(_) | Cell::Unrecorded | Cell::Absent => whole = false,
                    }
                }
                whole.then(|| AtHour::read(rows).ok()).flatten()
            }
            _ => None,
        };
        self.history.show_recorded(branch, hour, read.as_ref());
        Ok(())
    }
}
