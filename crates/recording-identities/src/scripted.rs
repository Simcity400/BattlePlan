use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};

use dashboard_text::scripted_text::scoped::{self, Evaluation, Scope};
use dashboard_text::scripted_text::{EventObject, EventScope, EventScopes, Link, ScopeName, ScriptedContent, TextQuery};
use dashboard_text::triggers::inputs::{Inputs, Key, Since, TableChange, TableChanges, TableRead};
use dataset::ScriptedSource;
use dataset::live::{At, Generation};
use engine_executable::executable_tables;
use recording::{Line, Reader, TableId, TableMaskChanges};
use recording_facts::{Localised, Scripting, refused};
use replay_data::rows::{TableId as Recorded, full_mask};
use replay_frame::frame::DecodedFrame;

const CACHE_CAP: usize = 1024;
const FRAME_CACHE_BYTES: usize = 1 << 20;
const FRAME_POOL_BYTES: usize = 16 << 20;
const RESULT_CACHE_HALF_CAP: usize = 4096;
const RESULT_CACHE_HALF_BYTES: usize = 1 << 20;
const HELD_FRAMES_CAP: usize = 16;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum OwnedScope {
    Country(u32),
    Tag(String),
    Faction(u64),
    Occurrence(dataset::Occurrence),
}

const OCCURRENCE_RANDOM: &str = "the random values an event's text draws are not recorded";

fn occurrence_scopes(occurrence: &dataset::Occurrence) -> EventScopes {
    let link = |at: u32| match usize::try_from(at) {
        Ok(at) if at < occurrence.scopes.len() => Link::Scope(at),
        _ => Link::Unknown,
    };
    let recorded = |names: &Option<[Arc<str>; 3]>| names.as_ref().map_or(ScopeName::Hour, |names| ScopeName::Recorded(names.clone().map(|name| name.as_bytes().to_vec())));
    let (scopes, names) = occurrence
        .scopes
        .iter()
        .map(|held| {
            let (this, name) = match &held.holds {
                dataset::Holds::Country(slot) => (EventObject::Country(*slot), recorded(&held.names)),
                dataset::Holds::CountryState { country, state } => (EventObject::CountryState { country: *country, state: *state }, recorded(&held.names)),
                dataset::Holds::State(state) => (EventObject::State(*state), ScopeName::Hour),
                dataset::Holds::Character(character) => (EventObject::Character(*character), ScopeName::Hour),
                dataset::Holds::Unproven(why) => (EventObject::Country(0), ScopeName::Unproven(why.to_string())),
            };
            let scope = EventScope { root: link(held.root), from: link(held.from), prev: link(held.prev), random_seed_refusal: Some(OCCURRENCE_RANDOM), ..EventScope::of(this) };
            (scope, name)
        })
        .unzip();
    EventScopes::occurrence(scopes, names)
}

type CacheKey = (OwnedScope, String, String);

struct CachedExpansion {
    inputs: Inputs,
    result: Result<String, String>,
}

struct MaskChanges<'a>(&'a TableMaskChanges);

impl TableChanges for MaskChanges<'_> {
    fn table(&self, table: Recorded) -> TableChange<'_> {
        match self.0.changed_fields(table) {
            Some(0) => TableChange::Same,
            Some(fields) => TableChange::Fields(fields),
            None => TableChange::Any,
        }
    }
}

fn watch_read(watched: &mut Vec<(TableId, u64)>, read: &TableRead) {
    let table = TableId::from(read.table);
    if let Some((_, mask)) = watched.iter_mut().find(|(held, _)| *held == table) {
        *mask |= read.fields;
    } else {
        watched.push((table, read.fields));
    }
}

fn watch_footprint(watched: &mut Vec<(TableId, u64)>, footprint: &[TableRead]) {
    for read in footprint {
        watch_read(watched, read);
        if let Some(owner) = read.owner_read() {
            watch_read(watched, &owner);
        }
    }
}

fn table_full_mask(table: Recorded) -> u64 {
    full_mask(table.schema().len())
}

fn stale_table_masks(loaded: &[(Recorded, u64)], inputs: Option<&Inputs>) -> Vec<(Recorded, u64)> {
    let mut stale: Vec<(Recorded, u64)> = Vec::new();
    let mut check_read = |read: &TableRead| {
        if let Some(&(_, valid)) = loaded.iter().find(|&&(table, _)| table == read.table) {
            let missing = read.fields & !valid;
            if missing != 0 {
                if let Some((_, mask)) = stale.iter_mut().find(|(table, _)| *table == read.table) {
                    *mask |= missing;
                } else {
                    stale.push((read.table, missing));
                }
            }
        }
    };
    let all_partial = || -> Vec<(Recorded, u64)> {
        loaded
            .iter()
            .filter_map(|&(table, valid)| {
                let full = table_full_mask(table);
                (valid != full).then_some((table, full))
            })
            .collect()
    };
    let Some(inputs) = inputs else {
        return all_partial();
    };
    if let Some(footprint) = inputs.footprint() {
        for read in footprint {
            check_read(read);
            if let Some(owner) = read.owner_read() {
                check_read(&owner);
            }
        }
        return stale;
    }
    for key in inputs.keys() {
        if matches!(key, Key::Text(TextQuery::DateProperty(_))) {
            continue;
        }
        match key.dependence() {
            Some(reads) => {
                for read in &reads {
                    check_read(read);
                    if let Some(owner) = read.owner_read() {
                        check_read(&owner);
                    }
                }
            }
            None => return all_partial(),
        }
    }
    stale
}

#[cfg(test)]
fn stale_tables(loaded: &[(Recorded, u64)], inputs: Option<&Inputs>) -> Vec<Recorded> {
    stale_table_masks(loaded, inputs).into_iter().map(|(table, _)| table).collect()
}

fn record_seen_read(seen: &mut Vec<(Recorded, u64)>, read: &TableRead) {
    if let Some((_, mask)) = seen.iter_mut().find(|(held, _)| *held == read.table) {
        *mask |= read.fields;
    } else {
        seen.push((read.table, read.fields));
    }
}

fn record_seen_inputs(seen: &mut Vec<(Recorded, u64)>, inputs: &Inputs) {
    if let Some(footprint) = inputs.footprint() {
        for read in footprint {
            record_seen_read(seen, read);
            if let Some(owner) = read.owner_read() {
                record_seen_read(seen, &owner);
            }
        }
        return;
    }
    for key in inputs.keys() {
        if matches!(key, Key::Text(TextQuery::DateProperty(_))) {
            continue;
        }
        if let Some(reads) = key.dependence() {
            for read in &reads {
                record_seen_read(seen, read);
                if let Some(owner) = read.owner_read() {
                    record_seen_read(seen, &owner);
                }
            }
        }
    }
}

struct HeldFrame {
    revision: recording::Revision,
    hour: i32,
    branch: Option<u64>,
    frame: DecodedFrame,
    loaded: Vec<(Recorded, u64)>,
    seen_fields: Vec<(Recorded, u64)>,
    cache: HashMap<CacheKey, CachedExpansion>,
    cache_bytes: usize,
    watched: Vec<(TableId, u64)>,
}

