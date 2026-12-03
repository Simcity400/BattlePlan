mod fixture;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use fixture::{LOG, Memory, OWNER, Rng, SPANS, STATE, STATE_KINDS, TOTALS, TableTruth, Ticks, World, build, build_with, column, observe, three_runs};
use replay_frame::frame::{TableView, Tables};

use crate::clock::{Clock, Wall};
use crate::source::Source;
use crate::{
    Born, Carried, Cell, Changed, Choices, ColumnId, CountryId, Field, Generation, Hour, Key, Keys, Limits, Line, Place, Point, Reader, Refusal, RunId, Scalar, Standing,
    Stretch, TableId, Upcoming, Why,
};

const KEYS: usize = 24;

fn open_reader(memory: Arc<Memory>, limits: Limits, clock: Arc<dyn Clock>) -> Reader {
    Reader::with(memory as Arc<dyn Source>, limits, clock)
}

fn wall() -> Arc<dyn Clock> {
    Arc::new(Wall)
}

fn world() -> (Arc<World>, Arc<Memory>) {
    let built = build(7, &three_runs(), KEYS, 4, 400);
    (built.world, Arc::new(built.memory))
}

fn branch(reader: &Reader, tip: u64) -> Line {
    reader.line(tip, &Choices::default()).expect("a line of the generated recording")
}

fn stretch_at(line: &Line, hour: Hour) -> Option<(usize, Stretch)> {
    line.stretches.iter().enumerate().find(|(_, stretch)| stretch.first <= hour && hour <= stretch.last).map(|(at, stretch)| (at, *stretch))
}

fn values(standing: &Standing) -> bool {
    matches!(standing, Standing::Complete | Standing::Truncated { .. })
}

fn expected_cell(truth: &TableTruth, field: Field, key: Key, hour: Hour) -> Cell<'static> {
    let standing = truth.standing_at(hour);
    if !values(&standing) {
        return Cell::Unrecorded;
    }
    match truth.ordinal(key) {
        None => Cell::Absent,
        Some(ordinal) => {
            let cell = truth.cell(field, ordinal, hour);
            if field == Field::Read { cell } else { truth.seen(field, cell, ordinal, hour) }
        }
    }
}

fn expected_refusal(line: &Line, hour: Hour) -> Option<Refusal> {
    let head = line.stretches.first()?;
    let tail = line.stretches.last()?;
    if hour < head.first || hour > tail.last {
        return Some(Refusal::Outside { first: head.first, last: tail.last });
    }
    if stretch_at(line, hour).is_none() {
        return Some(Refusal::Gap(crate::Gap { first: 0, last: 0, reason: Arc::from("") }));
    }
    None
}

fn same_refusal(got: &Refusal, want: &Refusal) -> bool {
    match (got, want) {
        (Refusal::Gap(_), Refusal::Gap(_)) => true,
        _ => got == want,
    }
}

