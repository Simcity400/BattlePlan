// Stands behind blood/parity/R4/script.rs in one file (reference.py puts them together) and uses its `entries` and `empty`.
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

struct TakenTable {
    spec: TableSpec,
    standings: Vec<(i32, Standing)>,
    keys: Vec<u128>,
    columns: Vec<Vec<(i32, u32, OwnedCell)>>,
    log: Vec<(i32, u128, Vec<OwnedCell>)>,
    amendments: Vec<(i32, u64, u16, OwnedCell)>,
}

struct Taken {
    run: RunId,
    start: RunStart,
    through: i32,
    words: Vec<String>,
    tables: Vec<TakenTable>,
}

fn events_from(file: &RecordingFile, dir: &RunDir, table: usize, column: usize, from: i32, through: i32) -> Res<Vec<(i32, u32, OwnedCell)>> {
    let all = entries(file, dir, table, column)?;
    let mut state = BTreeMap::new();
    let mut later = Vec::new();
    let mut is_first = true;
    for (at, entry) in all.iter().enumerate() {
        if entry.first > through {
            break;
        }
        if all.get(at + 1).is_some_and(|next| next.first <= from) {
            continue;
        }
        let epoch = file.epoch(entry, ALL_CHUNKS)?;
        if is_first {
            for row in 0..epoch.snapshot.len() as u32 {
                state.insert(row, epoch.snapshot_cell(row).owned());
            }
            is_first = false;
        }
        for change in 0..epoch.changes.len() {
            let (hour, row, cell) = epoch.change(change);
            if hour <= from {
                state.insert(row, cell.owned());
            } else if hour <= through {
                later.push((hour, row, cell.owned()));
            }
        }
    }
    later.sort_by_key(|&(hour, row, _)| (hour, row));
    let mut list: Vec<_> = state.into_iter().filter(|(_, cell)| *cell != OwnedCell::Absent).map(|(row, cell)| (from, row, cell)).collect();
    list.append(&mut later);
    Ok(list)
}

fn taken(file: &RecordingFile, run: u32, from: Option<i32>, through: Option<i32>) -> Res<Taken> {
    let dir = file.run_dir(RunId(run))?;
    let first = from.unwrap_or(dir.start.first).max(dir.start.first);
    let through = through.unwrap_or(dir.through).min(dir.through);
    if first > through {
        return Err(format!("run {run} has the hours {} to {}", dir.start.first, dir.through).into());
    }
    let mut start = dir.start.clone();
    if first != start.first {
        start = RunStart { first, reason: StartReason::Start, join: None, candidates: Vec::new(), branch: start.branch, loaded: None };
    }
    let lexicon = file.lexicon(&dir)?;
    let words = (0..lexicon.len() as u32).map(|at| lexicon.get(StringId(at)).expect("a word").to_owned()).collect();
    let mut tables = Vec::new();
    for (at, table) in dir.tables.iter().enumerate() {
        let mut standings: Vec<(i32, Standing)> = Vec::new();
        for &(hour, standing) in table.standings.runs() {
            if hour <= first {
                standings = vec![(first, standing)];
            } else if hour <= through {
                standings.push((hour, standing));
            }
        }
        let mut out = TakenTable { spec: table.spec.clone(), standings, keys: Vec::new(), columns: Vec::new(), log: Vec::new(), amendments: Vec::new() };
        if table.spec.shape == Shape::Log {
            let mut dropped = 0u64;
            for block in &table.log_blocks {
                let block = file.log_rows(block)?;
                for row in 0..block.rows() {
                    if block.born[row] < first {
                        dropped += 1;
                    } else if block.born[row] <= through {
                        out.log.push((block.born[row], block.keys[row], (0..block.fields.len()).map(|field| block.cell(row, field).owned()).collect()));
                    }
                }
            }
            let kinds: Vec<ColumnKind> = table.spec.columns.iter().map(|column| column.kind).collect();
            for block in &table.amendments {
                let block = file.amendments(block, &kinds)?;
                for i in 0..block.len() {
                    if block.hours[i] >= first && block.hours[i] <= through && block.rows[i] >= dropped {
                        out.amendments.push((block.hours[i], block.rows[i] - dropped, block.fields[i], block.cell(i).owned()));
                    }
                }
            }
        } else {
            out.keys = file.keys(table)?.into_keys();
            out.columns = (0..table.columns.len()).map(|column| events_from(file, &dir, at, column, first, through)).collect::<Res<_>>()?;
        }
        tables.push(out);
    }
    Ok(Taken { run: RunId(run), start, through, words, tables })
}

