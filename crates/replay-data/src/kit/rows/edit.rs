use super::{DeltaRow, IN_PLACE_EDITS, RowCodec, invalid, locate};
use crate::kit::measurement::{self, Counter};
use engine_allocation as allocation;
use std::{io, mem};

pub(crate) struct Table<'a, R> {
    pub(crate) rows: Vec<R>,
    pub(crate) out: Vec<R>,
    pub(crate) fresh: std::vec::IntoIter<R>,
    pub(crate) source: std::vec::IntoIter<R>,
    shared: &'a [R],
    validated: Option<bool>,
    next: usize,
    staged: Vec<(usize, R)>,
}

impl<'a, R> Table<'a, R> {
    pub(crate) fn new(
        rows: Vec<R>,
        fresh: Vec<R>,
        shared: &'a [R],
        validated: Option<bool>,
    ) -> Self {
        Self {
            rows,
            out: Vec::new(),
            fresh: fresh.into_iter(),
            source: Vec::new().into_iter(),
            shared,
            validated,
            next: 0,
            staged: Vec::new(),
        }
    }

    pub(crate) fn take_fresh(&mut self) -> R {
        self.fresh.next().expect("a given row is present")
    }
}

pub(crate) enum Job<'a> {
    Apply {
        changed: &'a [DeltaRow],
        deleted: &'a [u128],
    },
    Merge {
        changed: &'a [DeltaRow],
        deleted: &'a [u128],
        at: Option<&'a mut Vec<usize>>,
    },
    Changes {
        deleted: &'a [u128],
    },
    MergeChanges {
        deleted: &'a [u128],
    },
}

#[inline(never)]
pub(crate) fn run<R: RowCodec>(
    rows: Vec<R>,
    fresh: Vec<R>,
    shared: &[R],
    validated: Option<bool>,
    job: Job<'_>,
) -> io::Result<(Vec<R>, Option<Vec<usize>>)> {
    let mut table = Table::new(rows, fresh, shared, validated);
    let positions = dispatch(&mut table, job)?;
    Ok((mem::take(&mut table.rows), positions))
}

fn dispatch(table: &mut dyn Rows, job: Job<'_>) -> io::Result<Option<Vec<usize>>> {
    match job {
        Job::Apply { changed, deleted } => apply_at(table, changed, deleted),
        Job::Merge {
            changed,
            deleted,
            at,
        } => merge(table, changed, deleted, at).map(|()| None),
        Job::Changes { deleted } => apply_changes(table, deleted).map(|()| None),
        Job::MergeChanges { deleted } => {
            let extra = table.fresh_len();
            merge_changes(table, extra, deleted).map(|()| None)
        }
    }
}

pub(crate) trait Rows {
    fn len(&self) -> usize;
    fn locate(&self, from: usize, key: u128) -> Result<usize, usize>;
    fn apply_at(&mut self, position: usize, delta: &DeltaRow) -> io::Result<()>;
    fn stage(&mut self, capacity: usize) -> io::Result<()>;
    fn stage_delta(&mut self, position: usize, delta: &DeltaRow) -> io::Result<()>;
    fn stage_fresh(&mut self, position: usize);
    fn replace_fresh(&mut self, position: usize);
    fn remove(&mut self, position: usize);
    fn reserve(&mut self, additional: usize) -> io::Result<()>;
    fn insert_staged(&mut self, gone: &[usize]);
    fn remove_all(&mut self, positions: &[usize]);
    fn fill_staged(&mut self) -> io::Result<()>;
    fn fresh_len(&self) -> usize;
    fn release_fresh(&mut self);
    fn release_source(&mut self);
    fn fresh_keys(&self) -> io::Result<Vec<u128>>;
    fn fresh_key(&self) -> Option<u128>;
    fn push_fresh(&mut self);
    fn start_merge(&mut self, extra: usize) -> io::Result<usize>;
    fn source_key(&self) -> Option<u128>;
    fn pass_below(&mut self, limit: Option<u128>) -> io::Result<()>;
    fn pass_to(&mut self, end: usize) -> io::Result<()>;
    fn pass(&mut self) -> io::Result<()>;
    fn skip(&mut self);
    fn push_applied(&mut self, delta: &DeltaRow) -> io::Result<()>;
    fn push_delta(&mut self, delta: &DeltaRow) -> io::Result<()>;
    fn out_len(&self) -> usize;
    fn finish(&mut self) -> io::Result<()>;
}

