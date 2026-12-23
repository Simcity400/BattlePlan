use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use dataset::{Facts, Instance, Registration, State};
use game_model::calendar::{month_first_hour, month_index, month_last_hour};
use recording::{At, Choices, ColumnId, Field, Generation, Line, LineId, Moves, Reader, Refusal, Revision, RunId, Standing, Stood, TableId};
use replay_data::rows::TableId as RecordedTable;
use widget_data::model::{Reader as WireReader, Writer as WireWriter};

use crate::back::{DirectRead, NOT_ASSEMBLED, ask_tables, refused, standing_of, took};
use crate::drive::{Driver, Folding};

const CACHE_MAGIC: &[u8; 8] = b"BPMON005";
const CHUNK_HOURS: usize = 64;
const CHECKPOINT_STRIDE_MONTHS: i32 = 6;
const MONTHLY_DATASETS: &[&str] = &[
    "production.spending-month-totals",
    "land.losses-month-totals",
    "land.equipment-losses-months",
];

pub fn is_monthly(name: &str) -> bool {
    MONTHLY_DATASETS.contains(&name)
}

#[derive(Clone)]
struct MonthCheckpoint {
    month: i32,
    through_hour: i32,
    raw_len: u32,
    zstd_bytes: Vec<u8>,
}

#[derive(Clone)]
struct StretchMeta {
    run: RunId,
    first: i32,
    last: i32,
    sparse_hours: Vec<i32>,
    gap_before: bool,
    carried_join: Option<CarriedSeam>,
}

#[derive(Clone)]
struct CarriedSeam {
    parent_run: RunId,
    handed_hour: i32,
    take_load_hour: bool,
    seam: dataset::fold::Seam,
}

struct MonthlyTimeline {
    checkpoints: Vec<MonthCheckpoint>,
    stretches: Vec<StretchMeta>,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct CacheKey {
    revision: Revision,
    line: LineId,
    instance: Instance,
}

#[derive(Default)]
pub struct MonthlyCache {
    entries: Mutex<HashMap<CacheKey, Arc<MonthlyTimeline>>>,
}

impl MonthlyCache {
    pub fn clear(&self) {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }
}

fn cache_file_name(revision: Revision, line: LineId, registration: Registration, instance: &Instance, facts: &Facts) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(CACHE_MAGIC);
    hasher.update(&revision.root);
    hasher.update(&revision.number.to_le_bytes());
    hasher.update(&line.0.to_le_bytes());
    hasher.update(&crate::version_of_dataset(registration).to_le_bytes());
    hasher.update(&recording_facts::content_told(facts));
    hasher.update(instance.to_string().as_bytes());
    let hash = hasher.finalize();
    let mut short = [0u8; 16];
    short.copy_from_slice(&hash.as_bytes()[..16]);
    format!("monthly-{}.bin", crate::local_cache::hex_digest(short))
}

fn encode_checkpoint(records: &[(u128, Vec<u8>)]) -> Option<(u32, Vec<u8>)> {
    let mut w = WireWriter::default();
    crate::save::records(&mut w, records);
    let raw_len = u32::try_from(w.bytes.len()).ok()?;
    let zstd = recording_format::codec::zstd_compress_fast(&w.bytes)?;
    Some((raw_len, zstd))
}

fn decode_checkpoint(cp: &MonthCheckpoint) -> Result<Vec<(u128, Vec<u8>)>, Refusal> {
    let raw = recording_format::codec::zstd_decompress_exact(&cp.zstd_bytes, cp.raw_len as usize)
        .map_err(|why| refused(NOT_ASSEMBLED, format!("monthly checkpoint decompress failed: {why}")))?;
    let mut r = WireReader::new(&raw);
    crate::save::records_of(&mut r).map_err(|why| refused(NOT_ASSEMBLED, format!("monthly checkpoint decode failed: {why:?}")))
}