fn check_column(world: &World, line: &Line, reader: &Reader, at: &crate::At, column: ColumnId, keys: &Keys<'_>, got: Result<crate::ColumnAt<'_>, Refusal>) {
    if let Some(want) = expected_refusal(line, at.hour) {
        let refusal = got.err().expect("an hour off the line is refused");
        assert!(same_refusal(&refusal, &want), "hour {}: {refusal:?} where {want:?} was due", at.hour);
        return;
    }
    let got = got.unwrap_or_else(|refusal| panic!("hour {} column {column:?}: refused {refusal:?}", at.hour));
    let (_, stretch) = stretch_at(line, at.hour).expect("a recorded hour");
    let truth = world.table(stretch.run, column.table);
    assert_eq!(got.at, *at);
    assert_eq!(got.standing, truth.standing_at(at.hour), "hour {} standing", at.hour);
    for &key in truth.keys.iter().chain(&[3]) {
        let want = expected_cell(truth, column.field, key, at.hour);
        assert_eq!(got.values.get(key).into_owned(), want, "hour {} key {key} column {column:?}", at.hour);
    }
    if !values(&got.standing) {
        assert_eq!(got.values.iter().count(), 0);
        return;
    }
    let wanted: Vec<(Key, Cell<'static>)> = (0..truth.keys.len())
        .filter(|&ordinal| !matches!(truth.cell(column.field, ordinal, at.hour), Cell::Absent))
        .filter(|&ordinal| match keys {
            Keys::All => true,
            Keys::Chunks(chunks) => chunks.contains(&((ordinal as u32) / crate::CHUNK)),
            Keys::Listed(listed) => listed.contains(&truth.keys[ordinal]),
            Keys::Owned(country) => truth.cell(Field::Value(OWNER), ordinal, at.hour) == Cell::Value(Scalar::Uint(u64::from(country.0))),
        })
        .map(|ordinal| (truth.keys[ordinal], expected_cell(truth, column.field, truth.keys[ordinal], at.hour)))
        .collect();
    let listed: Vec<(Key, Cell<'static>)> = got.values.iter().map(|(key, cell)| (key, cell.into_owned())).collect();
    assert_eq!(listed, wanted, "hour {} iteration of {column:?} with {keys:?}", at.hour);
    let _ = reader;
}

fn expected_born(truth: &TableTruth, opened: Hour, ordinal: usize, hour: Hour) -> Option<Born> {
    match truth.cell(Field::Alive, ordinal, hour) {
        Cell::Value(Scalar::Int(born)) if born as Hour <= opened => Some(Born::BeforeStretch),
        Cell::Value(Scalar::Int(born)) => Some(Born::At(born as Hour)),
        _ => None,
    }
}

fn expected_changed(world: &World, memory: &Memory, line: &Line, from: Hour, to: Hour, columns: &[ColumnId]) -> Changed {
    let (Some((a, _)), Some((b, stretch))) = (stretch_at(line, from), stretch_at(line, to)) else { return Changed::Whole(Why::Gap) };
    if a != b {
        return Changed::Whole(Why::Stretch);
    }
    let (low, high, backward) = if to < from { (to, from, true) } else { (from, to, false) };
    let run = stretch.run;
    let truth = world.table(run, STATE);
    if truth.standing.iter().any(|(hour, _)| *hour > low && *hour <= high) {
        return Changed::Whole(Why::Standing);
    }
    let has = values(&truth.standing_at(high));
    if has {
        for column in columns.iter().copied().chain([column(STATE, Field::Alive)]) {
            if memory.epoch_first(run, column, low) != memory.epoch_first(run, column, high) {
                return Changed::Whole(Why::Far);
            }
        }
    }
    let changed = |field: Field| -> Vec<Key> {
        let mut keys: Vec<Key> = (0..truth.keys.len())
            .filter(|&ordinal| truth.points[&field][ordinal].iter().any(|(hour, _)| *hour > low && *hour <= high))
            .map(|ordinal| truth.keys[ordinal])
            .collect();
        keys.sort_unstable();
        keys
    };
    let cells = columns.iter().map(|&column| (column, if has { changed(column.field) } else { Vec::new() })).collect();
    let (mut born, mut died, mut revived) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    if has {
        for ordinal in 0..truth.keys.len() {
            if !truth.points[&Field::Alive][ordinal].iter().any(|(hour, _)| *hour > low && *hour <= high) {
                continue;
            }
            let key = truth.keys[ordinal];
            match (truth.alive(ordinal, low), truth.alive(ordinal, high)) {
                (false, true) => {
                    if backward { died.insert(key) } else { born.insert(key) };
                }
                (true, false) => {
                    if backward { born.insert(key) } else { died.insert(key) };
                }
                (true, true) => {
                    revived.insert(key);
                }
                (false, false) => {}
            }
        }
    }
    Changed::Keys { born: born.into_iter().collect(), died: died.into_iter().collect(), revived: revived.into_iter().collect(), cells }
}

fn end_of(line: &Line, index: usize) -> Upcoming {
    let stretch = line.stretches[index];
    match line.stretches.get(index + 1) {
        None => Upcoming::Never,
        Some(next) if next.first == stretch.last + 1 => Upcoming::StretchEnds { hour: stretch.last },
        Some(next) => Upcoming::Gap(crate::Gap { first: stretch.last + 1, last: next.first - 1, reason: Arc::from("") }),
    }
}

fn expected_next(world: &World, line: &Line, hour: Hour, columns: &[ColumnId], listed: &[Key]) -> Vec<(Key, Upcoming)> {
    let (index, stretch) = stretch_at(line, hour).expect("a recorded hour");
    let truth = world.table(stretch.run, STATE);
    let mut wanted: Vec<usize> = listed.iter().filter_map(|&key| truth.ordinal(key)).filter(|&ordinal| truth.alive(ordinal, hour)).collect();
    wanted.sort_unstable();
    wanted.dedup();
    wanted
        .into_iter()
        .map(|ordinal| {
            let mut best: Option<(Hour, Upcoming)> = None;
            if let Some((when, _)) = truth.points[&Field::Alive][ordinal].iter().find(|(when, cell)| *when > hour && *when <= stretch.last && matches!(cell, Cell::Absent)) {
                best = Some((*when, Upcoming::Dies { hour: *when }));
            }
            for &column in columns {
                if let Some((when, cell)) = truth.points[&column.field][ordinal].iter().find(|(when, _)| *when > hour && *when <= stretch.last)
                    && best.as_ref().is_none_or(|(held, _)| *when < *held)
                {
                    best = Some((*when, Upcoming::Set { hour: *when, column, cell: cell.clone() }));
                }
            }
            (truth.keys[ordinal], best.map_or_else(|| end_of(line, index), |(_, upcoming)| upcoming))
        })
        .collect()
}

fn same_upcoming(got: &Upcoming, want: &Upcoming) -> bool {
    match (got, want) {
        (Upcoming::Gap(a), Upcoming::Gap(b)) => a.first == b.first && a.last == b.last,
        _ => got == want,
    }
}

fn push_point(points: &mut Vec<Point>, point: Point) {
    if let (Point::Value { cell, run, .. }, Some(Point::Value { cell: before, run: held, .. })) = (&point, points.last())
        && cell == before
        && run == held
    {
        return;
    }
    points.push(point);
}

fn expected_history(world: &World, line: &Line, column: ColumnId, key: Key, low: Hour, high: Hour) -> Vec<Point> {
    let mut points = Vec::new();
    for (index, stretch) in line.stretches.iter().enumerate() {
        if index > 0 {
            let before = line.stretches[index - 1];
            if stretch.first > before.last + 1 && before.last + 1 <= high && stretch.first - 1 >= low {
                points.push(Point::Gap(crate::Gap { first: before.last + 1, last: stretch.first - 1, reason: Arc::from("") }));
            }
        }
        let first = stretch.first.max(low);
        let last = stretch.last.min(high);
        if first > last {
            continue;
        }
        let truth = world.table(stretch.run, column.table);
        let Some(ordinal) = truth.ordinal(key) else {
            push_point(&mut points, Point::Value { hour: first, run: stretch.run, cell: Cell::Absent });
            continue;
        };
        for hour in first..=last {
            let cell = if values(&truth.standing_at(hour)) { truth.cell(column.field, ordinal, hour) } else { Cell::Unrecorded };
            push_point(&mut points, Point::Value { hour, run: stretch.run, cell });
        }
    }
    points
}

fn same_points(got: &[Point], want: &[Point]) -> bool {
    got.len() == want.len()
        && got.iter().zip(want).all(|(a, b)| match (a, b) {
            (Point::Gap(a), Point::Gap(b)) => a.first == b.first && a.last == b.last,
            _ => a == b,
        })
}

#[test]
fn a_line_follows_the_chosen_parents_and_names_its_gaps() {
    let (_, memory) = world();
    let reader = open_reader(memory, Limits::ASSIGNED, wall());
    let line = branch(&reader, 1);
    let stretches: Vec<(u32, Hour, Hour)> = line.stretches.iter().map(|stretch| (stretch.run.0, stretch.first, stretch.last)).collect();
    assert_eq!(stretches, vec![(0, 0, 5_999), (1, 6_000, 8_999), (1, 9_500, 15_999)]);
    assert_eq!(line.joins.len(), 1);
    assert!(!line.joins[0].carried);
    assert_eq!(reader.place(&line, 7_000), Place::Recorded { run: 1, ordinal: 1_000 });
    match reader.place(&line, 9_200) {
        Place::Gap(gap) => assert_eq!((gap.first, gap.last, &*gap.reason), (9_000, 9_499, "the recorder was paused")),
        other => panic!("a paused recorder is a named gap, not {other:?}"),
    }
    assert_eq!(reader.place(&line, 16_000), Place::Outside { first: 0, last: 15_999 });
    let short = branch(&reader, 2);
    assert!(short.joins[0].carried, "the recorder's own join is carried");
    assert_ne!(short.id, line.id);
    let mut choices = Choices::default();
    choices.parents.insert(RunId(1), None);
    let alone = reader.line(1, &choices).expect("a session on its own");
    assert_eq!(alone.stretches.first().map(|stretch| stretch.run), Some(RunId(1)));
    assert_ne!(alone.id, line.id, "another choice of parent is another line");
}

#[test]
fn every_read_equals_the_generated_history_at_random_hours_both_directions_and_random_batches() {
    let (world, memory) = world();
    let reader = open_reader(Arc::clone(&memory), Limits::ASSIGNED, wall());
    let lines = [branch(&reader, 1), branch(&reader, 2)];
    let generation = Generation::new(0);
    let mut rng = Rng::new(99);
    let mut hour: Hour = 100;
    let mut previous: Hour;
    let columns: Vec<ColumnId> = (0..STATE_KINDS.len() as u16).map(|at| column(STATE, Field::Value(at))).chain([column(STATE, Field::Alive), column(STATE, Field::Read)]).collect();
    for round in 0..400 {
        let line = &lines[if round % 5 == 4 { 1 } else { 0 }];
        let last = line.stretches.last().map_or(0, |stretch| stretch.last);
        previous = hour;
        hour = match rng.below(4) {
            0 => hour + rng.below(30) as Hour,
            1 => hour - rng.below(30) as Hour,
            2 => rng.hour(-20, last + 20),
            _ => hour + 1,
        };
        let at = reader_at(&reader, line, hour);
        let before = reader_at(&reader, line, hour - 1);
        let from = reader_at(&reader, line, previous);
        let mut batch = reader.batch(&generation);
        let picked: Vec<ColumnId> = (0..1 + rng.below(4)).map(|_| columns[rng.below(columns.len() as u64) as usize]).collect();
        let scopes: Vec<Keys<'static>> = picked
            .iter()
            .map(|_| match rng.below(4) {
                0 => Keys::All,
                1 => Keys::Chunks(0..1),
                2 => Keys::Owned(CountryId(rng.below(4) as u32)),
                _ => Keys::Listed(&LISTED),
            })
            .collect();
        let slots: Vec<_> = picked.iter().zip(&scopes).map(|(&column, keys)| batch.column(&at, column, keys.clone())).collect();
        let earlier = batch.column(&before, picked[0], Keys::All);
        let alive = batch.alive(&at, STATE, Keys::All);
        let changed = batch.changed(&from, &at, &picked);
        let next = batch.next(&at, &picked, Keys::Listed(&LISTED));
        let key = LISTED[rng.below(LISTED.len() as u64) as usize];
        let low = hour - rng.below(200) as Hour;
        let history = batch.history(line, picked[0], key, low..=hour);
        let mut answers = batch.run(None);
        for ((slot, &column), keys) in slots.into_iter().zip(&picked).zip(&scopes) {
            check_column(&world, line, &reader, &at, column, keys, answers.take(slot));
        }
        check_column(&world, line, &reader, &before, picked[0], &Keys::All, answers.take(earlier));
        let alive = answers.take(alive);
        let changed = answers.take(changed);
        let next = answers.take(next);
        let history = answers.take(history);
        if expected_refusal(line, hour).is_some() {
            assert!(alive.is_err() && next.is_err());
            continue;
        }
        let (_, stretch) = stretch_at(line, hour).expect("a recorded hour");
        let truth = world.table(stretch.run, STATE);
        let opened = world.run(stretch.run).info.first;
        let alive = alive.expect("alive keys at a recorded hour");
        if values(&truth.standing_at(hour)) {
            let got: BTreeMap<Key, Born> = alive.keys.iter().collect();
            let want: BTreeMap<Key, Born> = (0..truth.keys.len()).filter_map(|ordinal| Some((truth.keys[ordinal], expected_born(truth, opened, ordinal, hour)?))).collect();
            assert_eq!(got, want, "hour {hour}: alive keys and their births");
        }
        if expected_refusal(line, previous).is_none() {
            assert_eq!(changed.expect("a change between recorded hours"), expected_changed(&world, &memory, line, previous, hour, &picked), "from {previous} to {hour}");
        }
        if values(&truth.standing_at(hour)) {
            let got = next.expect("next changes at a recorded hour");
            let want = expected_next(&world, line, hour, &picked, &LISTED);
            assert_eq!(got.len(), want.len(), "hour {hour}: keys with a next change");
            for ((got_key, got), (want_key, want)) in got.iter().zip(&want) {
                assert_eq!(got_key, want_key);
                assert!(same_upcoming(got, want), "hour {hour} key {got_key}: {got:?} where {want:?} was due");
            }
        }
        let history = history.expect("one key's history");
        let want = expected_history(&world, line, picked[0], key, low, hour);
        assert!(same_points(&history.points, &want), "history of {key} over {low}..={hour}: {:?} where {want:?} was due", history.points);
    }
}

const LISTED: [Key; 6] = [1_000, 1_000 + 7_919 * 3, 1_000 + 7_919 * 7, 1_000 + 7_919 * 11, 1_000 + 7_919 * 23, 42];

fn reader_at(reader: &Reader, line: &Line, hour: Hour) -> crate::At {
    crate::At { revision: reader.revision(), line: line.id, hour }
}

#[test]
fn a_column_moved_forward_back_or_far_equals_one_reset_at_that_hour() {
    let (world, memory) = world();
    let moving = open_reader(Arc::clone(&memory), Limits::ASSIGNED, wall());
    let line = branch(&moving, 1);
    let generation = Generation::new(0);
    let mut rng = Rng::new(5);
    let mut hour: Hour = 6_100;
    for step in 0..300 {
        hour = match step % 6 {
            0 | 1 | 2 => hour + rng.below(10) as Hour,
            3 => hour - rng.below(10) as Hour,
            4 => rng.hour(0, 15_999),
            _ => hour - rng.below(2_000) as Hour,
        };
        hour = hour.clamp(0, 15_999);
        if stretch_at(&line, hour).is_none() {
            continue;
        }
        for field in [Field::Value(0), Field::Value(2), Field::Value(3), Field::Alive] {
            let fresh = open_reader(Arc::clone(&memory), Limits::ASSIGNED, wall());
            let fresh_line = branch(&fresh, 1);
            let at = reader_at(&moving, &line, hour);
            let mut batch = moving.batch(&generation);
            let moved = batch.column(&at, column(STATE, field), Keys::All);
            let mut answers = batch.run(None);
            let moved = answers.take(moved).expect("a moved column");
            let mut reset_batch = fresh.batch(&generation);
            let reset = reset_batch.column(&reader_at(&fresh, &fresh_line, hour), column(STATE, field), Keys::All);
            let mut reset_answers = reset_batch.run(None);
            let reset = reset_answers.take(reset).expect("a column reset at the hour");
            assert_eq!(moved.standing, reset.standing);
            let (_, stretch) = stretch_at(&line, hour).expect("a recorded hour");
            let truth = world.table(stretch.run, STATE);
            for &key in &truth.keys {
                assert_eq!(moved.values.get(key), reset.values.get(key), "step {step} hour {hour} key {key} {field:?}");
                assert_eq!(moved.values.get(key).into_owned(), expected_cell(truth, field, key, hour));
            }
        }
    }
}

#[test]
fn a_cancelled_or_late_answer_is_never_returned_as_a_reading() {
    let built = build(11, &three_runs(), KEYS, 4, 400);
    let world = built.world;
    let ticks = Ticks::new();
    let mut memory = built.memory;
    memory.ticks = Some((Arc::clone(&ticks), 1_000));
    let memory = Arc::new(memory);
    let reader = open_reader(Arc::clone(&memory), Limits::ASSIGNED, Arc::clone(&ticks) as Arc<dyn Clock>);
    let line = branch(&reader, 1);
    let generation = Generation::new(0);
    let pool = rayon::ThreadPoolBuilder::new().num_threads(1).build().expect("a one-thread pool");
    let columns: Vec<ColumnId> = (0..STATE_KINDS.len() as u16).map(|at| column(STATE, Field::Value(at))).chain([column(STATE, Field::Alive)]).collect();
    let hour = 12_345;
    let (_, stretch) = stretch_at(&line, hour).expect("a recorded hour");
    let truth = world.table(stretch.run, STATE);
    let mut exact = vec![false; columns.len()];
    let mut late = 0;
    for _ in 0..columns.len() + 2 {
        let deadline = ticks.after(2_500);
        let outcome: Vec<Result<bool, Refusal>> = pool.install(|| {
            let mut batch = reader.batch(&generation);
            let slots: Vec<_> = columns.iter().map(|&column| batch.column(&reader_at(&reader, &line, hour), column, Keys::All)).collect();
            let mut answers = batch.run(Some(deadline));
            slots
                .into_iter()
                .zip(&columns)
                .map(|(slot, column)| answers.take(slot).map(|got| truth.keys.iter().all(|&key| got.values.get(key).into_owned() == expected_cell(truth, column.field, key, hour))))
                .collect()
        });
        for (at, result) in outcome.into_iter().enumerate() {
            match result {
                Ok(true) => exact[at] = true,
                Ok(false) => panic!("an answer of {:?} was published that is not the hour's reading", columns[at]),
                Err(Refusal::Late) => late += 1,
                Err(other) => panic!("only Late may stand in for a reading here, not {other:?}"),
            }
        }
        if exact.iter().all(|&done| done) {
            break;
        }
    }
    assert!(late > 0, "a far seek with a tight deadline answers some columns late");
    assert!(exact.iter().all(|&done| done), "the late columns fill in on the following frames");
    let moved = Generation::new(1);
    let mut batch = reader.batch(&moved);
    let slot = batch.column(&reader_at(&reader, &line, 2_000), column(STATE, Field::Value(0)), Keys::All);
    moved.move_to(2);
    assert_eq!(batch.run(None).take(slot).err(), Some(Refusal::Cancelled), "work asked before the generation moved is cancelled");
    let built = build(12, &three_runs(), KEYS, 4, 400);
    let mut memory = built.memory;
    let during = Generation::new(5);
    memory.cancel = Some((2, during.clone(), 6));
    let reader = open_reader(Arc::new(memory), Limits::ASSIGNED, wall());
    let line = branch(&reader, 1);
    let mut batch = reader.batch(&during);
    let slots: Vec<_> = columns.iter().map(|&column| batch.column(&reader_at(&reader, &line, 7_777), column, Keys::All)).collect();
    let mut answers = batch.run(None);
    for slot in slots {
        assert_eq!(answers.take(slot).err(), Some(Refusal::Cancelled), "nothing read while the generation moved is published");
    }
}

#[test]
fn the_cache_stays_under_its_cap() {
    let (_, memory) = world();
    let cap = 96 << 10;
    let reader = open_reader(Arc::clone(&memory), Limits { epoch_cache: cap, materialised: 0 }, wall());
    let line = branch(&reader, 1);
    let generation = Generation::new(0);
    let mut rng = Rng::new(3);
    let columns: Vec<ColumnId> = (0..STATE_KINDS.len() as u16).map(|at| column(STATE, Field::Value(at))).collect();
    let mut largest_lane = 0;
    for _ in 0..200 {
        let hour = rng.hour(0, 15_999);
        let mut batch = reader.batch(&generation);
        let picked = columns[rng.below(columns.len() as u64) as usize];
        let slot = batch.column(&reader_at(&reader, &line, hour), picked, Keys::All);
        let mut answers = batch.run(None);
        let _ = answers.take(slot);
        let memory = reader.memory();
        assert!(memory.cache + memory.directory <= memory.cache_cap, "cache {} + directory {} over the cap {}", memory.cache, memory.directory, memory.cache_cap);
        largest_lane = largest_lane.max(memory.materialised);
        let kept = reader.inner.lanes().columns();
        let support = |held: &ColumnId| held.table == picked.table && (held.field == picked.field || matches!(held.field, Field::Alive | Field::Read));
        assert!(kept.iter().all(support), "only the lanes of the last batch are kept at a cap of 0, the column asked and its table's alive and read lanes: {kept:?}, asked {picked:?}");
    }
    assert!(largest_lane > 0);
}

#[test]
fn logs_births_spans_and_carried_forms_read_as_recorded() {
    let (world, memory) = world();
    let reader = open_reader(Arc::clone(&memory), Limits::ASSIGNED, wall());
    let line = branch(&reader, 1);
    let short = branch(&reader, 2);
    let generation = Generation::new(0);
    let mut rng = Rng::new(17);
    for _ in 0..60 {
        let hour = [rng.hour(0, 5_999), rng.hour(6_000, 8_999), rng.hour(9_500, 15_999)][rng.below(3) as usize];
        let (_, stretch) = stretch_at(&line, hour).expect("a recorded hour");
        let at = reader_at(&reader, &line, hour);
        let mut batch = reader.batch(&generation);
        let log = batch.log(&at, LOG, 0..40);
        let born = batch.born(&line, LOG, (hour - 500)..=hour);
        let spans = batch.spans(&at, SPANS, Keys::All);
        let totals = batch.carried(&at, TOTALS);
        let short_hour = rng.hour(3_000, 4_999);
        let short_totals = batch.carried(&reader_at(&reader, &short, short_hour), TOTALS);
        let mut answers = batch.run(None);

        let log = answers.take(log).expect("a log at a recorded hour");
        let truth = &world.run(stretch.run).log;
        let want: Vec<_> = truth.rows.iter().take(40).filter(|row| row.born <= hour).collect();
        assert_eq!(log.rows.len(), want.len());
        for (index, row) in want.iter().enumerate() {
            let mut cells = truth.cells[row.row as usize * 2..row.row as usize * 2 + 2].to_vec();
            for amendment in truth.amendments.iter().filter(|amendment| amendment.row == row.row && amendment.hour <= hour) {
                cells[usize::from(amendment.column)] = amendment.cell.clone();
            }
            assert_eq!(log.row(index).map(|(held, cells)| (*held, cells.to_vec())), Some((**row, cells)), "log row {} at {hour}", row.row);
        }

        let born = answers.take(born).expect("births on the line");
        for (piece, rows) in &born.stretches {
            let log = &world.run(piece.run).log;
            let low = piece.first.max(hour - 500);
            let high = piece.last.min(hour);
            let want = log.rows.iter().filter(|row| row.born >= low && row.born <= high).map(|row| row.row).collect::<Vec<_>>();
            assert_eq!(rows.clone().collect::<Vec<_>>(), want);
        }

        let spans = answers.take(spans).expect("open spans");
        let form = world.table(stretch.run, TableId::Form(SPANS));
        if values(&form.standing_at(hour)) {
            let want: Vec<(Key, Hour, bool)> = (0..form.keys.len())
                .filter(|&ordinal| form.alive(ordinal, hour))
                .map(|ordinal| {
                    let from = match form.cell(Field::Value(0), ordinal, hour) {
                        Cell::Value(Scalar::Int(from)) => from as Hour,
                        other => panic!("a span's start is a number, not {other:?}"),
                    };
                    let began = form.cell(Field::Value(1), ordinal, hour) == Cell::Value(Scalar::Bool(true)) && from == hour;
                    (form.keys[ordinal], from, began)
                })
                .collect();
            let mut got: Vec<(Key, Hour, bool)> = spans.spans.iter().map(|span| (span.key, span.from, span.began)).collect();
            let mut want = want;
            got.sort_unstable();
            want.sort_unstable();
            assert_eq!(got, want, "open spans at {hour}");
        }

        let totals = answers.take(totals).expect("carried totals");
        let want = expected_totals(&world, &line, hour);
        if let Some(want) = want {
            let Carried::Table { keys, cells, columns } = &totals.body else { panic!("totals are a table") };
            let got: BTreeMap<Key, Vec<Cell<'static>>> = keys.iter().enumerate().map(|(at, &key)| (key, cells[at * columns..(at + 1) * columns].to_vec())).collect();
            assert_eq!(got, want, "totals carried across the join at {hour}");
        }
        assert!(totals.note.is_none());
        let short_totals = answers.take(short_totals).expect("totals on a carried join");
        let form = world.table(RunId(2), TableId::Form(TOTALS));
        if values(&form.standing_at(short_hour)) {
            let Carried::Table { keys, .. } = &short_totals.body else { panic!("totals are a table") };
            let want: BTreeSet<Key> = (0..form.keys.len()).filter(|&ordinal| form.alive(ordinal, short_hour)).map(|ordinal| form.keys[ordinal]).collect();
            assert_eq!(keys.iter().copied().collect::<BTreeSet<_>>(), want, "a join the recorder carried shows the session's own forms");
        }
    }
}

fn own_totals(world: &World, run: RunId, hour: Hour) -> Option<BTreeMap<Key, Vec<Cell<'static>>>> {
    let form = world.table(run, TableId::Form(TOTALS));
    if !values(&form.standing_at(hour)) {
        return None;
    }
    Some((0..form.keys.len()).filter(|&ordinal| form.alive(ordinal, hour)).map(|ordinal| (form.keys[ordinal], vec![form.cell(Field::Value(0), ordinal, hour), form.cell(Field::Value(1), ordinal, hour)])).collect())
}

fn expected_totals(world: &World, line: &Line, hour: Hour) -> Option<BTreeMap<Key, Vec<Cell<'static>>>> {
    let (_, stretch) = stretch_at(line, hour)?;
    let own = own_totals(world, stretch.run, hour)?;
    if stretch.run == RunId(0) {
        return Some(own);
    }
    let mut prior = own_totals(world, RunId(0), 5_999).unwrap_or_default();
    for (key, cells) in own {
        let merged = match prior.get(&key) {
            Some(before) => match (&before[0], &cells[0]) {
                (Cell::Value(Scalar::Int(a)), Cell::Value(Scalar::Int(b))) => vec![Cell::Value(Scalar::Int(a + b)), cells[1].clone()],
                _ => cells,
            },
            None => cells,
        };
        prior.insert(key, merged);
    }
    Some(prior)
}

