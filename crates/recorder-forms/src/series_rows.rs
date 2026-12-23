use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap};
use std::io;
use std::mem::{Discriminant, discriminant};
use std::sync::Arc;

use dataset::fold::Seed;
use dataset::level::{Held, Population, RECORDED};
use dataset::stream::{Dark, Decoder};
use dataset::{Facts, Instance, Registration, fold};
use recording::{At, Cell, ColumnId, Field, Generation, Line, Moves, Reader, Refusal, RunId, Standing, Stood, TableId};
use replay_columnar::manifest::Status;
use replay_columnar::store::Store;
use replay_data::rows::TableId as RecordedTable;

use crate::back::{NOT_ASSEMBLED, Took, Work, apply_move_cell, ask_tables, fill, refused, store, took};
use crate::drive::{Driver, Folding, GAP};
use crate::windows::Timeline;

const CHUNK_HOURS: i32 = 2048;

struct Piece {
    first: i32,
    last: i32,
    run: Option<RunId>,
    kinds: Vec<Option<Discriminant<Standing>>>,
}

fn run_of(stood: &Stood) -> Option<RunId> {
    match stood {
        Stood::Held { run, .. } | Stood::NotHeld { run } => Some(*run),
        Stood::Gap(_) => None,
    }
}

fn kind_of(stood: &Stood) -> Option<Discriminant<Standing>> {
    match stood {
        Stood::Held { standing, .. } => Some(discriminant(standing)),
        Stood::NotHeld { .. } | Stood::Gap(_) => None,
    }
}

fn readable(stood: &Stood) -> bool {
    matches!(stood, Stood::Held { standing: Standing::Complete | Standing::Truncated { .. }, .. })
}

fn pieces_of(standings: &[recording::Standings], over_a_period: bool) -> Vec<Piece> {
    let mut at = vec![0usize; standings.len()];
    let mut out: Vec<Piece> = Vec::new();
    loop {
        let mut held = Vec::with_capacity(standings.len());
        for (table, &at) in standings.iter().zip(&at) {
            let Some(run) = table.runs.get(at) else { return out };
            held.push(run);
        }
        let Some(first) = held.iter().map(|run| run.first).max() else { return out };
        let Some(last) = held.iter().map(|run| run.last).min() else { return out };
        if first <= last {
            let run = held.iter().map(|run| run_of(&run.stood)).collect::<Option<Vec<_>>>().and_then(|runs| runs.first().copied());
            let kinds = if over_a_period && run.is_some() { held.iter().map(|run| kind_of(&run.stood)).collect() } else { Vec::new() };
            match out.last_mut() {
                Some(before) if before.last.checked_add(1) == Some(first) && before.run == run && before.kinds == kinds => before.last = last,
                _ => out.push(Piece { first, last, run, kinds }),
            }
        }
        for (at, run) in at.iter_mut().zip(&held) {
            *at += usize::from(run.last == last);
        }
    }
}

enum ChunkOut {
    Gap(i32),
    Data { first: i32, initial: BTreeMap<u64, Held>, deltas: Vec<(i32, Vec<(u64, Held)>)> },
}

fn drain_series(fold: &mut Folding, decoder: &mut Decoder, population: &mut Population, bytes: &mut Vec<u8>, hour: i32, first: bool) -> Result<Vec<(u64, Held)>, String> {
    bytes.clear();
    match fold {
        Folding::Chain(chain) => {
            let Some(series) = chain.series() else {
                return Err("dataset holds no series output".to_owned());
            };
            if first {
                series.seed(bytes);
            } else {
                series.take(bytes);
            }
        }
        Folding::Stream(stream) => {
            if first {
                stream.seed(bytes);
            } else {
                stream.take(bytes);
            }
        }
        Folding::Frozen { .. } | Folding::Off => return Ok(Vec::new()),
    }
    let records = decoder.hour(hour, bytes).map_err(|e| format!("series decode failed at hour {hour}: {e:?}"))?;
    Ok(population.hour(hour, &records))
}

type Tables = Vec<(RecordedTable, Vec<usize>, bool)>;

