use super::*;
use native_politics::feed_view::{FeedEntry, FeedIndex};

struct Read<'a> {
    reader: &'a Reader,
    line: &'a Line,
    generation: &'a Generation,
    form: &'a LogForm,
    hour: i32,
}

impl Read<'_> {
    fn scan(&self, pieces: Vec<Piece>, mut visit: impl FnMut(usize, RunId, &recording::LogRow, &[Cell<'static>]) -> Result<(), Refusal>) -> Result<(), Refusal> {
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

    fn amended(&self, since: i32) -> Result<bool, Refusal> {
        if since == self.hour {
            return Ok(false);
        }
        let range = since + 1..=self.hour;
        if self.reader.log_amended(self.line, TableId::Form(self.form.index), range.clone()) {
            return Ok(true);
        }
        let Some(amended) = self.form.amended else { return Ok(false) };
        let table = TableId::Form(amended);
        if !self.line.stretches.iter().any(|s| self.reader.run_holds(s.run, table)) {
            return Ok(false);
        }
        let mut batch = self.reader.batch(self.generation);
        let slot = batch.born(self.line, table, range);
        let births = batch.run(None).take(slot)?;
        Ok(births.stretches.iter().any(|(_, rows)| !rows.is_empty()))
    }
}

// Offsets refer to visible moments. The compact index survives scrolling and
// forward playback, while only the requested page resolves scripted children.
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
    let prev = prev.filter(|c| c.hour <= hour && c.page.ask.filter == ask.filter && c.feed.is_some());
    let reusable = match prev {
        Some(cursor) if !read.amended(cursor.hour)? => births_extend(&cursor.births, &births).map(|pieces| (cursor, pieces)),
        _ => None,
    };
    let (prior, added) = match reusable {
        Some((cursor, pieces)) => (cursor.feed.as_ref(), pieces),
        None => (None, pieces(&births, 0, u64::MAX)),
    };
    let index = if let Some(index) = prior && added.is_empty() {
        Arc::clone(index)
    } else {
        let mut fresh = Vec::new();
        read.scan(added, |source, _, row, cells| {
            if !form.hidden(cells)? {
                let o = form.occurrence(row, cells, hour, false)?;
                if o.matches(ask.filter.as_ref()) && let Some(entry) = FeedEntry::of(source, &o) {
                    fresh.push(entry);
                }
            }
            Ok(())
        })?;
        match prior {
            Some(index) if fresh.is_empty() => Arc::clone(index),
            Some(index) => {
                let mut entries = index.entries.clone();
                entries.extend(fresh);
                Arc::new(FeedIndex::new(entries, enabled))
            }
            None => Arc::new(FeedIndex::new(fresh, enabled)),
        }
    };
    let total = index.total();
    let rows = if let Some(cursor) = prev && cursor.page.ask == *ask && prior.is_some_and(|old| Arc::ptr_eq(old, &index)) {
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
    Ok(LogCursor { hour, births, page, found: Vec::new(), gaps, total, head, tally: None, feed: Some(index) })
}
