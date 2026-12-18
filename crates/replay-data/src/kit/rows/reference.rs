use super::{DeltaRow, IN_PLACE_EDITS, RowCodec, invalid, locate, validate_typed_at};
use crate::kit::checkpoint::endpoint::Edit;
use crate::kit::checkpoint::rows::Row;
use crate::kit::measurement::{self, Counter};
use crate::kit::rows::Fields;
use engine_allocation as allocation;
use std::io;

pub fn apply_typed_at<T: RowCodec>(
    mut previous: Vec<T>,
    changed: &[DeltaRow],
    deleted: &[u128],
) -> io::Result<(Vec<T>, Option<Vec<usize>>)> {
    let mut at = allocation::vec(changed.len())?;
    let mut from = 0;
    for delta in changed {
        let found = locate(&previous, from, delta.key);
        from = found.unwrap_or_else(|position| position);
        at.push(found);
    }
    let mut gone = allocation::vec(deleted.len())?;
    let mut from = 0;
    for &key in deleted {
        let Ok(position) = locate(&previous, from, key) else {
            let len = previous.len();
            return merge_typed(previous, len, changed, deleted, Ok, None).map(|rows| (rows, None));
        };
        from = position + 1;
        gone.push(position);
    }
    let inserted = at.iter().filter(|found| found.is_err()).count();
    if inserted == 0 && gone.is_empty() {
        let mut positions = allocation::vec(at.len())?;
        for (delta, found) in changed.iter().zip(at) {
            let position = found.unwrap_or_else(|_| unreachable!("no row is inserted"));
            let row = std::mem::take(&mut previous[position]);
            previous[position] = delta.apply(Some(row))?;
            positions.push(position);
        }
        return Ok((previous, Some(positions)));
    }
    if inserted + gone.len() > IN_PLACE_EDITS {
        return merge_runs(previous, changed, &at, &gone)
            .map(|(rows, positions)| (rows, Some(positions)));
    }
    let mut rows_in = allocation::vec(inserted)?;
    for (delta, found) in changed.iter().zip(&at) {
        match *found {
            Ok(position) => {
                let row = std::mem::take(&mut previous[position]);
                previous[position] = delta.apply(Some(row))?;
            }
            Err(position) => rows_in.push((position, delta.apply::<T>(None)?)),
        }
    }
    for &position in gone.iter().rev() {
        measurement::count(Counter::ShiftedRows, previous.len() - position - 1);
        previous.remove(position);
    }
    allocation::reserve(&mut previous, rows_in.len())?;
    let mut removed = gone.iter().peekable();
    let mut removed_before = 0;
    for (earlier, (position, row)) in rows_in.into_iter().enumerate() {
        while removed.next_if(|&&gone| gone < position).is_some() {
            removed_before += 1;
        }
        let position = position - removed_before + earlier;
        measurement::count(Counter::ShiftedRows, previous.len() - position);
        previous.insert(position, row);
    }
    let mut positions = allocation::vec(changed.len())?;
    let mut from = 0;
    for delta in changed {
        let position = locate(&previous, from, delta.key).unwrap_or_else(|position| position);
        from = position;
        positions.push(position);
    }
    Ok((previous, Some(positions)))
}

fn merge_runs<T: RowCodec>(
    previous: Vec<T>,
    changed: &[DeltaRow],
    at: &[Result<usize, usize>],
    gone: &[usize],
) -> io::Result<(Vec<T>, Vec<usize>)> {
    let mut rows = allocation::vec(allocation::add(previous.len(), changed.len())?)?;
    let mut positions = allocation::vec(changed.len())?;
    measurement::count(Counter::MergedRows, previous.len());
    let mut source = Runs {
        rows: previous.into_iter(),
        next: 0,
    };
    let mut gone = gone.iter().copied().peekable();
    for (delta, found) in changed.iter().zip(at) {
        let place = found.unwrap_or_else(|position| position);
        while let Some(position) = gone.next_if(|&position| position < place) {
            source.move_to(&mut rows, position);
            source.take();
        }
        source.move_to(&mut rows, place);
        positions.push(rows.len());
        match found {
            Ok(_) => rows.push(delta.apply(Some(source.take()))?),
            Err(_) => rows.push(delta.apply::<T>(None)?),
        }
    }
    for position in gone {
        source.move_to(&mut rows, position);
        source.take();
    }
    rows.extend(source.rows);
    Ok((rows, positions))
}

struct Runs<T> {
    rows: std::vec::IntoIter<T>,
    next: usize,
}

impl<T> Runs<T> {
    fn move_to(&mut self, out: &mut Vec<T>, end: usize) {
        out.extend(self.rows.by_ref().take(end - self.next));
        self.next = end;
    }
    fn take(&mut self) -> T {
        self.next += 1;
        self.rows.next().expect("a located row is present")
    }
}