fn decode_timeline_bytes(bytes: &[u8]) -> Option<Arc<MonthlyTimeline>> {
    if bytes.len() < 12 || &bytes[..8] != CACHE_MAGIC {
        return None;
    }
    let raw_len = u32::from_le_bytes(bytes[8..12].try_into().ok()?) as usize;
    let raw = recording_format::codec::zstd_decompress_exact(&bytes[12..], raw_len).ok()?;
    let mut r = WireReader::new(&raw);
    let cp_count = r.usize().ok()?;
    let mut checkpoints = Vec::with_capacity(cp_count);
    for _ in 0..cp_count {
        let month = i32::try_from(r.i64().ok()?).ok()?;
        let through_hour = i32::try_from(r.i64().ok()?).ok()?;
        let cp_raw_len = u32::try_from(r.u64().ok()?).ok()?;
        let zstd_len = r.usize().ok()?;
        let zstd_bytes = r.raw(zstd_len).ok()?.to_vec();
        checkpoints.push(MonthCheckpoint { month, through_hour, raw_len: cp_raw_len, zstd_bytes });
    }
    let st_count = r.usize().ok()?;
    let mut stretches = Vec::with_capacity(st_count);
    for _ in 0..st_count {
        let run = RunId(u32::try_from(r.u64().ok()?).ok()?);
        let first = i32::try_from(r.i64().ok()?).ok()?;
        let last = i32::try_from(r.i64().ok()?).ok()?;
        let gap_before = r.bool().ok()?;
        let h_count = r.usize().ok()?;
        let mut sparse_hours = Vec::with_capacity(h_count);
        for _ in 0..h_count {
            sparse_hours.push(i32::try_from(r.i64().ok()?).ok()?);
        }
        let has_join = r.bool().ok()?;
        let carried_join = if has_join {
            let parent_run = RunId(u32::try_from(r.u64().ok()?).ok()?);
            let handed_hour = i32::try_from(r.i64().ok()?).ok()?;
            let take_load_hour = r.bool().ok()?;
            let seam_last = i32::try_from(r.i64().ok()?).ok()?;
            let seam_first = i32::try_from(r.i64().ok()?).ok()?;
            let seam_handed = i32::try_from(r.i64().ok()?).ok()?;
            let seam = dataset::fold::Seam {
                last: seam_last,
                first: seam_first,
                handed: seam_handed,
            };
            Some(CarriedSeam { parent_run, handed_hour, take_load_hour, seam })
        } else {
            None
        };
        stretches.push(StretchMeta { run, first, last, sparse_hours, gap_before, carried_join });
    }
    Some(Arc::new(MonthlyTimeline { checkpoints, stretches }))
}

fn load_disk_cache(cache_dir: Option<&Path>, file_name: &str) -> Option<Arc<MonthlyTimeline>> {
    let path = cache_dir?.join(file_name);
    let bytes = fs::read(&path).ok()?;
    decode_timeline_bytes(&bytes)
}

fn encode_timeline_bytes(timeline: &MonthlyTimeline) -> Option<Vec<u8>> {
    let mut w = WireWriter::default();
    w.usize(timeline.checkpoints.len());
    for cp in &timeline.checkpoints {
        w.i64(i64::from(cp.month));
        w.i64(i64::from(cp.through_hour));
        w.u64(u64::from(cp.raw_len));
        w.usize(cp.zstd_bytes.len());
        w.bytes.extend_from_slice(&cp.zstd_bytes);
    }
    w.usize(timeline.stretches.len());
    for s in &timeline.stretches {
        w.u64(u64::from(s.run.0));
        w.i64(i64::from(s.first));
        w.i64(i64::from(s.last));
        w.bool(s.gap_before);
        w.usize(s.sparse_hours.len());
        for &h in &s.sparse_hours {
            w.i64(i64::from(h));
        }
        match &s.carried_join {
            Some(j) => {
                w.bool(true);
                w.u64(u64::from(j.parent_run.0));
                w.i64(i64::from(j.handed_hour));
                w.bool(j.take_load_hour);
                w.i64(i64::from(j.seam.last));
                w.i64(i64::from(j.seam.first));
                w.i64(i64::from(j.seam.handed));
            }
            None => w.bool(false),
        }
    }
    let raw_len = u32::try_from(w.bytes.len()).ok()?;
    let zstd = recording_format::codec::zstd_compress_fast(&w.bytes)?;
    let mut payload = Vec::with_capacity(12 + zstd.len());
    payload.extend_from_slice(CACHE_MAGIC);
    payload.extend_from_slice(&raw_len.to_le_bytes());
    payload.extend_from_slice(&zstd);
    Some(payload)
}

