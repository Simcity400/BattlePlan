use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use dashboard_text::scripted_text::scoped::{self, Evaluation, Scope};
use dashboard_text::scripted_text::{EventObject, EventScope, EventScopes, Link, ScopeName, ScriptedContent};
use dashboard_text::triggers::inputs::{Inputs, Since, TableChange, TableChanges, TableRead};
use dataset::ScriptedSource;
use dataset::live::{At, Generation};
use engine_executable::executable_tables;
use recording::{Line, Reader, TableId, TableMaskChanges};
use recording_facts::{Localised, Scripting, refused};
use replay_data::rows::TableId as Recorded;
use replay_frame::frame::DecodedFrame;

const CACHE_CAP: usize = 1024;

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

struct HeldFrame {
    revision: recording::Revision,
    hour: i32,
    frame: DecodedFrame,
    cache: HashMap<CacheKey, CachedExpansion>,
    watched: Vec<(TableId, u64)>,
}

impl HeldFrame {
    fn unread(revision: recording::Revision, hour: i32) -> Self {
        Self { revision, hour, frame: scoped::unread(hour), cache: HashMap::new(), watched: Vec::new() }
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
        self.frame = scoped::unread(hour);
        if self.cache.is_empty() {
            return Ok(());
        }
        if prev > hour {
            self.cache.clear();
            self.watched.clear();
            return Ok(());
        }
        let from = At { revision, line: line.id, hour: prev };
        let to = At { revision, line: line.id, hour };
        let generation = Generation::new(0);
        let mut batch = reader.batch(&generation);
        batch.follow(recording::Follow::Own);
        let asked = batch.table_changes(&from, &to, &self.watched);
        let changes = batch.run(None).take(asked).map_err(refused)?;
        let branch = changes.branch();
        self.frame.branch = branch;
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
    scripting: Result<Scripting<'a>, String>,
    content: OnceLock<Result<ScriptedContent, String>>,
    frame: Option<(u32, HeldFrame)>,
}

impl<'a> Scripted<'a> {
    pub(crate) fn new(reader: &'a Reader, line: &'a Line, scripting: Result<Scripting<'a>, String>) -> Self {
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
        expand_on(reader, line, scripting, content, held, (Scope::Country(slot), OwnedScope::Country(slot)), key, text)
    }
}

fn content_of<'c>(content: &'c OnceLock<Result<ScriptedContent, String>>, scripting: &Scripting<'_>) -> Result<&'c ScriptedContent, &'c String> {
    content.get_or_init(|| ScriptedContent::read(Arc::clone(&scripting.content), scripting.language.to_owned())).as_ref()
}

fn expand_on(reader: &Reader, line: &Line, scripting: &Scripting<'_>, content: &ScriptedContent, held: &mut HeldFrame, scope: (Scope<'_>, OwnedScope), key: &str, text: &str) -> Result<String, String> {
    let (scope, owned) = scope;
    let cache_key: CacheKey = (owned, key.to_owned(), text.to_owned());
    if let Some(cached) = held.cache.get(&cache_key) {
        return cached.result.clone();
    }
    let at = At { revision: reader.revision(), line: line.id, hour: held.hour };
    let mut read = |needed: &[Recorded], frame: &mut DecodedFrame| -> io::Result<()> {
        let tables: Vec<TableId> = needed.iter().map(|&table| TableId::from(table)).collect();
        let generation = Generation::new(0);
        let mut batch = reader.batch(&generation);
        batch.follow(recording::Follow::Own);
        let asked = batch.rows(&at, &tables);
        let rows = batch.run(None).take(asked).map_err(|refusal| io::Error::other(refused(refusal)))?;
        scoped::merge(frame, needed, rows.frame());
        Ok(())
    };
    let evaluation = Evaluation { localisation: scripting.localisation, content, scope, key, text };
    let expanded = executable_tables::scope(scripting.tables, || scoped::expand_captured(&mut held.frame, evaluation, &mut read));
    match expanded {
        Ok((result, Some(inputs))) => {
            if let Some(footprint) = inputs.footprint() {
                if held.cache.len() >= CACHE_CAP {
                    held.cache.clear();
                    held.watched.clear();
                }
                watch_footprint(&mut held.watched, footprint);
                held.cache.insert(cache_key, CachedExpansion { inputs, result: result.clone() });
            }
            result
        }
        Ok((result, None)) => result,
        Err(error) => Err(scoped::not_evaluated(key, &error.to_string())),
    }
}

pub(crate) struct OnLine {
    reader: Reader,
    line: Line,
    localised: Localised,
    content: OnceLock<Result<ScriptedContent, String>>,
    frame: Mutex<Option<HeldFrame>>,
}

impl OnLine {
    pub(crate) fn new(reader: Reader, line: Line, localised: Localised) -> Self {
        Self { reader, line, localised, content: OnceLock::new(), frame: Mutex::new(None) }
    }
}

impl ScriptedSource for OnLine {
    fn expand(&self, scope: dataset::Scope<'_>, hour: i32, key: &str, text: &str) -> Result<String, String> {
        if let Some(plain) = scoped::unscripted(key, text) {
            return plain;
        }
        let scripting = self.localised.scripting().map_err(|why| scoped::not_evaluated(key, &why))?;
        let content = content_of(&self.content, &scripting).map_err(|why| scoped::not_evaluated(key, why))?;
        let occurrence;
        let scope = match scope {
            dataset::Scope::Country(slot) => (Scope::Country(slot), OwnedScope::Country(slot)),
            dataset::Scope::Tag(tag) => (Scope::Tag(tag), OwnedScope::Tag(tag.to_owned())),
            dataset::Scope::Faction(faction) => (Scope::Faction(faction), OwnedScope::Faction(faction)),
            dataset::Scope::Occurrence(held) => {
                occurrence = occurrence_scopes(held);
                (Scope::Occurrence(&occurrence), OwnedScope::Occurrence(held.clone()))
            }
        };
        let mut guard = self.frame.lock().unwrap_or_else(PoisonError::into_inner);
        let held = match &mut *guard {
            Some(held) => {
                held.advance(&self.reader, &self.line, hour).map_err(|why| scoped::not_evaluated(key, &why))?;
                held
            }
            slot => slot.insert(HeldFrame::unread(self.reader.revision(), hour)),
        };
        expand_on(&self.reader, &self.line, &scripting, content, held, scope, key, text)
    }
}