pub fn apply_typed_shared<T: RowCodec>(
    previous: &[T],
    changed: &[DeltaRow],
    deleted: &[u128],
) -> io::Result<Vec<T>> {
    merge_typed(
        previous,
        previous.len(),
        changed,
        deleted,
        RowCodec::try_clone,
        None,
    )
}

pub fn apply_typed_shared_validated<T: RowCodec>(
    previous: &[T],
    changed: &[DeltaRow],
    deleted: &[u128],
) -> io::Result<Vec<T>> {
    let mut at = allocation::vec(changed.len())?;
    let rows = merge_typed(
        previous,
        previous.len(),
        changed,
        deleted,
        RowCodec::try_clone_validated,
        Some(&mut at),
    )?;
    validate_typed_at(&rows, &at)?;
    Ok(rows)
}

pub fn merge_typed<T: RowCodec, R: std::borrow::Borrow<T>>(
    previous: impl IntoIterator<Item = R>,
    len: usize,
    changed: &[DeltaRow],
    deleted: &[u128],
    own: impl Fn(R) -> io::Result<T>,
    mut at: Option<&mut Vec<usize>>,
) -> io::Result<Vec<T>> {
    let mut rows = allocation::vec(allocation::add(len, changed.len())?)?;
    measurement::count(Counter::MergedRows, len);
    let mut changed = changed.iter().peekable();
    let mut deleted = deleted.iter().peekable();
    let mut note = |rows: &Vec<T>| {
        if let Some(at) = at.as_deref_mut() {
            at.push(rows.len());
        }
    };
    for previous in previous {
        let key = previous.borrow().key();
        if deleted.peek().is_some_and(|deleted| **deleted < key) {
            return Err(invalid("delta deletes an absent key"));
        }
        while changed.peek().is_some_and(|delta| delta.key < key) {
            note(&rows);
            rows.push(changed.next().unwrap().apply::<T>(None)?);
        }
        if deleted.peek().is_some_and(|deleted| **deleted == key) {
            deleted.next();
        } else if changed.peek().is_some_and(|delta| delta.key == key) {
            note(&rows);
            rows.push(changed.next().unwrap().apply(Some(own(previous)?))?);
        } else {
            rows.push(own(previous)?);
        }
    }
    if deleted.next().is_some() {
        return Err(invalid("delta deletes an absent key"));
    }
    for delta in changed {
        note(&rows);
        rows.push(delta.apply::<T>(None)?);
    }
    Ok(rows)
}

pub fn apply_changes_typed<T: RowCodec>(
    mut rows: Vec<T>,
    changed: Vec<T>,
    deleted: &[u128],
) -> io::Result<Vec<T>> {
    let ascending = |mut keys: std::slice::Iter<'_, u128>| {
        let mut last = keys.next();
        keys.all(|key| last.replace(key).is_some_and(|last| last < key))
    };
    let keys = allocation::collect_vec(changed.iter().map(RowCodec::key))?;
    if !ascending(keys.iter()) || !ascending(deleted.iter()) {
        return merge_changes(rows, changed, deleted);
    }
    let mut places = allocation::vec(keys.len())?;
    let mut from = 0;
    for &key in &keys {
        let at = locate(&rows, from, key);
        from = match at {
            Ok(position) => position + 1,
            Err(position) => position,
        };
        places.push(at);
    }
    let mut gone = allocation::vec(deleted.len())?;
    from = 0;
    for &key in deleted {
        let position =
            locate(&rows, from, key).map_err(|_| invalid("row changes delete an absent key"))?;
        gone.push(position);
        from = position + 1;
    }
    let mut set = places.iter().filter_map(|at| at.ok()).peekable();
    gone.retain(|&position| {
        while set.next_if(|&at| at < position).is_some() {}
        set.peek() != Some(&position)
    });
    let mut inserted = allocation::vec(places.iter().filter(|at| at.is_err()).count())?;
    let mut removed = gone.iter().peekable();
    let mut before = 0;
    for (at, row) in places.into_iter().zip(changed) {
        match at {
            Ok(position) => rows[position] = row,
            Err(position) => {
                while removed.next_if(|&&gone| gone < position).is_some() {
                    before += 1;
                }
                inserted.push((position - before, row));
            }
        }
    }
    if !gone.is_empty() {
        let (mut index, mut removed) = (0, gone.iter().peekable());
        rows.retain(|_| {
            let kept = removed.next_if(|&&gone| gone == index).is_none();
            index += 1;
            kept
        });
    }
    if !inserted.is_empty() {
        let (mut read, holes) = (rows.len(), inserted.len());
        allocation::resize_default(&mut rows, allocation::add(read, holes)?)?;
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
    }
    Ok(rows)
}

