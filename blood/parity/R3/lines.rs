use std::io::Write as _;
use std::sync::Arc;

use recording::source::Refresh;
use recording::{At, Branch, Candidate, Cell, Choices, Generation, Limits, Line, Place, Reader, Refusal, RunId, Sampled, SampledAt, Scalar, Standing, TableId};
use replay_frame::frame::TableView;

const K: u64 = 0x9e37_79b9_7f4a_7c15;

fn mix(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut hash = mix((bytes.len() as u64).wrapping_add(K));
    let mut words = bytes.chunks_exact(8);
    for word in &mut words {
        hash = mix(hash ^ u64::from_le_bytes(word.try_into().expect("eight bytes")));
    }
    let mut tail = [0u8; 8];
    tail[..words.remainder().len()].copy_from_slice(words.remainder());
    mix(hash ^ u64::from_le_bytes(tail))
}

fn folded(digest: u64, value: u64) -> u64 {
    mix(digest.wrapping_mul(K) ^ value)
}

fn cell_hash(reader: &Reader, run: RunId, cell: &Cell<'_>) -> u64 {
    match cell {
        Cell::Value(Scalar::Int(value)) => folded(1, *value as u64),
        Cell::Value(Scalar::Uint(value)) => folded(1, *value),
        Cell::Value(Scalar::Bool(value)) => folded(1, u64::from(*value)),
        Cell::Value(Scalar::Bytes(bytes)) => folded(2, hash_bytes(bytes)),
        Cell::Missing(reason) => folded(3, hash_bytes(reader.text(run, *reason).unwrap_or("?").as_bytes())),
        Cell::Unrecorded => folded(4, 0),
        Cell::Absent => folded(5, 0),
    }
}

fn candidate(held: &Candidate) -> String {
    format!("run {} hour {} {:?}", held.run.0, held.hour, held.evidence)
}

fn place(place: Place, hour: i32) -> String {
    match place {
        Place::Recorded { run, ordinal } => format!("run {run} which began at {}", i64::from(hour) - i64::from(ordinal)),
        Place::Gap(gap) => format!("gap {} to {}: {}", gap.first, gap.last, gap.reason),
        Place::Outside { first, last } => format!("outside {first} to {last}"),
        Place::Beyond { through } => format!("beyond {through}"),
    }
}

fn tell_line(out: &mut String, reader: &Reader, branch: Branch, choices: &Choices) {
    use std::fmt::Write as _;
    let line = match reader.line(branch.id, choices) {
        Ok(line) => line,
        Err(refused) => {
            writeln!(out, "  branch {} refused: {refused}", branch.id).unwrap();
            return;
        }
    };
    let frontier = reader.frontier(&line);
    writeln!(out, "  branch {} tip {} line {:016x} through {} live {} loads {:?}", branch.id, branch.tip.0, line.id.0, frontier.through, frontier.live, reader.loads(&line)).unwrap();
    for (index, stretch) in line.stretches.iter().enumerate() {
        writeln!(out, "    stretch run {} {} to {} read from {}", stretch.run.0, stretch.first, stretch.last, line.readings_from(index)).unwrap();
    }
    for join in line.joins.iter() {
        writeln!(out, "    join at {} run {} to {} carried {} rereads {}", join.hour, join.parent.0, join.child.0, join.carried, join.rereads).unwrap();
    }
    let (Some(head), Some(tail)) = (line.stretches.first(), line.stretches.last()) else { return };
    let mut held: Option<(i32, String)> = None;
    for hour in head.first - 2..=tail.last + 3 {
        let told = if hour == tail.last + 3 { String::new() } else { place(reader.place(&line, hour), hour) };
        match &held {
            Some((_, before)) if *before == told => {}
            _ => {
                if let Some((from, before)) = held.take() {
                    writeln!(out, "    {from} to {}: {before}", hour - 1).unwrap();
                }
                held = Some((hour, told));
            }
        }
    }
}

fn opens_with(reader: &Reader, choices: &Choices) -> String {
    let mut lines = Vec::new();
    for branch in reader.branches().tips(choices) {
        match reader.line(branch.id, choices) {
            Ok(line) if line.stretches.is_empty() => {}
            Ok(line) => lines.push((branch.id, line)),
            Err(refused) => return format!("refused: {refused}"),
        }
    }
    let latest = reader.branches().runs.iter().filter(|run| run.last >= run.first).map(|run| run.id).max();
    let main = lines.iter().find(|(_, line)| line.stretches.iter().any(|stretch| Some(stretch.run) == latest)).or(lines.first());
    main.map_or_else(|| "nothing".to_owned(), |(id, _)| format!("branch {id}"))
}