fn save_disk_cache(cache_dir: Option<&Path>, file_name: &str, timeline: &MonthlyTimeline) {
    let Some(dir) = cache_dir else { return };
    let Some(payload) = encode_timeline_bytes(timeline) else { return };
    let _ = fs::create_dir_all(dir);
    let final_path = dir.join(file_name);
    let tmp_path = crate::local_cache::temp_path_for(&final_path);
    if fs::write(&tmp_path, &payload).is_ok() {
        let _ = fs::rename(&tmp_path, &final_path).or_else(|_| {
            let _ = fs::remove_file(&tmp_path);
            Ok::<(), std::io::Error>(())
        });
    }
}

fn trigger_tables_for(registration: Registration, instance: &Instance) -> Vec<RecordedTable> {
    match registration.name() {
        "production.spending-month-totals" => {
            let mut out = vec![RecordedTable::ProductionCoverage, RecordedTable::Campaign];
            let scope = instance.params.get("scope").unwrap_or("dockyards");
            if scope == "dockyards" {
                out.push(RecordedTable::DockyardRepairRates);
            }
            out
        }
        "land.losses-month-totals" | "land.equipment-losses-months" => {
            let mut out = vec![
                RecordedTable::Players,
                RecordedTable::LocalPlayer,
                RecordedTable::CombatLogState,
                RecordedTable::Campaign,
            ];
            if instance.params.get("stack") == Some("army-group") {
                out.push(RecordedTable::OrdersGroups);
            }
            out
        }
        _ => Vec::new(),
    }
}

fn standing_tables_for(registration: Registration, instance: &Instance) -> Vec<RecordedTable> {
    match registration.name() {
        "production.spending-month-totals" => {
            let mut out = vec![
                RecordedTable::TagHolders,
                RecordedTable::ProductionTotals,
                RecordedTable::ProductionCountryTotals,
                RecordedTable::ProductionCoverage,
            ];
            if instance.params.get("scope").unwrap_or("dockyards") == "dockyards" {
                out.push(RecordedTable::DockyardRepairRates);
            }
            out
        }
        "land.losses-month-totals" => vec![
            RecordedTable::TagHolders,
            RecordedTable::CountryLinks,
            RecordedTable::OrdersGroups,
            RecordedTable::CombatLogGroups,
            RecordedTable::CombatLogManpower,
        ],
        "land.equipment-losses-months" => {
            let mut out = vec![
                RecordedTable::TagHolders,
                RecordedTable::CountryLinks,
                RecordedTable::OrdersGroups,
                RecordedTable::CombatLogGroups,
                RecordedTable::CombatLogMonths,
            ];
            if instance.params.get("ledger") == Some("enemy") {
                out.push(RecordedTable::CombatLogEnemyEquipment);
            } else {
                out.push(RecordedTable::CombatLogEquipment);
                out.push(RecordedTable::CombatLogDropped);
                out.push(RecordedTable::SliceReads);
            }
            out
        }
        _ => Vec::new(),
    }
}