fn expected_bucket(world: &World, line: &Line, field: Field, key: Key, first: Hour, last: Hour) -> (crate::Summary, u32) {
    let mut summary = crate::Summary::default();
    let mut gap = 0;
    for hour in first..=last {
        match stretch_at(line, hour) {
            None => gap += 1,
            Some((_, stretch)) => {
                let truth = world.table(stretch.run, STATE);
                match truth.ordinal(key) {
                    Some(ordinal) => summary.merge(&observe(truth, field, ordinal, hour..=hour)),
                    None => summary.add(recording_format::State::Absent, 0, 1),
                }
            }
        }
    }
    (summary, gap)
}

#[test]
fn a_chart_window_is_assembled_exactly_from_stored_levels_and_the_epochs_at_its_edges() {
    let (world, memory) = world();
    let reader = open_reader(Arc::clone(&memory), Limits::ASSIGNED, wall());
    let line = branch(&reader, 1);
    let generation = Generation::new(0);
    let mut rng = Rng::new(23);
    for round in 0..12 {
        let low = rng.hour(-50, 12_000);
        let high = if round == 0 { 15_999 } else { low + rng.hour(10, 4_000) };
        let buckets = 1 + rng.below(90) as u32;
        let field = Field::Value([0, 1, 3, 4][rng.below(4) as usize]);
        let mut batch = reader.batch(&generation);
        let all = batch.window(&line, column(STATE, field), Keys::All, low..=high, buckets);
        let listed = batch.window(&line, column(STATE, field), Keys::Listed(&LISTED), low..=high, buckets);
        let mut answers = batch.run(None);
        for got in [answers.take(all).expect("a window of every key"), answers.take(listed).expect("a window of listed keys")] {
            assert_eq!(got.buckets, buckets);
            for (index, &key) in got.keys.iter().enumerate() {
                let row = got.of_key(index);
                assert_eq!(row.len(), buckets as usize);
                assert_eq!((row[0].first, row[row.len() - 1].last), (low, high), "the buckets are the hours asked");
                for pair in row.windows(2) {
                    assert_eq!(pair[0].last + 1, pair[1].first, "buckets are contiguous");
                }
                for bucket in row {
                    assert!(bucket.summary.values.is_none_or(|values| [values.first, values.last, values.min, values.max].iter().all(|&value| value != i64::MIN)), "a none value never reaches a bucket as a number");
                    let (summary, gap) = expected_bucket(&world, &line, field, key, bucket.first, bucket.last);
                    assert_eq!((bucket.summary, bucket.gap, bucket.beyond), (summary, gap, 0), "key {key} bucket {}..={}", bucket.first, bucket.last);
                }
            }
        }
    }
}

