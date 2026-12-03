use std::io;
use std::sync::{Arc, OnceLock};

use dashboard_text::scripted_text::ScriptedContent;
use dashboard_text::scripted_text::scoped::{self, Evaluation, Scope};
use dataset::live::{At, Generation};
use engine_executable::executable_tables;
use recording::{Line, Reader, TableId};
use recording_facts::{Scripting, refused};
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
        let content = content
            .get_or_init(|| ScriptedContent::read(Arc::clone(&scripting.content), scripting.language.to_owned()))
            .as_ref()
            .map_err(|why| scoped::not_evaluated(key, why))?;
        if frame.as_ref().is_none_or(|(held, frame)| *held != run || frame.hour != hour) {
            *frame = Some((run, scoped::unread(hour)));
        }
        let (_, frame) = frame.as_mut().expect("made");
        let at = At { revision: reader.revision(), line: line.id, hour };
        let mut read = |needed: &[Recorded], frame: &mut DecodedFrame| -> io::Result<()> {
            let tables: Vec<TableId> = needed.iter().map(|&table| TableId::from(table)).collect();
            let generation = Generation::new(0);
            let mut batch = reader.batch(&generation);
            let asked = batch.rows(&at, &tables);
            let rows = batch.run(None).take(asked).map_err(|refusal| io::Error::other(refused(refusal)))?;
            scoped::merge(frame, needed, rows.frame());
            Ok(())
        };
        let evaluation = Evaluation { localisation: scripting.localisation, content, scope: Scope::Country(slot), key, text };
        executable_tables::scope(scripting.tables, || scoped::expand(frame, evaluation, &mut scoped::probe, &mut read)).unwrap_or_else(|error| Err(scoped::not_evaluated(key, &error.to_string())))
    }
}
