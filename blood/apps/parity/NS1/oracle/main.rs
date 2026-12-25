//! `navy`: what the Rust version of the Naval Simulator works out, written down for the port to Blood. See `USAGE`.

#![recursion_limit = "256"]

use dashboard_widgets;

mod asked;
mod heap;
mod hours;
mod hunt;
mod made;
#[path = "../../tests/integration/common/navy.rs"]
mod navy;
mod readers;
mod setups;
#[path = "../../src/startup.rs"]
mod startup;
mod tell;
mod timing;
mod world;

use asked::{Asked, Case, Opened};
use game_naval::dice::Dice;
use game_naval::outcome::Trial;
use hours::Whole;
use naval_loadout::assemble::{Assembled, assemble};
use naval_setup::setup::Setup;
use std::fmt::Write as _;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::AtomicBool;

const USAGE: &str = "navy COMMAND, with --game DIR --user DIR --cache DIR [--recording FILE] for all but replies, world, clocks and powers (the made-up game needs its recording)

  profile DIR                      the settings of a user with these two folders, for battleplan-cli simulator .. --data DIR
  replies --ask FILE --out DIR     what battleplan-cli answers to each line of FILE, such as: simulator setup \"ENG:1939 vs USA:1939\" --data DIR
  world DIR                       the made-up game, five user folders (plain and one for each mod) and their recordings
  setups starts|recorded|made --out FILE   one setup a line, which may name its own seeds; starts [--navies 7] [--most N], made [--count 2000] [--seed 1], recorded [--part 2/8]
  plan   --setups FILE --out DIR   everything assemble hands to the engine, DIR/NAME.plan; --out FILE --digest yes: a line for each, its digest alone
  hours  --setups FILE --out FILE  [--seeds 0..3] [--whole HOUR|end|all] [--inner no]: the battle after every hour
  hunt   --setups FILE --out FILE  [--seeds 0..3] [--whole HOUR|end|all]: the hunt after every hour
  answers --setups FILE --out NAME [--seeds 0..3]: NAME.plans (digests), NAME.hours and NAME.hunt from one opening of the game
  rounds --setups FILE --out DIR  [--battles 4096]: every report between the rounds, DIR/NAME.json, one a line; --whole yes: DIR/NAME.report too
  time   --setups FILE --out FILE  [--battles 20] [--rounds 5] [--what fight|pool|search]
  powers --out FILE                [--count 200000] [--seed 1]: `power BASE EXPONENT RESULT` and `root VALUE RESULT`; --like pkg/game/vectors/fixed5.tsv: that file anew
  histories --out DIR              how every country starts, DIR/YEAR.starts
  clocks --out FILE                [--count 20000] [--seed 1]: ProvinceClock.place, .at and .update

  --only A,B and --part 2/8 take some of the setups; --slip N puts wrong value N in (a program built with the feature game-naval/bent).";

/// Our own folders, never the user's: what the app keeps goes below --own, or below a folder of this process.
fn own_folders(asked: &Asked) {
    let own = asked.get("own").map_or_else(|| std::env::temp_dir().join(format!("navy-own-{}", std::process::id())), PathBuf::from);
    let _ = std::fs::create_dir_all(&own);
    for name in ["BATTLEPLAN_AGENT_DIR", "BATTLEPLAN_CACHE", "BATTLEPLAN_FORM_CACHE"] {
        // SAFETY: called first in `main`, before any other thread is there to read the environment.
        unsafe { std::env::remove_var(name) };
    }
    for (name, folder) in platform::redirect(&own, &own) {
        // SAFETY: as above.
        unsafe { std::env::set_var(name, folder) };
    }
}

fn main() -> ExitCode {
    let asked = match Asked::read(std::env::args().skip(1)) {
        Ok(asked) if !asked.words.is_empty() => asked,
        other => {
            eprintln!("{}\n{USAGE}", other.err().unwrap_or_default());
            return ExitCode::from(2);
        }
    };
    own_folders(&asked);
    engine_heap::return_freed_memory_promptly();
    startup::install();
    match run(&asked) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("navy: {why}");
            ExitCode::FAILURE
        }
    }
}

