use std::collections::BTreeMap;

use timeline::Span;

use crate::chart_read::Source;
use crate::level::{LEVELS, bucket_of};
use crate::log::{Entry, Filter, LogReplay, Occurrence, Run, Summary, bucket_hours, decode, light_after};
use crate::log_sift::Sift;
use crate::stream::Dark;

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Ask {
    pub offset: u64,
    pub limit: u32,
    pub filter: Option<Filter>,
    pub sift: Sift,
}


#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cost {
    pub level_entries: u64,
    pub level_bytes: u64,
    pub hour_entries: u64,
    pub hour_bytes: u64,
    pub occurrences: u64,
}

impl Cost {
    pub fn add(&mut self, other: Cost) {
        self.level_entries += other.level_entries;
        self.level_bytes += other.level_bytes;
        self.hour_entries += other.hour_entries;
        self.hour_bytes += other.hour_bytes;
        self.occurrences += other.occurrences;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub position: u64,
    pub occurrence: Occurrence,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    pub hour: i32,
    pub ask: Ask,
    pub total: u64,
    pub bounded: bool,
    pub rows: Vec<Row>,
    pub gaps: Vec<Run>,
    pub light: Option<Dark>,
    pub cost: Cost,
}

enum Piece {
    Level(usize, i64, i64),
    Hours(i32, i32),
}

fn cover(chunk: Span, from: i32, through: i32, levels: usize, out: &mut Vec<Piece>) {
    if from > through {
        return;
    }
    if levels == 0 {
        out.push(Piece::Hours(from, through));
        return;
    }
    let shift = LEVELS[levels - 1];
    let (first_bucket, last_bucket) = (bucket_of(from, shift), bucket_of(through, shift));
    let b0 = if bucket_hours(chunk, shift, first_bucket).0 == from { first_bucket } else { first_bucket + 1 };
    let b1 = if bucket_hours(chunk, shift, last_bucket).1 == through { last_bucket } else { last_bucket - 1 };
    if b0 > b1 {
        cover(chunk, from, through, levels - 1, out);
        return;
    }
    cover(chunk, from, bucket_hours(chunk, shift, b0).0 - 1, levels - 1, out);
    out.push(Piece::Level(levels - 1, b0, b1));
    cover(chunk, bucket_hours(chunk, shift, b1).1 + 1, through, levels - 1, out);
}

struct Node {
    chunk: usize,
    level: Option<usize>,
    from: i32,
    through: i32,
    summary: Summary,
    entries: Vec<Entry>,
}

fn bucket(at: i64) -> Result<i32, String> {
    i32::try_from(at).map_err(|_| "a bucket outside the representable hours".to_owned())
}

fn promoted_in(promoted: &[(i32, u64)], from: i32, through: i32) -> u64 {
    if promoted.is_empty() {
        return 0;
    }
    let lo = promoted.partition_point(|&(born, _)| born < from);
    let hi = promoted.partition_point(|&(born, _)| born <= through);
    (hi - lo) as u64
}

struct Reading<'s> {
    source: &'s mut dyn Source,
    cost: Cost,
}