type Changes = BTreeMap<(usize, u32), Vec<(usize, OwnedCell)>>;

fn write(file: &RecordingFile, taken: &Taken, hour_of_changes: i32, changes: &Changes, swaps: &[(Vec<u8>, Vec<u8>)]) -> Res<Vec<u8>> {
    let mut out = FileWriter::create(empty())?;
    out.set_parallel_compression(false);
    for form in &file.root().forms {
        out.form(form.clone());
    }
    out.copy_facts(file)?;
    for mut chunk in recording_writer::records::read(file)? {
        for (old, new) in swaps {
            let mut at = 0;
            while at + old.len() <= chunk.len() {
                if chunk[at..at + old.len()] == old[..] {
                    chunk[at..at + old.len()].copy_from_slice(new);
                    at += old.len();
                } else {
                    at += 1;
                }
            }
        }
        recording_writer::records::append(&mut out, &chunk)?;
    }
    for (name, extent) in &file.root().named {
        if ![recording_writer::records::RECORDS, cycle::SETTLED, cycle::PENDING, recording_format::writer::tighten::TIGHT].contains(&name.as_str()) {
            out.copy_named_raw(file, name, extent)?;
        }
    }
    let run = taken.run;
    out.begin_run(run, taken.start.clone())?;
    let held = out.run(run).expect("a run");
    let places: Vec<u32> = taken.tables.iter().map(|table| held.declare(table.spec.clone())).collect();
    for word in &taken.words {
        held.lexicon().id(word);
    }
    struct State {
        next: Vec<usize>,
        standing: usize,
        cells: Vec<BTreeMap<u32, OwnedCell>>,
        rows: BTreeMap<u32, u32>,
        amended: usize,
    }
    let mut states: Vec<State> =
        taken.tables.iter().map(|table| State { next: vec![0; table.columns.len().max(1)], standing: 0, cells: vec![BTreeMap::new(); table.columns.len()], rows: BTreeMap::new(), amended: 0 }).collect();
    for hour in taken.start.first..=taken.through {
        for (at, table) in taken.tables.iter().enumerate() {
            let state = &mut states[at];
            let held = out.run(run).expect("a run");
            while let Some(&(_, standing)) = table.standings.get(state.standing).filter(|one| one.0 == hour) {
                match held.state(places[at]) {
                    Some(table) => table.standing(standing),
                    None => held.log(places[at]).expect("a log").standing(standing),
                }
                state.standing += 1;
            }
            if table.spec.shape == Shape::Log {
                let log = held.log(places[at]).expect("a log");
                while let Some((_, key, cells)) = table.log.get(state.next[0]).filter(|row| row.0 == hour) {
                    let mut cells = cells.clone();
                    for (field, cell) in changes.get(&(at, state.next[0] as u32)).into_iter().flatten() {
                        cells[*field] = cell.clone();
                    }
                    log.born(*key, &cells.iter().map(OwnedCell::as_cell).collect::<Vec<_>>());
                    state.next[0] += 1;
                }
                while let Some((_, row, field, cell)) = table.amendments.get(state.amended).filter(|change| change.0 == hour) {
                    log.amend(*row, *field, cell.as_cell());
                    state.amended += 1;
                }
                continue;
            }
            let put = held.state(places[at]).expect("a state table");
            let mut replaced = Vec::new();
            while let Some((_, row, cell)) = table.columns[0].get(state.next[0]).filter(|event| event.0 == hour) {
                let was = state.cells[0].contains_key(row);
                if was {
                    put.died(state.rows[row]);
                }
                if *cell == OwnedCell::Absent {
                    state.cells[0].remove(row);
                } else {
                    let placed = put.born_for_fill(table.keys[*row as usize]);
                    state.rows.insert(*row, placed);
                    state.cells[0].insert(*row, cell.clone());
                    if was {
                        replaced.push(*row);
                    }
                }
                state.next[0] += 1;
            }
            for column in 1..table.columns.len() {
                let mut changed = replaced.clone();
                while let Some((_, row, cell)) = table.columns[column].get(state.next[column]).filter(|event| event.0 == hour) {
                    state.cells[column].insert(*row, cell.clone());
                    changed.push(*row);
                    state.next[column] += 1;
                }
                if hour == hour_of_changes {
                    for (&(_, row), cells) in changes.range((at, 0)..=(at, u32::MAX)) {
                        for (_, cell) in cells.iter().filter(|one| one.0 == column) {
                            state.cells[column].insert(row, cell.clone());
                            changed.push(row);
                        }
                    }
                }
                changed.sort_unstable();
                changed.dedup();
                for row in changed {
                    if !state.cells[0].contains_key(&row) {
                        continue;
                    }
                    let Some(cell) = state.cells[column].get(&row).map(OwnedCell::as_cell) else { continue };
                    let placed = state.rows[&row];
                    match (table.spec.columns[column].field, cell) {
                        (Field::Read, Cell::Value(Value::Number(was))) => put.read(placed, was != 0),
                        (Field::Slot, Cell::Value(Value::Number(slot))) => put.slot(placed, slot as u32),
                        (Field::Value(value), cell) => put.set(placed, value, cell),
                        _ => {}
                    }
                }
            }
            if hour == taken.start.first {
                out.settle_whole_table(run, places[at], hour)?;
            }
        }
        out.end_hour(run, hour)?;
    }
    out.finish_run(run)?;
    Ok(out.into_sink().all())
}

