use std::collections::BTreeSet;
use std::ops::RangeInclusive;
use std::sync::Arc;

use rayon::prelude::*;

use crate::batch::{Ctx, EntryRef, Placed, Scope, filter, has_values};
use crate::plane::{Plane, VALUE};
use crate::reader::unreadable;
use crate::source::{Chunks, Epoch, RunInfo, TableInfo};
use crate::{At, Cell, CellsAt, Changed, ColumnId, Field, History, Hour, Key, Line, Moves, Point, Refusal, Standing, StandingRun, Standings, Stood, TableId, Upcoming, Why};

fn ordered(from: Hour, to: Hour) -> (Hour, Hour, bool) {
    if to < from { (to, from, true) } else { (from, to, false) }
}

pub fn changed(ctx: &Ctx<'_>, from: &At, to: &At, columns: &[ColumnId]) -> Result<Changed, Refusal> {
    if from.revision != to.revision {
        return Ok(Changed::Whole(Why::Revision));
    }
    if from.line != to.line {
        return Ok(Changed::Whole(Why::Line));
    }
    let placed = match ctx.place(to) {
        Ok(placed) => placed,
        Err(Refusal::Gap(_)) => return Ok(Changed::Whole(Why::Gap)),
        Err(other) => return Err(other),
    };
    let before = match ctx.place(from) {
        Ok(before) => before,
        Err(Refusal::Gap(_)) => return Ok(Changed::Whole(Why::Gap)),
        Err(other) => return Err(other),
    };
    if before.index != placed.index {
        return Ok(Changed::Whole(Why::Stretch));
    }
    let (low, high, backward) = ordered(from.hour, to.hour);
    let run = placed.stretch.run;
    let held = ctx.run(run)?;
    let mut tables: Vec<crate::TableId> = columns.iter().map(|column| column.table).collect();
    tables.sort_unstable();
    tables.dedup();
    let mut born = BTreeSet::new();
    let mut died = BTreeSet::new();
    let mut revived = BTreeSet::new();
    let mut infos: Vec<&TableInfo> = Vec::with_capacity(tables.len());
    for &table in &tables {
        let (_, info) = ctx.table(run, table)?;
        if info.standing_changes(low, high) {
            return Ok(Changed::Whole(Why::Standing));
        }
        infos.push(info);
    }
    let mut cells = Vec::with_capacity(columns.len());
    for &column in columns {
        let info = infos[tables.binary_search(&column.table).unwrap_or(0)];
        if !has_values(&info.standing_at(high)) {
            cells.push((column, Vec::new()));
            continue;
        }
        let Some(slice) = slice(ctx, held, info, column, low, high)? else { return Ok(Changed::Whole(Why::Far)) };
        let keys = ctx.keys(run, column.table)?;
        let mut ordinals: Vec<u32> = slice.0.changes.ordinals[slice.1.clone()].to_vec();
        ordinals.sort_unstable();
        ordinals.dedup();
        let mut changed: Vec<Key> = ordinals.iter().filter_map(|&ordinal| keys.key(ordinal as usize)).collect();
        changed.sort_unstable();
        cells.push((column, changed));
    }
    for (&table, info) in tables.iter().zip(&infos) {
        if !has_values(&info.standing_at(high)) {
            continue;
        }
        let column = ColumnId { table, field: Field::Alive };
        let Some((epoch, range)) = slice(ctx, held, info, column, low, high)? else { return Ok(Changed::Whole(Why::Far)) };
        let keys = ctx.keys(run, table)?;
        let mut first: std::collections::HashMap<u32, (u8, u8, u32)> = std::collections::HashMap::new();
        for at in range {
            let ordinal = epoch.changes.ordinals[at];
            let state = epoch.changes.states[at];
            first.entry(ordinal).and_modify(|held| {
                held.1 = state;
                held.2 += 1;
            }).or_insert((state, state, 1));
        }
        for (ordinal, (opening, closing, _)) in first {
            let Some(key) = keys.key(ordinal as usize) else { continue };
            let alive_low = opening != VALUE;
            let alive_high = closing == VALUE;
            match (alive_low, alive_high) {
                (false, true) => {
                    if backward { died.insert(key) } else { born.insert(key) };
                }
                (true, false) => {
                    if backward { born.insert(key) } else { died.insert(key) };
                }
                (true, true) => {
                    revived.insert(key);
                }
                (false, false) => {}
            }
        }
    }
    Ok(Changed::Keys { born: born.into_iter().collect(), died: died.into_iter().collect(), revived: revived.into_iter().collect(), cells })
}

