use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use dataset::{Facts, Instance, Registration};
use recording::{At, Choices, ColumnId, Field, Generation, Line, Moves, Reader, Refusal, Revision, RunId, TableId};
use recording_format::{RecordingFile, RunDir};
use replay_data::rows::TableId as RecordedTable;

use crate::back::{DirectRead, TableAsk, Took, ask_tables, settle_replayed, took};
use crate::carry;
use crate::drive::{Driver, Folding};
use crate::rewind;

pub(crate) type CarryRecords = Arc<Vec<(u128, Vec<u8>)>>;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct CacheKey {
    revision: Revision,
    line: recording::LineId,
    dataset: String,
    version: u32,
    run: RunId,
}

#[derive(Default)]
pub struct RunCarryCache {
    entries: Mutex<HashMap<CacheKey, Option<CarryRecords>>>,
}

impl RunCarryCache {
    pub fn clear(&self) {
        let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        entries.clear();
        entries.shrink_to_fit();
    }
}

pub struct RunCarryContext<'a> {
    pub line: &'a Line,
    pub cache: &'a RunCarryCache,
    pub cache_dir: Option<&'a Path>,
}

const MAGIC: &[u8; 4] = b"BPRC";
const FILE_VERSION: u32 = 3;

fn disk_path(dir: &Path, key: &CacheKey, told: &[u8; 32]) -> PathBuf {
    let mut hasher = blake3::Hasher::new();
    hasher.update(MAGIC);
    hasher.update(&FILE_VERSION.to_le_bytes());
    hasher.update(&(key.dataset.len() as u32).to_le_bytes());
    hasher.update(key.dataset.as_bytes());
    hasher.update(&key.version.to_le_bytes());
    hasher.update(&key.line.0.to_le_bytes());
    hasher.update(&key.run.0.to_le_bytes());
    hasher.update(told);
    let digest = hasher.finalize();
    let mut short = [0u8; 16];
    short.copy_from_slice(&digest.as_bytes()[..16]);
    dir.join(format!("carry-{}.bin", crate::local_cache::hex_digest(short)))
}

fn encode_disk(revision: Revision, version: u32, run: RunId, records: Option<&[(u128, Vec<u8>)]>) -> Option<Vec<u8>> {
    let mut raw = Vec::new();
    raw.extend_from_slice(&version.to_le_bytes());
    raw.extend_from_slice(&revision.number.to_le_bytes());
    raw.extend_from_slice(&revision.length.to_le_bytes());
    raw.extend_from_slice(&revision.root);
    raw.extend_from_slice(&run.0.to_le_bytes());
    match records {
        None => raw.push(0),
        Some(list) => {
            raw.push(1);
            raw.extend_from_slice(&(list.len() as u32).to_le_bytes());
            for (k, bytes) in list {
                raw.extend_from_slice(&k.to_le_bytes());
                raw.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
                raw.extend_from_slice(bytes);
            }
        }
    }
    let compressed = recording_format::codec::zstd_compress_fast(&raw)?;
    let mut out = Vec::with_capacity(12 + compressed.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&FILE_VERSION.to_le_bytes());
    out.extend_from_slice(&(raw.len() as u32).to_le_bytes());
    out.extend_from_slice(&compressed);
    Some(out)
}

fn decode_disk(bytes: &[u8], revision: Revision, version: u32, run: RunId) -> Option<Option<CarryRecords>> {
    if bytes.len() < 12 || &bytes[0..4] != MAGIC {
        return None;
    }
    let fv = u32::from_le_bytes(bytes[4..8].try_into().ok()?);
    if fv != FILE_VERSION {
        return None;
    }
    let raw_len = u32::from_le_bytes(bytes[8..12].try_into().ok()?) as usize;
    let raw = recording_format::codec::zstd_decompress_exact(&bytes[12..], raw_len).ok()?;
    let mut pos = 0usize;
    let take = |pos: &mut usize, n: usize| -> Option<&[u8]> {
        let end = pos.checked_add(n)?;
        let slice = raw.get(*pos..end)?;
        *pos = end;
        Some(slice)
    };
    let stored_ver = u32::from_le_bytes(take(&mut pos, 4)?.try_into().ok()?);
    let rev_num = u64::from_le_bytes(take(&mut pos, 8)?.try_into().ok()?);
    let rev_len = u64::from_le_bytes(take(&mut pos, 8)?.try_into().ok()?);
    let rev_root: [u8; 16] = take(&mut pos, 16)?.try_into().ok()?;
    let stored_run = u32::from_le_bytes(take(&mut pos, 4)?.try_into().ok()?);
    if stored_ver != version || rev_num != revision.number || rev_len != revision.length || rev_root != revision.root || stored_run != run.0 {
        return None;
    }
    let tag = take(&mut pos, 1)?[0];
    if tag == 0 {
        return (pos == raw.len()).then_some(None);
    }
    if tag != 1 {
        return None;
    }
    let count = u32::from_le_bytes(take(&mut pos, 4)?.try_into().ok()?) as usize;
    let mut list = Vec::with_capacity(count);
    for _ in 0..count {
        let k = u128::from_le_bytes(take(&mut pos, 16)?.try_into().ok()?);
        let len = u32::from_le_bytes(take(&mut pos, 4)?.try_into().ok()?) as usize;
        let payload = take(&mut pos, len)?.to_vec();
        list.push((k, payload));
    }
    (pos == raw.len()).then_some(Some(Arc::new(list)))
}