impl Reading<'_> {
    fn span(&self, chunk: usize) -> Span {
        self.source.chunks()[chunk]
    }

    fn nodes(&mut self, chunk: usize, from: i32, through: i32, levels: usize, light: &mut Option<Dark>) -> Result<Vec<Node>, String> {
        let span = self.span(chunk);
        let mut pieces = Vec::new();
        cover(span, from, through, levels, &mut pieces);
        let mut out = Vec::new();
        for piece in pieces {
            match piece {
                Piece::Level(level, b0, b1) => {
                    let shift = LEVELS[level];
                    let mut read: Vec<(i32, Result<Summary, String>)> = Vec::new();
                    let cost = &mut self.cost;
                    let last = bucket(b1)?;
                    let shows = self.source.level(level, chunk, bucket(b0)?, last, &mut |at, bytes| {
                        cost.level_entries += 1;
                        cost.level_bytes += bytes.len() as u64;
                        read.push((at, Summary::decode(bytes).map_err(|e| format!("the log's index does not decode at bucket {at}: {e}"))));
                    })?;
                    if shows < last {
                        return Err(format!("the log's index of 2^{shift} hours is not stored that far yet: through bucket {shows} of {last}"));
                    }
                    for (at, summary) in read {
                        let summary = summary?;
                        let (from, through) = bucket_hours(span, shift, i64::from(at));
                        *light = summary.dark.last().filter(|run| run.last == through).map(|run| run.dark.clone());
                        out.push(Node { chunk, level: Some(level), from, through, summary, entries: Vec::new() });
                    }
                }
                Piece::Hours(from, through) => {
                    let mut read: Vec<(i32, Result<Vec<Entry>, String>)> = Vec::new();
                    let cost = &mut self.cost;
                    let shows = self.source.hours(chunk, from, through, &mut |hour, bytes| {
                        cost.hour_entries += 1;
                        cost.hour_bytes += bytes.len() as u64;
                        read.push((hour, decode(hour, bytes).map_err(|e| format!("the log does not decode at hour {hour}: {e}"))));
                    })?;
                    if shows < through {
                        return Err(format!("the log is not stored that far yet: through hour {shows} of {through}"));
                    }
                    for (hour, entries) in read {
                        let entries = entries?;
                        self.cost.occurrences += entries.iter().filter(|e| matches!(e, Entry::Born(_) | Entry::Amend(_))).count() as u64;
                        let mut summary = Summary::default();
                        for entry in &entries {
                            summary.entry(entry);
                        }
                        *light = light_after(light.take(), &entries);
                        if let Some(dark) = light.as_ref() {
                            summary.darken(hour, dark, entries.contains(&Entry::Load));
                        }
                        out.push(Node { chunk, level: None, from: hour, through: hour, summary, entries });
                    }
                }
            }
        }
        Ok(out)
    }

    fn descend(&mut self, node: &Node) -> Result<Vec<Node>, String> {
        let level = node.level.ok_or("an hour has nothing finer")?;
        self.nodes(node.chunk, node.from, node.through, level, &mut None)
    }

    fn births(&mut self, node: &Node, at: &mut u64, window: (u64, u64), filter: Option<&Filter>, promoted: &[(i32, u64)], out: &mut Vec<(u64, Occurrence)>) -> Result<(), String> {
        let count = node.summary.birth_count(filter) + promoted_in(promoted, node.from, node.through);
        if count == 0 || window.0 >= window.1 || *at + count <= window.0 || *at >= window.1 {
            *at += count;
            return Ok(());
        }
        if node.level.is_some() {
            for child in self.descend(node)? {
                self.births(&child, at, window, filter, promoted, out)?;
            }
            return Ok(());
        }
        for entry in &node.entries {
            if let Entry::Born(birth) = entry
                && (birth.matches(filter) || promoted.binary_search(&(node.from, birth.id)).is_ok())
            {
                if (window.0..window.1).contains(at) {
                    out.push((*at, Occurrence::of(node.from, birth.clone())));
                }
                *at += 1;
            }
        }
        Ok(())
    }

    fn amendments(&mut self, node: &Node, targets: &BTreeMap<(i32, u64), usize>, out: &mut [(u64, Occurrence)]) -> Result<(), String> {
        if !node.summary.amended.iter().any(|key| targets.contains_key(key)) {
            return Ok(());
        }
        if node.level.is_some() {
            for child in self.descend(node)? {
                self.amendments(&child, targets, out)?;
            }
            return Ok(());
        }
        for entry in &node.entries {
            if let Entry::Amend(amendment) = entry
                && let Some(&at) = targets.get(&(amendment.born, amendment.id))
            {
                out[at].1.amend(node.from, amendment);
            }
        }
        Ok(())
    }
}

pub fn chunk_of(chunks: &[Span], hour: i32) -> Option<usize> {
    crate::chunk_of(chunks, hour)
}

fn order_key(sift: &Sift, occurrence: &Occurrence) -> Option<crate::log_sift::Key> {
    sift.key(&occurrence.cells)
}

fn order_cmp(sift: &Sift, a: &(u64, Option<crate::log_sift::Key>), b: &(u64, Option<crate::log_sift::Key>)) -> std::cmp::Ordering {
    sift.order.as_ref().map_or(std::cmp::Ordering::Equal, |order| order.compare(a, b))
}

fn merged(nodes: &[Node]) -> Vec<Run> {
    let mut gaps: Vec<Run> = Vec::new();
    for run in nodes.iter().flat_map(|n| n.summary.dark.iter()) {
        match gaps.last_mut() {
            Some(held) if held.last + 1 == run.first && held.dark == run.dark && !run.load => held.last = run.last,
            _ => gaps.push(run.clone()),
        }
    }
    gaps
}