#[derive(Clone, Debug)]
pub struct TableMaskChanges {
    branch: replay_frame::BranchId,
    changes: [Option<u64>; replay_frame::rows::TABLE_COUNT],
    sampled: [Option<crate::Sampled>; replay_frame::rows::TABLE_COUNT],
}

impl TableMaskChanges {
    fn all(branch: replay_frame::BranchId) -> Self {
        Self {
            branch,
            changes: [None; replay_frame::rows::TABLE_COUNT],
            sampled: [None; replay_frame::rows::TABLE_COUNT],
        }
    }

    pub fn branch(&self) -> replay_frame::BranchId {
        self.branch
    }

    pub fn changed_fields(&self, table: replay_frame::rows::TableId) -> Option<u64> {
        self.changes[table.index()]
    }

    pub fn sampled(&self, table: replay_frame::rows::TableId) -> Option<crate::Sampled> {
        self.sampled[table.index()]
    }
}

pub fn table_changes(ctx: &Ctx<'_>, from: &At, to: &At, watched: &[(TableId, u64)]) -> Result<TableMaskChanges, Refusal> {
    let placed = ctx.place(to)?;
    let branch = placed.line.branch;
    if from.revision != to.revision || from.line != to.line {
        return Ok(TableMaskChanges::all(branch));
    }
    let Ok(before) = ctx.place(from) else {
        return Ok(TableMaskChanges::all(branch));
    };
    if before.index != placed.index {
        return Ok(TableMaskChanges::all(branch));
    }
    let (low, high, _) = ordered(from.hour, to.hour);
    let run = placed.stretch.run;
    let mut out = TableMaskChanges::all(branch);
    for &(table, mask) in watched {
        let Some(recorded) = table.recorded() else { continue };
        let info = match ctx.table_if_held(run, table) {
            Ok(Some((held, info))) => (held, info),
            Ok(None) => {
                out.changes[recorded.index()] = Some(0);
                continue;
            }
            Err(Refusal::Refused { .. }) => continue,
            Err(other) => return Err(other),
        };
        let (held, info) = info;
        if info.standing_changes(low, high) || info.log {
            continue;
        }
        let standing = info.standing_at(high);
        if !has_values(&standing) {
            out.changes[recorded.index()] = Some(0);
            continue;
        }
        let alive = slice(ctx, held, info, ColumnId { table, field: Field::Alive }, low, high)?;
        if !matches!(alive, Some((_, ref range)) if range.is_empty()) {
            continue;
        }
        if matches!(standing, Standing::Truncated { .. }) && info.truncatable {
            let read = slice(ctx, held, info, ColumnId { table, field: Field::Read }, low, high)?;
            if !matches!(read, Some((_, ref range)) if range.is_empty()) {
                continue;
            }
        }
        let mut changed = 0_u64;
        let mut bits = mask;
        while bits != 0 {
            let col = bits.trailing_zeros() as usize;
            bits &= bits - 1;
            if col >= info.kinds.len() {
                continue;
            }
            let column = ColumnId { table, field: Field::Value(col as u16) };
            match slice(ctx, held, info, column, low, high)? {
                Some((_, range)) if range.is_empty() => {}
                _ => changed |= 1_u64 << col,
            }
        }
        out.changes[recorded.index()] = Some(changed);
        out.sampled[recorded.index()] = crate::reads::column_sampled(ctx, run, info, to.hour, placed.stretch.first);
    }
    Ok(out)
}

