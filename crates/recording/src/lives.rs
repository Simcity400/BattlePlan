use std::ops::RangeInclusive;

use crate::batch::Ctx;
use crate::plane::VALUE;
use crate::scan::standing_segments_by;
use crate::source::{RunInfo, TableInfo};
use crate::{ColumnId, Field, Hour, Lifetimes, Line, Lived, Refusal, Standing, Stretch, TableId};

fn complete(standing: &Standing) -> bool {
    matches!(standing, Standing::Complete)
}

#[derive(Default)]
struct Open {
    since: Vec<Option<Hour>>,
    spans: Vec<Vec<(Hour, Hour)>>,
}

impl Open {
    fn set(&mut self, ordinal: usize, alive: bool, hour: Hour) {
        if ordinal >= self.since.len() {
            if !alive {
                return;
            }
            self.since.resize(ordinal + 1, None);
            self.spans.resize_with(ordinal + 1, Vec::new);
        }
        match (self.since[ordinal], alive) {
            (None, true) => self.since[ordinal] = Some(hour),
            (Some(from), false) => {
                self.since[ordinal] = None;
                self.close(ordinal, from, hour - 1);
            }
            _ => {}
        }
    }

    fn close(&mut self, ordinal: usize, from: Hour, to: Hour) {
        if from > to {
            return;
        }
        let spans = &mut self.spans[ordinal];
        match spans.last_mut() {
            Some((_, last)) if i64::from(*last) + 1 >= i64::from(from) => *last = (*last).max(to),
            _ => spans.push((from, to)),
        }
    }

    fn end(&mut self, last: Hour) {
        for ordinal in 0..self.since.len() {
            if let Some(from) = self.since[ordinal].take() {
                self.close(ordinal, from, last);
            }
        }
    }
}

fn walk(ctx: &Ctx<'_>, run: &RunInfo, info: &TableInfo, column: ColumnId, start: Hour, end: Hour, open: &mut Open) -> Result<(), Refusal> {
    let (mut entry, mut epoch) = ctx.epoch_at(run, info, column, start)?;
    let through = epoch.changes.through(start);
    let mut alive: Vec<bool> = epoch.snapshot.states.iter().map(|&state| state == VALUE).collect();
    for change in 0..through {
        let ordinal = epoch.changes.ordinals[change] as usize;
        if ordinal >= alive.len() {
            alive.resize(ordinal + 1, false);
        }
        alive[ordinal] = epoch.changes.states[change] == VALUE;
    }
    for (ordinal, &now) in alive.iter().enumerate() {
        open.set(ordinal, now, start);
    }
    let mut from = through;
    loop {
        for change in from..epoch.changes.len() {
            let hour = epoch.changes.hours[change];
            if hour > end {
                break;
            }
            open.set(epoch.changes.ordinals[change] as usize, epoch.changes.states[change] == VALUE, hour);
        }
        if epoch.last >= end || entry.last >= run.last {
            break;
        }
        entry = ctx.entry(run, info, column, entry.last + 1)?;
        epoch = ctx.epoch(run.id, column, &entry)?;
        from = 0;
        if epoch.first > end {
            break;
        }
        let states = &epoch.snapshot.states;
        for ordinal in 0..states.len().max(open.since.len()) {
            open.set(ordinal, states.get(ordinal) == Some(&VALUE), epoch.first);
        }
    }
    open.end(end);
    Ok(())
}

pub(crate) fn lifetimes(ctx: &Ctx<'_>, line: &Line, table: TableId, hours: RangeInclusive<Hour>) -> Result<Lifetimes, Refusal> {
    let resolved = ctx.line(line)?;
    let (low, high) = (*hours.start(), *hours.end());
    let mut stretches = Vec::new();
    for stretch in resolved.line.stretches.iter() {
        let (first, last) = (stretch.first.max(low), stretch.last.min(high));
        if first > last {
            continue;
        }
        let clipped = Stretch { run: stretch.run, first, last };
        let Some((run, info)) = ctx.table_if_held(stretch.run, table)? else {
            stretches.push(Lived { stretch: clipped, unknown: vec![(first, last)], keys: Vec::new() });
            continue;
        };
        let column = ColumnId { table, field: Field::Alive };
        let mut open = Open::default();
        let mut unknown = Vec::new();
        for (start, end, known) in standing_segments_by(info, first, last, complete) {
            if known {
                walk(ctx, run, info, column, start, end, &mut open)?;
            } else {
                unknown.push((start, end));
            }
        }
        let map = ctx.keys(stretch.run, table)?;
        let keys = open.spans.into_iter().enumerate().filter(|(_, spans)| !spans.is_empty()).filter_map(|(ordinal, spans)| Some((map.key(ordinal)?, spans))).collect();
        stretches.push(Lived { stretch: clipped, unknown, keys });
    }
    Ok(Lifetimes { table, stretches })
}
