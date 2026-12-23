use std::sync::Arc;

use dataset::army::Groups;
use dataset::definitions::Definitions;
use dataset::tenures::Tenures;
use dataset::{Commands, Facts, Identities, Names};
use content_reader_localisation::localisation::Localisation;
use recording::{FactSlice, Line, Reader};
use replay_recording::identity::Identity;

use crate::content::{Content, Scripting};
use crate::definitions::{Holder, Recorded};

pub const SESSION_FACTS: &str = "session facts";
pub const SESSION_FACTS_FORMAT: u32 = 1;

pub const NO_CONTENT: &str = "The recording holds no content facts, so names and definitions are not read from it";
pub(crate) const NO_SESSION: &str = "The recording names no session its content facts belong to, so names and definitions are not read from them";
pub const NO_IDENTITIES: &str = "Country identities are read only from a written recording, so countries show their tags";
pub const NO_TENURES: &str = "Who held each tag over the branch is read only from a written recording";
pub const NO_COMMANDS: &str = "Player commands are read from a written recording's command packets, and none were given here";

fn content(pack: Option<(u32, FactSlice)>, identity: Option<&Identity>, withheld: Option<&str>) -> Result<Content, Arc<str>> {
    if let Some(why) = withheld {
        return Err(Arc::from(why));
    }
    match (pack, identity) {
        (None, _) => Err(Arc::from(NO_CONTENT)),
        (Some((SESSION_FACTS_FORMAT, _)), None) => Err(Arc::from(NO_SESSION)),
        (Some((SESSION_FACTS_FORMAT, slice)), Some(identity)) => Ok(Content::new(slice, identity.clone())),
        (Some((format, _)), _) => Err(Arc::from(format!("The recording's content facts are in format {format}, which this build does not read, so names and definitions are not read from them"))),
    }
}

fn assemble(content: &Result<Arc<Recorded>, Arc<str>>, identities: Identities) -> Facts {
    let (names, groups, definitions) = match content {
        Ok(recorded) => {
            let (named, grouped) = (Arc::clone(&recorded.content), Arc::clone(&recorded.content));
            (Names::later(move || named.names()), Groups::later(move || grouped.groups()), Definitions::with_source(recorded.clone()))
        }
        Err(why) => (Names::unavailable(Arc::clone(why)), Groups::default(), Definitions::unavailable(Arc::clone(why))),
    };
    Facts {
        identities: Arc::new(identities),
        groups: Arc::new(groups),
        names: Arc::new(names),
        scripted: Arc::default(),
        definitions: Arc::new(definitions),
        commands: Arc::new(Commands::unavailable(NO_COMMANDS)),
        tenures: Arc::new(Tenures::unavailable(NO_TENURES)),
        resolved: Arc::default(),
        show_hidden: false,
    }
}

pub fn content_told(facts: &Facts) -> [u8; 32] {
    let mut hash = blake3::Hasher::new();
    facts.definitions.digest(&mut hash);
    *hash.finalize().as_bytes()
}

pub fn facts(pack: Option<(u32, Arc<Vec<u8>>)>, identity: Option<&Identity>, withheld: Option<&str>) -> Facts {
    facts_from_slice(pack.map(|(fmt, bytes)| (fmt, FactSlice::Bytes(bytes))), identity, withheld)
}

pub fn facts_from_slice(pack: Option<(u32, FactSlice)>, identity: Option<&Identity>, withheld: Option<&str>) -> Facts {
    Facts { show_hidden: true, ..assemble(&content(pack, identity, withheld).map(recorded), Identities::unavailable(NO_IDENTITIES)) }
}

fn recorded(content: Content) -> Arc<Recorded> {
    Arc::new(Recorded::new(Arc::new(content)))
}

#[derive(Clone)]
pub struct Localised(Result<Arc<Recorded>, Arc<str>>);

impl Localised {
    pub fn get(&self) -> Result<Arc<Localisation>, String> {
        match &self.0 {
            Ok(recorded) => recorded.content.localisation(),
            Err(why) => Err(why.to_string()),
        }
    }

    pub fn scripting(&self) -> Result<Scripting, String> {
        match &self.0 {
            Ok(recorded) => recorded.content.scripting(),
            Err(why) => Err(why.to_string()),
        }
    }

    pub fn focus_icons(&self, token: &str, continuous: bool) -> Result<Arc<content_reader_script::scripted_keys::ScriptedKey>, String> {
        self.0.as_ref().map_err(|why| why.to_string())?.focus_icons(token, continuous)
    }

    pub fn scoped<T>(&self, work: impl FnOnce() -> T) -> T {
        engine_executable::executable_tables::scope(self.0.as_ref().ok().and_then(|recorded| recorded.content.tables()), work)
    }

    pub fn release_caches(&self) {
        if let Ok(recorded) = &self.0 {
            recorded.content.release_caches();
        }
    }
}

pub fn on_reader(reader: &Reader, line: &Line, session: Option<&Identity>, withheld: Option<&str>) -> (Facts, Localised) {
    on_reader_with_tenures(reader, line, session, withheld, None)
}

pub fn on_reader_with_tenures(
    reader: &Reader,
    line: &Line,
    session: Option<&Identity>,
    withheld: Option<&str>,
    cached_tenures: Option<Tenures>,
) -> (Facts, Localised) {
    let content = content(reader.facts().slice(SESSION_FACTS), session, withheld).map(recorded);
    let tenures = match cached_tenures {
        Some(tenures) => tenures,
        None => {
            let (reader, line) = (reader.clone(), line.clone());
            Tenures::later(move || recording::run_inline(|| crate::tenures(&reader, &line)))
        }
    };
    let facts = Facts { tenures: Arc::new(tenures), ..assemble(&content, Identities::unavailable(NO_IDENTITIES)) };
    (facts, Localised(content))
}
