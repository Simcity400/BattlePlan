use super::*;
use native_politics::feed_view::{FeedEntry, FeedIndex};

pub(super) struct Read<'a> {
    pub(super) reader: &'a Reader,
    pub(super) line: &'a Line,
    pub(super) generation: &'a Generation,
    pub(super) form: &'a LogForm,
    pub(super) hour: i32,
}

impl Read<'_> {
    pub(super) fn scan(&self, pieces: Vec<Piece>, mut visit: impl FnMut(usize, RunId, &recording::LogRow, &[Cell<'static>]) -> Result<(), Refusal>) -> Result<(), Refusal> {
        let at = at_of(self.reader, self.line, self.hour);
        let table = TableId::Form(self.form.index);
        for piece in pieces {
            let stretch = self.line.stretches.iter().position(|s| *s == piece.stretch).ok_or_else(|| damaged(self.form.name, "a feed stretch is not on the line"))?;
            let mut start = piece.rows.start;
            while start < piece.rows.end {
                let end = (start + SCANNED).min(piece.rows.end);
                let mut batch = self.reader.batch(self.generation);
                let slot = batch.line_log(&at, table, stretch, start..end);
                let held = batch.run(None).take(slot)?;
                if held.rows.len() as u64 != end - start {
                    return Err(damaged(self.form.name, "the feed index is shorter than its recorded span"));
                }
                for i in 0..held.rows.len() {
                    let (row, cells) = held.row(i).ok_or_else(|| damaged(self.form.name, "a feed row with no cells"))?;
                    let source = (piece.position + start - piece.rows.start) as usize + i;
                    visit(source, piece.stretch.run, row, cells)?;
                }
                start = end;
            }
        }
        Ok(())
    }

    pub(super) fn amended(&self, since: i32) -> Result<bool, Refusal> {
        Ok(self.amended_rows(since + 1..=self.hour)?.is_none_or(|rows| !rows.is_empty()))
    }

    fn amended_rows(&self, range: std::ops::RangeInclusive<i32>) -> Result<Option<Vec<(RunId, u64)>>, Refusal> {
        if range.start() > range.end() {
            return Ok(Some(Vec::new()));
        }
        let Some(exact) = self.reader.log_amended_rows(self.line, TableId::Form(self.form.index), range.clone()) else {
            return Ok(None);
        };
        if let Some(amended) = self.form.amended {
            let table = TableId::Form(amended);
            if self.line.stretches.iter().any(|s| self.reader.run_holds(s.run, table)) {
                let mut batch = self.reader.batch(self.generation);
                let slot = batch.born(self.line, table, range);
                let births = batch.run(None).take(slot)?;
                if births.stretches.iter().any(|(_, rows)| !rows.is_empty()) {
                    return Ok(None);
                }
            }
        }
        let mut unique: Vec<(RunId, u64)> = Vec::new();
        for (run, row, _) in exact {
            if !unique.contains(&(run, row)) {
                unique.push((run, row));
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

pub fn feed_page(reader: &Reader, line: &Line, generation: &Generation, form: &LogForm, hour: i32, request: (&Ask, &[&str]), prev: Option<&LogCursor>) -> Result<LogCursor, Refusal> {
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
    let mut page_reusable = false;
    let prev_match = prev.filter(|c| c.page.ask.filter == ask.filter && c.page.ask.sift == ask.sift && c.feed.is_some());
    let index = if let Some(cursor) = prev_match
        && let Some(prior) = cursor.feed.as_ref()
    {
        if cursor.hour == hour {
            page_reusable = true;
            Arc::clone(prior)
        } else if cursor.hour < hour {
            match (births_extend(&cursor.births, &births), read.amended_rows(cursor.hour + 1..=hour)?) {
                (Some(added), Some(amended)) => {
                    if added.is_empty() && amended.is_empty() {
                        page_reusable = true;
                        Arc::clone(prior)
                    } else {
                        let mut fresh = Vec::new();
                        if !added.is_empty() {
                            read.scan(added, |source, _, row, cells| {
                                if !form.hidden(cells)? {
                                    let o = form.occurrence(row, cells, hour, false)?;
                                    if o.matches(ask.filter.as_ref()) && form.admits(&ask.sift, row, cells, hour, &o)? && let Some(entry) = FeedEntry::of(source, &o) {
                                        fresh.push(entry);
                                    }
                                }
                                Ok(())
                            })?;
                        }
                        if fresh.is_empty() && amended.is_empty() {
                            page_reusable = true;
                            Arc::clone(prior)
                        } else {
                            let mut entries = prior.entries.clone();
                            entries.extend(fresh);
                            if !amended.is_empty() {
                                read.patch_entries(&births, ask, &amended, &mut entries)?;
                            }
                            let built = Arc::new(FeedIndex::new(entries, enabled));
                            if cursor.page.ask == *ask {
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
                (None, _) => {
                    let mut fresh = Vec::new();
                    read.scan(pieces(&births, 0, u64::MAX), |source, _, row, cells| {
                        if !form.hidden(cells)? {
                            let o = form.occurrence(row, cells, hour, false)?;
                            if o.matches(ask.filter.as_ref()) && form.admits(&ask.sift, row, cells, hour, &o)? && let Some(entry) = FeedEntry::of(source, &o) {
                                fresh.push(entry);
                            }
                        }
                        Ok(())
                    })?;
                    Arc::new(FeedIndex::new(fresh, enabled))
                }
                (_, None) => {
                    let mut fresh = Vec::new();
                    read.scan(pieces(&births, 0, u64::MAX), |source, _, row, cells| {
                        if !form.hidden(cells)? {
                            let o = form.occurrence(row, cells, hour, false)?;
                            if o.matches(ask.filter.as_ref()) && form.admits(&ask.sift, row, cells, hour, &o)? && let Some(entry) = FeedEntry::of(source, &o) {
                                fresh.push(entry);
                            }
                        }
                        Ok(())
                    })?;
                    Arc::new(FeedIndex::new(fresh, enabled))
                }
            }
        } else {
            match (births_extend(&births, &cursor.births), read.amended_rows(hour + 1..=cursor.hour)?) {
                (Some(_), Some(amended)) => {
                    let limit_source: usize = births.iter().map(|(_, r)| (r.end - r.start) as usize).sum();
                    let cut = prior.entries.partition_point(|e| e.source() < limit_source);
                    let mut entries = prior.entries[..cut].to_vec();
                    if !amended.is_empty() {
                        read.patch_entries(&births, ask, &amended, &mut entries)?;
                    }
                    Arc::new(FeedIndex::new(entries, enabled))
                }
                _ => {
                    let mut fresh = Vec::new();
                    read.scan(pieces(&births, 0, u64::MAX), |source, _, row, cells| {
                        if !form.hidden(cells)? {
                            let o = form.occurrence(row, cells, hour, false)?;
                            if o.matches(ask.filter.as_ref()) && form.admits(&ask.sift, row, cells, hour, &o)? && let Some(entry) = FeedEntry::of(source, &o) {
                                fresh.push(entry);
                            }
                        }
                        Ok(())
                    })?;
                    Arc::new(FeedIndex::new(fresh, enabled))
                }
            }
        }
    } else {
        let mut fresh = Vec::new();
        read.scan(pieces(&births, 0, u64::MAX), |source, _, row, cells| {
            if !form.hidden(cells)? {
                let o = form.occurrence(row, cells, hour, false)?;
                if o.matches(ask.filter.as_ref()) && form.admits(&ask.sift, row, cells, hour, &o)? && let Some(entry) = FeedEntry::of(source, &o) {
                    fresh.push(entry);
                }
            }
            Ok(())
        })?;
        Arc::new(FeedIndex::new(fresh, enabled))
    };
    let total = index.total();
    let rows = if page_reusable && let Some(cursor) = prev_match && cursor.page.ask == *ask {
        cursor.page.rows.clone()
    } else {
        let wanted: BTreeMap<_, _> = index.page(ask.offset, ask.limit).into_iter().map(|(position, source)| (source, position)).collect();
        let mut found = Vec::with_capacity(wanted.len());
        if let (Some((&first, _)), Some((&last, _))) = (wanted.first_key_value(), wanted.last_key_value()) {
            read.scan(pieces(&births, first as u64, last as u64 + 1), |source, run, row, cells| {
                if let Some(&position) = wanted.get(&source) {
                    found.push((position, run, row.row, form.occurrence(row, cells, hour, true)?));
                }
                Ok(())
            })?;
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
    Ok(LogCursor { hour, births, page, found: Vec::new(), gaps, total, head, tally: None, feed: Some(index), sifted: None })
}
