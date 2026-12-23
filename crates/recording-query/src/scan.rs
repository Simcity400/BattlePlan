use std::collections::{BTreeSet, HashMap};
use std::ops::RangeInclusive;
use std::sync::Arc;

use crate::answers::Answer;
use crate::batch::{Ask, Ctx, EntryRef, Placed, Read, Scope, filter, has_values};
use crate::plane::{ABSENT, Plane, VALUE};
use crate::source::{Chunks, Epoch, RowSet, RunInfo, TableInfo, Window};
use crate::{At, Cell, CellsAt, Changed, ColumnId, Field, History, Hour, Key, Line, Point, Refusal, RunId, Standing, StandingRun, Standings, Stood, TableId, Upcoming, Why};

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

struct Named {
    at: At,
    standing: Standing,
    rows: Vec<u32>,
    values: usize,
    read: Option<usize>,
}

pub(crate) fn named(ctx: &Ctx<'_>, asks: &[Ask]) -> Vec<(usize, Result<Answer, Refusal>)> {
    let mut reads: Vec<Read> = Vec::new();
    let mut wanted: Vec<Vec<u32>> = Vec::new();
    let mut held: HashMap<(RunId, ColumnId, Hour), usize> = HashMap::new();
    let mut plan = |at: &At, column: ColumnId, rows: &[u32]| -> Result<Result<Named, CellsAt>, Refusal> {
        let placed = ctx.place(at)?;
        let run = placed.stretch.run;
        let (info, table) = ctx.table(run, column.table)?;
        let standing = table.standing_at(at.hour);
        if rows.is_empty() || !has_values(&standing) {
            return Ok(Err(CellsAt { at: *at, standing, cells: vec![Cell::Unrecorded; rows.len()] }));
        }
        let mut want = |field: Field| -> Result<usize, Refusal> {
            let column = ColumnId { table: column.table, field };
            let place = match held.get(&(run, column, at.hour)) {
                Some(&place) => place,
                None => {
                    let entry = ctx.entry(info, table, column, at.hour)?;
                    reads.push(ctx.row_read(reads.len(), run, column, entry, at.hour));
                    wanted.push(Vec::new());
                    held.insert((run, column, at.hour), reads.len() - 1);
                    reads.len() - 1
                }
            };
            wanted[place].extend(rows);
            Ok(place)
        };
        let values = want(column.field)?;
        let read = (matches!(standing, Standing::Truncated { .. }) && table.truncatable && column.field != Field::Read).then(|| want(Field::Read)).transpose()?;
        Ok(Ok(Named { at: *at, standing, rows: rows.to_vec(), values, read }))
    };
    let mut planned = Vec::new();
    for (ask, asked) in asks.iter().enumerate() {
        if let Ask::Cells { at, column, rows } = asked {
            planned.push((ask, plan(at, *column, rows)));
        }
    }
    reads.sort_by_key(|read| read.section());
    for group in reads.chunk_by_mut(|a, b| a.section() == b.section()) {
        let only = RowSet::new(group.iter().flat_map(|read| &wanted[read.lane]).copied().collect());
        group.iter_mut().for_each(|read| read.only = Some(only.clone()));
    }
    ctx.read_all(&mut reads);
    let mut planes: Vec<Option<(RowSet, Result<Plane, Refusal>)>> = wanted.iter().map(|_| None).collect();
    for read in reads {
        planes[read.lane] = read.only.zip(read.done).map(|(only, done)| (only, done.map(|epoch| epoch.snapshot)));
    }
    let plane = |at: usize| match &planes[at] {
        Some((only, Ok(plane))) => Ok((only, plane)),
        Some((_, Err(refusal))) => Err(refusal.clone()),
        None => Err(Refusal::Late),
    };
    let answer = |named: Named| -> Result<CellsAt, Refusal> {
        let (only, values) = plane(named.values)?;
        let read = named.read.map(plane).transpose()?;
        let cell = |ordinal: u32| {
            let Ok(row) = only.binary_search(&ordinal) else { return Cell::Absent };
            let unread = values.state(row) != ABSENT && read.is_some_and(|(only, read)| only.binary_search(&ordinal).is_ok_and(|row| read.state(row) != VALUE || read.word(row) == 0));
            if unread { Cell::Unrecorded } else { values.cell(row).into_owned() }
        };
        Ok(CellsAt { at: named.at, standing: named.standing, cells: named.rows.iter().map(|&row| cell(row)).collect() })
    };
    planned.into_iter().map(|(ask, planned)| (ask, planned.and_then(|planned| planned.map_or_else(Ok, answer)).map(Answer::Cells))).collect()
}

type Slice = (Arc<Epoch>, std::ops::Range<usize>);

fn slice(ctx: &Ctx<'_>, run: &RunInfo, info: &TableInfo, column: ColumnId, low: Hour, high: Hour) -> Result<Option<Slice>, Refusal> {
    let start = ctx.entry(run, info, column, low)?;
    let end = ctx.entry(run, info, column, high)?;
    if start.first != end.first {
        return Ok(None);
    }
    let kind = info.kind(column.field).ok_or_else(|| Refusal::refused(crate::NO_SUCH_COLUMN, format!("{} has no column {:?}", info.title, column.field)))?;
    let epoch = ctx.window(run.id, column, kind, &start, &Window { chunks: Chunks::ALL, only: None, after: low, through: high })?;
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
    let wanted = RowSet::new(filter.ordinals(alive.len() as u32).filter(|&ordinal| alive.state(ordinal as usize) == VALUE).collect());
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
        let ahead = |entry: &EntryRef| Window { chunks: Chunks::ALL, only: Some(&wanted), after: at.hour.max(entry.first), through: stop.min(entry.last) };
        let mut entry = ctx.entry(held, info, column, at.hour)?;
        let mut epoch = ctx.window(run, column, kind, &entry, &ahead(&entry))?;
        let now: Vec<Cell<'static>> = (0..wanted.len()).map(|row| epoch.snapshot.cell(row).into_owned()).collect();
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
            for change in 0..epoch.changes.len() {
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
            if entry.last >= stop || entry.last >= held.last {
                break;
            }
            entry = ctx.entry(held, info, column, entry.last + 1)?;
            if entry.first > stop {
                break;
            }
            epoch = ctx.window(run, column, kind, &entry, &ahead(&entry))?;
            for index in 0..wanted.len() {
                if seen[index] {
                    continue;
                }
                let cell = epoch.snapshot.cell(index).into_owned();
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
            let entries = ctx.entries(held, info, column, start, end)?;
            let (chunk, row) = (ordinal / crate::CHUNK, RowSet::new(vec![ordinal]));
            let span = Window { chunks: Chunks { first: chunk, end: chunk + 1 }, only: Some(&row), after: start, through: end };
            ctx.windows(run, column, kind, &entries, &span, |epoch| {
                push(&mut points, Point::Value { hour: epoch.first.max(start), run, cell: epoch.snapshot.cell(0).into_owned() });
                for change in 0..epoch.changes.len() {
                    push(&mut points, Point::Value { hour: epoch.changes.hours[change], run, cell: epoch.changes.cell(kind, change).into_owned() });
                }
            })?;
        }
    }
    if high > tail.last && resolved.live {
        points.push(Point::Beyond { through: tail.last });
    }
    Ok(History { column, key, points })
}