impl HeldFrame {
    fn unread(revision: recording::Revision, hour: i32) -> Self {
        Self { revision, hour, branch: None, frame: scoped::unread(hour), loaded: Vec::new(), seen_fields: Vec::new(), cache: HashMap::new(), cache_bytes: 0, watched: Vec::new() }
    }

    fn clear_loaded(&mut self) {
        for (table, _) in self.loaded.drain(..) {
            scoped::evict(&mut self.frame, table);
        }
    }

    fn clear_cache(&mut self) {
        self.cache.clear();
        self.cache_bytes = 0;
        self.watched.clear();
    }

    fn rebuild_watched(&mut self) {
        self.watched.clear();
        self.cache_bytes = 0;
        for (key, entry) in &self.cache {
            self.cache_bytes = self.cache_bytes.saturating_add(cache_entry_bytes(key, entry));
            if let Some(footprint) = entry.inputs.footprint() {
                watch_footprint(&mut self.watched, footprint);
            }
        }
    }

    fn own_bytes(&self) -> usize {
        let bucket = std::mem::size_of::<CacheKey>() + std::mem::size_of::<CachedExpansion>() + 1;
        let spare_buckets = self.cache.capacity().saturating_sub(self.cache.len());
        std::mem::size_of::<Self>()
            .saturating_add(self.loaded.capacity().saturating_mul(std::mem::size_of::<(Recorded, u64)>()))
            .saturating_add(self.seen_fields.capacity().saturating_mul(std::mem::size_of::<(Recorded, u64)>()))
            .saturating_add(self.watched.capacity().saturating_mul(std::mem::size_of::<(TableId, u64)>()))
            .saturating_add(self.cache_bytes)
            .saturating_add(self.cache.len())
            .saturating_add(spare_buckets.saturating_mul(bucket))
    }

    fn tables_bytes(&self, seen_ptrs: &mut HashSet<usize>) -> usize {
        let mut total = 0usize;
        for &(table, _) in &self.loaded {
            let view = &self.frame.tables[table.index()];
            if seen_ptrs.insert(view.table_ptr()) {
                total = total.saturating_add(view.retained_bytes());
            }
        }
        total
    }

    fn total_bytes(&self) -> usize {
        let mut seen = HashSet::new();
        self.own_bytes().saturating_add(self.tables_bytes(&mut seen))
    }

    fn advance(&mut self, reader: &Reader, line: &Line, hour: i32) -> Result<(), String> {
        let revision = reader.revision();
        if self.revision != revision {
            *self = Self::unread(revision, hour);
            return Ok(());
        }
        if self.hour == hour {
            return Ok(());
        }
        let prev = self.hour;
        if self.cache.is_empty() && self.loaded.is_empty() {
            self.hour = hour;
            self.frame.hour = hour;
            return Ok(());
        }
        let mut query_watched = self.watched.clone();
        let mut queried_masks: Vec<(Recorded, u64)> = Vec::with_capacity(self.loaded.len());
        for &(table, valid_mask) in &self.loaded {
            let table_id = TableId::from(table);
            let seen = self.seen_fields.iter().find(|&&(held, _)| held == table).map_or(0, |&(_, mask)| mask);
            let cached = self.watched.iter().find(|&&(held, _)| held == table_id).map_or(0, |&(_, mask)| mask);
            let query_mask = valid_mask & (seen | cached);
            queried_masks.push((table, query_mask));
            if let Some((_, mask)) = query_watched.iter_mut().find(|(held, _)| *held == table_id) {
                *mask |= query_mask;
            } else {
                query_watched.push((table_id, query_mask));
            }
        }
        let (low, high) = if prev < hour { (prev, hour) } else { (hour, prev) };
        let from = At { revision, line: line.id, hour: low };
        let to = At { revision, line: line.id, hour: high };
        let generation = Generation::new(0);
        let mut batch = reader.batch(&generation);
        batch.follow(recording::Follow::Own);
        let asked = batch.table_changes(&from, &to, &query_watched);
        let changes = recording::run_inline(|| batch.run(None)).take(asked).map_err(refused)?;
        self.hour = hour;
        self.frame.hour = hour;
        let branch = changes.branch();
        let same_branch = self.branch.is_none_or(|held| held == branch);
        self.branch = Some(branch);
        self.frame.branch = branch;
        if !same_branch {
            self.clear_loaded();
            self.clear_cache();
            return Ok(());
        }
        let mut kept_loaded = Vec::with_capacity(self.loaded.len());
        self.loaded.clear();
        for (table, query_mask) in queried_masks {
            if let Some(changed) = changes.changed_fields(table) {
                kept_loaded.push((table, query_mask & !changed));
            } else {
                scoped::evict(&mut self.frame, table);
            }
        }
        self.loaded = kept_loaded;
        if self.cache.is_empty() {
            return Ok(());
        }
        let mask_changes = MaskChanges(&changes);
        let since = Since::span(branch, prev, hour, None, &mask_changes);
        let before_len = self.cache.len();
        self.cache.retain(|_, entry| entry.inputs.advance(&since));
        if self.cache.len() != before_len {
            self.rebuild_watched();
        }
        Ok(())
    }
}

pub(crate) struct Scripted<'a> {
    reader: &'a Reader,
    line: &'a Line,
    scripting: Result<Scripting, String>,
    content: OnceLock<Result<ScriptedContent, String>>,
    frame: Option<(u32, HeldFrame)>,
}

impl<'a> Scripted<'a> {
    pub(crate) fn new(reader: &'a Reader, line: &'a Line, scripting: Result<Scripting, String>) -> Self {
        Self { reader, line, scripting, content: OnceLock::new(), frame: None }
    }

    pub(crate) fn expand(&mut self, run: u32, hour: i32, slot: u32, key: &str, text: &str) -> Result<String, String> {
        if let Some(plain) = scoped::unscripted(key, text) {
            return plain;
        }
        let Self { reader, line, scripting, content, frame } = self;
        let scripting = scripting.as_ref().map_err(|why| scoped::not_evaluated(key, why))?;
        let content = content_of(content, scripting).map_err(|why| scoped::not_evaluated(key, why))?;
        let held = match frame {
            Some((held_run, held)) if *held_run == run => {
                held.advance(reader, line, hour).map_err(|why| scoped::not_evaluated(key, &why))?;
                held
            }
            slot => &mut slot.insert((run, HeldFrame::unread(reader.revision(), hour))).1,
        };
        expand_on(reader, line, scripting, content, held, (Scope::Country(slot), OwnedScope::Country(slot)), key, text, &[], None)
    }
}

fn content_of<'c>(content: &'c OnceLock<Result<ScriptedContent, String>>, scripting: &Scripting) -> Result<&'c ScriptedContent, &'c String> {
    content
        .get_or_init(|| {
            let prof_t0 = std::env::var_os("BATTLEPLAN_PROFILE_LIVE").map(|_| std::time::Instant::now());
            let _loading = scripting.content.layers.loading();
            let res = executable_tables::scope(scripting.tables, || {
                ScriptedContent::read(Arc::clone(&scripting.content), scripting.language.clone())
            });
            drop(_loading);
            if let Some(t0) = prof_t0 {
                let ms = t0.elapsed().as_secs_f64() * 1000.0;
                if ms >= 5.0 {
                    eprintln!("[PROF scripted] content_of {:.1}ms", ms);
                }
            }
            res
        })
        .as_ref()
}