impl<R: RowCodec> Table<'_, R> {
    fn pass_count(&mut self, count: usize) -> io::Result<()> {
        if self.validated.is_none() {
            self.out.extend(self.source.by_ref().take(count));
            self.next += count;
        } else {
            for _ in 0..count {
                let row = self.take()?;
                self.out.push(row);
            }
        }
        Ok(())
    }

    fn take(&mut self) -> io::Result<R> {
        self.next += 1;
        match self.validated {
            None => Ok(self.source.next().expect("a located row is present")),
            Some(false) => self.shared[self.next - 1].try_clone(),
            Some(true) => self.shared[self.next - 1].try_clone_validated(),
        }
    }

    fn source_rows(&self) -> &[R] {
        match self.validated {
            None => self.source.as_slice(),
            Some(_) => &self.shared[self.next..],
        }
    }
}

impl<R: RowCodec> Rows for Table<'_, R> {
    fn len(&self) -> usize {
        self.rows.len()
    }

    fn locate(&self, from: usize, key: u128) -> Result<usize, usize> {
        locate(&self.rows, from, key)
    }

    fn apply_at(&mut self, position: usize, delta: &DeltaRow) -> io::Result<()> {
        let row = mem::take(&mut self.rows[position]);
        self.rows[position] = delta.apply(Some(row))?;
        Ok(())
    }

    fn stage(&mut self, capacity: usize) -> io::Result<()> {
        allocation::reserve_exact(&mut self.staged, capacity)
    }

    fn stage_delta(&mut self, position: usize, delta: &DeltaRow) -> io::Result<()> {
        self.staged.push((position, delta.apply::<R>(None)?));
        Ok(())
    }

    fn stage_fresh(&mut self, position: usize) {
        let row = self.take_fresh();
        self.staged.push((position, row));
    }

    fn replace_fresh(&mut self, position: usize) {
        self.rows[position] = self.take_fresh();
    }

    fn remove(&mut self, position: usize) {
        self.rows.remove(position);
    }

    fn reserve(&mut self, additional: usize) -> io::Result<()> {
        allocation::reserve(&mut self.rows, additional)
    }

    fn insert_staged(&mut self, gone: &[usize]) {
        let mut removed = gone.iter().peekable();
        let mut removed_before = 0;
        for (earlier, (position, row)) in mem::take(&mut self.staged).into_iter().enumerate() {
            while removed.next_if(|&&gone| gone < position).is_some() {
                removed_before += 1;
            }
            let position = position - removed_before + earlier;
            measurement::count(Counter::ShiftedRows, self.rows.len() - position);
            self.rows.insert(position, row);
        }
    }

    fn remove_all(&mut self, positions: &[usize]) {
        let (mut index, mut removed) = (0, positions.iter().peekable());
        self.rows.retain(|_| {
            let kept = removed.next_if(|&&gone| gone == index).is_none();
            index += 1;
            kept
        });
    }

    fn fill_staged(&mut self) -> io::Result<()> {
        let inserted = mem::take(&mut self.staged);
        let rows = &mut self.rows;
        let (mut read, holes) = (rows.len(), inserted.len());
        allocation::resize_default(rows, allocation::add(read, holes)?)?;
        let mut write = rows.len();
        for (position, row) in inserted.into_iter().rev() {
            while read > position {
                read -= 1;
                write -= 1;
                rows.swap(read, write);
            }
            write -= 1;
            rows[write] = row;
        }
        Ok(())
    }

    fn fresh_len(&self) -> usize {
        self.fresh.len()
    }

    fn release_fresh(&mut self) {
        self.fresh = Vec::new().into_iter();
    }

    fn release_source(&mut self) {
        self.source = Vec::new().into_iter();
    }

    fn fresh_keys(&self) -> io::Result<Vec<u128>> {
        allocation::collect_vec(self.fresh.as_slice().iter().map(RowCodec::key))
    }

    fn fresh_key(&self) -> Option<u128> {
        self.fresh.as_slice().first().map(RowCodec::key)
    }

    fn push_fresh(&mut self) {
        let row = self.take_fresh();
        self.out.push(row);
    }

    fn start_merge(&mut self, extra: usize) -> io::Result<usize> {
        let len = match self.validated {
            None => self.rows.len(),
            Some(_) => self.shared.len(),
        };
        allocation::reserve_exact(&mut self.out, allocation::add(len, extra)?)?;
        if self.validated.is_none() {
            self.source = mem::take(&mut self.rows).into_iter();
        }
        Ok(len)
    }

    fn source_key(&self) -> Option<u128> {
        self.source_rows().first().map(RowCodec::key)
    }

    fn pass_below(&mut self, limit: Option<u128>) -> io::Result<()> {
        let below = |row: &R| limit.is_none_or(|limit| row.key() < limit);
        if self.validated.is_none() {
            let rows = self.source.as_slice();
            let count = match limit {
                Some(_) => rows
                    .iter()
                    .position(|row| !below(row))
                    .unwrap_or(rows.len()),
                None => rows.len(),
            };
            self.pass_count(count)
        } else {
            while self.shared.get(self.next).is_some_and(below) {
                let row = self.take()?;
                self.out.push(row);
            }
            Ok(())
        }
    }

    fn pass_to(&mut self, end: usize) -> io::Result<()> {
        let count = end - self.next;
        self.pass_count(count)?;
        self.next = end;
        Ok(())
    }

    fn pass(&mut self) -> io::Result<()> {
        self.pass_count(1)
    }

    fn skip(&mut self) {
        self.next += 1;
        if self.validated.is_none() {
            self.source.next().expect("a located row is present");
        }
    }

    fn push_applied(&mut self, delta: &DeltaRow) -> io::Result<()> {
        let row = self.take()?;
        self.out.push(delta.apply(Some(row))?);
        Ok(())
    }

    fn push_delta(&mut self, delta: &DeltaRow) -> io::Result<()> {
        self.out.push(delta.apply::<R>(None)?);
        Ok(())
    }

    fn out_len(&self) -> usize {
        self.out.len()
    }

    fn finish(&mut self) -> io::Result<()> {
        self.pass_below(None)?;
        self.out.extend(self.fresh.by_ref());
        self.release_fresh();
        self.release_source();
        mem::swap(&mut self.rows, &mut self.out);
        Ok(())
    }
}

