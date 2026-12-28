use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use app_runtime::data::reader::{self, Asked, Opened};
use app_runtime::data::{self, Ask, Header, PageAsk};
use dataset::commands::{ActorTimeline, ClockChange, ClockControl, Commands, Counts, HourCounts, Observation, Placement, PlayerName, Span, TimelineInput};
use dataset::{Facts, Hour as FoldHour, Instance, Registration};
use recorder_forms::recorded::{OpenControl, open_immediate, refresh};
use recording_format::directory::encode_run_list;
use recording_format::envelope::footer;
use recording_format::{Codec, Extent, Hour, RecordingFile, Root, RunRef, Standing, Standings, StringId, TableId};
use replay::campaign::recorded::Threads;
use replay_data::rows::TableId as Recorded;

const APART: i32 = 3;

#[derive(Clone)]
struct Hidden {
    hour: Hour,
    how: &'static str,
    tables: Vec<Recorded>,
}

fn inputs(registration: Registration) -> Vec<Recorded> {
    let mut tables: Vec<Recorded> = registration.inputs().iter().map(|input| input.table).collect();
    tables.sort_unstable();
    tables.dedup();
    tables
}

fn chains() -> Vec<Registration> {
    let mut seen = BTreeSet::new();
    let mut all: Vec<Registration> = catalogue::datasets().filter(|registration| registration.chain() && seen.insert(registration.name())).collect();
    all.sort_by_key(|registration| registration.name());
    all
}

fn plan(from: Hour, through: Hour) -> Vec<Hidden> {
    let mut every: Vec<Recorded> = chains().into_iter().flat_map(inputs).collect();
    every.sort_unstable();
    every.dedup();
    let mut hour = from;
    let mut hidden = Vec::new();
    let mut add = |how, tables: Vec<Recorded>| {
        if hour <= through {
            hidden.push(Hidden { hour, how, tables });
        }
        hour += APART;
    };
    for how in ["unavailable", "not recorded", "in part"] {
        add(how, every.clone());
    }
    for &table in &every {
        add("unavailable", vec![table]);
    }
    for &table in &every {
        add("not recorded", vec![table]);
    }
    hidden
}

fn standing(how: &str) -> Standing {
    match how {
        "unavailable" => Standing::Unavailable(StringId(0)),
        "not recorded" => Standing::NotRecorded(StringId(0)),
        _ => Standing::Truncated { missing: 1 },
    }
}

fn hidden_in(held: &Standings, hours: &BTreeMap<Hour, Standing>) -> Standings {
    let mut turns: BTreeSet<Hour> = held.runs().iter().map(|&(hour, _)| hour).collect();
    for &hour in hours.keys() {
        turns.insert(hour);
        turns.insert(hour + 1);
    }
    let mut made = Standings::default();
    for hour in turns {
        if let Some(there) = held.at(hour) {
            made.push(hour, hours.get(&hour).copied().unwrap_or(there));
        }
    }
    made
}

fn put(bytes: &mut Vec<u8>, raw: &[u8]) -> Extent {
    let extent = Extent { offset: bytes.len() as u64, stored: raw.len() as u32, raw: raw.len() as u32, codec: Codec::Packed, check: recording_format::bits::check(raw) };
    bytes.extend_from_slice(raw);
    extent
}

fn hide(source: &Path, made: &Path) -> Result<(), String> {
    let mut bytes = std::fs::read(source).map_err(|error| error.to_string())?;
    let file = RecordingFile::open(Arc::new(std::fs::File::open(source).map_err(|error| error.to_string())?)).map_err(|error| error.to_string())?;
    let chosen = file.runs().iter().max_by_key(|run| (run.through - run.first, run.run)).ok_or("no run")?.run;
    let mut runs = Vec::new();
    for held in file.runs() {
        let mut dir = file.run_dir(held.run).map_err(|error| error.to_string())?;
        dir.tables.retain(|table| matches!(table.spec.table, TableId::Recorded(_)));
        if held.run == chosen {
            let length = dir.through - dir.start.first;
            for one in plan(dir.start.first + length / 5, dir.through) {
                println!("{}\t{}\t{}\t{}", held.run.0, one.hour, one.how, one.tables.iter().map(|table| format!("{table:?}")).collect::<Vec<_>>().join(","));
                for table in one.tables {
                    if let Some(at) = dir.tables.iter_mut().find(|dir| dir.spec.table == TableId::Recorded(table as u16)) {
                        at.standings = hidden_in(&at.standings, &BTreeMap::from([(one.hour, standing(one.how))]));
                    }
                }
            }
        }
        let directory = put(&mut bytes, &dir.encode());
        runs.push(RunRef { directory: Some(directory), page: None, ..*held });
    }
    let finished = put(&mut bytes, &encode_run_list(&runs));
    let root = Root { finished: Some(finished), open: Vec::new(), forms: Vec::new(), ..file.root().clone() }.encode();
    let at = bytes.len() as u64;
    let mut digest = [0; 16];
    digest.copy_from_slice(&blake3::hash(&root).as_bytes()[..16]);
    bytes.extend_from_slice(&root);
    bytes.extend_from_slice(&footer(at, root.len() as u64, &digest));
    std::fs::write(made, bytes).map_err(|error| error.to_string())
}

