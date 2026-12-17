mod fixture;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use fixture::{
    LOG, Memory, NOT_SEEDED, OWNER, Rng, SEEDED, SEEDED_TABLE, SPANS, STATE, STATE_KINDS, TOTALS, TableTruth, Ticks, UNSEEDED, UNSEEDED_TABLE, World, build, build_with, column, three_runs,
};
use replay_frame::frame::{TableView, Tables};

use crate::clock::{Clock, Wall};
use crate::source::{Mark, Marks, Refresh, Source, kind_of};
use crate::threads::Threads;
use crate::{
    Born, Carried, Cell, Changed, Choices, ColumnId, CountryId, Field, Generation, Hour, Interest, Key, Keys, Kind, Limits, Line, LogRow, Moves, Place, Point, Reader, Refusal,
    RunId, Sampled, Scalar, Standing, Stretch, TableId, Upcoming, Why,
};

const KEYS: usize = 24;

#[derive(Clone)]
struct Mode {
    threads: Threads,
    inline: usize,
}

thread_local! {
    static MODE: RefCell<Mode> = const { RefCell::new(Mode { threads: Threads::Global, inline: crate::batch::INLINE_LANES }) };
}

fn modes() -> Vec<Mode> {
    let pool = rayon::ThreadPoolBuilder::new().num_threads(2).build().expect("a two-thread pool");
    vec![
        Mode { threads: Threads::Global, inline: crate::batch::INLINE_LANES },
        Mode { threads: Threads::Pool(Arc::new(pool)), inline: 0 },
        Mode { threads: Threads::Inline, inline: 0 },
    ]
}

fn in_modes(modes: Vec<Mode>, body: fn()) {
    for mode in modes {
        MODE.with(|held| *held.borrow_mut() = mode);
        body();
    }
}

fn in_every_mode(body: fn()) {
    in_modes(modes(), body);
}

fn moded(mut reader: Reader) -> Reader {
    let mode = MODE.with(|held| held.borrow().clone());
    let inner = Arc::get_mut(&mut reader.inner).expect("a reader no one else holds yet");
    inner.threads = mode.threads;
    inner.inline = mode.inline;
    reader
}

fn open_reader(memory: Arc<Memory>, limits: Limits, clock: Arc<dyn Clock>) -> Reader {
    moded(Reader::with(memory as Arc<dyn Source>, limits, clock))
}