#[test]
fn rows_at_an_hour_hold_the_live_keys_and_name_every_standing() {
    let table = replay_data::rows::TableId::ALL
        .into_iter()
        .find(|table| {
            let schema = table.schema();
            schema.len() >= 2
                && schema.iter().all(|&kind| {
                    matches!(crate::source::kind_of(kind), crate::Kind::U8 | crate::Kind::U16 | crate::Kind::U32 | crate::Kind::I32 | crate::Kind::U64 | crate::Kind::I64 | crate::Kind::Bool)
                })
        })
        .expect("a recorded table of plain numbers");
    let kinds: Vec<crate::Kind> = table.schema().iter().map(|&kind| crate::source::kind_of(kind)).collect();
    let id = TableId::from(table);
    let setup = fixture::Setup { state: id, kinds, owner: None, tiny: true, capture: replay_data::scope::CaptureMode::Map };
    let built = build_with(31, &three_runs(), KEYS, 4, 400, &setup);
    let world = built.world;
    let reader = open_reader(Arc::new(built.memory), Limits::ASSIGNED, wall());
    let line = branch(&reader, 1);
    let generation = Generation::new(0);
    let mut rng = Rng::new(41);
    for _ in 0..80 {
        let hour = [rng.hour(0, 5_999), rng.hour(6_000, 8_999), rng.hour(9_500, 15_999)][rng.below(3) as usize];
        let (_, stretch) = stretch_at(&line, hour).expect("a recorded hour");
        let truth = world.table(stretch.run, id);
        let mut batch = reader.batch(&generation);
        let slot = batch.rows(&reader_at(&reader, &line, hour), &[id]);
        let rows = batch.run(None).take(slot).expect("rows at a recorded hour");
        assert_eq!(rows.at_hour(), hour);
        let view = &*rows.frame().tables[table.index()];
        match truth.standing_at(hour) {
            Standing::Complete | Standing::Truncated { .. } => {
                let held = match view {
                    TableView::Complete(rows) | TableView::Truncated { rows, .. } => rows,
                    other => panic!("hour {hour}: a recorded table reads as rows, not {other:?}"),
                };
                let truncated = matches!(truth.standing_at(hour), Standing::Truncated { .. });
                let live: Vec<Key> = (0..truth.keys.len())
                    .filter(|&ordinal| truth.alive(ordinal, hour))
                    .filter(|&ordinal| !truncated || truth.cell(Field::Read, ordinal, hour) == Cell::Value(Scalar::Bool(true)))
                    .map(|ordinal| truth.keys[ordinal])
                    .collect();
                assert_eq!(held.len(), live.len(), "hour {hour}: one row per live key");
                assert!(live.iter().all(|&key| held.contains_key(key)));
            }
            Standing::NotRecorded(_) => assert_eq!(view, &TableView::NotRecorded { mode: replay_data::scope::CaptureMode::Map }, "hour {hour}: the table's own capture mode"),
            Standing::Unavailable(reason) | Standing::Withheld(reason) => assert_eq!(view, &TableView::Unavailable { reason: reason.to_string() }),
        }
    }
}