fn tell_births(out: &mut String, reader: &Reader, branch: Branch) {
    use std::fmt::Write as _;
    let Ok(line) = reader.line(branch.id, &Choices::default()) else { return };
    let (Some(head), Some(tail)) = (line.stretches.first(), line.stretches.last()) else { return };
    let held = |table: TableId| line.stretches.iter().filter_map(|stretch| reader.run(stretch.run)?.table(table)).collect::<Vec<_>>();
    let logs: Vec<TableId> = replay_data::rows::TableId::ALL
        .iter()
        .map(|&table| TableId::from(table))
        .filter(|&table| !held(table).is_empty() && held(table).iter().all(|table| table.log && table.refused.is_none()))
        .collect();
    let mut asked = vec![(head.first - 2, tail.last + 2)];
    for (index, stretch) in line.stretches.iter().enumerate() {
        let (first, last, read) = (stretch.first, stretch.last, line.readings_from(index));
        asked.extend([(first, last), (first, first), (last, last), (read, read), (last - 40, last + 40), (first - 3, first + 40), (first + 1, last)]);
    }
    for (from, to) in asked {
        if from > to {
            continue;
        }
        let generation = Generation::default();
        let mut batch = reader.batch(&generation);
        let slots: Vec<_> = logs.iter().map(|&table| (table, batch.born_if_held(&line, table, from..=to))).collect();
        let mut answers = batch.run(None);
        write!(out, "  branch {} births {from} to {to}:", branch.id).unwrap();
        for (table, slot) in slots {
            let recorded = table.recorded().expect("a recorded table");
            match answers.take(slot) {
                Err(refusal) => write!(out, " {recorded:?} {refusal:?}").unwrap(),
                Ok(births) => {
                    for (stretch, rows) in &births.stretches {
                        write!(out, " {recorded:?} run {} {}..{}", stretch.run.0, rows.start, rows.end).unwrap();
                    }
                }
            }
        }
        out.push('\n');
    }
}

fn histories(reader: &Reader) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    let branches = reader.branches();
    for run in &branches.runs {
        let candidates: Vec<String> = run.candidates.iter().map(candidate).collect();
        let parent = run.parent.as_ref().map_or_else(|| "nothing".to_owned(), candidate);
        writeln!(
            out,
            "run {} {} to {} live {} loaded {:?} goes on from {parent} carried {} candidates [{}] branch {:?}",
            run.id.0, run.first, run.last, run.live, run.loaded, run.carried, candidates.join(", "), run.spool_branch
        )
        .unwrap();
    }
    writeln!(out, "as recorded").unwrap();
    for branch in branches.tips(&Choices::default()) {
        tell_line(&mut out, reader, branch, &Choices::default());
    }
    writeln!(out, "the app opens with {}", opens_with(reader, &Choices::default())).unwrap();
    writeln!(out, "each run as a tip").unwrap();
    for run in &branches.runs {
        let branch = Branch { id: u64::from(run.id.0), tip: run.id };
        tell_line(&mut out, reader, branch, &Choices::default());
        tell_births(&mut out, reader, branch);
    }
    for run in &branches.runs {
        let others = run.candidates.iter().chain(&run.parent).copied().map(Some).chain([None]);
        let made_up = branches.runs.iter().filter(|other| other.id < run.id).map(|other| Some(Candidate { run: other.id, hour: run.first, evidence: recording::Evidence::Chosen }));
        for chosen in others.chain(made_up) {
            let mut choices = Choices::default();
            choices.parents.insert(run.id, chosen);
            writeln!(out, "if run {} goes on from {}", run.id.0, chosen.as_ref().map_or_else(|| "nothing".to_owned(), candidate)).unwrap();
            for branch in branches.tips(&choices) {
                tell_line(&mut out, reader, branch, &choices);
            }
            writeln!(out, "the app opens with {}", opens_with(reader, &choices)).unwrap();
        }
    }
    out
}

fn sampled(found: Result<SampledAt, Refusal>) -> String {
    let held = match found {
        Ok(held) => held,
        Err(refusal) => return format!("{refusal:?}"),
    };
    let refresh = match held.refresh {
        Refresh::Hourly => "hourly",
        Refresh::Daily { .. } => "daily",
        Refresh::Sliced => "sliced",
        Refresh::Static => "static",
    };
    let slots = match held.sampled {
        Sampled::Hour(hour) => format!("hour {hour}"),
        Sampled::Unread => "unread".to_owned(),
        Sampled::PerOwner { at, slots } => {
            let digest = slots.iter().fold(0, |digest, slot| folded(digest, slot.map_or(u64::MAX, |hour| hour as i64 as u64)));
            format!("by owner at {at} digest {digest:016x}")
        }
    };
    let slices = held.slice_reads.as_deref().map_or_else(|| "none".to_owned(), |reads| {
        let digest = reads.iter().fold(0, |digest, &(owner, hour)| folded(folded(digest, u64::from(owner)), hour as i64 as u64));
        format!("{} digest {digest:016x}", reads.len())
    });
    let owners = (0..50).fold(0, |digest, owner| folded(digest, u64::from(held.read_owner(owner))));
    format!("{refresh} marked {} read {} whole {} last {:?} {slots} slices {slices} owners {owners:016x}", held.marked, held.read, held.whole, held.last)
}

