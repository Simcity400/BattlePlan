use std::io;

use recording_format::{FormDecl, FormId, FormRegistry, Hour, LexiconWriter, LogTable, RecordingFile, RunId, RunStart, RunWriter, StateTable, TableId, TableSpec};
use replay_columnar::store::Store;
use replay_data::BranchId;

pub struct RunBegin<'a> {
    pub run: RunId,
    pub branch: BranchId,
    pub start: &'a RunStart,
    pub committed: Option<&'a RecordingFile>,
}

pub struct HourIn<'a> {
    pub run: RunId,
    pub branch: BranchId,
    pub hour: Hour,
    pub first: bool,
    pub store: &'a Store,
}

pub trait Forms: Send {
    fn begin_run(&mut self, begin: &RunBegin<'_>, tables: &mut FormTables<'_>) -> io::Result<()>;

    fn hour(&mut self, hour: &HourIn<'_>, tables: &mut FormTables<'_>) -> io::Result<()>;

    fn end_run(&mut self, last: Hour, tables: &mut FormTables<'_>) -> io::Result<()>;

    fn save(&self) -> io::Result<Vec<u8>>;

    fn load(&mut self, saved: &[u8], committed: &RecordingFile) -> io::Result<()>;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct NoForms;

impl Forms for NoForms {
    fn begin_run(&mut self, _begin: &RunBegin<'_>, _tables: &mut FormTables<'_>) -> io::Result<()> {
        Ok(())
    }

    fn hour(&mut self, _hour: &HourIn<'_>, _tables: &mut FormTables<'_>) -> io::Result<()> {
        Ok(())
    }

    fn end_run(&mut self, _last: Hour, _tables: &mut FormTables<'_>) -> io::Result<()> {
        Ok(())
    }

    fn save(&self) -> io::Result<Vec<u8>> {
        Ok(Vec::new())
    }

    fn load(&mut self, saved: &[u8], _committed: &RecordingFile) -> io::Result<()> {
        if saved.is_empty() {
            Ok(())
        } else {
            Err(io::Error::new(io::ErrorKind::InvalidData, "derived forms were saved in this recording and this build writes none"))
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct KeptForms {
    saved: Vec<u8>,
}

fn writes_no_hour() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "a revision that writes no hour runs no derived forms")
}

impl Forms for KeptForms {
    fn begin_run(&mut self, _begin: &RunBegin<'_>, _tables: &mut FormTables<'_>) -> io::Result<()> {
        Err(writes_no_hour())
    }

    fn hour(&mut self, _hour: &HourIn<'_>, _tables: &mut FormTables<'_>) -> io::Result<()> {
        Err(writes_no_hour())
    }

    fn end_run(&mut self, _last: Hour, _tables: &mut FormTables<'_>) -> io::Result<()> {
        self.saved.clear();
        Ok(())
    }

    fn save(&self) -> io::Result<Vec<u8>> {
        Ok(self.saved.clone())
    }

    fn load(&mut self, saved: &[u8], _committed: &RecordingFile) -> io::Result<()> {
        self.saved = saved.to_vec();
        Ok(())
    }
}

pub struct FormTables<'a> {
    forms: FormRegistry<'a>,
    run: &'a mut RunWriter,
}

fn is_form(table: TableId) -> bool {
    matches!(table, TableId::Form(_) | TableId::Carry(_))
}

impl<'a> FormTables<'a> {
    pub fn new(forms: FormRegistry<'a>, run: &'a mut RunWriter) -> FormTables<'a> {
        FormTables { forms, run }
    }

    pub fn run(&self) -> RunId {
        self.run.run()
    }

    pub fn form(&mut self, decl: FormDecl) -> FormId {
        self.forms.form(decl)
    }

    pub fn retain_versions(&mut self, keep: impl Fn(&FormDecl) -> bool) {
        self.forms.retain_versions(keep);
    }

    pub fn declare(&mut self, spec: TableSpec) -> u32 {
        assert!(is_form(spec.table), "{:?} is a recorded table; derived forms declare only form and carry tables", spec.table);
        self.run.declare(spec)
    }

    pub fn table(&self, table: TableId) -> Option<u32> {
        if is_form(table) { self.run.table_index(table) } else { None }
    }

    pub fn state(&mut self, index: u32) -> &mut StateTable {
        let table = self.run.state(index).unwrap_or_else(|| panic!("table {index} is not a state table of this run"));
        assert!(is_form(table.spec().table), "{:?} is a recorded table, written by the transposer", table.spec().table);
        table
    }

    pub fn log(&mut self, index: u32) -> &mut LogTable {
        let table = self.run.log(index).unwrap_or_else(|| panic!("table {index} is not a log table of this run"));
        assert!(is_form(table.spec().table), "{:?} is a recorded table, written by the transposer", table.spec().table);
        table
    }

    pub fn lexicon(&mut self) -> &mut LexiconWriter {
        self.run.lexicon()
    }
}
