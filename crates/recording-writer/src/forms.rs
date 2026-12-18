use std::io;
use std::sync::{Arc, Mutex};

use recording_format::{FormDecl, FormId, FormRegistry, Hour, LexiconWriter, LogTable, RecordingFile, RunDir, RunId, RunStart, RunWriter, StateTable, StringId, TableId, TableLane, TableSpec};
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

pub trait BatchTarget {
    fn begin_lanes(&mut self, run: RunId) -> io::Result<Arc<Mutex<LexiconWriter>>>;
    fn checkout_lane(&mut self, run: RunId, indices: &[u32], shared_lex: Arc<Mutex<LexiconWriter>>) -> io::Result<TableLane>;
    fn checkin_lane(&mut self, run: RunId, through: Hour, lane: TableLane) -> io::Result<()>;
    fn end_lanes(&mut self, run: RunId, shared_lex: Arc<Mutex<LexiconWriter>>) -> io::Result<()>;
}

pub trait Forms: Send {
    fn begin_run(&mut self, begin: &RunBegin<'_>, tables: &mut FormTables<'_>) -> io::Result<()>;

    fn hour(&mut self, hour: &HourIn<'_>, tables: &mut FormTables<'_>) -> io::Result<()>;

    fn end_run(&mut self, last: Hour, tables: &mut FormTables<'_>) -> io::Result<()>;

    fn save(&self) -> io::Result<Vec<u8>>;

    fn save_into(&self, out: &mut Vec<u8>) -> io::Result<()> {
        let bytes = self.save()?;
        out.extend_from_slice(&bytes);
        Ok(())
    }

    fn load(&mut self, saved: &[u8], committed: &RecordingFile) -> io::Result<()>;

    fn shed(&mut self, _evict_idle: bool, _collect: &(dyn Fn() + Sync)) {}

    fn set_finalizing(&mut self, _finalizing: bool) {}

    fn is_noop(&self) -> bool {
        false
    }

    fn supports_batch(&self) -> bool {
        false
    }

    fn inline_tables(&self) -> Vec<u32> {
        Vec::new()
    }

    fn hour_inline(&mut self, hour: &HourIn<'_>, tables: &mut FormTables<'_>) -> io::Result<()> {
        self.hour(hour, tables)
    }

    fn fold_batch(
        &mut self,
        _run: RunId,
        _branch: BranchId,
        _from: Hour,
        _through: Hour,
        _run_first: Hour,
        _recorded_dir: &RunDir,
        _recorded_file: &RecordingFile,
        _target: &mut dyn BatchTarget,
    ) -> io::Result<()> {
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct NoForms;

impl Forms for NoForms {
    fn is_noop(&self) -> bool {
        true
    }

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

enum TablesBack<'a> {
    Run { forms: FormRegistry<'a>, run: &'a mut RunWriter },
    Lane(&'a mut TableLane),
}

pub struct FormTables<'a> {
    back: TablesBack<'a>,
}

fn is_form(table: TableId) -> bool {
    matches!(table, TableId::Form(_) | TableId::Carry(_))
}

impl<'a> FormTables<'a> {
    pub fn new(forms: FormRegistry<'a>, run: &'a mut RunWriter) -> FormTables<'a> {
        FormTables { back: TablesBack::Run { forms, run } }
    }

    pub fn from_lane(lane: &'a mut TableLane) -> FormTables<'a> {
        FormTables { back: TablesBack::Lane(lane) }
    }

    pub fn run(&self) -> RunId {
        match &self.back {
            TablesBack::Run { run, .. } => run.run(),
            TablesBack::Lane(lane) => lane.run(),
        }
    }

    pub fn form(&mut self, decl: FormDecl) -> FormId {
        match &mut self.back {
            TablesBack::Run { forms, .. } => forms.form(decl),
            TablesBack::Lane(_) => panic!("forms cannot be declared inside a batch lane"),
        }
    }

    pub fn retain_versions(&mut self, keep: impl Fn(&FormDecl) -> bool) {
        match &mut self.back {
            TablesBack::Run { forms, .. } => forms.retain_versions(keep),
            TablesBack::Lane(_) => panic!("form versions cannot be changed inside a batch lane"),
        }
    }

    pub fn declare(&mut self, spec: TableSpec) -> u32 {
        assert!(is_form(spec.table), "{:?} is a recorded table; derived forms declare only form and carry tables", spec.table);
        match &mut self.back {
            TablesBack::Run { run, .. } => run.declare(spec),
            TablesBack::Lane(_) => panic!("tables cannot be declared inside a batch lane"),
        }
    }

    pub fn table(&self, table: TableId) -> Option<u32> {
        if !is_form(table) {
            return None;
        }
        match &self.back {
            TablesBack::Run { run, .. } => run.table_index(table),
            TablesBack::Lane(_) => None,
        }
    }

    pub fn state(&mut self, index: u32) -> &mut StateTable {
        let table = match &mut self.back {
            TablesBack::Run { run, .. } => run.state(index),
            TablesBack::Lane(lane) => lane.state(index),
        }
        .unwrap_or_else(|| panic!("table {index} is not a state table of this run"));
        assert!(is_form(table.spec().table), "{:?} is a recorded table, written by the transposer", table.spec().table);
        table
    }

    pub fn log(&mut self, index: u32) -> &mut LogTable {
        let table = match &mut self.back {
            TablesBack::Run { run, .. } => run.log(index),
            TablesBack::Lane(lane) => lane.log(index),
        }
        .unwrap_or_else(|| panic!("table {index} is not a log table of this run"));
        assert!(is_form(table.spec().table), "{:?} is a recorded table, written by the transposer", table.spec().table);
        table
    }

    pub fn intern(&mut self, text: &str) -> StringId {
        match &mut self.back {
            TablesBack::Run { run, .. } => run.lexicon().id(text),
            TablesBack::Lane(lane) => lane.intern(text),
        }
    }

    pub fn lexicon(&mut self) -> &mut LexiconWriter {
        match &mut self.back {
            TablesBack::Run { run, .. } => run.lexicon(),
            TablesBack::Lane(_) => panic!("use FormTables::intern inside a batch lane"),
        }
    }
}