fn written<'a>(cell: &'a Cell<'static>) -> Option<recording_format::Cell<'a>> {
    use recording_format::{Cell as Written, Value as Number};
    Some(match cell {
        Cell::Value(Scalar::Int(value)) => Written::Value(Number::Number(*value)),
        Cell::Value(Scalar::Uint(value)) => Written::Value(Number::Number(*value as i64)),
        Cell::Value(Scalar::Bool(value)) => Written::Value(Number::Number(i64::from(*value))),
        Cell::Value(Scalar::Bytes(bytes)) => Written::Value(Number::Bytes(bytes.as_ref())),
        Cell::Missing(reason) => Written::Missing(*reason),
        Cell::Unrecorded => Written::Unrecorded,
        Cell::Absent => return None,
    })
}

fn check_window(reader: &Reader, truth: &TableTruth, table: TableId, through: Hour) {
    let line = reader.line(0, &Choices::default()).expect("the one session's line");
    let generation = Generation::new(0);
    for (buckets, field) in [(1, 0u16), (7, 0), (13, 1), (300, 1)] {
        let mut batch = reader.batch(&generation);
        let slot = batch.window(&line, column(table, Field::Value(field)), Keys::All, 0..=through, buckets);
        let got = batch.run(None).take(slot).expect("a window of the written file");
        for (index, &key) in got.keys.iter().enumerate() {
            let ordinal = truth.ordinal(key).expect("a written key");
            for bucket in got.of_key(index) {
                let want = observe(truth, Field::Value(field), ordinal, bucket.first..=bucket.last);
                assert_eq!(bucket.summary, want, "through {through}: key {key} bucket {}..={}", bucket.first, bucket.last);
                assert_eq!((bucket.gap, bucket.beyond), (0, 0));
            }
        }
    }
}

struct WrittenFile {
    truth: TableTruth,
    bytes: Vec<u8>,
    partial: Vec<u8>,
    logged: Vec<(Hour, Key, i64)>,
    identities: recording_format::FactTable,
}

const WRITTEN_KINDS: [crate::Kind; 3] = [crate::Kind::I64, crate::Kind::I64, crate::Kind::Bytes];

