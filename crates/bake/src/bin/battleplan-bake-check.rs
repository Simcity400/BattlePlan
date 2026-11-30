use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use bake::{Content, Ended, Plan};
use dashboard_base::datasets::{Context, Evaluate, open};
use dataset::{Instance, State};
use serde_json::{Value, json};
use widget_core::model::{Cell, RowKey, Table};
use widget_core::TextValue;

#[global_allocator]
static ALLOCATOR: engine_heap::Heap = engine_heap::Heap;

const USAGE: &str = "battleplan-bake-check RECORDING --cache DIR [--game DIR --user DIR --content-cache DIR] (exact [--samples N] [--seed N] | interrupt --reference OTHER-CACHE [--workers N] [--seed N])";

fn value(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

fn number<T: std::str::FromStr>(args: &[String], name: &str, default: T) -> io::Result<T> {
    value(args, name).map_or(Ok(default), |v| v.parse().map_err(|_| io::Error::other(format!("{name} takes a number"))))
}

fn main() {
    if let Err(error) = run() {
        eprintln!("battleplan-bake-check: {error}");
        std::process::exit(1);
    }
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
                && cursor.seek(hour).is_ok()
                && let Some(baked) = cursor.state()
            {
                store_compared += 1;
                store_equal += u32::from(**baked == **new);
            }
        }
        out.push(json!({ "dataset": instance.to_string(), "hours": fresh.len(), "equalHours": equal, "storeCompared": store_compared, "storeEqual": store_equal, "exceptions": exceptions }));
    }
    Ok(json!({ "samples": samples, "seed": seed, "datasets": out }))
}

fn interrupt(opened: &bake::Opened, cache: &timeline::Cache, args: &[String]) -> io::Result<Value> {
    let reference = bake::other_cache_root(&PathBuf::from(value(args, "--reference").ok_or_else(|| io::Error::other(USAGE))?));
    let instances: Vec<Instance> = dataset::all().map(|d| d.instance(d.defaults())).collect();
    let plan = Plan { instances: instances.clone(), from: None, through: None, workers: number(args, "--workers", 1usize)?, coarse: true, fine: true };
    let mut state = number(args, "--seed", 0x5eed_u64)? | 1;
    let mut interruptions = Vec::new();
    loop {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let after = Duration::from_millis(20 + state % 900);
        let stop = AtomicBool::new(false);
        let stop = &stop;
        let (done, waited) = std::sync::mpsc::channel::<()>();
        let baked = std::thread::scope(|scope| {
            scope.spawn(move || {
                if waited.recv_timeout(after) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                    stop.store(true, Ordering::Relaxed);
                }
            });
            let baked = bake::bake(opened, cache, &plan, &|_| {}, stop);
            let _ = done.send(());
            baked
        });
        match baked.ended {
            Ended::Complete => break,
            Ended::Interrupted => interruptions.push(after.as_millis()),
            Ended::Failed(error) => return Err(error),
        }
    }
    let never = AtomicBool::new(false);
    let mut compared = Vec::new();
    for instance in &instances {
        let v = bake::compare(opened, cache, &reference, instance, &never)?;
        compared.push(json!({ "dataset": instance.to_string(), "compared": v.compared, "equal": v.equal, "missing": v.not_exact, "firstDifference": v.first_difference }));
    }
    Ok(json!({ "interruptedAfterMs": interruptions, "comparedWith": compared }))
}

fn run() -> io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let recording = args.first().filter(|a| !a.starts_with("--")).map(PathBuf::from).ok_or_else(|| io::Error::other(USAGE))?;
    let cache_dir = value(&args, "--cache").map(PathBuf::from).ok_or_else(|| io::Error::other(USAGE))?;
    platform::refuse_overwriting(&recording, &cache_dir)?;
    let content = match (value(&args, "--game"), value(&args, "--user"), value(&args, "--content-cache")) {
        (Some(game), Some(user), Some(cache)) => Some(Content { game: game.into(), user: user.into(), cache: cache.into() }),
        (None, None, None) => None,
        _ => return Err(io::Error::other("--game, --user and --content-cache go together")),
    };
    let opened = bake::open(&recording, content.as_ref(), None)?;
    let cache = timeline::Cache::new(&cache_dir, u64::MAX)?;
    let out = if args.iter().any(|a| a == "exact") {
        exact(&opened, &cache, &args)?
    } else if args.iter().any(|a| a == "interrupt") {
        interrupt(&opened, &cache, &args)?
    } else {
        return Err(io::Error::other(USAGE));
    };
    println!("{}", serde_json::to_string_pretty(&out).map_err(io::Error::other)?);
    Ok(())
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
    fn only_the_columns_the_old_adapter_does_not_produce_are_skipped() {
        let tag = Cell::Text(TextValue::Known(Text::new("AAA").unwrap()));
        assert_eq!(super::differences(0, &state("AAA", 5, Cell::Empty), &state("AAA#7", 5, tag.clone())), Vec::<serde_json::Value>::new(), "a sole holder's tag the old rows hold empty is not a difference");
        assert_eq!(super::differences(0, &state("AAA", 5, Cell::Empty), &state("AAA#7", 6, tag.clone())).len(), 1, "a column both sides fill is still compared");
        let mut old = state("AAA", 5, Cell::Empty);
        old.table.set(0, 0, Cell::Empty);
        assert_eq!(super::differences(0, &old, &state("AAA#7", 5, tag)).len(), 1, "a declared column every old row leaves empty is still compared");
    }
}
