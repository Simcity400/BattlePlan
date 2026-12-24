//! What the Rust engine costs: thread time of the work alone, memory it asks for, hours it fights.

use crate::asked::Opened;
use crate::heap;
use game_naval::outcome::Trial;
use naval_loadout::assemble::assemble;
use naval_setup::search::{Free, Goal, Request};
use naval_setup::setup::Setup;
use std::fmt::Write as _;
use std::hint::black_box;
use std::sync::atomic::AtomicBool;
use std::time::Instant;
use windows_sys::Win32::Foundation::FILETIME;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetCurrentThread, GetProcessTimes, GetThreadTimes};

const NOTHING: FILETIME = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };

fn milliseconds(held: [FILETIME; 2]) -> f64 {
    held.map(|time| ((u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)) as f64 / 10_000.0).iter().sum()
}

/// Kernel and user time of this thread, in milliseconds. The clock behind it may move in steps of 10 to 16.
pub fn of_thread() -> f64 {
    let (mut made, mut ended, mut kernel, mut user) = (NOTHING, NOTHING, NOTHING, NOTHING);
    // SAFETY: the handle is the calling thread's own, and the four places live on this stack until the call is over.
    unsafe { GetThreadTimes(GetCurrentThread(), &raw mut made, &raw mut ended, &raw mut kernel, &raw mut user) };
    milliseconds([kernel, user])
}

pub fn of_process() -> f64 {
    let (mut made, mut ended, mut kernel, mut user) = (NOTHING, NOTHING, NOTHING, NOTHING);
    // SAFETY: as above, for the calling process.
    unsafe { GetProcessTimes(GetCurrentProcess(), &raw mut made, &raw mut ended, &raw mut kernel, &raw mut user) };
    milliseconds([kernel, user])
}

/// Battles 0 to N of each setup, one after the other on this thread, R times over. A line for each time:
/// `fight NAME ROUND MS_PER_BATTLE WALL_MS_PER_BATTLE HOURS_PER_BATTLE HOURS_HUNTED ALLOCATIONS KIB ROLLS SHIPS`, all but the last two for one battle.
/// The first line of a setup is `made NAME MS_ASSEMBLE MS_TRIAL`: what comes once before all of its battles.
pub fn battles(opened: &Opened, setups: &[(String, Setup)], count: u32, rounds: usize) -> Result<String, String> {
    let lab = &opened.bench.lab;
    let mut out = String::new();
    for (name, setup) in setups {
        let from = of_thread();
        let mut assembled = None;
        for _ in 0..20 {
            assembled = Some(lab.scoped(|| assemble(&lab.content, setup)).map_err(|error| format!("{name}: {error}"))?);
        }
        let assembled = assembled.ok_or("nothing was assembled")?;
        let between = of_thread();
        for _ in 0..20 {
            black_box(Trial::new(&assembled.rules, &assembled.operation, &assembled.wings));
        }
        writeln!(out, "made {name} {:.3} {:.3}", (between - from) / 20.0, (of_thread() - between) / 20.0).expect("writing to a String cannot fail");
        let trial = Trial::new(&assembled.rules, &assembled.operation, &assembled.wings);
        black_box(trial.fight(0));
        let ships: usize = assembled.operation.plan.sides.iter().map(|side| side.ships.len()).sum();
        let each = f64::from(count.max(1));
        for round in 0..rounds {
            let (asked, began, from) = (heap::asked(), Instant::now(), of_thread());
            let (mut hours, mut hunted) = (0_i64, 0_i64);
            for seed in 0..count {
                let outcome = black_box(trial.fight(black_box(seed)));
                hours += i64::from(outcome.hours);
                hunted += outcome.contact.engagement.as_ref().map_or(0, |met| i64::from(met.hours));
            }
            let (thread, wall, now) = (of_thread() - from, began.elapsed().as_secs_f64() * 1_000.0, heap::asked());
            writeln!(out, "fight {name} {round} {:.4} {:.4} {:.1} {:.1} {:.0} {:.1} {ships}", thread / each, wall / each, hours as f64 / each, hunted as f64 / each, (now[0] - asked[0]) as f64 / each,
                (now[1] - asked[1]) as f64 / 1_024.0 / each).expect("writing to a String cannot fail");
            eprint!("{}", out.lines().last().map(|line| format!("{line}\n")).unwrap_or_default());
        }
    }
    Ok(out)
}

/// What the user waits for: `simulate` up to N battles on all threads, with every report between. `pool NAME ROUND WALL_MS PROCESS_MS BATTLES REPORTS`.
pub fn pool(opened: &Opened, setups: &[(String, Setup)], count: u32, rounds: usize) -> Result<String, String> {
    let mut out = String::new();
    for (name, setup) in setups {
        for round in 0..rounds {
            let (began, from) = (Instant::now(), of_process());
            let (mut fought, mut reports) = (0, 0);
            opened.bench.lab.simulate(setup, count, &AtomicBool::new(false), |report| (fought, reports) = (report.battles, reports + 1)).map_err(|error| format!("{name}: {error}"))?;
            writeln!(out, "pool {name} {round} {:.0} {:.0} {fought} {reports}", began.elapsed().as_secs_f64() * 1_000.0, of_process() - from).expect("writing to a String cannot fail");
        }
    }
    Ok(out)
}

/// A search with everything a user can leave open left open but research. `search NAME ROUND WALL_MS PROCESS_MS TRIED BATTLES`.
pub fn search(opened: &Opened, setups: &[(String, Setup)], fleets: u32, rounds: usize) -> Result<String, String> {
    let (lab, mut out) = (&opened.bench.lab, String::new());
    for (name, setup) in setups {
        let limits = lab.limits(setup, 0).map_err(|error| format!("{name}: {error}"))?;
        let request = Request { setup: setup.clone(), side: 0, goal: Goal::Trade, free: Free::default(), limits, enemies: Vec::new(), admirals: setup.sides[0].admirals.clone(), fleets };
        for round in 0..rounds {
            let (began, from) = (Instant::now(), of_process());
            let mut last = (0, 0);
            lab.search(&opened.bench.catalogue, &request, &AtomicBool::new(false), |progress| last = (progress.tried, progress.battles)).map_err(|error| format!("{name}: {error}"))?;
            writeln!(out, "search {name} {round} {:.0} {:.0} {} {}", began.elapsed().as_secs_f64() * 1_000.0, of_process() - from, last.0, last.1).expect("writing to a String cannot fail");
        }
    }
    Ok(out)
}
