use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use bake::{Done, Ended, Plan, Progress};
use dataset::Instance;
use serde_json::json;

const USAGE: &str = "battleplan-bake RECORDING --cache DIR [--content-cache DIR] [--join SEGMENT:PARENT]... [--branch ID] [--dataset NAME[?k=v&...]]... [--also NAME[?k=v&...]]... [--first NAME[?k=v&...]]... \
[--from HOUR] [--through HOUR] [--workers N] [--not-live] [--verify] [--verify-pictures SAMPLES] [--verify-only] [--compare OTHER-CACHE] [--seed N] [--list] [--identity]

--also adds an instance beside every registered default (or beside the --dataset ones); --not-live leaves out every dataset the app reads live from the recording; --first bakes an instance the plan holds over every chunk, as a run of its own, before the rest of the plan

exit status: 0 done; 1 failed, or a dataset failed and was withheld (the others baked); 3 some timelines were skipped; 4 interrupted; 5 a check (--verify, --compare or --verify-pictures) found a difference, or a unit it was asked to check is missing, short or damaged in either cache, which wins over 3";

fn raw<'a>(args: &'a [OsString], name: &str) -> Option<&'a OsString> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1))
}

pub(crate) fn path(args: &[OsString], name: &str) -> Option<PathBuf> {
    raw(args, name).map(PathBuf::from)
}

fn text(name: &str, value: &OsString) -> io::Result<String> {
    value.to_str().map(str::to_owned).ok_or_else(|| io::Error::other(format!("{name} takes text, and {} is not Unicode", value.to_string_lossy())))
}

pub(crate) fn value(args: &[OsString], name: &str) -> io::Result<Option<String>> {
    raw(args, name).map(|value| text(name, value)).transpose()
}

pub(crate) fn values(args: &[OsString], name: &str) -> io::Result<Vec<String>> {
    args.iter().enumerate().filter(|(_, a)| *a == name).filter_map(|(i, _)| args.get(i + 1)).map(|value| text(name, value)).collect()
}

fn parse<T: std::str::FromStr>(args: &[OsString], name: &str) -> io::Result<Option<T>> {
    value(args, name)?.map(|v| v.parse::<T>().map_err(|_| io::Error::other(format!("{name} takes a number")))).transpose()
}

fn once(instances: impl IntoIterator<Item = Instance>) -> Vec<Instance> {
    let mut out: Vec<Instance> = Vec::new();
    for instance in instances {
        if !out.contains(&instance) {
            out.push(instance);
        }
    }
    out
}

pub(crate) fn planned(named: &[Instance], also: &[Instance]) -> Vec<Instance> {
    planned_of(&crate::registered(), named, also)
}

fn planned_of(registered: &[dataset::Registration], named: &[Instance], also: &[Instance]) -> Vec<Instance> {
    let defaults = named.is_empty().then(|| registered.iter().map(|d| d.descriptor().instance(d.descriptor().defaults()))).into_iter().flatten();
    once(named.iter().chain(also).cloned().chain(defaults))
}

pub fn not_live(registered: Vec<dataset::Registration>) -> Vec<dataset::Registration> {
    registered.into_iter().filter(|registration| !catalogue::read_live(*registration)).collect()
}