fn walked(registration: Registration, facts: &Facts) -> Option<String> {
    let Registration::Chain(dataset) = registration else { return None };
    if !dataset.inputs.is_empty() {
        return None;
    }
    let instance = dataset.descriptor.instance(dataset.descriptor.params([]).ok()?);
    let mut fold = (dataset.open)(&instance, facts);
    for hour in 0..=20 {
        fold.hour(&FoldHour::without_tables(hour, hour == 0));
        fold.settle();
    }
    let before = fold.shown().table.len();
    let old = fold.shown().missing.clone();
    fold.gap_at(21, "not covered");
    fold.settle();
    let at = fold.shown();
    Some(format!("{instance}\tgap\tall\t21\t{before}\t{}\t{}\t{}\t{}", at.table.len(), at.table.len(), old.as_deref().unwrap_or_default(), at.missing.as_deref().unwrap_or_default()))
}

fn commands() -> Facts {
    let spans = (0..=20).map(|hour| Span { from_qpc: hour as u64 * 10, to_qpc: hour as u64 * 10 + 10, hour, paused: false, speed: Some(2), complete: true }).collect();
    let pause = ClockChange { qpc: 11, hour: 1, control: ClockControl::Pause, paused: true, speed: Some(2), complete: true, by: None };
    let counts = (0..=20).map(|hour| HourCounts { hour, counts: Counts { orders: 5, ..Counts::default() }, incomplete: false }).collect();
    let seen = Observation { at_qpc: 0, end_qpc: 210, country: 1, player: 1, tag: Some("GER".to_owned()), name: PlayerName::of(b"A"), counts };
    let timeline = TimelineInput {
        hours: (0, 20),
        load_from_qpc: None,
        session: 1,
        capture: 1,
        world: 1,
        frequency: 10,
        spans,
        actors: vec![ActorTimeline { actor: 1, player_id: "1".to_owned(), observations: vec![seen] }],
        unknown_hours: Vec::new(),
        paused_unknown_hours: Vec::new(),
        clock: vec![pause],
    };
    Facts { commands: Commands::new(true, vec![timeline], vec![(1, vec![(0, Placement::Placed(1))])]).into(), ..Facts::default() }
}

struct Shown {
    rows: Vec<String>,
    why: Option<String>,
}

fn shown(opened: &mut Opened, instance: &Instance, hour: i32) -> Result<Shown, String> {
    let ask = Ask { from: hour, to: hour, ..Default::default() };
    let head = Header { recording: String::new(), branch: opened.branch, warnings: Vec::new() };
    let mut out = Vec::new();
    match data::stream_json(&mut opened.reading, instance, &ask, &head, PageAsk::default(), None, false, &mut out, &|_, _| {}) {
        Ok(_) => {}
        Err(data::StreamError::BeforeOutput(why) | data::StreamError::MidStream(why)) => return Err(format!("{}: {}", why.code, why.message)),
    }
    let told: serde_json::Value = serde_json::from_slice(&out).map_err(|error| error.to_string())?;
    let reading = &told["readings"][0];
    let rows = reading["rows"].as_array().ok_or("no rows")?.iter().map(ToString::to_string).collect();
    let missing = &reading["notes"]["missing"];
    let why = missing.as_object().map(|said| {
        let index = said.values().find_map(serde_json::Value::as_u64).or_else(|| said.values().find_map(|value| value.as_array().and_then(|both| both.iter().rev().find_map(serde_json::Value::as_u64))));
        index.and_then(|index| told["reasons"][index as usize].as_str()).map_or_else(|| missing.to_string(), str::to_owned)
    });
    Ok(Shown { rows, why })
}

fn questions(registration: Registration) -> Vec<Vec<(String, String)>> {
    let mut all = vec![Vec::new()];
    for param in registration.descriptor().params {
        for choice in param.choices.iter().filter(|choice| **choice != param.default) {
            all.push(vec![(param.name.to_owned(), (*choice).to_owned())]);
        }
    }
    all
}