fn apply_at(
    table: &mut dyn Rows,
    changed: &[DeltaRow],
    deleted: &[u128],
) -> io::Result<Option<Vec<usize>>> {
    let mut at = allocation::vec(changed.len())?;
    let mut from = 0;
    for delta in changed {
        let found = table.locate(from, delta.key);
        from = found.unwrap_or_else(|position| position);
        at.push(found);
    }
    let mut gone = allocation::vec(deleted.len())?;
    let mut from = 0;
    for &key in deleted {
        let Ok(position) = table.locate(from, key) else {
            merge(table, changed, deleted, None)?;
            return Ok(None);
        };
        from = position + 1;
        gone.push(position);
    }
    let inserted = at.iter().filter(|found| found.is_err()).count();
    if inserted == 0 && gone.is_empty() {
        let mut positions = allocation::vec(at.len())?;
        for (delta, found) in changed.iter().zip(at) {
            let position = found.unwrap_or_else(|_| unreachable!("no row is inserted"));
            table.apply_at(position, delta)?;
            positions.push(position);
        }
        return Ok(Some(positions));
    }
    if inserted + gone.len() > IN_PLACE_EDITS {
        return merge_runs(table, changed, &at, &gone).map(Some);
    }
    table.stage(inserted)?;
    for (delta, found) in changed.iter().zip(&at) {
        match *found {
            Ok(position) => table.apply_at(position, delta)?,
            Err(position) => table.stage_delta(position, delta)?,
        }
    }
    for &position in gone.iter().rev() {
        measurement::count(Counter::ShiftedRows, table.len() - position - 1);
        table.remove(position);
    }
    table.reserve(inserted)?;
    table.insert_staged(&gone);
    let mut positions = allocation::vec(changed.len())?;
    let mut from = 0;
    for delta in changed {
        let position = table
            .locate(from, delta.key)
            .unwrap_or_else(|position| position);
        from = position;
        positions.push(position);
    }
    Ok(Some(positions))
}

fn merge_runs(
    table: &mut dyn Rows,
    changed: &[DeltaRow],
    at: &[Result<usize, usize>],
    gone: &[usize],
) -> io::Result<Vec<usize>> {
    let len = table.start_merge(changed.len())?;
    let mut positions = allocation::vec(changed.len())?;
    measurement::count(Counter::MergedRows, len);
    let mut gone = gone.iter().copied().peekable();
    for (delta, found) in changed.iter().zip(at) {
        let place = found.unwrap_or_else(|position| position);
        while let Some(position) = gone.next_if(|&position| position < place) {
            table.pass_to(position)?;
            table.skip();
        }
        table.pass_to(place)?;
        positions.push(table.out_len());
        match found {
            Ok(_) => table.push_applied(delta)?,
            Err(_) => table.push_delta(delta)?,
        }
    }
    for position in gone {
        table.pass_to(position)?;
        table.skip();
    }
    table.finish()?;
    Ok(positions)
}

