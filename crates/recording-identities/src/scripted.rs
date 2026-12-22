use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};

use dashboard_text::scripted_text::scoped::{self, Evaluation, Request, Scope};
use dashboard_text::scripted_text::{EventObject, EventScope, EventScopes, Link, ScopeName, ScriptedContent, TextQuery};
use dashboard_text::triggers::inputs::{Inputs, Key, Since, TableChange, TableChanges, TableRead};
use dataset::ScriptedSource;
use recording_line::{At, Generation};
use engine_executable::executable_tables;
use recording::{Line, Reader, TableId, TableMaskChanges};
use recording_facts::{Localised, Scripting, refused};
use replay_data::rows::{TableId as Recorded, full_mask};
use replay_frame::frame::{DecodedFrame, TableView};

const CACHE_CAP: usize = 1024;
const FRAME_CACHE_BYTES: usize = 1 << 20;
const FRAME_POOL_BYTES: usize = 16 << 20;
const RESULT_CACHE_HALF_CAP: usize = 4096;
const RESULT_CACHE_HALF_BYTES: usize = 1 << 20;
const HELD_FRAMES_CAP: usize = 16;
const HELD_FRAME_SPAN: i32 = 240;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum OwnedScope {
    Country(u32),
    Tag(String),
    FocusIcon { tag: String, continuous: bool },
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

fn add_columns(columns: &mut Vec<(Recorded, u64)>, table: Recorded, fields: u64) {
    if let Some((_, mask)) = columns.iter_mut().find(|(held, _)| *held == table) {
        *mask |= fields;
    } else {
        columns.push((table, fields));
    }
}

fn note_columns_read(inputs: &Inputs, columns: &mut Vec<(Recorded, u64)>) -> bool {
    let mut note = |read: &TableRead| {
        add_columns(columns, read.table, read.fields);
        if let Some(owner) = read.owner_read() {
            add_columns(columns, owner.table, owner.fields);
        }
    };
    if let Some(footprint) = inputs.footprint() {
        footprint.iter().for_each(note);
        return true;
    }
    let mut known = true;
    for key in inputs.keys().filter(|key| !matches!(key, Key::Text(TextQuery::DateProperty(_)))) {
        match key.dependence() {
            Some(reads) => reads.iter().for_each(&mut note),
            None => known = false,
        }
    }
    known
}

type Masks = Vec<(Recorded, u64)>;

fn mask_of(masks: &[(Recorded, u64)], table: Recorded) -> Option<u64> {
    masks.iter().find(|(held, _)| *held == table).map(|&(_, mask)| mask)
}

#[derive(Default)]
struct Passes {
    tried: Vec<(Masks, Masks)>,
    pinned: Vec<Recorded>,
}

impl Passes {
    fn wanted(&self, held: &HeldFrame, read: &[(Recorded, u64)]) -> Masks {
        let mut wanted: Masks = held.loaded
            .iter()
            .map(|&(table, loaded)| match mask_of(read, table) {
                None => (table, loaded),
                Some(read) if held.refused(table) && !self.pinned.contains(&table) => (table, read & table_full_mask(table)),
                Some(read) => (table, loaded | read & table_full_mask(table)),
            })
            .collect();
        wanted.sort_unstable_by_key(|(table, _)| table.index());
        wanted
    }

    fn next(&mut self, held: &HeldFrame, mut read: Masks) -> Option<Masks> {
        let mut loaded = held.loaded.clone();
        loaded.sort_unstable_by_key(|(table, _)| table.index());
        let mut wanted = self.wanted(held, &read);
        if wanted == loaded {
            return None;
        }
        self.tried.push((loaded.clone(), read.clone()));
        if let Some(from) = self.tried.iter().position(|(masks, _)| *masks == wanted) {
            let round = self.tried.split_off(from);
            self.tried.clear();
            for &(table, mask) in &wanted {
                if round.iter().any(|(masks, _)| mask_of(masks, table) != Some(mask)) {
                    self.pinned.push(table);
                    for fields in round.iter().filter_map(|(_, earlier)| mask_of(earlier, table)) {
                        add_columns(&mut read, table, fields);
                    }
                }
            }
            wanted = self.wanted(held, &read);
        }
        (wanted != loaded).then_some(wanted)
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

    fn refused(&self, table: Recorded) -> bool {
        matches!(*self.frame.tables[table.index()], TableView::Unavailable { .. })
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
        let loaded = std::mem::take(&mut self.loaded);
        for ((table, query_mask), (_, valid_mask)) in queried_masks.into_iter().zip(loaded) {
            match changes.changed_fields(table).map(|changed| query_mask & !changed) {
                Some(kept) if kept == valid_mask || !self.refused(table) => self.loaded.push((table, kept)),
                _ => scoped::evict(&mut self.frame, table),
            }
        }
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
        let request = Request::Text(Evaluation { localisation: &scripting.localisation, content, scope: Scope::Country(slot), key, text });
        expand_on(reader, line, scripting, held, request, (OwnedScope::Country(slot), key.to_owned(), text.to_owned()), &[], None)
    }
}

fn content_of<'c>(content: &'c OnceLock<Result<ScriptedContent, String>>, scripting: &Scripting) -> Result<&'c ScriptedContent, &'c String> {
    content
        .get_or_init(|| {
            let _loading = scripting.content.layers.loading();
            let res = executable_tables::scope(scripting.tables, || {
                ScriptedContent::read(Arc::clone(&scripting.content), scripting.language.clone())
            });
            drop(_loading);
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

fn load_tables_masked(reader: &Reader, line: &Line, hour: i32, needed: &[(Recorded, u64)], held: &mut HeldFrame) -> io::Result<()> {
    let mut to_load: Vec<(Recorded, u64)> = Vec::new();
    for &(table, want) in needed {
        let full = table_full_mask(table);
        let existing = held.loaded.iter().find(|&&(held_table, _)| held_table == table).map_or(0, |&(_, m)| m);
        let target = (existing | want) & full;
        if target == existing && held.loaded.iter().any(|&(held_table, _)| held_table == table) {
            continue;
        }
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

#[expect(clippy::too_many_arguments, reason = "scripted expansion needs the reader, line, scripting content, frame cache, request and any pre-probed table needs")]
fn expand_on(reader: &Reader, line: &Line, scripting: &Scripting, held: &mut HeldFrame, request: Request<'_>, cache_key: CacheKey, pre_needed: &[Recorded], learned: Option<&Mutex<HashMap<Recorded, u64>>>) -> Result<String, String> {
    let key = &cache_key.1;
    if let Some(cached) = held.cache.get(&cache_key) {
        return cached.result.clone();
    }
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
    let at = At { revision: reader.revision(), line: line.id, hour: held.hour };
    let mut passes = Passes::default();
    loop {
        let mut loaded = std::mem::take(&mut held.loaded);
        let seen_snapshot = &held.seen_fields;
        let mut read = |needed: &[Recorded], frame: &mut DecodedFrame| -> io::Result<()> {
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
            Ok(())
        };
        let expanded = executable_tables::scope(scripting.tables, || scoped::expand_captured(&mut held.frame, request, &mut read));
        held.loaded = loaded;
        if !held.loaded.is_empty() {
            held.branch = Some(held.frame.branch);
        }
        match expanded {
            Ok((result, inputs)) => {
                let Some(inputs) = inputs else {
                    return Err(result.err().unwrap_or_else(|| scoped::not_evaluated(key, "its tables did not resolve")));
                };
                let mut own = Vec::new();
                let read = if note_columns_read(&inputs, &mut own) {
                    own.clone()
                } else {
                    held.loaded.iter().map(|&(table, _)| (table, table_full_mask(table))).collect()
                };
                if let Some(mut reload) = passes.next(held, read) {
                    reload.retain(|&(table, mask)| mask_of(&held.loaded, table) != Some(mask));
                    for &(table, _) in &reload {
                        held.loaded.retain(|&(held_table, _)| held_table != table);
                        scoped::evict(&mut held.frame, table);
                    }
                    if let Err(error) = load_tables_masked(reader, line, held.hour, &reload, held) {
                        return Err(scoped::not_evaluated(key, &error.to_string()));
                    }
                    continue;
                }
                for &(table, fields) in &own {
                    add_columns(&mut held.seen_fields, table, fields);
                }
                if let Some(learned) = learned {
                    let mut guard = learned.lock().unwrap_or_else(PoisonError::into_inner);
                    for &(table, mask) in &held.seen_fields {
                        *guard.entry(table).or_insert(0) |= mask;
                    }
                }
                if passes.pinned.is_empty()
                    && let Some(footprint) = inputs.footprint()
                {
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
        OwnedScope::Tag(tag) | OwnedScope::FocusIcon { tag, .. } => tag.capacity(),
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
        let nearest = self
            .frames
            .iter()
            .enumerate()
            .filter(|(_, (rev, h, slot))| {
                *rev == revision
                    && Arc::strong_count(slot) == 1
                    && h.abs_diff(hour) <= HELD_FRAME_SPAN as u32
            })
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

    fn resolve(&self, owned: OwnedScope, hour: i32, key: &str, text: &str) -> Result<String, String> {
        let gen_before = self.release_gen.load(Ordering::Acquire);
        let revision = self.reader.revision();
        let result_key: ResultKey = (hour, owned, key.to_owned(), text.to_owned());
        if let Some(cached) = self.results.lock().unwrap_or_else(PoisonError::into_inner).get(revision, &result_key) {
            return cached;
        }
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
        let answer = self.evaluate(&result_key, revision, gen_before);
        let mut results = self.results.lock().unwrap_or_else(PoisonError::into_inner);
        if self.release_gen.load(Ordering::Acquire) == gen_before {
            results.insert(revision, result_key, answer.clone());
        }
        drop(results);
        guard.finish(&answer);
        answer
    }

    fn evaluate(&self, result_key: &ResultKey, revision: recording::Revision, gen_before: u64) -> Result<String, String> {
        let (hour, scope, key, text) = result_key;
        let hour = *hour;
        let scripting = self.localised.scripting().map_err(|why| scoped::not_evaluated(key, &why))?;
        let content = content_of(&self.content, &scripting).map_err(|why| scoped::not_evaluated(key, why))?;
        let localisation = &scripting.localisation;
        let occurrence;
        let icons;
        let expand = |scope| Request::Text(Evaluation { localisation, content, scope, key, text });
        let request = match scope {
            OwnedScope::Country(slot) => expand(Scope::Country(*slot)),
            OwnedScope::Tag(tag) => expand(Scope::Tag(tag)),
            OwnedScope::Faction(faction) => expand(Scope::Faction(*faction)),
            OwnedScope::Occurrence(held) => {
                occurrence = occurrence_scopes(held);
                expand(Scope::Occurrence(&occurrence))
            }
            OwnedScope::FocusIcon { tag, continuous } => {
                icons = self.localised.focus_icons(key, *continuous)?;
                Request::FocusIcon { localisation, content, tag, icons: &icons }
            }
        };
        let mut needed = Vec::new();
        if let Request::Text(evaluation) = request {
            let (tables, probed) = executable_tables::scope(scripting.tables, || scoped::probe_unread(hour, evaluation));
            if tables.is_empty() {
                return probed;
            }
            needed = tables;
        }
        let slot = self.frames.lock().unwrap_or_else(PoisonError::into_inner).acquire(revision, hour);
        let out = recording::run_inline(|| {
            let mut held = slot.lock().unwrap_or_else(PoisonError::into_inner);
            held.advance(&self.reader, &self.line, hour).map_err(|why| scoped::not_evaluated(key, &why))?;
            expand_on(&self.reader, &self.line, &scripting, &mut held, request, (scope.clone(), key.clone(), text.clone()), &needed, Some(&self.learned_fields))
        });
        let mut guard = self.frames.lock().unwrap_or_else(PoisonError::into_inner);
        if self.release_gen.load(Ordering::Acquire) != gen_before {
            guard.clear();
        } else {
            guard.post_eval(&slot);
        }
        out
    }
}

impl ScriptedSource for OnLine {
    fn expand(&self, scope: dataset::Scope<'_>, hour: i32, key: &str, text: &str) -> Result<String, String> {
        if let Some(plain) = scoped::unscripted(key, text) {
            return plain;
        }
        let owned = match scope {
            dataset::Scope::Country(slot) => OwnedScope::Country(slot),
            dataset::Scope::Tag(tag) => OwnedScope::Tag(tag.to_owned()),
            dataset::Scope::Faction(faction) => OwnedScope::Faction(faction),
            dataset::Scope::Occurrence(held) => OwnedScope::Occurrence(held.clone()),
        };
        self.resolve(owned, hour, key, text)
    }

    fn focus_icon(&self, tag: &str, hour: i32, token: &str, continuous: bool) -> Result<String, String> {
        self.resolve(OwnedScope::FocusIcon { tag: tag.to_owned(), continuous }, hour, token, "")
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
