use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use recording_line::{At, Generation};
use dataset::tenures::{Pieces, Tenure, Tenures, holder, merged, unnamed};
use recording::{Cell, ColumnId, Field, Hour, Key, Keys, Line, Reader, Refusal, RunId, Scalar, TableId};
use replay_data::rows::TableId as Recorded;

pub fn tenures(reader: &Reader, line: &Line) -> Tenures {
    match read(reader, line) {
        Ok(list) => Tenures::new(list),
        Err(why) => Tenures::unavailable(format!("The recording's holder history could not be read: {why}")),
    }
}

pub fn without_states(reader: &Reader, line: &Line) -> BTreeMap<u32, Vec<(Hour, Hour)>> {
    use recording::{Moves, Standing, Stood};
    use replay_data::rows::TerritoryTotalRow;

    let mut periods: BTreeMap<u32, Vec<(Hour, Hour)>> = BTreeMap::new();
    let (Some(head), Some(tail)) = (line.stretches.first(), line.stretches.last()) else { return periods };
    let table = Recorded::TerritoryTotals;
    let Ok(field) = u16::try_from(dataset::fold::column(table, "owned_states")) else { return periods };
    let column = ColumnId { table: TableId::from(table), field: Field::Value(field) };
    let at = |hour| At { revision: reader.revision(), line: line.id, hour };
    let generation = Generation::new(0);
    let mut batch = reader.batch(&generation);
    let asked = batch.standings(line, column.table, head.first..=tail.last);
    let Ok(standings) = batch.run(None).take(asked) else { return periods };
    for run in standings.runs {
        if !matches!(run.stood, Stood::Held { standing: Standing::Complete, .. }) {
            continue;
        }
        let mut batch = reader.batch(&generation);
        let start = batch.column(&at(run.first), column, Keys::All);
        let changes = batch.moves(&at(run.first), &at(run.last), column);
        let mut answers = batch.run(None);
        let (Ok(start), Ok(Moves::Set(changes))) = (answers.take(start), answers.take(changes)) else { continue };
        let mut record = |slot, first, last| {
            let spans = periods.entry(slot).or_default();
            if let Some((_, end)) = spans.last_mut().filter(|(_, end)| end.checked_add(1) == Some(first)) {
                *end = last;
            } else {
                spans.push((first, last));
            }
        };
        let mut zero = HashMap::new();
        let initial = start.values.iter().map(|(key, cell)| (run.first, key, cell));
        for (hour, key, cell) in initial.chain(changes) {
            let Ok(slot) = u32::try_from(key) else { continue };
            if slot == TerritoryTotalRow::WORLD {
                continue;
            }
            if matches!(cell, Cell::Value(value) if value.number() == Some(0)) {
                zero.entry(slot).or_insert(hour);
            } else if let Some(first) = zero.remove(&slot) && first < hour {
                record(slot, first, hour - 1);
            }
        }
        for (slot, first) in zero {
            record(slot, first, run.last);
        }
    }
    periods
}

pub fn refused(refusal: Refusal) -> String {
    match refusal {
        Refusal::Refused { name, detail } => format!("{name}: {detail}"),
        other => format!("{other:?}"),
    }
}

fn tag_column(table: Recorded) -> Result<ColumnId, String> {
    let at = u16::try_from(dataset::fold::column(table, "tag")).map_err(|_| format!("{table:?} has no tag column this build reads"))?;
    Ok(ColumnId { table: TableId::from(table), field: Field::Value(at) })
}

fn text(cell: Cell<'_>, empty: bool) -> Option<Arc<str>> {
    match cell {
        Cell::Value(Scalar::Bytes(bytes)) if empty || !bytes.is_empty() => Some(Arc::from(String::from_utf8_lossy(&bytes).as_ref())),
        _ => None,
    }
}

fn read(reader: &Reader, line: &Line) -> Result<Vec<Tenure>, String> {
    let (Some(head), Some(tail)) = (line.stretches.first(), line.stretches.last()) else { return Ok(Vec::new()) };
    let generation = Generation::new(0);
    let mut batch = reader.batch(&generation);
    let asked = batch.lifetimes(line, TableId::from(Recorded::TagHolders), head.first..=tail.last);
    let lives = batch.run(None).take(asked).map_err(refused)?;
    let mut ends: BTreeMap<RunId, Hour> = BTreeMap::new();
    let mut seen: BTreeMap<RunId, BTreeMap<u32, (Hour, Key)>> = BTreeMap::new();
    let mut held: Vec<(RunId, Key, Vec<(Hour, Hour)>)> = Vec::new();
    for lived in lives.stretches {
        let run = lived.stretch.run;
        let end = ends.entry(run).or_insert(lived.stretch.last);
        *end = (*end).max(lived.stretch.last);
        let numbers = seen.entry(run).or_default();
        for (key, spans) in lived.keys {
            let Some((number, _)) = holder(key) else { continue };
            if let Some(&(at, _)) = spans.first() {
                let earliest = numbers.entry(number).or_insert((at, key));
                if at < earliest.0 {
                    *earliest = (at, key);
                }
            }
            held.push((run, key, spans));
        }
    }
    let mut names: HashMap<RunId, HashMap<u32, Arc<str>>> = HashMap::with_capacity(ends.len());
    for (&run, &end) in &ends {
        names.insert(run, tag_names(reader, line, end, &seen[&run])?);
    }
    let mut pieces: Pieces = BTreeMap::new();
    for (run, key, spans) in held {
        let Some((number, slot)) = holder(key) else { continue };
        let tag = names[&run].get(&number).cloned().unwrap_or_else(|| unnamed(number));
        pieces.entry((slot, tag)).or_default().extend(spans);
    }
    Ok(merged(pieces))
}

fn tag_names(reader: &Reader, line: &Line, end: Hour, numbers: &BTreeMap<u32, (Hour, Key)>) -> Result<HashMap<u32, Arc<str>>, String> {
    let at = |hour: Hour| At { revision: reader.revision(), line: line.id, hour };
    let generation = Generation::new(0);
    let mut out = HashMap::with_capacity(numbers.len());
    let listed: Vec<Key> = numbers.keys().map(|&number| Key::from(number)).collect();
    let mut batch = reader.batch(&generation);
    let asked = batch.column(&at(end), tag_column(Recorded::TagNames)?, Keys::Listed(&listed));
    let mut answers = batch.run(None);
    let named = answers.take(asked).map_err(refused)?;
    let mut unnamed: BTreeMap<Hour, Vec<(u32, Key)>> = BTreeMap::new();
    for (&number, &(first, key)) in numbers {
        match text(named.values.get(Key::from(number)), true) {
            Some(tag) => {
                out.insert(number, tag);
            }
            None => unnamed.entry(first).or_default().push((number, key)),
        }
    }
    drop(named);
    drop(answers);
    if unnamed.is_empty() {
        return Ok(out);
    }
    let own = tag_column(Recorded::TagHolders)?;
    let keys: Vec<Vec<Key>> = unnamed.values().map(|held| held.iter().map(|&(_, key)| key).collect()).collect();
    let mut batch = reader.batch(&generation);
    let asked: Vec<_> = unnamed.keys().zip(&keys).map(|(&hour, keys)| batch.column(&at(hour), own, Keys::Listed(keys))).collect();
    let mut answers = batch.run(None);
    for (slot, held) in asked.into_iter().zip(unnamed.values()) {
        let column = answers.take(slot).map_err(refused)?;
        for &(number, key) in held {
            if let Some(tag) = text(column.values.get(key), false) {
                out.insert(number, tag);
            }
        }
    }
    Ok(out)
}
