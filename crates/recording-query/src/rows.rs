use std::io;
use std::sync::Arc;

use rayon::prelude::*;
use replay_columnar::store::Value;
use replay_frame::frame::{DecodedFrame, Metrics, OperandStatus, Rowset, SharedView, TableView, Tables, not_selected};
use crate::columns::{Unsayable, check_table_field, rows_of_fields, value_field};
use replay_frame::rows::{Field as RowField, TableSchema};

use crate::batch::{Ctx, Needs, Placed, has_values, plane};
use crate::plane::{MISSING, Plane, UNRECORDED, VALUE, Width, width};
use crate::{At, Field, Kind, Refusal, RunId, Standing, TableId};

#[derive(Clone, Debug)]
pub struct HourRows {
    frame: DecodedFrame,
    failed: [bool; replay_frame::rows::TABLE_COUNT],
}

impl HourRows {
    pub fn frame(&self) -> &DecodedFrame {
        &self.frame
    }

    pub fn into_frame(self) -> DecodedFrame {
        self.frame
    }

    pub fn failure(&self, table: replay_frame::rows::TableId) -> Option<&str> {
        match &*self.frame.tables[table.index()] {
            TableView::Unavailable { reason } if self.failed[table.index()] => Some(reason),
            _ => None,
        }
    }
}

impl Tables for HourRows {
    fn of_branch(&self) -> replay_frame::BranchId {
        Tables::of_branch(&self.frame)
    }

    fn at_hour(&self) -> replay_frame::Hour {
        Tables::at_hour(&self.frame)
    }

    fn metrics(&self) -> &Metrics {
        Tables::metrics(&self.frame)
    }

    fn table_status(&self, table: replay_frame::rows::TableId) -> OperandStatus<'_> {
        Tables::table_status(&self.frame, table)
    }

    fn table_sampled_at(&self, table: replay_frame::rows::TableId) -> Option<replay_frame::Hour> {
        Tables::table_sampled_at(&self.frame, table)
    }

    fn rows<T: TableSchema>(&self, mask: u64) -> Option<Rowset<'_, T::Row>> {
        Tables::rows::<T>(&self.frame, mask)
    }

    fn complete_rows<T: TableSchema>(&self, mask: u64) -> io::Result<Rowset<'_, T::Row>> {
        Tables::complete_rows::<T>(&self.frame, mask)
    }
}

pub(crate) struct Planned {
    table: TableId,
    recorded: replay_frame::rows::TableId,
    mask: u64,
    standing: Result<Standing, String>,
    capture: replay_data::scope::CaptureMode,
    alive: Option<usize>,
    columns: Vec<Option<usize>>,
    read: Option<usize>,
    log: bool,
}

fn unavailable(table: TableId, recorded: replay_frame::rows::TableId, mask: u64, reason: String) -> Planned {
    Planned { table, recorded, mask, standing: Err(reason), capture: replay_data::scope::CaptureMode::Full, alive: None, columns: Vec::new(), read: None, log: false }
}

pub(crate) fn plan(ctx: &Ctx<'_>, needs: &mut Needs, placed: &Placed, tables: &[(TableId, u64)]) -> Result<Vec<Planned>, Refusal> {
    let run = placed.stretch.run;
    let hour = placed.hour;
    let mut planned = Vec::with_capacity(tables.len());
    for &(table, mask) in tables {
        let recorded = table.recorded().ok_or_else(|| Refusal::refused("not a recorded table", format!("{table:?} has no rows of the game's tables")))?;
        let info = match ctx.table_if_held(run, table) {
            Ok(Some((_, info))) => info,
            Ok(None) => {
                planned.push(unavailable(table, recorded, mask, format!("{recorded:?} {}", replay_data::scope::NOT_IN_SESSION)));
                continue;
            }
            Err(Refusal::Refused { name, detail }) => {
                planned.push(unavailable(table, recorded, mask, format!("{name}: {detail}")));
                continue;
            }
            Err(refusal) => return Err(refusal),
        };
        let standing = info.standing_at(hour);
        if !has_values(&standing) || info.log {
            planned.push(Planned { table, recorded, mask, standing: Ok(standing), capture: info.capture, alive: None, columns: Vec::new(), read: None, log: info.log });
            continue;
        }
        let alive = Some(needs.need(run, info, Field::Alive, hour)?);
        let columns = (0..info.kinds.len() as u16)
            .map(|column| {
                let want = mask == u64::MAX || (column < 64 && (mask & (1u64 << column)) != 0);
                if want { needs.need(run, info, Field::Value(column), hour).map(Some) } else { Ok(None) }
            })
            .collect::<Result<Vec<_>, _>>()?;
        let read = match standing {
            Standing::Truncated { .. } if info.truncatable => Some(needs.need(run, info, Field::Read, hour)?),
            _ => None,
        };
        planned.push(Planned { table, recorded, mask, standing: Ok(standing), capture: info.capture, alive, columns, read, log: false });
    }
    Ok(planned)
}