fn default_initial_mask(table: Recorded) -> u64 {
    use replay_data::rows::{
        CountryCounterInputRow, CountryLinkRow, CountryRow, ReservedCountryNamingRow, mask,
    };
    match table {
        Recorded::Countries => mask::<CountryRow>(&["canonical_slot", "tag"]),
        Recorded::CountryLinks => mask::<CountryLinkRow>(&["canonical_slot"]),
        Recorded::CountryCounterInputs => mask::<CountryCounterInputRow>(&["owned_state_count"]),
        Recorded::ReservedCountryNaming => {
            mask::<ReservedCountryNamingRow>(&["owned_state_count", "original_tag_buckets"])
        }
        _ => table_full_mask(table),
    }
}

fn mask_for_table(table: Recorded, seen: &[(Recorded, u64)], learned: Option<&Mutex<HashMap<Recorded, u64>>>) -> u64 {
    let full = table_full_mask(table);
    let mut mask = seen.iter().find(|&&(t, _)| t == table).map_or(0, |&(_, m)| m);
    if let Some(learned) = learned
        && let Some(&m) = learned.lock().unwrap_or_else(PoisonError::into_inner).get(&table)
    {
        mask |= m;
    }
    mask &= full;
    if mask == 0 { default_initial_mask(table) & full } else { mask }
}

#[cfg(test)]
fn load_tables(reader: &Reader, line: &Line, hour: i32, needed: &[Recorded], held: &mut HeldFrame) -> io::Result<()> {
    let masked: Vec<(Recorded, u64)> = needed.iter().map(|&table| (table, table_full_mask(table))).collect();
    load_tables_masked(reader, line, hour, &masked, held)
}

fn load_tables_masked(reader: &Reader, line: &Line, hour: i32, needed: &[(Recorded, u64)], held: &mut HeldFrame) -> io::Result<()> {
    let mut to_load: Vec<(Recorded, u64)> = Vec::new();
    for &(table, want) in needed {
        let full = table_full_mask(table);
        let existing = held.loaded.iter().find(|&&(held_table, _)| held_table == table).map_or(0, |&(_, m)| m);
        let want_clamped = if want == 0 { full } else { want & full };
        if (want_clamped & !existing) == 0 && held.loaded.iter().any(|&(held_table, _)| held_table == table) {
            continue;
        }
        let target = (existing | want_clamped) & full;
        if let Some((_, m)) = to_load.iter_mut().find(|(t, _)| *t == table) {
            *m |= target;
        } else {
            to_load.push((table, target));
        }
    }
    if to_load.is_empty() {
        return Ok(());
    }
    let at = At { revision: reader.revision(), line: line.id, hour };
    let masked: Vec<(TableId, u64)> = to_load.iter().map(|&(table, mask)| (TableId::from(table), mask)).collect();
    let generation = Generation::new(0);
    let mut batch = reader.batch(&generation);
    batch.follow(recording::Follow::Own);
    let asked = batch.rows_masked(&at, &masked);
    let rows = recording::run_inline(|| batch.run(None)).take(asked).map_err(|refusal| io::Error::other(refused(refusal)))?;
    let recorded_tables: Vec<Recorded> = to_load.iter().map(|&(table, _)| table).collect();
    scoped::merge(&mut held.frame, &recorded_tables, rows.frame());
    held.branch = Some(held.frame.branch);
    for (table, mask) in to_load {
        if let Some((_, valid)) = held.loaded.iter_mut().find(|(held_table, _)| *held_table == table) {
            *valid = mask;
        } else {
            held.loaded.push((table, mask));
        }
    }
    Ok(())
}

