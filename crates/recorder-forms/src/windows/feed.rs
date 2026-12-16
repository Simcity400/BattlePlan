use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

use super::*;
use native_politics::feed::{self, column};
use native_politics::feed_view::{FeedEntry, FeedIndex, NEWS_KIND, kind_of};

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

    fn scan_entries_for_ask(&self, pieces: Vec<Piece>, ask: &Ask) -> Result<Vec<FeedEntry>, Refusal> {
        if pieces.is_empty() {
            return Ok(Vec::new());
        }
        if ask.sift.is_plain() {
            return self.scan_entries(pieces, ask.filter.as_ref());
        }
        let mut fresh = Vec::new();
        self.scan(pieces, |source, _, row, cells| {
            if !self.form.hidden(cells)? {
                let o = self.form.occurrence(row, cells, self.hour, false)?;
                if o.matches(ask.filter.as_ref()) && self.form.admits(&ask.sift, row, cells, self.hour, &o)? && let Some(entry) = FeedEntry::of(source, &o) {
                    fresh.push(entry);
                }
            }
            Ok(())
        })?;
        Ok(fresh)
    }

    fn scan_entries(&self, pieces: Vec<Piece>, filter: Option<&dataset::log::Filter>) -> Result<Vec<FeedEntry>, Refusal> {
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
        let parse_chunk = |(base, held): (usize, LogAt)| -> Result<Vec<FeedEntry>, Refusal> {
            let mut local = Vec::with_capacity(held.rows.len());
            for i in 0..held.rows.len() {
                let (row, cells) = held.row(i).ok_or_else(|| damaged(self.form.name, "a feed row with no cells"))?;
                if let Some(entry) = feed_entry_fast(self.form, base + i, row, cells, filter)? {
                    local.push(entry);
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
                let births = {
                    let mut batch = self.reader.batch(self.generation);
                    let slot = batch.born(self.line, table, range);
                    batch.run(None).take(slot)?
                };
                let non_empty: Vec<_> = births.stretches.into_iter().filter(|(_, rows)| rows.start < rows.end).collect();
                if !non_empty.is_empty() {
                    let mut batch = self.reader.batch(self.generation);
                    let mut slots = Vec::new();
                    for (stretch, rows) in non_empty {
                        let at_hour = at_of(self.reader, self.line, seen_through(self.line, stretch.run, self.hour));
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
                Some((row, cells)) if ask.sift.is_plain() => feed_entry_fast(self.form, source, row, cells, ask.filter.as_ref())?,
                Some((row, cells)) if !self.form.hidden(cells)? => {
                    let o = self.form.occurrence(row, cells, self.hour, false)?;
                    if o.matches(ask.filter.as_ref()) && self.form.admits(&ask.sift, row, cells, self.hour, &o)? { FeedEntry::of(source, &o) } else { None }
                }
                _ => None,
            };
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
) -> Result<Option<FeedEntry>, Refusal> {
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
    if let Some(ref nk) = name_key
        && !form.facts.show_hidden
        && feed::hidden(&form.facts, nk)
    {
        return Ok(None);
    }
    let hour = name_key
        .as_ref()
        .and_then(|nk| feed::date_of(&form.facts, nk))
        .unwrap_or(row.born);
    let actor = cell_slot(form, cells, column::ACTOR)?;
    let target = cell_slot(form, cells, column::TARGET)?;
    let dispatch = if kind == NEWS_KIND {
        name_key.as_ref().and_then(feed::news_dispatch_token).map(Arc::from)
    } else {
        None
    };
    Ok(Some(FeedEntry::from_parts(source, kind, hour, actor, target, dispatch)))
}

fn coalesced_pieces(births: &[(Stretch, Range<u64>)], wanted: &BTreeMap<usize, (u64, bool)>) -> Vec<Piece> {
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

pub fn feed_page(
    reader: &Reader,
    line: &Line,
    generation: &Generation,
    form: &LogForm,
    hour: i32,
    request: (&Ask, &[&str]),
    prev: Option<&LogCursor>,
) -> Result<LogCursor, Refusal> {
    let prof_t0 = std::env::var_os("BATTLEPLAN_PROFILE_LIVE").map(|_| std::time::Instant::now());
    let gen_start = generation.load();
    let (ask, enabled) = request;
    let read = Read { reader, line, generation, form, hour };
    let head = line.stretches.first().map_or(hour, |s| s.first);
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
    let prof_after_births = prof_t0.map(|_| std::time::Instant::now());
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
        let fresh = read.scan_entries_for_ask(pieces(&births, 0, u64::MAX), ask)?;
        Arc::new(FeedIndex::new(fresh, enabled))
    };
    if next_high.as_ref().is_none_or(|(hi_hour, ..)| hour >= *hi_hour) {
        let entries_arc = index.entries_arc().unwrap_or_else(|| Arc::new(index.entries_slice().to_vec()));
        next_high = Some((hour, births.clone(), entries_arc));
    }
    let prof_after_index = prof_t0.map(|_| std::time::Instant::now());
    let total = index.total();
    let rows = if page_reusable && let Some(cursor) = prev_match && cursor.page.ask == *ask {
        cursor.page.rows.clone()
    } else {
        let is_recipient = |_event_hour: i32, _slot: u64| -> bool { true };
        let mut wanted: BTreeMap<usize, (u64, bool)> = BTreeMap::new();
        for (position, source, full) in index.page_plan(ask.offset, ask.limit, is_recipient) {
            wanted
                .entry(source)
                .and_modify(|e| e.1 |= full)
                .or_insert((position, full));
        }
        let mut raw_full: Vec<(u64, RunId, recording::LogRow, Vec<Cell<'static>>)> = Vec::new();
        let mut raw_shallow: Vec<(u64, RunId, recording::LogRow, Vec<Cell<'static>>)> = Vec::new();
        if !wanted.is_empty() {
            let scan_pieces = coalesced_pieces(&births, &wanted);
            read.scan(scan_pieces, |source, run, row, cells| {
                if let Some(&(position, full)) = wanted.get(&source) {
                    if full {
                        raw_full.push((position, run, *row, cells.to_vec()));
                    } else {
                        raw_shallow.push((position, run, *row, cells.to_vec()));
                    }
                }
                Ok(())
            })?;
        }
        if generation.load() != gen_start {
            return Err(Refusal::Cancelled);
        }
        let shallow_found: Vec<(u64, RunId, u64, Occurrence)> = if raw_shallow.len() > 64 {
            let chunk_size = raw_shallow.len().div_ceil(8).max(32);
            let mut chunks = Vec::with_capacity(raw_shallow.len().div_ceil(chunk_size));
            let mut rest = raw_shallow;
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
                        form.occurrence(&row, &cells, hour, false).map(|occ| (position, run, row.row, occ))
                    })
                    .collect::<Result<Vec<_>, _>>()
            });
            let mut out = Vec::new();
            for part in parts {
                out.extend(part?);
            }
            out
        } else {
            raw_shallow
                .into_iter()
                .map(|(position, run, row, cells)| {
                    if generation.load() != gen_start {
                        return Err(Refusal::Cancelled);
                    }
                    form.occurrence(&row, &cells, hour, false).map(|occ| (position, run, row.row, occ))
                })
                .collect::<Result<Vec<_>, _>>()?
        };
        if generation.load() != gen_start {
            return Err(Refusal::Cancelled);
        }
        if raw_full.len() > 4 {
            raw_full.sort_unstable_by_key(|(_, _, row, _)| row.born);
        }
        let mut full_found: Vec<(u64, RunId, u64, Occurrence)> = if raw_full.len() > 4 {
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
        if !full_found.is_empty() {
            children(reader, line, generation, form, hour, &mut full_found)?;
        }
        let mut found = full_found;
        found.extend(shallow_found);
        found.sort_by_key(|(position, ..)| *position);
        found.into_iter().rev().map(|(position, _, _, occurrence)| Row { position, occurrence }).collect()
    };
    if let (Some(t0), Some(tb), Some(ti)) = (prof_t0, prof_after_births, prof_after_index) {
        let tot = t0.elapsed().as_secs_f64() * 1000.0;
        if tot >= 5.0 {
            eprintln!(
                "[PROF feed] {:.1}ms (births={:.1} idx={:.1} page={:.1}) h={} prev={:?} total={} rows={}",
                tot,
                tb.duration_since(t0).as_secs_f64() * 1000.0,
                ti.duration_since(tb).as_secs_f64() * 1000.0,
                ti.elapsed().as_secs_f64() * 1000.0,
                hour,
                prev.map(|c| c.hour),
                total,
                rows.len(),
            );
        }
    }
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