pub fn cells(ctx: &Ctx<'_>, at: &At, column: ColumnId, ordinals: &[u32]) -> Result<CellsAt, Refusal> {
    let placed = ctx.place(at)?;
    let run = placed.stretch.run;
    let (held, info) = ctx.table(run, column.table)?;
    let standing = info.standing_at(at.hour);
    if !has_values(&standing) {
        return Ok(CellsAt { at: *at, standing, cells: vec![Cell::Unrecorded; ordinals.len()] });
    }
    let entry = ctx.entry(held, info, column, at.hour)?;
    let mut wanted: Vec<u32> = ordinals.to_vec();
    wanted.sort_unstable();
    wanted.dedup();
    let (Some(&low), Some(&high)) = (wanted.first(), wanted.last()) else { return Ok(CellsAt { at: *at, standing, cells: Vec::new() }) };
    ctx.admit()?;
    let found = ctx.inner.source.cells(run, column, &entry, Chunks { first: low / crate::CHUNK, end: high / crate::CHUNK + 1 }, at.hour, &wanted).map_err(|error| Refusal::from(unreadable(&error)))?;
    let cells = ordinals.iter().map(|ordinal| wanted.binary_search(ordinal).map_or(Cell::Absent, |at| found[at].clone())).collect();
    Ok(CellsAt { at: *at, standing, cells })
}

pub fn moves(ctx: &Ctx<'_>, from: &At, to: &At, column: ColumnId) -> Result<Moves, Refusal> {
    if from.revision != to.revision {
        return Ok(Moves::Whole(Why::Revision));
    }
    if from.line != to.line {
        return Ok(Moves::Whole(Why::Line));
    }
    let placed = match ctx.place(to) {
        Ok(placed) => placed,
        Err(Refusal::Gap(_)) => return Ok(Moves::Whole(Why::Gap)),
        Err(other) => return Err(other),
    };
    let before = match ctx.place(from) {
        Ok(before) => before,
        Err(Refusal::Gap(_)) => return Ok(Moves::Whole(Why::Gap)),
        Err(other) => return Err(other),
    };
    if before.index != placed.index {
        return Ok(Moves::Whole(Why::Stretch));
    }
    let (low, high, _) = ordered(from.hour, to.hour);
    let run = placed.stretch.run;
    let (held, info) = ctx.table(run, column.table)?;
    if info.standing_changes(low, high) {
        return Ok(Moves::Whole(Why::Standing));
    }
    let mut set = Vec::new();
    if low == high || !has_values(&info.standing_at(high)) {
        return Ok(Moves::Set(set));
    }
    let kind = info.kind(column.field).ok_or_else(|| Refusal::refused(crate::NO_SUCH_COLUMN, format!("{} has no column {:?}", info.title, column.field)))?;
    let keys = ctx.keys(run, column.table)?;
    let mut entries: Vec<EntryRef> = Vec::new();
    let mut entry = ctx.entry(held, info, column, low)?;
    loop {
        let last = entry.last;
        entries.push(entry);
        if last >= high || last >= held.last {
            break;
        }
        entry = ctx.entry(held, info, column, last + 1)?;
        if entry.first > high {
            break;
        }
    }
    const EPOCH_WAVE: usize = 16;
    let first_epoch = ctx.epoch(run, column, &entries[0])?;
    let start = first_epoch.changes.through(low);
    if entries.len() == 1 && first_epoch.changes.hours.get(start).is_none_or(|&hour| hour > high) {
        return Ok(Moves::Set(set));
    }
    let mut now = Plane::new(kind);
    now.assign(&first_epoch.snapshot);
    now.apply(&first_epoch.changes, 0..start);
    let mut apply_epoch = |epoch: &Epoch, start_at: usize, is_first: bool| {
        if !is_first {
            for ordinal in 0..now.len().max(epoch.snapshot.len()) {
                let cell = epoch.snapshot.cell(ordinal);
                if cell != now.cell(ordinal)
                    && let Some(key) = keys.key(ordinal)
                {
                    set.push((epoch.first, key, cell.into_owned()));
                }
            }
            now.assign(&epoch.snapshot);
        }
        for change in start_at..epoch.changes.len() {
            let hour = epoch.changes.hours[change];
            if hour > high {
                break;
            }
            let ordinal = epoch.changes.ordinals[change] as usize;
            let cell = epoch.changes.cell(kind, change);
            if cell == now.cell(ordinal) {
                continue;
            }
            if let Some(key) = keys.key(ordinal) {
                set.push((hour, key, cell.into_owned()));
            }
            now.apply(&epoch.changes, change..change + 1);
        }
    };
    apply_epoch(&first_epoch, start, true);
    drop(first_epoch);
    let rest = &entries[1..];
    for wave in rest.chunks(EPOCH_WAVE) {
        let epochs: Vec<Arc<Epoch>> = if ctx.inner.threads.spread(wave.len(), ctx.inner.inline) {
            ctx.inner
                .threads
                .run(|| wave.par_iter().with_max_len(1).map(|entry| ctx.epoch(run, column, entry)).collect::<Result<Vec<_>, _>>())?
        } else {
            wave.iter().map(|entry| ctx.epoch(run, column, entry)).collect::<Result<Vec<_>, _>>()?
        };
        for epoch in epochs {
            if epoch.first > high {
                break;
            }
            apply_epoch(&epoch, 0, false);
        }
    }
    Ok(Moves::Set(set))
}

