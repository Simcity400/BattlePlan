use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use bake::{Ended, Plan};
use dashboard_base::datasets::{Context, Evaluate, open};
use dataset::{Instance, State};
use serde_json::{Value, json};
use widget_core::model::{Cell, RowKey, Table};
use widget_core::TextValue;

#[global_allocator]
static ALLOCATOR: engine_heap::Heap = engine_heap::Heap;

const USAGE: &str = "battleplan-bake-check RECORDING --cache DIR [--content-cache DIR] [--join SEGMENT:PARENT]... [--branch ID] (exact [--samples N] [--seed N] | interrupt --reference OTHER-CACHE [--workers N] [--seed N])";

fn value(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

fn number<T: std::str::FromStr>(args: &[String], name: &str, default: T) -> io::Result<T> {
    value(args, name).map_or(Ok(default), |v| v.parse().map_err(|_| io::Error::other(format!("{name} takes a number"))))
}

const DIFFERED: i32 = 5;

fn main() {
    match run() {
        Ok(found) if found.is_empty() => {}
        Ok(found) => {
            for failure in found {
                eprintln!("battleplan-bake-check: {failure}");
            }
            std::process::exit(DIFFERED);
        }
        Err(error) => {
            eprintln!("battleplan-bake-check: {error}");
            std::process::exit(1);
        }
    }
}

fn failures(out: &Value) -> Vec<String> {
    let mut found = Vec::new();
    for held in out["datasets"].as_array().into_iter().flatten() {
        let (name, hours) = (held["dataset"].as_str().unwrap_or("a dataset"), held["hours"].as_u64().unwrap_or(0));
        let (compared, equal) = (held["storeCompared"].as_u64().unwrap_or(0), held["storeEqual"].as_u64().unwrap_or(0));
        let exceptions = held["exceptions"].as_array().map_or(0, Vec::len);
        if hours == 0 {
            found.push(format!("{name}: no hour was sampled"));
        }
        if exceptions > 0 {
            found.push(format!("{name}: {exceptions} values differ from the old product"));
        }
        if compared < hours {
            found.push(format!("{name}: {} sampled hours are missing, short or unreadable in the store", hours - compared));
        }
        if equal < compared {
            found.push(format!("{name}: {} stored hours differ from a fresh fold", compared - equal));
        }
        let short: Vec<&str> = held["shortChunks"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        if !short.is_empty() {
            found.push(format!("{name}: the stored units of chunks {} are short or missing", short.join(", ")));
        }
    }
    for held in out["comparedWith"].as_array().into_iter().flatten() {
        if held["passed"].as_bool() != Some(true) {
            found.push(format!("{}: against the reference: {}", held["dataset"].as_str().unwrap_or("a dataset"), held["failures"].as_str().unwrap_or("not compared")));
        }
    }
    found
}

fn tag_of(table: &Table, row: usize) -> Option<&str> {
    match table.column("tag").map(|c| table.cell(row, c)) {
        Some(Cell::Text(TextValue::Known(t))) => Some(t.as_str()),
        _ => None,
    }
}

fn matched(new: &Table, old: &RowKey) -> Option<usize> {
    new.position(old).or_else(|| (0..new.len()).find(|&row| tag_of(new, row) == Some(old.as_str())))
}

fn shown(cell: Option<&Cell>) -> String {
    cell.map_or_else(|| "absent".to_owned(), |c| format!("{c:?}"))
}

const UNDECLARED: [&str; 2] = [dataset::TAG.key, dataset::COMPOSITION.key];

fn differences(hour: i32, old: &State, new: &State) -> Vec<Value> {
    let mut out = Vec::new();
    if old.missing != new.missing {
        out.push(json!({ "hour": hour, "row": null, "column": "missing", "old": old.missing.as_deref(), "new": new.missing.as_deref() }));
    }
    let declared: Vec<bool> = old.table.columns().iter().map(|column| !UNDECLARED.contains(&&*column.key)).collect();
    let mut seen = vec![false; new.table.len()];
    for row in old.table.rows() {
        let Some(at) = matched(&new.table, &row.key) else {
            out.push(json!({ "hour": hour, "row": row.key.as_str(), "column": null, "old": "a row", "new": "no row for this key or tag" }));
            continue;
        };
        seen[at] = true;
        for ((column, cell), _) in old.table.columns().iter().zip(&row.cells).zip(&declared).filter(|(_, declared)| **declared) {
            let theirs = new.table.column(&column.key).map(|c| new.table.cell(at, c));
            if theirs != Some(cell) {
                out.push(json!({ "hour": hour, "row": row.key.as_str(), "column": &*column.key, "old": shown(Some(cell)), "new": shown(theirs) }));
            }
        }
    }
    for (_, row) in new.table.rows().iter().enumerate().filter(|(at, _)| !seen[*at]) {
        out.push(json!({ "hour": hour, "row": row.key.as_str(), "column": null, "old": "no row", "new": "a row" }));
    }
    for column in old.table.columns().iter().filter(|c| new.table.column(&c.key).is_none()) {
        out.push(json!({ "hour": hour, "row": null, "column": &*column.key, "old": "a column", "new": "no column" }));
    }
    out
}

fn oracle(context: &Context, instance: &Instance) -> io::Result<Box<dyn Evaluate>> {
    let made = match instance.name() {
        "world.factories" => open::<dashboard_world::products::scalars::FactoriesByCountry>(context, &instance.params),
        "land.army" => open::<dashboard_land::products::army::ArmyByCountry>(context, &instance.params),
        other => Err(format!("no old product answers {other}")),
    };
    made.map_err(io::Error::other)
}

fn exact(opened: &bake::Opened, cache: &timeline::Cache, args: &[String]) -> io::Result<Value> {
    let samples = number(args, "--samples", 200u32)?;
    let seed = number(args, "--seed", 0x5eed_u64)?;
    let context = Context { source: Arc::clone(&opened.source), load: opened.load(), branch: opened.branch, identities: Arc::clone(&opened.facts.identities) };
    let army = &dataset::catalogue::ARMY;
    let instances = [
        dataset::catalogue::FACTORIES.instance(dataset::catalogue::FACTORIES.defaults()),
        army.instance(army.defaults()),
        army.instance(army.params([("count", "host")]).map_err(|e| io::Error::other(e.to_string()))?),
    ];
    let hours = bake::sample_hours(opened.span.first(), opened.span.last(), samples, seed);
    let mut out = Vec::new();
    for instance in &instances {
        let evaluator = opened.source.in_scope(|| oracle(&context, instance))?;
        let fresh = bake::fresh(opened, instance, &hours)?;
        let (mut equal, mut store_equal, mut store_compared) = (0u32, 0u32, 0u32);
        let mut exceptions = Vec::new();
        let chunks = dataset::chunks(opened.span);
        for (&hour, new) in &fresh {
            let old = opened.source.in_scope(|| evaluator.cold(hour));
            let found = differences(hour, &old, new);
            equal += u32::from(found.is_empty());
            exceptions.extend(found);
            if let Some(at) = dataset::chunk_of(&chunks, hour)
                && let Ok(Some(mut cursor)) = cache.open(&dataset::cache_key(&opened.recording, instance, chunks[at]), chunks[at], dataset::StateCodec)
                && cursor.seek(hour).is_ok_and(|position| position.quality == timeline::Quality::Exact)
                && let Some(baked) = cursor.state()
            {
                store_compared += 1;
                store_equal += u32::from(**baked == **new);
            }
        }
        let registration = catalogue::dataset(instance.name()).ok_or_else(|| io::Error::other(format!("{instance} is not a catalogued dataset")))?;
        let mut sampled: Vec<timeline::Span> = fresh.keys().filter_map(|&hour| dataset::chunk_of(&chunks, hour).map(|at| chunks[at])).collect();
        sampled.dedup();
        let short: Vec<String> = sampled.iter().filter(|chunk| bake::frontier(cache, &opened.recording, registration, instance, **chunk) != Some(chunk.last())).map(|chunk| format!("{}..{}", chunk.first(), chunk.last())).collect();
        out.push(json!({ "dataset": instance.to_string(), "hours": fresh.len(), "equalHours": equal, "storeCompared": store_compared, "storeEqual": store_equal, "exceptions": exceptions, "shortChunks": short }));
    }
    Ok(json!({ "samples": samples, "seed": seed, "datasets": out }))
}

const INTERRUPTIONS: usize = 8;

fn named(ended: Ended) -> String {
    match ended {
        Ended::Complete => "the bake completed".to_owned(),
        Ended::Skipped => "the bake skipped a unit".to_owned(),
        Ended::Withheld(failed) => failed.iter().map(|(dataset, why)| format!("{dataset} failed and was withheld: {why}")).collect::<Vec<_>>().join("; "),
        Ended::Interrupted => "the bake was interrupted".to_owned(),
        Ended::Failed(error) => error.to_string(),
    }
}

fn attempts(seed: u64, mut bake: impl FnMut(Option<Duration>) -> Ended) -> Result<Vec<u128>, String> {
    let mut state = seed | 1;
    let mut interrupted = Vec::new();
    for _ in 0..INTERRUPTIONS {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let after = Duration::from_millis(20 + state % 900);
        match bake(Some(after)) {
            Ended::Interrupted => interrupted.push(after.as_millis()),
            Ended::Complete => break,
            ended => return Err(named(ended)),
        }
    }
    match bake(None) {
        Ended::Complete => Ok(interrupted),
        ended => Err(format!("the uninterrupted attempt did not complete: {}", named(ended))),
    }
}

fn interrupt(opened: &bake::Opened, cache: &timeline::Cache, args: &[String]) -> io::Result<Value> {
    let reference = bake::other_cache_root(&PathBuf::from(value(args, "--reference").ok_or_else(|| io::Error::other(USAGE))?));
    let instances: Vec<Instance> = catalogue::datasets().map(|d| d.descriptor().instance(d.descriptor().defaults())).collect();
    let plan = Plan { instances: instances.clone(), from: None, through: None, workers: number(args, "--workers", 1usize)?, registered: catalogue::datasets().collect() };
    let interruptions = attempts(number(args, "--seed", 0x5eed_u64)?, |budget| {
        let stop = AtomicBool::new(false);
        let stop = &stop;
        let (done, waited) = std::sync::mpsc::channel::<()>();
        std::thread::scope(|scope| {
            if let Some(after) = budget {
                scope.spawn(move || {
                    if waited.recv_timeout(after) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                        stop.store(true, Ordering::Relaxed);
                    }
                });
            }
            let baked = bake::bake(opened, cache, &plan, &|_| {}, stop);
            let _ = done.send(());
            baked.ended
        })
    })
    .map_err(io::Error::other)?;
    let never = AtomicBool::new(false);
    let mut compared = Vec::new();
    for instance in &instances {
        let v = bake::compare(opened, cache, &reference, instance, opened.span, &never)?;
        compared.push(json!({ "dataset": instance.to_string(), "compared": v.compared, "equal": v.equal, "missing": v.not_exact, "damaged": v.damaged, "firstDifference": v.first_difference, "passed": v.passed(), "failures": v.failures() }));
    }
    Ok(json!({ "interruptedAfterMs": interruptions, "comparedWith": compared }))
}

fn run() -> io::Result<Vec<String>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let recording = args.first().filter(|a| !a.starts_with("--")).map(PathBuf::from).ok_or_else(|| io::Error::other(USAGE))?;
    let cache_dir = value(&args, "--cache").map(PathBuf::from).ok_or_else(|| io::Error::other(USAGE))?;
    platform::refuse_overwriting(&recording, &cache_dir)?;
    let inputs = bake::cli_inputs(&args, &recording, &cache_dir)?;
    let opened = bake::open_with(&recording, &inputs)?;
    let cache = timeline::Cache::new(&cache_dir, u64::MAX)?;
    let out = if args.iter().any(|a| a == "exact") {
        exact(&opened, &cache, &args)?
    } else if args.iter().any(|a| a == "interrupt") {
        interrupt(&opened, &cache, &args)?
    } else {
        return Err(io::Error::other(USAGE));
    };
    println!("{}", serde_json::to_string_pretty(&out).map_err(io::Error::other)?);
    Ok(failures(&out))
}