#[expect(clippy::too_many_arguments, reason = "scripted expansion needs the reader, line, scripting content, frame cache, scope, text and any pre-probed table needs")]
fn expand_on(reader: &Reader, line: &Line, scripting: &Scripting, content: &ScriptedContent, held: &mut HeldFrame, scope: (Scope<'_>, OwnedScope), key: &str, text: &str, pre_needed: &[Recorded], learned: Option<&Mutex<HashMap<Recorded, u64>>>) -> Result<String, String> {
    let (scope, owned) = scope;
    let cache_key: CacheKey = (owned, key.to_owned(), text.to_owned());
    if let Some(cached) = held.cache.get(&cache_key) {
        return cached.result.clone();
    }
    let prof = std::env::var_os("BATTLEPLAN_PROFILE_LIVE").is_some();
    let t_total = prof.then(std::time::Instant::now);
    let t_pre = prof.then(std::time::Instant::now);
    if !pre_needed.is_empty() {
        let pre_masked: Vec<(Recorded, u64)> = pre_needed
            .iter()
            .filter(|table| !held.loaded.iter().any(|&(held_table, _)| held_table == **table))
            .map(|&table| (table, mask_for_table(table, &held.seen_fields, learned)))
            .collect();
        if !pre_masked.is_empty()
            && let Err(error) = load_tables_masked(reader, line, held.hour, &pre_masked, held)
        {
            return Err(scoped::not_evaluated(key, &error.to_string()));
        }
    }
    let pre_ms = t_pre.map_or(0.0, |t| t.elapsed().as_secs_f64() * 1000.0);
    let at = At { revision: reader.revision(), line: line.id, hour: held.hour };
    let mut read_ms = 0.0f64;
    let mut read_tables: Vec<(Recorded, f64)> = Vec::new();
    let mut eval_ms = 0.0f64;
    loop {
        let mut loaded = std::mem::take(&mut held.loaded);
        let seen_snapshot = &held.seen_fields;
        let mut read = |needed: &[Recorded], frame: &mut DecodedFrame| -> io::Result<()> {
            let t_r = prof.then(std::time::Instant::now);
            let masked: Vec<(Recorded, u64)> = needed
                .iter()
                .map(|&table| (table, mask_for_table(table, seen_snapshot, learned)))
                .collect();
            let ask_tables: Vec<(TableId, u64)> = masked.iter().map(|&(table, mask)| (TableId::from(table), mask)).collect();
            let generation = Generation::new(0);
            let mut batch = reader.batch(&generation);
            batch.follow(recording::Follow::Own);
            let asked = batch.rows_masked(&at, &ask_tables);
            let rows = recording::run_inline(|| batch.run(None)).take(asked).map_err(|refusal| io::Error::other(refused(refusal)))?;
            scoped::merge(frame, needed, rows.frame());
            for (table, mask) in masked {
                if let Some((_, valid)) = loaded.iter_mut().find(|(held_table, _)| *held_table == table) {
                    *valid = mask;
                } else {
                    loaded.push((table, mask));
                }
            }
            if let Some(t) = t_r {
                let dt = t.elapsed().as_secs_f64() * 1000.0;
                read_ms += dt;
                for &tbl in needed {
                    read_tables.push((tbl, (dt * 10.0).round() / 10.0));
                }
            }
            Ok(())
        };
        let evaluation = Evaluation { localisation: &scripting.localisation, content, scope, key, text };
        let t_e = prof.then(std::time::Instant::now);
        let expanded = executable_tables::scope(scripting.tables, || scoped::expand_captured(&mut held.frame, evaluation, &mut read));
        if let Some(t) = t_e {
            eval_ms += t.elapsed().as_secs_f64() * 1000.0;
        }
        held.loaded = loaded;
        if !held.loaded.is_empty() {
            held.branch = Some(held.frame.branch);
        }
        match expanded {
            Ok((result, inputs)) => {
                let stale = stale_table_masks(&held.loaded, inputs.as_ref());
                if !stale.is_empty() {
                    let mut reload: Vec<(Recorded, u64)> = Vec::with_capacity(stale.len());
                    for (table, missing) in stale {
                        let prev = held.loaded.iter().find(|&&(held_table, _)| held_table == table).map_or(0, |&(_, m)| m);
                        let want = (prev | missing) & table_full_mask(table);
                        held.loaded.retain(|&(held_table, _)| held_table != table);
                        scoped::evict(&mut held.frame, table);
                        reload.push((table, want));
                    }
                    if let Err(error) = load_tables_masked(reader, line, held.hour, &reload, held) {
                        return Err(scoped::not_evaluated(key, &error.to_string()));
                    }
                    continue;
                }
                if let Some(t0) = t_total {
                    let ms = t0.elapsed().as_secs_f64() * 1000.0;
                    if ms >= 10.0 {
                        eprintln!(
                            "[PROF scripted-detail] {:.1}ms (pre={:.1}ms eval={:.1}ms read={:.1}ms read_tbls={:?}) key={}",
                            ms, pre_ms, eval_ms - read_ms, read_ms, read_tables, key
                        );
                    }
                }
                if let Some(inputs) = inputs {
                    record_seen_inputs(&mut held.seen_fields, &inputs);
                    if let Some(learned) = learned {
                        let mut guard = learned.lock().unwrap_or_else(PoisonError::into_inner);
                        for &(table, mask) in &held.seen_fields {
                            *guard.entry(table).or_insert(0) |= mask;
                        }
                    }
                    if let Some(footprint) = inputs.footprint() {
                        let footprint_copy = footprint.to_vec();
                        let entry = CachedExpansion { inputs, result: result.clone() };
                        let entry_bytes = cache_entry_bytes(&cache_key, &entry);
                        if entry_bytes <= FRAME_CACHE_BYTES {
                            if held.cache.len() >= CACHE_CAP || held.cache_bytes.saturating_add(entry_bytes) > FRAME_CACHE_BYTES {
                                held.clear_cache();
                            }
                            watch_footprint(&mut held.watched, &footprint_copy);
                            if let Some(prev) = held.cache.insert(cache_key.clone(), entry) {
                                held.cache_bytes = held.cache_bytes.saturating_sub(cache_entry_bytes(&cache_key, &prev));
                            }
                            held.cache_bytes = held.cache_bytes.saturating_add(entry_bytes);
                        }
                    }
                }
                return result;
            }
            Err(error) => return Err(scoped::not_evaluated(key, &error.to_string())),
        }
    }
}

type ResultKey = (i32, OwnedScope, String, String);

fn owned_scope_bytes(scope: &OwnedScope) -> usize {
    match scope {
        OwnedScope::Country(_) | OwnedScope::Faction(_) => 0,
        OwnedScope::Tag(tag) => tag.capacity(),
        OwnedScope::Occurrence(o) => {
            let mut total = o.scopes.capacity().saturating_mul(std::mem::size_of::<dataset::OccurrenceScope>());
            for held in &o.scopes {
                if let dataset::Holds::Unproven(why) = &held.holds {
                    total = total.saturating_add(why.len());
                }
                if let Some(names) = &held.names {
                    for name in names {
                        total = total.saturating_add(name.len());
                    }
                }
            }
            total
        }
    }
}

fn cache_entry_bytes(key: &CacheKey, entry: &CachedExpansion) -> usize {
    let val_bytes = match &entry.result {
        Ok(s) | Err(s) => s.capacity(),
    };
    std::mem::size_of::<CacheKey>()
        .saturating_add(std::mem::size_of::<CachedExpansion>())
        .saturating_add(owned_scope_bytes(&key.0))
        .saturating_add(key.1.capacity())
        .saturating_add(key.2.capacity())
        .saturating_add(val_bytes)
        .saturating_add(entry.inputs.memory_bytes())
}

fn result_entry_bytes(key: &ResultKey, value: &Result<String, String>) -> usize {
    let val_bytes = match value {
        Ok(s) | Err(s) => s.capacity(),
    };
    std::mem::size_of::<ResultKey>()
        .saturating_add(std::mem::size_of::<Result<String, String>>())
        .saturating_add(owned_scope_bytes(&key.1))
        .saturating_add(key.2.capacity())
        .saturating_add(key.3.capacity())
        .saturating_add(val_bytes)
}

struct ResultCache {
    revision: recording::Revision,
    current: HashMap<ResultKey, Result<String, String>>,
    previous: HashMap<ResultKey, Result<String, String>>,
    current_bytes: usize,
    previous_bytes: usize,
}

impl ResultCache {
    fn new(revision: recording::Revision) -> Self {
        Self { revision, current: HashMap::new(), previous: HashMap::new(), current_bytes: 0, previous_bytes: 0 }
    }

    fn reset_if_stale(&mut self, revision: recording::Revision) {
        if self.revision != revision {
            self.revision = revision;
            self.clear();
        }
    }

    fn bytes(&self) -> usize {
        self.current_bytes.saturating_add(self.previous_bytes)
    }

    fn clear(&mut self) {
        self.current.clear();
        self.current.shrink_to_fit();
        self.previous.clear();
        self.previous.shrink_to_fit();
        self.current_bytes = 0;
        self.previous_bytes = 0;
    }

    fn rollover(&mut self) {
        self.previous = std::mem::take(&mut self.current);
        self.previous_bytes = std::mem::take(&mut self.current_bytes);
    }

    fn get(&mut self, revision: recording::Revision, key: &ResultKey) -> Option<Result<String, String>> {
        self.reset_if_stale(revision);
        if let Some(hit) = self.current.get(key) {
            return Some(hit.clone());
        }
        if let Some(hit) = self.previous.remove(key) {
            let entry_bytes = result_entry_bytes(key, &hit);
            self.previous_bytes = self.previous_bytes.saturating_sub(entry_bytes);
            let result = hit.clone();
            if entry_bytes <= RESULT_CACHE_HALF_BYTES {
                if self.current.len() >= RESULT_CACHE_HALF_CAP || self.current_bytes.saturating_add(entry_bytes) > RESULT_CACHE_HALF_BYTES {
                    self.rollover();
                }
                self.current_bytes = self.current_bytes.saturating_add(entry_bytes);
                self.current.insert(key.clone(), hit);
            }
            return Some(result);
        }
        None
    }

    fn insert(&mut self, revision: recording::Revision, key: ResultKey, value: Result<String, String>) {
        self.reset_if_stale(revision);
        let entry_bytes = result_entry_bytes(&key, &value);
        if entry_bytes > RESULT_CACHE_HALF_BYTES {
            return;
        }
        if self.current.len() >= RESULT_CACHE_HALF_CAP || self.current_bytes.saturating_add(entry_bytes) > RESULT_CACHE_HALF_BYTES {
            self.rollover();
        }
        if let Some(prev) = self.current.insert(key.clone(), value) {
            self.current_bytes = self.current_bytes.saturating_sub(result_entry_bytes(&key, &prev));
        }
        self.current_bytes = self.current_bytes.saturating_add(entry_bytes);
    }
}

#[derive(Default)]
struct FramePool {
    frames: Vec<(recording::Revision, i32, Arc<Mutex<HeldFrame>>)>,
}

impl FramePool {
    fn acquire(&mut self, revision: recording::Revision, hour: i32) -> Arc<Mutex<HeldFrame>> {
        if let Some(pos) = self.frames.iter().position(|&(rev, h, _)| rev == revision && h == hour) {
            let entry = self.frames.remove(pos);
            let slot = Arc::clone(&entry.2);
            self.frames.push(entry);
            return slot;
        }
        // Reuse an uncontended slot on the same revision regardless of hour distance:
        // HeldFrame::advance uses O(1) table_changes across any span on the branch.
        let nearest = self
            .frames
            .iter()
            .enumerate()
            .filter(|(_, (rev, _, slot))| *rev == revision && Arc::strong_count(slot) == 1)
            .min_by_key(|(_, (_, h, _))| h.abs_diff(hour))
            .map(|(pos, _)| pos);
        if let Some(pos) = nearest {
            let mut entry = self.frames.remove(pos);
            entry.1 = hour;
            let slot = Arc::clone(&entry.2);
            self.frames.push(entry);
            return slot;
        }
        let slot = Arc::new(Mutex::new(HeldFrame::unread(revision, hour)));
        while self.frames.len() >= HELD_FRAMES_CAP {
            if let Some(victim) = self.frames.iter().position(|(_, _, s)| Arc::strong_count(s) == 1) {
                self.frames.remove(victim);
            } else {
                break;
            }
        }
        self.frames.push((revision, hour, Arc::clone(&slot)));
        slot
    }

    fn post_eval(&mut self, slot: &Arc<Mutex<HeldFrame>>) {
        if let Some(keep_slot) = self.frames.iter().position(|(_, _, s)| Arc::ptr_eq(s, slot)) {
            self.enforce_cap(keep_slot);
        }
    }

    fn bytes(&self) -> usize {
        let mut seen_ptrs = HashSet::new();
        self.frames
            .iter()
            .filter_map(|(_, _, slot)| slot.try_lock().ok())
            .map(|held| held.own_bytes().saturating_add(held.tables_bytes(&mut seen_ptrs)))
            .sum()
    }

    fn enforce_cap(&mut self, keep_slot: usize) {
        self.enforce_cap_with(keep_slot, FRAME_POOL_BYTES);
    }

    fn enforce_cap_with(&mut self, mut keep_slot: usize, cap_bytes: usize) {
        let keep_over = self
            .frames
            .get(keep_slot)
            .and_then(|(_, _, slot)| slot.try_lock().ok().map(|held| held.total_bytes() > cap_bytes))
            .unwrap_or(false);
        if keep_over {
            self.frames.remove(keep_slot);
            return;
        }
        while self.bytes() > cap_bytes && self.frames.len() > 1 {
            let victim = if keep_slot == 0 { 1 } else { 0 };
            self.frames.remove(victim);
            if victim < keep_slot {
                keep_slot -= 1;
            }
        }
        if self.bytes() > cap_bytes {
            self.frames.clear();
        }
    }

    fn clear(&mut self) {
        self.frames.clear();
        self.frames.shrink_to_fit();
    }
}

type FlightSlot = Arc<(Mutex<Option<Result<String, String>>>, Condvar)>;
type FlightMap = HashMap<(recording::Revision, ResultKey), FlightSlot>;

struct FlightGuard<'a> {
    map: &'a Mutex<FlightMap>,
    key: Option<(recording::Revision, ResultKey)>,
    slot: FlightSlot,
    done: bool,
}