pub fn merge_changes<T: RowCodec>(
    rows: Vec<T>,
    changed: Vec<T>,
    deleted: &[u128],
) -> io::Result<Vec<T>> {
    let mut out = allocation::vec(allocation::add(rows.len(), changed.len())?)?;
    let mut changed = changed.into_iter().peekable();
    let mut deleted = deleted.iter().peekable();
    for row in rows {
        let key = row.key();
        while let Some(change) = changed.next_if(|change| change.key() < key) {
            out.push(change);
        }
        if deleted.peek().is_some_and(|deleted| **deleted < key) {
            return Err(invalid("row changes delete an absent key"));
        }
        if deleted.next_if(|deleted| **deleted == key).is_some() {
            continue;
        }
        out.push(changed.next_if(|change| change.key() == key).unwrap_or(row));
    }
    out.extend(changed);
    if deleted.next().is_some() {
        return Err(invalid("row changes delete an absent key"));
    }
    Ok(out)
}

fn endpoint_check<T: Row + Fields>(key: u128, mask: u64, replace: bool) -> io::Result<()> {
    if T::KEY_BITS < 128 && key >> T::KEY_BITS != 0 {
        return Err(invalid("endpoint key exceeds table width"));
    }
    let full = crate::kit::checkpoint::endpoint::full_mask(T::SCHEMA.len());
    if mask == 0 || mask & !full != 0 {
        return Err(invalid("endpoint field mask is empty or has unknown bits"));
    }
    if replace && mask != full {
        return Err(invalid("endpoint insertion requires every field"));
    }
    Ok(())
}

pub fn endpoint_apply<T: Row + Fields>(
    previous: Vec<T>,
    rows: Vec<T>,
    edits: Vec<Edit>,
    deleted: &[u128],
) -> io::Result<Vec<T>> {
    if rows.len() != edits.len() {
        return Err(invalid("endpoint row and edit counts differ"));
    }
    if deleted.windows(2).any(|pair| pair[0] >= pair[1]) {
        return Err(invalid(
            "endpoint deleted keys must be unique and ascending",
        ));
    }
    for &key in deleted {
        if T::KEY_BITS < 128 && key >> T::KEY_BITS != 0 {
            return Err(invalid("endpoint deleted key exceeds table width"));
        }
    }
    if edits.windows(2).any(|pair| pair[0].key >= pair[1].key) {
        return Err(invalid("endpoint keys must be unique and ascending"));
    }
    if deleted.is_empty() && edits.iter().all(|edit| !edit.replace) {
        let mut previous = previous;
        let mut from = 0;
        for (next, edit) in rows.into_iter().zip(edits) {
            endpoint_check::<T>(edit.key, edit.mask, edit.replace)?;
            let at = from + previous[from..].partition_point(|row| row.key() < edit.key);
            let row = previous
                .get_mut(at)
                .filter(|row| row.key() == edit.key)
                .ok_or_else(|| invalid("endpoint patch has no row baseline"))?;
            row.install_endpoint_fields(next, edit.mask)?;
            row.check_key_fields()?;
            if row.key() != edit.key {
                return Err(invalid("endpoint row key differs from edit key"));
            }
            from = at + 1;
        }
        return Ok(previous);
    }
    let capacity = allocation::add(previous.len(), edits.len())?;
    let mut result = allocation::vec(capacity)?;
    let mut before = previous.into_iter().peekable();
    let mut removed = 0;
    for (next, edit) in rows.into_iter().zip(edits) {
        endpoint_check::<T>(edit.key, edit.mask, edit.replace)?;
        if deleted.binary_search(&edit.key).is_ok() {
            return Err(invalid("endpoint changed and deleted keys overlap"));
        }
        while before.peek().is_some_and(|row| row.key() < edit.key) {
            let row = before.next().unwrap();
            if deleted.binary_search(&row.key()).is_err() {
                result.push(row);
            } else {
                removed += 1;
            }
        }
        let old = if before.peek().is_some_and(|row| row.key() == edit.key) {
            before.next()
        } else {
            None
        };
        let row = if edit.replace {
            next
        } else {
            let mut row = old.ok_or_else(|| invalid("endpoint patch has no row baseline"))?;
            row.install_endpoint_fields(next, edit.mask)?;
            row
        };
        row.check_key_fields()?;
        if row.key() != edit.key {
            return Err(invalid("endpoint row key differs from edit key"));
        }
        result.push(row);
    }
    for row in before {
        if deleted.binary_search(&row.key()).is_err() {
            result.push(row);
        } else {
            removed += 1;
        }
    }
    if removed != deleted.len() {
        return Err(invalid("endpoint deletes an absent key"));
    }
    Ok(result)
}