fn looks_back(registration: Registration, instance: &Instance, fold: &Folding) -> Result<(i32, bool), Refusal> {
    match (fold.reach(), registration.seed()) {
        (Some(reach), _) => Ok((i32::try_from(reach).unwrap_or(i32::MAX), true)),
        (None, Seed::Hour) => Ok((0, false)),
        (None, Seed::HourBefore) => Ok((1, false)),
        (None, _) => Err(refused(NOT_ASSEMBLED, format!("{instance} is made of earlier hours and does not say how many"))),
    }
}

fn series_tables(registration: Registration, fold: &Folding, facts: &Facts) -> Tables {
    let chosen = match fold {
        Folding::Chain(fold) => fold.series_inputs(),
        _ => None,
    };
    let Some(chosen) = chosen else {
        return Driver::new_serial(&[registration], facts).tables().to_vec();
    };
    let mut tables: Tables = Vec::with_capacity(chosen.len());
    for input in chosen.iter().map(|&at| &registration.inputs()[at]) {
        let columns = input.columns.iter().map(|name| fold::column(input.table, name));
        match tables.iter_mut().find(|(table, ..)| *table == input.table) {
            Some((_, held, keyed)) => {
                held.extend(columns);
                *keyed |= input.keyed;
            }
            None => tables.push((input.table, columns.collect(), input.keyed)),
        }
    }
    for (_, columns, _) in &mut tables {
        columns.sort_unstable();
        columns.dedup();
    }
    tables
}

struct Event {
    hour: i32,
    table: usize,
    column: Option<usize>,
    key: u128,
    cell: Cell<'static>,
}

struct Load<'r> {
    hour: i32,
    table: usize,
    took: Took<'r>,
}

fn load(store: &mut Store, (table, columns, _): &(RecordedTable, Vec<usize>, bool), took: &Took<'_>, placed: &mut HashMap<u128, u32>, first: bool) -> io::Result<()> {
    let index = table.index();
    for (_, slot) in placed.drain() {
        store.table(index)?.delete(slot)?;
    }
    let mut work = Work::default();
    fill(store, index, columns, took, &mut Vec::new(), first, &mut work)?;
    if let Some(state) = store.table_state(index) {
        placed.extend(state.live().ones().filter_map(|slot| Some((state.key(slot)?, slot))));
    }
    Ok(())
}

fn apply(store: &mut Store, index: usize, event: &Event, placed: &mut HashMap<u128, u32>) -> io::Result<()> {
    match event.column {
        None if matches!(event.cell, Cell::Absent) => {
            if let Some(slot) = placed.remove(&event.key) {
                store.table(index)?.delete(slot)?;
            }
        }
        None => {
            if let Entry::Vacant(place) = placed.entry(event.key) {
                place.insert(store.table(index)?.insert(event.key)?);
            }
        }
        Some(column) => {
            if let Some(&slot) = placed.get(&event.key) {
                let kind = store.kinds(index)[column];
                apply_move_cell(store, index, column, kind, slot, &event.cell)?;
            }
        }
    }
    Ok(())
}

struct Following<'a> {
    tables: &'a Tables,
    store: Store,
    driver: Driver,
    fold: Folding,
    decoder: Decoder,
    population: Population,
    bytes: Vec<u8>,
    emit_first: i32,
    initial: Option<BTreeMap<u64, Held>>,
    deltas: Vec<(i32, Vec<(u64, Held)>)>,
}

impl Following<'_> {
    fn wake(&self, after: i32, through: i32) -> Option<i32> {
        let own = self.fold.next_wake().filter(|&wake| wake != i32::MIN && wake > after && wake <= through);
        own.into_iter().chain(self.driver.next_identity(after, through)).min()
    }

    fn begin(&mut self, hour: i32) -> io::Result<()> {
        self.store.begin_hour(hour, &[])?;
        for (table, ..) in self.tables {
            if let Some(status) = self.store.table_state(table.index()).map(|state| state.status()).filter(|status| matches!(status, Status::Complete | Status::Truncated { .. })) {
                self.store.status(table.index(), status, false, None, false)?;
            }
        }
        Ok(())
    }

    fn fold(&mut self, hour: i32, first: bool) -> Result<(), Refusal> {
        if self.initial.is_none() && hour > self.emit_first && !first {
            self.initial = Some(self.population.state.clone());
        }
        self.store.settle();
        self.driver.hour(hour, first, &self.store, &mut [&mut self.fold]).map_err(assembled)?;
        let changes = drain_series(&mut self.fold, &mut self.decoder, &mut self.population, &mut self.bytes, hour, first).map_err(|why| refused(NOT_ASSEMBLED, why))?;
        if hour >= self.emit_first {
            if self.initial.is_none() {
                self.initial = Some(self.population.state.clone());
            } else if !changes.is_empty() {
                self.deltas.push((hour, changes));
            }
        }
        Ok(())
    }
}