fn sifted_page(r: &mut Reading<'_>, chunks: &[Span], last: usize, hour: i32, ask: Ask) -> Result<Page, String> {
    let mut nodes = Vec::new();
    for (chunk, span) in chunks.iter().enumerate().take(last + 1) {
        let through = if chunk == last { hour } else { span.last() };
        nodes.extend(r.nodes(chunk, span.first(), through, 0, &mut None)?);
    }
    let mut replay = LogReplay::default();
    for node in &nodes {
        replay.hour(node.from, &node.entries);
    }
    r.cost.occurrences = replay.occurrences.len() as u64;
    let admitted: Vec<(u64, Option<crate::log_sift::Key>)> = replay
        .occurrences
        .iter()
        .enumerate()
        .filter(|(_, o)| o.matches(ask.filter.as_ref()) && ask.sift.admits(&o.cells))
        .map(|(at, o)| (at as u64, ask.sift.key(&o.cells)))
        .collect();
    let total = admitted.len() as u64;
    let window = ask.sift.window(&admitted, ask.offset, ask.limit);
    let rows: Vec<Row> = window.into_iter().map(|(position, at)| Row { position, occurrence: replay.occurrences[at as usize].clone() }).collect();
    let bounded = nodes.iter().any(|n| !n.summary.dark.is_empty());
    let mut gaps = merged(&nodes);
    if ask.sift.order.is_none() {
        let from = if ask.offset.saturating_add(u64::from(ask.limit)) >= total { chunks.first().map_or(hour, |c| c.first()) } else { rows.last().map_or(hour, |row| row.occurrence.born) };
        gaps.retain(|run| run.last >= from);
    }
    let light = gaps.last().filter(|run| run.last == hour).map(|run| run.dark.clone());
    Ok(Page { hour, ask, total, bounded, rows, gaps, light, cost: r.cost })
}

pub fn page(source: &mut dyn Source, hour: i32, ask: Ask) -> Result<Page, String> {
    let chunks = source.chunks().to_vec();
    let last = chunk_of(&chunks, hour).ok_or_else(|| format!("hour {hour} is outside the branch"))?;
    let mut r = Reading { source, cost: Cost::default() };
    if !ask.sift.is_plain() {
        return sifted_page(&mut r, &chunks, last, hour, ask);
    }
    let mut nodes = Vec::new();
    for (chunk, span) in chunks.iter().enumerate().take(last + 1) {
        let through = if chunk == last { hour } else { span.last() };
        nodes.extend(r.nodes(chunk, span.first(), through, LEVELS.len(), &mut None)?);
    }
    let filter = ask.filter.as_ref();
    let mut promoted: Vec<(i32, u64)> = Vec::new();
    if let Some(f) = filter {
        for node in &nodes {
            for (&(born, id, column), change) in &node.summary.promoted {
                if column == f.column && change.promotes(f) {
                    promoted.push((born, id));
                }
            }
        }
        promoted.sort_unstable();
        promoted.dedup();
    }
    let total: u64 = nodes.iter().map(|n| n.summary.birth_count(filter)).sum::<u64>() + promoted.len() as u64;
    let bounded = nodes.iter().any(|n| !n.summary.dark.is_empty());
    let hi = total.saturating_sub(ask.offset);
    let lo = hi.saturating_sub(u64::from(ask.limit));
    let mut found = Vec::new();
    let mut at = 0;
    for node in &nodes {
        r.births(node, &mut at, (lo, hi), filter, &promoted, &mut found)?;
    }
    if let Some(first) = found.iter().map(|(_, o)| o.born).min() {
        let targets: BTreeMap<(i32, u64), usize> = found.iter().enumerate().map(|(at, (_, o))| ((o.born, o.id), at)).collect();
        for node in nodes.iter().filter(|n| n.through >= first) {
            r.amendments(node, &targets, &mut found)?;
        }
    }
    let from = if lo == 0 { chunks.first().map_or(hour, |c| c.first()) } else { found.first().map_or(hour, |(_, o)| o.born) };
    let mut gaps = merged(&nodes);
    gaps.retain(|run| run.last >= from);
    let light = gaps.last().filter(|run| run.last == hour).map(|run| run.dark.clone());
    let rows = found.into_iter().rev().map(|(position, occurrence)| Row { position, occurrence }).collect();
    Ok(Page { hour, ask, total, bounded, rows, gaps, light, cost: r.cost })
}

