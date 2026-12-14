use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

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
const RESULT_CACHE_HALF_CAP: usize = 4096;
const RESULT_CACHE_HALF_BYTES: usize = 1 << 20;
const HELD_FRAMES_CAP: usize = 4;
const HELD_FRAME_SPAN: i32 = 240;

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

fn stale_tables(loaded: &[(Recorded, u64)], inputs: Option<&Inputs>) -> Vec<Recorded> {
    let mut stale = Vec::new();
    let mut check_read = |read: &TableRead| {
        if let Some(&(_, valid)) = loaded.iter().find(|&&(table, _)| table == read.table)
            && read.fields & !valid != 0
            && !stale.contains(&read.table)
        {
            stale.push(read.table);
        }
    };
    let all_partial = || {
        loaded
            .iter()
            .filter_map(|&(table, valid)| (valid != table_full_mask(table)).then_some(table))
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
    watched: Vec<(TableId, u64)>,
}

impl HeldFrame {
    fn unread(revision: recording::Revision, hour: i32) -> Self {
        Self { revision, hour, branch: None, frame: scoped::unread(hour), loaded: Vec::new(), seen_fields: Vec::new(), cache: HashMap::new(), watched: Vec::new() }
    }

    fn clear_loaded(&mut self) {
        for (table, _) in self.loaded.drain(..) {
            scoped::evict(&mut self.frame, table);
        }
    }

    fn rebuild_watched(&mut self) {
        self.watched.clear();
        for entry in self.cache.values() {
            if let Some(footprint) = entry.inputs.footprint() {
                watch_footprint(&mut self.watched, footprint);
            }
        }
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
        self.hour = hour;
        self.frame.hour = hour;
        if self.cache.is_empty() && self.loaded.is_empty() {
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
        let branch = changes.branch();
        let same_branch = self.branch.is_none_or(|held| held == branch);
        self.branch = Some(branch);
        self.frame.branch = branch;
        if !same_branch {
            self.clear_loaded();
            self.cache.clear();
            self.watched.clear();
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
        expand_on(reader, line, scripting, content, held, (Scope::Country(slot), OwnedScope::Country(slot)), key, text, &[])
    }
}

fn content_of<'c>(content: &'c OnceLock<Result<ScriptedContent, String>>, scripting: &Scripting) -> Result<&'c ScriptedContent, &'c String> {
    content.get_or_init(|| ScriptedContent::read(Arc::clone(&scripting.content), scripting.language.clone())).as_ref()
}

fn load_tables(reader: &Reader, line: &Line, hour: i32, needed: &[Recorded], held: &mut HeldFrame) -> io::Result<()> {
    let missing: Vec<Recorded> = needed.iter().copied().filter(|table| !held.loaded.iter().any(|&(held_table, _)| held_table == *table)).collect();
    if missing.is_empty() {
        return Ok(());
    }
    let at = At { revision: reader.revision(), line: line.id, hour };
    let tables: Vec<TableId> = missing.iter().map(|&table| TableId::from(table)).collect();
    let generation = Generation::new(0);
    let mut batch = reader.batch(&generation);
    batch.follow(recording::Follow::Own);
    let asked = batch.rows(&at, &tables);
    let rows = recording::run_inline(|| batch.run(None)).take(asked).map_err(|refusal| io::Error::other(refused(refusal)))?;
    scoped::merge(&mut held.frame, &missing, rows.frame());
    held.branch = Some(held.frame.branch);
    held.loaded.extend(missing.into_iter().map(|table| (table, table_full_mask(table))));
    Ok(())
}

#[expect(clippy::too_many_arguments, reason = "scripted expansion needs the reader, line, scripting content, frame cache, scope, text and any pre-probed table needs")]
fn expand_on(reader: &Reader, line: &Line, scripting: &Scripting, content: &ScriptedContent, held: &mut HeldFrame, scope: (Scope<'_>, OwnedScope), key: &str, text: &str, pre_needed: &[Recorded]) -> Result<String, String> {
    let (scope, owned) = scope;
    let cache_key: CacheKey = (owned, key.to_owned(), text.to_owned());
    if let Some(cached) = held.cache.get(&cache_key) {
        return cached.result.clone();
    }
    if !pre_needed.is_empty()
        && let Err(error) = load_tables(reader, line, held.hour, pre_needed, held)
    {
        return Err(scoped::not_evaluated(key, &error.to_string()));
    }
    let at = At { revision: reader.revision(), line: line.id, hour: held.hour };
    loop {
        let mut loaded = std::mem::take(&mut held.loaded);
        let mut read = |needed: &[Recorded], frame: &mut DecodedFrame| -> io::Result<()> {
            let tables: Vec<TableId> = needed.iter().map(|&table| TableId::from(table)).collect();
            let generation = Generation::new(0);
            let mut batch = reader.batch(&generation);
            batch.follow(recording::Follow::Own);
            let asked = batch.rows(&at, &tables);
            let rows = recording::run_inline(|| batch.run(None)).take(asked).map_err(|refusal| io::Error::other(refused(refusal)))?;
            scoped::merge(frame, needed, rows.frame());
            for &table in needed {
                let full = table_full_mask(table);
                if let Some((_, valid)) = loaded.iter_mut().find(|(held_table, _)| *held_table == table) {
                    *valid = full;
                } else {
                    loaded.push((table, full));
                }
            }
            Ok(())
        };
        let evaluation = Evaluation { localisation: &scripting.localisation, content, scope, key, text };
        let expanded = executable_tables::scope(scripting.tables, || scoped::expand_captured(&mut held.frame, evaluation, &mut read));
        held.loaded = loaded;
        if !held.loaded.is_empty() {
            held.branch = Some(held.frame.branch);
        }
        match expanded {
            Ok((result, inputs)) => {
                let stale = stale_tables(&held.loaded, inputs.as_ref());
                if !stale.is_empty() {
                    for table in &stale {
                        held.loaded.retain(|&(held_table, _)| held_table != *table);
                        scoped::evict(&mut held.frame, *table);
                    }
                    if let Err(error) = load_tables(reader, line, held.hour, &stale, held) {
                        return Err(scoped::not_evaluated(key, &error.to_string()));
                    }
                    continue;
                }
                if let Some(inputs) = inputs {
                    record_seen_inputs(&mut held.seen_fields, &inputs);
                    if let Some(footprint) = inputs.footprint() {
                        if held.cache.len() >= CACHE_CAP {
                            held.cache.clear();
                            held.watched.clear();
                        }
                        watch_footprint(&mut held.watched, footprint);
                        held.cache.insert(cache_key, CachedExpansion { inputs, result: result.clone() });
                    }
                }
                return result;
            }
            Err(error) => return Err(scoped::not_evaluated(key, &error.to_string())),
        }
    }
}

type ResultKey = (i32, OwnedScope, String, String);

fn result_entry_bytes(key: &ResultKey, value: &Result<String, String>) -> usize {
    let scope_bytes = match &key.1 {
        OwnedScope::Country(_) | OwnedScope::Faction(_) => 0,
        OwnedScope::Tag(tag) => tag.capacity(),
        OwnedScope::Occurrence(o) => o.scopes.len() * 64,
    };
    let val_bytes = match value {
        Ok(s) | Err(s) => s.capacity(),
    };
    std::mem::size_of::<ResultKey>() + std::mem::size_of::<Result<String, String>>() + scope_bytes + key.2.capacity() + key.3.capacity() + val_bytes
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
    frames: Vec<HeldFrame>,
}

impl FramePool {
    fn pick(&mut self, revision: recording::Revision, hour: i32) -> usize {
        if let Some(pos) = self.frames.iter().position(|held| held.revision == revision && held.hour == hour) {
            let held = self.frames.remove(pos);
            self.frames.push(held);
            return self.frames.len() - 1;
        }
        let nearest = self
            .frames
            .iter()
            .enumerate()
            .filter(|(_, held)| held.revision == revision)
            .min_by_key(|(_, held)| held.hour.abs_diff(hour))
            .filter(|(_, held)| held.hour.abs_diff(hour) <= HELD_FRAME_SPAN as u32)
            .map(|(pos, _)| pos);
        if let Some(pos) = nearest {
            let held = self.frames.remove(pos);
            self.frames.push(held);
            return self.frames.len() - 1;
        }
        if self.frames.len() < HELD_FRAMES_CAP {
            self.frames.push(HeldFrame::unread(revision, hour));
            return self.frames.len() - 1;
        }
        let held = self.frames.remove(0);
        self.frames.push(held);
        self.frames.len() - 1
    }

    fn get_mut(&mut self, index: usize) -> &mut HeldFrame {
        &mut self.frames[index]
    }

    fn bytes(&self) -> usize {
        self.frames
            .iter()
            .map(|held| {
                std::mem::size_of::<HeldFrame>()
                    + held.loaded.capacity() * std::mem::size_of::<(Recorded, u64)>()
                    + held.seen_fields.capacity() * std::mem::size_of::<(Recorded, u64)>()
                    + held.watched.capacity() * std::mem::size_of::<(TableId, u64)>()
                    + held.cache.len() * (std::mem::size_of::<CacheKey>() + std::mem::size_of::<CachedExpansion>() + 64)
                    + held.loaded.len() * 4096
            })
            .sum()
    }

    fn clear(&mut self) {
        self.frames.clear();
        self.frames.shrink_to_fit();
    }
}

pub(crate) struct OnLine {
    reader: Reader,
    line: Line,
    localised: Localised,
    content: OnceLock<Result<ScriptedContent, String>>,
    frames: Mutex<FramePool>,
    results: Mutex<ResultCache>,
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
        }
    }
}

impl ScriptedSource for OnLine {
    fn expand(&self, scope: dataset::Scope<'_>, hour: i32, key: &str, text: &str) -> Result<String, String> {
        if let Some(plain) = scoped::unscripted(key, text) {
            return plain;
        }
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
        let scripting = self.localised.scripting().map_err(|why| scoped::not_evaluated(key, &why))?;
        let content = content_of(&self.content, &scripting).map_err(|why| scoped::not_evaluated(key, why))?;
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
            let mut guard = self.frames.lock().unwrap_or_else(PoisonError::into_inner);
            recording::run_inline(|| {
                let slot = guard.pick(revision, hour);
                let held = guard.get_mut(slot);
                held.advance(&self.reader, &self.line, hour).map_err(|why| scoped::not_evaluated(key, &why))?;
                expand_on(&self.reader, &self.line, &scripting, content, held, (eval_scope, owned), key, text, &needed)
            })
        };
        self.results.lock().unwrap_or_else(PoisonError::into_inner).insert(revision, result_key, answer.clone());
        answer
    }

    fn cache_bytes(&self) -> usize {
        let frames = self.frames.lock().unwrap_or_else(PoisonError::into_inner).bytes();
        let results = self.results.lock().unwrap_or_else(PoisonError::into_inner).bytes();
        frames.saturating_add(results)
    }

    fn release_caches(&self) {
        self.frames.lock().unwrap_or_else(PoisonError::into_inner).clear();
        self.results.lock().unwrap_or_else(PoisonError::into_inner).clear();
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
        let live = pool.pick(rev, 60_812_000);
        assert_eq!(pool.get_mut(live).hour, 60_812_000);
        let hist = pool.pick(rev, 60_811_000);
        assert_eq!(pool.frames.len(), 2, "far historical hour gets its own held frame");
        assert_eq!(pool.get_mut(hist).hour, 60_811_000);
        let near_hist = pool.pick(rev, 60_811_024);
        assert_eq!(pool.frames.len(), 2, "nearby historical hour reuses the historical frame instead of allocating");
        assert_eq!(pool.get_mut(near_hist).hour, 60_811_000);
        let back_live = pool.pick(rev, 60_812_000);
        assert_eq!(pool.get_mut(back_live).hour, 60_812_000, "live hour frame stays intact");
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
}
