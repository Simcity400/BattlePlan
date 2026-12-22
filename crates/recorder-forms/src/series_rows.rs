use std::collections::{BTreeMap, HashMap};
use std::io;
use std::sync::Arc;

use dataset::level::{Held, Population, RECORDED};
use dataset::stream::{Dark, Decoder};
use dataset::{Facts, Instance, Registration, fold};
use recording::{At, Cell, ColumnId, Field, Generation, Line, Moves, Reader, Refusal, RunId, Standing, Stood, TableId};
use replay_columnar::manifest::Status;
use replay_data::rows::TableId as RecordedTable;

use crate::back::{NOT_ASSEMBLED, Work, apply_move_cell, ask_tables, fill, refused, store, took};
use crate::drive::{Driver, Folding, GAP};
use crate::windows::Timeline;

const CHUNK_HOURS: i32 = 2048;

#[derive(Clone, Debug, PartialEq, Eq)]
enum PieceKind {
    Gap,
    Read(RunId, Vec<u8>),
}

struct Piece {
    first: i32,
    last: i32,
    kind: PieceKind,
}

fn standing_tag(stood: &Stood) -> Option<u8> {
    match stood {
        Stood::Gap(_) => None,
        Stood::NotHeld { .. } => Some(1),
        Stood::Held { standing, .. } => Some(match standing {
            Standing::Complete => 2,
            Standing::Truncated { .. } => 3,
            Standing::NotRecorded(_) => 4,
            Standing::Unavailable(_) => 5,
            Standing::Withheld(_) => 6,
        }),
    }
}

fn standing_run(stood: &Stood) -> Option<RunId> {
    match stood {
        Stood::Held { run, .. } | Stood::NotHeld { run } => Some(*run),
        Stood::Gap(_) => None,
    }
}

fn readable_tag(tag: u8) -> bool {
    tag == 2 || tag == 3
}

