use std::sync::Arc;

use crate::answers::Answer;
use crate::batch::{Ask, Ctx, EntryRef, Read, WORTH_SPREADING, has_values, share};
use crate::cache::KeyMap;
use crate::plane::Plane;
use crate::source::Epoch;
use crate::{At, Cell, ColumnId, Hour, Key, Kind, Moves, Refusal, RunId, Why};

const WAVE_A_THREAD: u64 = 1 << 18;

struct Walk {
    ask: usize,
    run: RunId,
    column: ColumnId,
    kind: Kind,
    keys: Arc<KeyMap>,
    low: Hour,
    high: Hour,
    left: usize,
    now: Option<Plane>,
    moved: Result<Vec<(Hour, Key, Cell<'static>)>, Refusal>,
}

impl Walk {
    fn step(&mut self, epoch: Result<Arc<Epoch>, Refusal>) {
        self.left -= 1;
        let Ok(set) = &mut self.moved else { return };
        let epoch = match epoch {
            Ok(epoch) => epoch,
            Err(refusal) => {
                (self.moved, self.now) = (Err(refusal), None);
                return;
            }
        };
        let end = epoch.changes.through(self.high);
        let (mut start, mut anew) = (0, Vec::new());
        let now = match &mut self.now {
            Some(now) => {
                anew.extend((0..now.len().max(epoch.snapshot.len())).filter(|&ordinal| epoch.snapshot.cell(ordinal) != now.cell(ordinal)));
                now.assign(&epoch.snapshot);
                now
            }
            None => {
                start = epoch.changes.through(self.low);
                if start == end && self.left == 0 {
                    return;
                }
                let now = self.now.insert(Plane::new(self.kind));
                now.assign(&epoch.snapshot);
                now.apply(&epoch.changes, 0..start);
                now
            }
        };
        set.extend(anew.into_iter().filter_map(|ordinal| Some((epoch.first, self.keys.key(ordinal)?, epoch.snapshot.cell(ordinal).into_owned()))));
        for at in start..end {
            if now.take(&epoch.changes, at)
                && let Some(key) = self.keys.key(epoch.changes.ordinals[at] as usize)
            {
                set.push((epoch.changes.hours[at], key, epoch.changes.cell(self.kind, at).into_owned()));
            }
        }
        if self.left == 0 {
            self.now = None;
        }
    }
}

fn begin(ctx: &Ctx<'_>, ask: usize, (from, to): (&At, &At), column: ColumnId) -> Result<Result<(Walk, Vec<EntryRef>), Why>, Refusal> {
    if from.revision != to.revision {
        return Ok(Err(Why::Revision));
    }
    if from.line != to.line {
        return Ok(Err(Why::Line));
    }
    let placed = match ctx.place(to) {
        Ok(placed) => placed,
        Err(Refusal::Gap(_)) => return Ok(Err(Why::Gap)),
        Err(other) => return Err(other),
    };
    let before = match ctx.place(from) {
        Ok(before) => before,
        Err(Refusal::Gap(_)) => return Ok(Err(Why::Gap)),
        Err(other) => return Err(other),
    };
    if before.index != placed.index {
        return Ok(Err(Why::Stretch));
    }
    let (low, high) = (from.hour.min(to.hour), from.hour.max(to.hour));
    let run = placed.stretch.run;
    let (held, info) = ctx.table(run, column.table)?;
    if info.standing_changes(low, high) {
        return Ok(Err(Why::Standing));
    }
    let walk = |kind, keys, left| Walk { ask, run, column, kind, keys, low, high, left, now: None, moved: Ok(Vec::new()) };
    let kind = info.kind(column.field);
    if low == high || !has_values(&info.standing_at(high)) {
        return Ok(Ok((walk(kind.unwrap_or(Kind::Bool), Arc::clone(&ctx.inner.empty_keys), 0), Vec::new())));
    }
    let kind = kind.ok_or_else(|| Refusal::refused(crate::NO_SUCH_COLUMN, format!("{} has no column {:?}", info.title, column.field)))?;
    let keys = ctx.keys(run, column.table)?;
    let entries = ctx.entries(held, info, column, low, high)?;
    Ok(Ok((walk(kind, keys, entries.len()), entries)))
}

pub(crate) fn moves(ctx: &Ctx<'_>, asks: &[Ask]) -> Vec<(usize, Result<Answer, Refusal>)> {
    let mut answers = Vec::new();
    let mut walks: Vec<Walk> = Vec::new();
    let mut steps: Vec<(usize, EntryRef)> = Vec::new();
    for (ask, asked) in asks.iter().enumerate() {
        let &Ask::Moves { ref from, ref to, column } = asked else { continue };
        match begin(ctx, ask, (from, to), column) {
            Ok(Ok((walk, entries))) => {
                steps.extend(entries.into_iter().map(|entry| (walks.len(), entry)));
                walks.push(walk);
            }
            Ok(Err(why)) => answers.push((ask, Ok(Answer::Moves(Moves::Whole(why))))),
            Err(refusal) => answers.push((ask, Err(refusal))),
        }
    }
    let family = |walk: &Walk| (walk.run, walk.low, walk.high, walk.column.table);
    let section = |entry: &EntryRef| (entry.first, entry.parts.first().map(|part| part.extent.offset));
    steps.sort_by_key(|(walk, entry)| (family(&walks[*walk]), section(entry), walks[*walk].column));
    let threads = ctx.inner.threads;
    let most = WAVE_A_THREAD * threads.width() as u64;
    let mut rest = &steps[..];
    while !rest.is_empty() {
        let (mut taken, mut weight) = (0, 0);
        for together in rest.chunk_by(|a, b| family(&walks[a.0]) == family(&walks[b.0]) && section(&a.1) == section(&b.1)) {
            let more: u64 = together.iter().map(|(walk, entry)| share(entry, walks[*walk].low, walks[*walk].high)).sum();
            if taken > 0 && weight + more > most {
                break;
            }
            (taken, weight) = (taken + together.len(), weight + more);
        }
        let (wave, later) = rest.split_at(taken);
        rest = later;
        let mut epochs: Vec<Option<Result<Arc<Epoch>, Refusal>>> = Vec::with_capacity(wave.len());
        let mut reads: Vec<Read> = Vec::new();
        let mut given: Vec<Vec<usize>> = walks.iter().map(|_| Vec::new()).collect();
        for (at, &(walk, ref entry)) in wave.iter().enumerate() {
            let same = at.checked_sub(1).map(|before| &wave[before]).is_some_and(|(before, held)| {
                let (a, b) = (&walks[*before], &walks[walk]);
                family(a) == family(b) && a.column == b.column && held.first == entry.first
            });
            if !same {
                let Walk { run, column, kind, low, high, .. } = walks[walk];
                epochs.push(match ctx.part(epochs.len(), run, column, kind, entry.clone(), (low, high)) {
                    Ok(kept) => Some(Ok(kept)),
                    Err(read) => {
                        reads.extend(walks[walk].moved.is_ok().then_some(*read));
                        None
                    }
                });
            }
            given[walk].push(epochs.len() - 1);
        }
        ctx.read_all(&mut reads);
        for read in reads {
            let at = read.lane;
            epochs[at] = ctx.landed(read);
        }
        let epoch = |&at: &usize| epochs[at].clone().unwrap_or(Err(Refusal::Late));
        let fed: Vec<(&mut Walk, Vec<usize>)> = walks.iter_mut().zip(given).filter(|(_, given)| !given.is_empty()).collect();
        let feed = |(walk, given): (&mut Walk, Vec<usize>)| given.iter().map(epoch).for_each(|epoch| walk.step(epoch));
        if weight >= WORTH_SPREADING && threads.spread(fed.len(), 1) {
            threads.map(fed, 1, feed);
        } else {
            fed.into_iter().for_each(feed);
        }
    }
    answers.extend(walks.into_iter().map(|walk| (walk.ask, walk.moved.map(|set| Answer::Moves(Moves::Set(set))))));
    answers
}
