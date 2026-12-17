use scene_marks::Stamp;

use crate::model::{Cell, Log, RowKey, Table};

pub type At<'a, C> = (&'a Table<C>, usize);

pub fn at<'a>(t: &'a Table, hint: usize, key: &RowKey) -> Option<At<'a, Cell>> {
    match t.rows().get(hint) {
        Some(r) if r.key == *key => Some((t, hint)),
        _ => t.position(key).map(|i| (t, i)),
    }
}

pub type InLog<'a, C> = (&'a Log<C>, usize);

pub fn unchanged<C: PartialEq>(now: Option<At<'_, C>>, before: Option<At<'_, C>>, columns: Option<&[usize]>) -> bool {
    match (now, before) {
        (None, None) => true,
        (Some((a, i)), Some((b, j))) => match (a.rows().get(i), b.rows().get(j)) {
            (Some(x), Some(y)) => {
                x.key == y.key
                    && match columns {
                        None => x.cells == y.cells,
                        Some(cs) => cs.iter().all(|&c| x.cells.get(c) == y.cells.get(c)),
                    }
            }
            _ => false,
        },
        _ => false,
    }
}

pub fn logged_unchanged<C: PartialEq>(now: InLog<'_, C>, before: InLog<'_, C>) -> bool {
    match (now.0.row_at(now.1), before.0.row_at(before.1)) {
        (Some(x), Some(y)) => x.key == y.key && x.cells == y.cells,
        _ => false,
    }
}

pub fn row_stamp<C: PartialEq>(now: At<'_, C>, before: Option<(At<'_, C>, Stamp)>, columns: Option<&[usize]>, context: bool) -> Stamp {
    match before {
        Some((b, kept)) if context && unchanged(Some(now), Some(b), columns) => kept,
        _ => Stamp::fresh(),
    }
}