fn intersect_standings(standings: &[recording::Standings]) -> Vec<Piece> {
    if standings.is_empty() {
        return Vec::new();
    }
    let mut at = vec![0usize; standings.len()];
    let mut out: Vec<Piece> = Vec::new();
    loop {
        let mut first = i32::MIN;
        let mut last = i32::MAX;
        let mut run_id: Option<RunId> = None;
        let mut is_gap = false;
        let mut tags = Vec::with_capacity(standings.len());
        for (i, s) in standings.iter().enumerate() {
            let Some(run) = s.runs.get(at[i]) else {
                return out;
            };
            first = first.max(run.first);
            last = last.min(run.last);
            match standing_tag(&run.stood) {
                None => is_gap = true,
                Some(tag) => {
                    tags.push(tag);
                    if run_id.is_none() {
                        run_id = standing_run(&run.stood);
                    }
                }
            }
        }
        if first <= last {
            let kind = if is_gap {
                PieceKind::Gap
            } else {
                PieceKind::Read(run_id.unwrap_or(RunId(0)), tags)
            };
            if let Some(prev) = out.last_mut()
                && prev.last.checked_add(1) == Some(first)
                && prev.kind == kind
            {
                prev.last = last;
            } else {
                out.push(Piece { first, last, kind });
            }
        }
        for (i, s) in standings.iter().enumerate() {
            if s.runs[at[i]].last == last {
                at[i] += 1;
            }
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

fn series_tables(registration: Registration, instance: &Instance, facts: &Facts) -> Tables {
    let chosen = match Folding::open(registration, instance, facts) {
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

#[expect(clippy::too_many_arguments, reason = "chunk evaluation requires reader, line, generation, dataset, facts, bounds, warmup and cancellation token")]
fn run_chunk(
    reader: &Reader,
    line: &Line,
    generation: &Generation,
    registration: Registration,
    instance: &Instance,
    facts: &Facts,
    seed_first: i32,
    emit_first: i32,
    last: i32,
    (tables, tags): (&Tables, &[u8]),
    expected: u64,
) -> Result<Option<ChunkOut>, Refusal> {
    if generation.load() != expected {
        return Ok(None);
    }
    let first = seed_first;
    let at = |hour: i32| At { revision: reader.revision(), line: line.id, hour };
    let mut driver = Driver::new_serial(&[registration], facts);
    let mut fold = Folding::open(registration, instance, facts);
    fold.set_series_only();
    let assembled = |err: io::Error| refused(NOT_ASSEMBLED, format!("series window could not assemble: {err}"));

    let mut local_store = store().map_err(assembled)?;
    local_store.begin_run(first);
    for table in driver.keyed() {
        local_store.index(table.index());
    }
    let mut slots: Vec<Vec<u32>> = vec![Vec::new(); tables.len()];
    let mut work = Work::default();

    let mut move_specs: Vec<(usize, Option<usize>)> = Vec::new();
    let mut batch = reader.batch(generation);
    batch.follow(recording::Follow::Own);
    let first_asks = ask_tables(&mut batch, &at(first), tables);
    let mut move_slots = Vec::new();
    if last > first {
        let first_at = at(first);
        let last_at = at(last);
        for (t_idx, ((table, cols, _), &tag)) in tables.iter().zip(tags).enumerate() {
            if !readable_tag(tag) {
                continue;
            }
            let tid = TableId::from(*table);
            move_slots.push(batch.moves(&first_at, &last_at, ColumnId { table: tid, field: Field::Alive }));
            move_specs.push((t_idx, None));
            for &col in cols {
                move_slots.push(batch.moves(&first_at, &last_at, ColumnId { table: tid, field: Field::Value(col as u16) }));
                move_specs.push((t_idx, Some(col)));
            }
        }
    }
    let mut answers = batch.run(None);
    if generation.load() != expected {
        return Ok(None);
    }
    let first_read = took(&mut answers, first_asks)?;
    local_store.begin_hour(first, &[]).map_err(assembled)?;
    for (t_idx, ((table, declared, _), read)) in tables.iter().zip(&first_read).enumerate() {
        fill(&mut local_store, table.index(), declared, read, &mut slots[t_idx], true, &mut work).map_err(assembled)?;
    }
    local_store.settle();
    driver.hour(first, true, &mut local_store, &mut [&mut fold]).map_err(assembled)?;
    local_store.clear_run_first();

    let mut decoder = Decoder::default();
    let mut population = Population::default();
    let mut bytes = Vec::new();
    let _ = drain_series(&mut fold, &mut decoder, &mut population, &mut bytes, first, true)
        .map_err(|why| refused(NOT_ASSEMBLED, why))?;
    let mut initial = (first >= emit_first).then(|| population.state.clone());
    let mut deltas: Vec<(i32, Vec<(u64, Held)>)> = Vec::new();

    if last <= first {
        return Ok(Some(ChunkOut::Data {
            first: emit_first,
            initial: initial.unwrap_or_else(|| population.state.clone()),
            deltas,
        }));
    }

    let mut move_events: Vec<(i32, usize, Option<usize>, u128, Cell<'static>)> = Vec::new();
    let mut is_whole = vec![false; tables.len()];
    for ((t_idx, col), slot) in move_specs.into_iter().zip(move_slots) {
        if is_whole[t_idx] {
            let _ = answers.take(slot);
            continue;
        }
        match answers.take(slot)? {
            Moves::Set(set) => {
                for (hour, key, cell) in set {
                    if hour > first && hour <= last {
                        move_events.push((hour, t_idx, col, key, cell));
                    }
                }
            }
            Moves::Whole(_) => {
                is_whole[t_idx] = true;
            }
        }
    }

    let whole_indices: Vec<usize> = (0..tables.len()).filter(|&i| is_whole[i]).collect();
    if !whole_indices.is_empty() {
        move_events.retain(|e| !is_whole[e.1]);
        move_events.sort_unstable_by_key(|&(hour, t_idx, col, key, _)| (hour, t_idx, col.is_some(), key));
        let mut key_to_slot: Vec<HashMap<u128, u32>> = tables
            .iter()
            .enumerate()
            .map(|(t_idx, (table, ..))| {
                let mut map = HashMap::new();
                if !is_whole[t_idx]
                    && let Some(state) = local_store.table_state(table.index())
                {
                    for slot in state.live().ones() {
                        if let Some(key) = state.key(slot) {
                            map.insert(key, slot);
                        }
                    }
                }
                map
            })
            .collect();
        let whole_spec: Vec<(RecordedTable, Vec<usize>, bool)> = whole_indices.iter().map(|&i| tables[i].clone()).collect();
        const FALLBACK_CHUNK: i32 = 32;
        let mut cur = first + 1;
        let mut mv_idx = 0usize;
        while cur <= last {
            if generation.load() != expected {
                return Ok(None);
            }
            let end = (cur + FALLBACK_CHUNK - 1).min(last);
            let mut batch = reader.batch(generation);
            batch.follow(recording::Follow::Own);
            let asks: Vec<_> = (cur..=end).map(|h| (h, ask_tables(&mut batch, &at(h), &whole_spec))).collect();
            let mut answers = batch.run(None);
            for (h, table_asks) in asks {
                let read = took(&mut answers, table_asks)?;
                local_store.begin_hour(h, &[]).map_err(assembled)?;
                for (t_idx, (table, ..)) in tables.iter().enumerate() {
                    if !is_whole[t_idx]
                        && let Some(st) = local_store.table_state(table.index())
                    {
                        let status = st.status();
                        if matches!(status, Status::Complete | Status::Truncated { .. }) {
                            local_store.status(table.index(), status, false, None, false).map_err(assembled)?;
                        }
                    }
                }
                while mv_idx < move_events.len() && move_events[mv_idx].0 == h {
                    let (_, t_idx, col, key, ref cell) = move_events[mv_idx];
                    let tidx = tables[t_idx].0.index();
                    match col {
                        None => {
                            if matches!(cell, Cell::Absent) {
                                if let Some(slot) = key_to_slot[t_idx].remove(&key) {
                                    local_store.table(tidx).map_err(assembled)?.delete(slot).map_err(assembled)?;
                                }
                            } else if let std::collections::hash_map::Entry::Vacant(e) = key_to_slot[t_idx].entry(key) {
                                let slot = local_store.table(tidx).map_err(assembled)?.insert(key).map_err(assembled)?;
                                e.insert(slot);
                            }
                        }
                        Some(col_id) => {
                            if let Some(&slot) = key_to_slot[t_idx].get(&key) {
                                let kind = local_store.kinds(tidx)[col_id];
                                apply_move_cell(&mut local_store, tidx, col_id, kind, slot, cell).map_err(assembled)?;
                            }
                        }
                    }
                    mv_idx += 1;
                }
                for (&t_idx, rd) in whole_indices.iter().zip(&read) {
                    let (table, declared, _) = &tables[t_idx];
                    fill(&mut local_store, table.index(), declared, rd, &mut slots[t_idx], false, &mut work).map_err(assembled)?;
                }
                local_store.settle();
                driver.hour(h, false, &mut local_store, &mut [&mut fold]).map_err(assembled)?;
                let changes = drain_series(&mut fold, &mut decoder, &mut population, &mut bytes, h, false)
                    .map_err(|why| refused(NOT_ASSEMBLED, why))?;
                if h >= emit_first {
                    if initial.is_none() {
                        initial = Some(population.state.clone());
                        if h > emit_first && !changes.is_empty() {
                            deltas.push((h, changes));
                        }
                    } else if !changes.is_empty() {
                        deltas.push((h, changes));
                    }
                }
            }
            cur = end + 1;
        }
        return Ok(Some(ChunkOut::Data {
            first: emit_first,
            initial: initial.unwrap_or_else(|| population.state.clone()),
            deltas,
        }));
    }

    let mut key_to_slot: Vec<HashMap<u128, u32>> = tables
        .iter()
        .map(|(table, ..)| {
            let mut map = HashMap::new();
            if let Some(state) = local_store.table_state(table.index()) {
                for slot in state.live().ones() {
                    if let Some(key) = state.key(slot) {
                        map.insert(key, slot);
                    }
                }
            }
            map
        })
        .collect();

    move_events.sort_unstable_by_key(|&(hour, t_idx, col, key, _)| (hour, t_idx, col.is_some(), key));

    let mut idx = 0;
    let mut last_hour = first;
    let step_wakes = |limit: i32,
                      last_hour: &mut i32,
                      local_store: &mut replay_columnar::store::Store,
                      driver: &mut Driver,
                      fold: &mut Folding,
                      decoder: &mut Decoder,
                      population: &mut Population,
                      bytes: &mut Vec<u8>,
                      initial: &mut Option<BTreeMap<u64, Held>>,
                      deltas: &mut Vec<(i32, Vec<(u64, Held)>)>|
     -> Result<bool, Refusal> {
        loop {
            if generation.load() != expected {
                return Ok(false);
            }
            let Some(wake) = fold.next_wake() else { break };
            if wake == i32::MIN || wake <= *last_hour || wake > limit || wake > last {
                break;
            }
            local_store.begin_hour(wake, &[]).map_err(assembled)?;
            for (table, ..) in tables {
                if let Some(st) = local_store.table_state(table.index()) {
                    let status = st.status();
                    if matches!(status, Status::Complete | Status::Truncated { .. }) {
                        local_store.status(table.index(), status, false, None, false).map_err(assembled)?;
                    }
                }
            }
            if initial.is_none() && wake > emit_first {
                *initial = Some(population.state.clone());
            }
            local_store.settle();
            driver.hour(wake, false, local_store, &mut [fold]).map_err(assembled)?;
            let changes = drain_series(fold, decoder, population, bytes, wake, false)
                .map_err(|why| refused(NOT_ASSEMBLED, why))?;
            if wake >= emit_first {
                if initial.is_none() {
                    *initial = Some(population.state.clone());
                } else if !changes.is_empty() {
                    deltas.push((wake, changes));
                }
            }
            *last_hour = wake;
        }
        Ok(true)
    };
    while idx < move_events.len() {
        if generation.load() != expected {
            return Ok(None);
        }
        let hour = move_events[idx].0;
        if hour > i32::MIN
            && !step_wakes(
                hour - 1,
                &mut last_hour,
                &mut local_store,
                &mut driver,
                &mut fold,
                &mut decoder,
                &mut population,
                &mut bytes,
                &mut initial,
                &mut deltas,
            )?
        {
            return Ok(None);
        }
        local_store.begin_hour(hour, &[]).map_err(assembled)?;
        for (table, ..) in tables {
            if let Some(st) = local_store.table_state(table.index()) {
                let status = st.status();
                if matches!(status, Status::Complete | Status::Truncated { .. }) {
                    local_store.status(table.index(), status, false, None, false).map_err(assembled)?;
                }
            }
        }
        while idx < move_events.len() && move_events[idx].0 == hour {
            let (_, t_idx, col, key, ref cell) = move_events[idx];
            let tidx = tables[t_idx].0.index();
            match col {
                None => {
                    if matches!(cell, Cell::Absent) {
                        if let Some(slot) = key_to_slot[t_idx].remove(&key) {
                            local_store.table(tidx).map_err(assembled)?.delete(slot).map_err(assembled)?;
                        }
                    } else if let std::collections::hash_map::Entry::Vacant(e) = key_to_slot[t_idx].entry(key) {
                        let slot = local_store.table(tidx).map_err(assembled)?.insert(key).map_err(assembled)?;
                        e.insert(slot);
                    }
                }
                Some(col_id) => {
                    if let Some(&slot) = key_to_slot[t_idx].get(&key) {
                        let kind = local_store.kinds(tidx)[col_id];
                        apply_move_cell(&mut local_store, tidx, col_id, kind, slot, cell).map_err(assembled)?;
                    }
                }
            }
            idx += 1;
        }
        if initial.is_none() && hour > emit_first {
            initial = Some(population.state.clone());
        }
        local_store.settle();
        driver.hour(hour, false, &mut local_store, &mut [&mut fold]).map_err(assembled)?;
        let changes = drain_series(&mut fold, &mut decoder, &mut population, &mut bytes, hour, false)
            .map_err(|why| refused(NOT_ASSEMBLED, why))?;
        if hour >= emit_first {
            if initial.is_none() {
                initial = Some(population.state.clone());
            } else if !changes.is_empty() {
                deltas.push((hour, changes));
            }
        }
        last_hour = hour;
    }
    if !step_wakes(
        last,
        &mut last_hour,
        &mut local_store,
        &mut driver,
        &mut fold,
        &mut decoder,
        &mut population,
        &mut bytes,
        &mut initial,
        &mut deltas,
    )? {
        return Ok(None);
    }

    Ok(Some(ChunkOut::Data {
        first: emit_first,
        initial: initial.unwrap_or_else(|| population.state.clone()),
        deltas,
    }))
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
    timeline_with_warmup(reader, line, generation, registration, instance, facts, from, through, 0, expected)
}

#[expect(clippy::too_many_arguments, reason = "live series windowing with warmup takes reader, line, generation, dataset, facts, hour bounds, warmup hours and expected generation")]
pub fn timeline_with_warmup(
    reader: &Reader,
    line: &Line,
    generation: &Generation,
    registration: Registration,
    instance: &Instance,
    facts: &Facts,
    from: i32,
    through: i32,
    warmup: i32,
    expected: u64,
) -> Result<Option<Vec<(i32, Vec<(u64, Held)>)>>, Refusal> {
    if from > through {
        return Ok(Some(Vec::new()));
    }
    let head = line.stretches.first().map_or(from, |s| s.first);
    let scan_from = if warmup > 0 { from.saturating_sub(warmup).max(head) } else { from };
    let tables = series_tables(registration, instance, facts);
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
    let pieces = intersect_standings(&standings);
    let mut tasks: Vec<(i32, i32, i32, Option<Vec<u8>>)> = Vec::new();
    for piece in pieces {
        if piece.last < from {
            continue;
        }
        let p_emit_first = piece.first.max(from);
        match piece.kind {
            PieceKind::Gap => tasks.push((p_emit_first, p_emit_first, piece.last, None)),
            PieceKind::Read(_, tags) => {
                let mut cur = p_emit_first;
                while cur <= piece.last {
                    let end = (cur + CHUNK_HOURS - 1).min(piece.last);
                    let seed = if warmup > 0 { cur.saturating_sub(warmup).max(piece.first) } else { cur };
                    tasks.push((seed, cur, end, Some(tags.clone())));
                    cur = end + 1;
                }
            }
        }
    }

    let results: Vec<Result<Option<ChunkOut>, Refusal>> = if tasks.len() > 1 {
        reader.spread(tasks, |(seed, emit_first, last, tags)| match tags {
            None => Ok(Some(ChunkOut::Gap(emit_first))),
            Some(tags) => run_chunk(reader, line, generation, registration, instance, facts, seed, emit_first, last, (&tables, &tags), expected),
        })
    } else {
        tasks
            .into_iter()
            .map(|(seed, emit_first, last, tags)| match tags {
                None => Ok(Some(ChunkOut::Gap(emit_first))),
                Some(tags) => run_chunk(reader, line, generation, registration, instance, facts, seed, emit_first, last, (&tables, &tags), expected),
            })
            .collect()
    };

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