#[cfg(test)]
mod tests {
    use dataset::State;
    use widget_core::model::{Cell, Column, RowKey, Table};
    use widget_core::{Fixed, Text, TextValue, Value};

    fn state(key: &str, battalions: i64, tag: Cell) -> State {
        let mut table = Table::new(vec![Column::new("battalions", "Battalions"), Column::new("tag", "tag")]);
        table.push(RowKey::from(key), vec![Cell::Value(Value::known(Fixed::from(battalions))), tag]).unwrap();
        State::new(table)
    }

    #[test]
    fn check_exits_nonzero_for_an_oracle_difference_a_short_store_or_a_changed_reference() {
        let exact = |exceptions: usize, compared: u32, equal: u32| serde_json::json!({ "datasets": [{ "dataset": "world.factories", "hours": 4, "storeCompared": compared, "storeEqual": equal, "exceptions": vec![serde_json::json!({}); exceptions] }] });
        assert_eq!(super::failures(&exact(0, 4, 4)), Vec::<String>::new(), "every sampled hour stored exactly and equal to the old product");
        for (case, out) in [("an oracle difference", exact(1, 4, 4)), ("a short store", exact(0, 3, 3)), ("a changed stored value", exact(0, 4, 3))] {
            assert!(!super::failures(&out).is_empty(), "{case} passed the check");
        }
        let changed = serde_json::json!({ "comparedWith": [{ "dataset": "world.factories", "passed": false, "failures": "the first difference is at hour 9" }] });
        assert!(super::failures(&changed).iter().any(|f| f.contains("hour 9")), "a changed reference passed the check");
    }