fn field<'a>(table: replay_frame::rows::TableId, column: usize, planes: &'a [Option<Arc<Plane>>], ordinal: usize, format: u16) -> io::Result<RowField<'a>> {
    let Some(Some(plane)) = planes.get(column) else { return Ok(RowField::NotRecorded) };
    let kind: Kind = plane.kind;
    let value = match plane.state(ordinal) {
        VALUE => match width(kind) {
            Width::Var => match kind {
                Kind::Bytes => Value::Text(0),
                _ => Value::List(plane.bytes_at(ordinal)),
            },
            _ => Value::Number(plane.word(ordinal)),
        },
        MISSING => Value::Missing,
        UNRECORDED => Value::Unrecorded,
        _ => Value::Unrecorded,
    };
    let bytes = plane.bytes_at(ordinal);
    value_field(kind, value, |_| Some(bytes), format).map(|read| check_table_field(table, column, read))
}

fn view(planned: &Planned, keys: &crate::cache::KeyMap, alive: &Plane, columns: &[Option<Arc<Plane>>], read: Option<&Plane>, standing: &Standing) -> io::Result<TableView> {
    let mut keyed: Vec<(u128, u32)> = Vec::with_capacity(alive.len());
    let mut sorted = true;
    let mut prev_key = 0u128;
    for ordinal in 0..alive.len() {
        if alive.state(ordinal) != VALUE {
            continue;
        }
        if let Some(read) = read
            && (read.state(ordinal) != VALUE || read.word(ordinal) == 0)
        {
            continue;
        }
        if let Some(key) = keys.key(ordinal) {
            if !keyed.is_empty() && key < prev_key {
                sorted = false;
            }
            prev_key = key;
            keyed.push((key, ordinal as u32));
        }
    }
    if !sorted {
        keyed.sort_unstable();
    }
    let format = replay_data::FORMAT_VERSION;
    let keys: Vec<u128> = keyed.iter().map(|&(key, _)| key).collect();
    let table = planned.recorded;
    let rows = rows_of_fields(table, &keys, planned.mask & table.full_mask(), &mut |at, column| field(table, column, columns, keyed[at].1 as usize, format))?;
    Ok(match standing {
        Standing::Truncated { missing } => TableView::Truncated { rows, missing: *missing },
        _ => TableView::Complete(rows),
    })
}

pub(crate) struct Made {
    view: TableView,
    failed: bool,
}

impl From<TableView> for Made {
    fn from(view: TableView) -> Self {
        Self { view, failed: false }
    }
}

impl From<io::Error> for Made {
    fn from(error: io::Error) -> Self {
        Self { view: TableView::Unavailable { reason: error.to_string() }, failed: Unsayable::of(&error).is_none() }
    }
}