fn write_state_file(first: Hour, last: Hour, middle: Hour, rules: recording_format::CloseRules) -> WrittenFile {
    use recording_format::{Candidate, Capture, Class, ColumnKind, Evidence as Written, Fact, FactTable, FileWriter, Refresh, RunStart, StartReason, TableSpec};
    let mut rng = Rng::new(51);
    let kinds = WRITTEN_KINDS;
    let truth = fixture::generate_table(&mut rng, first, last, &fixture::Shape { kinds: &kinds, keys: 20, owner: None, truncatable: true, plain: false, tiny: false, churn: 30 });
    let table = STATE;
    let run = RunId(0);
    let texts = ["", "the game had none", "out of reach", "not visible", "not recorded in this stretch", "the game had no such list"];
    let identities = FactTable { columns: vec!["tag".to_owned(), "colour".to_owned()], rows: vec![(7, vec![Fact::Text("ABC".to_owned()), Fact::Number(3)]), (9, vec![Fact::None, Fact::Bytes(vec![1, 2])])] };
    let mut writer = FileWriter::create(Vec::new()).expect("a file in memory").with_rules(rules);
    writer.fact_table("identities", &identities).expect("a fact table");
    writer.fact("names", 7, &[4, 5, 6]).expect("a raw fact pack");
    let candidates = vec![Candidate { parent: RunId(5), hour: 0, evidence: Written::Unconfirmed }];
    let (index, log_index) = {
        let started = writer.begin_run(run, RunStart { first, reason: StartReason::Start, join: None, candidates }).expect("a run begins");
        for text in texts {
            started.lexicon().id(text);
        }
        let spec = TableSpec::state(table, Refresh::Hourly, true, &[(ColumnKind::Number, Class::Hourly), (ColumnKind::Number, Class::Hourly), (ColumnKind::Bytes, Class::Rare)])
            .summarise(&[0, 1])
            .owned_by(1)
            .captured(Capture::Map);
        (started.declare(spec), started.declare(TableSpec::log(LOG, &[ColumnKind::Number])))
    };
    let mut logged: Vec<(Hour, Key, i64)> = Vec::new();
    let mut partial = None;
    for hour in first..=last {
        let held = writer.run(run).expect("the run is open");
        let standing = truth.standing.iter().find(|(at, _)| *at == hour).map(|(_, standing)| standing.clone());
        let standing = standing.map(|standing| {
            let mut id = |text: &str| held.lexicon().id(text);
            match standing {
                Standing::Complete => recording_format::Standing::Complete,
                Standing::Truncated { missing } => recording_format::Standing::Truncated { missing },
                Standing::Unavailable(reason) => recording_format::Standing::Unavailable(id(&reason)),
                Standing::NotRecorded(reason) => recording_format::Standing::NotRecorded(id(&reason)),
                Standing::Withheld(reason) => recording_format::Standing::Withheld(id(&reason)),
            }
        });
        let state = held.state(index).expect("the declared table");
        if let Some(standing) = standing {
            state.standing(standing);
        }
        for ordinal in 0..truth.keys.len() {
            let key = truth.keys[ordinal];
            let at = |field: Field| truth.points[&field][ordinal].iter().find(|(when, _)| *when == hour).map(|(_, cell)| cell.clone());
            let born = match at(Field::Alive) {
                Some(Cell::Absent) => {
                    if let Some(held) = state.ordinal(key) {
                        state.died(held);
                    }
                    continue;
                }
                Some(_) => Some(state.born(key)),
                None => None,
            };
            let Some(held) = born.or_else(|| state.ordinal(key).filter(|&held| state.is_alive(held))) else { continue };
            for field in 0..kinds.len() as u16 {
                if let Some(cell) = at(Field::Value(field))
                    && let Some(cell) = written(&cell)
                {
                    state.set(held, field, cell);
                }
            }
            if let Some(Cell::Value(Scalar::Bool(read))) = at(Field::Read) {
                state.read(held, read);
            }
        }
        let log = writer.run(run).expect("the run is open").log(log_index).expect("the declared log");
        log.standing(recording_format::Standing::Complete);
        for born in 0..i64::from(hour % 7) {
            let (key, value) = (Key::from(logged.len() as u64 * 3), i64::from(hour) * 10 + born);
            assert_eq!(log.born(key, &[recording_format::Cell::number(value)]), logged.len() as u64, "rows are numbered by birth");
            logged.push((hour, key, value));
        }
        writer.end_hour(run, hour).expect("an hour ends");
        if hour % 700 == 0 {
            writer.commit().expect("a commit");
        }
        if hour == middle {
            writer.commit().expect("a commit inside open epochs and an unfinished bucket");
            partial = Some(writer.sink().clone());
        }
    }
    writer.finish_run(run).expect("the run finishes");
    WrittenFile { truth, bytes: writer.into_sink(), partial: partial.expect("a mid-run copy"), logged, identities }
}

