use std::io;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use bake::{Done, Ended, Plan, Progress};
use dataset::Instance;
use serde_json::json;

#[global_allocator]
static ALLOCATOR: engine_heap::Heap = engine_heap::Heap;

const USAGE: &str = "battleplan-bake RECORDING --cache DIR [--content-cache DIR] [--join SEGMENT:PARENT]... [--branch ID] [--dataset NAME[?k=v&...]]... \
[--from HOUR] [--through HOUR] [--workers N] [--verify] [--verify-pictures SAMPLES] [--verify-only] [--compare OTHER-CACHE] [--seed N] [--list] [--identity]

exit status: 0 done; 1 failed, or a dataset failed and was withheld (the others baked); 3 some timelines were skipped; 4 interrupted; 5 a check (--verify, --compare or --verify-pictures) found a difference, or a unit it was asked to check is missing, short or damaged in either cache, which wins over 3";

fn value(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

fn values(args: &[String], name: &str) -> Vec<String> {
    args.iter().enumerate().filter(|(_, a)| *a == name).filter_map(|(i, _)| args.get(i + 1).cloned()).collect()
}

fn parse<T: std::str::FromStr>(args: &[String], name: &str) -> io::Result<Option<T>> {
    value(args, name).map(|v| v.parse::<T>().map_err(|_| io::Error::other(format!("{name} takes a number")))).transpose()
}

fn instance(text: &str) -> io::Result<Instance> {
    let (name, query) = text.split_once('?').unwrap_or((text, ""));
    let descriptor = catalogue::dataset(name).map(|d| d.descriptor()).ok_or_else(|| io::Error::other(format!("no dataset is named {name}")))?;
    let given: Vec<(&str, &str)> = query.split('&').filter(|p| !p.is_empty()).filter_map(|p| p.split_once('=')).collect();
    descriptor.params(given).map(|p| descriptor.instance(p)).map_err(|e| io::Error::other(e.to_string()))
}

const SKIPPED: i32 = 3;
const INTERRUPTED: i32 = 4;
const DIFFERED: i32 = 5;

fn status(skips: u64, differed: bool) -> i32 {
    if differed {
        DIFFERED
    } else if skips > 0 {
        SKIPPED
    } else {
        0
    }
}

static STOP: AtomicBool = AtomicBool::new(false);

#[cfg(windows)]
unsafe extern "system" fn console_control(kind: u32) -> i32 {
    use windows_sys::Win32::System::Console::{CTRL_BREAK_EVENT, CTRL_C_EVENT};
    if (kind == CTRL_C_EVENT || kind == CTRL_BREAK_EVENT) && !STOP.swap(true, std::sync::atomic::Ordering::Relaxed) { 1 } else { 0 }
}

#[cfg(unix)]
extern "C" fn interrupted(_: libc::c_int) {
    STOP.store(true, std::sync::atomic::Ordering::Relaxed);
}

fn stop_on_interrupt() {
    #[cfg(windows)]
    // SAFETY: the handler is a plain function that only touches an atomic and lives for the whole process.
    unsafe {
        windows_sys::Win32::System::Console::SetConsoleCtrlHandler(Some(console_control), 1);
    }
    #[cfg(unix)]
    // SAFETY: the handler only stores to an atomic, which is async-signal-safe, and lives for the whole process.
    unsafe {
        let handler: extern "C" fn(libc::c_int) = interrupted;
        libc::signal(libc::SIGINT, handler as libc::sighandler_t);
        libc::signal(libc::SIGTERM, handler as libc::sighandler_t);
    }
}

fn main() {
    stop_on_interrupt();
    match run() {
        Ok(0) => {}
        Ok(status) => std::process::exit(status),
        Err(error) => {
            eprintln!("battleplan-bake: {error}");
            std::process::exit(1);
        }
    }
}

fn skips(total: &bake::Cost) {
    for (count, what) in [
        (total.writer_busy, "were held by another writer and were not baked"),
        (total.in_use, "stayed in use or under eviction by another process, never settled and were not baked"),
        (total.readers_present, "must be rebuilt but are open in a reader; close the app's view of them and bake again"),
        (total.corrupt, "were found corrupt again after a rebuild in this run and were removed"),
        (total.unsettled, "lost a file to another process before they could be read whole, and were not counted baked"),
        (total.damaged, "were found damaged or unusable but are open in a reader, so they were kept and this variant was not published"),
    ] {
        if count > 0 {
            eprintln!("battleplan-bake: {count} timelines {what}");
        }
    }
}

fn interrupted_check() -> i32 {
    eprintln!("battleplan-bake: interrupted during verification; nothing was concluded");
    INTERRUPTED
}

fn run() -> io::Result<i32> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--list") {
        for d in catalogue::datasets() {
            let tables: Vec<String> = d.inputs().iter().map(|i| format!("{:?}", i.table)).collect();
            println!("{}\tv{}\t{}\t{}", d.name(), d.descriptor().version, d.descriptor().title, tables.join(","));
        }
        return Ok(0);
    }
    let recording = args.first().filter(|a| !a.starts_with("--")).map(PathBuf::from).ok_or_else(|| io::Error::other(USAGE))?;
    if args.iter().any(|a| a == "--identity") {
        let (cpu, bytes) = (platform::meter::thread_cpu_ns(), std::fs::metadata(&recording)?.len());
        let identity = dataset::recording_identity(&recording)?;
        let spent = platform::meter::thread_cpu_ns() - cpu;
        println!("{{\"identity\":\"{}\",\"bytes\":{bytes},\"cpuMs\":{:.1}}}", identity.iter().map(|b| format!("{b:02x}")).collect::<String>(), spent as f64 / 1e6);
        return Ok(0);
    }
    let cache_dir = value(&args, "--cache").map(PathBuf::from).ok_or_else(|| io::Error::other(USAGE))?;
    platform::refuse_overwriting(&recording, &cache_dir)?;
    let inputs = bake::cli_inputs(&args, &recording, &cache_dir)?;
    let mut instances: Vec<Instance> = values(&args, "--dataset").iter().map(|t| instance(t)).collect::<io::Result<_>>()?;
    if instances.is_empty() {
        instances = catalogue::datasets().map(|d| d.descriptor().instance(d.descriptor().defaults())).collect();
    }
    platform::meter::lower_priority();
    let opened_at = platform::meter::process_cpu_ns();
    let opened = bake::open_with(&recording, &inputs)?;
    let open_ns = platform::meter::process_cpu_ns() - opened_at;
    eprintln!("branch {} hours {}..{} ({} chunks), identities for {} tags", opened.branch, opened.span.first(), opened.span.last(), dataset::chunks(opened.span).len(), opened.facts.identities.len());
    let cache = timeline::Cache::new(&cache_dir, u64::MAX)?;
    let plan = Plan {
        instances,
        from: parse(&args, "--from")?,
        through: parse(&args, "--through")?,
        workers: parse(&args, "--workers")?.unwrap_or(1),
        registered: catalogue::datasets().collect(),
    };
    let mut withheld = false;
    let report = if args.iter().any(|a| a == "--verify-only") {
        None
    } else {
        let (baked_units, present_units) = (std::sync::atomic::AtomicUsize::new(0), std::sync::atomic::AtomicUsize::new(0));
        let progress = |p: Progress| {
            let (name, first, last) = (&plan.instances[p.instance], p.chunk.first(), p.chunk.last());
            match p.done {
                Done::Baked => eprintln!("{name} {first}..{last} through {:?}", p.through),
                Done::Skipped(skip) => eprintln!("{name} {first}..{last} skipped: {}", skip.described()),
                Done::Present => eprintln!("{name} {first}..{last} present"),
                Done::Stopped => eprintln!("{name} {first}..{last} stopped through {:?}", p.through),
            }
            match p.done {
                Done::Baked => baked_units.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
                Done::Present => present_units.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
                Done::Skipped(_) | Done::Stopped => 0,
            };
        };
        let baked = bake::bake(&opened, &cache, &plan, &progress, &STOP);
        eprintln!("battleplan-bake: {} units baked, {} already present", baked_units.into_inner(), present_units.into_inner());
        skips(&baked.report.total());
        match baked.ended {
            Ended::Complete | Ended::Skipped => Some(baked.report),
            Ended::Withheld(failed) => {
                for (dataset, why) in &failed {
                    eprintln!("battleplan-bake: {dataset} failed and was withheld; the other datasets baked: {why}");
                }
                withheld = true;
                Some(baked.report)
            }
            Ended::Failed(error) => return Err(error),
            Ended::Interrupted => {
                eprintln!("battleplan-bake: interrupted; what was baked is kept and the next run resumes from it");
                return Ok(INTERRUPTED);
            }
        }
    };
    let checked = bake::requested(opened.span, plan.through).ok_or_else(|| io::Error::other("--through asks for no chunk of this branch"))?;
    let mut differed = false;
    let mut verified = Vec::new();
    if args.iter().any(|a| a == "--verify") {
        for instance in &plan.instances {
            let v = bake::verify(&opened, &cache, instance, checked, &STOP)?;
            if v.stopped {
                return Ok(interrupted_check());
            }
            if !v.passed() {
                eprintln!("battleplan-bake: --verify: {instance}: {}", v.failures());
                differed = true;
            }
            verified.push(json!({ "dataset": instance.to_string(), "compared": v.compared, "equal": v.equal, "notExact": v.not_exact, "damaged": v.damaged, "firstDifference": v.first_difference }));
        }
    }
    let mut compared = Vec::new();
    if let Some(other) = value(&args, "--compare") {
        let other = bake::other_cache_root(&PathBuf::from(other));
        for instance in &plan.instances {
            let v = bake::compare(&opened, &cache, &other, instance, checked, &STOP)?;
            if v.stopped {
                return Ok(interrupted_check());
            }
            if !v.passed() {
                eprintln!("battleplan-bake: --compare: {instance}: {}", v.failures());
                differed = true;
            }
            compared.push(json!({ "dataset": instance.to_string(), "compared": v.compared, "equal": v.equal, "missing": v.not_exact, "damaged": v.damaged, "firstDifference": v.first_difference }));
        }
    }
    let mut pictures = None;
    if let Some(samples) = parse::<u32>(&args, "--verify-pictures")? {
        let p = bake::verify_pictures(&opened, &cache, samples, parse::<u64>(&args, "--seed")?.unwrap_or(0x5eed), &STOP)?;
        if p.stopped {
            return Ok(interrupted_check());
        }
        differed |= p.first_difference.is_some();
        pictures = Some(json!({ "compared": p.compared, "equal": p.equal, "firstDifference": p.first_difference }));
    }
    let hours = dataset::hours(opened.span);
    let total = report.as_ref().map(bake::Report::total).unwrap_or_default();
    let costs: Vec<_> = report.iter().flat_map(|r| &r.costs).map(|(name, c)| json!({
        "dataset": name, "hours": c.hours, "readings": c.readings, "keyframes": c.keyframes, "payloadBytes": c.payload_bytes,
        "writerBusy": c.writer_busy, "inUse": c.in_use, "readersPresent": c.readers_present, "corrupt": c.corrupt, "unsettled": c.unsettled, "rebuilt": c.rebuilt, "damaged": c.damaged,
        "readMs": c.read_ns as f64 / 1e6, "foldMs": c.fold_ns as f64 / 1e6, "storeMs": c.store_ns as f64 / 1e6, "verifyMs": c.verify_ns as f64 / 1e6,
    })).collect();
    let out = json!({
        "recording": recording.display().to_string(),
        "branch": opened.branch,
        "firstHour": opened.span.first(),
        "lastHour": opened.span.last(),
        "hours": hours,
        "openCpuMs": open_ns as f64 / 1e6,
        "processCpuMs": report.as_ref().map(|r| r.process_cpu_ns as f64 / 1e6),
        "peakPrivateMiB": report.as_ref().map(|r| r.peak_private as f64 / 1_048_576.0),
        "fileBytes": report.as_ref().map(|r| &r.file_bytes),
        "costs": costs,
        "verified": verified,
        "pictures": pictures,
        "comparedWith": compared,
        "writerBusy": total.writer_busy,
        "inUse": total.in_use,
        "readersPresent": total.readers_present,
        "corrupt": total.corrupt,
    });
    println!("{}", serde_json::to_string_pretty(&out).map_err(io::Error::other)?);
    Ok(if withheld && !differed { 1 } else { status(total.skips(), differed) })
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_check_that_found_a_difference_exits_with_its_own_status() {
        assert_eq!(super::status(0, false), 0);
        assert_eq!(super::status(2, false), super::SKIPPED);
        assert_eq!(super::status(0, true), super::DIFFERED);
        assert_eq!(super::status(2, true), super::DIFFERED);
    }
}