fn collect_stretch_hours(
    reader: &Reader,
    line: &Line,
    all_tables: &[(RecordedTable, Vec<usize>, bool)],
    triggers: &[RecordedTable],
    standings_tables: &[RecordedTable],
    first: i32,
    last: i32,
    generation: &Generation,
) -> Result<Vec<i32>, Refusal> {
    let rev = reader.revision();
    let at_h = |h: i32| At { revision: rev, line: line.id, hour: h };
    let mut hours: Vec<i32> = Vec::new();
    hours.push(first);
    if first < last {
        hours.push(first + 1);
    }
    hours.push(last);

    let m_first = month_index(first);
    let m_last = month_index(last);
    for m in m_first..=m_last {
        let mf = month_first_hour(m);
        let ml = month_last_hour(m);
        if mf >= first && mf <= last {
            hours.push(mf);
        }
        if ml >= first && ml <= last {
            hours.push(ml);
        }
    }

    let mut st_batch = reader.batch(generation);
    st_batch.follow(recording::Follow::Own);
    let mut query_tables: Vec<RecordedTable> = standings_tables.to_vec();
    for &t in triggers {
        if !query_tables.contains(&t) {
            query_tables.push(t);
        }
    }
    let st_slots: Vec<_> = query_tables
        .iter()
        .map(|&t| (t, st_batch.standings(line, TableId::from(t), first..=last)))
        .collect();
    let mut st_answers = st_batch.run(None);

    let mut table_move_ranges: Vec<(RecordedTable, Vec<usize>, i32, i32)> = Vec::new();
    let mut all_complete_pieces: Vec<Vec<(i32, i32)>> = Vec::new();

    for (t, slot) in st_slots {
        let Ok(st) = st_answers.take(slot) else { continue };
        let is_trigger = triggers.contains(&t);
        let is_standing = standings_tables.contains(&t);
        let cols = all_tables
            .iter()
            .find(|(at_t, ..)| *at_t == t)
            .map(|(_, c, _)| c.clone())
            .unwrap_or_default();
        let mut complete_ranges = Vec::new();
        for r in st.runs {
            let lo = r.first.max(first);
            let hi = r.last.min(last);
            if lo > hi {
                continue;
            }
            if is_standing {
                hours.push(lo);
                hours.push(hi);
                if hi < last {
                    hours.push(hi + 1);
                }
            }
            let complete = matches!(r.stood, Stood::Held { standing: Standing::Complete, .. });
            if complete {
                complete_ranges.push((lo, hi));
                if is_trigger && hi > lo {
                    table_move_ranges.push((t, cols.clone(), lo, hi));
                }
            }
        }
        if is_standing {
            all_complete_pieces.push(complete_ranges);
        }
    }

    for m in m_first..=m_last {
        let ml = month_last_hour(m);
        if ml < first || ml > last {
            continue;
        }
        let ml_complete = all_complete_pieces.iter().all(|ranges| ranges.iter().any(|&(lo, hi)| lo <= ml && ml <= hi));
        if !ml_complete {
            let mf = month_first_hour(m).max(first);
            for ranges in &all_complete_pieces {
                if let Some(&(_, hi)) = ranges.iter().filter(|&&(lo, _)| lo <= ml).next_back() {
                    let h = hi.min(ml);
                    if h >= mf {
                        hours.push(h);
                    }
                }
                if let Some(&(lo, _)) = ranges.iter().find(|&&(_, hi)| hi > ml) {
                    let h = lo.max(ml + 1);
                    if h <= last {
                        hours.push(h);
                    }
                }
            }
        }
    }

    if !table_move_ranges.is_empty() {
        let mut mv_batch = reader.batch(generation);
        mv_batch.follow(recording::Follow::Own);
        let mut mv_slots = Vec::new();
        for (t, cols, lo, hi) in &table_move_ranges {
            let tid = TableId::from(*t);
            mv_slots.push((*lo, *hi, mv_batch.moves(&at_h(*lo), &at_h(*hi), ColumnId { table: tid, field: Field::Alive })));
            for &c in cols {
                mv_slots.push((*lo, *hi, mv_batch.moves(&at_h(*lo), &at_h(*hi), ColumnId { table: tid, field: Field::Value(c as u16) })));
            }
        }
        let mut mv_answers = mv_batch.run(None);
        for (lo, hi, slot) in mv_slots {
            match mv_answers.take(slot)? {
                Moves::Set(set) => {
                    for (h, _, _) in set {
                        if h >= first && h <= last {
                            hours.push(h);
                        }
                    }
                }
                Moves::Whole(_) => {
                    for h in lo..=hi {
                        hours.push(h);
                    }
                }
            }
        }
    }

    hours.sort_unstable();
    hours.dedup();
    Ok(hours)
}

fn feed_hour_on_line(
    reader: &Reader,
    line: &Line,
    driver: &mut Driver,
    fold: &mut Folding,
    tables: &[(RecordedTable, Vec<usize>, bool)],
    hour: i32,
    fresh: bool,
    generation: &Generation,
) -> Result<Standing, Refusal> {
    let at = At { revision: reader.revision(), line: line.id, hour };
    let mut batch = reader.batch(generation);
    batch.follow(recording::Follow::Own);
    let asks = ask_tables(&mut batch, &at, tables);
    let mut answers = batch.run(None);
    let read = took(&mut answers, asks)?;
    let standing = standing_of(tables.iter().zip(&read).map(|((t, ..), r)| (*t, r)));
    let direct_owned: Vec<DirectRead<'_, '_>> = tables
        .iter()
        .zip(&read)
        .map(|((table, declared, _), took)| DirectRead::new(*table, declared, took))
        .collect();
    let direct_refs: Vec<&dyn dataset::source::DirectTable> = direct_owned.iter().map(|d| d as &dyn dataset::source::DirectTable).collect();
    let mut folds = [fold];
    driver.hour_direct_fresh(hour, fresh, &direct_refs, &mut folds);
    Ok(standing)
}