fn read_disk(dir: &Path, key: &CacheKey, told: &[u8; 32]) -> Option<Option<CarryRecords>> {
    let path = disk_path(dir, key, told);
    let bytes = fs::read(path).ok()?;
    decode_disk(&bytes, key.revision, key.version, key.run)
}

fn write_disk(dir: &Path, key: &CacheKey, told: &[u8; 32], records: Option<&[(u128, Vec<u8>)]>) {
    let Some(encoded) = encode_disk(key.revision, key.version, key.run, records) else { return };
    let path = disk_path(dir, key, told);
    let tmp = crate::local_cache::temp_path_for(&path);
    if fs::create_dir_all(dir).is_ok() && fs::write(&tmp, &encoded).is_ok() {
        let _ = fs::rename(&tmp, &path).or_else(|_| {
            let _ = fs::remove_file(&tmp);
            Ok::<(), io::Error>(())
        });
    }
}

fn feed_hour(
    reader: &Reader,
    parent_line: &Line,
    driver: &mut Driver,
    fold: &mut Folding,
    hour: i32,
    generation: &Generation,
) -> Result<(), Refusal> {
    let tables = driver.tables().to_vec();
    let at = At { revision: reader.revision(), line: parent_line.id, hour };
    let mut batch = reader.batch(generation);
    batch.follow(recording::Follow::Own);
    let asks = ask_tables(&mut batch, &at, &tables);
    let mut answers = batch.run(None);
    let read = took(&mut answers, asks)?;
    let direct_owned: Vec<DirectRead<'_, '_>> = tables
        .iter()
        .zip(&read)
        .map(|((table, declared, _), took)| DirectRead::new(*table, declared, took))
        .collect();
    let direct_refs: Vec<&dyn dataset::source::DirectTable> = direct_owned.iter().map(|d| d as &dyn dataset::source::DirectTable).collect();
    let mut folds = [fold];
    driver.hour_direct(hour, &direct_refs, &mut folds);
    Ok(())
}