type Slice = (Arc<Epoch>, std::ops::Range<usize>);

fn slice(ctx: &Ctx<'_>, run: &RunInfo, info: &TableInfo, column: ColumnId, low: Hour, high: Hour) -> Result<Option<Slice>, Refusal> {
    let start = ctx.entry(run, info, column, low)?;
    let end = ctx.entry(run, info, column, high)?;
    if start.first != end.first {
        return Ok(None);
    }
    let epoch = ctx.epoch(run.id, column, &start)?;
    let range = epoch.changes.through(low)..epoch.changes.through(high);
    Ok(Some((epoch, range)))
}

fn end_of(placed: &Placed) -> Upcoming {
    let stretches = &placed.line.line.stretches;
    match stretches.get(placed.index + 1) {
        None if placed.line.live => Upcoming::Beyond { through: placed.line.frontier().through },
        None => Upcoming::Never,
        Some(next) if next.first == placed.stretch.last + 1 => Upcoming::StretchEnds { hour: placed.stretch.last },
        Some(next) => Upcoming::Gap(placed.line.gaps.get(placed.index).cloned().unwrap_or_else(|| crate::Gap {
            first: placed.stretch.last + 1,
            last: next.first - 1,
            reason: Arc::from(crate::line::JOIN_GAP),
        })),
    }
}

enum Found {
    Set { hour: Hour, column: usize, cell: Cell<'static> },
    Dies { hour: Hour },
}

impl Found {
    fn hour(&self) -> Hour {
        match *self {
            Found::Set { hour, .. } | Found::Dies { hour } => hour,
        }
    }
}

pub fn next(ctx: &Ctx<'_>, at: &At, placed: &Placed, columns: &[ColumnId], scope: &Scope, alive: Option<Arc<Plane>>, owner: Option<Arc<Plane>>) -> Result<Vec<(Key, Upcoming)>, Refusal> {
    let run = placed.stretch.run;
    let table = columns.first().map(|column| column.table).ok_or_else(|| Refusal::refused("no columns", "a next change was asked of no column"))?;
    let (held, info) = ctx.table(run, table)?;
    let Some(alive) = alive else {
        return Err(Refusal::refused("not recorded", format!("{} holds no values at hour {}", info.title, at.hour)));
    };
    let keys = ctx.keys(run, table)?;
    let filter = filter(scope, &keys, owner);
    let wanted: Vec<u32> = filter.ordinals(alive.len() as u32).filter(|&ordinal| alive.state(ordinal as usize) == VALUE).collect();
    let mut slot = vec![u32::MAX; alive.len()];
    for (index, &ordinal) in wanted.iter().enumerate() {
        slot[ordinal as usize] = index as u32;
    }
    let mut best: Vec<Option<Found>> = (0..wanted.len()).map(|_| None).collect();
    let stop = placed.stretch.last;
    let mut seen = vec![false; wanted.len()];
    let mut scans: Vec<(usize, ColumnId)> = columns.iter().copied().enumerate().collect();
    scans.push((usize::MAX, ColumnId { table, field: Field::Alive }));
    for (which, column) in scans {
        let kind = info.kind(column.field).ok_or_else(|| Refusal::refused(crate::NO_SUCH_COLUMN, format!("{} has no column {:?}", info.title, column.field)))?;
        seen.iter_mut().for_each(|flag| *flag = false);
        let mut left = wanted.len();
        let (mut entry, mut epoch) = ctx.epoch_at(held, info, column, at.hour)?;
        let mut start = epoch.changes.through(at.hour);
        let mut now: Vec<Cell<'static>> = wanted.iter().map(|&ordinal| epoch.snapshot.cell(ordinal as usize).into_owned()).collect();
        for change in 0..start {
            if let Some(&index) = slot.get(epoch.changes.ordinals[change] as usize)
                && index != u32::MAX
            {
                now[index as usize] = epoch.changes.cell(kind, change).into_owned();
            }
        }
        let mut note = |index: usize, hour: Hour, cell: Cell<'static>| {
            let found = if which == usize::MAX {
                matches!(cell, Cell::Absent).then_some(Found::Dies { hour })
            } else {
                Some(Found::Set { hour, column: which, cell })
            };
            if let Some(found) = found {
                let replace = match &best[index] {
                    None => true,
                    Some(held) => found.hour() < held.hour() || (found.hour() == held.hour() && matches!(found, Found::Dies { .. })),
                };
                if replace {
                    best[index] = Some(found);
                }
            }
        };
        'epochs: loop {
            for change in start..epoch.changes.len() {
                let hour = epoch.changes.hours[change];
                if hour > stop {
                    break 'epochs;
                }
                let ordinal = epoch.changes.ordinals[change] as usize;
                let Some(&index) = slot.get(ordinal) else { continue };
                if index == u32::MAX || seen[index as usize] {
                    continue;
                }
                let index = index as usize;
                seen[index] = true;
                left -= 1;
                note(index, hour, epoch.changes.cell(kind, change).into_owned());
                if left == 0 {
                    break 'epochs;
                }
            }
            if epoch.last >= stop || entry.last >= held.last {
                break;
            }
            entry = ctx.entry(held, info, column, entry.last + 1)?;
            epoch = ctx.epoch(run, column, &entry)?;
            start = 0;
            if epoch.first > stop {
                break;
            }
            for index in 0..wanted.len() {
                if seen[index] {
                    continue;
                }
                let cell = epoch.snapshot.cell(wanted[index] as usize).into_owned();
                if cell != now[index] {
                    seen[index] = true;
                    left -= 1;
                    note(index, epoch.first, cell);
                }
            }
            if left == 0 {
                break;
            }
        }
    }
    let end = end_of(placed);
    Ok(wanted
        .iter()
        .zip(best)
        .filter_map(|(&ordinal, found)| {
            let key = keys.key(ordinal as usize)?;
            let upcoming = match found {
                Some(Found::Set { hour, column, cell }) => Upcoming::Set { hour, column: columns[column], cell },
                Some(Found::Dies { hour }) => Upcoming::Dies { hour },
                None => end.clone(),
            };
            Some((key, upcoming))
        })
        .collect())
}

