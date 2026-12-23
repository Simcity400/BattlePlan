use super::feed::Read;
use super::*;
use dataset::log_sift::{Key, Sift};

#[derive(Debug)]
pub(crate) struct SiftIndex {
    ask: Ask,
    admitted: Vec<(u64, Option<Key>)>,
    sorted: Option<Vec<u64>>,
}

fn same_reading(a: &Ask, b: &Ask) -> bool {
    a.filter == b.filter && a.sift == b.sift
}

fn runs(births: &[(Stretch, Range<u64>)], wanted: &BTreeMap<u64, u64>) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut run: Option<(u64, u64)> = None;
    for &source in wanted.keys() {
        run = match run {
            Some((lo, hi)) if hi == source => Some((lo, source + 1)),
            Some((lo, hi)) => {
                out.extend(pieces(births, lo, hi));
                Some((source, source + 1))
            }
            None => Some((source, source + 1)),
        };
    }
    if let Some((lo, hi)) = run {
        out.extend(pieces(births, lo, hi));
    }
    out
}

#[expect(clippy::too_many_arguments, reason = "a sifted page reads one line of one form at one hour, from an earlier cursor, with or without child rows")]
pub fn sifted_page(reader: &Reader, line: &Line, generation: &Generation, form: &LogForm, hour: i32, ask: &Ask, prev: Option<&LogCursor>, include_children: bool) -> Result<LogCursor, Refusal> {
    let read = Read { reader, line, generation, form, hour };
    let head = line.stretches.first().map_or(hour, |s| s.first);
    let (births, gaps) = {
        let mut batch = reader.batch(generation);
        batch.follow(recording::Follow::Own);
        let carried = batch.carried(&at_of(reader, line, hour), form.index);
        let standing = batch.standings(line, TableId::Form(form.index), head..=hour);
        let mut answers = batch.run(None);
        let recording::Carried::Log { rows } = answers.take(carried)?.body else { return Err(damaged(form.name, "a log read back as a table")) };
        let gaps = dark_runs(form.name, &answers.take(standing)?, &reader.loads(line))?;
        (rows, gaps)
    };
    let prior = prev.filter(|c| c.hour <= hour).and_then(|c| Some((c, c.sifted.as_ref()?))).filter(|(_, index)| same_reading(&index.ask, ask));
    let reusable = match prior {
        Some((cursor, index)) if !read.amended(cursor.hour)? => births_extend(&cursor.births, &births).map(|pieces| (index, pieces)),
        _ => None,
    };
    let index = match reusable {
        Some((index, added)) if added.is_empty() => Arc::clone(index),
        found => {
            let (mut admitted, added) = match found {
                Some((index, added)) => (index.admitted.clone(), added),
                None => (Vec::new(), pieces(&births, 0, u64::MAX)),
            };
            read.scan(added, |source, _, row, cells| {
                if form.hidden(cells)? {
                    return Ok(());
                }
                let o = form.occurrence(row, cells, hour, true)?;
                if o.matches(ask.filter.as_ref()) && ask.sift.admits(&o.cells) {
                    admitted.push((source as u64, ask.sift.key(&o.cells)));
                }
                Ok(())
            })?;
            let sorted = ask.sift.sorted(&admitted);
            Arc::new(SiftIndex { ask: Ask { offset: 0, ..ask.clone() }, admitted, sorted })
        }
    };
    let total = index.admitted.len() as u64;
    let window = Sift::top(index.sorted.as_deref(), &index.admitted, ask.offset, ask.limit);
    let wanted: BTreeMap<u64, u64> = window.iter().map(|&(position, source)| (source, position)).collect();
    let mut found: Vec<(u64, RunId, u64, Occurrence)> = Vec::with_capacity(wanted.len());
    if !wanted.is_empty() {
        read.scan(runs(&births, &wanted), |source, run, row, cells| {
            if let Some(&position) = wanted.get(&(source as u64)) {
                found.push((position, run, row.row, form.occurrence(row, cells, hour, include_children)?));
            }
            Ok(())
        })?;
        if include_children {
            children(reader, line, generation, form, hour, &mut found)?;
        }
    }
    let tally = numbered(reader, line, generation, form, hour, &births, None, true, &mut found)?;
    found.sort_by_key(|(position, ..)| std::cmp::Reverse(*position));
    let rows: Vec<Row> = found.iter().map(|(position, _, _, occurrence)| Row { position: *position, occurrence: occurrence.clone() }).collect();
    let shown: Vec<Run> = match ask.sift.order {
        Some(_) => gaps.clone(),
        None => {
            let from = rows.last().filter(|row| row.position > 0).map_or(head, |row| row.occurrence.born);
            gaps.iter().filter(|run| run.last >= from).cloned().collect()
        }
    };
    let light = shown.last().filter(|run| run.last == hour).map(|run| run.dark.clone());
    let page = Page { hour, ask: ask.clone(), total, bounded: !gaps.is_empty(), rows, gaps: shown, light, cost: Cost::default() };
    Ok(LogCursor { hour, births, page, found, gaps, total, head, tally, feed: None, feed_high: None, sifted: Some(index) })
}