fn table_view(
    ctx: &Ctx<'_>,
    at: &At,
    run: RunId,
    planned: &Planned,
    planes: &[Result<Arc<Plane>, Refusal>],
    since: Option<crate::Hour>,
) -> Result<Option<Made>, Refusal> {
    Ok(Some(match &planned.standing {
        Err(reason) => TableView::Unavailable { reason: reason.clone() }.into(),
        Ok(Standing::Unavailable(reason) | Standing::Withheld(reason)) => TableView::Unavailable { reason: reason.to_string() }.into(),
        Ok(Standing::NotRecorded(_)) => TableView::NotRecorded { mode: planned.capture }.into(),
        Ok(standing) if planned.log => {
            let (_, info) = ctx.table(run, planned.table)?;
            crate::logs::view(ctx, at, planned.table, planned.recorded, &info.kinds, standing)?
        }
        Ok(standing) => {
            let alive = plane(planes, planned.alive)?.ok_or(Refusal::Late)?;
            let columns: Vec<Option<Arc<Plane>>> = planned
                .columns
                .iter()
                .map(|&opt| match opt {
                    Some(at) => plane(planes, Some(at))?.ok_or(Refusal::Late).map(Some),
                    None => Ok(None),
                })
                .collect::<Result<Vec<_>, _>>()?;
            let read = plane(planes, planned.read)?;
            if let Some(prev) = since
                && ctx.table(run, planned.table).ok().is_some_and(|(_, info)| info.standing_at(prev) == *standing)
                && alive.touched_since(prev).is_some_and(<[u32]>::is_empty)
                && columns.iter().flatten().all(|column| column.touched_since(prev).is_some_and(<[u32]>::is_empty))
                && read.as_ref().is_none_or(|plane| plane.touched_since(prev).is_some_and(<[u32]>::is_empty))
            {
                return Ok(None);
            }
            let keys = ctx.keys(run, planned.table)?;
            view(planned, &keys, &alive, &columns, read.as_deref(), standing).map_or_else(Made::from, Made::from)
        }
    }))
}

pub(crate) fn answer(
    ctx: &Ctx<'_>,
    at: &At,
    placed: &Placed,
    tables: Vec<Planned>,
    planes: &[Result<Arc<Plane>, Refusal>],
    since: Option<crate::Hour>,
) -> Result<HourRows, Refusal> {
    let run = placed.stretch.run;
    let same_run_since = since.filter(|&prev| {
        prev <= at.hour && ctx.place(&At { hour: prev, ..*at }).ok().is_some_and(|before| before.stretch.run == run)
    });
    let mut views: [SharedView; replay_frame::rows::TABLE_COUNT] = std::array::from_fn(|_| not_selected());
    let mut failures = [false; replay_frame::rows::TABLE_COUNT];
    let build_one = |planned: &Planned| -> Result<(usize, Option<(SharedView, bool)>), Refusal> {
        let Made { view, failed } = match table_view(ctx, at, run, planned, planes, same_run_since) {
            Ok(Some(made)) => made,
            Ok(None) => return Ok((planned.recorded.index(), None)),
            Err(Refusal::Refused { name, detail }) => Made { view: TableView::Unavailable { reason: format!("{name}: {detail}") }, failed: true },
            Err(refusal) => return Err(refusal),
        };
        let complete = matches!(view, TableView::Complete(_));
        let mut shared = SharedView::from(view);
        if complete {
            let sampled = ctx.table(run, planned.table).ok().and_then(|(_, info)| crate::reads::last_read(ctx, run, info, at.hour, placed.readings_from()));
            shared = shared.with_sampled_at(sampled);
        }
        Ok((planned.recorded.index(), Some((shared, failed))))
    };
    let built: Vec<Result<(usize, Option<(SharedView, bool)>), Refusal>> = if ctx.inner.threads.spread(tables.len(), 6) {
        ctx.inner.threads.run(|| {
            tables
                .par_iter()
                .with_max_len(1)
                .map(build_one)
                .collect()
        })
    } else {
        tables.iter().map(build_one).collect()
    };
    for item in built {
        let (index, made) = item?;
        if let Some((shared, failed)) = made {
            views[index] = shared;
            failures[index] = failed;
        }
    }
    Ok(HourRows { frame: DecodedFrame { branch: placed.line.branch, hour: at.hour, tables: views, metrics: Metrics::default() }, failed: failures })
}
