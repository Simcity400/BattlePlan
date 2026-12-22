use replay_live::Progress;
use replay_live::encode_report::{self, Everything};
use replay_journal::{columnar_journal::Source, multiplied::{Factors, Multiplied, Start}};
use serde_json::json;
use std::{
    io,
    path::{Path, PathBuf},
    time::Instant,
};

engine_allocation::counting_system_allocator!();

#[cfg(not(feature = "memory-labels"))]
#[global_allocator]
static ALLOCATOR: engine_heap::SegmentHeap = engine_heap::SegmentHeap;

fn main() -> io::Result<()> {
    engine_heap::return_freed_memory_promptly();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let usage = || io::Error::new(io::ErrorKind::InvalidInput, "journal-encode <session directory> <capture> <out.battleplan> [--facts=<file>] [--memory] [--timed] [--pace=<hours a second>,<from hour>] [--cadence=<hours between commits>,<MiB between commits>] [--times=<factors>] [--start=<block> --start-file=<file>] [--hours=N] [--stop-after=<block of the capture, from 0>] | journal-encode --preroll <session directory> <capture> <block> <file> | journal-encode --from-recording <recording> <run, from 0> <first hour, or start> <hours> <session directory to make> <facts file to make> | journal-encode --compare <recording> <run> <recording> <run> | journal-encode --tighten <copy of a recording>");
    if let [flag, directory, capture, block, file] = args.as_slice()
        && flag == "--preroll"
    {
        let started = Instant::now();
        replay_journal::multiplied::preroll(Path::new(directory), capture.parse().map_err(|_| usage())?, block.parse().map_err(|_| usage())?, Path::new(file))?;
        eprintln!("{}", json!({ "preroll": file, "seconds": started.elapsed().as_secs_f64(), "bytes": std::fs::metadata(file)?.len() }));
        return Ok(());
    }
    if let [flag, recording, run, from, hours, directory, facts] = args.as_slice()
        && flag == "--from-recording"
    {
        let started = Instant::now();
        let from = if from == "start" { None } else { Some(from.parse().map_err(|_| usage())?) };
        let stretch = replay_live::recorded_journal::write(Path::new(recording), run.parse().map_err(|_| usage())?, from, hours.parse().map_err(|_| usage())?, Path::new(directory), Path::new(facts))?;
        println!("{}", json!({ "journal": directory, "first_hour": stretch.first, "hours": stretch.hours, "bytes": stretch.bytes, "cells": stretch.cells, "seconds": started.elapsed().as_secs_f64() }));
        return Ok(());
    }
    if let [flag, left, left_run, right, right_run] = args.as_slice()
        && flag == "--compare"
    {
        let run = |text: &String| text.parse::<usize>().map_err(|_| usage());
        let compared = replay_live::recorded_journal::compare((Path::new(left), run(left_run)?), (Path::new(right), run(right_run)?))?;
        for what in &compared.differ {
            println!("{what}");
        }
        for (table, ours, theirs) in compared.opening.iter().filter(|(_, ours, theirs)| ours != theirs) {
            println!("{table}: {ours} and {theirs} rows at the first hour they share");
        }
        let opening = compared.opening.iter().fold((0, 0), |(ours, theirs), held| (ours + held.1, theirs + held.2));
        println!("{}", json!({ "tables": compared.tables, "changed_cells": compared.cells, "log_rows": compared.rows, "log_amendments": compared.amendments, "rows_at_the_first_hour": opening, "differences": compared.differ.len() }));
        return if compared.differ.is_empty() { Ok(()) } else { Err(io::Error::other("the recordings differ")) };
    }
    if let [flag, recording] = args.as_slice()
        && flag == "--tighten"
    {
        let started = Instant::now();
        let outcome = replay::campaign::tighten::tighten(Path::new(recording), &std::sync::atomic::AtomicBool::new(false))?;
        println!("{}", json!({ "tightened": format!("{outcome:?}"), "seconds": started.elapsed().as_secs_f64() }));
        return Ok(());
    }
    let [directory, capture, out, rest @ ..] = args.as_slice() else {
        return Err(usage());
    };
    let capture: u32 = capture.parse().map_err(|_| usage())?;
    let (mut facts, mut memory, mut timed, mut pace, mut times) = (None, false, false, None, None);
    let mut cadence = (168, 24);
    let (mut limit, mut start, mut stop_after, mut start_file) = (u64::MAX, None, None, None);
    for option in rest {
        if let Some(given) = option.strip_prefix("--cadence=") {
            let (hours, mib) = given.split_once(',').ok_or_else(usage)?;
            cadence = (hours.parse().map_err(|_| usage())?, mib.parse::<u64>().map_err(|_| usage())?);
        } else if let Some(given) = option.strip_prefix("--pace=") {
            let (rate, from) = given.split_once(',').ok_or_else(usage)?;
            pace = Some((rate.parse().map_err(|_| usage())?, from.parse().map_err(|_| usage())?));
        } else if let Some(given) = option.strip_prefix("--hours=") {
            limit = given.parse().map_err(|_| usage())?;
        } else if let Some(path) = option.strip_prefix("--times=") {
            times = Some(Factors::read(Path::new(path))?);
        } else if let Some(given) = option.strip_prefix("--start=") {
            start = Some(given.parse::<u32>().map_err(|_| usage())?);
        } else if let Some(path) = option.strip_prefix("--start-file=") {
            start_file = Some(std::path::PathBuf::from(path));
        } else if let Some(given) = option.strip_prefix("--stop-after=") {
            stop_after = Some(given.parse::<u64>().map_err(|_| usage())?);
        } else if option == "--memory" {
            memory = true;
        } else if option == "--timed" {
            timed = true;
        } else if let Some(path) = option.strip_prefix("--facts=") {
            facts = Some(PathBuf::from(path));
        } else {
            return Err(usage());
        }
    }
    let out = Path::new(out);
    let facts = if facts.is_none() && out.exists() && encode_report::tables(None, out).is_ok() {
        None
    } else {
        journal_facts(Path::new(directory), capture, facts)?
    };
    eprintln!("{}", json!({ "facts": facts.as_ref().map(|(path, pack)| json!({ "file": path, "pack_bytes": pack.len() })) }));
    let facts = facts.map(|(_, pack)| pack);
    encode_report::tables(facts.as_deref(), out)?.enter();
    if let (Some(start), Some(block)) = (start, stop_after)
        && block <= u64::from(start)
    {
        return Err(io::Error::other(format!("Block {block} of capture {capture} comes before block {}, the first this start writes", u64::from(start) + 1)));
    }
    let start = match (start, start_file) {
        (None, None) => None,
        (Some(block), Some(file)) => {
            if !file.exists() {
                let status = std::process::Command::new(std::env::current_exe()?).args(["--preroll", directory, &capture.to_string(), &block.to_string()]).arg(&file).status()?;
                if !status.success() {
                    return Err(io::Error::other(format!("The start's pre-roll failed: {status}")));
                }
            }
            Some(Start { block, file })
        }
        _ => return Err(usage()),
    };
    let started = Instant::now();
    if memory {
        encode_report::sample_memory()?;
    }
    let multiplied = times.as_ref().is_some_and(|times| times.factor.iter().any(|&factor| factor > 1));
    let encoded_as = encode_report::encoder_source(multiplied, start.as_ref().map(|start| start.block));
    let mut writer = encode_report::open_encoded(out, capture, &encoded_as, recorder_derive::writers())?;
    writer.set_cadence(cadence.0, cadence.1 << 20);
    writer.set_parallel_compression(false);
    let multiplication_enabled = replay_journal::FEATURES.contains(&"multiplied");
    if (times.is_some() || start.is_some()) && !multiplication_enabled {
        return Err(io::Error::other("--times and --start need a build with the feature recorder-replay/multiplied"));
    }
    let tables = replay_data::rows::TableId::ALL.len();
    let factors = times.unwrap_or_else(|| Factors { factor: vec![1; tables], in_phase: vec![false; tables] });
    let started_after = start.as_ref().map(|start| u64::from(start.block) + 1);
    let mut plain_journal;
    let mut multiplied_source;
    let (source, first_hours): (&mut dyn Source, u64) = if !multiplied && start.is_none() && writer.segments() > 0 {
        plain_journal = replay_journal::columnar_journal::Journal::open_read_only(Path::new(directory), capture);
        plain_journal.start(writer.segments())?;
        eprintln!("{}", json!({ "taken_up_at_segment": writer.segments(),
            "build": { "memory_labels": engine_allocation::labels::ENABLED, "multiplied": multiplication_enabled, "keep_journal": replay_journal::FEATURES.contains(&"keep-journal") } }));
        (&mut plain_journal, 0)
    } else {
        multiplied_source = Multiplied::open(Path::new(directory), capture, factors, start)?;
        let first_hours = multiplied_source.hours_before(writer.segments());
        multiplied_source.start(writer.segments())?;
        eprintln!("{}", json!({ "in_phase": multiplied_source.in_phase(), "journal_schema_digest_is_a_prefix": multiplied_source.exact_schema, "taken_up_at_segment": writer.segments(),
            "build": { "memory_labels": engine_allocation::labels::ENABLED, "multiplied": multiplication_enabled, "keep_journal": replay_journal::FEATURES.contains(&"keep-journal") } }));
        (&mut multiplied_source, first_hours)
    };
    let facts = facts.filter(|_| !writer.carries_facts());
    let mut host = Everything::new(facts, pace);
    host.blocks = started_after.unwrap_or(0);
    if let Some(block) = stop_after.filter(|&block| block < host.blocks) {
        return Err(io::Error::other(match started_after {
            Some(first) => format!("Block {block} of capture {capture} comes before block {first}, the first this start writes"),
            None => format!("Block {block} of capture {capture} is committed in {} already", out.display()),
        }));
    }
    let taken = host.taken.clone();
    let recording_cpu = std::cell::Cell::new(0.0);
    loop {
        let stop = || {
            recording_cpu.set(process_cpu());
            memory || stop_after.is_some() || taken.get() >= limit
        };
        let progress = writer.advance(source, &mut host, &stop)?;
        if std::mem::take(&mut host.committed) {
            if memory {
                eprintln!("{}", serde_json::Value::Object(encode_report::revision_line(&writer, host.revisions, host.hours + first_hours, started)));
            }
            if encode_report::stopped_after(stop_after, host.blocks, host.hours + first_hours) {
                std::process::exit(0);
            }
        }
        match progress {
            Progress::Finished => break,
            Progress::Waiting => {
                writer.finish_stopped(source, &mut host, "the journal ends")?;
                if std::mem::take(&mut host.committed) {
                    encode_report::stopped_after(stop_after, host.blocks, host.hours + first_hours);
                }
                break;
            }
            Progress::Paused if host.hours >= limit => {
                writer.finish_stopped(source, &mut host, "the hours asked are written")?;
                if std::mem::take(&mut host.committed) {
                    encode_report::stopped_after(stop_after, host.blocks, host.hours + first_hours);
                }
                break;
            }
            Progress::Paused => continue,
            Progress::Undecided(_) => return Err(io::Error::other("A branch waits to be admitted")),
            Progress::AwaitsFacts => return Err(io::Error::other("The session's game facts are still being packed")),
        }
    }
    if memory && engine_allocation::labels::ENABLED {
        encode_report::report_phases();
    }
    eprintln!("{}", encode_report::unwritten_line(&writer));
    let mut line = encode_report::written(&writer, out, host.revisions, host.hours, started, timed)?;
    line.insert("cpu_before_the_end_s".into(), json!(recording_cpu.get()));
    line.insert("finalize_s".into(), json!(host.last_hour_at.map(|at| at.elapsed().as_secs_f64())));
    line.insert("build".into(), json!({ "memory_labels": engine_allocation::labels::ENABLED, "multiplied": multiplication_enabled }));
    println!("{}", serde_json::Value::Object(line));
    Ok(())
}

fn journal_facts(directory: &Path, capture: u32, given: Option<PathBuf>) -> io::Result<Option<(PathBuf, Vec<u8>)>> {
    let (campaign, session) = encode_report::journal_start(directory, capture)?;
    let (path, session_only) = match given {
        Some(path) => (path, false),
        None => match encode_report::session_facts_file(&std::path::absolute(directory)?, &campaign) {
            Some(path) => (path, true),
            None => return Ok(None),
        },
    };
    let bytes = std::fs::read(&path)?;
    let pack = encode_report::facts_pack(&path, bytes, &session.identity, session_only)?;
    Ok(Some((path, pack)))
}

fn process_cpu() -> f64 {
    use windows_sys::Win32::{
        Foundation::FILETIME,
        System::Threading::{GetCurrentProcess, GetProcessTimes},
    };
    let mut times = [FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 }; 4];
    let [created, exited, kernel, user] = &mut times;
    // SAFETY: the four times are writable, and the pseudo handle names this process.
    if unsafe { GetProcessTimes(GetCurrentProcess(), created, exited, kernel, user) } == 0 {
        return 0.0;
    }
    let ticks = |time: &FILETIME| u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime);
    (ticks(kernel) + ticks(user)) as f64 / 1e7
}