fn build_timeline(
    reader: &Reader,
    line: &Line,
    facts: &Facts,
    registration: Registration,
    instance: &Instance,
    generation: &Generation,
) -> Result<Arc<MonthlyTimeline>, Refusal> {
    let mut driver = Driver::new_serial(&[registration], facts);
    let mut fold = Folding::open(registration, instance, facts);
    let tables = driver.tables().to_vec();
    let triggers = trigger_tables_for(registration, instance);
    let standings_tables = standing_tables_for(registration, instance);
    let takes_up_load = fold.takes_up_load_hour();

    let primary = reader.primary_file();
    let file = primary.as_deref().map(|s| s.recording_file()).or_else(|| reader.file());
    let runs_by_id: BTreeMap<RunId, recording_format::RunDir> = file
        .map(|f| {
            line.stretches
                .iter()
                .filter_map(|s| f.run_dir(s.run).ok().map(|d| (s.run, d)))
                .collect()
        })
        .unwrap_or_default();
    let mut readings = crate::rewind::Readings::default();
    readings.request(registration.descriptor().name);

    let mut stretches_meta: Vec<StretchMeta> = Vec::with_capacity(line.stretches.len());
    let mut checkpoints: Vec<MonthCheckpoint> = Vec::new();
    let rev = reader.revision();
    let at_h = |h: i32| At { revision: rev, line: line.id, hour: h };

    let mut last_checkpoint_month: Option<i32> = None;

    for (s_idx, stretch) in line.stretches.iter().enumerate() {
        let sparse_hours = collect_stretch_hours(reader, line, &tables, &triggers, &standings_tables, stretch.first, stretch.last, generation)?;
        let prev_stretch = s_idx.checked_sub(1).map(|i| &line.stretches[i]);

        let mut carried_join: Option<CarriedSeam> = None;
        let mut gap_before = false;
        if let Some(prev) = prev_stretch {
            let join_info = file.and_then(|f| {
                let child_dir = runs_by_id.get(&stretch.run)?;
                let join = child_dir.start.join.filter(|j| j.carried && j.parent == prev.run)?;
                let parent_dir = runs_by_id.get(&join.parent)?;
                let read = (join.hour - 1).min(parent_dir.through);
                let load_hour_follows = recording::links::rereads(f, parent_dir, child_dir, join.hour);
                let verified = readings.verified(reader, f, parent_dir, child_dir, join.hour).unwrap_or_default();
                let take_load = takes_up_load && (load_hour_follows || verified.covers(registration.descriptor().name));
                let (handed, seam) = if take_load {
                    let first = child_dir.start.first;
                    (first, dataset::fold::Seam { last: first, first, handed: first })
                } else {
                    (read, dataset::fold::Seam { last: parent_dir.through, first: child_dir.start.first, handed: read })
                };
                Some(CarriedSeam {
                    parent_run: parent_dir.run,
                    handed_hour: handed,
                    take_load_hour: take_load,
                    seam,
                })
            });
            if let Some(cj) = join_info {
                if cj.take_load_hour && cj.handed_hour > prev.last {
                    let alone = Choices { parents: BTreeMap::from([(cj.parent_run, None)]) };
                    let parent_line = reader.line(u64::from(cj.parent_run.0), &alone)?;
                    let _ = feed_hour_on_line(reader, &parent_line, &mut driver, &mut fold, &tables, cj.handed_hour, false, generation)?;
                }
                fold.joined(cj.seam);
                if !cj.take_load_hour {
                    for gap_hour in crate::carry::gaps(cj.handed_hour, stretch.first) {
                        fold.gap(gap_hour);
                    }
                }
                carried_join = Some(cj);
            } else if prev.last.checked_add(1) != Some(stretch.first) {
                fold.gap(prev.last + 1);
                gap_before = true;
            }
        }

        let mut pos = 0usize;
        let mut prev_h: Option<i32> = None;
        while pos < sparse_hours.len() {
            let end = (pos + CHUNK_HOURS).min(sparse_hours.len());
            let chunk = &sparse_hours[pos..end];
            let mut batch = reader.batch(generation);
            batch.follow(recording::Follow::Own);
            let asks: Vec<_> = chunk.iter().map(|&h| ask_tables(&mut batch, &at_h(h), &tables)).collect();
            let mut answers = batch.run(None);
            for (&h, ask) in chunk.iter().zip(asks) {
                let read = took(&mut answers, ask)?;
                let direct_owned: Vec<DirectRead<'_, '_>> = tables
                    .iter()
                    .zip(&read)
                    .map(|((table, declared, _), took)| DirectRead::new(*table, declared, took))
                    .collect();
                let direct_refs: Vec<&dyn dataset::source::DirectTable> = direct_owned.iter().map(|d| d as &dyn dataset::source::DirectTable).collect();
                if let Some(prev) = prev_h
                    && h > prev + 1
                    && month_index(prev) == month_index(h)
                {
                    fold.advance_constant_hours((h - prev - 1) as u32);
                }
                let fresh = h == stretch.first;
                let mut folds = [&mut fold];
                driver.hour_direct_fresh(h, fresh, &direct_refs, &mut folds);
                prev_h = Some(h);

                let m = month_index(h);
                if h == month_last_hour(m)
                    && last_checkpoint_month.is_none_or(|prev_m| m - prev_m >= CHECKPOINT_STRIDE_MONTHS)
                {
                    if let Folding::Chain(chain) = &mut fold {
                        chain.settle();
                    }
                    if let Some(records) = fold.records()
                        && let Some((raw_len, zstd_bytes)) = encode_checkpoint(&records)
                    {
                        checkpoints.push(MonthCheckpoint { month: m, through_hour: h, raw_len, zstd_bytes });
                        last_checkpoint_month = Some(m);
                    }
                }
            }
            pos = end;
        }

        let end_m = month_index(stretch.last);
        if let Some(next) = line.stretches.get(s_idx + 1)
            && month_index(next.first) > end_m
            && last_checkpoint_month.is_none_or(|prev_m| end_m > prev_m)
        {
            if let Folding::Chain(chain) = &mut fold {
                chain.settle();
            }
            if let Some(records) = fold.records()
                && let Some((raw_len, zstd_bytes)) = encode_checkpoint(&records)
            {
                checkpoints.push(MonthCheckpoint { month: end_m, through_hour: stretch.last, raw_len, zstd_bytes });
                last_checkpoint_month = Some(end_m);
            }
        }

        stretches_meta.push(StretchMeta {
            run: stretch.run,
            first: stretch.first,
            last: stretch.last,
            sparse_hours,
            gap_before,
            carried_join,
        });
    }

    Ok(Arc::new(MonthlyTimeline { checkpoints, stretches: stretches_meta }))
}