fn initial(epoch: &Epoch, kind: crate::Kind, ordinal: u32, hour: Hour) -> Cell<'static> {
    let through = epoch.changes.through(hour);
    let last = (0..through).rev().find(|&at| epoch.changes.ordinals[at] == ordinal);
    match last {
        Some(at) => epoch.changes.cell(kind, at).into_owned(),
        None => epoch.snapshot.cell(ordinal as usize).into_owned(),
    }
}

fn push(points: &mut Vec<Point>, point: Point) {
    if let (Point::Value { cell, run, .. }, Some(Point::Value { cell: before, run: held, .. })) = (&point, points.last())
        && cell == before
        && run == held
    {
        return;
    }
    points.push(point);
}

pub(crate) fn standing_segments(info: &TableInfo, first: Hour, last: Hour) -> Vec<(Hour, Hour, bool)> {
    standing_segments_by(info, first, last, has_values)
}

pub(crate) fn standing_segments_by(info: &TableInfo, first: Hour, last: Hour, keep: fn(&Standing) -> bool) -> Vec<(Hour, Hour, bool)> {
    let mut segments = Vec::new();
    let mut start = first;
    let mut values = keep(&info.standing_at(first));
    for &(hour, ref standing) in info.standing.iter().filter(|(hour, _)| *hour > first && *hour <= last) {
        let now = keep(standing);
        if now != values {
            segments.push((start, hour - 1, values));
            start = hour;
            values = now;
        }
    }
    segments.push((start, last, values));
    segments
}

