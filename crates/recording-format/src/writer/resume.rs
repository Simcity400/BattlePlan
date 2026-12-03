use super::{FileWriter, LogTable, OpenEpoch, RunWriter, StateTable, TableWriter};
use crate::cell::{Cell, OPTIONAL_NONE, State, Value};
use crate::close::{CloseRule, CloseRules};
use crate::codec::Codec;
use crate::directory::{DirectoryPage, RunDir, RunRef, Shape, TableDir, decode_run_list};
use crate::epoch::{ChangeRun, Column, Epoch};
use crate::file::RecordingFile;
use crate::ids::{Hour, Ordinal};
use crate::lexicon::LexiconWriter;
use crate::log::LogBlockWriter;
use crate::read_at::Sink;
use crate::refused::Refused;
use crate::standing::Standing;
use crate::summary::{LEVELS, Pyramid, Summary, bucket_of};

fn blind(standing: Option<Standing>) -> bool {
    matches!(standing, Some(Standing::NotRecorded(_) | Standing::Unavailable(_) | Standing::Withheld(_)))
}

fn first_epoch(file: &RecordingFile, table: &TableDir, column: usize) -> Result<Option<Hour>, Refused> {
    let held = &table.columns[column];
    if let Some(extent) = held.years.iter().flatten().next() {
        return Ok(file.year_page(extent)?.epochs.first().map(|entry| entry.first));
    }
    Ok(held.recent.first().map(|entry| entry.first))
}

struct Walk<'f> {
    file: &'f RecordingFile,
    dir: &'f RunDir,
    table: usize,
    column: usize,
    epoch: Option<Epoch>,
    values: Column,
}

impl Walk<'_> {
    fn at(&mut self, hour: Hour) -> Result<(&Epoch, &Column), Refused> {
        if !self.epoch.as_ref().is_some_and(|epoch| epoch.holds(hour)) {
            let entry = self
                .file
                .epoch_entry(self.dir, self.table, self.column, hour)?
                .ok_or_else(|| Refused::damaged("a run directory", format!("has no epoch of column {} at hour {hour}", self.column)))?;
            let epoch = self.file.epoch(&entry, entry.chunks())?;
            epoch.reset(&mut self.values, hour);
            self.epoch = Some(epoch);
        }
        let epoch = self.epoch.as_ref().expect("the epoch holding the hour");
        epoch.advance(&mut self.values, hour);
        Ok((epoch, &self.values))
    }
}

fn summarised(cell: Cell<'_>, blind: bool, optional: bool) -> (State, i64) {
    match cell {
        Cell::Absent => (State::Absent, 0),
        _ if blind => (State::Unrecorded, 0),
        Cell::Value(Value::Number(number)) if optional && number == OPTIONAL_NONE => (State::Missing, 0),
        Cell::Value(Value::Number(number)) => (State::Value, number),
        other => (other.state(), 0),
    }
}

struct Place<'f> {
    file: &'f RecordingFile,
    dir: &'f RunDir,
    table: usize,
    through: Hour,
}