fn run(asked: &Asked) -> Result<(), String> {
    if let Some(slip) = asked.get("slip") {
        let slip = slip.parse().map_err(|_| format!("--slip takes a number, not {slip}"))?;
        if !game_naval::bent::choose(slip) {
            return Err("this program was built without wrong values".into());
        }
    }
    match asked.words[0].as_str() {
        "world" => return world::write(&PathBuf::from(asked.words.get(1).ok_or("world takes a folder")?)),
        "powers" => {
            return asked.write(&match asked.get("like") {
                Some(path) => amounts(&std::fs::read_to_string(path).map_err(|error| format!("{path}: {error}"))?)?,
                None => powers(asked.number("count", 200_000)?, asked.number("seed", 1)?),
            });
        }
        "clocks" => return asked.write(&readers::clocks(asked.number("count", 20_000)?, asked.number("seed", 1)?)),
        "profile" => return profile(asked),
        "replies" => return replies(asked),
        "histories" | "setups" | "plan" | "hours" | "hunt" | "answers" | "rounds" | "time" => {}
        other => return Err(format!("{other} is no command\n{USAGE}")),
    }
    let opened = asked::open(asked)?;
    if asked.words[0] == "setups" {
        return asked.write(&setups::write(asked, &opened)?);
    }
    if asked.words[0] == "histories" {
        return readers::histories(asked, &opened);
    }
    let setups = asked::setups(asked)?;
    match asked.words[0].as_str() {
        "plan" => plan(asked, &opened, &setups),
        "rounds" => rounds(asked, &opened, &setups),
        "time" => {
            let rounds = asked.number("rounds", 5)?;
            asked.write(&match asked.get("what").unwrap_or("fight") {
                "fight" => timing::battles(&opened, &setups, asked.number("battles", 20)?, rounds)?,
                "pool" => timing::pool(&opened, &setups, asked.number("battles", 1_024)?, rounds)?,
                "search" => timing::search(&opened, &setups, asked.number("fleets", 500)?, rounds)?,
                other => return Err(format!("--what takes fight, pool or search, not {other}")),
            })
        }
        "answers" => {
            let out = asked.needs("out")?;
            for (kind, text) in [("plans", digests(&opened, &setups)), ("hours", battles(asked, &opened, &setups, false)?), ("hunt", battles(asked, &opened, &setups, true)?)] {
                std::fs::write(format!("{out}.{kind}"), text).map_err(|error| format!("{out}.{kind}: {error}"))?;
            }
            Ok(())
        }
        command => asked.write(&battles(asked, &opened, &setups, command == "hunt")?),
    }
}

/// What the command line answers to each line of a file, `simulator setup "ENG:1939" --data DIR`, through the app's own reading of words and its
/// own dispatcher, all in this process. A reply stands in OUT/LINE.json, LINE from 0 with three digits, after the line `EXIT` in OUT/LINE.exit.
fn replies(asked: &Asked) -> Result<(), String> {
    let (path, folder) = (asked.needs("ask")?, PathBuf::from(asked.needs("out")?));
    let text = std::fs::read_to_string(path).map_err(|error| format!("{path}: {error}"))?;
    let here = std::env::current_dir().map_err(|error| error.to_string())?;
    std::fs::create_dir_all(&folder).map_err(|error| format!("{}: {error}", folder.display()))?;
    let cancel = std::sync::Arc::new(AtomicBool::new(false));
    for (at, line) in text.lines().enumerate().filter(|(_, line)| !line.is_empty()) {
        let words = app_agent::request::words_of(line).into_iter().map(std::ffi::OsString::from);
        let (name, reply) = match app_agent::request::parse(words, &here) {
            Ok(app_agent::request::Asked::Run(request)) => {
                let mut ctx = app_runtime::agent::Ctx { progress: &|_| (), cancel: &cancel, local: None, started: None };
                (request.command.name, app_runtime::agent::execute(&request, &mut ctx))
            }
            Ok(_) => return Err(format!("line {at} asks for help or the version")),
            Err((command, failure)) => (command.map_or("", |command| command.name), app_agent::Reply::failed(failure)),
        };
        let failed = |error: std::io::Error| format!("{} {at}: {error}", folder.display());
        std::fs::write(folder.join(format!("{at:03}.json")), format!("{}\n", reply.envelope(name))).map_err(failed)?;
        std::fs::write(folder.join(format!("{at:03}.exit")), format!("{}\n", reply.exit())).map_err(failed)?;
    }
    Ok(())
}