fn held_at(table: &TakenTable, column: usize, hour: i32) -> BTreeMap<u32, OwnedCell> {
    let mut out = BTreeMap::new();
    for (_, row, cell) in table.columns[column].iter().take_while(|event| event.0 <= hour) {
        if *cell == OwnedCell::Absent {
            out.remove(row);
        } else {
            out.insert(*row, cell.clone());
        }
    }
    out
}

// The same cell with another value of the same kind: a number one higher, a yes for a no, one byte or one item changed.
fn other(kind: replay_data::kit::rows::Kind, cell: &OwnedCell, seed: u64) -> Option<OwnedCell> {
    use replay_data::kit::rows::Kind;
    Some(match (cell, kind) {
        (OwnedCell::Number(number), Kind::Bool) => OwnedCell::Number(1 - number),
        (OwnedCell::Number(number), _) => OwnedCell::Number(if *number == 0 || number % 2 == 0 || *number == 255 { number.wrapping_add(if *number == 255 { -1 } else { 1 }) } else { number - 1 }),
        (OwnedCell::Bytes(bytes), Kind::Opaque) if !bytes.is_empty() => {
            let mut bytes = bytes.clone();
            let at = (seed.wrapping_mul(7_919) % bytes.len() as u64) as usize;
            bytes[at] ^= 1;
            OwnedCell::Bytes(bytes)
        }
        (OwnedCell::Bytes(bytes), _) if !bytes.is_empty() => {
            let width = match kind {
                Kind::U32List => 4,
                Kind::U64List => 8,
                _ => 1,
            };
            let mut bytes = bytes.clone();
            let at = (seed % (bytes.len() / width) as u64) as usize * width;
            bytes[at] ^= 1;
            OwnedCell::Bytes(bytes)
        }
        _ => return None,
    })
}

fn chosen(table: &TakenTable, id: replay_data::rows::TableId, hour: i32, seed: u64) -> Vec<(u32, usize, u128, u16, OwnedCell, OwnedCell)> {
    let schema = id.schema();
    let mut out = Vec::new();
    if table.spec.shape == Shape::Log {
        let rows: Vec<usize> = (0..table.log.len()).filter(|&at| table.log[at].0 <= hour).collect();
        for field in 0..schema.len() {
            let held: Vec<usize> = rows.iter().copied().filter(|&at| other(schema[field], &table.log[at].2[field], seed).is_some()).collect();
            if held.is_empty() {
                continue;
            }
            let at = held[(seed.wrapping_mul(31).wrapping_add(field as u64 * 7) % held.len() as u64) as usize];
            let was = &table.log[at].2[field];
            out.push((at as u32, field, table.log[at].1, field as u16, was.clone(), other(schema[field], was, seed).expect("another value")));
        }
        return out;
    }
    let alive = held_at(table, 0, hour);
    let mut used = BTreeSet::new();
    for column in 1..table.columns.len() {
        let Field::Value(field) = table.spec.columns[column].field else { continue };
        let kind = schema[usize::from(field)];
        let held: Vec<(u32, OwnedCell)> = held_at(table, column, hour).into_iter().filter(|(row, cell)| alive.contains_key(row) && other(kind, cell, seed).is_some()).collect();
        if held.is_empty() {
            continue;
        }
        let from = seed.wrapping_mul(2_654_435_761).wrapping_add(u64::from(field) * 101) % held.len() as u64;
        let pick = (0..held.len() as u64).map(|more| &held[((from + more) % held.len() as u64) as usize]).find(|(row, _)| !used.contains(row)).unwrap_or(&held[from as usize]);
        used.insert(pick.0);
        out.push((pick.0, column, table.keys[pick.0 as usize], field, pick.1.clone(), other(kind, &pick.1, seed).expect("another value")));
    }
    out
}