pub fn standings(ctx: &Ctx<'_>, line: &Line, table: TableId, hours: RangeInclusive<Hour>) -> Result<Standings, Refusal> {
    let resolved = ctx.line(line)?;
    let (low, high) = (*hours.start(), *hours.end());
    let mut runs = Vec::new();
    for (index, stretch) in resolved.line.stretches.iter().enumerate() {
        if let Some(gap) = index.checked_sub(1).and_then(|before| resolved.gaps.get(before)) {
            let (first, last) = (gap.first.max(low), gap.last.min(high));
            if first <= last {
                runs.push(StandingRun { first, last, stood: Stood::Gap(gap.clone()) });
            }
        }
        let (first, last) = (stretch.first.max(low), stretch.last.min(high));
        if first > last {
            continue;
        }
        let run = stretch.run;
        let Some((_, info)) = ctx.table_if_held(run, table)? else {
            runs.push(StandingRun { first, last, stood: Stood::NotHeld { run } });
            continue;
        };
        let lasting = first < stretch.last && info.standing_at(first + 1) == info.standing_at(first);
        let opening = index == 0 && info.log && first == stretch.first && !lasting;
        let mut start = first;
        let mut standing = if opening { Standing::Complete } else { info.standing_at(first) };
        let reopened = opening.then(|| (first + 1, info.standing_at(first + 1)));
        let from = info.standing.partition_point(|&(hour, _)| hour <= first);
        for (hour, next) in reopened.iter().chain(&info.standing[from..]).take_while(|(hour, _)| *hour <= last) {
            if *next == standing {
                continue;
            }
            let held = std::mem::replace(&mut standing, next.clone());
            runs.push(StandingRun { first: start, last: hour - 1, stood: Stood::Held { run, standing: held } });
            start = *hour;
        }
        runs.push(StandingRun { first: start, last, stood: Stood::Held { run, standing } });
    }
    Ok(Standings { table, runs })
}

pub fn history(ctx: &Ctx<'_>, line: &Line, column: ColumnId, key: Key, hours: RangeInclusive<Hour>) -> Result<History, Refusal> {
    let resolved = ctx.line(line)?;
    let (low, high) = (*hours.start(), *hours.end());
    let stretches = &resolved.line.stretches;
    let (Some(head), Some(tail)) = (stretches.first(), stretches.last()) else {
        return Err(Refusal::Outside { first: low, last: high });
    };
    if high < head.first || (low > tail.last && !resolved.live) || low > high {
        return Err(Refusal::Outside { first: head.first, last: tail.last });
    }
    let mut points: Vec<Point> = Vec::new();
    for (index, stretch) in stretches.iter().enumerate() {
        if index > 0
            && let Some(gap) = resolved.gaps.get(index - 1)
            && gap.first <= gap.last
            && gap.first <= high
            && gap.last >= low
        {
            points.push(Point::Gap(gap.clone()));
        }
        let first = stretch.first.max(low);
        let last = stretch.last.min(high);
        if first > last {
            continue;
        }
        let run = stretch.run;
        let (held, info) = ctx.table(run, column.table)?;
        let kind = info.kind(column.field).ok_or_else(|| Refusal::refused(crate::NO_SUCH_COLUMN, format!("{} has no column {:?}", info.title, column.field)))?;
        let keys = ctx.keys(run, column.table)?;
        let Some(ordinal) = keys.ordinal(key) else {
            push(&mut points, Point::Value { hour: first, run, cell: Cell::Absent });
            continue;
        };
        for (start, end, values) in standing_segments(info, first, last) {
            if !values {
                push(&mut points, Point::Value { hour: start, run, cell: Cell::Unrecorded });
                continue;
            }
            let (mut entry, mut epoch) = ctx.epoch_at(held, info, column, start)?;
            push(&mut points, Point::Value { hour: start, run, cell: initial(&epoch, kind, ordinal, start) });
            let mut from = epoch.changes.through(start);
            loop {
                for change in from..epoch.changes.len() {
                    let hour = epoch.changes.hours[change];
                    if hour > end {
                        break;
                    }
                    if epoch.changes.ordinals[change] == ordinal {
                        push(&mut points, Point::Value { hour, run, cell: epoch.changes.cell(kind, change).into_owned() });
                    }
                }
                if epoch.last >= end || entry.last >= held.last {
                    break;
                }
                entry = ctx.entry(held, info, column, entry.last + 1)?;
                epoch = ctx.epoch(run, column, &entry)?;
                from = 0;
                if epoch.first <= end {
                    push(&mut points, Point::Value { hour: epoch.first, run, cell: epoch.snapshot.cell(ordinal as usize).into_owned() });
                }
            }
        }
    }
    if high > tail.last && resolved.live {
        points.push(Point::Beyond { through: tail.last });
    }
    Ok(History { column, key, points })
}