/// The settings a user has once both folders are chosen, for `battleplan-cli simulator .. --data DIR`.
fn profile(asked: &Asked) -> Result<(), String> {
    let folder = PathBuf::from(asked.words.get(1).ok_or("profile takes a folder")?);
    let failed = |error: std::io::Error| format!("{}: {error}", folder.display());
    let folders = platform::Folders::under(&folder, &folder);
    let (config, data) = (folders.config().map_err(failed)?, folders.data().map_err(failed)?);
    std::fs::create_dir_all(&config).and_then(|()| std::fs::create_dir_all(&data)).map_err(failed)?;
    let mut settings = app_state::settings::Settings::default();
    settings.folders.game = Some(asked.needs("game")?.into());
    let shared = replay_settings::shared_folders::SharedFolders { user: Some(asked.needs("user")?.into()), ..Default::default() };
    let settings = serde_json::to_vec(&app_state::document::Stored(settings)).map_err(|error| error.to_string())?;
    let shared = serde_json::to_vec(&shared).map_err(|error| error.to_string())?;
    std::fs::write(config.join("settings.json"), settings).and_then(|()| std::fs::write(data.join(replay_settings::shared_folders::FILE), shared)).map_err(failed)
}

fn assembled(opened: &Opened, setup: &Setup) -> Result<Assembled, String> {
    let lab = &opened.lab;
    said(|| lab.scoped(|| assemble(&lab.content, setup)).map_err(|error| error.to_string())).and_then(|held| held)
}

/// What Rust's program says when it stops in the middle of something, where the app says that the battles could not be fought.
fn said<T>(work: impl FnOnce() -> T) -> Result<T, String> {
    thread_local! {
        static LAST: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
    }
    static QUIET: std::sync::Once = std::sync::Once::new();
    QUIET.call_once(|| {
        std::panic::set_hook(Box::new(|info| {
            let held = info.payload().downcast_ref::<String>().cloned().or_else(|| info.payload().downcast_ref::<&str>().map(|text| (*text).to_owned()));
            LAST.with(|last| *last.borrow_mut() = held.unwrap_or_default().replace('\n', " "));
        }));
    });
    catch_unwind(AssertUnwindSafe(work)).map_err(|_| format!("stops: {}", LAST.with(|last| last.borrow().clone())))
}

fn told(opened: &Opened, setup: &Setup) -> String {
    assembled(opened, setup).map_or_else(|why| format!("refused {why}\n"), |held| tell::lines("plan", &held))
}

/// `NAME LINES DIGEST` for each plan.
fn digests(opened: &Opened, setups: &[Case]) -> String {
    let mut out = String::new();
    for Case { name, setup, .. } in setups {
        let text = told(opened, setup);
        writeln!(out, "{name} {} {:016x}", text.lines().count(), tell::digest(&text)).expect("writing to a String cannot fail");
    }
    out
}

fn plan(asked: &Asked, opened: &Opened, setups: &[Case]) -> Result<(), String> {
    if asked.get("digest").is_some() {
        return asked.write(&digests(opened, setups));
    }
    let folder = PathBuf::from(asked.needs("out")?);
    std::fs::create_dir_all(&folder).map_err(|error| format!("{}: {error}", folder.display()))?;
    for Case { name, setup, .. } in setups {
        let path = folder.join(format!("{name}.plan"));
        std::fs::write(&path, told(opened, setup)).map_err(|error| format!("{}: {error}", path.display()))?;
    }
    Ok(())
}

