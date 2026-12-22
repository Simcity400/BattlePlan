use std::collections::{HashMap, HashSet};
use std::io;
use std::ops::{Range, RangeInclusive};
use std::sync::Arc;

use crate::file::File;
use crate::source::{CompactEpoch, Plane};
use crate::source::{Chunks, Cursor, Epoch, EpochEntry, Lexicon, LogRows, Marks, RunInfo, Source, YearPage};
use crate::{Cell, ColumnId, Facts, FormId, Hour, Key, LogRow, RecordingFile, Refused, Revision, RunId, TableId};

pub struct OverlaySource {
    primary: Arc<File>,
    overlays: Vec<Arc<File>>,
    runs: Vec<RunInfo>,
    routes: HashMap<FormId, (usize, FormId)>,
    lex_offsets: HashMap<(RunId, usize), u32>,
    form_decls: HashMap<String, (u32, bool)>,
}

impl OverlaySource {
    pub fn new(primary: Arc<File>, overlays: Vec<Arc<File>>) -> Self {
        let mut form_decls: HashMap<String, (u32, bool)> = HashMap::new();
        for decl in &primary.recording_file().root().forms {
            form_decls.insert(decl.name.clone(), (decl.version, decl.derived));
        }

        let mut overlaid_names: HashSet<&str> = HashSet::new();
        for overlay in &overlays {
            for decl in &overlay.recording_file().root().forms {
                if decl.derived {
                    overlaid_names.insert(decl.name.as_str());
                }
            }
        }

        let mut next_form_id: u16 = 0;
        let mut runs: Vec<RunInfo> = primary
            .runs()
            .iter()
            .map(|run| {
                let mut cloned = run.clone();
                cloned.tables.retain(|table| match table.table {
                    TableId::Form(id) | TableId::Carry(id) => {
                        let superseded = overlaid_names.contains(table.title.as_ref());
                        if !superseded {
                            next_form_id = next_form_id.max(id.0.saturating_add(1));
                        }
                        !superseded
                    }
                    TableId::Recorded(_) => true,
                });
                cloned
            })
            .collect();

        let mut lex_offsets: HashMap<(RunId, usize), u32> = HashMap::new();
        for run in primary.runs() {
            let mut cur = primary.lexicon_len(run.id);
            for (ov_idx, overlay) in overlays.iter().enumerate() {
                let ov_len = overlay.lexicon_len(run.id);
                if ov_len > 0 {
                    lex_offsets.insert((run.id, ov_idx), cur);
                    cur = cur.saturating_add(ov_len);
                }
            }
        }

        let mut routes: HashMap<FormId, (usize, FormId)> = HashMap::new();
        let mut claimed_names: HashSet<String> = HashSet::new();
        for (ov_idx, overlay) in overlays.iter().enumerate() {
            let mut active_names: HashSet<&str> = HashSet::new();
            for decl in &overlay.recording_file().root().forms {
                if decl.derived && claimed_names.insert(decl.name.clone()) {
                    form_decls.insert(decl.name.clone(), (decl.version, decl.derived));
                    active_names.insert(decl.name.as_str());
                }
            }
            if active_names.is_empty() {
                continue;
            }
            let mut local_map: HashMap<FormId, FormId> = HashMap::new();
            for ov_run in overlay.runs() {
                let Ok(run_pos) = runs.binary_search_by_key(&ov_run.id, |r| r.id) else {
                    continue;
                };
                for table in &ov_run.tables {
                    if !active_names.contains(table.title.as_ref()) {
                        continue;
                    }
                    let mapped = match table.table {
                        TableId::Form(local) => {
                            let synth = *local_map.entry(local).or_insert_with(|| {
                                let id = FormId(next_form_id);
                                next_form_id = next_form_id.saturating_add(1);
                                routes.insert(id, (ov_idx, local));
                                id
                            });
                            TableId::Form(synth)
                        }
                        TableId::Carry(local) => {
                            let synth = *local_map.entry(local).or_insert_with(|| {
                                let id = FormId(next_form_id);
                                next_form_id = next_form_id.saturating_add(1);
                                routes.insert(id, (ov_idx, local));
                                id
                            });
                            TableId::Carry(synth)
                        }
                        TableId::Recorded(_) => continue,
                    };
                    let mut entry = table.clone();
                    entry.table = mapped;
                    runs[run_pos].tables.push(entry);
                }
            }
        }

        for run in &mut runs {
            run.tables.sort_by_key(|table| table.table);
        }

        Self { primary, overlays, runs, routes, lex_offsets, form_decls }
    }