impl Place<'_> {
    fn pyramid(&self, column: usize, table_first: Hour, keys: usize, optional: bool) -> Result<Pyramid, Refused> {
        let run_first = self.dir.start.first;
        let through = self.through;
        let held = &self.dir.tables[self.table];
        let starts: Vec<Hour> = (0..LEVELS).map(|level| bucket_of(run_first, level, through + 1).max(table_first)).collect();
        let mut levels = vec![vec![Summary::default(); keys]; LEVELS as usize];
        let mut walk = Walk { file: self.file, dir: self.dir, table: self.table, column, epoch: None, values: Column::default() };
        for hour in starts[0]..=through {
            let blind = blind(held.standings.at(hour));
            let (epoch, values) = walk.at(hour)?;
            for (ordinal, summary) in levels[0].iter_mut().enumerate() {
                let (state, value) = summarised(values.get(ordinal as Ordinal, epoch), blind, optional);
                summary.add(state, value, 1);
            }
        }
        for level in 1..LEVELS as usize {
            let (from, to) = (starts[level], starts[level - 1]);
            if from >= to {
                continue;
            }
            for entry in held.summaries.iter().filter(|entry| usize::from(entry.level) == level - 1 && entry.first >= from && entry.last < to) {
                let block = self.file.summary(entry)?;
                let slot = block
                    .columns
                    .iter()
                    .position(|&at| at as usize == column)
                    .ok_or_else(|| Refused::damaged("a summary block", format!("does not hold column {column}")))?;
                for bucket in block.buckets.iter().filter(|bucket| bucket.first >= from && bucket.last < to) {
                    let summaries = bucket.columns.get(slot).ok_or_else(|| Refused::damaged("a summary block", "holds fewer columns than it names"))?;
                    let hours = u32::try_from(bucket.last - bucket.first + 1).map_err(|_| Refused::damaged("a summary block", "names a bucket that ends before it begins"))?;
                    for (ordinal, summary) in levels[level].iter_mut().enumerate() {
                        match summaries.get(ordinal) {
                            Some(closed) => summary.merge(closed),
                            None => summary.add(State::Absent, 0, hours),
                        }
                    }
                }
            }
        }
        Ok(Pyramid::resumed(run_first, through + 1, keys, levels, starts))
    }

    fn state(&self, rules: &CloseRules) -> Result<StateTable, Refused> {
        let held = &self.dir.tables[self.table];
        let mut table = StateTable::new(self.table as u32, held.spec.clone(), rules);
        for &key in self.file.keys(held)?.keys() {
            table.ordinal_of(key);
        }
        table.flushed = table.keys.len() as u32;
        table.standing = held.standings.runs().last().map(|&(_, standing)| standing);
        table.blind = blind(table.standing);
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
                    writer.store(ordinal, &cell.owned());
                }
            }
            writer.grow(keys);
            writer.open = (!entry.closed).then(|| {
                let written = entry.parts.last().map_or(entry.first, |part| part.through);
                let applied = (0..epoch.changes.len()).map(|at| CloseRule::cost_of(epoch.change(at).2)).sum();
                OpenEpoch { first: entry.first, keys: entry.keys as usize, snapshot: None, run: ChangeRun::new(written), written, committed: entry.changes, applied }
            });
        }
        for at in held.spec.summarised() {
            let optional = held.spec.columns[at as usize].optional;
            table.columns[at as usize].pyramid = Some(self.pyramid(at as usize, first, keys, optional)?);
        }
        Ok(table)
    }
}

fn log_table(index: usize, held: &TableDir) -> LogTable {
    let mut table = LogTable::new(index as u32, held.spec.clone());
    table.rows = held.rows();
    table.block = LogBlockWriter::new(table.rows, table.kinds.clone());
    table.standing = held.standings.runs().last().map(|&(_, standing)| standing);
    table
}

impl RunWriter {
    fn resume(file: &RecordingFile, held: &RunRef, rules: CloseRules) -> Result<RunWriter, Refused> {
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
                Shape::State => TableWriter::State(Place { file, dir: &dir, table: index, through }.state(&rules)?),
                Shape::Log => TableWriter::Log(log_table(index, table)),
            });
        }
        let directory_year = dir.year(ended.unwrap_or(first));
        Ok(RunWriter {
            rules,
            page: DirectoryPage { through, ..DirectoryPage::default() },
            tables,
            lexicon,
            ended,
            directory: held.directory,
            last_page: held.page,
            directory_year,
            dir,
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
        let root = file.root();
        let finished = match root.finished {
            Some(extent) => decode_run_list(&file.section(&extent)?)?,
            None => Vec::new(),
        };
        let mut runs = Vec::with_capacity(root.open.len());
        for held in &root.open {
            runs.push(RunWriter::resume(file, held, rules)?);
        }
        Ok(FileWriter {
            sink,
            codec,
            rules,
            revision: root.revision,
            facts: root.facts.clone(),
            forms: root.forms.clone(),
            named: root.named.clone(),
            finished,
            finished_list: root.finished,
            finished_dirty: false,
            runs,
        })
    }
}
