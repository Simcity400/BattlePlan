use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::Arc;

use super::*;
use native_politics::feed::{self, column};
use native_politics::feed_view::{FeedEntry, FeedIndex, NEWS_KIND, kind_of};

const LIST_VERSION: u32 = 2;
const EVENTS_CHECKED: usize = 64;

struct Seen {
    entry: FeedEntry,
    event: Option<Arc<str>>,
    certain: bool,
}

impl Seen {
    fn new(source: usize, kind: &'static str, hour: i32, (actor, target): (Option<u64>, Option<u64>), event: Option<Arc<str>>, certain: bool) -> Self {
        let dispatch = event.clone().filter(|_| kind == NEWS_KIND);
        Self { entry: FeedEntry::from_parts(source, kind, hour, actor, target, dispatch), event, certain }
    }
}

pub(super) struct Read<'a> {
    pub(super) reader: &'a Reader,
    pub(super) line: &'a Line,
    pub(super) generation: &'a Generation,
    pub(super) form: &'a LogForm,
    pub(super) hour: i32,
}

impl Read<'_> {
    pub(super) fn scan(&self, pieces: Vec<Piece>, mut visit: impl FnMut(usize, RunId, &recording::LogRow, &[Cell<'static>]) -> Result<(), Refusal>) -> Result<(), Refusal> {
        if pieces.is_empty() {
            return Ok(());
        }
        let at = at_of(self.reader, self.line, self.hour);
        let table = TableId::Form(self.form.index);
        let mut batch = self.reader.batch(self.generation);
        let mut planned: Vec<(usize, RunId, u64, Slot<LogAt>)> = Vec::new();
        for piece in pieces {
            let stretch = self.line.stretches.iter().position(|s| *s == piece.stretch).ok_or_else(|| damaged(self.form.name, "a feed stretch is not on the line"))?;
            let mut start = piece.rows.start;
            while start < piece.rows.end {
                let end = (start + SCANNED).min(piece.rows.end);
                let base = (piece.position + start - piece.rows.start) as usize;
                let slot = batch.line_log(&at, table, stretch, start..end);
                planned.push((base, piece.stretch.run, end - start, slot));
                start = end;
            }
        }
        let mut answers = batch.run(None);
        for (base, run, expected, slot) in planned {
            let held = answers.take(slot)?;
            if held.rows.len() as u64 != expected {
                return Err(damaged(self.form.name, "the feed index is shorter than its recorded span"));
            }
            for i in 0..held.rows.len() {
                let (row, cells) = held.row(i).ok_or_else(|| damaged(self.form.name, "a feed row with no cells"))?;
                visit(base + i, run, row, cells)?;
            }
        }
        Ok(())
    }

    pub(super) fn amended(&self, since: i32) -> Result<bool, Refusal> {
        Ok(self.amended_rows(since + 1..=self.hour)?.is_none_or(|rows| !rows.is_empty()))
    }

    fn start_hour(&self) -> i32 {
        self.line.stretches.first().map_or(self.hour, |stretch| stretch.first)
    }

    fn scan_entries_for_ask(&self, pieces: Vec<Piece>, ask: &Ask) -> Result<Vec<FeedEntry>, Refusal> {
        if pieces.is_empty() {
            return Ok(Vec::new());
        }
        if ask.sift.is_plain() {
            return Ok(self.shown(self.seen(pieces, ask.filter.as_ref())?));
        }
        let mut fresh = Vec::new();
        self.scan(pieces, |source, _, row, cells| {
            if !self.form.hidden(cells)? {
                let o = self.form.occurrence(row, cells, self.hour, false)?;
                if o.matches(ask.filter.as_ref()) && self.form.admits(&ask.sift, row, cells, self.hour, &o)? && let Some(entry) = FeedEntry::of(source, &o) && entry.is_event_since(self.start_hour()) {
                    fresh.push(entry);
                }
            }
            Ok(())
        })?;
        Ok(fresh)
    }

    fn hides(&self, event: &str) -> bool {
        self.form.facts.definitions.event_hidden(event)
    }

    fn shown(&self, seen: Vec<Seen>) -> Vec<FeedEntry> {
        if self.form.facts.show_hidden {
            return seen.into_iter().map(|seen| seen.entry).collect();
        }
        let events: BTreeSet<Arc<str>> = seen.iter().filter_map(|seen| seen.event.clone()).collect();
        let events: Vec<Arc<str>> = events.into_iter().collect();
        let chunks: Vec<&[Arc<str>]> = events.chunks(EVENTS_CHECKED).collect();
        let hidden: HashSet<&str> = self.reader.spread(chunks, |chunk| chunk.iter().map(|event| &**event).filter(|event| self.hides(event)).collect::<Vec<_>>()).into_iter().flatten().collect();
        seen.into_iter().filter(|seen| seen.event.as_deref().is_none_or(|event| !hidden.contains(event))).map(|seen| seen.entry).collect()
    }

    fn seen(&self, pieces: Vec<Piece>, filter: Option<&dataset::log::Filter>) -> Result<Vec<Seen>, Refusal> {
        if pieces.is_empty() {
            return Ok(Vec::new());
        }
        let mut scan_fields: Vec<u16> = Vec::with_capacity(5);
        if filter.is_some() {
            scan_fields.push(INDEX);
        }
        if let Some(f) = self.form.fields.get(column::KIND).copied().flatten() {
            scan_fields.push(FIRST_CELL + f);
        }
        if let Some(k) = self.form.key_at {
            scan_fields.push(FIRST_CELL + k);
        }
        if let Some(f) = self.form.fields.get(column::ACTOR).copied().flatten() {
            scan_fields.push(FIRST_CELL + f);
        }
        if let Some(f) = self.form.fields.get(column::TARGET).copied().flatten() {
            scan_fields.push(FIRST_CELL + f);
        }
        let at = at_of(self.reader, self.line, self.hour);
        let table = TableId::Form(self.form.index);
        let mut batch = self.reader.batch(self.generation);
        let mut planned: Vec<(usize, u64, Slot<LogAt>)> = Vec::new();
        for piece in pieces {
            let stretch = self.line.stretches.iter().position(|s| *s == piece.stretch).ok_or_else(|| damaged(self.form.name, "a feed stretch is not on the line"))?;
            let mut start = piece.rows.start;
            while start < piece.rows.end {
                let end = (start + SCANNED).min(piece.rows.end);
                let base = (piece.position + start - piece.rows.start) as usize;
                let slot = batch.line_log_fields(&at, table, stretch, start..end, &scan_fields);
                planned.push((base, end - start, slot));
                start = end;
            }
        }
        let mut answers = batch.run(None);
        let mut chunks: Vec<(usize, LogAt)> = Vec::with_capacity(planned.len());
        for (base, expected, slot) in planned {
            let held = answers.take(slot)?;
            if held.rows.len() as u64 != expected {
                return Err(damaged(self.form.name, "the feed index is shorter than its recorded span"));
            }
            chunks.push((base, held));
        }
        let parse_chunk = |(base, held): (usize, LogAt)| -> Result<Vec<Seen>, Refusal> {
            let mut local = Vec::with_capacity(held.rows.len());
            for i in 0..held.rows.len() {
                let (row, cells) = held.row(i).ok_or_else(|| damaged(self.form.name, "a feed row with no cells"))?;
                if let Some(seen) = feed_entry_fast(self.form, base + i, row, cells, filter)? && seen.entry.is_event_since(self.start_hour()) {
                    local.push(seen);
                }
            }
            Ok(local)
        };
        if chunks.len() > 2 {
            let parts = self.reader.spread(chunks, parse_chunk);
            let mut out = Vec::new();
            for part in parts {
                out.extend(part?);
            }
            Ok(out)
        } else {
            let mut out = Vec::new();
            for chunk in chunks {
                out.extend(parse_chunk(chunk)?);
            }
            Ok(out)
        }
    }

    fn amended_rows(&self, range: std::ops::RangeInclusive<i32>) -> Result<Option<Vec<(RunId, u64)>>, Refusal> {
        if range.start() > range.end() {
            return Ok(Some(Vec::new()));
        }
        let Some(exact) = self.reader.log_amended_rows(self.line, TableId::Form(self.form.index), range.clone()) else {
            return Ok(None);
        };
        let mut unique: Vec<(RunId, u64)> = Vec::new();
        for (run, row, _) in exact {
            if !unique.contains(&(run, row)) {
                unique.push((run, row));
            }
        }
        if let Some(amended) = self.form.amended {
            let table = TableId::Form(amended);
            if self.line.stretches.iter().any(|s| self.reader.run_holds(s.run, table)) {
                let Some(comp_exact) = self.reader.log_amended_rows(self.line, table, range.clone()) else {
                    return Ok(None);
                };
                let births = {
                    let mut batch = self.reader.batch(self.generation);
                    let slot = batch.born_if_held(self.line, table, range.clone());
                    batch.run(None).take(slot)?
                };
                let mut to_read: Vec<(Stretch, Range<u64>)> = births.stretches.into_iter().filter(|(_, rows)| rows.start < rows.end).collect();
                let mut single_rows: Vec<(usize, u64)> = Vec::with_capacity(comp_exact.len());
                for (am_run, am_row, _) in comp_exact {
                    if let Some(s_idx) = self.line.stretches.iter().position(|s| s.run == am_run && s.last >= *range.start() && s.first <= *range.end()) {
                        single_rows.push((s_idx, am_row));
                    }
                }
                single_rows.sort_unstable();
                single_rows.dedup();
                for (s_idx, am_row) in single_rows {
                    let stretch = self.line.stretches[s_idx];
                    match to_read.last_mut() {
                        Some((last_s, last_r)) if *last_s == stretch && last_r.end == am_row => {
                            last_r.end = am_row + 1;
                        }
                        _ => to_read.push((stretch, am_row..am_row + 1)),
                    }
                }
                if !to_read.is_empty() {
                    let range_end = *range.end();
                    let mut batch = self.reader.batch(self.generation);
                    let mut slots = Vec::new();
                    for (stretch, rows) in to_read {
                        if stretch.first > stretch.last {
                            return Ok(None);
                        }
                        let read_hour = stretch.last.min(range_end).max(stretch.first);
                        let at_hour = at_of(self.reader, self.line, read_hour);
                        let mut start = rows.start;
                        while start < rows.end {
                            let end = (start + SCANNED).min(rows.end);
                            slots.push(batch.log(&at_hour, table, start..end));
                            start = end;
                        }
                    }
                    let mut answers = batch.run(None);
                    for slot in slots {
                        let held = answers.take(slot)?;
                        for i in 0..held.rows.len() {
                            let Some((_, cells)) = held.row(i) else { continue };
                            let Some(origin_run) = cells.get(usize::from(recording::AMENDED_RUN)).and_then(number).and_then(|v| u32::try_from(v).ok()) else { continue };
                            let Some(origin_row) = cells.get(usize::from(recording::AMENDED_ROW)).and_then(number).map(|v| v as u64) else { continue };
                            let pair = (RunId(origin_run), origin_row);
                            if !unique.contains(&pair) {
                                unique.push(pair);
                            }
                        }
                    }
                }
            }
        }
        Ok(Some(unique))
    }

    fn patch_entries(
        &self,
        births: &[(Stretch, Range<u64>)],
        ask: &Ask,
        amended: &[(RunId, u64)],
        entries: &mut Vec<FeedEntry>,
    ) -> Result<(), Refusal> {
        let mut wanted: Vec<(usize, usize, u64)> = Vec::new();
        for &(run, row_id) in amended {
            if let Some(source) = find_source_pos(births, run, row_id)
                && let Some(stretch_idx) = births
                    .iter()
                    .find(|(s, rows)| s.run == run && rows.contains(&row_id))
                    .and_then(|(s, _)| self.line.stretches.iter().position(|held| held == s))
            {
                wanted.push((source as usize, stretch_idx, row_id));
            }
        }
        if wanted.is_empty() {
            return Ok(());
        }
        let at = at_of(self.reader, self.line, self.hour);
        let table = TableId::Form(self.form.index);
        let read: Vec<LogAt> = {
            let mut batch = self.reader.batch(self.generation);
            let slots: Vec<_> = wanted
                .iter()
                .map(|&(_, stretch_idx, row_id)| batch.line_log(&at, table, stretch_idx, row_id..row_id + 1))
                .collect();
            let mut answers = batch.run(None);
            slots.into_iter().map(|slot| answers.take(slot)).collect::<Result<_, _>>()?
        };
        for (&(source, _, _), held) in wanted.iter().zip(&read) {
            let replacement = match held.row(0) {
                Some((row, cells)) if ask.sift.is_plain() => feed_entry_fast(self.form, source, row, cells, ask.filter.as_ref())?
                    .filter(|seen| self.form.facts.show_hidden || seen.event.as_deref().is_none_or(|event| !self.hides(event)))
                    .map(|seen| seen.entry),
                Some((row, cells)) if !self.form.hidden(cells)? => {
                    let o = self.form.occurrence(row, cells, self.hour, false)?;
                    if o.matches(ask.filter.as_ref()) && self.form.admits(&ask.sift, row, cells, self.hour, &o)? { FeedEntry::of(source, &o) } else { None }
                }
                _ => None,
            };
            let replacement = replacement.filter(|entry| entry.is_event_since(self.start_hour()));
            match (entries.binary_search_by_key(&source, FeedEntry::source), replacement) {
                (Ok(at), Some(entry)) => entries[at] = entry,
                (Ok(at), None) => {
                    entries.remove(at);
                }
                (Err(at), Some(entry)) => entries.insert(at, entry),
                (Err(_), None) => {}
            }
        }
        Ok(())
    }
}

fn cell_slot(form: &LogForm, cells: &[Cell<'static>], col: usize) -> Result<Option<u64>, Refusal> {
    let Some(field) = form.fields.get(col).copied().flatten() else {
        return Ok(None);
    };
    let Some(raw) = cells.get(usize::from(FIRST_CELL + field)).and_then(bytes) else {
        return Ok(None);
    };
    match cells::cell(raw).map_err(|why| damaged(form.name, format!("{why:?}")))? {
        widget_data::model::Cell::Int(slot) => Ok(u64::try_from(slot).ok()),
        _ => Ok(None),
    }
}

fn feed_entry_fast(
    form: &LogForm,
    source: usize,
    row: &recording::LogRow,
    cells: &[Cell<'static>],
    filter: Option<&dataset::log::Filter>,
) -> Result<Option<Seen>, Refusal> {
    if let Some(filter) = filter {
        let idx = index_of(cells.get(usize::from(INDEX)).and_then(bytes).ok_or_else(|| damaged(form.name, "an occurrence with no index"))?)
            .map_err(|why| damaged(form.name, format!("{why:?}")))?;
        if !filter.matches_pairs(&idx) {
            return Ok(None);
        }
    }
    let Some(kind_field) = form.fields.get(column::KIND).copied().flatten() else {
        return Ok(None);
    };
    let kind_raw = cells.get(usize::from(FIRST_CELL + kind_field)).and_then(bytes).ok_or_else(|| damaged(form.name, "a cell with no bytes"))?;
    let kind_cell = cells::cell(kind_raw).map_err(|why| damaged(form.name, format!("{why:?}")))?;
    let Some(kind_str) = (match &kind_cell {
        widget_data::model::Cell::Text(text) => text.text().map(widget_data::Text::as_str),
        _ => None,
    }) else {
        return Ok(None);
    };
    let Some(kind) = kind_of(kind_str) else {
        return Ok(None);
    };
    let name_key = form.name_key(cells, FIRST_CELL)?;
    let hour = name_key
        .as_ref()
        .and_then(|nk| feed::date_of(&form.facts, nk))
        .unwrap_or(row.born);
    let actor = cell_slot(form, cells, column::ACTOR)?;
    let target = cell_slot(form, cells, column::TARGET)?;
    let event = name_key.as_ref().and_then(feed::news_dispatch_token).map(Arc::from);
    let certain = matches!(&kind_cell, widget_data::model::Cell::Text(TextValue::Known(_)));
    Ok(Some(Seen::new(source, kind, hour, (actor, target), event, certain)))
}

fn coalesced_pieces(births: &[(Stretch, Range<u64>)], wanted: &BTreeMap<usize, u64>) -> Vec<Piece> {
    const GAP: usize = 64;
    let mut ranges: Vec<(u64, u64)> = Vec::new();
    for &source in wanted.keys() {
        let s = source as u64;
        if let Some(last) = ranges.last_mut()
            && s <= last.1 + GAP as u64
        {
            last.1 = s + 1;
        } else {
            ranges.push((s, s + 1));
        }
    }
    let mut out = Vec::new();
    for (lo, hi) in ranges {
        out.extend(pieces(births, lo, hi));
    }
    out
}

fn feed_cache_key(
    reader: &Reader,
    line: &Line,
    form: &LogForm,
    hour: i32,
    births: &[(Stretch, Range<u64>)],
    filter: Option<&dataset::log::Filter>,
) -> Vec<u8> {
    let rev = crate::local_cache::reader_identity(reader);
    let mut key = Vec::with_capacity(96 + line.stretches.len() * 12 + births.len() * 28 + form.name.len());
    key.extend_from_slice(&LIST_VERSION.to_le_bytes());
    key.extend_from_slice(&form.descriptor.version.to_le_bytes());
    let derived = reader.overlay_files().iter().map(|held| held.recording_file());
    for made in derived.filter(|file| file.root().forms.iter().any(|held| held.name.starts_with(form.name))).map(|file| file.revision()) {
        key.extend_from_slice(&made.number.to_le_bytes());
        key.extend_from_slice(&made.length.to_le_bytes());
        key.extend_from_slice(&made.root);
    }
    key.extend_from_slice(&rev.number.to_le_bytes());
    key.extend_from_slice(&rev.length.to_le_bytes());
    key.extend_from_slice(&rev.root);
    key.extend_from_slice(&line.id.0.to_le_bytes());
    key.extend_from_slice(&(line.stretches.len() as u32).to_le_bytes());
    for stretch in line.stretches.iter() {
        key.extend_from_slice(&stretch.run.0.to_le_bytes());
        key.extend_from_slice(&stretch.first.to_le_bytes());
        key.extend_from_slice(&stretch.last.to_le_bytes());
    }
    key.extend_from_slice(&(form.name.len() as u32).to_le_bytes());
    key.extend_from_slice(form.name.as_bytes());
    key.extend_from_slice(&form.index.0.to_le_bytes());
    key.extend_from_slice(&hour.to_le_bytes());
    key.extend_from_slice(&(births.len() as u32).to_le_bytes());
    for (stretch, range) in births {
        key.extend_from_slice(&stretch.run.0.to_le_bytes());
        key.extend_from_slice(&stretch.first.to_le_bytes());
        key.extend_from_slice(&stretch.last.to_le_bytes());
        key.extend_from_slice(&range.start.to_le_bytes());
        key.extend_from_slice(&range.end.to_le_bytes());
    }
    match filter {
        None => key.push(0),
        Some(filter) => {
            key.push(1);
            key.push(filter.column);
            key.extend_from_slice(&(filter.values().len() as u32).to_le_bytes());
            for &value in filter.values() {
                key.extend_from_slice(&value.to_le_bytes());
            }
        }
    }
    key
}

fn encode_seen(seen: &[Seen]) -> Option<Vec<u8>> {
    let mut kinds: Vec<&str> = Vec::new();
    let mut kind_ids: HashMap<&str, u8> = HashMap::new();
    let mut events: Vec<&str> = Vec::new();
    let mut event_ids: HashMap<&str, u32> = HashMap::new();
    for held in seen {
        let (_, kind, ..) = held.entry.parts();
        if !kind_ids.contains_key(kind) {
            let id = u8::try_from(kinds.len()).ok()?;
            kinds.push(kind);
            kind_ids.insert(kind, id);
        }
        if let Some(event) = held.event.as_deref()
            && !event_ids.contains_key(event)
        {
            let id = u32::try_from(events.len()).ok()?;
            events.push(event);
            event_ids.insert(event, id);
        }
    }
    let mut out = Vec::with_capacity(64 + seen.len() * 24);
    out.push(u8::try_from(kinds.len()).ok()?);
    for kind in &kinds {
        out.extend_from_slice(&u32::try_from(kind.len()).ok()?.to_le_bytes());
        out.extend_from_slice(kind.as_bytes());
    }
    out.extend_from_slice(&u32::try_from(events.len()).ok()?.to_le_bytes());
    for event in &events {
        out.extend_from_slice(&u32::try_from(event.len()).ok()?.to_le_bytes());
        out.extend_from_slice(event.as_bytes());
    }
    out.extend_from_slice(&u32::try_from(seen.len()).ok()?.to_le_bytes());
    for held in seen {
        let (source, kind, hour, actor, target, _) = held.entry.parts();
        out.extend_from_slice(&u32::try_from(source).ok()?.to_le_bytes());
        out.push(kind_ids[kind]);
        out.extend_from_slice(&hour.to_le_bytes());
        let mut flags = 0u8;
        if actor.is_some() {
            flags |= 1;
        }
        if target.is_some() {
            flags |= 2;
        }
        if held.event.is_some() {
            flags |= 4;
        }
        out.push(flags);
        if let Some(actor) = actor {
            out.extend_from_slice(&actor.to_le_bytes());
        }
        if let Some(target) = target {
            out.extend_from_slice(&target.to_le_bytes());
        }
        if let Some(event) = held.event.as_deref() {
            out.extend_from_slice(&event_ids[event].to_le_bytes());
        }
    }
    Some(out)
}

fn decode_seen(bytes: &[u8]) -> Option<Vec<Seen>> {
    let mut pos = 0usize;
    let take = |pos: &mut usize, len: usize| -> Option<&[u8]> {
        let end = pos.checked_add(len)?;
        let slice = bytes.get(*pos..end)?;
        *pos = end;
        Some(slice)
    };
    let take_u32 = |pos: &mut usize| -> Option<u32> {
        Some(u32::from_le_bytes(take(pos, 4)?.try_into().ok()?))
    };
    let kind_count = usize::from(take(&mut pos, 1)?[0]);
    let mut kinds: Vec<&'static str> = Vec::with_capacity(kind_count);
    for _ in 0..kind_count {
        let len = usize::try_from(take_u32(&mut pos)?).ok()?;
        let text = std::str::from_utf8(take(&mut pos, len)?).ok()?;
        kinds.push(kind_of(text)?);
    }
    let event_count = usize::try_from(take_u32(&mut pos)?).ok()?;
    let mut events: Vec<Arc<str>> = Vec::with_capacity(event_count.min(bytes.len() / 4));
    for _ in 0..event_count {
        let len = usize::try_from(take_u32(&mut pos)?).ok()?;
        let text = std::str::from_utf8(take(&mut pos, len)?).ok()?;
        events.push(Arc::from(text));
    }
    let count = usize::try_from(take_u32(&mut pos)?).ok()?;
    let mut seen = Vec::with_capacity(count.min((bytes.len().saturating_sub(pos)) / 10));
    for _ in 0..count {
        let source = usize::try_from(take_u32(&mut pos)?).ok()?;
        let kind = *kinds.get(usize::from(take(&mut pos, 1)?[0]))?;
        let hour = i32::from_le_bytes(take(&mut pos, 4)?.try_into().ok()?);
        let flags = take(&mut pos, 1)?[0];
        let actor = if flags & 1 != 0 {
            Some(u64::from_le_bytes(take(&mut pos, 8)?.try_into().ok()?))
        } else {
            None
        };
        let target = if flags & 2 != 0 {
            Some(u64::from_le_bytes(take(&mut pos, 8)?.try_into().ok()?))
        } else {
            None
        };
        let event = if flags & 4 != 0 {
            let id = usize::try_from(take_u32(&mut pos)?).ok()?;
            Some(Arc::clone(events.get(id)?))
        } else {
            None
        };
        seen.push(Seen::new(source, kind, hour, (actor, target), event, true));
    }
    (pos == bytes.len()).then_some(seen)
}

pub fn feed_page(
    reader: &Reader,
    line: &Line,
    generation: &Generation,
    form: &LogForm,
    hour: i32,
    request: (&Ask, &[&str]),
    prev: Option<&LogCursor>,
) -> Result<LogCursor, Refusal> {
    feed_page_cached(reader, line, generation, form, hour, request, prev, None)
}

#[expect(clippy::too_many_arguments, reason = "cached feed paging adds optional disk cache directory to feed_page")]
pub fn feed_page_cached(
    reader: &Reader,
    line: &Line,
    generation: &Generation,
    form: &LogForm,
    hour: i32,
    request: (&Ask, &[&str]),
    prev: Option<&LogCursor>,
    cache_dir: Option<&dyn Fn() -> Option<std::path::PathBuf>>,
) -> Result<LogCursor, Refusal> {
    let gen_start = generation.load();
    let (ask, enabled) = request;
    let read = Read { reader, line, generation, form, hour };
    let head = read.start_hour();
    let (births, gaps) = {
        let mut batch = reader.batch(generation);
        batch.follow(recording::Follow::Own);
        let carried = batch.carried(&at_of(reader, line, hour), form.index);
        let standing = batch.standings(line, TableId::Form(form.index), head..=hour);
        let mut answers = batch.run(None);
        let recording::Carried::Log { rows } = answers.take(carried)?.body else { return Err(damaged(form.name, "a feed read back as a table")) };
        let gaps = dark_runs(form.name, &answers.take(standing)?, &reader.loads(line))?;
        (rows, gaps)
    };
    let mut page_reusable = false;
    let same_country = true;
    let prev_match = prev.filter(|c| c.page.ask.filter == ask.filter && c.page.ask.sift == ask.sift && c.feed.is_some());
    let mut next_high: Option<(i32, Vec<(Stretch, Range<u64>)>, Arc<Vec<FeedEntry>>)> = prev_match.and_then(|c| c.feed_high.clone());
    let index = if let Some(cursor) = prev_match
        && let Some(prior) = cursor.feed.as_ref()
    {
        if cursor.hour == hour {
            if same_country {
                page_reusable = true;
            }
            Arc::clone(prior)
        } else if let Some((hi_hour, ref hi_births, ref hi_entries)) = next_high
            && hour <= hi_hour
            && births_extend(&births, hi_births).is_some()
            && let Some(amended) = read.amended_rows(hour + 1..=hi_hour)?
        {
            let limit_source: usize = births.iter().map(|(_, r)| (r.end - r.start) as usize).sum();
            let cut = hi_entries.partition_point(|e| e.source() < limit_source);
            if amended.is_empty() {
                Arc::new(FeedIndex::from_prefix(Arc::clone(hi_entries), cut, enabled))
            } else {
                let mut entries = hi_entries[..cut].to_vec();
                read.patch_entries(&births, ask, &amended, &mut entries)?;
                Arc::new(FeedIndex::new(entries, enabled))
            }
        } else if cursor.hour < hour {
            match (births_extend(&cursor.births, &births), read.amended_rows(cursor.hour + 1..=hour)?) {
                (Some(added), Some(amended)) => {
                    if added.is_empty() && amended.is_empty() {
                        if same_country {
                            page_reusable = true;
                        }
                        Arc::clone(prior)
                    } else {
                        let fresh = read.scan_entries_for_ask(added, ask)?;
                        if fresh.is_empty() && amended.is_empty() {
                            if same_country {
                                page_reusable = true;
                            }
                            Arc::clone(prior)
                        } else {
                            let mut entries = prior.entries_slice().to_vec();
                            entries.extend(fresh);
                            if !amended.is_empty() {
                                read.patch_entries(&births, ask, &amended, &mut entries)?;
                            }
                            let built = Arc::new(FeedIndex::new(entries, enabled));
                            if same_country && cursor.page.ask == *ask {
                                let new_page = built.page(ask.offset, ask.limit);
                                let old_page = prior.page(ask.offset, ask.limit);
                                if new_page == old_page {
                                    let amended_sources: Vec<usize> = amended
                                        .iter()
                                        .filter_map(|&(run, row)| find_source_pos(&births, run, row).map(|s| s as usize))
                                        .collect();
                                    if !new_page.iter().any(|&(_, s)| amended_sources.contains(&s)) {
                                        page_reusable = true;
                                    }
                                }
                            }
                            built
                        }
                    }
                }
                _ => {
                    let fresh = read.scan_entries_for_ask(pieces(&births, 0, u64::MAX), ask)?;
                    Arc::new(FeedIndex::new(fresh, enabled))
                }
            }
        } else {
            match (births_extend(&births, &cursor.births), read.amended_rows(hour + 1..=cursor.hour)?) {
                (Some(_), Some(amended)) => {
                    let limit_source: usize = births.iter().map(|(_, r)| (r.end - r.start) as usize).sum();
                    let prior_slice = prior.entries_slice();
                    let cut = prior_slice.partition_point(|e| e.source() < limit_source);
                    if amended.is_empty()
                        && let Some(prior_arc) = prior.entries_arc()
                    {
                        Arc::new(FeedIndex::from_prefix(prior_arc, cut, enabled))
                    } else {
                        let mut entries = prior_slice[..cut].to_vec();
                        if !amended.is_empty() {
                            read.patch_entries(&births, ask, &amended, &mut entries)?;
                        }
                        Arc::new(FeedIndex::new(entries, enabled))
                    }
                }
                _ => {
                    let fresh = read.scan_entries_for_ask(pieces(&births, 0, u64::MAX), ask)?;
                    Arc::new(FeedIndex::new(fresh, enabled))
                }
            }
        }
    } else {
        let all = pieces(&births, 0, u64::MAX);
        let kept = ask.sift.is_plain() && births.iter().any(|(_, range)| !range.is_empty());
        let entries = match cache_dir.filter(|_| kept).and_then(|dir| dir()) {
            None => read.scan_entries_for_ask(all, ask)?,
            Some(dir) => {
                let key = feed_cache_key(reader, line, form, hour, &births, ask.filter.as_ref());
                let seen = match crate::local_cache::read_verified_blob(&dir, "feed", &key).and_then(|raw| decode_seen(&raw)) {
                    Some(seen) => seen,
                    None => {
                        let seen = read.seen(all, ask.filter.as_ref())?;
                        if seen.iter().all(|seen| seen.certain)
                            && cache_dir.and_then(|now| now()).is_some_and(|now| now == dir)
                            && let Some(encoded) = encode_seen(&seen)
                        {
                            crate::local_cache::write_verified_blob(&dir, "feed", &key, &encoded);
                        }
                        seen
                    }
                };
                read.shown(seen)
            }
        };
        Arc::new(FeedIndex::new(entries, enabled))
    };
    if next_high.as_ref().is_none_or(|(hi_hour, ..)| hour >= *hi_hour) {
        let entries_arc = index.entries_arc().unwrap_or_else(|| Arc::new(index.entries_slice().to_vec()));
        next_high = Some((hour, births.clone(), entries_arc));
    }
    let total = index.total();
    let rows = if page_reusable && let Some(cursor) = prev_match && cursor.page.ask == *ask {
        cursor.page.rows.clone()
    } else {
        let mut wanted: BTreeMap<usize, u64> = BTreeMap::new();
        for (position, source) in index.page(ask.offset, ask.limit) {
            wanted.entry(source).or_insert(position);
        }
        let mut raw_full: Vec<(u64, RunId, recording::LogRow, Vec<Cell<'static>>)> = Vec::new();
        if !wanted.is_empty() {
            let scan_pieces = coalesced_pieces(&births, &wanted);
            read.scan(scan_pieces, |source, run, row, cells| {
                if let Some(&position) = wanted.get(&source) {
                    raw_full.push((position, run, *row, cells.to_vec()));
                }
                Ok(())
            })?;
        }
        if generation.load() != gen_start {
            return Err(Refusal::Cancelled);
        }
        if raw_full.len() > 4 {
            raw_full.sort_unstable_by_key(|(_, _, row, _)| row.born);
        }
        let mut found: Vec<(u64, RunId, u64, Occurrence)> = if raw_full.len() > 4 {
            let chunk_size = raw_full.len().div_ceil(8).max(2);
            let mut chunks = Vec::with_capacity(raw_full.len().div_ceil(chunk_size));
            let mut rest = raw_full;
            while !rest.is_empty() {
                let take = rest.len().min(chunk_size);
                let tail = rest.split_off(take);
                chunks.push(rest);
                rest = tail;
            }
            let parts = reader.spread(chunks, |chunk| {
                chunk
                    .into_iter()
                    .map(|(position, run, row, cells)| {
                        if generation.load() != gen_start {
                            return Err(Refusal::Cancelled);
                        }
                        form.occurrence(&row, &cells, hour, true).map(|occ| (position, run, row.row, occ))
                    })
                    .collect::<Result<Vec<_>, _>>()
            });
            let mut out = Vec::new();
            for part in parts {
                out.extend(part?);
            }
            out
        } else {
            raw_full
                .into_iter()
                .map(|(position, run, row, cells)| {
                    if generation.load() != gen_start {
                        return Err(Refusal::Cancelled);
                    }
                    form.occurrence(&row, &cells, hour, true).map(|occ| (position, run, row.row, occ))
                })
                .collect::<Result<Vec<_>, _>>()?
        };
        if !found.is_empty() {
            children(reader, line, generation, form, hour, &mut found)?;
        }
        found.sort_by_key(|(position, ..)| *position);
        found.into_iter().rev().map(|(position, _, _, occurrence)| Row { position, occurrence }).collect()
    };
    let from = rows.last().filter(|row| row.position > 0).map_or(head, |row| row.occurrence.born);
    let through = rows.first().filter(|_| ask.offset > 0).map_or(hour, |row| row.occurrence.born);
    let shown: Vec<_> = gaps.iter().filter(|run| run.last >= from && run.first <= through).cloned().collect();
    let light = shown.last().filter(|run| run.last == hour).map(|run| run.dark.clone());
    let page = Page { hour, ask: ask.clone(), total, bounded: !gaps.is_empty(), rows, gaps: shown, light, cost: Cost::default() };
    Ok(LogCursor {
        hour,
        births,
        page,
        found: Vec::new(),
        gaps,
        total,
        head,
        tally: None,
        feed: Some(index),
        feed_high: next_high,
        sifted: None,
    })
}
