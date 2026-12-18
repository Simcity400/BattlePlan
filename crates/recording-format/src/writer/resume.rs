use super::{DiskReader, EpochSnapshot, FileWriter, LogTable, OpenEpoch, RunWriter, StateTable, TableWriter};
use crate::cell::{Cell, ColumnKind, Value};
use crate::close::{CloseRule, CloseRules};
use crate::codec::Codec;
use crate::directory::{DirectoryPage, RunDir, RunRef, Shape, TableDir, decode_run_list};
use crate::epoch::{ChangeRun, EpochSink};
use crate::file::RecordingFile;
use crate::ids::{Hour, Ordinal};
use crate::lexicon::LexiconWriter;
use crate::log::LogBlockWriter;
use crate::read_at::Sink;
use crate::refused::Refused;

struct ResumeSink<'a> {
    writer: &'a mut super::ColumnWriter,
    through: Hour,
    applied: u64,
    track_applied: bool,
    last_snap_cidx: Option<usize>,
}

impl EpochSink for ResumeSink<'_> {
    fn begin(&mut self, _kind: ColumnKind, _first: Hour, _through: Hour, _keys: usize, _changes: usize) -> Result<(), Refused> {
        Ok(())
    }

    fn snapshot(&mut self, ordinal: Ordinal, cell: Cell<'_>) -> Result<(), Refused> {
        let cidx = (ordinal as usize) >> super::COL_CHUNK_SHIFT;
        if let Some(prev) = self.last_snap_cidx
            && cidx != prev
        {
            self.writer.freeze_chunk_if_dense(prev);
        }
        self.last_snap_cidx = Some(cidx);
        if cell != Cell::Absent {
            self.writer.store(ordinal, cell);
        }
        Ok(())
    }

    fn snapshot_absent(&mut self, _from: Ordinal, _count: usize) -> Result<(), Refused> {
        Ok(())
    }

    fn part(&mut self, _after: Hour, _through: Hour, _changes: usize) -> Result<(), Refused> {
        if let Some(prev) = self.last_snap_cidx.take() {
            self.writer.freeze_chunk_if_dense(prev);
        }
        Ok(())
    }

    fn change(&mut self, hour: Hour, ordinal: Ordinal, cell: Cell<'_>) -> Result<(), Refused> {
        if let Some(prev) = self.last_snap_cidx.take() {
            self.writer.freeze_chunk_if_dense(prev);
        }
        if self.track_applied {
            self.applied += match cell {
                Cell::Value(Value::Bytes(now)) => {
                    self.writer.ensure_chunk_thawed(ordinal);
                    ChangeRun::byte_edit_cost(now, self.writer.current(ordinal), None)
                }
                _ => CloseRule::cost_of(cell),
            };
        }
        if hour <= self.through {
            self.writer.store(ordinal, cell);
        }
        Ok(())
    }

    fn end(&mut self, _last: Hour) -> Result<(), Refused> {
        if let Some(prev) = self.last_snap_cidx.take() {
            self.writer.freeze_chunk_if_dense(prev);
        }
        Ok(())
    }
}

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
        let mut table = StateTable::new(self.table as u32, held.spec.clone(), rules, false);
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
            let writer = &mut table.columns[column];
            let mut sink = ResumeSink { writer, through: self.through, applied: 0, track_applied: !entry.closed, last_snap_cidx: None };
            if entry.closed {
                self.file.epoch_into_upto(&entry, self.through, &mut sink)?;
            } else {
                self.file.epoch_into(&entry, crate::epoch::ALL_CHUNKS, &mut sink)?;
            }
            let applied = sink.applied;
            let writer = &mut table.columns[column];
            writer.grow(keys);
            for chunk in &mut writer.chunks {
                if let super::ColumnChunk::Dense(dense) = chunk {
                    dense.touches = 0;
                }
            }
            writer.open = (!entry.closed).then(|| {
                let written = entry.parts.last().map_or(entry.first, |part| part.through);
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
        let live = table.live();
        let mut next_settle = Hour::MAX;
        for (at, column) in table.columns.iter().enumerate() {
            let col_next = column.next_settle_hour(live);
            table.col_next_settle[at] = col_next;
            next_settle = next_settle.min(col_next);
        }
        table.next_settle = next_settle;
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
            streaming: false,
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