fn assembled(err: io::Error) -> Refusal {
    refused(NOT_ASSEMBLED, format!("series window could not assemble: {err}"))
}

#[expect(clippy::too_many_arguments, reason = "chunk evaluation requires reader, line, generation, dataset, facts, bounds and cancellation token")]
fn run_chunk(
    reader: &Reader,
    line: &Line,
    generation: &Generation,
    registration: Registration,
    instance: &Instance,
    facts: &Facts,
    first: i32,
    emit_first: i32,
    last: i32,
    (tables, standings): (&Tables, &[recording::Standings]),
    expected: u64,
) -> Result<Option<ChunkOut>, Refusal> {
    if generation.load() != expected {
        return Ok(None);
    }
    let at = |hour: i32| At { revision: reader.revision(), line: line.id, hour };
    let driver = Driver::new_serial(&[registration], facts);
    let mut fold = Folding::open(registration, instance, facts);
    fold.set_series_only();
    let mut batch = reader.batch(generation);
    batch.follow(recording::Follow::Own);
    let (mut asked, mut moving) = (Vec::new(), Vec::new());
    for (table, (spec, standings)) in tables.iter().zip(standings).enumerate() {
        let runs = &standings.runs[standings.runs.partition_point(|run| run.last < first)..];
        for run in runs.iter().take_while(|run| run.first <= last) {
            let (from, through) = (run.first.max(first), run.last.min(last));
            asked.push((from, table, ask_tables(&mut batch, &at(from), std::slice::from_ref(spec))));
            if from == through || !readable(&run.stood) {
                continue;
            }
            for column in std::iter::once(None).chain(spec.1.iter().copied().map(Some)) {
                let field = column.map_or(Field::Alive, |column| Field::Value(column as u16));
                moving.push((table, column, batch.moves(&at(from), &at(through), ColumnId { table: TableId::from(spec.0), field })));
            }
        }
    }
    let mut answers = batch.run(None);
    if generation.load() != expected {
        return Ok(None);
    }
    let mut loads: Vec<Load<'_>> = Vec::with_capacity(asked.len());
    for (hour, table, asks) in asked {
        loads.extend(took(&mut answers, asks)?.into_iter().map(|took| Load { hour, table, took }));
    }
    loads.sort_by_key(|load| load.hour);
    let mut events: Vec<Event> = Vec::new();
    for (table, column, slot) in moving {
        match answers.take(slot)? {
            Moves::Set(set) => events.extend(set.into_iter().map(|(hour, key, cell)| Event { hour, table, column, key, cell })),
            Moves::Whole(why) => return Err(refused(NOT_ASSEMBLED, format!("{instance}: {:?} between hours {first} and {last} is not told change by change: {why:?}", tables[table].0))),
        }
    }
    events.sort_unstable_by_key(|event| (event.hour, event.table, event.column.is_some(), event.key));

    let mut store = store().map_err(assembled)?;
    store.begin_run(first);
    for table in driver.keyed() {
        store.index(table.index());
    }
    let mut placed: Vec<HashMap<u128, u32>> = tables.iter().map(|_| HashMap::new()).collect();
    let mut following = Following { tables, store, driver, fold, decoder: Decoder::default(), population: Population::default(), bytes: Vec::new(), emit_first, initial: None, deltas: Vec::new() };
    following.store.begin_hour(first, &[]).map_err(assembled)?;
    let mut loads = loads.into_iter().peekable();
    while let Some(next) = loads.next_if(|load| load.hour == first) {
        load(&mut following.store, &tables[next.table], &next.took, &mut placed[next.table], true).map_err(assembled)?;
    }
    following.fold(first, true)?;
    following.store.clear_run_first();

    let mut events = events.iter().peekable();
    let mut before = first;
    loop {
        let next = events.peek().map(|event| event.hour).into_iter().chain(loads.peek().map(|load| load.hour)).min();
        let until = next.map_or(last, |hour| hour - 1);
        while let Some(wake) = following.wake(before, until) {
            if generation.load() != expected {
                return Ok(None);
            }
            following.begin(wake).map_err(assembled)?;
            following.fold(wake, false)?;
            before = wake;
        }
        let Some(hour) = next else { break };
        if generation.load() != expected {
            return Ok(None);
        }
        following.begin(hour).map_err(assembled)?;
        while let Some(next) = loads.next_if(|load| load.hour == hour) {
            load(&mut following.store, &tables[next.table], &next.took, &mut placed[next.table], false).map_err(assembled)?;
        }
        while let Some(event) = events.next_if(|event| event.hour == hour) {
            apply(&mut following.store, tables[event.table].0.index(), event, &mut placed[event.table]).map_err(assembled)?;
        }
        following.fold(hour, false)?;
        before = hour;
    }
    Ok(Some(ChunkOut::Data { first: emit_first, initial: following.initial.unwrap_or(following.population.state), deltas: following.deltas }))
}