fn shown(cell: &OwnedCell) -> String {
    match cell {
        OwnedCell::Number(number) => number.to_string(),
        OwnedCell::Bytes(bytes) => bytes.iter().take(24).fold(String::from("x"), |mut out, byte| {
            let _ = write!(out, "{byte:02x}");
            out
        }),
        _ => "none".to_owned(),
    }
}

fn hex(text: &str) -> Vec<u8> {
    (0..text.len() / 2).map(|at| u8::from_str_radix(&text[2 * at..2 * at + 2], 16).expect("hex")).collect()
}

/// runs RECORDING 0                                             the hours of each run
/// tables RECORDING RUN HOUR                                   the rows of each table then
/// cut RECORDING RUN FROM THROUGH OUT [OLD=NEW ..]             only these hours, a run that begins with FROM
/// change RECORDING RUN FROM HOUR LIST OUTFOLDER [OLD=NEW ..]  a copy for each line of LIST: NAME SEED TABLE ..; one cell of each column of these tables is another one from HOUR on.
///                                                             OUTFOLDER/changes.tsv says which. OLD=NEW: bytes in hex, as long as each other, exchanged in the records of the sessions
fn main() -> Res<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let file = RecordingFile::open(Arc::new(std::fs::read(&args[1])?) as Arc<dyn ReadAt + Send + Sync>)?;
    let run: u32 = args[2].parse()?;
    let swaps: Vec<(Vec<u8>, Vec<u8>)> = args.iter().filter_map(|arg| arg.split_once('=')).map(|(old, new)| (hex(old), hex(new))).collect();
    let id_of = |table: &TakenTable| match table.spec.table {
        TableId::Recorded(id) => replay_data::rows::TableId::ALL.into_iter().find(|one| *one as u16 == id),
        _ => None,
    };
    match args[0].as_str() {
        "runs" => {
            for held in file.runs() {
                let dir = file.run_dir(held.run)?;
                println!("{}\t{}\t{}\t{:?}", held.run.0, dir.start.first, dir.through, dir.start);
            }
        }
        "tables" => {
            let hour: i32 = args[3].parse()?;
            let taken = taken(&file, run, Some(hour), Some(hour))?;
            for table in &taken.tables {
                let Some(id) = id_of(table) else { continue };
                let rows = if table.spec.shape == Shape::Log { table.log.len() } else { held_at(table, 0, hour).len() };
                println!("{id:?}\t{rows}\t{}\t{:?}", id.schema().len(), table.standings.last());
            }
        }
        "cut" => {
            let taken = taken(&file, run, Some(args[3].parse()?), Some(args[4].parse()?))?;
            std::fs::write(&args[5], write(&file, &taken, i32::MIN, &Changes::new(), &swaps)?)?;
        }
        "change" => {
            let hour: i32 = args[4].parse()?;
            let taken = taken(&file, run, Some(args[3].parse()?), Some(hour))?;
            let mut log = String::new();
            for line in std::fs::read_to_string(&args[5])?.lines() {
                let words: Vec<&str> = line.split_whitespace().collect();
                let seed: u64 = words[1].parse()?;
                let mut changes = Changes::new();
                for (at, table) in taken.tables.iter().enumerate() {
                    let Some(id) = id_of(table) else { continue };
                    let name = format!("{id:?}");
                    if !words[2..].contains(&name.as_str()) {
                        continue;
                    }
                    for (row, column, key, field, was, new) in chosen(table, id, hour, seed) {
                        writeln!(log, "{}\t{name}\t{field}\t{key:x}\t{}\t{}", words[0], shown(&was), shown(&new))?;
                        changes.entry((at, row)).or_default().push((column, new));
                    }
                }
                std::fs::write(format!("{}/{}.battleplan", args[6], words[0]), write(&file, &taken, hour, &changes, &swaps)?)?;
            }
            std::fs::write(format!("{}/changes.tsv", args[6]), log)?;
        }
        other => return Err(format!("unknown command {other}").into()),
    }
    Ok(())
}