pub(crate) fn feed_run_sparse(
    reader: &Reader,
    run_line: &Line,
    driver: &mut Driver,
    fold: &mut Folding,
    sparse_tables: &[RecordedTable],
    first: i32,
    through: i32,
    include_first: bool,
    generation: &Generation,
) -> Result<(), Refusal> {
    if sparse_tables.is_empty() || through < first {
        return Ok(());
    }
    let all_tables = driver.tables().to_vec();
    let sparse_indices: Vec<usize> = all_tables
        .iter()
        .enumerate()
        .filter_map(|(i, (t, ..))| sparse_tables.contains(t).then_some(i))
        .collect();
    if sparse_indices.is_empty() {
        return Ok(());
    }
    let sparse_spec: Vec<(RecordedTable, Vec<usize>, bool)> = sparse_indices.iter().map(|&i| all_tables[i].clone()).collect();
    let rev = reader.revision();
    let at_h = |h: i32| At { revision: rev, line: run_line.id, hour: h };

    let mut hours: Vec<i32> = Vec::new();
    if include_first {
        hours.push(first);
    }
    if through > first || !include_first {
        let mut st_batch = reader.batch(generation);
        st_batch.follow(recording::Follow::Own);
        let st_slots: Vec<_> = sparse_spec
            .iter()
            .filter(|(t, ..)| *t != RecordedTable::VariantStats)
            .map(|(t, ..)| (*t, st_batch.standings(run_line, TableId::from(*t), first..=through)))
            .collect();
        let mut st_answers = st_batch.run(None);

        let mut log_born_asks = Vec::new();
        let mut table_move_ranges: Vec<(RecordedTable, Vec<usize>, i32, i32)> = Vec::new();
        for (t, slot) in st_slots {
            let Ok(st) = st_answers.take(slot) else { continue };
            let is_log = replay_data::rows::LOGS.contains(&t);
            let cols = sparse_spec
                .iter()
                .find(|(st_t, ..)| *st_t == t)
                .map(|(_, c, _)| c.clone())
                .unwrap_or_default();
            for r in st.runs {
                let lo = r.first.max(first);
                let hi = r.last.min(through);
                if lo > hi {
                    continue;
                }
                hours.push(lo);
                if !matches!(r.stood, recording::Stood::Held { standing: recording::Standing::Complete, .. }) {
                    hours.push(hi);
                    continue;
                }
                if is_log {
                    log_born_asks.push((t, lo, hi));
                } else if hi > lo {
                    table_move_ranges.push((t, cols.clone(), lo, hi));
                }
            }
        }

        let mut mv_batch = reader.batch(generation);
        mv_batch.follow(recording::Follow::Own);
        let born_slots: Vec<_> = log_born_asks
            .iter()
            .map(|&(t, lo, hi)| (t, mv_batch.born(run_line, TableId::from(t), lo..=hi)))
            .collect();
        let mut mv_slots = Vec::new();
        for (t, cols, lo, hi) in &table_move_ranges {
            let tid = TableId::from(*t);
            mv_slots.push((*t, None, *lo, *hi, mv_batch.moves(&at_h(*lo), &at_h(*hi), ColumnId { table: tid, field: Field::Alive })));
            for &c in cols {
                mv_slots.push((*t, Some(c), *lo, *hi, mv_batch.moves(&at_h(*lo), &at_h(*hi), ColumnId { table: tid, field: Field::Value(c as u16) })));
            }
        }
        let mut mv_answers = mv_batch.run(None);

        let mut log_row_asks = Vec::new();
        for (t, slot) in born_slots {
            if let Ok(born) = mv_answers.take(slot) {
                for (stretch, rows) in born.stretches {
                    if rows.start < rows.end {
                        log_row_asks.push((t, stretch.last.min(through), rows));
                    }
                }
            }
        }
        let mut ship_variants_by_hour: HashMap<i32, Vec<u128>> = HashMap::new();
        let mut ship_variants_all: std::collections::HashSet<i32> = std::collections::HashSet::new();
        if include_first {
            ship_variants_all.insert(first);
        }
        let ship_variant_col = dataset::fold::column(RecordedTable::ShipLosses, "variant");
        if !log_row_asks.is_empty() {
            let mut log_batch = reader.batch(generation);
            log_batch.follow(recording::Follow::Own);
            let slots: Vec<_> = log_row_asks
                .into_iter()
                .map(|(t, last_h, rows)| (t, log_batch.log(&at_h(last_h), TableId::from(t), rows)))
                .collect();
            let mut log_answers = log_batch.run(None);
            for (t, slot) in slots {
                if let Ok(log) = log_answers.take(slot) {
                    for idx in 0..log.rows.len() {
                        let Some((row, cells)) = log.row(idx) else { continue };
                        if row.born >= first && row.born <= through {
                            hours.push(row.born);
                            if t == RecordedTable::ShipLosses
                                && let Some(cell) = cells.get(ship_variant_col)
                                && let Some(v) = match *cell {
                                    recording::Cell::Value(recording::Scalar::Uint(v)) => Some(u128::from(v)),
                                    recording::Cell::Value(recording::Scalar::Int(v)) => u64::try_from(v).ok().map(u128::from),
                                    _ => None,
                                }
                            {
                                ship_variants_by_hour.entry(row.born).or_default().push(v);
                            }
                        }
                    }
                }
            }
        }
        for (t, col, lo, hi, slot) in mv_slots {
            match mv_answers.take(slot)? {
                Moves::Set(set) => {
                    for (h, _, cell) in set {
                        if h >= first && h <= through {
                            hours.push(h);
                            if t == RecordedTable::ShipLosses
                                && col == Some(ship_variant_col)
                                && let Some(v) = match cell {
                                    recording::Cell::Value(recording::Scalar::Uint(v)) => Some(u128::from(v)),
                                    recording::Cell::Value(recording::Scalar::Int(v)) => u64::try_from(v).ok().map(u128::from),
                                    _ => None,
                                }
                            {
                                ship_variants_by_hour.entry(h).or_default().push(v);
                            }
                        }
                    }
                }
                Moves::Whole(_) => {
                    for h in lo..=hi {
                        hours.push(h);
                        if t == RecordedTable::ShipLosses {
                            ship_variants_all.insert(h);
                        }
                    }
                }
            }
        }
        hours.sort_unstable();
        hours.dedup();
        if hours.is_empty() {
            return Ok(());
        }
        let absent_took: Vec<Took<'static>> = all_tables.iter().map(|_| Err("not queried in sparse pre-feed".to_owned())).collect();
        for chunk in hours.chunks(64) {
            let mut batch = reader.batch(generation);
            batch.follow(recording::Follow::Own);
            let mut chunk_keys: Vec<Option<Vec<u128>>> = Vec::with_capacity(chunk.len());
            for &h in chunk {
                if ship_variants_all.contains(&h) {
                    chunk_keys.push(None);
                } else {
                    let mut vs = ship_variants_by_hour.get(&h).cloned().unwrap_or_default();
                    vs.sort_unstable();
                    vs.dedup();
                    chunk_keys.push(Some(vs));
                }
            }
            let asks: Vec<Vec<TableAsk<'_>>> = chunk
                .iter()
                .zip(&chunk_keys)
                .map(|(&h, vs)| {
                    let at = at_h(h);
                    sparse_spec
                        .iter()
                        .map(|(table, columns, _)| {
                            let id = TableId::from(*table);
                            if replay_data::rows::LOGS.contains(table) {
                                TableAsk::Log(batch.appended(&at, id))
                            } else {
                                let keys = if *table == RecordedTable::VariantStats {
                                    match vs {
                                        Some(list) => recording::Keys::Listed(list.as_slice()),
                                        None => recording::Keys::All,
                                    }
                                } else {
                                    recording::Keys::All
                                };
                                TableAsk::Table {
                                    alive: batch.alive(&at, id, keys.clone()),
                                    slots: batch.column(&at, ColumnId { table: id, field: Field::Slot }, keys.clone()),
                                    columns: columns.iter().map(|&col| batch.column(&at, ColumnId { table: id, field: Field::Value(col as u16) }, keys.clone())).collect(),
                                    sampled: batch.sampled(&at, id),
                                }
                            }
                        })
                        .collect()
                })
                .collect();
            let mut answers = batch.run(None);
            for (&h, ask) in chunk.iter().zip(asks) {
                let sparse_read = took(&mut answers, ask)?;
                let mut direct_owned: Vec<DirectRead<'_, '_>> = Vec::with_capacity(all_tables.len());
                let mut s_pos = 0usize;
                for (idx, (table, declared, _)) in all_tables.iter().enumerate() {
                    if s_pos < sparse_indices.len() && sparse_indices[s_pos] == idx {
                        direct_owned.push(DirectRead::new(*table, declared, &sparse_read[s_pos]));
                        s_pos += 1;
                    } else {
                        direct_owned.push(DirectRead::new(*table, declared, &absent_took[idx]));
                    }
                }
                let direct_refs: Vec<&dyn dataset::source::DirectTable> = direct_owned.iter().map(|d| d as &dyn dataset::source::DirectTable).collect();
                driver.hour_direct_sparse(h, include_first && h == first, &direct_refs, fold);
            }
        }
        return Ok(());
    }
    hours.sort_unstable();
    hours.dedup();
    if hours.is_empty() {
        return Ok(());
    }

    let absent_took: Vec<Took<'static>> = all_tables.iter().map(|_| Err("not queried in sparse pre-feed".to_owned())).collect();
    for chunk in hours.chunks(64) {
        let mut batch = reader.batch(generation);
        batch.follow(recording::Follow::Own);
        let asks: Vec<_> = chunk.iter().map(|&h| ask_tables(&mut batch, &at_h(h), &sparse_spec)).collect();
        let mut answers = batch.run(None);
        for (&h, ask) in chunk.iter().zip(asks) {
            let sparse_read = took(&mut answers, ask)?;
            let mut direct_owned: Vec<DirectRead<'_, '_>> = Vec::with_capacity(all_tables.len());
            let mut s_pos = 0usize;
            for (idx, (table, declared, _)) in all_tables.iter().enumerate() {
                if s_pos < sparse_indices.len() && sparse_indices[s_pos] == idx {
                    direct_owned.push(DirectRead::new(*table, declared, &sparse_read[s_pos]));
                    s_pos += 1;
                } else {
                    direct_owned.push(DirectRead::new(*table, declared, &absent_took[idx]));
                }
            }
            let direct_refs: Vec<&dyn dataset::source::DirectTable> = direct_owned.iter().map(|d| d as &dyn dataset::source::DirectTable).collect();
            driver.hour_direct_sparse(h, include_first && h == first, &direct_refs, fold);
        }
    }
    Ok(())
}