pub(crate) fn runs(plan: &Plan, first: &[Instance]) -> Vec<Plan> {
    let ahead = once(first.iter().filter(|instance| plan.instances.contains(instance)).cloned());
    if ahead.is_empty() || ahead.len() == plan.instances.len() {
        return vec![plan.clone()];
    }
    vec![Plan { instances: ahead, ..plan.clone() }, plan.clone()]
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

pub fn run(args: impl IntoIterator<Item = OsString>) -> i32 {
    STOP.store(false, std::sync::atomic::Ordering::Relaxed);
    stop_on_interrupt();
    let args: Vec<OsString> = args.into_iter().collect();
    match execute(&args) {
        Ok(status) => status,
        Err(error) => {
            eprintln!("battleplan-bake: {error}");
            1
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

fn execute(args: &[OsString]) -> io::Result<i32> {
    if args.iter().any(|a| a == "--list") {
        for d in catalogue::datasets() {
            let tables: Vec<String> = d.inputs().iter().map(|i| format!("{:?}", i.table)).collect();
            println!("{}\tv{}\t{}\t{}", d.name(), d.descriptor().version, d.descriptor().title, tables.join(","));
        }
        return Ok(0);
    }
    let recording = args.first().filter(|a| !a.as_encoded_bytes().starts_with(b"--")).map(PathBuf::from).ok_or_else(|| io::Error::other(USAGE))?;
    if args.iter().any(|a| a == "--identity") {
        let (cpu, bytes) = (platform::meter::thread_cpu_ns(), std::fs::metadata(&recording)?.len());
        let identity = dataset::recording_identity(&recording)?;
        let spent = platform::meter::thread_cpu_ns() - cpu;
        println!("{{\"identity\":\"{}\",\"bytes\":{bytes},\"cpuMs\":{:.1}}}", identity.iter().map(|b| format!("{b:02x}")).collect::<String>(), spent as f64 / 1e6);
        return Ok(0);
    }
    let cache_dir = path(args, "--cache").ok_or_else(|| io::Error::other(USAGE))?;
    platform::refuse_overwriting(&recording, &cache_dir)?;
    let inputs = crate::cli_inputs(args, &recording, &cache_dir)?;
    let named = |flag: &str| values(args, flag)?.iter().map(|t| instance(t)).collect::<io::Result<Vec<Instance>>>();
    let ahead = named("--first")?;
    let registered = if args.iter().any(|a| a == "--not-live") { not_live(crate::registered()) } else { crate::registered() };
    let instances = planned_of(&registered, &named("--dataset")?, &named("--also")?);
    platform::meter::lower_priority();
    let opened_at = platform::meter::process_cpu_ns();
    let opened = crate::open_with(&recording, &inputs)?;
    let open_ns = platform::meter::process_cpu_ns() - opened_at;
    eprintln!("branch {} hours {}..{} ({} chunks), identities for {} tags", opened.branch, opened.span.first(), opened.span.last(), dataset::chunks(opened.span).len(), opened.facts.identities.len());
    let cache = timeline::Cache::new(&cache_dir, u64::MAX)?;
    let plan = Plan {
        instances,
        from: parse(args, "--from")?,
        through: parse(args, "--through")?,
        workers: parse(args, "--workers")?.unwrap_or(1),
        registered,
    };
    let mut withheld = false;
    let report = if args.iter().any(|a| a == "--verify-only") {
        None
    } else {
        let (baked_units, present_units) = (std::sync::atomic::AtomicUsize::new(0), std::sync::atomic::AtomicUsize::new(0));
        let mut finished = None;
        let written = bake::Written::default();
        for run in runs(&plan, &ahead) {
            let progress = |p: Progress| {
                let (name, first, last) = (&run.instances[p.instance], p.chunk.first(), p.chunk.last());
                if p.done == Done::Baked {
                    written.wrote(name.to_string(), p.chunk);
                }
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
            let ran = bake::bake_after(&opened, &cache, &run, &written, &progress, &STOP);
            let going = matches!(ran.ended, Ended::Complete | Ended::Skipped | Ended::Withheld(_));
            finished = Some(ran);
            if !going {
                break;
            }
        }
        let baked = finished.ok_or_else(|| io::Error::other("the plan made no run"))?;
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
            let v = bake::verify(&opened, &cache, &plan.registered, instance, checked, &STOP)?;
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
    if let Some(other) = path(args, "--compare") {
        let other = bake::other_cache_root(&other);
        for instance in &plan.instances {
            let v = bake::compare(&opened, &cache, &plan.registered, &other, instance, checked, &STOP)?;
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
    if let Some(samples) = parse::<u32>(args, "--verify-pictures")? {
        let p = crate::verify_pictures(&opened, &cache, samples, parse::<u64>(args, "--seed")?.unwrap_or(0x5eed), &STOP)?;
        if p.stopped {
            return Ok(interrupted_check());
        }
        differed |= p.first_difference.is_some();
        let not_covered: Vec<_> = p.not_covered.iter().map(|(view, why)| json!({ "view": view, "why": why })).collect();
        pictures = Some(json!({ "compared": p.compared, "equal": p.equal, "firstDifference": p.first_difference, "notCovered": not_covered }));
    }
    let hours = dataset::hours(opened.span);
    let total = report.as_ref().map(bake::Report::total).unwrap_or_default();
    let costs: Vec<_> = report.iter().flat_map(|r| &r.costs).map(|(name, c)| json!({
        "dataset": name, "hours": c.hours, "tableHours": c.table_hours, "readings": c.readings, "keyframes": c.keyframes, "payloadBytes": c.payload_bytes,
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
    use dataset::Instance;

    fn named(text: &str) -> Instance {
        super::instance(text).unwrap()
    }

    fn plan(instances: Vec<Instance>) -> bake::Plan {
        bake::Plan { instances, from: Some(40), through: None, workers: 2, registered: crate::registered() }
    }

    fn labels(instances: &[Instance]) -> Vec<String> {
        instances.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn the_shown_pages_instances_bake_first_as_a_run_of_their_own_then_the_whole_plan_beside_every_default() {
        let defaults: Vec<Instance> = catalogue::datasets().map(|d| d.descriptor().instance(d.descriptor().defaults())).collect();
        let (host, owner, factories) = (named("land.army?count=host"), named("land.army"), named("world.factories"));
        let first = [host.clone(), factories.clone(), host.clone()];
        let instances = super::planned(&[], &[host, owner.clone()]);
        assert!(defaults.iter().all(|d| instances.contains(d)), "every registered dataset is planned at its defaults, so the run is full and publishes: {:?}", labels(&instances));
        assert_eq!(instances.iter().filter(|i| **i == owner).count(), 1, "an instance named twice is planned once");
        assert_eq!(instances.len(), defaults.len() + 1, "the placed instance that is not a default is the only one added: {:?}", labels(&instances));
        let runs = super::runs(&plan(instances.clone()), &first);
        assert_eq!(runs.iter().map(|run| labels(&run.instances)).collect::<Vec<_>>(), [labels(&first[..2]), labels(&instances)], "the shown page bakes over every chunk before the rest, which then finds it present");
        assert!(runs.iter().all(|run| run.from == Some(40) && run.through.is_none() && run.workers == 2), "both runs keep the asked hour and the whole span");
        assert_eq!(super::runs(&plan(instances), &[]).len(), 1, "with nothing shown first, one run");

        let partial = super::planned(std::slice::from_ref(&factories), &[]);
        let runs = super::runs(&plan(partial), &first);
        assert_eq!(runs.iter().map(|run| labels(&run.instances)).collect::<Vec<_>>(), [labels(&[factories])], "an instance shown first is only ordered: a partial run of named datasets bakes exactly those, in one run");
    }

    #[test]
    fn a_check_that_found_a_difference_exits_with_its_own_status() {
        assert_eq!(super::status(0, false), 0);
        assert_eq!(super::status(2, false), super::SKIPPED);
        assert_eq!(super::status(0, true), super::DIFFERED);
        assert_eq!(super::status(2, true), super::DIFFERED);
    }

    #[test]
    fn cli_run_lists_datasets_and_rejects_missing_arguments() {
        assert_eq!(super::run([std::ffi::OsString::from("--list")]), 0);
        assert_eq!(super::run(std::iter::empty()), 1);
    }

    #[cfg(windows)]
    fn not_unicode(text: &str) -> std::ffi::OsString {
        use std::os::windows::ffi::OsStringExt;
        std::ffi::OsString::from_wide(&text.encode_utf16().chain([0xD834]).collect::<Vec<_>>())
    }

    #[cfg(unix)]
    fn not_unicode(text: &str) -> std::ffi::OsString {
        use std::os::unix::ffi::OsStringExt;
        std::ffi::OsString::from_vec(text.bytes().chain([0x80]).collect())
    }

    #[test]
    fn worker_paths_keep_every_unit_and_text_options_must_be_unicode() {
        use std::ffi::OsString;
        use std::path::PathBuf;
        let root = std::env::temp_dir().join(format!("battleplan-worker-paths-{}", std::process::id())).join(format!("{} 戦役 Ünïcødé", "with spaces ".repeat(20)));
        let recording = root.join(not_unicode("campaign ")).with_extension("battleplan");
        let cache = root.join(not_unicode("cache "));
        let content = root.join(not_unicode("content "));
        assert!(recording.as_os_str().len() > 260);
        let args: Vec<OsString> = [recording.as_os_str(), "--cache".as_ref(), cache.as_os_str(), "--content-cache".as_ref(), content.as_os_str(), "--branch".as_ref(), "7".as_ref(), "--join".as_ref(), "3:1".as_ref()].into_iter().map(OsString::from).collect();
        assert_eq!(super::path(&args, "--cache"), Some(cache.clone()), "a path keeps every unit, Unicode or not");
        let inputs = crate::cli_inputs(&args, &recording, &cache).expect("paths that are not Unicode are still paths");
        assert_eq!(inputs.content_cache, content);
        assert_eq!(inputs.branch, Some(7));
        assert_eq!(inputs.joins, std::collections::BTreeMap::from([(3, 1)]));
        let garbled: Vec<OsString> = vec!["--branch".into(), not_unicode("7")];
        let why = crate::cli_inputs(&garbled, &recording, &cache).err().expect("a text option that is not Unicode is refused");
        assert!(why.to_string().contains("--branch takes text"), "{why}");
        assert_eq!(PathBuf::from(&args[0]), recording);
    }
}