fn get_or_build(
    reader: &Reader,
    line: &Line,
    cache: &MonthlyCache,
    cache_dir: Option<&Path>,
    facts: &Facts,
    registration: Registration,
    instance: &Instance,
    generation: &Generation,
) -> Result<Arc<MonthlyTimeline>, Refusal> {
    let identity = crate::local_cache::reader_identity(reader);
    let key = CacheKey {
        revision: identity,
        line: line.id,
        instance: instance.clone(),
    };
    if let Some(hit) = cache.entries.lock().unwrap_or_else(PoisonError::into_inner).get(&key) {
        return Ok(Arc::clone(hit));
    }
    let cache_dir = cache_dir.map(|dir| crate::local_cache::dir_told(reader, dir, facts));
    let cache_dir = cache_dir.as_deref();
    let file_name = cache_file_name(identity, line.id, registration, instance, facts);
    if let Some(disk) = load_disk_cache(cache_dir, &file_name) {
        cache.entries.lock().unwrap_or_else(PoisonError::into_inner).insert(key, Arc::clone(&disk));
        return Ok(disk);
    }
    let built = build_timeline(reader, line, facts, registration, instance, generation)?;
    if !facts.definitions.is_unsound() && file_name == cache_file_name(identity, line.id, registration, instance, facts) {
        save_disk_cache(cache_dir, &file_name, &built);
    }
    cache.entries.lock().unwrap_or_else(PoisonError::into_inner).insert(key, Arc::clone(&built));
    Ok(built)
}