fn open_file(bytes: Vec<u8>) -> Result<Reader, crate::Refused> {
    Reader::open(Arc::new(bytes), Limits::ASSIGNED).map(moded)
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

fn runs_of(hours: impl Iterator<Item = Hour>) -> Vec<(Hour, Hour)> {
    let mut runs: Vec<(Hour, Hour)> = Vec::new();
    for hour in hours {
        match runs.last_mut() {
            Some((_, end)) if *end + 1 == hour => *end = hour,
            _ => runs.push((hour, hour)),
        }
    }
    runs
}

fn expected_lifetimes(world: &World, line: &Line, low: Hour, high: Hour) -> crate::Lifetimes {
    let mut stretches = Vec::new();
    for stretch in line.stretches.iter() {
        let (first, last) = (stretch.first.max(low), stretch.last.min(high));
        if first > last {
            continue;
        }
        let truth = world.table(stretch.run, STATE);
        let complete = |hour: Hour| truth.standing_at(hour) == Standing::Complete;
        let unknown = runs_of((first..=last).filter(|&hour| !complete(hour)));
        let keys = (0..truth.keys.len())
            .map(|ordinal| (truth.keys[ordinal], runs_of((first..=last).filter(|&hour| complete(hour) && truth.alive(ordinal, hour)))))
            .filter(|(_, spans)| !spans.is_empty())
            .collect();
        stretches.push(crate::Lived { stretch: Stretch { run: stretch.run, first, last }, unknown, keys });
    }
    crate::Lifetimes { table: STATE, stretches }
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
    in_every_mode(a_line_follows_the_chosen_parents_and_names_its_gaps_in_a_mode);
}

fn a_line_follows_the_chosen_parents_and_names_its_gaps_in_a_mode() {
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
fn a_table_s_standings_over_hours_name_every_hour_s_standing_and_every_gap_from_the_directory_alone() {
    in_every_mode(a_table_s_standings_over_hours_name_every_hour_s_standing_and_every_gap_from_the_directory_alone_in_a_mode);
}

fn a_table_s_standings_over_hours_name_every_hour_s_standing_and_every_gap_from_the_directory_alone_in_a_mode() {
    let (world, memory) = world();
    let reader = open_reader(memory, Limits::ASSIGNED, wall());
    let lines = [branch(&reader, 1), branch(&reader, 2)];
    let generation = Generation::new(0);
    let mut rng = Rng::new(17);
    for round in 0..60 {
        let line = &lines[round % 2];
        let head = line.stretches.first().map_or(0, |stretch| stretch.first);
        let tail = line.stretches.last().map_or(0, |stretch| stretch.last);
        let low = rng.hour(head - 50, tail);
        let high = if round % 7 == 0 { tail + 50 } else { rng.hour(low, (low + 3_000).min(tail + 50)) };
        let before = reader.memory().cache;
        let mut batch = reader.batch(&generation);
        let slot = batch.standings(line, STATE, low..=high);
        let got = batch.run(None).take(slot).expect("standings of a held table over a line");
        assert_eq!(reader.memory().cache, before, "standings read the directory alone: no epoch, page or block enters the cache");
        assert_eq!(got.table, STATE);
        let mut covered: Vec<Hour> = Vec::new();
        for (at, run) in got.runs.iter().enumerate() {
            assert!(run.first <= run.last, "round {round}: a run of no hours {run:?}");
            if let Some(next) = got.runs.get(at + 1) {
                assert_eq!(run.last + 1, next.first, "round {round}: runs follow each other hour by hour");
                assert_ne!(run.stood, next.stood, "round {round}: two runs that stood alike are one run");
            }
            covered.extend(run.first..=run.last);
            for hour in run.first..=run.last {
                match (&run.stood, stretch_at(line, hour)) {
                    (crate::Stood::Held { run: held, standing }, Some((_, stretch))) => {
                        assert_eq!(*held, stretch.run, "round {round} hour {hour}: the session that holds the hour");
                        assert_eq!(*standing, world.table(stretch.run, STATE).standing_at(hour), "round {round} hour {hour}: the standing recorded");
                    }
                    (crate::Stood::Gap(gap), None) => assert!(gap.first <= hour && hour <= gap.last && !gap.reason.is_empty(), "round {round} hour {hour}: a gap names its hours and its reason"),
                    (stood, stretch) => panic!("round {round} hour {hour}: {stood:?} where the line holds {stretch:?}"),
                }
            }
        }
        let want: Vec<Hour> = (low.max(head)..=high.min(tail)).collect();
        assert_eq!(covered, want, "round {round}: every hour of the line asked is named once, and no hour off it");
    }
    let joined = lines[0].stretches.iter().find(|stretch| stretch.run != lines[0].stretches[0].run).expect("a line that goes on in a later session");
    assert_ne!(world.run(joined.run).log.standing_at(joined.first), Standing::Complete, "the generated log's read after a join is dark");
    let mut choices = Choices::default();
    choices.parents.insert(joined.run, None);
    let alone = reader.line(u64::from(joined.run.0), &choices).expect("the later session as a line of its own");
    let mut lasted = Vec::new();
    for line in [&lines[0], &alone] {
        let mut batch = reader.batch(&generation);
        let slot = batch.standings(line, LOG, 0..=15_999);
        let log = batch.run(None).take(slot).expect("a log's standings");
        let head = line.stretches[0];
        let opening = &world.run(head.run).log;
        assert_ne!(opening.standing_at(head.first), Standing::Complete, "the generated log's first read is dark");
        let lasting = opening.standing_at(head.first + 1) == opening.standing_at(head.first);
        lasted.push(lasting);
        for run in &log.runs {
            if let crate::Stood::Held { run: held, standing } = &run.stood {
                for hour in run.first..=run.last {
                    let want = if hour == head.first && !lasting { Standing::Complete } else { world.run(*held).log.standing_at(hour) };
                    assert_eq!(*standing, want, "hour {hour}: a log stands as recorded, except at the line's first hour when the darkness recorded there ends with it");
                }
            }
        }
    }
    assert_eq!(lasted, [false, true], "one line opens on a partial first read, the other on a list the game did not have from the start");
}

#[test]
fn every_read_equals_the_generated_history_at_random_hours_both_directions_and_random_batches() {
    in_every_mode(every_read_equals_the_generated_history_at_random_hours_both_directions_and_random_batches_in_a_mode);
}

fn every_read_equals_the_generated_history_at_random_hours_both_directions_and_random_batches_in_a_mode() {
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
        let lives = batch.lifetimes(line, STATE, low..=hour);
        let mut answers = batch.run(None);
        for ((slot, &column), keys) in slots.into_iter().zip(&picked).zip(&scopes) {
            check_column(&world, line, &reader, &at, column, keys, answers.take(slot));
        }
        check_column(&world, line, &reader, &before, picked[0], &Keys::All, answers.take(earlier));
        let alive = answers.take(alive);
        let changed = answers.take(changed);
        let next = answers.take(next);
        let history = answers.take(history);
        assert_eq!(answers.take(lives).expect("every key's alive spans over the hours"), expected_lifetimes(&world, line, low, hour), "alive spans over {low}..={hour}");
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

#[test]
fn moves_over_a_span_list_every_change_of_a_column_in_hour_order_across_epochs() {
    let (world, memory) = world();
    let reader = open_reader(Arc::clone(&memory), Limits::ASSIGNED, wall());
    let line = branch(&reader, 1);
    let generation = Generation::new(0);
    let mut rng = Rng::new(31);
    let fields: Vec<Field> = (0..STATE_KINDS.len() as u16).map(Field::Value).chain([Field::Alive]).collect();
    let last = line.stretches.last().map_or(0, |stretch| stretch.last);
    let (mut listed, mut crossed) = (0, 0);
    for _ in 0..300 {
        let from = rng.hour(0, last);
        let to = from + rng.below(40) as Hour;
        let field = fields[rng.below(fields.len() as u64) as usize];
        let mut batch = reader.batch(&generation);
        let slot = batch.moves(&reader_at(&reader, &line, from), &reader_at(&reader, &line, to), column(STATE, field));
        let got = batch.run(None).take(slot);
        let (Some((a, _)), Some((b, stretch))) = (stretch_at(&line, from), stretch_at(&line, to)) else {
            assert!(!matches!(got, Ok(Moves::Set(_))), "from {from} to {to}: a span off the line never lists moves, got {got:?}");
            continue;
        };
        if a != b {
            assert_eq!(got, Ok(Moves::Whole(Why::Stretch)), "from {from} to {to}");
            continue;
        }
        let truth = world.table(stretch.run, STATE);
        if truth.standing.iter().any(|(hour, _)| *hour > from && *hour <= to) {
            assert_eq!(got, Ok(Moves::Whole(Why::Standing)), "from {from} to {to}");
            continue;
        }
        let Ok(Moves::Set(mut got)) = got else { panic!("from {from} to {to} of {field:?}: {got:?} where moves were due") };
        let mut want: Vec<(Hour, Key, Cell<'static>)> = Vec::new();
        if values(&truth.standing_at(to)) {
            for hour in from + 1..=to {
                for ordinal in 0..truth.keys.len() {
                    let cell = truth.cell(field, ordinal, hour);
                    if cell != truth.cell(field, ordinal, hour - 1) {
                        want.push((hour, truth.keys[ordinal], cell));
                    }
                }
            }
        }
        assert!(got.windows(2).all(|pair| pair[0].0 <= pair[1].0), "from {from} to {to}: moves come in hour order");
        got.sort_by_key(|&(hour, key, _)| (hour, key));
        want.sort_by_key(|&(hour, key, _)| (hour, key));
        assert_eq!(got, want, "moves of {field:?} from {from} to {to}");
        listed += got.len();
        if memory.epoch_first(stretch.run, column(STATE, field), from) != memory.epoch_first(stretch.run, column(STATE, field), to) {
            crossed += 1;
        }
    }
    assert!(listed > 200 && crossed > 20, "the spans listed {listed} moves and crossed an epoch {crossed} times");
}

const LISTED: [Key; 6] =[1_000, 1_000 + 7_919 * 3, 1_000 + 7_919 * 7, 1_000 + 7_919 * 11, 1_000 + 7_919 * 23, 42];

fn reader_at(reader: &Reader, line: &Line, hour: Hour) -> crate::At {
    crate::At { revision: reader.revision(), line: line.id, hour }
}

#[test]
fn a_column_moved_forward_back_or_far_equals_one_reset_at_that_hour() {
    in_every_mode(a_column_moved_forward_back_or_far_equals_one_reset_at_that_hour_in_a_mode);
}

fn a_column_moved_forward_back_or_far_equals_one_reset_at_that_hour_in_a_mode() {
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
    in_every_mode(a_cancelled_or_late_answer_is_never_returned_as_a_reading_in_a_mode);
}

fn a_cancelled_or_late_answer_is_never_returned_as_a_reading_in_a_mode() {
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
    in_every_mode(the_cache_stays_under_its_cap_in_a_mode);
}

fn the_cache_stays_under_its_cap_in_a_mode() {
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
fn a_kept_askers_planes_move_forward_outside_the_budget_and_count_apart_while_another_askers_stay_bounded() {
    in_every_mode(a_kept_askers_planes_move_forward_outside_the_budget_and_count_apart_while_another_askers_stay_bounded_in_a_mode);
}

fn a_kept_askers_planes_move_forward_outside_the_budget_and_count_apart_while_another_askers_stay_bounded_in_a_mode() {
    let (_, memory) = world();
    let reader = open_reader(Arc::clone(&memory), Limits { epoch_cache: Limits::ASSIGNED.epoch_cache, materialised: 0 }, wall());
    let line = branch(&reader, 1);
    let generation = Generation::new(0);
    let wanted: Vec<ColumnId> = (0..2).map(|at| column(STATE, Field::Value(at))).collect();
    let other = [column(STATE, Field::Value(2))];
    let interest = |columns: &[ColumnId]| columns.iter().map(|&column| Interest { column, keys: Keys::All }).collect::<Vec<_>>();
    let map = reader.kept_asker();
    map.declare(&line, &interest(&wanted));
    let widgets = reader.asker();
    widgets.declare(&line, &interest(&other));
    let read = |hour: Hour, columns: &[ColumnId]| {
        let mut batch = reader.batch(&generation);
        let slots: Vec<_> = columns.iter().map(|&asked| batch.column(&reader_at(&reader, &line, hour), asked, Keys::All)).collect();
        let mut answers = batch.run(None);
        for slot in slots {
            assert!(answers.take(slot).is_ok(), "hour {hour} is read");
        }
    };
    let (first, hours) = (1_000, 40);
    read(first, &wanted);
    let mut rebuilt = 0;
    for hour in first + 1..=first + hours {
        read(hour, &other);
        let kept = reader.inner.lanes().columns();
        assert!(wanted.iter().all(|column| kept.contains(column)), "hour {hour}: another read over the budget keeps the declared planes: {kept:?}");
        let before = reader.lane_work().rebuilt;
        read(hour, &wanted);
        rebuilt += reader.lane_work().rebuilt - before;
        let kept = reader.inner.lanes().columns();
        assert!(kept.iter().all(|held| wanted.contains(held) || held.field == Field::Read), "hour {hour}: the other asker's plane is held to the budget of 0 once its batch is over: {kept:?}");
        let memory = reader.memory();
        assert!(memory.kept > 0, "hour {hour}: the kept planes are counted apart from the budget");
    }
    assert!(rebuilt * 4 < wanted.len() as u64 * hours as u64, "the declared planes move forward by their changes, rebuilt {rebuilt} times in {hours} hours");
}

#[test]
fn logs_births_spans_and_carried_forms_read_as_recorded() {
    in_every_mode(logs_births_spans_and_carried_forms_read_as_recorded_in_a_mode);
}

fn logs_births_spans_and_carried_forms_read_as_recorded_in_a_mode() {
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
        assert_eq!(totals.standing, world.table(stretch.run, TableId::Form(TOTALS)).standing_at(hour), "a carried answer stands as its own session's form at {hour}");
        let want = expected_totals(&world, &line, hour);
        if let Some(want) = want {
            let Carried::Table { keys, cells, columns } = &totals.body else { panic!("totals are a table") };
            let got: BTreeMap<Key, Vec<Cell<'static>>> = keys.iter().enumerate().map(|(at, &key)| (key, cells[at * columns..(at + 1) * columns].to_vec())).collect();
            assert_eq!(got, want, "totals carried across the join at {hour}");
        }
        assert!(totals.note.is_none());
        let short_totals = answers.take(short_totals).expect("totals on a carried join");
        if let Some(want) = expected_totals(&world, &short, short_hour) {
            let Carried::Table { keys, cells, columns } = &short_totals.body else { panic!("totals are a table") };
            let got: BTreeMap<Key, Vec<Cell<'static>>> = keys.iter().enumerate().map(|(at, &key)| (key, cells[at * columns..(at + 1) * columns].to_vec())).collect();
            assert_eq!(got, want, "a form the recorder does not seed carries by its law on every join, a carried one too");
        }
        assert!(short_totals.note.is_none());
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
    let (index, stretch) = stretch_at(line, hour)?;
    let own = own_totals(world, stretch.run, hour)?;
    let Some(parent) = line.stretches[..index].iter().rev().find(|held| held.run != stretch.run) else { return Some(own) };
    let mut prior = own_totals(world, parent.run, parent.last).unwrap_or_default();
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

#[test]
fn rows_at_an_hour_hold_the_live_keys_and_name_every_standing() {
    in_every_mode(rows_at_an_hour_hold_the_live_keys_and_name_every_standing_in_a_mode);
}

fn rows_at_an_hour_hold_the_live_keys_and_name_every_standing_in_a_mode() {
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
    let setup = fixture::Setup { state: id, kinds, owner: None, tiny: true, capture: replay_data::scope::CaptureMode::Map, ..fixture::Setup::standard() };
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

#[test]
fn a_file_the_format_wrote_reads_back_through_the_reader_as_written() {
    in_every_mode(a_file_the_format_wrote_reads_back_through_the_reader_as_written_in_a_mode);
}

struct WrittenFile {
    truth: TableTruth,
    bytes: Vec<u8>,
    partial: Vec<u8>,
    logged: Vec<(Hour, Key, i64)>,
}

const WRITTEN_KINDS: [crate::Kind; 3] = [crate::Kind::I64, crate::Kind::I64, crate::Kind::Bytes];

fn write_state_file(first: Hour, last: Hour, middle: Hour, rules: recording_format::CloseRules) -> WrittenFile {
    use recording_format::{Candidate, Capture, Class, ColumnKind, Evidence as Written, FileWriter, Refresh, RunStart, StartReason, TableSpec};
    let mut rng = Rng::new(51);
    let kinds = WRITTEN_KINDS;
    let truth = fixture::generate_table(&mut rng, first, last, &fixture::Shape { kinds: &kinds, keys: 20, owner: None, truncatable: true, plain: false, tiny: false, churn: 30 });
    let table = STATE;
    let run = RunId(0);
    let texts = ["", "the game had none", "out of reach", "not visible", "not recorded in this stretch", "the game had no such list"];
    let mut writer = FileWriter::create(Vec::new()).expect("a file in memory").with_rules(rules);
    writer.fact("names", 7, &[4, 5, 6]).expect("a raw fact pack");
    let candidates = vec![Candidate { parent: RunId(5), hour: 0, evidence: Written::Unconfirmed }];
    let (index, log_index) = {
        let started = writer.begin_run(run, RunStart { first, reason: StartReason::Start, join: None, candidates, branch: None, loaded: None }).expect("a run begins");
        for text in texts {
            started.lexicon().id(text);
        }
        let spec = TableSpec::state(table, Refresh::Hourly, true, &[(ColumnKind::Number, Class::Hourly), (ColumnKind::Number, Class::Hourly), (ColumnKind::Bytes, Class::Rare)])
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
    WrittenFile { truth, bytes: writer.into_sink(), partial: partial.expect("a mid-run copy"), logged }
}

fn a_file_the_format_wrote_reads_back_through_the_reader_as_written_in_a_mode() {
    let (first, last) = (0, 3_000);
    let middle = 1_700;
    let kinds = WRITTEN_KINDS;
    let table = STATE;
    let WrittenFile { truth, bytes, partial, logged } = write_state_file(first, last, middle, recording_format::CloseRules::START);
    let unfinished = open_file(partial).expect("the reader opens a file part way");
    let line = unfinished.line(0, &Choices::default()).expect("the unfinished session's line");
    assert_eq!(unfinished.frontier(&line), crate::Frontier { through: middle, live: true }, "the frontier is the last committed hour");
    let reader = open_file(bytes).expect("the reader opens the format's own file");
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
                    Some(&(held, before)) if held < entry.first && before < entry.first => {
                        entered += usize::from(needed == field);
                        if let Some(closing) = format.epoch_entry(&dir, at_table, at_column, before).expect("a readable directory").filter(|prev| prev.first == held && prev.last == entry.first) {
                            let closing_epoch = format.epoch(&closing, 0..u32::MAX).expect("a readable epoch");
                            want += closing_epoch.changes.hours.iter().filter(|&&at| before < at && at <= entry.first).count() as u64;
                        }
                        entry.first
                    }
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
    ] {
        let mut plane = crate::source::Plane::new(kind);
        crate::file::Convert { kind, alive: false, run_first: 0, reason_offset: 0 }.plane(&mut plane, cell).expect("a none value reads");
        assert_eq!(plane.cell(0), Cell::Missing(crate::NONE_REASON), "{kind:?}: none is missing");
    }
    let mut plane = crate::source::Plane::new(crate::Kind::OptionalI32);
    crate::file::Convert { kind: crate::Kind::OptionalI32, alive: false, run_first: 0, reason_offset: 0 }.plane(&mut plane, Written::Value(Number::Number(-4))).expect("a value reads");
    assert_eq!(plane.cell(0), Cell::Value(Scalar::Int(-4)));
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
        let convert = || crate::file::Convert { kind, alive: false, run_first: 0, reason_offset: 0 };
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
    let mut sink = crate::file::Sink { convert: crate::file::Convert { kind: crate::Kind::Bytes, alive: false, run_first: 0, reason_offset: 0 }, epoch: None };
    sink.begin(recording_format::ColumnKind::Bytes, 0, 1, 5, 0).expect("an epoch begins");
    sink.snapshot(0, recording_format::Cell::Value(recording_format::Value::Bytes(b"ab"))).expect("a value reads");
    sink.snapshot_absent(1, 3).expect("absent keys read whole");
    sink.snapshot(4, recording_format::Cell::Value(recording_format::Value::Bytes(b"c"))).expect("a value reads");
    let mut one = crate::source::Plane::new(crate::Kind::Bytes);
    for cell in [recording_format::Cell::Value(recording_format::Value::Bytes(b"ab")), recording_format::Cell::Absent, recording_format::Cell::Absent, recording_format::Cell::Absent, recording_format::Cell::Value(recording_format::Value::Bytes(b"c"))] {
        crate::file::Convert { kind: crate::Kind::Bytes, alive: false, run_first: 0, reason_offset: 0 }.plane(&mut one, cell).expect("a cell reads alone");
    }
    assert_eq!(sink.epoch.expect("the epoch").snapshot, one, "absent keys read whole equal absent keys read one by one");
}

#[test]
fn a_negative_alive_value_refuses_its_table_as_damaged() {
    use recording_format::EpochSink;
    let mut sink = crate::file::Sink { convert: crate::file::Convert { kind: crate::Kind::I32, alive: true, run_first: 0, reason_offset: 0 }, epoch: None };
    sink.begin(recording_format::ColumnKind::Number, 0, 0, 2, 0).expect("an epoch begins");
    sink.snapshot(0, recording_format::Cell::number(1)).expect("a birth reads");
    let error = sink.snapshot(1, recording_format::Cell::number(-3)).err().expect("a negative alive value is damage");
    assert!(matches!(error, recording_format::Refused::Damaged { .. }), "{error}");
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
    in_every_mode(a_held_answer_never_changes_when_its_column_moves_on_in_a_mode);
}

fn a_held_answer_never_changes_when_its_column_moves_on_in_a_mode() {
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
    in_modes(modes().into_iter().filter(|mode| !matches!(mode.threads, Threads::Pool(_))).collect(), a_resident_batch_allocates_nothing_copies_nothing_and_takes_three_locks_in_a_mode);
}

fn a_resident_batch_allocates_nothing_copies_nothing_and_takes_three_locks_in_a_mode() {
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
    crate::release_scratch();
    let before = crate::counts::now();
    ask(&reader, &generation, &line, wanted, first + 24, &mut held);
    assert!((crate::counts::now() - before).allocations > 0, "a thread that let go of its scratch makes it again");
}

fn plain(kind: replay_data::rows::Kind) -> bool {
    matches!(kind_of(kind), Kind::U8 | Kind::U16 | Kind::U32 | Kind::I32 | Kind::U64 | Kind::I64 | Kind::Bool)
}

fn walk(rng: &mut Rng, hour: Hour, last: Hour) -> Hour {
    match rng.below(4) {
        0 => hour + rng.below(40) as Hour,
        1 => hour - rng.below(40) as Hour,
        2 => rng.hour(-20, last + 20),
        _ => hour + 1,
    }
}

#[test]
fn a_log_answers_the_rows_appended_in_an_hour_and_its_standing_as_recorded() {
    in_every_mode(a_log_answers_the_rows_appended_in_an_hour_and_its_standing_as_recorded_in_a_mode);
}

fn a_log_answers_the_rows_appended_in_an_hour_and_its_standing_as_recorded_in_a_mode() {
    let (world, memory) = world();
    let reader = open_reader(memory, Limits::ASSIGNED, wall());
    let line = branch(&reader, 1);
    let generation = Generation::new(0);
    let mut rng = Rng::new(71);
    let last = line.stretches.last().map_or(0, |stretch| stretch.last);
    let mut hour: Hour = 2_480;
    for round in 0..400 {
        hour = if round % 9 == 0 { rng.hour(2_480, 2_600) } else { walk(&mut rng, hour, last) };
        let at = reader_at(&reader, &line, hour);
        let mut batch = reader.batch(&generation);
        let appended = batch.appended(&at, LOG);
        let log = batch.log(&at, LOG, 0..3);
        let mut answers = batch.run(None);
        let (appended, log) = (answers.take(appended), answers.take(log));
        if let Some(want) = expected_refusal(&line, hour) {
            let refusal = appended.err().expect("an hour off the line is refused");
            assert!(same_refusal(&refusal, &want), "hour {hour}: {refusal:?} where {want:?} was due");
            assert!(log.is_err());
            continue;
        }
        let (_, stretch) = stretch_at(&line, hour).expect("a recorded hour");
        let truth = &world.run(stretch.run).log;
        let got = appended.expect("the rows appended at a recorded hour");
        assert_eq!((got.run, &got.standing), (stretch.run, &truth.standing_at(hour)), "hour {hour}: the log's session and standing");
        assert_eq!(log.expect("a log's rows at a recorded hour").standing, truth.standing_at(hour), "hour {hour}: a log read by rows names its standing too");
        let rows: Vec<(LogRow, Vec<Cell<'static>>)> = (0..got.rows.len()).filter_map(|index| got.row(index)).map(|(row, cells)| (*row, cells.to_vec())).collect();
        assert_eq!(rows, truth.appended(hour), "hour {hour}: the rows appended in the hour, as amended by it");
    }
}

#[test]
fn rows_of_a_log_are_the_rows_appended_in_the_hour_under_its_standing() {
    in_every_mode(rows_of_a_log_are_the_rows_appended_in_the_hour_under_its_standing_in_a_mode);
}

fn rows_of_a_log_are_the_rows_appended_in_the_hour_under_its_standing_in_a_mode() {
    let table = replay_data::rows::LOGS.into_iter().find(|table| table.schema().iter().all(|&kind| plain(kind))).expect("a log table of plain numbers");
    let log_kinds: Vec<Kind> = table.schema().iter().map(|&kind| kind_of(kind)).collect();
    let id = TableId::from(table);
    let setup = fixture::Setup { log: id, log_kinds, quiet_log: true, ..fixture::Setup::standard() };
    let built = build_with(37, &three_runs(), KEYS, 4, 400, &setup);
    let world = built.world;
    let reader = open_reader(Arc::new(built.memory), Limits::ASSIGNED, wall());
    let line = branch(&reader, 1);
    let generation = Generation::new(0);
    let mut rng = Rng::new(39);
    for _ in 0..200 {
        let hour = [rng.hour(0, 5_999), rng.hour(2_480, 2_600), rng.hour(6_000, 8_999), rng.hour(9_500, 15_999)][rng.below(4) as usize];
        let (_, stretch) = stretch_at(&line, hour).expect("a recorded hour");
        let truth = &world.run(stretch.run).log;
        let mut batch = reader.batch(&generation);
        let slot = batch.rows(&reader_at(&reader, &line, hour), &[id]);
        let rows = batch.run(None).take(slot).expect("rows of a log at a recorded hour");
        let view = &*rows.frame().tables[table.index()];
        let keys: Vec<Key> = truth.appended(hour).iter().map(|(row, _)| row.key).collect();
        let held = match (truth.standing_at(hour), view) {
            (Standing::Complete, TableView::Complete(held)) => held,
            (Standing::Truncated { missing }, TableView::Truncated { rows: held, missing: got }) => {
                assert_eq!(*got, missing, "hour {hour}: the rows a truncated log missed");
                held
            }
            (Standing::NotRecorded(_), view) => {
                assert_eq!(view, &TableView::NotRecorded { mode: replay_data::scope::CaptureMode::Full }, "hour {hour}");
                continue;
            }
            (Standing::Unavailable(reason) | Standing::Withheld(reason), view) => {
                assert_eq!(view, &TableView::Unavailable { reason: reason.to_string() }, "hour {hour}");
                continue;
            }
            (standing, view) => panic!("hour {hour}: a log {standing:?} reads as {view:?}"),
        };
        assert_eq!(held.len(), keys.len(), "hour {hour}: one row for each row appended in the hour");
        assert!(keys.iter().all(|&key| held.contains_key(key)), "hour {hour}: the rows appended in the hour");
    }
}

const REFRESHES: [Refresh; 5] = [Refresh::Hourly, Refresh::Daily { slot: 5 }, Refresh::Daily { slot: 29 }, Refresh::Sliced, Refresh::Static];

fn scheduled_by_hand(refresh: Refresh, hour: Hour) -> bool {
    match refresh {
        Refresh::Hourly | Refresh::Sliced => true,
        Refresh::Static => false,
        Refresh::Daily { slot } => hour.rem_euclid(24) == (slot % 24) as Hour,
    }
}

fn read_flags(rng: &mut Rng, refresh: Refresh, first: Hour, last: Hour) -> Vec<Mark> {
    (first..=last)
        .map(|hour| {
            if rng.chance(30) {
                Mark::Whole
            } else if scheduled_by_hand(refresh, hour) != rng.chance(40) {
                Mark::Read
            } else {
                Mark::Unread
            }
        })
        .collect()
}

fn off_rule(refresh: Refresh, hour: Hour, mark: Mark) -> bool {
    match mark {
        Mark::Whole => true,
        Mark::Read => !scheduled_by_hand(refresh, hour),
        Mark::Unread => scheduled_by_hand(refresh, hour),
    }
}

fn marks_of(table: TableId, refresh: Refresh, first: Hour, read: &[Mark]) -> Marks {
    let rows = read.iter().enumerate().map(|(at, &mark)| (first + at as Hour, mark)).filter(|&(hour, mark)| off_rule(refresh, hour, mark)).map(|(hour, mark)| (table, hour, mark));
    Marks::of_rows(rows).expect("one mark a table an hour")
}

fn expected_sampling(refresh: Refresh, read: Option<&[Mark]>, first: Hour, floor: Hour, hour: Hour) -> (bool, Option<Hour>, Sampled) {
    let on_slot = |at: Hour, slot: Hour| at - (at - slot).rem_euclid(24);
    let Some(read) = read else {
        return match refresh {
            Refresh::Hourly | Refresh::Static => (true, Some(hour), Sampled::Hour(hour)),
            Refresh::Daily { slot } => {
                let last = on_slot(hour, (slot % 24) as Hour).max(floor);
                (last == hour, Some(last), Sampled::Hour(last))
            }
            Refresh::Sliced => (true, Some(hour), Sampled::PerOwner { at: hour, slots: std::array::from_fn(|slot| Some(on_slot(hour, slot as Hour).max(floor))) }),
        };
    };
    let mark = |at: Hour| read[(at - first) as usize];
    let read_at = |at: Hour| mark(at) != Mark::Unread;
    let last = (floor..=hour).rev().find(|&at| read_at(at));
    let sampled = match refresh {
        Refresh::Sliced => Sampled::PerOwner {
            at: hour,
            slots: std::array::from_fn(|slot| (floor..=hour).rev().find(|&at| mark(at) == Mark::Whole || (at.rem_euclid(24) == slot as Hour && mark(at) == Mark::Read))),
        },
        Refresh::Hourly | Refresh::Daily { .. } | Refresh::Static => last.map_or(Sampled::Unread, Sampled::Hour),
    };
    (read_at(hour), last, sampled)
}

#[test]
fn a_table_s_reads_and_sampled_hours_follow_its_rule_and_its_marks_at_every_hour() {
    in_every_mode(a_table_s_reads_and_sampled_hours_follow_its_rule_and_its_marks_at_every_hour_in_a_mode);
}

fn a_table_s_reads_and_sampled_hours_follow_its_rule_and_its_marks_at_every_hour_in_a_mode() {
    let table = replay_data::rows::TableId::ALL
        .into_iter()
        .find(|table| !replay_data::rows::LOGS.contains(table) && table.schema().len() >= 2 && table.schema().iter().all(|&kind| plain(kind)))
        .expect("a recorded table of plain numbers");
    let kinds: Vec<Kind> = table.schema().iter().map(|&kind| kind_of(kind)).collect();
    let id = TableId::from(table);
    let generation = Generation::new(0);
    let mut rng = Rng::new(83);
    for refresh in REFRESHES {
        for marked in [false, true] {
            let setup = fixture::Setup { state: id, kinds: kinds.clone(), owner: None, tiny: true, capture: replay_data::scope::CaptureMode::Full, ..fixture::Setup::standard() };
            let built = build_with(43, &three_runs(), KEYS, 4, 400, &setup);
            let mut memory = built.memory;
            memory.refresh(id, refresh);
            let flags: HashMap<RunId, (Hour, Vec<Mark>)> =
                built.world.runs.iter().map(|run| (run.info.id, (run.info.first, read_flags(&mut rng, refresh, run.info.first, run.info.last)))).collect();
            if marked {
                memory.marks = Some(flags.iter().map(|(&run, (first, read))| (run, marks_of(id, refresh, *first, read))).collect());
            }
            let reader = open_reader(Arc::new(memory), Limits::ASSIGNED, wall());
            let line = branch(&reader, 1);
            let last = line.stretches.last().map_or(0, |stretch| stretch.last);
            let mut hour: Hour = 100;
            for _ in 0..200 {
                hour = walk(&mut rng, hour, last);
                let at = reader_at(&reader, &line, hour);
                let mut batch = reader.batch(&generation);
                let sampled = batch.sampled(&at, id);
                let values = batch.column(&at, column(id, Field::Value(0)), Keys::All);
                let rows = batch.rows(&at, &[id]);
                let mut answers = batch.run(None);
                let sampled = answers.take(sampled);
                if let Some(want) = expected_refusal(&line, hour) {
                    let refusal = sampled.err().expect("an hour off the line is refused");
                    assert!(same_refusal(&refusal, &want), "{refresh:?} hour {hour}: {refusal:?} where {want:?} was due");
                    continue;
                }
                let (_, stretch) = stretch_at(&line, hour).expect("a recorded hour");
                let (first, read) = &flags[&stretch.run];
                let (read_now, last_read, want) = expected_sampling(refresh, marked.then_some(read.as_slice()), *first, stretch.first, hour);
                let got = sampled.expect("a table's reads at a recorded hour");
                assert_eq!((got.marked, got.read, got.last, got.sampled), (marked, read_now, last_read, want), "{refresh:?} marked {marked} hour {hour}");
                let whole = marked && read[(hour - first) as usize] == Mark::Whole;
                assert_eq!(got.whole, whole, "{refresh:?} marked {marked} hour {hour}: read whole");
                for owner in [0, 7, 23, 24, 1_031] {
                    assert_eq!(got.for_owner(owner), want.for_owner(owner), "{refresh:?} marked {marked} hour {hour} owner {owner}");
                    let on_slot = owner % 24 == hour.rem_euclid(24) as u32;
                    let read_owner = if refresh == Refresh::Sliced { whole || (read_now && on_slot) } else { read_now };
                    assert_eq!(got.read_owner(owner), read_owner, "{refresh:?} marked {marked} hour {hour} owner {owner}: read at the hour");
                }
                assert_eq!(answers.take(values).expect("a column at a recorded hour").sampled, Some(want), "{refresh:?} marked {marked} hour {hour}: a column's sampled hour");
                let rows = answers.take(rows).expect("rows at a recorded hour");
                if matches!(&*rows.frame().tables[table.index()], TableView::Complete(_)) {
                    assert_eq!(rows.table_sampled_at(table), last_read, "{refresh:?} marked {marked} hour {hour}: the rows' sampled hour");
                }
            }
        }
    }
}

#[test]
fn read_marks_the_recorder_wrote_say_whether_a_table_was_read_at_every_hour() {
    in_every_mode(read_marks_the_recorder_wrote_say_whether_a_table_was_read_at_every_hour_in_a_mode);
}

fn read_marks_the_recorder_wrote_say_whether_a_table_was_read_at_every_hour_in_a_mode() {
    use recording_format::marks::{READS, hidden_log, reads_key, reads_spec};
    use recording_format::{Cell as Written, Class, ColumnKind, FileWriter, RunStart, StartReason, TableSpec};
    let routes = replay_data::rows::TableId::TradeRoutes;
    let sliced = TableId::from(routes);
    let owners: u32 = 30;
    let (first, last) = (100, 700);
    let mut rng = Rng::new(91);
    let tables: Vec<(TableId, Refresh, Vec<Mark>)> =
        [(STATE, Refresh::Daily { slot: 5 }), (sliced, Refresh::Sliced)].into_iter().map(|(table, refresh)| (table, refresh, read_flags(&mut rng, refresh, first, last))).collect();
    let columns = |table: TableId| {
        table.recorded().map_or_else(
            || vec![(ColumnKind::Number, Class::Hourly)],
            |held| held.schema().iter().map(|&kind| (ColumnKind::of(kind), Class::Hourly)).collect::<Vec<_>>(),
        )
    };
    let run = RunId(0);
    let mut writer = FileWriter::create(Vec::new()).expect("a file in memory");
    let form = writer.form(hidden_log(READS));
    let (declared, marks, slice_reads) = {
        let started = writer.begin_run(run, RunStart { first, reason: StartReason::Start, join: None, candidates: Vec::new(), branch: None, loaded: None }).expect("a run begins");
        let declared: Vec<u32> =
            tables.iter().map(|&(table, refresh, _)| started.declare(TableSpec::state(table, refresh, false, &columns(table)))).collect();
        let slice_reads = started.declare(TableSpec::state(TableId::from(replay_data::rows::TableId::SliceReads), Refresh::Hourly, false, &[(ColumnKind::Number, Class::Hourly)]));
        (declared, started.declare(reads_spec(form)), slice_reads)
    };
    let mut owner_reads: Vec<Vec<Hour>> = vec![Vec::new(); owners as usize];
    for hour in first..=last {
        let held = writer.run(run).expect("the run is open");
        if hour == first {
            let state = held.state(declared[0]).expect("the daily table");
            let ordinal = state.born(7);
            state.set(ordinal, 0, Written::number(1));
        }
        for (table, refresh, read) in &tables {
            let mark = read[(hour - first) as usize];
            if off_rule(*refresh, hour, mark) {
                let (now, whole) = match mark {
                    Mark::Unread => (0, 0),
                    Mark::Read => (1, 0),
                    Mark::Whole => (1, 1),
                };
                let key = reads_key(*table).expect("a recorded table's key");
                held.log(marks).expect("the read marks").born(key, &[Written::number(now), Written::number(whole)]);
            }
        }
        let read_now: Vec<u32> = match tables[1].2[(hour - first) as usize] {
            Mark::Whole => (0..owners).collect(),
            Mark::Unread => Vec::new(),
            Mark::Read => {
                let mut read: Vec<u32> = (0..owners).filter(|&owner| owner % 24 == hour.rem_euclid(24) as u32).collect();
                if rng.chance(500) {
                    read.push(rng.below(u64::from(owners)) as u32);
                }
                read
            }
        };
        let state = held.state(slice_reads).expect("the slice reads");
        for owner in read_now {
            if owner_reads[owner as usize].last() == Some(&hour) {
                continue;
            }
            owner_reads[owner as usize].push(hour);
            let key = (routes.index() as u128) << 32 | u128::from(owner);
            let ordinal = state.ordinal(key).filter(|&ordinal| state.is_alive(ordinal)).unwrap_or_else(|| state.born(key));
            state.set(ordinal, 0, Written::number(i64::from(hour)));
        }
        writer.end_hour(run, hour).expect("an hour ends");
        if hour % 97 == 0 {
            writer.commit().expect("a commit");
        }
    }
    writer.finish_run(run).expect("the run finishes");
    let reader = open_file(writer.into_sink()).expect("the reader opens the file");
    let line = reader.line(0, &Choices::default()).expect("the session's line");
    let generation = Generation::new(0);
    for hour in (first..=last).rev().chain(first..=last) {
        for (table, refresh, read) in &tables {
            let mut batch = reader.batch(&generation);
            let slot = batch.sampled(&reader_at(&reader, &line, hour), *table);
            let got = batch.run(None).take(slot).expect("whether the table was read");
            let mark = read[(hour - first) as usize];
            let (read_now, last_read, sampled) = expected_sampling(*refresh, Some(read.as_slice()), first, first, hour);
            assert_eq!((got.marked, got.read, got.whole, got.last, got.sampled), (true, read_now, mark == Mark::Whole, last_read, sampled), "{refresh:?} hour {hour}");
            for owner in (0..owners).chain([1_031]) {
                let (own, read_owner) = match refresh {
                    Refresh::Sliced => {
                        let own = owner_reads.get(owner as usize).and_then(|hours| hours.iter().rev().find(|&&at| at <= hour).copied());
                        let on_slot = owner % 24 == hour.rem_euclid(24) as u32;
                        let read = mark == Mark::Whole || (mark != Mark::Unread && own.map_or(on_slot, |at| at == hour));
                        (own.or_else(|| sampled.for_owner(owner)), read)
                    }
                    _ => (sampled.for_owner(owner), read_now),
                };
                assert_eq!(got.for_owner(owner), own, "{refresh:?} hour {hour} owner {owner}: its last read");
                assert_eq!(got.read_owner(owner), read_owner, "{refresh:?} hour {hour} owner {owner}: read at the hour, whole, in its slice or off it");
            }
        }
    }
    let mut batch = reader.batch(&generation);
    let past = batch.sampled(&reader_at(&reader, &line, last + 1), STATE);
    assert!(batch.run(None).take(past).is_err(), "an hour past the run is not recorded, never unread");
}

#[test]
fn a_table_whose_columns_differ_from_its_schema_is_refused_by_name_and_the_rest_still_read() {
    in_every_mode(a_table_whose_columns_differ_from_its_schema_is_refused_by_name_and_the_rest_still_read_in_a_mode);
}

fn a_table_whose_columns_differ_from_its_schema_is_refused_by_name_and_the_rest_still_read_in_a_mode() {
    use recording_format::{Class, ColumnKind, FileWriter, RunStart, StartReason, TableSpec};
    let table = replay_data::rows::TableId::ALL.into_iter().find(|table| !replay_data::rows::LOGS.contains(table) && !table.schema().is_empty()).expect("a recorded state table");
    let changed = TableId::from(table);
    let schema = table.schema();
    let expected_kind = ColumnKind::of(schema[0]);
    let wrong_kind = if expected_kind == ColumnKind::Number { ColumnKind::Bytes } else { ColumnKind::Number };
    let mut column_specs: Vec<(ColumnKind, Class)> = schema.iter().map(|&kind| (ColumnKind::of(kind), Class::Hourly)).collect();
    column_specs[0].0 = wrong_kind;
    let run = RunId(0);
    let mut writer = FileWriter::create(Vec::new()).expect("a file in memory");
    let (bad, kept) = {
        let started = writer.begin_run(run, RunStart { first: 0, reason: StartReason::Start, join: None, candidates: Vec::new(), branch: None, loaded: None }).expect("a run begins");
        let bad = started.declare(TableSpec::state(changed, Refresh::Hourly, false, &column_specs));
        (bad, started.declare(TableSpec::state(STATE, Refresh::Hourly, false, &[(ColumnKind::Number, Class::Hourly)])))
    };
    for hour in 0..=30 {
        let held = writer.run(run).expect("the run is open");
        if hour == 0 {
            let table = held.state(bad).expect("a declared table");
            let ordinal = table.born(7);
            let cell = if wrong_kind == ColumnKind::Bytes { recording_format::Cell::bytes(b"bad") } else { recording_format::Cell::number(5) };
            table.set(ordinal, 0, cell);
            let table = held.state(kept).expect("a declared table");
            let ordinal = table.born(7);
            table.set(ordinal, 0, recording_format::Cell::number(5));
        }
        writer.end_hour(run, hour).expect("an hour ends");
    }
    writer.finish_run(run).expect("the run finishes");
    let reader = open_file(writer.into_sink()).expect("a recording with one changed table still opens");
    let line = reader.line(0, &Choices::default()).expect("the session's line");
    let at = reader_at(&reader, &line, 10);
    let mut batch = reader.batch(&Generation::new(0));
    let value = batch.column(&at, column(changed, Field::Value(0)), Keys::All);
    let alive = batch.alive(&at, changed, Keys::All);
    let sampled = batch.sampled(&at, changed);
    let rows = batch.rows(&at, &[changed]);
    let intact = batch.column(&at, column(STATE, Field::Value(0)), Keys::All);
    let mut answers = batch.run(None);
    let detail = format!("{table:?} column 0 was recorded as {wrong_kind:?}; this build's schema expects {expected_kind:?}");
    let refused = Refusal::Refused { name: "changed table", detail: Arc::from(detail.as_str()) };
    assert_eq!(answers.take(value).err(), Some(refused.clone()), "a changed table's column");
    assert_eq!(answers.take(alive).err(), Some(refused.clone()), "a changed table's keys");
    assert_eq!(answers.take(sampled).err(), Some(refused), "a changed table's reads");
    let rows = answers.take(rows).expect("rows name a changed table, they do not fail");
    assert_eq!(&*rows.frame().tables[table.index()], &TableView::Unavailable { reason: format!("changed table: {detail}") });
    assert_eq!(answers.take(intact).expect("an unchanged table reads").values.get(7).into_owned(), Cell::Value(Scalar::Int(5)));
}

#[test]
fn additive_trailing_columns_and_unknown_recorded_tables_open_with_unrecorded_absent_fields() {
    in_every_mode(additive_trailing_columns_and_unknown_recorded_tables_open_with_unrecorded_absent_fields_in_a_mode);
}

fn additive_trailing_columns_and_unknown_recorded_tables_open_with_unrecorded_absent_fields_in_a_mode() {
    use recording_format::{Class, ColumnKind, FileWriter, RunStart, StartReason, TableSpec};
    let narrow_state = replay_data::rows::TableId::ALL
        .into_iter()
        .find(|table| !replay_data::rows::LOGS.contains(table) && table.schema().len() >= 2 && ColumnKind::of(table.schema()[0]) == ColumnKind::Number)
        .expect("a state table with at least two columns");
    let wide_state = replay_data::rows::TableId::ALL
        .into_iter()
        .find(|table| *table != narrow_state && !replay_data::rows::LOGS.contains(table) && !table.schema().is_empty() && ColumnKind::of(table.schema()[0]) == ColumnKind::Number)
        .expect("a second state table");
    let narrow_log = replay_data::rows::LOGS
        .iter()
        .copied()
        .find(|table| table.schema().len() >= 2 && ColumnKind::of(table.schema()[0]) == ColumnKind::Number)
        .expect("a log table with at least two columns");
    let wide_log = replay_data::rows::LOGS
        .iter()
        .copied()
        .find(|table| *table != narrow_log && !table.schema().is_empty() && ColumnKind::of(table.schema()[0]) == ColumnKind::Number)
        .expect("a second log table");
    let unknown = TableId::Recorded(65_000);

    let narrow_state_cols: Vec<(ColumnKind, Class)> = narrow_state.schema()[..narrow_state.schema().len() - 1].iter().map(|&kind| (ColumnKind::of(kind), Class::Hourly)).collect();
    let mut wide_state_cols: Vec<(ColumnKind, Class)> = wide_state.schema().iter().map(|&kind| (ColumnKind::of(kind), Class::Hourly)).collect();
    wide_state_cols.push((ColumnKind::Number, Class::Hourly));
    let narrow_log_cols: Vec<ColumnKind> = narrow_log.schema()[..narrow_log.schema().len() - 1].iter().map(|&kind| ColumnKind::of(kind)).collect();
    let mut wide_log_cols: Vec<ColumnKind> = wide_log.schema().iter().map(|&kind| ColumnKind::of(kind)).collect();
    wide_log_cols.push(ColumnKind::Number);

    let run = RunId(0);
    let mut writer = FileWriter::create(Vec::new()).expect("a file in memory");
    let (ns, ws, nl, wl, unk) = {
        let started = writer.begin_run(run, RunStart { first: 0, reason: StartReason::Start, join: None, candidates: Vec::new(), branch: None, loaded: None }).expect("a run begins");
        let ns = started.declare(TableSpec::state(TableId::from(narrow_state), Refresh::Hourly, false, &narrow_state_cols));
        let ws = started.declare(TableSpec::state(TableId::from(wide_state), Refresh::Hourly, false, &wide_state_cols));
        let nl = started.declare(TableSpec::log(TableId::from(narrow_log), &narrow_log_cols));
        let wl = started.declare(TableSpec::log(TableId::from(wide_log), &wide_log_cols));
        let unk = started.declare(TableSpec::state(unknown, Refresh::Hourly, false, &[(ColumnKind::Number, Class::Hourly)]));
        (ns, ws, nl, wl, unk)
    };
    for hour in 0..=10 {
        let held = writer.run(run).expect("the run is open");
        if hour == 0 {
            let t = held.state(ns).expect("narrow state");
            let o = t.born(11);
            t.set(o, 0, recording_format::Cell::number(42));
            let t = held.state(ws).expect("wide state");
            let o = t.born(22);
            t.set(o, 0, recording_format::Cell::number(99));
            t.set(o, wide_state.schema().len() as u16, recording_format::Cell::number(777));
            let mut row = vec![recording_format::Cell::Unrecorded; narrow_log_cols.len()];
            row[0] = recording_format::Cell::number(123);
            held.log(nl).expect("narrow log").born(1, &row);
            let mut row = vec![recording_format::Cell::Unrecorded; wide_log_cols.len()];
            row[0] = recording_format::Cell::number(456);
            *row.last_mut().unwrap() = recording_format::Cell::number(888);
            held.log(wl).expect("wide log").born(2, &row);
            let t = held.state(unk).expect("unknown");
            let o = t.born(33);
            t.set(o, 0, recording_format::Cell::number(5));
        }
        if hour == 5 {
            held.log(wl).expect("wide log").amend(0, wide_log.schema().len() as u16, recording_format::Cell::number(999));
        }
        writer.end_hour(run, hour).expect("an hour ends");
    }
    writer.finish_run(run).expect("the run finishes");

    let reader = open_file(writer.into_sink()).expect("additive schema changes and unknown tables still open");
    let line = reader.line(0, &Choices::default()).expect("the session's line");
    let at = reader_at(&reader, &line, 5);
    let mut batch = reader.batch(&Generation::new(0));
    let ns_prefix = batch.column(&at, column(TableId::from(narrow_state), Field::Value(0)), Keys::All);
    let ns_missing = batch.column(&at, column(TableId::from(narrow_state), Field::Value((narrow_state.schema().len() - 1) as u16)), Keys::All);
    let ws_prefix = batch.column(&at, column(TableId::from(wide_state), Field::Value(0)), Keys::All);
    let nl_log = batch.log(&at, TableId::from(narrow_log), 0..1);
    let wl_log = batch.log(&at, TableId::from(wide_log), 0..1);
    let mut answers = batch.run(None);

    let as_number = |cell: Cell<'_>| match cell {
        Cell::Value(Scalar::Int(v)) => Some(v),
        Cell::Value(Scalar::Uint(v)) => i64::try_from(v).ok(),
        _ => None,
    };
    let ns_prefix = answers.take(ns_prefix).expect("narrow state prefix column reads");
    assert_eq!(as_number(ns_prefix.values.get(11)), Some(42));
    let ns_missing = answers.take(ns_missing).expect("narrow state missing trailing column reads as unrecorded");
    assert_eq!(ns_missing.values.get(11).into_owned(), Cell::Unrecorded);
    let ws_prefix = answers.take(ws_prefix).expect("wide state prefix column reads");
    assert_eq!(as_number(ws_prefix.values.get(22)), Some(99));

    let nl_log = answers.take(nl_log).expect("narrow log reads");
    assert_eq!(nl_log.columns, narrow_log.schema().len());
    assert_eq!(as_number(nl_log.cells[0].clone()), Some(123));
    assert_eq!(nl_log.cells[narrow_log.schema().len() - 1], Cell::Unrecorded);

    let wl_log = answers.take(wl_log).expect("wide log reads");
    assert_eq!(wl_log.columns, wide_log.schema().len());
    assert_eq!(as_number(wl_log.cells[0].clone()), Some(456));
}

#[test]
fn askers_keep_their_interest_apart_and_the_reader_keeps_their_union() {
    let (_, memory) = world();
    let reader = open_reader(memory, Limits::ASSIGNED, wall());
    let line = branch(&reader, 1);
    let interest = |fields: &[u16]| fields.iter().map(|&at| Interest { column: column(STATE, Field::Value(at)), keys: Keys::All }).collect::<Vec<_>>();
    let union = |reader: &Reader| reader.inner.lanes().interest();
    let columns = |fields: &[u16]| fields.iter().map(|&at| column(STATE, Field::Value(at))).collect::<Vec<_>>();
    let map = reader.asker();
    let widgets = reader.asker();
    map.declare(&line, &interest(&[0, 1]));
    widgets.declare(&line, &interest(&[1, 2, 2]));
    reader.interest(&line, &interest(&[3]));
    assert_eq!(union(&reader), columns(&[0, 1, 2, 3]), "every asker's columns, once each");
    widgets.declare(&line, &interest(&[2]));
    assert_eq!(union(&reader), columns(&[0, 1, 2, 3]), "a column one asker gives up stays while another still wants it");
    drop(map);
    assert_eq!(union(&reader), columns(&[2, 3]), "a dropped asker withdraws only its own columns");
    reader.interest(&line, &[]);
    assert_eq!(union(&reader), columns(&[2]));
    drop(widgets);
    assert_eq!(union(&reader), columns(&[]));
    let late = reader.asker();
    drop(reader);
    late.declare(&line, &interest(&[0]));
    drop(late);
}

#[test]
fn a_reader_without_a_pool_decodes_and_moves_every_column_on_the_calling_thread() {
    let pool = Arc::new(rayon::ThreadPoolBuilder::new().num_threads(2).build().expect("a two-thread pool"));
    let here = std::thread::current().id();
    let columns: Vec<ColumnId> = (0..STATE_KINDS.len() as u16).map(|at| column(STATE, Field::Value(at))).chain([column(STATE, Field::Alive), column(STATE, Field::Read)]).collect();
    let hours = [700, 4_000, 7_500];
    let mut read = Vec::new();
    for threads in [Threads::Inline, Threads::Pool(Arc::clone(&pool))] {
        let memory = Arc::new(build(7, &three_runs(), KEYS, 4, 400).memory);
        let mut reader = Reader::with_threads(Arc::clone(&memory) as Arc<dyn Source>, Limits::ASSIGNED, wall(), threads.clone());
        Arc::get_mut(&mut reader.inner).expect("a reader no one else holds yet").inline = 0;
        let line = branch(&reader, 1);
        let generation = Generation::new(0);
        let mut batch = reader.batch(&generation);
        let asked: Vec<(Hour, ColumnId)> = hours.iter().flat_map(|&hour| columns.iter().map(move |&column| (hour, column))).collect();
        let slots: Vec<_> = asked.iter().map(|&(hour, column)| batch.column(&reader_at(&reader, &line, hour), column, Keys::All)).collect();
        let mut answers = batch.run(None);
        let got: Vec<Vec<(Key, Cell<'static>)>> =
            slots.into_iter().map(|slot| answers.take(slot).expect("a column at a recorded hour").values.iter().map(|(key, cell)| (key, cell.into_owned())).collect()).collect();
        let on = memory.decoded_on();
        match threads {
            Threads::Inline => assert_eq!(on, HashSet::from([here]), "a reader without a pool decodes on the calling thread alone"),
            Threads::Pool(_) | Threads::Global => assert!(!on.is_empty() && !on.contains(&here), "a reader given a pool decodes on that pool"),
        }
        read.push(got);
    }
    assert_eq!(read[0], read[1], "the same answers with and without a pool");
}

#[test]
fn the_recorder_s_sections_the_census_and_the_spool_branch_come_through_one_open_of_the_file() {
    use recording_format::marks::{TIMINGS, hidden_log, timings_spec};
    use recording_format::{Class, ColumnKind, FileWriter, RecordingFile, RunStart, StartReason, TableSpec};
    let run = RunId(0);
    let mut writer = FileWriter::create(Vec::new()).expect("a file in memory");
    let form = writer.form(hidden_log(TIMINGS));
    let (state, timings) = {
        let started = writer.begin_run(run, RunStart { first: 0, reason: StartReason::Start, join: None, candidates: Vec::new(), branch: Some(77), loaded: None }).expect("a run begins");
        (started.declare(TableSpec::state(STATE, Refresh::Hourly, false, &[(ColumnKind::Number, Class::Hourly)])), started.declare(timings_spec(form)))
    };
    for hour in 0..=40 {
        let held = writer.run(run).expect("the run is open");
        if hour == 0 {
            let table = held.state(state).expect("the declared table");
            let ordinal = table.born(7);
            table.set(ordinal, 0, recording_format::Cell::number(5));
        }
        if hour % 3 != 0 {
            let cells = [1, i64::from(hour) * 1_000, 4_096, 0].map(recording_format::Cell::number);
            held.log(timings).expect("the timings").born(0, &cells);
        }
        writer.end_hour(run, hour).expect("an hour ends");
    }
    writer.named("recorder.records", &[1, 2, 3]).expect("a named section");
    writer.finish_run(run).expect("the run finishes");
    let bytes = writer.into_sink();
    let reader = Reader::open_with(Arc::new(bytes.clone()), Limits::ASSIGNED, Threads::Inline).expect("the reader opens the file");
    assert!(reader.file().is_some(), "the reader's own open of the file serves the recorder's records");
    assert_eq!(reader.named("recorder.records"), Ok(Some(vec![1, 2, 3])));
    assert_eq!(reader.named("recorder.none"), Ok(None));
    let census = reader.census().expect("the file's bytes, counted");
    assert_eq!(census.total(), bytes.len() as u64, "every byte of the file is counted once");
    assert_eq!(Some(census), RecordingFile::open(Arc::new(bytes)).ok().and_then(|file| file.census().ok()), "the census is the file crate's own");
    assert_eq!(reader.branches().runs[0].spool_branch, Some(77));
    let form = reader.form(TIMINGS, 0).current().expect("the recorder's timings");
    let line = reader.line(0, &Choices::default()).expect("the session's line");
    let generation = Generation::new(0);
    for hour in 0..=40 {
        let mut batch = reader.batch(&generation);
        let slot = batch.appended(&reader_at(&reader, &line, hour), TableId::Carry(form));
        let got = batch.run(None).take(slot).expect("an hour's timings");
        if hour % 3 == 0 {
            assert!(got.rows.is_empty(), "hour {hour}: no row is timings not recorded");
        } else {
            assert_eq!(got.row(0).map(|(_, cells)| cells[1].clone()), Some(Cell::Value(Scalar::Int(i64::from(hour) * 1_000))), "hour {hour}");
        }
    }
    let (_, memory) = world();
    let held = open_reader(memory, Limits::ASSIGNED, wall());
    assert!(held.file().is_none());
    assert_eq!(held.named("recorder.records").err().map(|refused| refused.name), Some("no file"));
    assert_eq!(held.census().err().map(|refused| refused.name), Some("no file"));
}

fn own_rows(world: &World, run: RunId, form: crate::FormId, hour: Hour) -> Option<BTreeSet<Key>> {
    let truth = world.table(run, TableId::Form(form));
    values(&truth.standing_at(hour)).then(|| (0..truth.keys.len()).filter(|&ordinal| truth.alive(ordinal, hour)).map(|ordinal| truth.keys[ordinal]).collect())
}

#[test]
fn a_carried_join_carries_each_dataset_its_carry_table_says_was_seeded_and_no_other() {
    in_every_mode(a_carried_join_carries_each_dataset_its_carry_table_says_was_seeded_and_no_other_in_a_mode);
}

fn a_carried_join_carries_each_dataset_its_carry_table_says_was_seeded_and_no_other_in_a_mode() {
    let (world, memory) = world();
    let reader = open_reader(memory, Limits::ASSIGNED, wall());
    let (long, short) = (branch(&reader, 1), branch(&reader, 2));
    assert!(short.joins[0].carried && !long.joins[0].carried);
    let generation = Generation::new(0);
    let mut rng = Rng::new(97);
    let not_carried = |title: &str| crate::carry::not_carried(title);
    let datasets = [(SEEDED, "Identities", false), (SEEDED_TABLE, "Identities#table", false), (UNSEEDED, "Raids", true), (UNSEEDED_TABLE, "Raids#table", true)];
    for _ in 0..60 {
        for (line, hour) in [(&short, rng.hour(3_000, 4_999)), (&long, rng.hour(6_000, 8_999)), (&long, rng.hour(0, 5_999))] {
            let (_, stretch) = stretch_at(line, hour).expect("a recorded hour");
            let at = reader_at(&reader, line, hour);
            let mut batch = reader.batch(&generation);
            let slots: Vec<_> = datasets.iter().map(|&(form, ..)| batch.carried(&at, form)).collect();
            let mut answers = batch.run(None);
            let joined = line.joins.iter().any(|join| join.child == stretch.run);
            for (&(form, title, refused), slot) in datasets.iter().zip(slots) {
                let got = answers.take(slot).unwrap_or_else(|why| panic!("{title} at hour {hour} is answered: {why:?}"));
                let note = match (stretch.run, joined, refused) {
                    (_, false, _) => None,
                    (RunId(2), true, false) => None,
                    (RunId(2), true, true) => Some(format!("{}: {NOT_SEEDED}", not_carried(title))),
                    (_, true, _) => Some(not_carried(title)),
                };
                assert_eq!(got.note.as_deref(), note.as_deref(), "hour {hour} of session {}: {title}, which its dataset's carry table governs", stretch.run.0);
                let Some(want) = own_rows(&world, stretch.run, form, hour) else { continue };
                let Carried::Table { keys, .. } = &got.body else { panic!("a dataset's carry is a table") };
                assert_eq!(keys.iter().copied().collect::<BTreeSet<_>>(), want, "hour {hour}: {title} with no carry law shows its session's own rows, carried or not");
            }
        }
    }
}

#[test]
fn a_damaged_log_block_costs_its_table_at_the_hours_it_holds_and_every_other_ask_reads() {
    in_every_mode(a_damaged_log_block_costs_its_table_at_the_hours_it_holds_and_every_other_ask_reads_in_a_mode);
}

fn a_damaged_log_block_costs_its_table_at_the_hours_it_holds_and_every_other_ask_reads_in_a_mode() {
    use recording_format::marks::{READS, hidden_log, reads_key, reads_spec};
    use recording_format::{Cell as Written, Class, ColumnKind, FileWriter, RecordingFile, RunStart, StartReason, TableSpec};
    let log_table = replay_data::rows::LOGS.into_iter().find(|table| table.schema().iter().all(|&kind| plain(kind))).expect("a log table of plain numbers");
    let state_table = replay_data::rows::TableId::ALL
        .into_iter()
        .find(|table| !replay_data::rows::LOGS.contains(table) && table.schema().len() >= 2 && table.schema().iter().all(|&kind| plain(kind)))
        .expect("a recorded table of plain numbers");
    let (log, state) = (TableId::from(log_table), TableId::from(state_table));
    let (first, last) = (0, 2_000);
    let run = RunId(0);
    let mut writer = FileWriter::create(Vec::new()).expect("a file in memory");
    let form = writer.form(hidden_log(READS));
    let (log_index, state_index, marks) = {
        let started = writer.begin_run(run, RunStart { first, reason: StartReason::Start, join: None, candidates: Vec::new(), branch: None, loaded: None }).expect("a run begins");
        let log_index = started.declare(TableSpec::log(log, &vec![ColumnKind::Number; log_table.schema().len()]));
        let state_index = started.declare(TableSpec::state(state, Refresh::Hourly, false, &vec![(ColumnKind::Number, Class::Hourly); state_table.schema().len()]));
        (log_index, state_index, started.declare(reads_spec(form)))
    };
    let zeros = vec![Written::number(0); log_table.schema().len()];
    let mut born: Vec<Hour> = Vec::new();
    for hour in first..=last {
        let held = writer.run(run).expect("the run is open");
        if hour == first {
            let table = held.state(state_index).expect("the state table");
            let ordinal = table.born(7);
            for field in 0..state_table.schema().len() as u16 {
                table.set(ordinal, field, Written::number(0));
            }
        }
        let rows = held.log(log_index).expect("the log");
        for _ in 0..hour % 10 {
            rows.born(50_000 + born.len() as Key, &zeros);
            born.push(hour);
        }
        if hour % 50 == 0 {
            held.log(marks).expect("the read marks").born(reads_key(state).expect("a recorded table's key"), &[Written::number(0), Written::number(0)]);
        }
        writer.end_hour(run, hour).expect("an hour ends");
        if hour % 300 == 0 {
            writer.commit().expect("a commit");
        }
    }
    writer.finish_run(run).expect("the run finishes");
    let mut bytes = writer.into_sink();
    let (damaged, marks_extent) = {
        let file = RecordingFile::open(Arc::new(bytes.clone())).expect("the written file");
        let dir = file.run_dir(run).expect("the run's directory");
        let blocks = &dir.table(log).expect("the log").log_blocks;
        assert!(blocks.len() >= 3, "the log spans at least three blocks");
        let reads = dir.table(TableId::Carry(form)).expect("the read marks").log_blocks[0].extent;
        ((blocks[1].first, blocks[1].last, blocks[1].extent), reads)
    };
    for extent in [damaged.2, marks_extent] {
        let at = (extent.offset + u64::from(extent.stored) / 2) as usize;
        bytes[at] ^= 0x5A;
    }
    let reader = open_file(bytes).expect("a file with a damaged log block opens");
    assert!(reader.census().is_ok(), "the census counts bytes, it reads no log block");
    let line = reader.line(0, &Choices::default()).expect("the session's line");
    let generation = Generation::new(0);
    let mut rng = Rng::new(103);
    let (low, high) = (damaged.0, damaged.1);
    let hours: Vec<Hour> = (0..150).map(|_| rng.hour(first, last)).chain([low, high, low - 1, high + 1, (low + high) / 2]).collect();
    let damage = format!("hours {low} to {high}");
    for hour in hours {
        let at = reader_at(&reader, &line, hour);
        let inside = low <= hour && hour <= high;
        let mut batch = reader.batch(&generation);
        let rows = batch.rows(&at, &[log, state]);
        let appended = batch.appended(&at, log);
        let births = batch.born(&line, log, hour..=hour);
        let values = batch.column(&at, column(state, Field::Value(0)), Keys::All);
        let sampled = batch.sampled(&at, state);
        let mut answers = batch.run(None);
        let rows = answers.take(rows).expect("rows are answered whatever one table holds");
        assert!(
            matches!(&*rows.frame().tables[state_table.index()], TableView::Complete(held) if held.len() == 1 && held.contains_key(7)),
            "hour {hour}: the state table reads beside a damaged log"
        );
        assert_eq!(rows.table_sampled_at(state_table), None, "hour {hour}: damaged read marks leave the sampled hour unknown");
        let values = answers.take(values).expect("a column beside a damaged log");
        assert!(matches!(values.values.get(7), Cell::Value(scalar) if scalar.number() == Some(0)), "hour {hour}: the state table's value");
        assert_eq!(values.sampled, None, "hour {hour}: damaged read marks leave a column's sampled hour unknown");
        assert!(matches!(answers.take(sampled), Err(Refusal::Refused { name: "damaged", .. })), "hour {hour}: the damaged read marks, refused by name");
        let log_view = &*rows.frame().tables[log_table.index()];
        let appended = answers.take(appended);
        let births = answers.take(births);
        let (from, to) = (born.partition_point(|&at| at < hour) as u64, born.partition_point(|&at| at <= hour) as u64);
        if inside {
            assert!(matches!(log_view, TableView::Unavailable { reason } if reason.starts_with("damaged") && reason.contains(&damage)), "hour {hour}: the log is damaged at the hours of its damaged block, not {log_view:?}");
            for refused in [appended.err(), births.err()] {
                assert!(matches!(&refused, Some(Refusal::Refused { name: "damaged", detail }) if detail.contains(&damage)), "hour {hour}: {refused:?}");
            }
        } else {
            let keys: Vec<Key> = (from..to).map(|row| 50_000 + Key::from(row)).collect();
            assert!(matches!(log_view, TableView::Complete(held) if held.len() == keys.len() && keys.iter().all(|&key| held.contains_key(key))), "hour {hour}: the log's rows away from its damaged block");
            let appended = appended.expect("the rows appended away from the damaged block");
            assert_eq!(appended.rows.iter().map(|row| row.key).collect::<Vec<_>>(), keys, "hour {hour}");
            let births = births.expect("births away from the damaged block");
            assert_eq!(births.stretches.iter().map(|(_, rows)| rows.clone()).collect::<Vec<_>>(), vec![from..to], "hour {hour}");
        }
    }
}

#[test]
fn a_run_keeps_the_hour_it_was_loaded_at_and_a_run_begun_otherwise_names_none() {
    use recording_format::{FileWriter, RunStart, StartReason};
    let mut writer = FileWriter::create(Vec::new()).expect("a file in memory");
    let runs = [(RunId(0), 0, StartReason::Start, None), (RunId(1), 10, StartReason::Load, Some(10)), (RunId(2), 20, StartReason::Load, Some(17))];
    for (run, first, reason, loaded) in runs {
        {
            let _started = writer.begin_run(run, RunStart { first, reason, join: None, candidates: Vec::new(), branch: None, loaded }).expect("a run begins");
        }
        for hour in first..first + 5 {
            writer.end_hour(run, hour).expect("an hour ends");
        }
        writer.finish_run(run).expect("the run finishes");
    }
    let reader = Reader::open(Arc::new(writer.into_sink()), Limits::ASSIGNED).expect("the reader opens the file");
    let loaded: Vec<(RunId, Hour, Option<Hour>)> = reader.branches().runs.iter().map(|run| (run.id, run.first, run.loaded)).collect();
    assert_eq!(loaded, vec![(RunId(0), 0, None), (RunId(1), 10, Some(10)), (RunId(2), 20, Some(17))], "the loaded hour is kept even when it was never written");
}
#[test]
fn a_read_of_a_revision_the_recorder_rewrote_is_withheld_by_name_never_called_damage() {
    let rewritten = recording_format::Refused::Superseded { revision: 3 };
    let through_io = crate::reader::unreadable(&std::io::Error::from(rewritten.clone()));
    assert_eq!(through_io.name, crate::SUPERSEDED, "a rewritten revision read through the file is named, not called damaged: {through_io}");
    let through_epoch = crate::reader::unreadable(&crate::file::damaged_epoch(rewritten.clone(), "Campaign", 0));
    assert_eq!(through_epoch.name, crate::SUPERSEDED, "a rewritten revision read through an epoch is named, not called damaged: {through_epoch}");
    let refusal = crate::Refusal::from(through_io);
    assert_eq!(refusal, crate::Refusal::Superseded);
    assert!(refusal.is_reading_withheld(), "the read is withheld, so the asker keeps its picture and asks again of the newest revision");
    assert_eq!(crate::Refusal::from(crate::Refused::new(rewritten.name(), rewritten.to_string())), crate::Refusal::Superseded, "and so it is when the file names it directly");
    let damaged = crate::reader::unreadable(&std::io::Error::from(recording_format::Refused::Damaged { what: "an extent", detail: "differs from its check".to_owned() }));
    assert_eq!(damaged.name, "damaged", "real damage is still damage");
}
#[test]
fn a_forked_parent_keeps_its_own_tip_and_a_continued_one_gives_it_up() {
    use crate::source::{Parent, RunInfo, Segment};
    let run = |id: u32, first: Hour, last: Hour, parent: Option<(u32, Hour)>| RunInfo {
        id: RunId(id),
        first,
        last,
        live: false,
        loaded: None,
        segments: vec![Segment { first, last, gap_after: None }],
        parent: parent.map(|(run, hour)| Parent { run: RunId(run), hour, evidence: crate::Evidence::Counters, carried: true, rereads: false }),
        candidates: Vec::new(),
        spool_branch: Some(u64::from(id)),
        tables: Vec::new(),
    };
    let tips = |runs: &[RunInfo]| crate::Branches::of(runs).branches.iter().map(|branch| branch.tip.0).collect::<Vec<_>>();
    assert_eq!(tips(&[run(0, 0, 60, None), run(1, 30, 40, Some((0, 30))), run(2, 30, 45, Some((0, 30)))]), [0, 1, 2], "two loads from inside a session leave its own play through its end a line of its own");
    assert_eq!(tips(&[run(0, 0, 60, None), run(1, 61, 90, Some((0, 61)))]), [1], "a session gone on from its end is no line of its own");
    assert_eq!(tips(&[run(0, 0, 60, None), run(1, 61, 90, Some((0, 61))), run(2, 30, 45, Some((0, 30)))]), [1, 2], "a session gone on from its end and loaded from inside is the line that went on");
    assert_eq!(tips(&[run(0, 0, 20, None), run(1, 40, 60, Some((0, 21))), run(2, 30, 45, Some((0, 30)))]), [1, 2], "two sessions after its end both go on from it");
    let mut unrecorded = run(2, 40, 50, Some((1, 40)));
    unrecorded.candidates = [0, 1].map(|parent| Parent { run: RunId(parent), hour: 40, evidence: crate::Evidence::Unrecorded, carried: false, rereads: false }).to_vec();
    let runs = [run(0, 0, 20, None), run(1, 5, 15, Some((0, 5))), unrecorded];
    let branches = crate::Branches::of(&runs);
    let chosen = |choices: &Choices| branches.tips(choices).iter().map(|branch| branch.tip.0).collect::<Vec<_>>();
    assert_eq!(chosen(&Choices::default()), [0, 2]);
    let mut choices = Choices::default();
    choices.parents.insert(RunId(2), Some(crate::Candidate { run: RunId(0), hour: 40, evidence: crate::Evidence::Chosen }));
    assert_eq!(chosen(&choices), [1, 2], "a session another goes on from by choice gives up its tip, and the one it left takes its own back");
}

#[test]
fn two_choices_of_a_load_s_parent_cut_at_different_hours_are_two_lines_and_each_reads_its_own_hours() {
    use recording_format::{Candidate, Evidence, FileWriter, Join, RunStart, StartReason};
    let mut writer = FileWriter::create(Vec::new()).expect("a file in memory");
    let offered = [30, 27].map(|hour| Candidate { parent: RunId(0), hour, evidence: Evidence::Unconfirmed }).to_vec();
    let join = Join { parent: RunId(0), hour: 30, evidence: Evidence::Unconfirmed, carried: false };
    let runs = [(RunId(0), 0, 50, StartReason::Start, None, Vec::new()), (RunId(1), 30, 60, StartReason::Load, Some(join), offered)];
    for (run, first, last, reason, join, candidates) in runs {
        {
            let _started = writer.begin_run(run, RunStart { first, reason, join, candidates, branch: None, loaded: Some(first).filter(|_| join.is_some()) }).expect("a run begins");
        }
        for hour in first..=last {
            writer.end_hour(run, hour).expect("an hour ends");
        }
        writer.finish_run(run).expect("the run finishes");
    }
    let reader = Reader::open(Arc::new(writer.into_sink()), Limits::ASSIGNED).expect("the reader opens the file");
    let at_30 = reader.line(1, &Choices::default()).expect("the line through the written parent");
    let mut choices = Choices::default();
    choices.parents.insert(RunId(1), Some(crate::Candidate { run: RunId(0), hour: 27, evidence: crate::Evidence::Chosen }));
    let at_27 = reader.line(1, &choices).expect("the line through the chosen parent");
    let stretches = |line: &Line| line.stretches.iter().map(|stretch| (stretch.run.0, stretch.first, stretch.last)).collect::<Vec<_>>();
    assert_eq!(stretches(&at_30), [(0, 0, 29), (1, 30, 60)]);
    assert_eq!(stretches(&at_27), [(0, 0, 26), (1, 30, 60)]);
    assert_eq!((reader.loads(&at_30), reader.loads(&at_27)), (vec![30], vec![30]), "each line's save load is the hour its loaded session begins");
    assert_eq!(reader.place(&at_30, 28), Place::Recorded { run: 0, ordinal: 28 }, "the line cut at 30 holds hour 28 after the line cut at 27 was resolved");
    assert!(matches!(reader.place(&at_27, 28), Place::Gap(gap) if (gap.first, gap.last) == (27, 29)), "the line cut at 27 does not hold hour 28");
    assert_ne!(at_30.id, at_27.id, "the same sessions cut at another hour are another line");
    assert_eq!(reader.line(1, &Choices::default()).expect("the written parent again").id, at_30.id, "the same choice resolved again is the same line");
    assert!(matches!(reader.place(&at_27, 28), Place::Gap(gap) if (gap.first, gap.last) == (27, 29)), "resolving the line cut at 30 again leaves the line cut at 27 its own hours");
}

#[test]
fn kept_decoders_survive_zero_cache_and_constant_epochs_move_both_ways_without_rebuild() {
    use recording_format::{Cell as Written, Class, ColumnKind, FileWriter, RunStart, StartReason, TableSpec};
    let run = RunId(0);
    let mut writer = FileWriter::create(Vec::new()).expect("a file in memory");
    let state = {
        let started = writer.begin_run(run, RunStart { first: 0, reason: StartReason::Start, join: None, candidates: Vec::new(), branch: None, loaded: None }).expect("a run begins");
        started.declare(TableSpec::state(
            STATE,
            Refresh::Hourly,
            false,
            &[(ColumnKind::Number, Class::Hourly), (ColumnKind::Number, Class::Hourly), (ColumnKind::Number, Class::Hourly)],
        ))
    };
    for hour in 0..=60 {
        let held = writer.run(run).expect("the run is open");
        let table = held.state(state).expect("the state table");
        if hour == 0 {
            let ordinal = table.born(1);
            table.set(ordinal, 0, Written::number(10));
            table.set(ordinal, 1, Written::number(99));
            table.set(ordinal, 2, Written::number(5));
        } else {
            let ordinal = table.ordinal(1).expect("born row");
            table.set(ordinal, 0, Written::number(10 + i64::from(hour)));
            table.set(ordinal, 2, Written::number(5 + i64::from(hour)));
        }
        writer.end_hour(run, hour).expect("an hour ends");
    }
    writer.finish_run(run).expect("the run finishes");
    let reader = Reader::open_with(Arc::new(writer.into_sink()), Limits { epoch_cache: 0, materialised: 0 }, Threads::Inline).expect("reader opens");
    let line = reader.line(0, &Choices::default()).expect("line");
    let generation = Generation::new(0);
    let changing = column(STATE, Field::Value(0));
    let constant = column(STATE, Field::Value(1));
    let unkept = column(STATE, Field::Value(2));
    let kept = reader.kept_asker();
    kept.declare(&line, &[Interest { column: changing, keys: Keys::All }, Interest { column: constant, keys: Keys::All }]);

    let mut batch = reader.batch(&generation);
    let s0 = batch.column(&reader_at(&reader, &line, 0), changing, Keys::All);
    let s1 = batch.column(&reader_at(&reader, &line, 0), constant, Keys::All);
    let mut answers = batch.run(None);
    assert_eq!(answers.take(s0).expect("hour 0 changing").values.get(1).into_owned(), Cell::Value(Scalar::Int(10)));
    assert_eq!(answers.take(s1).expect("hour 0 constant").values.get(1).into_owned(), Cell::Value(Scalar::Int(99)));
    drop(answers);
    let after_open = reader.lane_work().rebuilt;
    assert_eq!(after_open, 2);
    assert!(reader.memory().kept_epochs > 0, "kept streaming decoder is counted under kept_epochs");

    for hour in (5..=55).step_by(5) {
        let mut batch = reader.batch(&generation);
        let slot = batch.column(&reader_at(&reader, &line, hour), changing, Keys::All);
        let mut answers = batch.run(None);
        assert_eq!(answers.take(slot).expect("kept changing").values.get(1).into_owned(), Cell::Value(Scalar::Int(10 + i64::from(hour))));
    }
    assert_eq!(reader.lane_work().rebuilt, after_open, "kept streaming decoder survives zero epoch_cache without rebuilds");

    let mut prev = 0;
    for hour in [50, 5, 40, 0, 60, 12] {
        let mut batch = reader.batch(&generation);
        let slot = batch.column(&reader_at(&reader, &line, hour), constant, Keys::All);
        let mut answers = batch.run(None);
        let got = answers.take(slot).expect("constant");
        assert_eq!(got.values.touched_since(prev), Some(&[][..]), "constant epoch from {prev} to {hour} reports no touched ordinals");
        assert_eq!(got.values.get(1).into_owned(), Cell::Value(Scalar::Int(99)));
        prev = hour;
    }
    assert_eq!(reader.lane_work().rebuilt, after_open, "constant epoch moves forward and backward with zero rebuilds");

    let before_unkept = reader.lane_work().rebuilt;
    for hour in [0, 5] {
        let mut batch = reader.batch(&generation);
        let slot = batch.column(&reader_at(&reader, &line, hour), unkept, Keys::All);
        assert!(batch.run(None).take(slot).is_ok());
    }
    assert_eq!(reader.lane_work().rebuilt, before_unkept + 2, "unkept column decoder is still evicted at zero cache");
}

#[test]
fn column_and_alive_events_since_yield_exact_per_hour_changes_in_every_mode() {
    in_every_mode(column_and_alive_events_since_yield_exact_per_hour_changes_in_a_mode);
}

fn column_and_alive_events_since_yield_exact_per_hour_changes_in_a_mode() {
    let (_, memory) = world();
    let reader = open_reader(Arc::clone(&memory), Limits::ASSIGNED, wall());
    let line = branch(&reader, 1);
    let generation = Generation::new(0);
    let cols: Vec<ColumnId> = (0..STATE_KINDS.len() as u16).map(|at| column(STATE, Field::Value(at))).collect();
    let kept = reader.kept_asker();
    let mut interest: Vec<Interest> = cols.iter().map(|&column| Interest { column, keys: Keys::All }).collect();
    interest.push(Interest { column: column(STATE, Field::Alive), keys: Keys::All });
    kept.declare(&line, &interest);

    let mut prev = 100;
    let (mut prior_alive, mut prior_cols): (HashMap<u32, Option<Born>>, Vec<HashMap<u32, Cell<'static>>>) = {
        let mut batch = reader.batch(&generation);
        let a = batch.alive_events(&reader_at(&reader, &line, prev), STATE, Keys::All);
        let c: Vec<_> = cols.iter().map(|&col| batch.column_events(&reader_at(&reader, &line, prev), col, Keys::All)).collect();
        let mut answers = batch.run(None);
        let alive = answers.take(a).expect("alive");
        let pa: HashMap<u32, Option<Born>> = (0..alive.keys.ordinals() as u32).map(|ord| (ord, alive.keys.born(ord))).collect();
        let pc: Vec<HashMap<u32, Cell<'static>>> = c
            .into_iter()
            .map(|slot| {
                let col = answers.take(slot).expect("col");
                (0..col.values.ordinals() as u32).map(|ord| (ord, col.values.at(ord).into_owned())).collect()
            })
            .collect();
        (pa, pc)
    };
    let mut checked = 0usize;
    for step in [1, 3, 7, 12, 24, 5, 19] {
        let next = prev + step;
        let from_at = reader_at(&reader, &line, prev);
        let to_at = reader_at(&reader, &line, next);
        let mut batch = reader.batch(&generation);
        let alive_slot = batch.alive_events(&to_at, STATE, Keys::All);
        let alive_moves = batch.moves(&from_at, &to_at, column(STATE, Field::Alive));
        let col_slots: Vec<_> = cols.iter().map(|&col| (batch.column_events(&to_at, col, Keys::All), batch.moves(&from_at, &to_at, col))).collect();
        let mut answers = batch.run(None);
        let alive = answers.take(alive_slot).expect("alive");
        let want_alive = answers.take(alive_moves).expect("alive moves");
        if let (Some(events), Moves::Set(expected)) = (alive.keys.events_since(prev), want_alive) {
            let mut got = Vec::new();
            for (hour, ord, born) in events {
                let before = prior_alive.get(&ord).copied().flatten();
                if before == born {
                    continue;
                }
                prior_alive.insert(ord, born);
                if let Some(key) = alive.keys.key(ord) {
                    got.push((hour, key, born.is_some()));
                }
            }
            let want: Vec<(Hour, Key, bool)> = expected.into_iter().map(|(hour, key, cell)| (hour, key, matches!(cell, Cell::Value(_)))).collect();
            assert_eq!(got, want, "alive events {prev}..={next}");
            checked += 1;
        } else {
            prior_alive = (0..alive.keys.ordinals() as u32).map(|ord| (ord, alive.keys.born(ord))).collect();
        }
        for (index, (col_slot, move_slot)) in col_slots.into_iter().enumerate() {
            let col = answers.take(col_slot).expect("column");
            let want_col = answers.take(move_slot).expect("column moves");
            if let (Some(events), Moves::Set(expected)) = (col.values.events_since(prev), want_col) {
                let mut got = Vec::new();
                for (hour, ord, cell) in events {
                    let owned = cell.into_owned();
                    let before = prior_cols[index].get(&ord).cloned().unwrap_or(Cell::Absent);
                    if before == owned {
                        continue;
                    }
                    prior_cols[index].insert(ord, owned.clone());
                    if let Some(key) = col.values.key(ord) {
                        got.push((hour, key, owned));
                    }
                }
                assert_eq!(got, expected, "column {index} events {prev}..={next}");
                checked += 1;
            } else {
                prior_cols[index] = (0..col.values.ordinals() as u32).map(|ord| (ord, col.values.at(ord).into_owned())).collect();
            }
        }
        prev = next;
    }
    assert!(checked > 0, "at least one in-epoch forward step checked events_since");
}

#[test]
fn table_changes_matches_batch_changed_and_rows_since_matches_rows() {
    let table = replay_data::rows::TableId::ALL
        .into_iter()
        .find(|table| {
            let schema = table.schema();
            schema.len() >= 2
                && schema.iter().all(|&kind| {
                    matches!(
                        crate::source::kind_of(kind),
                        crate::Kind::U8 | crate::Kind::U16 | crate::Kind::U32 | crate::Kind::I32 | crate::Kind::U64 | crate::Kind::I64 | crate::Kind::Bool
                    )
                })
        })
        .expect("a recorded table of plain numbers");
    let kinds: Vec<crate::Kind> = table.schema().iter().map(|&kind| crate::source::kind_of(kind)).collect();
    let id = TableId::from(table);
    let setup = fixture::Setup { state: id, kinds: kinds.clone(), owner: None, tiny: true, capture: replay_data::scope::CaptureMode::Map, ..fixture::Setup::standard() };
    let built = build_with(73, &three_runs(), KEYS, 4, 400, &setup);
    let reader = open_reader(Arc::new(built.memory), Limits::ASSIGNED, wall());
    let line = branch(&reader, 1);
    let generation = Generation::new(0);
    let cols: Vec<ColumnId> = (0..kinds.len() as u16).map(|at| column(id, Field::Value(at))).collect();
    let all_mask: u64 = (1u64 << kinds.len()) - 1;
    let mut prev = 100;
    for next in [101, 102, 105, 110, 125] {
        let from = reader_at(&reader, &line, prev);
        let to = reader_at(&reader, &line, next);
        let mut batch = reader.batch(&generation);
        let changed_slot = batch.changed(&from, &to, &cols);
        let mask_slot = batch.table_changes(&from, &to, &[(id, all_mask)]);
        let full_rows_slot = batch.rows(&to, &[id]);
        let since_rows_slot = batch.rows_since(&to, &[id], prev);
        let mut answers = batch.run(None);
        let changed = answers.take(changed_slot).expect("changed");
        let mask_changes = answers.take(mask_slot).expect("table_changes");
        let any_changed = match changed {
            Changed::Whole(_) => true,
            Changed::Keys { born, died, revived, cells } => !born.is_empty() || !died.is_empty() || !revived.is_empty() || cells.iter().any(|(_, keys)| !keys.is_empty()),
        };
        let mask_any = match mask_changes.changed_fields(table) {
            None => true,
            Some(mask) => mask != 0,
        };
        assert_eq!(mask_any, any_changed, "table_changes vs changed on {prev}..={next}");
        let full_rows = answers.take(full_rows_slot).expect("rows");
        let since_rows = answers.take(since_rows_slot).expect("rows_since");
        if since_rows.kept_unchanged(table) {
            assert!(!any_changed, "kept_unchanged only when table had no changes on {prev}..={next}");
        } else {
            let full_len = match &*full_rows.frame().tables[table.index()] {
                TableView::Complete(rows) | TableView::Truncated { rows, .. } => Some(rows.len()),
                _ => None,
            };
            let since_len = match &*since_rows.frame().tables[table.index()] {
                TableView::Complete(rows) | TableView::Truncated { rows, .. } => Some(rows.len()),
                _ => None,
            };
            assert_eq!(since_len, full_len, "rows_since row count on {prev}..={next}");
        }
        prev = next;
    }
}

#[test]
fn reopen_with_reuses_unchanged_runs_and_reads_appended_run() {
    use recording_format::{Carry, Class, ColumnKind, Evidence as Written, FileWriter, FormDecl, FormKind, Join, Refresh, RunStart, Seed, StartReason, TableSpec};

    struct Snapshot(std::sync::Mutex<Vec<u8>>);

    impl crate::ReadAt for Snapshot {
        fn len(&self) -> std::io::Result<u64> {
            Ok(self.0.lock().unwrap().len() as u64)
        }

        fn read_at(&self, at: u64, out: &mut [u8]) -> std::io::Result<()> {
            self.0.lock().unwrap().read_at(at, out)
        }
    }

    let mut writer = FileWriter::create(Vec::new()).expect("writer");
    writer.fact("session facts", 1, b"campaign").unwrap();
    let spec = || TableSpec::state(STATE, Refresh::Hourly, false, &[(ColumnKind::Number, Class::Hourly)]);

    let idx0 = {
        let run = writer.begin_run(RunId(0), RunStart { first: 0, reason: StartReason::Start, join: None, candidates: Vec::new(), branch: Some(1), loaded: None }).expect("run 0");
        run.declare(spec())
    };
    for hour in 0..=4 {
        {
            let st = writer.run(RunId(0)).expect("open 0").state(idx0).expect("state 0");
            st.standing(recording_format::Standing::Complete);
            let o = if hour == 0 { st.born(10) } else { st.ordinal(10).unwrap() };
            st.set(o, 0, recording_format::Cell::number(100 + hour as i64));
        }
        writer.end_hour(RunId(0), hour).expect("end hour 0");
    }
    writer.finish_run(RunId(0)).expect("finish 0");
    let snap0 = Arc::new(Snapshot(std::sync::Mutex::new(writer.sink().clone())));
    let reader0 = Reader::open_with(snap0.clone(), Limits::ASSIGNED, Threads::Inline).expect("open run 0");

    let idx1 = {
        let points = |name: &str| FormDecl::fact(name.to_owned(), FormKind::Points, Carry::Local, Seed::Run, false);
        let score = writer.form(points("Score"));
        writer.form(points("Score#table"));
        let join = Some(Join { parent: RunId(0), hour: 5, evidence: Written::Only, carried: false });
        let run = writer.begin_run(RunId(1), RunStart { first: 5, reason: StartReason::Load, join, candidates: Vec::new(), branch: Some(1), loaded: Some(5) }).expect("run 1");
        run.declare(TableSpec::state(TableId::Form(score), Refresh::Hourly, false, &[(ColumnKind::Number, Class::Hourly)]));
        run.declare(spec())
    };
    for hour in 5..=8 {
        {
            let st = writer.run(RunId(1)).expect("open 1").state(idx1).expect("state 1");
            st.standing(recording_format::Standing::Complete);
            let o = if hour == 5 { st.born(10) } else { st.ordinal(10).unwrap() };
            st.set(o, 0, recording_format::Cell::number(200 + hour as i64));
        }
        writer.end_hour(RunId(1), hour).expect("end hour 1");
    }
    writer.finish_run(RunId(1)).expect("finish 1");
    let bytes1: Arc<dyn crate::ReadAt + Send + Sync> = Arc::new(writer.into_sink());

    let fresh = Reader::open_with(Arc::clone(&bytes1), Limits::ASSIGNED, Threads::Inline).expect("fresh open");
    let reopened = reader0.reopen_with(bytes1, Threads::Inline).expect("reopen_with");
    snap0.0.lock().unwrap().clear();
    let (_, facts) = reopened.facts().slice("session facts").unwrap();
    let mut bytes = [0; 8];
    facts.read_at(0, &mut bytes).expect("reopened facts use the newer snapshot");
    assert_eq!(&bytes, b"campaign");
    assert_eq!(reopened.branches(), fresh.branches());

    let line_re = reopened.line(1, &Choices::default()).expect("reopened line");
    let line_fr = fresh.line(1, &Choices::default()).expect("fresh line");
    let generation = Generation::new(0);
    for hour in [0, 4, 5, 8] {
        let mut b1 = reopened.batch(&generation);
        let s1 = b1.column(&reader_at(&reopened, &line_re, hour), column(STATE, Field::Value(0)), Keys::All);
        let v1 = b1.run(None).take(s1).expect("reopened value");
        let mut b2 = fresh.batch(&generation);
        let s2 = b2.column(&reader_at(&fresh, &line_fr, hour), column(STATE, Field::Value(0)), Keys::All);
        let v2 = b2.run(None).take(s2).expect("fresh value");
        assert_eq!(v1.values.get(10), v2.values.get(10), "hour {hour}");
    }
}

#[test]
fn a_session_that_read_again_the_hour_its_parent_read_last_leaves_that_hour_to_the_parent() {
    use recording_format::{Cell as Written, Class, ColumnKind, Evidence, FileWriter, Join, RunStart, StartReason, TableSpec};
    const JOIN: Hour = 10;
    const REFUSED: &str = "event ledger first/branch/recovery interval is partial";
    let clock = replay_data::rows::TableId::Clock;
    let unit = (0..clock.schema().len()).find(|&column| clock.field_name(column) == Some("unit")).expect("the clock's unit counter") as u16;
    let daily = TableId::Recorded(u16::MAX - 3);
    let notes = TableId::Recorded(u16::MAX - 4);
    let written = |child_unit: i64, loaded: Option<Hour>| {
        let mut writer = FileWriter::create(Vec::new()).expect("a file in memory");
        let join = Join { parent: RunId(0), hour: JOIN, evidence: Evidence::Only, carried: true };
        for (run, first, last, join) in [(RunId(0), 0, JOIN, None), (RunId(1), JOIN, 20, Some(join))] {
            let reason = if join.is_some() { StartReason::Branch } else { StartReason::Start };
            let (clock_at, log_at, daily_at, notes_at) = {
                let started = writer.begin_run(run, RunStart { first, reason, join, candidates: Vec::new(), branch: None, loaded: loaded.filter(|_| join.is_some()) }).expect("a run begins");
                let counters = vec![(ColumnKind::Number, Class::Hourly); usize::from(unit) + 1];
                (
                    started.declare(TableSpec::state(TableId::from(clock), Refresh::Hourly, false, &counters)),
                    started.declare(TableSpec::log(LOG, &[ColumnKind::Number])),
                    started.declare(TableSpec::state(daily, Refresh::Daily { slot: 5 }, false, &[(ColumnKind::Number, Class::Rare)])),
                    started.declare(TableSpec::log(notes, &[ColumnKind::Number])),
                )
            };
            for hour in first..=last {
                let held = writer.run(run).expect("the run is open");
                let counter = if run.0 == 1 && hour == JOIN { child_unit } else { 100 + i64::from(hour) };
                let table = held.state(clock_at).expect("the clock");
                let row = if hour == first { table.born(0) } else { table.ordinal(0).expect("the clock's row") };
                table.set(row, unit, Written::number(counter));
                if hour == first {
                    let table = held.state(daily_at).expect("the daily table");
                    let row = table.born(1);
                    table.set(row, 0, Written::number(i64::from(run.0)));
                }
                let rereading = run.0 == 1 && hour == JOIN;
                let refused = held.lexicon().id(REFUSED);
                let log = held.log(log_at).expect("the event log");
                if rereading {
                    log.standing(recording_format::Standing::Unavailable(refused));
                } else {
                    log.standing(recording_format::Standing::Complete);
                    log.born(Key::from(run.0) << 32 | Key::from(hour as u32), &[Written::number(i64::from(run.0) * 1_000 + i64::from(hour))]);
                }
                let notes = writer.run(run).expect("the run is open").log(notes_at).expect("the notes");
                notes.standing(recording_format::Standing::Complete);
                notes.born(Key::from(run.0) << 32 | Key::from(hour as u32), &[Written::number(i64::from(run.0) * 1_000 + i64::from(hour))]);
                writer.end_hour(run, hour).expect("an hour ends");
            }
            writer.finish_run(run).expect("the run finishes");
        }
        Reader::open(Arc::new(writer.into_sink()), Limits::ASSIGNED).expect("the reader opens the file")
    };
    let stretches = |line: &Line| line.stretches.iter().map(|stretch| (stretch.run.0, stretch.first, stretch.last)).collect::<Vec<_>>();
    let generation = Generation::new(0);
    let appended = |reader: &Reader, line: &Line, hour: Hour| {
        let mut batch = reader.batch(&generation);
        let slot = batch.appended(&reader_at(reader, line, hour), LOG);
        let got = batch.run(None).take(slot).expect("the rows appended in a recorded hour");
        let values: Vec<Cell<'static>> = (0..got.rows.len()).filter_map(|index| got.row(index)).map(|(_, cells)| cells[0].clone()).collect();
        (got.run, got.standing, values)
    };

    let reader = written(100 + i64::from(JOIN), None);
    let line = reader.line(1, &Choices::default()).expect("the joined line");
    assert_eq!(stretches(&line), [(0, 0, JOIN), (1, JOIN + 1, 20)], "the session that read the parent's last hour again leaves that hour to the parent");
    assert_eq!(appended(&reader, &line, JOIN), (RunId(0), Standing::Complete, vec![Cell::Value(Scalar::Int(i64::from(JOIN)))]), "the join hour's events are the parent's complete copy");
    assert_eq!(appended(&reader, &line, JOIN + 1), (RunId(1), Standing::Complete, vec![Cell::Value(Scalar::Int(1_000 + i64::from(JOIN) + 1))]), "the session's own events follow, each once");
    assert_eq!(reader.place(&line, JOIN), Place::Recorded { run: 0, ordinal: JOIN as u32 });
    let mut batch = reader.batch(&generation);
    let slot = batch.sampled(&reader_at(&reader, &line, JOIN + 1), daily);
    assert_eq!(batch.run(None).take(slot).expect("a daily table's reading").last, Some(JOIN), "the session's own reading of the join hour is still its last read of a daily table");
    let born = |hours: std::ops::RangeInclusive<Hour>| {
        let mut batch = reader.batch(&generation);
        let slot = batch.born(&line, notes, hours);
        batch.run(None).take(slot).expect("the rows born in the hours").stretches.iter().map(|(stretch, rows)| (stretch.run.0, rows.end - rows.start)).filter(|&(_, count)| count > 0).collect::<Vec<_>>()
    };
    assert_eq!(born(JOIN..=JOIN), [(0, 1)], "the join hour holds the parent's rows alone");
    assert_eq!(born(JOIN + 1..=JOIN + 1), [(1, 2)], "the session's rows of the hour it read again come into view with its first own hour");

    for (reader, why) in [(written(100 + i64::from(JOIN) - 50, None), "a counter behind the parent's reading"), (written(100 + i64::from(JOIN), Some(JOIN - 1)), "a load of the hour before")] {
        let line = reader.line(1, &Choices::default()).expect("the joined line");
        assert_eq!(stretches(&line), [(0, 0, JOIN - 1), (1, JOIN, 20)], "{why} keeps the join hour the session's own");
        assert_eq!(appended(&reader, &line, JOIN).1, Standing::Unavailable(Arc::from(REFUSED)), "{why}: the session's own copy, refusal and all");
    }
}

#[test]
fn log_amended_checks_exact_hours_inside_an_amendment_block() {
    use recording_format::{ColumnKind, FileWriter, RunStart, StartReason, TableSpec};
    let log_table = replay_data::rows::LOGS
        .iter()
        .copied()
        .find(|table| !table.schema().is_empty() && ColumnKind::of(table.schema()[0]) == ColumnKind::Number)
        .expect("a log table with a numeric first column");
    let cols: Vec<ColumnKind> = log_table.schema().iter().map(|&kind| ColumnKind::of(kind)).collect();
    let run = RunId(0);
    let mut writer = FileWriter::create(Vec::new()).expect("a file in memory");
    let idx = {
        let started = writer
            .begin_run(run, RunStart { first: 0, reason: StartReason::Start, join: None, candidates: Vec::new(), branch: None, loaded: None })
            .expect("a run begins");
        started.declare(TableSpec::log(TableId::from(log_table), &cols))
    };
    let mut row = vec![recording_format::Cell::Unrecorded; cols.len()];
    row[0] = recording_format::Cell::number(10);
    for hour in 0..=25 {
        let held = writer.run(run).expect("run is open");
        if hour == 0 {
            held.log(idx).expect("log").born(1, &row);
            held.log(idx).expect("log").born(2, &row);
        }
        if hour == 2 {
            held.log(idx).expect("log").amend(0, 0, recording_format::Cell::number(11));
        }
        if hour == 15 {
            held.log(idx).expect("log").amend(0, 0, recording_format::Cell::number(33));
        }
        if hour == 20 {
            held.log(idx).expect("log").amend(1, 0, recording_format::Cell::number(22));
        }
        writer.end_hour(run, hour).expect("hour ends");
    }
    writer.finish_run(run).expect("run finishes");

    let bytes = writer.into_sink();
    let reader = open_file(bytes.clone()).expect("recording opens");
    let line = reader.line(0, &Choices::default()).expect("session line");
    let table = TableId::from(log_table);
    assert!(reader.log_amended(&line, table, 2..=2), "hour 2 actually amended row 0");
    assert!(reader.log_amended(&line, table, 20..=20), "hour 20 actually amended row 1");
    assert!(!reader.log_amended(&line, table, 5..=10), "hours 5..=10 had no amendments despite sitting inside block 2..=20");
    assert!(!reader.log_amended(&line, table, 21..=25), "hours after the last amendment have none");
    assert_eq!(reader.log_amended_rows(&line, table, 5..=10), Some(vec![]));
    assert_eq!(reader.log_amended_rows(&line, table, 2..=2), Some(vec![(run, 0, 0)]));
    assert_eq!(reader.log_amended_rows(&line, table, 20..=20), Some(vec![(run, 1, 0)]));

    let read_val = |hour: i32, row_idx: usize| -> i64 {
        let mut batch = reader.batch(&Generation::new(0));
        let slot = batch.log(&reader_at(&reader, &line, hour), table, 0..2);
        let held = batch.run(None).take(slot).expect("log read");
        let (_, cells) = held.row(row_idx).expect("row exists");
        match cells[0] {
            Cell::Value(Scalar::Int(v)) => v,
            Cell::Value(Scalar::Uint(v)) => v as i64,
            ref other => panic!("expected number, got {other:?}"),
        }
    };
    assert_eq!((read_val(1, 0), read_val(1, 1)), (10, 10));
    assert_eq!((read_val(2, 0), read_val(2, 1)), (11, 10));
    assert_eq!((read_val(14, 0), read_val(14, 1)), (11, 10));
    assert_eq!((read_val(15, 0), read_val(15, 1)), (33, 10));
    assert_eq!((read_val(19, 0), read_val(19, 1)), (33, 10));
    assert_eq!((read_val(20, 0), read_val(20, 1)), (33, 22));

    {
        let mut batch = reader.batch(&Generation::new(0));
        let slot = batch.log(&reader_at(&reader, &line, 20), table, 0..u64::MAX);
        let held = batch.run(None).take(slot).expect("oversized range reads actual rows");
        assert_eq!(held.rows.len(), 2);
    }

    let mem_before = reader.memory();
    assert!(mem_before.block_cache > 0, "decoded log and amendment blocks are charged to block_cache");
    assert!(mem_before.block_cache <= mem_before.block_cache_cap, "block_cache stays within its own cap");
    assert!(mem_before.cache + mem_before.directory <= mem_before.cache_cap, "epoch cache stays within epoch cap");
    reader.release_inactive_caches();
    let mem_after = reader.memory();
    assert_eq!(mem_after.block_cache, 0, "release_inactive_caches drops cached log and amendment blocks ({} -> {})", mem_before.block_cache, mem_after.block_cache);

    let zero_reader = Reader::open_with(Arc::new(bytes), Limits { epoch_cache: 0, materialised: 0 }, Threads::Inline).expect("zero-cap reader");
    let zero_line = zero_reader.line(0, &Choices::default()).expect("line");
    {
        let mut batch = zero_reader.batch(&Generation::new(0));
        let slot = batch.log(&reader_at(&zero_reader, &zero_line, 20), table, 0..2);
        let _ = batch.run(None).take(slot).expect("log read");
    }
    let zero_mem = zero_reader.memory();
    assert!(zero_mem.block_cache > 0 && zero_mem.block_cache <= zero_mem.block_cache_cap);
    assert!(zero_mem.cache + zero_mem.directory <= zero_mem.cache_cap, "zero epoch cap must not be exceeded by block caches: {zero_mem:?}");
}

#[test]
fn release_during_in_flight_block_read_retains_zero_cached_bytes() {
    use std::io;
    use std::sync::{Condvar, Mutex};
    use crate::ReadAt;
    use recording_format::{ColumnKind, FileWriter, RunStart, StartReason, TableSpec};

    struct PausedReadAt {
        inner: Vec<u8>,
        arm: Mutex<(bool, bool, bool)>,
        cv: Condvar,
    }
    impl ReadAt for PausedReadAt {
        fn len(&self) -> io::Result<u64> {
            Ok(self.inner.len() as u64)
        }
        fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
            let mut state = self.arm.lock().unwrap();
            if state.0 && !state.1 {
                state.1 = true;
                self.cv.notify_all();
                while !state.2 {
                    state = self.cv.wait(state).unwrap();
                }
            }
            drop(state);
            let start = usize::try_from(offset).map_err(|_| io::Error::other("offset"))?;
            buf.copy_from_slice(&self.inner[start..start + buf.len()]);
            Ok(())
        }
    }

    let log_table = replay_data::rows::LOGS
        .iter()
        .copied()
        .find(|table| !table.schema().is_empty() && ColumnKind::of(table.schema()[0]) == ColumnKind::Number)
        .expect("a log table with a numeric first column");
    let cols: Vec<ColumnKind> = log_table.schema().iter().map(|&kind| ColumnKind::of(kind)).collect();
    let run = RunId(0);
    let mut writer = FileWriter::create(Vec::new()).expect("a file in memory");
    let idx = {
        let started = writer
            .begin_run(run, RunStart { first: 0, reason: StartReason::Start, join: None, candidates: Vec::new(), branch: None, loaded: None })
            .expect("a run begins");
        started.declare(TableSpec::log(TableId::from(log_table), &cols))
    };
    let mut row = vec![recording_format::Cell::Unrecorded; cols.len()];
    row[0] = recording_format::Cell::number(42);
    writer.run(run).expect("run").log(idx).expect("log").born(1, &row);
    writer.end_hour(run, 0).expect("hour ends");
    writer.finish_run(run).expect("run finishes");

    let paused = Arc::new(PausedReadAt {
        inner: writer.into_sink(),
        arm: Mutex::new((false, false, false)),
        cv: Condvar::new(),
    });
    let reader = Reader::open_with(Arc::clone(&paused) as Arc<dyn ReadAt + Send + Sync>, Limits::ASSIGNED, Threads::Inline).expect("reader");
    let line = reader.line(0, &Choices::default()).expect("line");
    let table = TableId::from(log_table);

    paused.arm.lock().unwrap().0 = true;

    let reader_bg = reader.clone();
    let worker = std::thread::spawn(move || {
        let mut batch = reader_bg.batch(&Generation::new(0));
        let slot = batch.log(&reader_at(&reader_bg, &line, 0), table, 0..1);
        batch.run(None).take(slot).expect("log read succeeds despite concurrent release")
    });

    {
        let mut state = paused.arm.lock().unwrap();
        while !state.1 {
            state = paused.cv.wait(state).unwrap();
        }
        reader.release_inactive_caches();
        state.2 = true;
        paused.cv.notify_all();
    }

    let held = worker.join().expect("worker joined");
    assert_eq!(held.rows.len(), 1);
    assert_eq!(reader.memory().block_cache, 0, "block decoded before release_inactive_caches must not be retained after release");
}

#[test]
fn a_session_that_holds_only_the_hour_it_read_again_keeps_an_empty_stretch_and_its_rows() {
    use recording_format::{Cell as Written, Class, ColumnKind, Evidence, FileWriter, Join, RunStart, StartReason, TableSpec};
    const JOIN: Hour = 10;
    let clock = replay_data::rows::TableId::Clock;
    let unit = (0..clock.schema().len()).find(|&column| clock.field_name(column) == Some("unit")).expect("the clock's unit counter") as u16;
    let mut writer = FileWriter::create(Vec::new()).expect("a file in memory");
    let reread = Join { parent: RunId(0), hour: JOIN, evidence: Evidence::Only, carried: true };
    let resumed = Join { parent: RunId(1), hour: JOIN + 1, evidence: Evidence::Process, carried: true };
    for (run, first, last, join) in [(RunId(0), 0, JOIN, None), (RunId(1), JOIN, JOIN, Some(reread)), (RunId(2), JOIN + 1, 15, Some(resumed))] {
        let reason = if join.is_some() { StartReason::Branch } else { StartReason::Start };
        let (clock_at, log_at) = {
            let started = writer.begin_run(run, RunStart { first, reason, join, candidates: Vec::new(), branch: None, loaded: None }).expect("a run begins");
            let counters = vec![(ColumnKind::Number, Class::Hourly); usize::from(unit) + 1];
            (started.declare(TableSpec::state(TableId::from(clock), Refresh::Hourly, false, &counters)), started.declare(TableSpec::log(LOG, &[ColumnKind::Number])))
        };
        for hour in first..=last {
            let held = writer.run(run).expect("the run is open");
            let table = held.state(clock_at).expect("the clock");
            let row = if hour == first { table.born(0) } else { table.ordinal(0).expect("the clock's row") };
            table.set(row, unit, Written::number(100 + i64::from(hour)));
            let log = held.log(log_at).expect("the log");
            log.standing(recording_format::Standing::Complete);
            log.born(Key::from(run.0) << 32 | Key::from(hour as u32), &[Written::number(i64::from(run.0) * 1_000 + i64::from(hour))]);
            writer.end_hour(run, hour).expect("an hour ends");
        }
        writer.finish_run(run).expect("the run finishes");
    }
    let reader = Reader::open(Arc::new(writer.into_sink()), Limits::ASSIGNED).expect("the reader opens the file");
    let stretches = |line: &Line| line.stretches.iter().map(|stretch| (stretch.run.0, stretch.first, stretch.last)).collect::<Vec<_>>();
    let generation = Generation::new(0);
    let born = |line: &Line, hours: std::ops::RangeInclusive<Hour>| {
        let mut batch = reader.batch(&generation);
        let slot = batch.born(line, LOG, hours);
        batch.run(None).take(slot).expect("the rows born in the hours").stretches.iter().map(|(stretch, rows)| (stretch.run.0, rows.end - rows.start)).filter(|&(_, count)| count > 0).collect::<Vec<_>>()
    };
    let own = reader.line(1, &Choices::default()).expect("the short session's line");
    assert_eq!(stretches(&own), [(0, 0, JOIN), (1, JOIN + 1, JOIN)], "the session that held only the hour it read again keeps an empty stretch");
    assert_eq!(born(&own, JOIN..=JOIN), [(0, 1), (1, 1)], "at its own tip, its reading of the hour shows in that hour");
    let after = reader.line(2, &Choices::default()).expect("the line through the session that resumed it");
    assert_eq!(stretches(&after), [(0, 0, JOIN), (1, JOIN + 1, JOIN), (2, JOIN + 1, 15)]);
    assert_eq!(born(&after, JOIN..=JOIN), [(0, 1)], "past it, the join hour holds the parent's rows");
    assert_eq!(born(&after, JOIN + 1..=JOIN + 1), [(1, 1), (2, 1)], "and its rows come into view with the next session's first hour");
}

#[test]
fn born_skips_sessions_that_do_not_hold_an_optional_log_table() {
    use recording_format::{Carry, ColumnKind, FileWriter, FormDecl, FormKind, Join as FileJoin, RunStart, Seed, StartReason, TableSpec};
    let mut writer = FileWriter::create(Vec::new()).expect("a file in memory");
    let form = writer.form(FormDecl::derived("land.battles-log#amended".into(), FormKind::Log, Carry::None, Seed::Branch, true, 1));
    let amended = TableId::Form(form);
    let base_form = writer.form(FormDecl::derived("land.battles-log".into(), FormKind::Log, Carry::None, Seed::Branch, true, 1));
    let base = TableId::Form(base_form);

    {
        let run = RunId(0);
        let started = writer
            .begin_run(run, RunStart { first: 0, reason: StartReason::Start, join: None, candidates: Vec::new(), branch: None, loaded: None })
            .expect("run 0 begins");
        let base_at = started.declare(TableSpec::log(base, &[ColumnKind::Number]));
        for hour in 0..=5 {
            let held = writer.run(run).expect("run 0 open");
            let log = held.log(base_at).expect("base log");
            log.standing(recording_format::Standing::Complete);
            if hour == 2 {
                log.born(1, &[recording_format::Cell::number(10)]);
            }
            writer.end_hour(run, hour).expect("hour ends");
        }
        writer.finish_run(run).expect("run 0 finishes");
    }

    {
        let run = RunId(1);
        let join = Some(FileJoin { parent: RunId(0), hour: 6, carried: true, evidence: recording_format::Evidence::Process });
        let started = writer
            .begin_run(run, RunStart { first: 6, reason: StartReason::Start, join, candidates: Vec::new(), branch: None, loaded: None })
            .expect("run 1 begins");
        let base_at = started.declare(TableSpec::log(base, &[ColumnKind::Number]));
        let amended_at = started.declare(TableSpec::log(amended, &[ColumnKind::Number]));
        for hour in 6..=10 {
            let held = writer.run(run).expect("run 1 open");
            held.log(base_at).expect("base log").standing(recording_format::Standing::Complete);
            let log = held.log(amended_at).expect("amended log");
            log.standing(recording_format::Standing::Complete);
            if hour == 8 {
                log.born(1, &[recording_format::Cell::number(20)]);
            }
            writer.end_hour(run, hour).expect("hour ends");
        }
        writer.finish_run(run).expect("run 1 finishes");
    }

    let reader = Reader::open(Arc::new(writer.into_sink()), Limits::ASSIGNED).expect("the reader opens");
    let line = reader.line(1, &Choices::default()).expect("joined line across both sessions");
    let generation = Generation::new(0);
    let mut batch = reader.batch(&generation);
    let strict = batch.born(&line, amended, 1..=10);
    let optional = batch.born_if_held(&line, amended, 1..=10);
    let mut answers = batch.run(None);
    assert!(answers.take(strict).is_err(), "mandatory born still refuses when a session lacks the table");
    let births = answers.take(optional).expect("born_if_held skips sessions without the optional companion form");
    assert_eq!(births.stretches.len(), 1);
    assert_eq!(births.stretches[0].0.run, RunId(1));
    assert_eq!(births.stretches[0].1, 0..1);
}

#[test]
fn overlay_source_merges_multiple_form_overlays_and_shifts_lexicon_reasons() {
    use recording_format::{Carry, Class, ColumnKind, FileWriter, FormDecl, FormKind, Refresh, RunStart, Seed, StartReason, TableSpec};

    let mut primary_w = FileWriter::create(Vec::new()).expect("primary file");
    let run = RunId(0);
    let start = RunStart { first: 0, reason: StartReason::Start, join: None, candidates: Vec::new(), branch: None, loaded: None };
    {
        let started = primary_w.begin_run(run, start.clone()).expect("begin primary run");
        let _p_reason = started.lexicon().id("primary-reason");
        let rec_table = TableId::from(replay_data::rows::TableId::Clock);
        let at = started.declare(TableSpec::state(rec_table, Refresh::Hourly, false, &[(ColumnKind::Number, Class::Hourly)]));
        let held = primary_w.run(run).expect("run open");
        let table = held.state(at).expect("state table");
        table.standing(recording_format::Standing::Complete);
        let ord = table.born(1);
        table.set(ord, 0, recording_format::Cell::number(100));
        primary_w.end_hour(run, 0).expect("end hour 0");
        primary_w.finish_run(run).expect("finish primary run");
    }

    let make_overlay = |form_name: &str, version: u32, reason_text: &str, value: i64| -> Arc<crate::RecordingSource> {
        let mut w = FileWriter::create(Vec::new()).expect("overlay file");
        let form = w.form(FormDecl::derived(form_name.into(), FormKind::Points, Carry::None, Seed::Branch, true, version));
        let table_id = TableId::Form(form);
        let started = w.begin_run(run, start.clone()).expect("begin overlay run");
        let reason_id = started.lexicon().id(reason_text);
        let at = started.declare(TableSpec::state(
            table_id,
            Refresh::Hourly,
            false,
            &[(ColumnKind::Number, Class::Hourly), (ColumnKind::Number, Class::Hourly)],
        ));
        let held = w.run(run).expect("overlay run open");
        let table = held.state(at).expect("overlay table");
        table.standing(recording_format::Standing::Complete);
        let ord = table.born(1);
        table.set(ord, 0, recording_format::Cell::number(value));
        table.set(ord, 1, recording_format::Cell::Missing(reason_id));
        w.end_hour(run, 0).expect("end overlay hour 0");
        w.finish_run(run).expect("finish overlay run");
        Reader::open_source(Arc::new(w.into_sink())).expect("open overlay source")
    };

    let primary = Reader::open_source(Arc::new(primary_w.into_sink())).expect("open primary source");
    let ov_a = make_overlay("test.form_a", 2, "overlay-a-reason", 11);
    let ov_b = make_overlay("test.form_b", 3, "overlay-b-reason", 22);

    let reader_a = Reader::open_with_overlays(Arc::clone(&primary), vec![ov_a], Limits::ASSIGNED, Threads::Global);
    assert!(matches!(reader_a.form("test.form_a", 2), crate::Stored::Current(_)));
    assert_eq!(reader_a.form("test.form_a", 99), crate::Stored::Stale);
    assert_eq!(reader_a.form("test.form_b", 3), crate::Stored::Undeclared);

    let reader_ab = reader_a.attach_overlays(vec![ov_b]).expect("attach second overlay");
    let form_a = reader_ab.form("test.form_a", 2).current().expect("form_a current");
    let form_b = reader_ab.form("test.form_b", 3).current().expect("form_b current");
    assert_ne!(form_a, form_b, "synthetic form ids must not collide");

    let line = reader_ab.line(0, &Choices::default()).expect("line");
    let at = reader_at(&reader_ab, &line, 0);
    let generation = Generation::new(0);
    let mut batch = reader_ab.batch(&generation);
    let a0 = batch.column(&at, ColumnId { table: TableId::Form(form_a), field: Field::Value(0) }, Keys::All);
    let a1 = batch.column(&at, ColumnId { table: TableId::Form(form_a), field: Field::Value(1) }, Keys::All);
    let b0 = batch.column(&at, ColumnId { table: TableId::Form(form_b), field: Field::Value(0) }, Keys::All);
    let b1 = batch.column(&at, ColumnId { table: TableId::Form(form_b), field: Field::Value(1) }, Keys::All);
    let mut answers = batch.run(None);

    let a0_col = answers.take(a0).expect("a0");
    let a1_col = answers.take(a1).expect("a1");
    let b0_col = answers.take(b0).expect("b0");
    let b1_col = answers.take(b1).expect("b1");

    assert_eq!(a0_col.values.get(1), Cell::Value(Scalar::Int(11)));
    assert_eq!(b0_col.values.get(1), Cell::Value(Scalar::Int(22)));

    let Cell::Missing(a_reason) = a1_col.values.get(1) else { panic!("expected missing reason in form_a") };
    let Cell::Missing(b_reason) = b1_col.values.get(1) else { panic!("expected missing reason in form_b") };
    assert_eq!(reader_ab.text(run, a_reason), Some("overlay-a-reason"));
    assert_eq!(reader_ab.text(run, b_reason), Some("overlay-b-reason"));
    assert_eq!(reader_ab.text(run, crate::StringId(0)), Some("primary-reason"));
}

#[test]
fn point_reads_find_keys_born_past_the_snapshot_chunk_boundary_across_parts() {
    use std::borrow::Cow;
    use recording_format::{Carry, Class, ColumnKind, FileWriter, FormDecl, FormKind, Refresh, RunStart, Seed, StartReason, TableSpec};

    let mut w = FileWriter::create(Vec::new()).expect("writer");
    let form = w.form(FormDecl::derived("test.chunk_boundary".into(), FormKind::Points, Carry::None, Seed::Branch, true, 1));
    let run = RunId(0);
    let start = RunStart { first: 0, reason: StartReason::Start, join: None, candidates: Vec::new(), branch: None, loaded: None };
    let table_id = TableId::Form(form);
    let table_at = {
        let started = w.begin_run(run, start).expect("begin run");
        started.declare(TableSpec::state(
            table_id,
            Refresh::Hourly,
            false,
            &[
                (ColumnKind::Number, Class::Hourly),
                (ColumnKind::Number, Class::Rare),
                (ColumnKind::Bytes, Class::Rare),
            ],
        ))
    };
    let snapshot_keys = recording_format::epoch::CHUNK;
    let total_hours = 16;

    {
        let held = w.run(run).expect("run open");
        let table = held.state(table_at).expect("table");
        table.standing(recording_format::Standing::Complete);
        for k in 0..snapshot_keys {
            let ord = table.born((k + 1) as u128);
            table.set(ord, 0, recording_format::Cell::number(k as i64));
            table.set(ord, 1, recording_format::Cell::number((k * 3) as i64));
            let text = format!("init-{k}");
            table.set(ord, 2, recording_format::Cell::Value(recording_format::Value::Bytes(text.as_bytes())));
        }
    }
    w.end_hour(run, 0).expect("hour 0");
    w.commit().expect("commit snapshot part");

    for hour in 1..total_hours {
        {
            let held = w.run(run).expect("run open");
            let table = held.state(table_at).expect("table");
            table.standing(recording_format::Standing::Complete);
            for k in 0..32 {
                table.set(k as u32, 0, recording_format::Cell::number((k as i64) + i64::from(hour) * 10));
            }
            if hour == 1 {
                for extra in 0..6 {
                    let ord = table.born((snapshot_keys + extra + 1) as u128);
                    table.set(ord, 0, recording_format::Cell::number(10_000 + extra as i64));
                    table.set(ord, 1, recording_format::Cell::number(20_000 + extra as i64));
                    let text = format!("born-p1-{extra}");
                    table.set(ord, 2, recording_format::Cell::Value(recording_format::Value::Bytes(text.as_bytes())));
                }
            } else if hour == 9 {
                let ord = table.born((snapshot_keys + 7) as u128);
                table.set(ord, 0, recording_format::Cell::number(30_000));
                table.set(ord, 1, recording_format::Cell::number(40_000));
                table.set(ord, 2, recording_format::Cell::Value(recording_format::Value::Bytes(b"born-p2-late")));
            }
            if hour >= 2 {
                table.set(snapshot_keys as u32, 0, recording_format::Cell::number(10_000 + i64::from(hour) * 100));
                let text = format!("upd-h{hour}");
                table.set(snapshot_keys as u32, 2, recording_format::Cell::Value(recording_format::Value::Bytes(text.as_bytes())));
            }
        }
        w.end_hour(run, hour).expect("end hour");
        if hour == 5 {
            w.commit().expect("commit mid-epoch part");
        }
    }
    w.finish_run(run).expect("finish");

    let reader = Reader::open(Arc::new(w.into_sink()), Limits::ASSIGNED).expect("open");
    let line = reader.line(0, &Choices::default()).expect("line");
    let generation = Generation::new(0);
    let late_keys = [
        (snapshot_keys + 1) as u128,
        (snapshot_keys + 6) as u128,
        (snapshot_keys + 7) as u128,
    ];

    for hour in [1, 5, 9, total_hours - 1] {
        let at = reader_at(&reader, &line, hour);
        for field in [Field::Value(0), Field::Value(1), Field::Value(2)] {
            let col = ColumnId { table: table_id, field };
            let mut full_b = reader.batch(&generation);
            let full_s = full_b.column(&at, col, Keys::All);
            let full = full_b.run(None).take(full_s).expect("full read");

            let mut pt_b = reader.batch(&generation);
            let pt_s = pt_b.column(&at, col, Keys::Listed(&late_keys));
            let pt = pt_b.run(None).take(pt_s).expect("point read");

            let mut ch_b = reader.batch(&generation);
            let ch_s = ch_b.column(&at, col, Keys::Chunks(1..2));
            let ch = ch_b.run(None).take(ch_s).expect("chunk read");

            for &k in &late_keys {
                assert_eq!(pt.values.get(k), full.values.get(k), "listed hour {hour} field {field:?} key {k}");
                assert_eq!(ch.values.get(k), full.values.get(k), "chunk hour {hour} field {field:?} key {k}");
            }
        }
    }
    let final_at = reader_at(&reader, &line, total_hours - 1);
    let mut pt_b = reader.batch(&generation);
    let s0 = pt_b.column(&final_at, ColumnId { table: table_id, field: Field::Value(0) }, Keys::Listed(&late_keys));
    let s2 = pt_b.column(&final_at, ColumnId { table: table_id, field: Field::Value(2) }, Keys::Listed(&late_keys));
    let mut ans = pt_b.run(None);
    assert_eq!(ans.take(s0).expect("s0").values.get((snapshot_keys + 7) as u128), Cell::Value(Scalar::Int(30_000)));
    assert_eq!(
        ans.take(s2).expect("s2").values.get((snapshot_keys + 7) as u128),
        Cell::Value(Scalar::Bytes(Cow::Borrowed(b"born-p2-late")))
    );
}