impl FlightGuard<'_> {
    fn finish(mut self, answer: &Result<String, String>) {
        if let Some(key) = self.key.take() {
            self.map.lock().unwrap_or_else(PoisonError::into_inner).remove(&key);
        }
        *self.slot.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(answer.clone());
        self.slot.1.notify_all();
        self.done = true;
    }
}

impl Drop for FlightGuard<'_> {
    fn drop(&mut self) {
        if !self.done {
            if let Some(key) = self.key.take() {
                self.map.lock().unwrap_or_else(PoisonError::into_inner).remove(&key);
            }
            *self.slot.0.lock().unwrap_or_else(PoisonError::into_inner) =
                Some(Err("scripted text evaluation aborted".into()));
            self.slot.1.notify_all();
        }
    }
}

pub(crate) struct OnLine {
    reader: Reader,
    line: Line,
    localised: Localised,
    content: OnceLock<Result<ScriptedContent, String>>,
    frames: Mutex<FramePool>,
    results: Mutex<ResultCache>,
    in_flight: Mutex<FlightMap>,
    learned_fields: Mutex<HashMap<Recorded, u64>>,
    release_gen: AtomicU64,
}

impl OnLine {
    pub(crate) fn new(reader: Reader, line: Line, localised: Localised) -> Self {
        let revision = reader.revision();
        Self {
            reader,
            line,
            localised,
            content: OnceLock::new(),
            frames: Mutex::new(FramePool::default()),
            results: Mutex::new(ResultCache::new(revision)),
            in_flight: Mutex::new(HashMap::new()),
            learned_fields: Mutex::new(HashMap::new()),
            release_gen: AtomicU64::new(0),
        }
    }
}