#[expect(clippy::too_many_arguments, reason = "monthly answer requires reader, line, cache, optional disk dir, facts, dataset, hour and generation")]
pub fn answer(
    reader: &Reader,
    line: &Line,
    cache: &MonthlyCache,
    cache_dir: Option<&Path>,
    facts: &Facts,
    registration: Registration,
    instance: &Instance,
    hour: i32,
    generation: &Generation,
) -> Result<(Arc<State>, Standing), Refusal> {
    let timeline = get_or_build(reader, line, cache, cache_dir, facts, registration, instance, generation)?;
    let target_m = month_index(hour);

    let cp = timeline
        .checkpoints
        .iter()
        .rev()
        .find(|cp| cp.month < target_m && cp.through_hour < hour);

    let mut driver = Driver::new_serial(&[registration], facts);
    let mut fold = Folding::open(registration, instance, facts);
    let tables = driver.tables().to_vec();

    let after_hour = if let Some(cp) = cp {
        let records = decode_checkpoint(cp)?;
        fold.import(&records).map_err(|why| refused(NOT_ASSEMBLED, why))?;
        cp.through_hour
    } else {
        i32::MIN
    };

    let rev = reader.revision();
    let at_h = |h: i32| At { revision: rev, line: line.id, hour: h };
    let mut final_standing = Standing::Complete;

    for (s_idx, s) in timeline.stretches.iter().enumerate() {
        if s.last <= after_hour {
            continue;
        }
        if s.first > hour {
            break;
        }
        if s.first > after_hour {
            if let Some(cj) = &s.carried_join {
                if cj.take_load_hour && s_idx > 0 && cj.handed_hour > timeline.stretches[s_idx - 1].last {
                    let alone = Choices { parents: BTreeMap::from([(cj.parent_run, None)]) };
                    let parent_line = reader.line(u64::from(cj.parent_run.0), &alone)?;
                    let _ = feed_hour_on_line(reader, &parent_line, &mut driver, &mut fold, &tables, cj.handed_hour, false, generation)?;
                }
                fold.joined(cj.seam);
                if !cj.take_load_hour {
                    for gap_hour in crate::carry::gaps(cj.handed_hour, s.first) {
                        fold.gap(gap_hour);
                    }
                }
            } else if s.gap_before && s_idx > 0 {
                fold.gap(timeline.stretches[s_idx - 1].last + 1);
            }
        }
        let mut to_feed: Vec<i32> = s
            .sparse_hours
            .iter()
            .copied()
            .filter(|&h| h > after_hour && h <= hour)
            .collect();
        if s.first <= hour && hour <= s.last && to_feed.last().copied() != Some(hour) {
            to_feed.push(hour);
        }
        let mut prev_h: Option<i32> = None;
        for chunk in to_feed.chunks(CHUNK_HOURS) {
            let mut batch = reader.batch(generation);
            batch.follow(recording::Follow::Own);
            let asks: Vec<_> = chunk.iter().map(|&h| ask_tables(&mut batch, &at_h(h), &tables)).collect();
            let mut answers = batch.run(None);
            for (&h, ask) in chunk.iter().zip(asks) {
                let read = took(&mut answers, ask)?;
                if h == hour {
                    final_standing = standing_of(tables.iter().zip(&read).map(|((t, ..), r)| (*t, r)));
                }
                let direct_owned: Vec<DirectRead<'_, '_>> = tables
                    .iter()
                    .zip(&read)
                    .map(|((table, declared, _), took)| DirectRead::new(*table, declared, took))
                    .collect();
                let direct_refs: Vec<&dyn dataset::source::DirectTable> = direct_owned.iter().map(|d| d as &dyn dataset::source::DirectTable).collect();
                if let Some(prev) = prev_h
                    && h > prev + 1
                    && month_index(prev) == month_index(h)
                {
                    fold.advance_constant_hours((h - prev - 1) as u32);
                }
                let fresh = h == s.first;
                let mut folds = [&mut fold];
                driver.hour_direct_fresh(h, fresh, &direct_refs, &mut folds);
                prev_h = Some(h);
            }
        }
    }

    match &mut fold {
        Folding::Chain(chain) => {
            chain.settle();
            if let Some(why) = chain.fault() {
                return Err(refused(NOT_ASSEMBLED, why.to_owned()));
            }
            Ok((chain.state(), final_standing))
        }
        _ => Err(refused(NOT_ASSEMBLED, format!("{} is not a monthly table", registration.name()))),
    }
}