    pub fn primary(&self) -> &Arc<File> {
        &self.primary
    }

    pub fn overlays(&self) -> &[Arc<File>] {
        &self.overlays
    }

    fn route(&self, table: TableId) -> Option<(usize, TableId)> {
        match table {
            TableId::Form(id) => self.routes.get(&id).map(|&(idx, local)| (idx, TableId::Form(local))),
            TableId::Carry(id) => self.routes.get(&id).map(|&(idx, local)| (idx, TableId::Carry(local))),
            TableId::Recorded(_) => None,
        }
    }

    fn reason_offset(&self, run: RunId, ov_idx: usize) -> u32 {
        self.lex_offsets.get(&(run, ov_idx)).copied().unwrap_or(0)
    }
}

impl Source for OverlaySource {
    fn revision(&self) -> Revision {
        self.primary.revision()
    }

    fn facts(&self) -> &Facts {
        self.primary.facts()
    }

    fn runs(&self) -> &[RunInfo] {
        &self.runs
    }

    fn year(&self, run: RunId, column: ColumnId, year: u32) -> io::Result<YearPage> {
        match self.route(column.table) {
            Some((ov_idx, local)) => self.overlays[ov_idx].year(run, ColumnId { table: local, field: column.field }, year),
            None => self.primary.year(run, column, year),
        }
    }

    fn latest_year_at(&self, run: RunId, column: ColumnId, max_year: u32) -> Option<u32> {
        match self.route(column.table) {
            Some((ov_idx, local)) => self.overlays[ov_idx].latest_year_at(run, ColumnId { table: local, field: column.field }, max_year),
            None => self.primary.latest_year_at(run, column, max_year),
        }
    }

    fn epoch(&self, run: RunId, column: ColumnId, entry: &EpochEntry, chunks: Chunks) -> io::Result<Epoch> {
        match self.route(column.table) {
            Some((ov_idx, local)) => self.overlays[ov_idx].epoch_shifted(
                run,
                ColumnId { table: local, field: column.field },
                entry,
                chunks,
                self.reason_offset(run, ov_idx),
            ),
            None => self.primary.epoch(run, column, entry, chunks),
        }
    }