fn standing(held: &Standing) -> String {
    match held {
        Standing::Complete => "complete".to_owned(),
        Standing::Truncated { missing } => format!("truncated {missing}"),
        Standing::Unavailable(reason) => format!("unavailable: {reason}"),
        Standing::NotRecorded(reason) => format!("not recorded: {reason}"),
        Standing::Withheld(reason) => format!("withheld: {reason}"),
    }
}

fn tables(reader: &Reader, run: u32, hour: i32) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    let line: Line = match reader.line(u64::from(run), &Choices::default()) {
        Ok(line) => line,
        Err(refused) => return format!("run {run} hour {hour} refused: {refused}\n"),
    };
    let there = matches!(reader.place(&line, hour), Place::Recorded { run: held, .. } if held == run);
    if !there {
        return format!("run {run} hour {hour} is answered by another run\n");
    }
    let at = At { revision: reader.revision(), line: line.id, hour };
    let generation = Generation::default();
    let every: Vec<TableId> = replay_data::rows::TableId::ALL.iter().map(|&table| TableId::from(table)).collect();
    let mut batch = reader.batch(&generation);
    let rows = batch.rows(&at, &every);
    let samples: Vec<_> = every.iter().map(|&table| batch.sampled(&at, table)).collect();
    let logs: Vec<_> = every
        .iter()
        .filter(|&&table| reader.run(RunId(run)).and_then(|run| run.table(table)).is_some_and(|table| table.log && table.refused.is_none()))
        .map(|&table| (table, batch.log(&at, table, 0..u64::MAX), batch.log(&at, table, 3..200)))
        .collect();
    let mut answers = batch.run(None);
    let rows = answers.take(rows).expect("the hour is recorded").into_frame();
    for (&table, sample) in every.iter().zip(samples) {
        let recorded = table.recorded().expect("a recorded table");
        let head = format!("run {run} hour {hour} {recorded:?}");
        let held = match &*rows.tables[recorded.index()] {
            TableView::Complete(rows) => format!("complete with {} rows", rows.len()),
            TableView::Truncated { rows, missing } => format!("truncated with {} rows, {missing} missing", rows.len()),
            TableView::Unavailable { reason } => format!("unavailable: {reason}"),
            TableView::NotRecorded { mode } => format!("not recorded in {mode:?}"),
        };
        writeln!(out, "{head} {held}").unwrap();
        writeln!(out, "{head} {}", sampled(answers.take(sample))).unwrap();
    }
    for (table, whole, part) in logs {
        let recorded = table.recorded().expect("a recorded table");
        for (what, slot) in [("log", whole), ("rows 3 to 199", part)] {
            let told = match answers.take(slot) {
                Err(refusal) => format!("{refusal:?}"),
                Ok(log) => {
                    let mut digest = log.rows.iter().fold(0, |digest, row| folded(folded(folded(folded(digest, row.row), row.key as u64), (row.key >> 64) as u64), row.born as i64 as u64));
                    for cell in &log.cells {
                        digest = folded(digest, cell_hash(reader, log.run, cell));
                    }
                    format!("{} rows of {} columns digest {digest:016x} {}", log.rows.len(), log.columns, standing(&log.standing))
                }
            };
            writeln!(out, "run {run} hour {hour} {recorded:?} {what}: {told}").unwrap();
        }
    }
    out
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let file = std::fs::File::open(&args[0]).expect("the recording opens");
    let reader = match Reader::open(Arc::new(file), Limits::ASSIGNED) {
        Ok(reader) => reader,
        Err(refused) => {
            println!("refused: {refused}");
            return;
        }
    };
    let mut out = std::io::stdout().lock();
    match args.get(1) {
        None => out.write_all(histories(&reader).as_bytes()).expect("the output takes it"),
        Some(hours) => {
            for line in std::fs::read_to_string(hours).expect("the hours are readable").lines() {
                let (run, hour) = line.split_once(' ').expect("a run and an hour");
                out.write_all(tables(&reader, run.parse().expect("a run"), hour.parse().expect("an hour")).as_bytes()).expect("the output takes it");
                reader.release_inactive_caches();
            }
        }
    }
}
