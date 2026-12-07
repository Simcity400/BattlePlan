use std::io;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use dashboard_text::scripted_text::ScriptedContent;
use dashboard_text::scripted_text::scoped::{self, Evaluation, Scope};
use dataset::ScriptedSource;
use dataset::live::{At, Generation};
use engine_executable::executable_tables;
use recording::{Line, Reader, TableId};
use recording_facts::{Localised, Scripting, refused};
use replay_data::rows::TableId as Recorded;
use replay_frame::frame::DecodedFrame;

pub(crate) struct Scripted<'a> {
    reader: &'a Reader,
    line: &'a Line,
    scripting: Result<Scripting<'a>, String>,
    content: OnceLock<Result<ScriptedContent, String>>,
    frame: Option<(u32, DecodedFrame)>,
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
        if frame.as_ref().is_none_or(|(held, frame)| *held != run || frame.hour != hour) {
            *frame = Some((run, scoped::unread(hour)));
        }
        let (_, frame) = frame.as_mut().expect("made");
        expand_on(reader, line, scripting, content, frame, Scope::Country(slot), key, text)
    }
}

fn content_of<'c>(content: &'c OnceLock<Result<ScriptedContent, String>>, scripting: &Scripting<'_>) -> Result<&'c ScriptedContent, &'c String> {
    content.get_or_init(|| ScriptedContent::read(Arc::clone(&scripting.content), scripting.language.to_owned())).as_ref()
}

fn expand_on(reader: &Reader, line: &Line, scripting: &Scripting<'_>, content: &ScriptedContent, frame: &mut DecodedFrame, scope: Scope<'_>, key: &str, text: &str) -> Result<String, String> {
    let at = At { revision: reader.revision(), line: line.id, hour: frame.hour };
    let mut read = |needed: &[Recorded], frame: &mut DecodedFrame| -> io::Result<()> {
        let tables: Vec<TableId> = needed.iter().map(|&table| TableId::from(table)).collect();
        let generation = Generation::new(0);
        let mut batch = reader.batch(&generation);
        let asked = batch.rows(&at, &tables);
        let rows = batch.run(None).take(asked).map_err(|refusal| io::Error::other(refused(refusal)))?;
        scoped::merge(frame, needed, rows.frame());
        Ok(())
    };
    let evaluation = Evaluation { localisation: scripting.localisation, content, scope, key, text };
    executable_tables::scope(scripting.tables, || scoped::expand(frame, evaluation, &mut scoped::probe, &mut read)).unwrap_or_else(|error| Err(scoped::not_evaluated(key, &error.to_string())))
}

pub(crate) struct OnLine {
    reader: Reader,
    line: Line,
    localised: Localised,
    content: OnceLock<Result<ScriptedContent, String>>,
    frame: Mutex<Option<DecodedFrame>>,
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
        let scope = match scope {
            dataset::Scope::Country(slot) => Scope::Country(slot),
            dataset::Scope::Tag(tag) => Scope::Tag(tag),
            dataset::Scope::Faction(faction) => Scope::Faction(faction),
        };
        let mut held = self.frame.lock().unwrap_or_else(PoisonError::into_inner);
        let frame = match &mut *held {
            Some(frame) if frame.hour == hour => frame,
            held => held.insert(scoped::unread(hour)),
        };
        expand_on(&self.reader, &self.line, &scripting, content, frame, scope, key, text)
    }
}