fn ask(recording: &Path, plan: &Path, control: &OpenControl) -> Result<(), String> {
    let told = std::fs::read_to_string(plan).map_err(|error| error.to_string())?;
    let hidden: Vec<(u32, i32, String, Vec<String>)> = told
        .lines()
        .map(|line| {
            let cells: Vec<&str> = line.split('\t').collect();
            (cells[0].parse().unwrap_or(0), cells[1].parse().unwrap_or(0), cells[2].to_owned(), cells[3].split(',').map(str::to_owned).collect())
        })
        .collect();
    let run = hidden.first().ok_or("an empty plan")?.0;
    refresh(recording, Threads::Global, control, || {}, None).map_err(|error| error.to_string())?;
    let viewed = open_immediate(recording, Threads::Global, control.cache_root.as_deref()).map_err(|error| error.to_string())?;
    let lines = reader::lines(viewed.recorded.reader(), &recording::Choices::default())?;
    let (branch, line) = lines.into_iter().rfind(|(_, line)| line.stretches.iter().any(|stretch| stretch.run.0 == run)).ok_or("no history goes through the run")?;
    let stretch = line.stretches.iter().find(|stretch| stretch.run.0 == run).cloned().ok_or("no stretch")?;
    eprintln!("history {branch}, run {run}, hours {} to {}", stretch.first, stretch.last);
    drop(viewed);
    let jobs: Vec<(Registration, Vec<(String, String)>)> = chains().into_iter().flat_map(|registration| questions(registration).into_iter().map(move |way| (registration, way))).collect();
    let next = AtomicUsize::new(0);
    let said = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..6 {
            scope.spawn(|| {
                let mut held: Option<Opened> = None;
                while let Some((registration, way)) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let mut lines = Vec::new();
                    let own: HashSet<String> = inputs(*registration).iter().map(|table| format!("{table:?}")).collect();
                    let instance = match data::instance(registration.name(), way) {
                        Ok(instance) => instance,
                        Err(why) => {
                            lines.push(format!("{}\t{way:?}\t\t\t\t\t\t{}\t", registration.name(), why.message));
                            continue;
                        }
                    };
                    if held.is_none() {
                        let asked = Asked { instance: &instance, hours: [i32::MIN, i32::MIN], show_hidden: false };
                        held = reader::open(recording, Some(branch), &BTreeMap::new(), &asked, control, &|| {}).ok();
                    }
                    let Some(opened) = held.as_mut() else { return };
                    for (_, hour, how, tables) in &hidden {
                        if tables.len() == 1 && !own.contains(&tables[0]) || *hour <= stretch.first || *hour > stretch.last {
                            continue;
                        }
                        let which = if tables.len() == 1 { tables[0].as_str() } else { "all" };
                        let (before, at) = (shown(opened, &instance, hour - 1), shown(opened, &instance, *hour));
                        lines.push(match (before, at) {
                            (Ok(before), Ok(at)) => {
                                let old: HashSet<&String> = before.rows.iter().collect();
                                let kept = at.rows.iter().filter(|row| old.contains(row)).count();
                                format!("{instance}\t{how}\t{which}\t{hour}\t{}\t{}\t{kept}\t{}\t{}", before.rows.len(), at.rows.len(), before.why.unwrap_or_default(), at.why.unwrap_or_default())
                            }
                            (before, at) => format!("{instance}\t{how}\t{which}\t{hour}\t\t\t\t{}\t{}", before.err().unwrap_or_default(), at.err().unwrap_or_default()),
                        });
                    }
                    said.lock().expect("no one stops here").extend(lines);
                }
            });
        }
    });
    let mut said = said.into_inner().expect("no one stops here");
    let facts = commands();
    said.extend(chains().into_iter().filter_map(|registration| walked(registration, &facts)));
    said.sort();
    println!("question\thow\ttable\thour\trows before\trows\tof them as before\treason before\treason");
    for line in said {
        println!("{line}");
    }
    Ok(())
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let word = |at: usize| args.get(at).map(PathBuf::from).ok_or("untold hide RECORDING OUT > PLAN | untold ask OUT PLAN GAME USER CACHE");
    replay_combat::install();
    catalogue::install(&catalogue_native::REGISTRY);
    app_runtime::entry::read_weather();
    if args.first().is_some_and(|first| first == "hide") {
        return hide(&word(1)?, &word(2)?);
    }
    content_reader_layers::set_install_dirs(word(3)?, word(4)?);
    content_reader_layers::content::set_hash_cache_dir(word(5)?.join("hashes"));
    ask(&word(1)?, &word(2)?, &OpenControl { cache_root: Some(word(5)?.join("form-cache")), ..Default::default() })
}

fn main() {
    if let Err(why) = run() {
        eprintln!("untold: {why}");
        std::process::exit(1);
    }
}
