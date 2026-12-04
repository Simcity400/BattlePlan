use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn battleplan(args: &[&str]) -> Output {
    Command::new(program()).args(args).output().expect("the program starts")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn the_program_in_data_mode_bakes_a_table_once_then_reads_it_as_json_and_csv() {
    let root = Dir(std::env::temp_dir().join(format!("battleplan-data-cli-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&root.0);
    std::fs::create_dir_all(&root.0).unwrap();
    let recording = root.0.join("invented.battleplan");
    dashboard_base::test_fixtures::bakeable_recording(&recording, b"data-cli-campaign", 48);
    let (recording, data) = (recording.display().to_string(), root.0.join("data").display().to_string());

    let first = battleplan(&["data", "read", &recording, "world.factories", "--hour", "30", "--data", &data]);
    assert!(first.status.success(), "{:?}: {}", first.status, text(&first.stderr));
    assert!(text(&first.stderr).contains(bake_app::data::BAKING), "the first read says on stderr that it bakes: {}", text(&first.stderr));
    let json: serde_json::Value = serde_json::from_slice(&first.stdout).unwrap_or_else(|e| panic!("the output is JSON: {e}\n{}", text(&first.stdout)));
    let rows = json["readings"][0]["rows"].as_array().expect("a reading at the hour asked");
    let zedland = rows.iter().find(|row| row["key"].as_str().is_some_and(|key| key.starts_with("ZZA"))).unwrap_or_else(|| panic!("a row keyed by the recording's tag: {rows:?}"));
    assert_eq!(zedland["name"]["value"], "Zedland", "the recording's own name beside the key");
    assert_eq!(zedland["cells"]["military.built"], serde_json::json!({ "value": 6, "state": "recorded" }));

    let again = battleplan(&["data", "read", &recording, "world.factories", "--hour", "30", "--format", "csv", "--data", &data]);
    assert!(again.status.success(), "{}", text(&again.stderr));
    assert!(!text(&again.stderr).contains(bake_app::data::BAKING), "a baked table is read without baking again: {}", text(&again.stderr));
    let csv = text(&again.stdout);
    assert!(csv.lines().any(|line| line.starts_with("30,") && line.contains(",Zedland,military.built,6,recorded")), "{csv}");

    let unknown = battleplan(&["data", "read", &recording, "world.factorys", "--hour", "30", "--data", &data]);
    assert_eq!(unknown.status.code(), Some(2));
    assert!(text(&unknown.stderr).contains(bake_app::data::UNKNOWN_DATASET) && text(&unknown.stderr).contains("world.factories"), "{}", text(&unknown.stderr));
    assert!(unknown.stdout.is_empty());

    let listed = battleplan(&["data", "datasets", "--json"]);
    assert!(listed.status.success());
    let listed: serde_json::Value = serde_json::from_slice(&listed.stdout).unwrap();
    assert!(listed.as_array().unwrap().iter().any(|d| d["name"] == "world.factories"));
}

const HOME_VARIABLES: [&str; 7] = ["APPDATA", "LOCALAPPDATA", "USERPROFILE", "HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME"];

fn run_in(folder: &Path, home: &Path, args: &[&str]) -> Ran {
    let mut command = Command::new(program());
    command.args(args).current_dir(folder);
    for variable in HOME_VARIABLES {
        command.env(variable, home);
    }
    command.output().expect("the program starts").into()
}

fn in_process(args: &[&str]) -> Ran {
    let (command, args) = args.split_first().expect("a command");
    assert_eq!(*command, bake_app::data::COMMAND);
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    let code = bake_app::data::run_on(&args, &mut stdout, &mut stderr);
    Ran { code: Some(code), stdout, stderr }
}

#[derive(Clone)]
struct Ran {
    code: Option<i32>,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

impl From<Output> for Ran {
    fn from(output: Output) -> Self {
        Self { code: output.status.code(), stdout: output.stdout, stderr: output.stderr }
    }
}

fn held(root: &Path) -> BTreeMap<PathBuf, (u64, std::time::SystemTime)> {
    let mut found = BTreeMap::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(folder) = pending.pop() {
        for entry in std::fs::read_dir(&folder).unwrap() {
            let entry = entry.unwrap();
            let metadata = entry.metadata().unwrap();
            if metadata.is_dir() {
                pending.push(entry.path());
            }
            found.insert(entry.path(), (metadata.len(), metadata.modified().unwrap()));
        }
    }
    found
}

const CAMPAIGN: &str = "campaign.battleplan";

#[derive(Default)]
struct Tally {
    at_hour: (Vec<String>, usize),
    windows: (Vec<String>, usize),
    refused: Vec<(String, String)>,
    history: Vec<String>,
    differ: Vec<String>,
    with_rows: BTreeSet<String>,
}

const TABLE_ASKS: &[&[&str]] = &[&["--from", "0", "--to", "47"], &["--from", "0", "--to", "47", "--format", "csv"], &["--hour", "30"], &["--hour", "47", "--format", "csv"]];
const LOG_ASKS: &[&[&str]] = &[&["--hour", "30"], &["--from", "0", "--to", "47"], &["--from", "0", "--to", "47", "--format", "csv"], &["--from", "12", "--to", "36"], &["--from", "12", "--to", "36", "--format", "csv"]];

fn asks(kind: &str) -> &'static [&'static [&'static str]] {
    if kind == "log" { LOG_ASKS } else { TABLE_ASKS }
}

fn read_args<'a>(recording: &'a str, name: &'a str, ask: &[&'a str]) -> Vec<&'a str> {
    let mut args = vec!["data", "read", recording, name];
    args.extend_from_slice(ask);
    args
}

fn with_data<'a>(mut args: Vec<&'a str>, data: &'a str) -> Vec<&'a str> {
    args.extend_from_slice(&["--data", data]);
    args
}

fn sweep(datasets: &[(String, String)], read: impl Fn(&str, &str, usize) -> (Ran, Ran) + Sync) -> Tally {
    let tally = Mutex::new(Tally::default());
    let next = AtomicUsize::new(0);
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get()).min(12);
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                while let Some((name, kind)) = datasets.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let mut refused = None;
                    let mut differs = false;
                    for (at, ask) in asks(kind).iter().enumerate() {
                        let (on_new, on_old) = read(name, kind, at);
                        assert!(!text(&on_old.stderr).contains(bake_app::data::BAKING), "{name} {ask:?} reads the old format's data baked once: {}", text(&on_old.stderr));
                        if on_new.code == Some(0) {
                            let said = text(&on_old.stderr);
                            assert!(text(&on_new.stderr).lines().all(|line| said.lines().any(|old| old == line)), "{name} {ask:?} says on stderr only what the old format says: {}\n--- old\n{said}", text(&on_new.stderr));
                            if on_old.code != Some(0) || on_new.stdout != on_old.stdout {
                                tally.lock().unwrap().differ.push(format!("{name} {ask:?}: old {:?} {}\n--- old\n{}\n--- new\n{}", on_old.code, text(&on_old.stderr), first_lines(&on_old.stdout), first_lines(&on_new.stdout)));
                                differs = true;
                            }
                            let printed = text(&on_new.stdout);
                            if printed.contains("\"rows\":[\n{\"key\"") || printed.contains("\"occurrences\":[\n{\"position\"") {
                                tally.lock().unwrap().with_rows.insert(name.clone());
                            }
                            continue;
                        }
                        let why = text(&on_new.stderr);
                        assert!(on_new.stdout.is_empty(), "{name} {ask:?} is refused with nothing on stdout: {}", first_lines(&on_new.stdout));
                        let why = why.lines().last().unwrap_or_default().to_owned();
                        assert!(why.starts_with("battleplan data: ") && why.len() > "battleplan data: ".len(), "{name} {ask:?} is refused by name: {:?}", text(&on_new.stderr));
                        if kind == "history" {
                            assert_eq!((on_new.code, text(&on_new.stderr)), (on_old.code, text(&on_old.stderr)), "{name}: a history is refused as it is today");
                        } else {
                            assert_eq!(on_new.code, Some(1), "{name} {ask:?}: {why}");
                        }
                        refused.get_or_insert_with(|| format!("{ask:?}: {}", why.trim()));
                    }
                    let mut tally = tally.lock().unwrap();
                    match kind.as_str() {
                        "history" => tally.history.push(name.clone()),
                        "log" => tally.windows.1 += 1,
                        _ => tally.at_hour.1 += 1,
                    }
                    match (kind.as_str(), refused) {
                        ("history", _) => {}
                        (_, Some(why)) => tally.refused.push((name.clone(), why)),
                        _ if differs => {}
                        ("log", None) => tally.windows.0.push(name.clone()),
                        (_, None) => tally.at_hour.0.push(name.clone()),
                    }
                }
            });
        }
    });
    let mut tally = tally.into_inner().unwrap();
    for names in [&mut tally.at_hour.0, &mut tally.windows.0, &mut tally.history, &mut tally.differ] {
        names.sort();
    }
    tally.refused.sort();
    tally
}

