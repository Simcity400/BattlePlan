use super::{DiskReader, EpochSnapshot, FileWriter, LogTable, OpenEpoch, RunWriter, StateTable, TableWriter};
use crate::cell::Cell;
use crate::close::{CloseRule, CloseRules};
use crate::codec::Codec;
use crate::directory::{DirectoryPage, RunDir, RunRef, Shape, TableDir, decode_run_list};
use crate::epoch::ChangeRun;
use crate::file::RecordingFile;
use crate::ids::{Hour, Ordinal};
use crate::lexicon::LexiconWriter;
use crate::log::LogBlockWriter;
use crate::read_at::Sink;
use crate::refused::Refused;

fn first_epoch(file: &RecordingFile, table: &TableDir, column: usize) -> Result<Option<Hour>, Refused> {
    let held = &table.columns[column];
    if let Some(extent) = held.years.iter().flatten().next() {
        return Ok(file.year_page(extent)?.epochs.first().map(|entry| entry.first));
    }
    Ok(held.recent.first().map(|entry| entry.first))
}

struct Place<'f> {
    file: &'f RecordingFile,
    dir: &'f RunDir,
    table: usize,
    through: Hour,
}

impl Place<'_> {
    fn state(&self, rules: &CloseRules, disk: Option<DiskReader>) -> Result<StateTable, Refused> {
        let held = &self.dir.tables[self.table];
        let mut table = StateTable::new(self.table as u32, held.spec.clone(), rules);
        table.set_disk(disk.clone());
        let key_block = self.file.keys(held)?;
        table.keys.load_resumed(key_block.keys());
        drop(key_block);
        if disk.is_some() && held.keys as usize >= super::KEY_CHUNK_LEN {
            table.keys.disk_blocks = held.key_blocks.clone();
            table.keys.spill_cold_to_disk();
        }
        table.flushed = table.keys.len() as u32;
        table.standing = held.standings.runs().last().map(|&(_, standing)| standing);
        let run_first = self.dir.start.first;
        table.ended_hour = (self.through >= run_first).then_some(self.through);
        let Some(first) = first_epoch(self.file, held, 0)?.filter(|&first| first <= self.through) else { return Ok(table) };
        table.first = Some(first);
        let keys = held.keys as usize;
        for column in 0..table.columns.len() {
            let entry = self
                .file
                .epoch_entry(self.dir, self.table, column, self.through)?
                .ok_or_else(|| Refused::damaged("a run directory", format!("has no epoch of column {column} at its last committed hour")))?;
            let epoch = self.file.epoch(&entry, entry.chunks())?;
            let values = epoch.column_at(self.through);
            let writer = &mut table.columns[column];
            for ordinal in 0..values.len() as Ordinal {
                let cell = values.get(ordinal, &epoch);
                if cell != Cell::Absent {
                    writer.store(ordinal, cell);
                }
            }
            writer.grow(keys);
            for chunk in &mut writer.chunks {
                if let super::ColumnChunk::Dense(dense) = chunk {
                    dense.touches = 0;
                }
            }
            writer.open = (!entry.closed).then(|| {
                let written = entry.parts.last().map_or(entry.first, |part| part.through);
                let applied = (0..epoch.changes.len()).map(|at| CloseRule::cost_of(epoch.change(at).2)).sum();
                OpenEpoch { first: entry.first, keys: entry.keys as usize, snapshot: EpochSnapshot::Committed, run: ChangeRun::new(written), written, committed: entry.changes, applied }
            });
            if column == 0 {
                table.sync_alive_from_col0();
            }
            if disk.is_some() {
                table.columns[column].spill_all_on_resume(&entry, self.through);
            } else {
                table.columns[column].trim_chunks(true, true, Some(self.through));
            }
        }
        Ok(table)
    }
}

fn log_table(index: usize, held: &TableDir, ended: Option<Hour>) -> LogTable {
    let mut table = LogTable::new(index as u32, held.spec.clone());
    table.rows = held.rows();
    table.block = LogBlockWriter::new(table.rows, table.kinds.clone());
    table.standing = held.standings.runs().last().map(|&(_, standing)| standing);
    table.ended_hour = ended;
    table
}

impl RunWriter {
    fn resume(file: &RecordingFile, held: &RunRef, rules: CloseRules, disk: Option<DiskReader>) -> Result<RunWriter, Refused> {
        let _l = engine_allocation::labels::enter(engine_allocation::labels::owner("resume_writer"), engine_allocation::labels::Kind::Seal);
        let dir = file.run_dir(held.run)?;
        let through = held.through;
        if dir.through != through {
            return Err(Refused::damaged("a run directory", format!("ends at hour {} where the root names {through}", dir.through)));
        }
        let first = dir.start.first;
        let ended = (through >= first).then_some(through);
        let lexicon = LexiconWriter::resumed(&file.lexicon(&dir)?);
        let mut tables = Vec::with_capacity(dir.tables.len());
        for (index, table) in dir.tables.iter().enumerate() {
            tables.push(match table.spec.shape {
                Shape::State => TableWriter::State(Box::new(Place { file, dir: &dir, table: index, through }.state(&rules, disk.clone())?)),
                Shape::Log => TableWriter::Log(Box::new(log_table(index, table, ended))),
            });
        }
        let directory_year = dir.year(ended.unwrap_or(first));
        Ok(RunWriter {
            rules,
            page: DirectoryPage { through, ..DirectoryPage::default() },
            delta_idx: Vec::new(),
            tables,
            lexicon,
            ended,
            directory: held.directory,
            last_page: held.page,
            directory_year,
            dir,
            disk,
        })
    }
}

impl<S: Sink> FileWriter<S> {
    pub fn resume(sink: S, file: &RecordingFile, codec: Codec, rules: CloseRules) -> Result<FileWriter<S>, Refused> {
        let revision = file.revision();
        if sink.len() != revision.length {
            return Err(Refused::damaged(
                "a recording taken up",
                format!("holds {} bytes where its last whole revision ends at {}", sink.len(), revision.length),
            ));
        }
        let reader = sink.reader().map(DiskReader);
        let root = file.root();
        let finished = match root.finished {
            Some(extent) => decode_run_list(&file.section(&extent)?)?,
            None => Vec::new(),
        };
        let mut runs = Vec::with_capacity(root.open.len());
        for held in &root.open {
            runs.push(RunWriter::resume(file, held, rules, reader.clone())?);
        }
        let facts_floor = if root.open.is_empty() && finished.is_empty() {
            root.facts.iter().map(|fact| fact.extent.offset + u64::from(fact.extent.stored)).max().unwrap_or(0)
        } else {
            0
        };
        Ok(FileWriter {
            sink,
            reader,
            codec,
            rules,
            revision: root.revision,
            facts: root.facts.clone(),
            forms: root.forms.clone(),
            named: root.named.clone(),
            finished,
            finished_list: root.finished,
            finished_dirty: false,
            parallel_compression: true,
            tight_memory: false,
            facts_floor,
            runs,
        })
    }
}