impl Page {
    fn ordered(&mut self, born: Occurrence) -> Option<()> {
        self.ask.sift.order.as_ref()?;
        let newest = (u64::MAX, order_key(&self.ask.sift, &born));
        let at = self.rows.iter().position(|row| order_cmp(&self.ask.sift, &newest, &(0, order_key(&self.ask.sift, &row.occurrence))).is_lt());
        let limit = self.ask.limit as usize;
        match at {
            Some(0) if self.ask.offset > 0 => return None,
            Some(at) => self.rows.insert(at, Row { position: 0, occurrence: born }),
            None if self.rows.len() < limit => self.rows.push(Row { position: 0, occurrence: born }),
            None => {}
        }
        self.rows.truncate(limit);
        for (rank, row) in self.rows.iter_mut().enumerate() {
            row.position = self.total - 1 - (self.ask.offset + rank as u64);
        }
        Some(())
    }

    pub fn stepped<'a>(&self, gains: impl IntoIterator<Item = (i32, &'a [Entry])>, through: i32) -> Option<Page> {
        let mut out = self.clone();
        let extend = |gaps: &mut Vec<Run>, light: &Option<Dark>, to: i32| {
            if let (Some(dark), Some(run)) = (light, gaps.last_mut())
                && run.dark == *dark
            {
                run.last = run.last.max(to);
            }
        };
        for (hour, entries) in gains {
            if hour <= self.hour || hour > through {
                continue;
            }
            extend(&mut out.gaps, &out.light, hour - 1);
            for entry in entries {
                match entry {
                    Entry::Seed => {}
                    Entry::Sight => out.light = None,
                    Entry::Dark(dark) => {
                        if out.light.as_ref() != Some(dark) {
                            out.light = Some(dark.clone());
                            out.gaps.push(Run::new(hour, hour, dark.clone()));
                        }
                    }
                    Entry::Load => {
                        let split = match out.gaps.last_mut() {
                            Some(run) if run.last + 1 >= hour && !run.load && out.light.as_ref() == Some(&run.dark) => {
                                if run.first < hour {
                                    run.last = hour - 1;
                                    Some(run.dark.clone())
                                } else {
                                    run.load = true;
                                    None
                                }
                            }
                            _ => None,
                        };
                        if let Some(dark) = split {
                            out.gaps.push(Run { first: hour, last: hour, dark, load: true });
                        }
                    }
                    Entry::Born(birth) => {
                        if birth.matches(out.ask.filter.as_ref()) && out.ask.sift.admits(&birth.cells) {
                            out.total += 1;
                            if out.ask.sift.order.is_some() {
                                out.ordered(Occurrence::of(hour, birth.clone()))?;
                            } else if out.ask.offset == 0 {
                                out.rows.insert(0, Row { position: out.total - 1, occurrence: Occurrence::of(hour, birth.clone()) });
                            } else {
                                out.ask.offset += 1;
                            }
                        }
                    }
                    Entry::Amend(amendment) => {
                        if amendment.promotes(out.ask.filter.as_ref()) || !out.ask.sift.is_plain() {
                            return None;
                        }
                        if let Some(row) = out.rows.iter_mut().find(|row| row.occurrence.born == amendment.born && row.occurrence.id == amendment.id) {
                            row.occurrence.amend(hour, amendment);
                        }
                    }
                }
            }
            extend(&mut out.gaps, &out.light, hour);
            out.bounded |= out.light.is_some();
        }
        extend(&mut out.gaps, &out.light, through);
        out.hour = through.max(self.hour);
        Some(out)
    }

    pub fn still<'a>(&self, gains: impl IntoIterator<Item = (i32, &'a [Entry])>, through: i32) -> bool {
        if self.light.is_some() {
            return false;
        }
        let filter = self.ask.filter.as_ref();
        let held = |born: i32, id: u64| self.rows.iter().any(|row| row.occurrence.born == born && row.occurrence.id == id);
        gains.into_iter().filter(|(hour, _)| *hour > self.hour && *hour <= through).all(|(_, entries)| {
            entries.iter().all(|entry| match entry {
                Entry::Seed | Entry::Sight => true,
                Entry::Dark(_) => false,
                Entry::Load => true,
                Entry::Born(birth) => !birth.matches(filter) || !self.ask.sift.admits(&birth.cells),
                Entry::Amend(amendment) => self.ask.sift.is_plain() && !amendment.promotes(filter) && !held(amendment.born, amendment.id),
            })
        })
    }
}