    fn cells(&self, run: RunId, column: ColumnId, entry: &EpochEntry, chunks: Chunks, hour: Hour, wanted: &[u32]) -> io::Result<Vec<Cell<'static>>> {
        match self.route(column.table) {
            Some((ov_idx, local)) => self.overlays[ov_idx].cells_shifted(
                run,
                ColumnId { table: local, field: column.field },
                entry,
                chunks,
                hour,
                wanted,
                self.reason_offset(run, ov_idx),
            ),
            None => self.primary.cells(run, column, entry, chunks, hour, wanted),
        }
    }

    fn cursors(&self) -> bool {
        true
    }

    fn cursor(&self, run: RunId, column: ColumnId, entry: &EpochEntry, plane: &mut Plane, reuse: Option<Box<dyn Cursor>>, skip_snapshot: bool) -> io::Result<Box<dyn Cursor>> {
        match self.route(column.table) {
            Some((ov_idx, local)) => self.overlays[ov_idx].cursor_shifted(
                run,
                ColumnId { table: local, field: column.field },
                entry,
                plane,
                reuse,
                skip_snapshot,
                self.reason_offset(run, ov_idx),
            ),
            None => self.primary.cursor(run, column, entry, plane, reuse, skip_snapshot),
        }
    }

    fn seek_plane(&self, run: RunId, column: ColumnId, entry: &EpochEntry, chunks: Chunks, hour: Hour, plane: &mut Plane) -> io::Result<bool> {
        match self.route(column.table) {
            Some((ov_idx, local)) => self.overlays[ov_idx].seek_plane_shifted(
                run,
                ColumnId { table: local, field: column.field },
                entry,
                chunks,
                hour,
                plane,
                self.reason_offset(run, ov_idx),
            ),
            None => self.primary.seek_plane(run, column, entry, chunks, hour, plane),
        }
    }

    fn seek_bundle_planes(&self, run: RunId, requests: &[(ColumnId, &EpochEntry, Chunks, Hour)], planes: &mut [&mut Plane]) -> io::Result<bool> {
        if requests.len() < 2 {
            return Ok(false);
        }
        let first_route = self.route(requests[0].0.table).map(|(ov_idx, _)| ov_idx);
        match first_route {
            None => {
                if requests[1..].iter().any(|&(col, ..)| self.route(col.table).is_some()) {
                    return Ok(false);
                }
                self.primary.seek_bundle_planes(run, requests, planes)
            }
            Some(ov_idx) => {
                let mut local_reqs: Vec<(ColumnId, &EpochEntry, Chunks, Hour)> = Vec::with_capacity(requests.len());
                for &(col, entry, chunks, hour) in requests {
                    let Some((idx, local)) = self.route(col.table) else { return Ok(false) };
                    if idx != ov_idx {
                        return Ok(false);
                    }
                    local_reqs.push((ColumnId { table: local, field: col.field }, entry, chunks, hour));
                }
                self.overlays[ov_idx].seek_bundle_planes_shifted(run, &local_reqs, planes, self.reason_offset(run, ov_idx))
            }
        }
    }

    fn compact_cached(&self, run: RunId, column: ColumnId, entry: &EpochEntry, chunks: Chunks) -> Option<Arc<CompactEpoch>> {
        match self.route(column.table) {
            Some((ov_idx, local)) => self.overlays[ov_idx].compact_cached(run, ColumnId { table: local, field: column.field }, entry, chunks),
            None => self.primary.compact_cached(run, column, entry, chunks),
        }
    }

    fn is_compact_hot(&self, run: RunId, column: ColumnId, entry: &EpochEntry, chunks: Chunks) -> bool {
        match self.route(column.table) {
            Some((ov_idx, local)) => self.overlays[ov_idx].is_compact_hot(run, ColumnId { table: local, field: column.field }, entry, chunks),
            None => self.primary.is_compact_hot(run, column, entry, chunks),
        }
    }

    fn note_compact_seen(&self, run: RunId, column: ColumnId, entry: &EpochEntry, chunks: Chunks) {
        match self.route(column.table) {
            Some((ov_idx, local)) => self.overlays[ov_idx].note_compact_seen(run, ColumnId { table: local, field: column.field }, entry, chunks),
            None => self.primary.note_compact_seen(run, column, entry, chunks),
        }
    }

    fn build_compact_epoch(&self, run: RunId, column: ColumnId, entry: &EpochEntry, chunks: Chunks) -> io::Result<Option<Arc<CompactEpoch>>> {
        match self.route(column.table) {
            Some((ov_idx, local)) => self.overlays[ov_idx].build_compact_epoch(run, ColumnId { table: local, field: column.field }, entry, chunks),
            None => self.primary.build_compact_epoch(run, column, entry, chunks),
        }
    }

    fn build_bundle_compact_epochs(&self, run: RunId, requests: &[(ColumnId, &EpochEntry, Chunks)]) -> io::Result<Option<Vec<Option<Arc<CompactEpoch>>>>> {
        if requests.len() < 2 {
            return Ok(None);
        }
        let first_route = self.route(requests[0].0.table).map(|(ov_idx, _)| ov_idx);
        match first_route {
            None => {
                if requests[1..].iter().any(|&(col, ..)| self.route(col.table).is_some()) {
                    return Ok(None);
                }
                self.primary.build_bundle_compact_epochs(run, requests)
            }
            Some(ov_idx) => {
                let mut local_reqs: Vec<(ColumnId, &EpochEntry, Chunks)> = Vec::with_capacity(requests.len());
                for &(col, entry, chunks) in requests {
                    let Some((idx, local)) = self.route(col.table) else { return Ok(None) };
                    if idx != ov_idx {
                        return Ok(None);
                    }
                    local_reqs.push((ColumnId { table: local, field: col.field }, entry, chunks));
                }
                self.overlays[ov_idx].build_bundle_compact_epochs(run, &local_reqs)
            }
        }
    }

    fn keys(&self, run: RunId, table: TableId) -> io::Result<Vec<Key>> {
        match self.route(table) {
            Some((ov_idx, local)) => self.overlays[ov_idx].keys(run, local),
            None => self.primary.keys(run, table),
        }
    }

    fn lexicon(&self, run: RunId) -> io::Result<Lexicon> {
        let mut merged = self.primary.lexicon(run)?;
        for overlay in &self.overlays {
            if overlay.lexicon_len(run) == 0 {
                continue;
            }
            let extra = overlay.lexicon(run)?;
            for id in 0..extra.ends.len() {
                merged.push(extra.get(id as u32).unwrap_or_default());
            }
        }
        Ok(merged)
    }

    fn log(&self, run: RunId, table: TableId, rows: Range<u64>) -> io::Result<LogRows> {
        match self.route(table) {
            Some((ov_idx, local)) => self.overlays[ov_idx].log_shifted(run, local, rows, self.reason_offset(run, ov_idx)),
            None => self.primary.log(run, table, rows),
        }
    }

    fn log_through(&self, run: RunId, table: TableId, rows: Range<u64>, through: Hour) -> io::Result<(Vec<LogRow>, Vec<Cell<'static>>, usize)> {
        match self.route(table) {
            Some((ov_idx, local)) => self.overlays[ov_idx].log_through_selected(run, local, rows, through, None, self.reason_offset(run, ov_idx)),
            None => self.primary.log_through(run, table, rows, through),
        }
    }

    fn log_through_fields(&self, run: RunId, table: TableId, rows: Range<u64>, through: Hour, fields: &[u16]) -> io::Result<(Vec<LogRow>, Vec<Cell<'static>>, usize)> {
        match self.route(table) {
            Some((ov_idx, local)) => self.overlays[ov_idx].log_through_selected(run, local, rows, through, Some(fields), self.reason_offset(run, ov_idx)),
            None => self.primary.log_through_fields(run, table, rows, through, fields),
        }
    }

    fn log_through_rows(&self, run: RunId, table: TableId, rows: &[u64], through: Hour) -> io::Result<(Vec<LogRow>, Vec<Cell<'static>>, usize)> {
        match self.route(table) {
            Some((ov_idx, local)) => self.overlays[ov_idx].log_through_rows_exact(run, local, rows, through, self.reason_offset(run, ov_idx)),
            None => self.primary.log_through_rows(run, table, rows, through),
        }
    }

    fn births(&self, run: RunId, table: TableId, hours: RangeInclusive<Hour>) -> io::Result<Range<u64>> {
        match self.route(table) {
            Some((ov_idx, local)) => self.overlays[ov_idx].births(run, local, hours),
            None => self.primary.births(run, table, hours),
        }
    }

    fn has_amendments(&self, run: RunId, table: TableId, hours: RangeInclusive<Hour>) -> io::Result<bool> {
        match self.route(table) {
            Some((ov_idx, local)) => self.overlays[ov_idx].has_amendments(run, local, hours),
            None => self.primary.has_amendments(run, table, hours),
        }
    }

    fn amended_rows(&self, run: RunId, table: TableId, hours: RangeInclusive<Hour>) -> io::Result<Option<Vec<(u64, u16)>>> {
        match self.route(table) {
            Some((ov_idx, local)) => self.overlays[ov_idx].amended_rows(run, local, hours),
            None => self.primary.amended_rows(run, table, hours),
        }
    }

    fn cache_bytes(&self) -> usize {
        self.primary.cache_bytes() + self.overlays.iter().map(|ov| ov.cache_bytes()).sum::<usize>()
    }

    fn cache_cap_bytes(&self) -> usize {
        self.primary.cache_cap_bytes() + self.overlays.iter().map(|ov| ov.cache_cap_bytes()).sum::<usize>()
    }

    fn release_inactive_caches(&self) {
        self.primary.release_inactive_caches();
        for overlay in &self.overlays {
            overlay.release_inactive_caches();
        }
    }

    fn marks(&self, run: RunId) -> io::Result<Option<Marks>> {
        self.primary.marks(run)
    }

    fn superseded(&self) -> bool {
        self.primary.superseded()
    }

    fn form_declaration(&self, name: &str) -> Option<Option<(u32, bool)>> {
        Some(self.form_decls.get(name).copied())
    }
}

impl crate::source::FileSource for OverlaySource {
    fn file(&self) -> Option<&RecordingFile> {
        Some(self.primary.recording_file())
    }

    fn overlays(&self) -> &[Arc<File>] {
        &self.overlays
    }

    fn reopen(&self, file: Arc<dyn crate::ReadAt + Send + Sync>) -> Result<Arc<dyn crate::source::FileSource>, Refused> {
        let reopened = Arc::new(File::open_from_previous(&self.primary, file)?);
        if reopened.recording_file().identity() == self.primary.recording_file().identity() && !self.overlays.is_empty() {
            Ok(Arc::new(OverlaySource::new(reopened, self.overlays.clone())))
        } else {
            Ok(reopened)
        }
    }
}