#[test]
fn a_file_the_format_wrote_reads_back_through_the_reader_as_written() {
    let (first, last) = (0, 3_000);
    let middle = 1_700;
    let kinds = WRITTEN_KINDS;
    let table = STATE;
    let WrittenFile { truth, bytes, partial, logged, identities } = write_state_file(first, last, middle, recording_format::CloseRules::START);
    let unfinished = Reader::open(Arc::new(partial), Limits::ASSIGNED).expect("the reader opens a file part way");
    let line = unfinished.line(0, &Choices::default()).expect("the unfinished session's line");
    assert_eq!(unfinished.frontier(&line), crate::Frontier { through: middle, live: true }, "the frontier is the last committed hour");
    check_window(&unfinished, &truth, table, middle);
    let reader = Reader::open(Arc::new(bytes), Limits::ASSIGNED).expect("the reader opens the format's own file");
    check_window(&reader, &truth, table, last);
    assert_eq!(reader.facts().table("identities"), Some(&identities));
    assert_eq!(reader.facts().raw("names"), Some((7, &[4u8, 5, 6][..])));
    let candidates: Vec<(RunId, Hour, crate::Evidence)> = reader.branches().runs[0].candidates.iter().map(|candidate| (candidate.run, candidate.hour, candidate.evidence)).collect();
    assert_eq!(candidates, vec![(RunId(5), 0, crate::Evidence::Unconfirmed)]);
    let line = reader.line(0, &Choices::default()).expect("the one session's line");
    let generation = Generation::new(0);
    let mut probe = Rng::new(52);
    for _ in 0..300 {
        let hour = probe.hour(first, last);
        let at = reader_at(&reader, &line, hour);
        let mut batch = reader.batch(&generation);
        let slots: Vec<_> = (0..kinds.len() as u16).map(|field| batch.column(&at, column(table, Field::Value(field)), Keys::All)).collect();
        let alive = batch.alive(&at, table, Keys::All);
        let owner = (0..truth.keys.len()).find_map(|ordinal| match truth.cell(Field::Value(1), ordinal, hour) {
            Cell::Value(Scalar::Int(value)) if value >= 0 && truth.alive(ordinal, hour) => Some(value),
            _ => None,
        });
        let owned = owner.map(|owner| batch.alive(&at, table, Keys::Owned(CountryId(owner as u32))));
        let mut answers = batch.run(None);
        for (field, slot) in slots.into_iter().enumerate() {
            let got = answers.take(slot).expect("a column of the written file");
            assert_eq!(got.standing, truth.standing_at(hour), "hour {hour} standing");
            for &key in &truth.keys {
                assert_eq!(got.values.get(key).into_owned(), expected_cell(&truth, Field::Value(field as u16), key, hour), "hour {hour} key {key} field {field}");
            }
        }
        if values(&truth.standing_at(hour)) {
            let alive = answers.take(alive).expect("alive keys of the written file");
            let got: BTreeMap<Key, Born> = alive.keys.iter().collect();
            let want: BTreeMap<Key, Born> = (0..truth.keys.len()).filter_map(|ordinal| Some((truth.keys[ordinal], expected_born(&truth, first, ordinal, hour)?))).collect();
            assert_eq!(got, want, "hour {hour}: alive keys and the hours they were born");
            if let (Some(owner), Some(owned)) = (owner, owned) {
                let owned = answers.take(owned).expect("keys by owner");
                let got: BTreeSet<Key> = owned.keys.iter().map(|(key, _)| key).collect();
                let want: BTreeSet<Key> = (0..truth.keys.len())
                    .filter(|&ordinal| truth.alive(ordinal, hour) && truth.cell(Field::Value(1), ordinal, hour) == Cell::Value(Scalar::Int(owner)))
                    .map(|ordinal| truth.keys[ordinal])
                    .collect();
                assert_eq!(got, want, "hour {hour}: keys owned by {owner}");
            }
        }
        let since = probe.hour(first, hour);
        let low = logged.partition_point(|&(born, ..)| born < since) as u64;
        let high = logged.partition_point(|&(born, ..)| born <= hour) as u64;
        let mut batch = reader.batch(&generation);
        let born = batch.born(&line, LOG, since..=hour);
        let windows = [high.saturating_sub(30)..high + 5, 4_090..4_100, low..low + 3];
        let slots: Vec<_> = windows.iter().map(|rows| batch.log(&at, LOG, rows.clone())).collect();
        let mut answers = batch.run(None);
        let born = answers.take(born).expect("births of the written log");
        assert_eq!(born.stretches.iter().map(|(_, rows)| rows.clone()).collect::<Vec<_>>(), vec![low..high], "hour {hour}: rows born from hour {since}");
        for (rows, slot) in windows.into_iter().zip(slots) {
            let got = answers.take(slot).expect("a window of the written log");
            let want: Vec<(u64, Key, Hour, Cell<'static>)> =
                rows.clone().filter_map(|row| logged.get(row as usize).filter(|(born, ..)| *born <= hour).map(|&(born, key, value)| (row, key, born, Cell::Value(Scalar::Int(value))))).collect();
            let got: Vec<(u64, Key, Hour, Cell<'static>)> = got.rows.iter().zip(&got.cells).map(|(row, cell)| (row.row, row.key, row.born, cell.clone())).collect();
            assert_eq!(got, want, "hour {hour}: log rows {rows:?}");
        }
    }
    assert!(logged.len() > 2 * recording_format::writer::LOG_BLOCK_ROWS, "the log spans more than two blocks");
}
#[test]
fn a_column_moved_forward_hour_by_hour_through_its_epochs_decodes_each_change_once_and_equals_a_reset() {
    let (first, last) = (0, 3_000);
    let rule = recording_format::CloseRule { ceiling: 240, ..recording_format::CloseRule::START };
    let written = write_state_file(first, last, 1_700, recording_format::CloseRules { hourly: rule, daily: rule, rare: rule });
    let truth = &written.truth;
    let shared: Arc<dyn crate::ReadAt + Send + Sync> = Arc::new(written.bytes.clone());
    let format = recording_format::RecordingFile::open(Arc::clone(&shared)).expect("the format opens its own file");
    let dir = format.run_dir(RunId(0)).expect("the run's directory");
    let at_table = dir.tables.iter().position(|table| table.spec.table == STATE).expect("the written table");
    let generation = Generation::new(0);
    for field in [Field::Value(0), Field::Value(2), Field::Alive] {
        let reader = Reader::open(Arc::clone(&shared), Limits::ASSIGNED).expect("the reader opens the file");
        let line = reader.line(0, &Choices::default()).expect("the one session's line");
        let mut served: BTreeMap<Field, (Hour, Hour)> = BTreeMap::new();
        let mut entered = 0;
        for hour in first..=last {
            let standing = truth.standing_at(hour);
            if !values(&standing) {
                continue;
            }
            let mut needed = vec![field];
            if matches!(standing, Standing::Truncated { .. }) {
                needed.push(Field::Read);
            }
            let mut want = 0;
            for &needed in &needed {
                let at_column = dir.tables[at_table].spec.column(needed).expect("a written column");
                let entry = format.epoch_entry(&dir, at_table, at_column, hour).expect("a readable directory").expect("an epoch holds every recorded hour");
                let epoch = format.epoch(&entry, 0..u32::MAX).expect("a readable epoch");
                let after = match served.get(&needed) {
                    Some(&(held, before)) if held == entry.first => before,
                    _ => {
                        entered += usize::from(needed == field);
                        entry.first
                    }
                };
                want += epoch.changes.hours.iter().filter(|&&at| after < at && at <= hour).count() as u64;
                served.insert(needed, (entry.first, hour));
            }
            let before = crate::counts::now();
            let mut batch = reader.batch(&generation);
            let slot = batch.column(&reader_at(&reader, &line, hour), column(STATE, field), Keys::All);
            let moved = batch.run(None).take(slot).expect("a column moved forward");
            let spent = crate::counts::now() - before;
            assert_eq!(spent.decoded, want, "hour {hour} {field:?}: only the changes since the last asked hour are decoded");
            let fresh = Reader::open(Arc::clone(&shared), Limits::ASSIGNED).expect("the reader opens the file");
            let fresh_line = fresh.line(0, &Choices::default()).expect("the one session's line");
            let mut batch = fresh.batch(&generation);
            let slot = batch.column(&reader_at(&fresh, &fresh_line, hour), column(STATE, field), Keys::All);
            let reset = batch.run(None).take(slot).expect("a column reset at the hour");
            assert_eq!(moved.standing, reset.standing);
            for &key in &truth.keys {
                assert_eq!(moved.values.get(key), reset.values.get(key), "hour {hour} key {key} {field:?}");
                assert_eq!(moved.values.get(key).into_owned(), expected_cell(truth, field, key, hour), "hour {hour} key {key} {field:?}");
            }
        }
        assert!(entered >= 3, "{field:?}: the walk crosses several epochs ({entered})");
    }
}

#[test]
fn an_optional_value_that_is_none_is_missing_and_never_a_number() {
    use recording_format::{Cell as Written, Value as Number};
    for (kind, cell) in [
        (crate::Kind::OptionalI32, Written::Value(Number::Number(recording_format::cell::OPTIONAL_NONE))),
        (crate::Kind::OptionalU32, Written::Value(Number::Number(recording_format::cell::OPTIONAL_NONE))),
        (crate::Kind::OptionalI64, Written::Value(Number::Bytes(&[]))),
        (crate::Kind::OptionalI64, Written::Missing(recording_format::cell::NONE)),
        (crate::Kind::OptionalU64, Written::Missing(recording_format::cell::NONE)),
    ] {
        let mut plane = crate::source::Plane::new(kind);
        crate::file::Convert { kind, alive: false, run_first: 0 }.plane(&mut plane, cell).expect("a none value reads");
        assert_eq!(plane.cell(0), Cell::Missing(crate::NONE_REASON), "{kind:?}: none is missing");
    }
    let mut plane = crate::source::Plane::new(crate::Kind::OptionalI32);
    crate::file::Convert { kind: crate::Kind::OptionalI32, alive: false, run_first: 0 }.plane(&mut plane, Written::Value(Number::Number(-4))).expect("a value reads");
    assert_eq!(plane.cell(0), Cell::Value(Scalar::Int(-4)));
    for (kind, cell, want) in [
        (crate::Kind::OptionalI64, Written::Value(Number::Number(i64::MIN)), Scalar::Int(i64::MIN)),
        (crate::Kind::OptionalU64, Written::Value(Number::Number(-1)), Scalar::Uint(u64::MAX)),
        (crate::Kind::OptionalI64, Written::Value(Number::Bytes(&(-9i64).to_le_bytes())), Scalar::Int(-9)),
    ] {
        let mut plane = crate::source::Plane::new(kind);
        crate::file::Convert { kind, alive: false, run_first: 0 }.plane(&mut plane, cell).expect("a 64-bit optional value reads");
        assert_eq!(plane.cell(0), Cell::Value(want), "{kind:?}: a stored number is a value, whatever its bits");
    }
    let (_, memory) = world();
    let reader = open_reader(memory, Limits::ASSIGNED, wall());
    assert_eq!(reader.text(RunId(0), crate::NONE_REASON), Some(crate::NONE_TEXT));
}

#[test]
fn an_epoch_handed_over_whole_reads_as_its_cells_read_one_by_one() {
    use recording_format::EpochSink;
    let written = [(0u8, 5i64), (0, recording_format::cell::OPTIONAL_NONE), (0, -1), (1, 2), (2, 0), (3, 0), (0, 0)];
    let (states, numbers): (Vec<u8>, Vec<i64>) = written.iter().copied().unzip();
    let ordinals: Vec<u32> = (0..written.len() as u32).collect();
    for kind in [crate::Kind::OptionalI32, crate::Kind::OptionalU32, crate::Kind::I32, crate::Kind::U8, crate::Kind::I64, crate::Kind::OptionalU64] {
        let convert = || crate::file::Convert { kind, alive: false, run_first: 0 };
        let mut sink = crate::file::Sink { convert: convert(), epoch: None };
        sink.begin(recording_format::ColumnKind::Number, 0, 1, written.len(), written.len()).expect("an epoch begins");
        sink.snapshot_numbers(&states, &numbers).expect("a snapshot reads whole");
        sink.numbers(1, &ordinals, &states, &numbers).expect("a change run reads whole");
        let epoch = sink.epoch.expect("the epoch");
        let mut one = crate::source::Plane::new(kind);
        for &(state, number) in &written {
            convert().plane(&mut one, recording_format::number_cell(state, number)).expect("a cell reads alone");
        }
        assert_eq!(epoch.snapshot, one, "{kind:?}: a snapshot read whole equals one read cell by cell");
        for at in 0..written.len() {
            assert_eq!(epoch.changes.cell(kind, at), one.cell(at), "{kind:?}: change {at} read whole equals the cell read alone");
            assert_eq!(epoch.changes.words.get(at), one.words.get(at), "{kind:?}: change {at} holds the word the cell read alone holds");
        }
    }
    let mut sink = crate::file::Sink { convert: crate::file::Convert { kind: crate::Kind::Bytes, alive: false, run_first: 0 }, epoch: None };
    sink.begin(recording_format::ColumnKind::Bytes, 0, 1, 5, 0).expect("an epoch begins");
    sink.snapshot(0, recording_format::Cell::Value(recording_format::Value::Bytes(b"ab"))).expect("a value reads");
    sink.snapshot_absent(1, 3).expect("absent keys read whole");
    sink.snapshot(4, recording_format::Cell::Value(recording_format::Value::Bytes(b"c"))).expect("a value reads");
    let mut one = crate::source::Plane::new(crate::Kind::Bytes);
    for cell in [recording_format::Cell::Value(recording_format::Value::Bytes(b"ab")), recording_format::Cell::Absent, recording_format::Cell::Absent, recording_format::Cell::Absent, recording_format::Cell::Value(recording_format::Value::Bytes(b"c"))] {
        crate::file::Convert { kind: crate::Kind::Bytes, alive: false, run_first: 0 }.plane(&mut one, cell).expect("a cell reads alone");
    }
    assert_eq!(sink.epoch.expect("the epoch").snapshot, one, "absent keys read whole equal absent keys read one by one");
}

#[test]
fn a_negative_alive_value_refuses_its_table_as_damaged() {
    use recording_format::EpochSink;
    let mut sink = crate::file::Sink { convert: crate::file::Convert { kind: crate::Kind::I32, alive: true, run_first: 0 }, epoch: None };
    sink.begin(recording_format::ColumnKind::Number, 0, 0, 2, 0).expect("an epoch begins");
    sink.snapshot(0, recording_format::Cell::number(1)).expect("a birth reads");
    let error = sink.snapshot(1, recording_format::Cell::number(-3)).err().expect("a negative alive value is damage");
    assert!(matches!(error, recording_format::Refused::Damaged { .. }), "{error}");
}

#[test]
fn hours_before_a_table_was_declared_count_absent_in_a_window() {
    use recording_format::{Class, ColumnKind, FileWriter, Refresh, RunStart, StartReason, TableSpec};
    let mut rng = Rng::new(61);
    let (first, declared, last) = (0, 500, 1_200);
    let kinds = [crate::Kind::I64];
    let mut truth = fixture::generate_table(&mut rng, declared, last, &fixture::Shape { kinds: &kinds, keys: 6, owner: None, truncatable: false, plain: false, tiny: false, churn: 40 });
    truth.standing.clear();
    let table = STATE;
    let run = RunId(0);
    let mut writer = FileWriter::create(Vec::new()).expect("a file in memory");
    {
        let started = writer.begin_run(run, RunStart { first, reason: StartReason::Start, join: None, candidates: Vec::new() }).expect("a run begins");
        for text in ["", "the game had none", "out of reach", "not visible"] {
            started.lexicon().id(text);
        }
    }
    let mut index = None;
    for hour in first..=last {
        if hour == declared {
            let spec = TableSpec::state(table, Refresh::Hourly, false, &[(ColumnKind::Number, Class::Hourly)]).summarise(&[0]);
            index = Some(writer.run(run).expect("the run is open").declare(spec));
        }
        if let Some(index) = index {
            let state = writer.run(run).expect("the run is open").state(index).expect("the declared table");
            for ordinal in 0..truth.keys.len() {
                let key = truth.keys[ordinal];
                let at = |field: Field| truth.points[&field][ordinal].iter().find(|(when, _)| *when == hour).map(|(_, cell)| cell.clone());
                let born = match at(Field::Alive) {
                    Some(Cell::Absent) => {
                        if let Some(held) = state.ordinal(key) {
                            state.died(held);
                        }
                        continue;
                    }
                    Some(_) => Some(state.born(key)),
                    None => None,
                };
                let Some(held) = born.or_else(|| state.ordinal(key).filter(|&held| state.is_alive(held))) else { continue };
                if let Some(cell) = at(Field::Value(0))
                    && let Some(cell) = written(&cell)
                {
                    state.set(held, 0, cell);
                }
            }
        }
        writer.end_hour(run, hour).expect("an hour ends");
    }
    writer.finish_run(run).expect("the run finishes");
    let reader = Reader::open(Arc::new(writer.into_sink()), Limits::ASSIGNED).expect("the reader opens the file");
    let line = reader.line(0, &Choices::default()).expect("the session's line");
    let generation = Generation::new(0);
    for (low, high, buckets) in [(first, last, 5), (first, last, 37), (first, 400, 3), (450, 560, 11)] {
        let mut batch = reader.batch(&generation);
        let slot = batch.window(&line, column(table, Field::Value(0)), Keys::Listed(&truth.keys), low..=high, buckets);
        let got = batch.run(None).take(slot).expect("a window over hours before the table existed is answered");
        for (index, &key) in got.keys.iter().enumerate() {
            let ordinal = truth.ordinal(key).expect("a written key");
            for bucket in got.of_key(index) {
                assert_eq!(bucket.summary, observe(&truth, Field::Value(0), ordinal, bucket.first..=bucket.last), "key {key} bucket {}..={}", bucket.first, bucket.last);
                if bucket.last < declared {
                    assert_eq!(bucket.summary.absent as Hour, bucket.last - bucket.first + 1, "hours before the table are absent");
                }
            }
        }
    }
}
fn quiet_hours(world: &World, memory: &Memory, wanted: ColumnId, span: Hour) -> Hour {
    let truth = world.table(RunId(0), STATE);
    (100..5_000)
        .find(|&first| {
            memory.epoch_first(RunId(0), wanted, first).is_some()
                && memory.epoch_first(RunId(0), wanted, first) == memory.epoch_first(RunId(0), wanted, first + span)
                && (first..=first + span).all(|hour| truth.standing_at(hour) == Standing::Complete)
        })
        .expect("an epoch of a complete stretch long enough to walk")
}

#[test]
fn a_held_answer_never_changes_when_its_column_moves_on() {
    let (world, memory) = world();
    let reader = open_reader(Arc::clone(&memory), Limits::ASSIGNED, wall());
    let line = branch(&reader, 1);
    let generation = Generation::new(0);
    let wanted = column(STATE, Field::Value(0));
    let first = quiet_hours(&world, &memory, wanted, 12);
    let truth = world.table(RunId(0), STATE);
    let mut held = Vec::new();
    for hour in first..=first + 12 {
        let mut batch = reader.batch(&generation);
        let slot = batch.column(&reader_at(&reader, &line, hour), wanted, Keys::All);
        let got = batch.run(None).take(slot).expect("a resident column");
        held.push((hour, got));
        for (at, answer) in &held {
            for &key in &truth.keys {
                assert_eq!(answer.values.get(key).into_owned(), expected_cell(truth, wanted.field, key, *at), "an answer of hour {at} still held at hour {hour}");
            }
        }
    }
}

#[test]
fn a_resident_batch_allocates_nothing_copies_nothing_and_takes_three_locks() {
    let (world, memory) = world();
    let reader = open_reader(Arc::clone(&memory), Limits::ASSIGNED, wall());
    let line = branch(&reader, 1);
    let generation = Generation::new(0);
    let wanted = column(STATE, Field::Value(0));
    let first = quiet_hours(&world, &memory, wanted, 24);
    let truth = world.table(RunId(0), STATE);
    let mut held: Option<crate::ColumnAt<'_>> = None;
    fn ask<'r>(reader: &'r Reader, generation: &Generation, line: &Line, wanted: ColumnId, hour: Hour, held: &mut Option<crate::ColumnAt<'r>>) {
        let mut batch = reader.batch(generation);
        let slot = batch.column(&reader_at(reader, line, hour), wanted, Keys::All);
        let mut answers = batch.run(None);
        *held = Some(answers.take(slot).expect("a resident column"));
    }
    for _ in 0..2 {
        for hour in first..=first + 24 {
            ask(&reader, &generation, &line, wanted, hour, &mut held);
        }
    }
    ask(&reader, &generation, &line, wanted, first, &mut held);
    ask(&reader, &generation, &line, wanted, first + 1, &mut held);
    for hour in first + 2..=first + 24 {
        let before = crate::counts::now();
        ask(&reader, &generation, &line, wanted, hour, &mut held);
        let spent = crate::counts::now() - before;
        assert_eq!(spent.allocations, 0, "hour {hour}: a resident batch allocates nothing");
        assert_eq!(spent.copies, 0, "hour {hour}: no plane is copied while the last answer is held");
        assert_eq!(spent.resets, 0, "hour {hour}: a forward move inside an epoch only applies changes");
        assert_eq!(spent.locks, 3, "hour {hour}: one shared read of the cache and two short takes of the lanes");
        let answer = held.as_ref().expect("an answer");
        for &key in &truth.keys {
            assert_eq!(answer.values.get(key).into_owned(), expected_cell(truth, wanted.field, key, hour));
        }
    }
}