impl Tally {
    fn outcome(&self, name: &str) -> String {
        if self.history.iter().any(|n| n == name) {
            return "history refused as today".to_owned();
        }
        if let Some((_, why)) = self.refused.iter().find(|(n, _)| n == name) {
            return format!("refused {why}");
        }
        if self.at_hour.0.iter().chain(&self.windows.0).any(|n| n == name) {
            return format!("equal, rows printed {}", self.with_rows.contains(name));
        }
        "differs".to_owned()
    }
}

fn refusal_kind(name: &str, why: &str) -> String {
    let said = why.split_once("battleplan data: ").map_or(why, |(_, said)| said).replace(name, "");
    let (log, said) = match said.trim_start().strip_prefix("before hour ").and_then(|rest| rest.split_once(": ")) {
        Some((_, rest)) => (true, rest.to_owned()),
        None => (false, said),
    };
    format!("{log} {}", said.split(": ").next().unwrap_or_default())
}

#[test]
fn a_new_format_recording_reads_through_the_reader_byte_for_byte_as_the_old_and_writes_nothing() {
    let root = Dir(std::env::temp_dir().join(format!("battleplan-data-reader-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&root.0);
    let (old, new, old_home, new_home, swept) = (root.0.join("old"), root.0.join("new"), root.0.join("old-home"), root.0.join("new-home"), root.0.join("swept"));
    for folder in [&old, &new, &old_home, &new_home, &swept] {
        std::fs::create_dir_all(folder).unwrap();
    }
    dashboard_base::test_fixtures::bakeable_recording(&old.join(CAMPAIGN), b"data-reader-campaign", 48);
    dashboard_base::test_fixtures::bakeable_native_recording(&new.join(CAMPAIGN), b"data-reader-campaign", 48);

    let datasets: Vec<(String, String)> = {
        let listed = in_process(&["data", "datasets", "--json"]);
        assert_eq!(listed.code, Some(0), "{}", text(&listed.stderr));
        let listed: serde_json::Value = serde_json::from_slice(&listed.stdout).unwrap();
        listed.as_array().unwrap().iter().map(|d| (d["name"].as_str().unwrap().to_owned(), d["kind"].as_str().unwrap().to_owned())).collect()
    };
    assert!(datasets.len() > 100, "{datasets:?}");

    let recording = swept.join(CAMPAIGN);
    let swept_recording = recording.display().to_string();
    std::fs::copy(new.join(CAMPAIGN), &recording).unwrap();
    let on_new: Vec<Vec<Ran>> = {
        let holding = std::fs::File::open(&recording).expect("the recording may be held open for reading");
        let before = held(&swept);
        let next = AtomicUsize::new(0);
        let reads: Vec<Mutex<Vec<Ran>>> = datasets.iter().map(|_| Mutex::new(Vec::new())).collect();
        let workers = std::thread::available_parallelism().map_or(4, |n| n.get()).min(12);
        std::thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| {
                    loop {
                        let at = next.fetch_add(1, Ordering::Relaxed);
                        let Some((name, kind)) = datasets.get(at) else { break };
                        *reads[at].lock().unwrap() = asks(kind).iter().map(|ask| in_process(&read_args(&swept_recording, name, ask))).collect();
                    }
                });
            }
        });
        drop(holding);
        assert_eq!(held(&swept), before, "reading a new-format recording in process creates or changes no file beside it");
        reads.into_iter().map(|reads| reads.into_inner().unwrap()).collect()
    };
    std::fs::copy(old.join(CAMPAIGN), &recording).unwrap();
    let old_data = root.0.join("old-data").display().to_string();
    let baked = run_in(&old, &old_home, &["data", "read", CAMPAIGN, "world.factories", "--hour", "30", "--data", &old_data]);
    assert!(baked.code == Some(0) && text(&baked.stderr).contains(bake_app::data::BAKING), "the old format bakes its data once, as the app's background bake does: {}", text(&baked.stderr));
    let place: BTreeMap<&str, usize> = datasets.iter().enumerate().map(|(at, (name, _))| (name.as_str(), at)).collect();
    let tally = sweep(&datasets, |name, kind, at| {
        let on_old = in_process(&with_data(read_args(&swept_recording, name, asks(kind)[at]), &old_data));
        (on_new[place[name]][at].clone(), on_old)
    });
    drop(on_new);
    eprintln!(
        "AT AN HOUR {} of {}; WINDOWS {} of {}; REFUSED BY NAME {}; HISTORIES REFUSED AS TODAY {}\nat an hour: {:?}\nwindows: {:?}\nrefused:\n{}",
        tally.at_hour.0.len(),
        tally.at_hour.1,
        tally.windows.0.len(),
        tally.windows.1,
        tally.refused.len(),
        tally.history.len(),
        tally.at_hour.0,
        tally.windows.0,
        tally.refused.iter().map(|(name, why)| format!("  {name}: {why}")).collect::<Vec<_>>().join("\n")
    );
    assert!(tally.differ.is_empty(), "every dataset the reader answers prints what the old format prints:\n{}", tally.differ.join("\n\n"));
    assert_eq!(tally.at_hour.0.len() + tally.windows.0.len() + tally.refused.len() + tally.history.len(), datasets.len(), "every listed dataset is answered equal or refused by name");
    let compared: Vec<&String> = tally.at_hour.0.iter().chain(&tally.windows.0).filter(|name| tally.with_rows.contains(*name)).collect();
    eprintln!("EQUAL WITH ROWS PRINTED {}: {compared:?}", compared.len());
    for printed in ["diplomacy.autonomy-levels", "diplomacy.pact-kinds", "wars.faction-rules", "world.game-score-multipliers"] {
        assert!(compared.iter().any(|name| *name == printed), "{printed} prints rows and is compared equal: {compared:?}");
    }
    assert!(compared.iter().any(|name| *name == "world.factories"), "a dataset that names countries prints rows and is compared equal once the recording's identities are read: {compared:?}");
    for answered in ["politics.idea-categories", "research.doctrine-folders", "research.folders", "intelligence.raids", "production.spending-months"] {
        assert!(tally.at_hour.0.iter().any(|name| name == answered), "{answered}, read from the recording's own content definitions or asked as the window its form is, prints at every hour what the old format prints: {:?}", tally.refused);
    }

    let kind_of = |name: &str| datasets.iter().find(|(n, _)| n == name).map(|(_, kind)| kind.clone()).unwrap();
    let mut through_program: BTreeSet<String> = ["world.factories".to_owned(), "politics.idea-categories".to_owned()].into();
    for kind in ["table", "series", "log"] {
        let mut equal = compared.iter().copied().chain(&tally.at_hour.0).chain(&tally.windows.0);
        through_program.extend(equal.find(|name| kind_of(name) == kind).cloned());
    }
    through_program.extend(tally.history.first().cloned());
    let mut refusal_kinds = BTreeSet::new();
    for (name, why) in &tally.refused {
        if refusal_kinds.insert(refusal_kind(name, why)) {
            through_program.insert(name.clone());
        }
    }
    let through_program: Vec<(String, String)> = through_program.into_iter().map(|name| (name.clone(), kind_of(&name))).collect();
    eprintln!("THROUGH THE PROGRAM {}: {through_program:?}", through_program.len());
    for kind in ["table", "series", "log", "history"] {
        assert!(through_program.iter().any(|(_, k)| k == kind), "the program reads a {kind}: {through_program:?}");
    }

    let holding = std::fs::File::open(new.join(CAMPAIGN)).expect("another process may hold the recording open for reading");
    let before = (held(&new), held(&new_home));

    let listed = run_in(&new, &new_home, &["data", "datasets", "--json"]);
    assert_eq!(listed.code, Some(0));
    assert_eq!(listed.stdout, in_process(&["data", "datasets", "--json"]).stdout, "the program lists what the command lists in process");

    let program = sweep(&through_program, |name, kind, at| {
        let args = read_args(CAMPAIGN, name, asks(kind)[at]);
        let on_new = run_in(&new, &new_home, &args);
        (on_new, run_in(&old, &old_home, &with_data(args, &old_data)))
    });
    assert!(program.differ.is_empty(), "through the program, every dataset the reader answers prints what the old format prints:\n{}", program.differ.join("\n\n"));
    for (name, _) in &through_program {
        assert_eq!(program.outcome(name), tally.outcome(name), "{name} reads through the program as it reads in process");
    }

    for (args, situation) in [
        (vec!["data", "read", CAMPAIGN, "world.factorys", "--hour", "30"], "an unknown dataset"),
        (vec!["data", "read", CAMPAIGN, "world.factories", "--hour", "48"], "an hour after the recording"),
        (vec!["data", "read", CAMPAIGN, "world.factories", "--from", "40", "--to", "60"], "a range running past the recording"),
        (vec!["data", "read", CAMPAIGN, "world.factories", "--hour", "30", "--branch", "9"], "a history the recording does not hold"),
        (vec!["data", "read", CAMPAIGN, "world.factories", "--hour", "30", "--param", "nope=1"], "an unknown parameter"),
    ] {
        let on_new = run_in(&new, &new_home, &args);
        let on_old = run_in(&old, &old_home, &with_data(args.clone(), &old_data));
        assert!(on_old.code != Some(0), "{situation} is refused today");
        let (said_new, said_old) = (text(&on_new.stderr), text(&on_old.stderr));
        assert_eq!((on_new.code, said_new.lines().last()), (on_old.code, said_old.lines().last()), "{situation} is refused as today");
        assert!(said_new.lines().all(|line| said_old.lines().any(|old| old == line)), "{situation}: {said_new}\n--- old\n{said_old}");
        assert!(on_new.stdout.is_empty(), "{situation}");
    }

    for choice in [&["--branch", "1"][..], &["--branch", "1", "--join", "1:9"]] {
        let mut args = vec!["data", "read", CAMPAIGN, "diplomacy.pact-kinds", "--from", "20", "--to", "30"];
        args.extend_from_slice(choice);
        let on_new = run_in(&new, &new_home, &args);
        let on_old = run_in(&old, &old_home, &with_data(args, &old_data));
        assert!(on_old.code == Some(0) && on_new.code == Some(0), "{choice:?}: {} / {}", text(&on_old.stderr), text(&on_new.stderr));
        assert_eq!(text(&on_new.stdout), text(&on_old.stdout), "{choice:?} names the same history in both formats");
    }

    drop(holding);
    assert_eq!((held(&new), held(&new_home)), before, "reading a new-format recording creates or changes no file");

    let broken = root.0.join("broken");
    std::fs::create_dir_all(&broken).unwrap();
    let bytes = std::fs::read(new.join(CAMPAIGN)).unwrap();
    std::fs::write(broken.join(CAMPAIGN), &bytes[..bytes.len() / 2]).unwrap();
    let unreadable = run_in(&broken, &new_home, &["data", "read", CAMPAIGN, "world.factories", "--hour", "30"]);
    assert_eq!(unreadable.code, Some(1), "{}", text(&unreadable.stderr));
    assert!(text(&unreadable.stderr).starts_with(&format!("battleplan data: The recording {CAMPAIGN} {}: ", bake_app::data::UNREADABLE)), "{}", text(&unreadable.stderr));
    assert!(unreadable.stdout.is_empty());
}

fn first_lines(bytes: &[u8]) -> String {
    text(bytes).lines().take(12).collect::<Vec<_>>().join("\n")
}

fn program() -> String {
    if let Some(path) = std::env::var_os("NEXTEST_BIN_EXE_battleplan").or_else(|| std::env::var_os("CARGO_BIN_EXE_battleplan")) {
        return path.to_string_lossy().into_owned();
    }
    let test = std::env::current_exe().expect("the test knows its own path");
    let profile = test.parent().and_then(std::path::Path::parent).expect("a test runs from target/<profile>/deps");
    profile.join(format!("battleplan{}", std::env::consts::EXE_SUFFIX)).to_string_lossy().into_owned()
}