fn battles(asked: &Asked, opened: &Opened, setups: &[Case], hunting: bool) -> Result<String, String> {
    let (usual, whole) = (asked.seeds()?, Whole::read(asked.get("whole"))?);
    let with_inner = asked.get("inner") != Some("no");
    let mut out = String::new();
    for Case { name, setup, seeds } in setups {
        let held = match assembled(opened, setup) {
            Ok(held) => held,
            Err(why) => {
                writeln!(out, "refused {name} {why}").expect("writing to a String cannot fail");
                continue;
            }
        };
        let trial = Trial::new(&held.rules, &held.operation, &held.wings);
        for &seed in seeds.as_ref().unwrap_or(&usual) {
            let fought = said(|| {
                if hunting {
                    hunt::hunt(&trial, name, seed, whole, &mut out);
                } else {
                    hours::fight(&trial, name, seed, whole, with_inner, &mut out);
                }
            });
            if let Err(why) = fought {
                writeln!(out, " {why}").expect("writing to a String cannot fail");
            }
        }
    }
    Ok(out)
}

fn rounds(asked: &Asked, opened: &Opened, setups: &[Case]) -> Result<(), String> {
    let folder = PathBuf::from(asked.needs("out")?);
    std::fs::create_dir_all(&folder).map_err(|error| format!("{}: {error}", folder.display()))?;
    let most = asked.number("battles", naval_lab::simulate::MOST_BATTLES)?;
    for Case { name, setup, .. } in setups {
        let (mut told, mut whole) = (String::new(), String::new());
        let done = said(|| {
            opened.lab.simulate(setup, most, &AtomicBool::new(false), |report| {
                told.push_str(&serde_json::to_value(&report).expect("a report is always written").to_string());
                told.push('\n');
                if asked.get("whole").is_some() {
                    whole.push_str(&tell::lines("report", &report));
                }
            })
        });
        if let Err(why) = done.and_then(|held| held.map_err(|error| error.to_string())) {
            writeln!(told, "refused {why}").expect("writing to a String cannot fail");
        }
        for (kind, text) in [("json", told), ("report", whole)].into_iter().filter(|(_, text)| !text.is_empty()) {
            let path = folder.join(format!("{name}.{kind}"));
            std::fs::write(&path, text).map_err(|error| format!("{}: {error}", path.display()))?;
        }
    }
    Ok(())
}

/// The pairs of pkg/game/vectors/fixed5.tsv once more: a, b, `fraction(a, b)`, `power(a % 3_000_000, b % 1_000_000)`, `square_root(a)`, tabs between.
fn amounts(like: &str) -> Result<String, String> {
    use game_base::fixed5::{fraction, power, square_root};
    let mut out = String::new();
    for line in like.lines() {
        let mut cells = line.split('\t').map(str::parse::<i64>);
        let (Some(Ok(a)), Some(Ok(b))) = (cells.next(), cells.next()) else { return Err(format!("no two numbers stand in {line}")) };
        let shown = fraction(a, b).map_or_else(|_| "-".to_owned(), |held| held.to_string());
        writeln!(out, "{a}\t{b}\t{shown}\t{}\t{}", power(a % 3_000_000, b % 1_000_000), square_root(a)).expect("writing to a String cannot fail");
    }
    Ok(out)
}

fn powers(count: usize, seed: u32) -> String {
    const EDGES: [i64; 14] = [0, 1, -1, 2, 99_999, 100_000, 100_001, 10_000, 10_001, 2_999_999_999, 3_000_000_000, i64::MAX, i64::MIN, -100_000];
    let mut dice = Dice::new(seed);
    let mut drawn = |widest: i64| {
        let wide = dice.roll() * 100_000 + dice.roll();
        let bits = dice.roll() % 63 + 1;
        let held = (wide * 100_000 + dice.roll()) >> (63 - bits).min(62);
        if dice.roll() < 25_000 { -(held % widest) } else { held % widest }
    };
    let mut out = String::new();
    for &base in &EDGES {
        writeln!(out, "root {base} {}", game_base::fixed5::square_root(base)).expect("writing to a String cannot fail");
        for &exponent in &EDGES {
            writeln!(out, "power {base} {exponent} {}", game_base::fixed5::power(base, exponent)).expect("writing to a String cannot fail");
        }
    }
    for _ in 0..count {
        let (base, exponent) = (drawn(i64::MAX), drawn(2_000_000));
        writeln!(out, "power {base} {exponent} {}", game_base::fixed5::power(base, exponent)).expect("writing to a String cannot fail");
        writeln!(out, "root {base} {}", game_base::fixed5::square_root(base)).expect("writing to a String cannot fail");
    }
    out
}