impl ScriptedSource for OnLine {
    fn expand(&self, scope: dataset::Scope<'_>, hour: i32, key: &str, text: &str) -> Result<String, String> {
        if let Some(plain) = scoped::unscripted(key, text) {
            return plain;
        }
        let gen_before = self.release_gen.load(Ordering::Acquire);
        let revision = self.reader.revision();
        let owned = match scope {
            dataset::Scope::Country(slot) => OwnedScope::Country(slot),
            dataset::Scope::Tag(tag) => OwnedScope::Tag(tag.to_owned()),
            dataset::Scope::Faction(faction) => OwnedScope::Faction(faction),
            dataset::Scope::Occurrence(held) => OwnedScope::Occurrence(held.clone()),
        };
        let result_key: ResultKey = (hour, owned.clone(), key.to_owned(), text.to_owned());
        if let Some(cached) = self.results.lock().unwrap_or_else(PoisonError::into_inner).get(revision, &result_key) {
            return cached;
        }
        // Singleflight dedup: if another thread is already evaluating the exact same
        // (revision, hour, scope, key, text), wait for its result instead of acquiring
        // a second HeldFrame and reading the same tables twice.
        let flight_key = (revision, result_key.clone());
        let guard = {
            let mut flights = self.in_flight.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(existing) = flights.get(&flight_key).cloned() {
                drop(flights);
                let mut state = existing.0.lock().unwrap_or_else(PoisonError::into_inner);
                loop {
                    if let Some(ans) = state.as_ref() {
                        return ans.clone();
                    }
                    state = existing.1.wait(state).unwrap_or_else(PoisonError::into_inner);
                }
            }
            let slot: FlightSlot = Arc::new((Mutex::new(None), Condvar::new()));
            flights.insert(flight_key.clone(), Arc::clone(&slot));
            FlightGuard {
                map: &self.in_flight,
                key: Some(flight_key),
                slot,
                done: false,
            }
        };
        let scripting = match self.localised.scripting().map_err(|why| scoped::not_evaluated(key, &why)) {
            Ok(s) => s,
            Err(e) => {
                let res = Err(e);
                guard.finish(&res);
                return res;
            }
        };
        let content = match content_of(&self.content, &scripting).map_err(|why| scoped::not_evaluated(key, why)) {
            Ok(c) => c,
            Err(e) => {
                let res = Err(e);
                guard.finish(&res);
                return res;
            }
        };
        let occurrence;
        let eval_scope = match scope {
            dataset::Scope::Country(slot) => Scope::Country(slot),
            dataset::Scope::Tag(tag) => Scope::Tag(tag),
            dataset::Scope::Faction(faction) => Scope::Faction(faction),
            dataset::Scope::Occurrence(held) => {
                occurrence = occurrence_scopes(held);
                Scope::Occurrence(&occurrence)
            }
        };
        let evaluation = Evaluation { localisation: &scripting.localisation, content, scope: eval_scope, key, text };
        let (needed, probed) = executable_tables::scope(scripting.tables, || scoped::probe_unread(hour, evaluation));
        let answer = if needed.is_empty() {
            probed
        } else {
            let prof_t0 = std::env::var_os("BATTLEPLAN_PROFILE_LIVE").map(|_| std::time::Instant::now());
            let slot = self.frames.lock().unwrap_or_else(PoisonError::into_inner).acquire(revision, hour);
            let out = recording::run_inline(|| {
                let mut held = slot.lock().unwrap_or_else(PoisonError::into_inner);
                held.advance(&self.reader, &self.line, hour).map_err(|why| scoped::not_evaluated(key, &why))?;
                expand_on(&self.reader, &self.line, &scripting, content, &mut held, (eval_scope, owned), key, text, &needed, Some(&self.learned_fields))
            });
            let mut guard = self.frames.lock().unwrap_or_else(PoisonError::into_inner);
            if self.release_gen.load(Ordering::Acquire) != gen_before {
                guard.clear();
            } else {
                guard.post_eval(&slot);
            }
            if let Some(t0) = prof_t0 {
                let ms = t0.elapsed().as_secs_f64() * 1000.0;
                if ms >= 10.0 {
                    eprintln!("[PROF scripted] expand {:.1}ms h={} key={} needed={:?}", ms, hour, key, needed);
                }
            }
            out
        };
        let mut results = self.results.lock().unwrap_or_else(PoisonError::into_inner);
        if self.release_gen.load(Ordering::Acquire) == gen_before {
            results.insert(revision, result_key, answer.clone());
        }
        drop(results);
        guard.finish(&answer);
        answer
    }

    fn cache_bytes(&self) -> usize {
        let frames = self.frames.lock().unwrap_or_else(PoisonError::into_inner).bytes();
        let results = self.results.lock().unwrap_or_else(PoisonError::into_inner).bytes();
        frames.saturating_add(results)
    }

    fn release_caches(&self) {
        self.release_gen.fetch_add(1, Ordering::AcqRel);
        self.frames.lock().unwrap_or_else(PoisonError::into_inner).clear();
        self.results.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }

