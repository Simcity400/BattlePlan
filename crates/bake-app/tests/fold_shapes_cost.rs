use std::path::PathBuf;

use bake::shapes_cost::{Spent, last_state, measure};
use dataset::Seed;

const HOURS_PER_YEAR: f64 = 8766.0;

fn recording() -> Option<PathBuf> {
    std::env::var_os("BATTLEPLAN_P5B_RECORDING").map(PathBuf::from)
}

#[test]
#[ignore = "reads a real recording named by BATTLEPLAN_P5B_RECORDING and prints what each carried fold's recorded form costs"]
fn the_recorded_forms_of_the_carried_folds_cost_this_much_on_a_real_recording() {
    let Some(path) = recording() else { return };
    let slice: i32 = std::env::var("BATTLEPLAN_P5B_SLICE").ok().and_then(|s| s.parse().ok()).unwrap_or(720);
    let only: Option<String> = std::env::var("BATTLEPLAN_P5B_ONLY").ok();
    let opened = bake_app::open(&path, None, None).expect("the recording opens");
    let size = std::fs::metadata(&path).expect("the recording is a file").len();
    let stretches = opened.recording.segments.clone();
    let recorded: i64 = stretches.iter().map(|&(_, a, b)| i64::from(b - a + 1)).sum();
    let years = recorded as f64 / HOURS_PER_YEAR;
    let countries = opened.facts.tenures.holders().max(1);
    println!("P5B recording {} bytes, span {}..{}, {recorded} recorded hours ({years:.2} years), {} stretches, about {countries} countries, slice {slice} h", size, opened.span.first(), opened.span.last(), stretches.len());
    if let Some(clock) = bake_app::registered().into_iter().find(|r| r.name() == "players.clock") {
        let descriptor = clock.descriptor();
        let state = opened.in_scope(|| last_state(opened.replay.recording(), &stretches, opened.span, &opened.facts, clock, &descriptor.instance(descriptor.defaults())));
        println!("P5B players.clock at the last hour: columns {:?}; rows {:?}", state.table.columns().iter().map(|c| c.key.to_string()).collect::<Vec<_>>(), state.table.rows().iter().map(|r| (r.key.as_str().to_owned(), r.cells.clone())).collect::<Vec<_>>());
    }
    let mut all: Vec<Spent> = Vec::new();
    for registration in bake_app::registered().into_iter().filter(|r| r.seed() != Seed::HourBefore) {
        if only.as_deref().is_some_and(|only| !registration.name().contains(only)) {
            continue;
        }
        let descriptor = registration.descriptor();
        let instance = descriptor.instance(descriptor.defaults());
        let spent = opened.in_scope(|| measure(opened.replay.recording(), &stretches, opened.span, &opened.facts, registration, &instance, slice));
        println!(
            "P5B {:<34} {:<6} raw {:>11} B  zstd {:>10} B  {:>10.0} B/yr  fold {:>8.1} us/h  form {:>7.1} us/h  points {:>9} (max {:>6}/h, {:>5} changed h)  rows max {:>7} cells max {:>8}",
            spent.name,
            spent.form,
            spent.raw,
            spent.compressed,
            spent.compressed as f64 / years,
            spent.fold_ns as f64 / 1000.0 / spent.hours.max(1) as f64,
            spent.form_ns as f64 / 1000.0 / spent.hours.max(1) as f64,
            spent.points,
            spent.max_points_hour,
            spent.changed_hours,
            spent.rows_max,
            spent.cells_max,
        );
        all.push(spent);
    }
    let bytes: u64 = all.iter().map(|s| s.compressed).sum();
    let fold: u64 = all.iter().map(|s| s.fold_ns).sum();
    let form: u64 = all.iter().map(|s| s.form_ns).sum();
    let hours = recorded.max(1) as f64;
    all.sort_by(|a, b| b.compressed.cmp(&a.compressed));
    println!("P5B ten largest: {}", all.iter().take(10).map(|s| format!("{} {:.0} B/yr", s.name, s.compressed as f64 / years)).collect::<Vec<_>>().join("; "));
    println!(
        "P5B total {} forms: {bytes} B compressed ({:.0} B/yr, {:.2}% of the recording); fold {:.1} us and form {:.1} us per game hour, single thread",
        all.len(),
        bytes as f64 / years,
        bytes as f64 * 100.0 / size as f64,
        fold as f64 / 1000.0 / hours,
        form as f64 / 1000.0 / hours,
    );
}