#[expect(clippy::too_many_arguments, reason = "live series windowing takes reader, line, generation, dataset, facts, hour bounds and expected generation")]
pub fn timeline(
    reader: &Reader,
    line: &Line,
    generation: &Generation,
    registration: Registration,
    instance: &Instance,
    facts: &Facts,
    from: i32,
    through: i32,
    expected: u64,
) -> Result<Option<Vec<(i32, Vec<(u64, Held)>)>>, Refusal> {
    if from > through {
        return Ok(Some(Vec::new()));
    }
    let head = line.stretches.first().map_or(from, |s| s.first);
    let fold = Folding::open(registration, instance, facts);
    let (look_back, over_a_period) = looks_back(registration, instance, &fold)?;
    let scan_from = if look_back > 0 { from.saturating_sub(look_back).max(head) } else { from };
    let tables = series_tables(registration, &fold, facts);
    let standings: Vec<recording::Standings> = {
        let mut batch = reader.batch(generation);
        let slots: Vec<_> = tables.iter().map(|&(table, ..)| batch.standings(line, TableId::from(table), scan_from..=through)).collect();
        let mut answers = batch.run(None);
        let mut out = Vec::with_capacity(slots.len());
        for slot in slots {
            out.push(answers.take(slot)?);
        }
        out
    };
    if generation.load() != expected {
        return Ok(None);
    }
    let threads = i32::try_from(job_priority::usable_processors()).unwrap_or(i32::MAX).max(1);
    let hours = CHUNK_HOURS.max((through - scan_from) / threads.saturating_mul(2));
    let mut tasks: Vec<(i32, i32, i32, bool)> = Vec::new();
    for piece in pieces_of(&standings, over_a_period).into_iter().filter(|piece| piece.last >= from) {
        let mut next = piece.first.max(from);
        if piece.run.is_none() {
            tasks.push((next, next, piece.last, false));
            continue;
        }
        while next <= piece.last {
            let end = next.saturating_add(hours - 1).min(piece.last);
            tasks.push((next.saturating_sub(look_back).max(piece.first), next, end, true));
            next = end + 1;
        }
    }

    let results: Vec<Result<Option<ChunkOut>, Refusal>> = reader.spread(tasks, |(seed, emit_first, last, read)| {
        if read { run_chunk(reader, line, generation, registration, instance, facts, seed, emit_first, last, (&tables, &standings), expected) } else { Ok(Some(ChunkOut::Gap(emit_first))) }
    });

    let mut out = Timeline::default();
    for res in results {
        let Some(chunk) = res? else {
            return Ok(None);
        };
        match chunk {
            ChunkOut::Gap(first) => {
                out.whole(first, BTreeMap::from([(RECORDED, Held::Dark(Dark::Gap(Arc::from(GAP))))]));
            }
            ChunkOut::Data { first, initial, deltas } => {
                out.whole(first, initial);
                for (h, ch) in deltas {
                    out.put(h, ch);
                }
            }
        }
    }
    Ok(Some(out.finish()))
}