fn lowest(left: Option<u128>, right: Option<u128>) -> Option<u128> {
    match (left, right) {
        (Some(left), Some(right)) => Some(left.min(right)),
        (left, right) => left.or(right),
    }
}

fn merge(
    table: &mut dyn Rows,
    changed: &[DeltaRow],
    deleted: &[u128],
    mut at: Option<&mut Vec<usize>>,
) -> io::Result<()> {
    let len = table.start_merge(changed.len())?;
    measurement::count(Counter::MergedRows, len);
    let mut changed = changed.iter().peekable();
    let mut deleted = deleted.iter().copied().peekable();
    let mut note = |table: &dyn Rows| {
        if let Some(at) = at.as_deref_mut() {
            at.push(table.out_len());
        }
    };
    loop {
        table.pass_below(lowest(
            deleted.peek().copied(),
            changed.peek().map(|delta| delta.key),
        ))?;
        let Some(key) = table.source_key() else {
            break;
        };
        if deleted.peek().is_some_and(|&deleted| deleted < key) {
            return Err(invalid("delta deletes an absent key"));
        }
        while let Some(delta) = changed.next_if(|delta| delta.key < key) {
            note(table);
            table.push_delta(delta)?;
        }
        if deleted.next_if_eq(&key).is_some() {
            table.skip();
        } else if let Some(delta) = changed.next_if(|delta| delta.key == key) {
            note(table);
            table.push_applied(delta)?;
        } else {
            table.pass()?;
        }
    }
    table.release_source();
    if deleted.next().is_some() {
        return Err(invalid("delta deletes an absent key"));
    }
    for delta in changed {
        note(table);
        table.push_delta(delta)?;
    }
    table.finish()
}

fn apply_changes(table: &mut dyn Rows, deleted: &[u128]) -> io::Result<()> {
    let ascending = |mut keys: std::slice::Iter<'_, u128>| {
        let mut last = keys.next();
        keys.all(|key| last.replace(key).is_some_and(|last| last < key))
    };
    let keys = table.fresh_keys()?;
    if !ascending(keys.iter()) || !ascending(deleted.iter()) {
        return merge_changes(table, keys.len(), deleted);
    }
    let mut places = allocation::vec(keys.len())?;
    let mut from = 0;
    for &key in &keys {
        let at = table.locate(from, key);
        from = match at {
            Ok(position) => position + 1,
            Err(position) => position,
        };
        places.push(at);
    }
    let mut gone = allocation::vec(deleted.len())?;
    from = 0;
    for &key in deleted {
        let position = table
            .locate(from, key)
            .map_err(|_| invalid("row changes delete an absent key"))?;
        gone.push(position);
        from = position + 1;
    }
    let mut set = places.iter().filter_map(|at| at.ok()).peekable();
    gone.retain(|&position| {
        while set.next_if(|&at| at < position).is_some() {}
        set.peek() != Some(&position)
    });
    let inserted = places.iter().filter(|at| at.is_err()).count();
    table.stage(inserted)?;
    let mut removed = gone.iter().peekable();
    let mut before = 0;
    for at in places {
        match at {
            Ok(position) => table.replace_fresh(position),
            Err(position) => {
                while removed.next_if(|&&gone| gone < position).is_some() {
                    before += 1;
                }
                table.stage_fresh(position - before);
            }
        }
    }
    table.release_fresh();
    if !gone.is_empty() {
        table.remove_all(&gone);
    }
    if inserted != 0 {
        table.fill_staged()?;
    }
    Ok(())
}

fn merge_changes(table: &mut dyn Rows, extra: usize, deleted: &[u128]) -> io::Result<()> {
    table.start_merge(extra)?;
    let mut deleted = deleted.iter().copied().peekable();
    loop {
        table.pass_below(lowest(deleted.peek().copied(), table.fresh_key()))?;
        let Some(key) = table.source_key() else {
            break;
        };
        while table.fresh_key().is_some_and(|next| next < key) {
            table.push_fresh();
        }
        if deleted.peek().is_some_and(|&deleted| deleted < key) {
            return Err(invalid("row changes delete an absent key"));
        }
        if deleted.next_if_eq(&key).is_some() {
            table.skip();
        } else if table.fresh_key() == Some(key) {
            table.push_fresh();
            table.skip();
        } else {
            table.pass()?;
        }
    }
    table.finish()?;
    if deleted.next().is_some() {
        return Err(invalid("row changes delete an absent key"));
    }
    Ok(())
}