fn last_complete_hour(
    reader: &Reader,
    parent_line: &Line,
    registration: Registration,
    first: i32,
    before: i32,
    generation: &Generation,
) -> Option<i32> {
    if before < first {
        return None;
    }
    let mut batch = reader.batch(generation);
    let tables: Vec<recording::TableId> = registration.inputs().iter().map(|input| recording::TableId::from(input.table)).collect();
    let slots: Vec<_> = tables.iter().map(|&table| batch.standings(parent_line, table, first..=before)).collect();
    let mut answers = batch.run(None);
    let mut standings = Vec::with_capacity(slots.len());
    for slot in slots {
        standings.push(answers.take(slot).ok()?);
    }
    let mut cur = before;
    while cur >= first {
        let mut all_ok = true;
        let mut next = cur - 1;
        for s in &standings {
            let Some(run) = s.runs.iter().rev().find(|r| r.first <= cur && cur <= r.last) else {
                return None;
            };
            if !matches!(run.stood, recording::Stood::Held { standing: recording::Standing::Complete, .. }) {
                all_ok = false;
                next = next.min(run.first - 1);
            }
        }
        if all_ok {
            return Some(cur);
        }
        cur = next;
    }
    None
}

fn parent_run_dir(file: &RecordingFile, run: RunId) -> Option<RunDir> {
    file.run_dir(run).ok()
}