    #[test]
    fn exact_rejects_a_short_sampled_unit_even_when_the_sample_is_exact() {
        let out = serde_json::json!({ "datasets": [{ "dataset": "world.factories", "hours": 4, "storeCompared": 4, "storeEqual": 4, "exceptions": [], "shortChunks": ["4300..4339"] }] });
        assert!(super::failures(&out).iter().any(|f| f.contains("4300..4339")), "a sampled unit whose store is short passed the check: {:?}", super::failures(&out));
    }

    #[test]
    fn interrupt_check_finishes_when_refolding_the_prefix_exceeds_every_injected_budget() {
        let mut asked = Vec::new();
        let interrupted = super::attempts(0x5eed, |budget| {
            asked.push(budget);
            if budget.is_some() { bake::Ended::Interrupted } else { bake::Ended::Complete }
        })
        .unwrap();
        assert_eq!(interrupted.len(), super::INTERRUPTIONS, "the injected interruptions are bounded");
        assert_eq!(asked.last(), Some(&None), "the check ends with one uninterrupted attempt");
        let skipped = super::attempts(7, |budget| if budget.is_some() { bake::Ended::Interrupted } else { bake::Ended::Skipped });
        assert!(skipped.is_err_and(|why| why.contains("skipped")), "an uninterrupted attempt that skipped a unit is not a completed check");
    }

    #[test]
    fn only_the_columns_the_old_adapter_does_not_produce_are_skipped() {
        let tag = Cell::Text(TextValue::Known(Text::new("AAA").unwrap()));
        assert_eq!(super::differences(0, &state("AAA", 5, Cell::Empty), &state("AAA#7", 5, tag.clone())), Vec::<serde_json::Value>::new(), "a sole holder's tag the old rows hold empty is not a difference");
        assert_eq!(super::differences(0, &state("AAA", 5, Cell::Empty), &state("AAA#7", 6, tag.clone())).len(), 1, "a column both sides fill is still compared");
        let mut old = state("AAA", 5, Cell::Empty);
        old.table.set(0, 0, Cell::Empty);
        assert_eq!(super::differences(0, &old, &state("AAA#7", 5, tag)).len(), 1, "a declared column every old row leaves empty is still compared");
    }
}