    fn warm(&self) {
        if let Ok(scripting) = self.localised.scripting() {
            let _ = content_of(&self.content, &scripting);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_tables_flags_only_tables_with_invalid_read_columns() {
        let countries = Recorded::Countries;
        let links = Recorded::CountryLinks;
        let tag_read = TableRead::fields(countries, &["tag"]);
        let slot_read = TableRead::fields(countries, &["canonical_slot"]);
        let loaded = vec![(countries, tag_read.fields), (links, table_full_mask(links))];
        let frame = scoped::unread(1);

        let (_, tag_inputs) = dashboard_text::triggers::inputs::capture(&frame, || {
            dashboard_text::triggers::inputs::read(Key::Fields(countries, tag_read.fields), &());
        });
        assert!(stale_tables(&loaded, Some(&tag_inputs)).is_empty(), "a read covered by valid_mask needs no reload");

        let (_, slot_inputs) = dashboard_text::triggers::inputs::capture(&frame, || {
            dashboard_text::triggers::inputs::read(Key::Fields(countries, slot_read.fields), &());
        });
        assert_eq!(stale_tables(&loaded, Some(&slot_inputs)), vec![countries], "a read touching a cleared column flags only that table");

        let (_, date_inputs) = dashboard_text::triggers::inputs::capture(&frame, || {
            dashboard_text::triggers::inputs::read(Key::Text(TextQuery::DateProperty("GetYear".to_owned())), &());
            dashboard_text::triggers::inputs::read(Key::Fields(countries, tag_read.fields), &());
        });
        assert!(stale_tables(&loaded, Some(&date_inputs)).is_empty(), "a date property reads frame.hour and triggers no table reload");

        let mut seen = Vec::new();
        record_seen_inputs(&mut seen, &slot_inputs);
        assert_eq!(seen, vec![(countries, slot_read.fields)]);
    }

    #[test]
    fn result_cache_keeps_entries_across_rollover_and_resets_on_revision() {
        let rev1 = recording::Revision { number: 1, length: 100, root: [0; 16] };
        let rev2 = recording::Revision { number: 2, length: 200, root: [0; 16] };
        let mut cache = ResultCache::new(rev1);
        let hot = (100, OwnedScope::Country(1), "k".to_owned(), "[Root.GetName]".to_owned());
        cache.insert(rev1, hot.clone(), Ok("Germany".to_owned()));
        for i in 0..RESULT_CACHE_HALF_CAP {
            cache.insert(rev1, (200 + i as i32, OwnedScope::Country(2), "k".to_owned(), "v".to_owned()), Ok("Other".to_owned()));
        }
        assert_eq!(cache.get(rev1, &hot), Some(Ok("Germany".to_owned())), "hot entry survives rollover into previous generation");
        assert_eq!(cache.get(rev2, &hot), None, "revision change invalidates cached results");

        // Byte cap skips oversized entries and clear() releases all tracked bytes.
        let huge = (300, OwnedScope::Country(3), "k".to_owned(), "x".repeat(RESULT_CACHE_HALF_BYTES + 1));
        cache.insert(rev2, huge.clone(), Ok("big".to_owned()));
        assert_eq!(cache.get(rev2, &huge), None, "oversized entry is skipped rather than retained");
        cache.insert(rev2, hot.clone(), Ok("Germany".to_owned()));
        assert!(cache.current_bytes > 0);
        cache.clear();
        assert_eq!(cache.current_bytes, 0);
        assert_eq!(cache.previous_bytes, 0);
        assert_eq!(cache.get(rev2, &hot), None);
    }

    #[test]
    fn frame_pool_separates_live_and_historical_hours() {
        let rev = recording::Revision { number: 1, length: 100, root: [0; 16] };
        let mut pool = FramePool::default();
        let live = pool.acquire(rev, 60_812_000);
        assert_eq!(live.lock().unwrap().hour, 60_812_000);
        pool.post_eval(&live);
        drop(live);
        let hist = pool.acquire(rev, 60_811_000);
        assert_eq!(hist.lock().unwrap().hour, 60_811_000);
        pool.post_eval(&hist);
        drop(hist);
        assert_eq!(pool.frames.len(), 2, "far historical hour gets its own held frame");
        let near_hist = pool.acquire(rev, 60_811_024);
        assert_eq!(near_hist.lock().unwrap().hour, 60_811_000, "nearby historical hour reuses the historical frame instead of allocating");
        pool.post_eval(&near_hist);
        drop(near_hist);
        assert_eq!(pool.frames.len(), 2);
        let back_live = pool.acquire(rev, 60_812_000);
        assert_eq!(back_live.lock().unwrap().hour, 60_812_000, "live hour frame stays intact");
        pool.post_eval(&back_live);
        drop(back_live);
    }

    #[test]
    fn load_tables_runs_reader_batches_inline_to_prevent_rayon_mutex_deadlock() {
        use std::ops::{Range, RangeInclusive};
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        use std::thread::ThreadId;

        use recording::source::{Changes, Chunks, Epoch, EpochEntry, EpochParts, Lexicon, LogRows, Plane, Refresh, RunInfo, Segment, Source, TableInfo, YearPage, state_fields};
        use recording::{Carry, ColumnId, Facts, Kind, Limits, Revision, RunId, Standing};
        use replay_data::scope::CaptureMode;

        struct SpySource {
            facts: Facts,
            runs: Vec<RunInfo>,
            caller: ThreadId,
            calls: AtomicUsize,
            off_thread: AtomicBool,
        }

        impl Source for SpySource {
            fn revision(&self) -> Revision {
                Revision { number: 1, length: 0, root: [0; 16] }
            }
            fn facts(&self) -> &Facts {
                &self.facts
            }
            fn runs(&self) -> &[RunInfo] {
                &self.runs
            }
            fn year(&self, _: RunId, _: ColumnId, _: u32) -> io::Result<YearPage> {
                Ok(YearPage { epochs: vec![EpochEntry { first: 1, last: 10, closed: true, keys: 1, changes: 0, parts: EpochParts::default() }] })
            }
            fn epoch(&self, _: RunId, _: ColumnId, _: &EpochEntry, _: Chunks) -> io::Result<Epoch> {
                self.calls.fetch_add(1, Ordering::Relaxed);
                if std::thread::current().id() != self.caller {
                    self.off_thread.store(true, Ordering::Relaxed);
                }
                Ok(Epoch { first: 1, last: 10, snapshot: Plane::new(Kind::I32), changes: Changes::new(Kind::I32) })
            }
            fn keys(&self, _: RunId, _: TableId) -> io::Result<Vec<recording::Key>> {
                Ok(vec![0])
            }
            fn lexicon(&self, _: RunId) -> io::Result<Lexicon> {
                Ok(Lexicon::default())
            }
            fn log(&self, _: RunId, _: TableId, _: Range<u64>) -> io::Result<LogRows> {
                unreachable!()
            }
            fn births(&self, _: RunId, _: TableId, _: RangeInclusive<i32>) -> io::Result<Range<u64>> {
                unreachable!()
            }
        }

        let wanted = [Recorded::Countries, Recorded::CountryLinks, Recorded::States];
        let mut tables: Vec<TableInfo> = wanted
            .iter()
            .map(|&rec| {
                let schema = rec.schema();
                let kinds = vec![Kind::I32; schema.len()];
                let fields = state_fields(false, schema.len());
                TableInfo {
                    table: TableId::from(rec),
                    title: Arc::from(format!("{rec:?}")),
                    kinds,
                    fields,
                    owner: None,
                    log: false,
                    truncatable: false,
                    capture: CaptureMode::Full,
                    carry: Carry::None,
                    added: Vec::new(),
                    refresh: Refresh::Hourly,
                    standing: vec![(1, Standing::Complete)],
                    years: 1,
                    refused: None,
                }
            })
            .collect();
        tables.sort_by_key(|t| t.table);
        let run = RunInfo {
            id: RunId(0),
            first: 1,
            last: 10,
            live: false,
            loaded: None,
            segments: vec![Segment { first: 1, last: 10, gap_after: None }],
            parent: None,
            candidates: Vec::new(),
            spool_branch: None,
            tables,
        };
        let spy = Arc::new(SpySource { facts: Facts::default(), runs: vec![run], caller: std::thread::current().id(), calls: AtomicUsize::new(0), off_thread: AtomicBool::new(false) });
        let reader = Reader::from_source(Arc::clone(&spy) as Arc<dyn Source>, Limits::default());
        let line = reader.line(0, &recording::Choices::default()).unwrap();
        let mut held = HeldFrame::unread(reader.revision(), 1);
        let res = load_tables(&reader, &line, 1, &wanted, &mut held);
        assert!(res.is_ok(), "load_tables failed: {res:?} (calls={})", spy.calls.load(Ordering::Relaxed));
        assert!(spy.calls.load(Ordering::Relaxed) > 16, "wanted tables have enough lanes to trigger Rayon fan-out (calls={})", spy.calls.load(Ordering::Relaxed));
        assert!(
            !spy.off_thread.load(Ordering::Relaxed),
            "scripted table loads run while holding OnLine::frames and must execute reader batches inline so they cannot deadlock Rayon workers waiting on that mutex"
        );
    }

    #[test]
    fn frame_pool_and_result_cache_charge_real_sizes_and_enforce_aggregate_caps() {
        use replay_data::rows::{CountryRow, TableRows};
        use replay_frame::frame::{SharedView, TableView};

        let rev = recording::Revision { number: 1, length: 100, root: [0; 16] };

        let make_frame = |hour: i32, row_count: usize| {
            let mut held = HeldFrame::unread(rev, hour);
            let rows: Vec<CountryRow> = (0..row_count)
                .map(|i| CountryRow {
                    canonical_slot: i as u32,
                    tag: format!("C{i:03}").into_bytes(),
                    ..Default::default()
                })
                .collect();
            let view = SharedView::from(TableView::Complete(TableRows::Countries(rows)));
            held.frame.tables[Recorded::Countries.index()] = view;
            held.loaded.push((Recorded::Countries, table_full_mask(Recorded::Countries)));
            held
        };

        let small = make_frame(1, 2);
        let large = make_frame(2, 200);
        assert!(
            large.total_bytes() > small.total_bytes() + 30_000,
            "frames with the same table count must report bytes proportional to decoded rows (small={}, large={})",
            small.total_bytes(),
            large.total_bytes()
        );

        // Shared Arc<TableView> across two frames is counted once in FramePool::bytes().
        let mut shared_copy = HeldFrame::unread(rev, 3);
        shared_copy.frame.tables[Recorded::Countries.index()] = large.frame.tables[Recorded::Countries.index()].clone();
        shared_copy.loaded.push((Recorded::Countries, table_full_mask(Recorded::Countries)));
        let large_bytes = large.total_bytes();
        let wrap = |f: HeldFrame| (f.revision, f.hour, Arc::new(Mutex::new(f)));
        let mut pool = FramePool { frames: vec![wrap(large), wrap(shared_copy)] };
        let combined = pool.bytes();
        assert!(
            combined < large_bytes * 2,
            "shared TableView Arc must be counted once across frames (single={large_bytes}, combined={combined})"
        );

        // Aggregate cap evicts older frames when multiple individually admissible frames exceed cap.
        let f1 = make_frame(10, 60);
        let f2 = make_frame(20, 60);
        let f3 = make_frame(30, 60);
        let single_bytes = f1.total_bytes();
        let cap = single_bytes + single_bytes / 2;
        pool = FramePool { frames: vec![wrap(f1), wrap(f2), wrap(f3)] };
        pool.enforce_cap_with(2, cap);
        assert_eq!(pool.frames.len(), 1, "aggregate cap evicts older frames to stay within cap");
        assert_eq!(pool.frames[0].1, 30, "kept slot is retained");
        assert!(pool.bytes() <= cap);

        // Single oversized frame is not retained.
        let huge = make_frame(40, 200);
        let small_cap = huge.total_bytes() / 2;
        pool = FramePool { frames: vec![wrap(huge)] };
        pool.enforce_cap_with(0, small_cap);
        assert!(pool.frames.is_empty(), "single oversized frame must not be retained");

        // OccurrenceScope Unproven/names strings are charged and oversized occurrence results are skipped.
        let big_occ = dataset::Occurrence {
            scopes: vec![dataset::OccurrenceScope {
                holds: dataset::Holds::Unproven(Arc::from("u".repeat(RESULT_CACHE_HALF_BYTES + 1))),
                names: Some([Arc::from("a"), Arc::from("b"), Arc::from("c")]),
                root: 0,
                from: 0,
                prev: 0,
            }],
        };
        let occ_key: ResultKey = (1, OwnedScope::Occurrence(big_occ), "k".to_owned(), "v".to_owned());
        assert!(result_entry_bytes(&occ_key, &Ok("ok".to_owned())) > RESULT_CACHE_HALF_BYTES);
        let mut results = ResultCache::new(rev);
        results.insert(rev, occ_key.clone(), Ok("ok".to_owned()));
        assert_eq!(results.get(rev, &occ_key), None, "oversized occurrence entry must be skipped");
        assert_eq!(results.bytes(), 0);
    }

    #[test]
    fn failed_frame_advance_keeps_previous_hour_and_recovers_on_retry() {
        use std::ops::{Range, RangeInclusive};
        use std::sync::atomic::{AtomicBool, Ordering};

        use recording::source::{Changes, Chunks, Epoch, EpochEntry, EpochParts, Lexicon, LogRows, Plane, Refresh, RunInfo, Segment, Source, TableInfo, YearPage, state_fields};
        use recording::{Carry, ColumnId, Facts, Kind, Limits, Revision, RunId, Standing};
        use replay_data::scope::CaptureMode;

        struct FlakySource {
            facts: Facts,
            runs: Vec<RunInfo>,
            fail_next: AtomicBool,
        }

        impl Source for FlakySource {
            fn revision(&self) -> Revision {
                Revision { number: 1, length: 0, root: [0; 16] }
            }
            fn facts(&self) -> &Facts {
                &self.facts
            }
            fn runs(&self) -> &[RunInfo] {
                &self.runs
            }
            fn year(&self, _: RunId, _: ColumnId, _: u32) -> io::Result<YearPage> {
                Ok(YearPage { epochs: vec![EpochEntry { first: 1, last: 10, closed: true, keys: 1, changes: 0, parts: EpochParts::default() }] })
            }
            fn epoch(&self, _: RunId, _: ColumnId, _: &EpochEntry, _: Chunks) -> io::Result<Epoch> {
                if self.fail_next.swap(false, Ordering::AcqRel) {
                    return Err(io::Error::other("injected change query failure"));
                }
                Ok(Epoch { first: 1, last: 10, snapshot: Plane::new(Kind::I32), changes: Changes::new(Kind::I32) })
            }
            fn keys(&self, _: RunId, _: TableId) -> io::Result<Vec<recording::Key>> {
                Ok(vec![0])
            }
            fn lexicon(&self, _: RunId) -> io::Result<Lexicon> {
                Ok(Lexicon::default())
            }
            fn log(&self, _: RunId, _: TableId, _: Range<u64>) -> io::Result<LogRows> {
                unreachable!()
            }
            fn births(&self, _: RunId, _: TableId, _: RangeInclusive<i32>) -> io::Result<Range<u64>> {
                unreachable!()
            }
        }

        let rec = Recorded::Countries;
        let schema = rec.schema();
        let table = TableInfo {
            table: TableId::from(rec),
            title: Arc::from("Countries"),
            kinds: vec![Kind::I32; schema.len()],
            fields: state_fields(false, schema.len()),
            owner: None,
            log: false,
            truncatable: false,
            capture: CaptureMode::Full,
            carry: Carry::None,
            added: Vec::new(),
            refresh: Refresh::Hourly,
            standing: vec![(1, Standing::Complete)],
            years: 1,
            refused: None,
        };
        let run = RunInfo {
            id: RunId(0),
            first: 1,
            last: 10,
            live: false,
            loaded: None,
            segments: vec![Segment { first: 1, last: 10, gap_after: None }],
            parent: None,
            candidates: Vec::new(),
            spool_branch: None,
            tables: vec![table],
        };
        let src = Arc::new(FlakySource { facts: Facts::default(), runs: vec![run], fail_next: AtomicBool::new(false) });
        let reader = Reader::from_source(Arc::clone(&src) as Arc<dyn Source>, Limits { epoch_cache: 0, materialised: 0 });
        let line = reader.line(0, &recording::Choices::default()).unwrap();
        let mut held = HeldFrame::unread(reader.revision(), 1);
        load_tables(&reader, &line, 1, &[rec], &mut held).expect("load at hour 1");
        held.seen_fields.push((rec, 1));
        assert_eq!(held.hour, 1);

        // Inject a failure on advance(1 -> 2): frame must stay labelled at hour 1.
        src.fail_next.store(true, Ordering::Release);
        let err = held.advance(&reader, &line, 2);
        assert!(err.is_err(), "injected change query error must propagate");
        assert_eq!(held.hour, 1, "failed advance must NOT label old data with the new hour");
        assert_eq!(held.frame.hour, 1);

        // Next call at hour 2 succeeds and advances cleanly.
        held.advance(&reader, &line, 2).expect("retry advance to hour 2 succeeds");
        assert_eq!(held.hour, 2);
        assert_eq!(held.frame.hour, 2);
    }
}