pub(crate) fn carry_for(
    reader: &Reader,
    ctx: &RunCarryContext<'_>,
    facts: &Facts,
    registration: Registration,
    instance: &Instance,
    target_run: RunId,
    generation: &Generation,
) -> Result<Option<CarryRecords>, Refusal> {
    let stretches = &ctx.line.stretches;
    let Some(target_idx) = stretches.iter().position(|s| s.run == target_run) else {
        return Ok(None);
    };
    if target_idx == 0 {
        return Ok(None);
    }
    let base_instance = instance.without_rows();
    let dataset_key = crate::form_name(&base_instance);
    let version = registration.descriptor().version;
    let revision = crate::local_cache::reader_identity(reader);
    let key = CacheKey {
        revision,
        line: ctx.line.id,
        dataset: dataset_key.clone(),
        version,
        run: target_run,
    };
    if let Some(hit) = ctx.cache.entries.lock().unwrap_or_else(PoisonError::into_inner).get(&key) {
        return Ok(hit.clone());
    }
    let told = recording_facts::content_told(facts);
    let cache_dir = ctx.cache_dir.map(|dir| crate::local_cache::dir_told(reader, dir, facts));
    if let Some(dir) = cache_dir.as_deref()
        && let Some(hit) = read_disk(dir, &key, &told)
    {
        ctx.cache.entries.lock().unwrap_or_else(PoisonError::into_inner).insert(key, hit.clone());
        return Ok(hit);
    }
    let primary = reader.primary_file();
    let Some(file) = primary.as_deref().map(|s| s.recording_file()).or_else(|| reader.file()) else {
        return Ok(None);
    };
    let mut dirs: Vec<Option<RunDir>> = Vec::with_capacity(target_idx + 1);
    for stretch in &stretches[..=target_idx] {
        dirs.push(parent_run_dir(file, stretch.run));
    }
    let mut start_idx = target_idx;
    while start_idx > 0 {
        let Some(child_dir) = dirs[start_idx].as_ref() else { break };
        let parent_run = stretches[start_idx - 1].run;
        let carried = child_dir.start.join.is_some_and(|join| join.carried && join.parent == parent_run);
        if !carried {
            break;
        }
        start_idx -= 1;
    }
    if start_idx == target_idx {
        if let Some(dir) = cache_dir.as_deref() {
            write_disk(dir, &key, &told, None);
        }
        ctx.cache.entries.lock().unwrap_or_else(PoisonError::into_inner).insert(key, None);
        return Ok(None);
    }

    let mut fold = Folding::open(registration, &base_instance, facts);
    let mut driver = Driver::new(&[registration], facts);
    let mut requested = rewind::Readings::default();
    requested.request(registration.descriptor().name);
    let mut scratch = Vec::new();
    let mut produced: Vec<(RunId, Option<CarryRecords>)> = Vec::with_capacity(target_idx - start_idx);

    for k in start_idx..target_idx {
        let Some(parent_dir) = dirs[k].as_ref() else { return Ok(None) };
        let Some(child_dir) = dirs[k + 1].as_ref() else { return Ok(None) };
        let Some(join) = child_dir.start.join.filter(|j| j.carried && j.parent == parent_dir.run) else {
            return Ok(None);
        };
        let read = (join.hour - 1).min(parent_dir.through);
        let load_hour_follows = recording::links::rereads(file, parent_dir, child_dir, join.hour);
        let verified = requested.verified(reader, file, parent_dir, child_dir, join.hour).unwrap_or_default();
        let take_load = fold.takes_up_load_hour() && (load_hour_follows || verified.covers(registration.descriptor().name));
        let (handed, seam, gaps) = if take_load {
            let first = child_dir.start.first;
            (first, dataset::fold::Seam { last: first, first, handed: first }, 0..0)
        } else {
            (read, dataset::fold::Seam { last: parent_dir.through, first: child_dir.start.first, handed: read }, carry::gaps(read, child_dir.start.first))
        };
        if read < parent_dir.start.first || handed < parent_dir.start.first || handed > parent_dir.through {
            return Ok(None);
        }
        let alone = Choices { parents: BTreeMap::from([(parent_dir.run, None)]) };
        let parent_line = reader.line(u64::from(parent_dir.run.0), &alone)?;
        let prev_kept: Option<Vec<(u128, Vec<u8>)>> = if k > start_idx {
            fold.kept()
        } else {
            None
        };
        let sparse_tables = fold.sparse_run_tables();
        if k > start_idx && !sparse_tables.is_empty() {
            fold.reset_for_run();
        }
        if !sparse_tables.is_empty() && handed >= parent_dir.start.first {
            feed_run_sparse(reader, &parent_line, &mut driver, &mut fold, sparse_tables, parent_dir.start.first, handed, true, generation)?;
        }
        feed_hour(reader, &parent_line, &mut driver, &mut fold, handed, generation)?;
        if matches!(&fold, Folding::Chain(f) if f.fault().is_some() || f.shown().missing.is_some())
            && let Some(last_ok) = last_complete_hour(reader, &parent_line, registration, parent_dir.start.first, handed - 1, generation)
        {
            fold = Folding::open(registration, &base_instance, facts);
            if let Some(ref rec) = prev_kept {
                let _ = fold.import_kept(rec);
            }
            if !sparse_tables.is_empty() {
                fold.reset_for_run();
                feed_run_sparse(reader, &parent_line, &mut driver, &mut fold, sparse_tables, parent_dir.start.first, last_ok, true, generation)?;
            }
            feed_hour(reader, &parent_line, &mut driver, &mut fold, last_ok, generation)?;
            settle_replayed(&mut fold, &mut scratch);
            if !sparse_tables.is_empty() && handed > last_ok {
                feed_run_sparse(reader, &parent_line, &mut driver, &mut fold, sparse_tables, last_ok + 1, handed, false, generation)?;
            }
            feed_hour(reader, &parent_line, &mut driver, &mut fold, handed, generation)?;
        }
        settle_replayed(&mut fold, &mut scratch);
        fold.joined(seam);
        for gap_hour in gaps {
            fold.gap(gap_hour);
        }
        settle_replayed(&mut fold, &mut scratch);
        let entry = fold.kept().map(Arc::new);
        produced.push((child_dir.run, entry));
    }

    let result = produced.last().and_then(|(_, rec)| rec.clone());
    let saved_in = cache_dir.as_deref().filter(|_| !facts.definitions.is_unsound() && recording_facts::content_told(facts) == told);
    {
        let mut map = ctx.cache.entries.lock().unwrap_or_else(PoisonError::into_inner);
        for (run_id, rec) in produced {
            let k = CacheKey {
                revision,
                line: ctx.line.id,
                dataset: dataset_key.clone(),
                version,
                run: run_id,
            };
            if let Some(dir) = saved_in {
                write_disk(dir, &k, &told, rec.as_deref().map(Vec::as_slice));
            }
            map.insert(k, rec);
        }
    }
    Ok(result)
}
