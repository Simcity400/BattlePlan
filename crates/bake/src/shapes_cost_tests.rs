use std::collections::BTreeSet;
use std::path::PathBuf;

use dataset::{Facts, Seed};
use replay_recording::columnar_frames::Recording;
use timeline::Span;

use crate::shapes_cost::{Spent, last_state, measure};

const HOURS_PER_YEAR: f64 = 8766.0;

fn env(name: &str) -> Option<i32> {
    std::env::var(name).ok().and_then(|s| s.parse().ok())
}

#[test]
#[ignore = "reads a real recording named by BATTLEPLAN_P5B_RECORDING and prints what each carried fold's recorded form costs"]
fn the_recorded_forms_of_the_carried_folds_cost_this_much_on_a_real_recording() {
    let Some(path) = std::env::var_os("BATTLEPLAN_P5B_RECORDING").map(PathBuf::from) else { return };
    let slice = env("BATTLEPLAN_P5B_SLICE").unwrap_or(720);
    let only = std::env::var("BATTLEPLAN_P5B_ONLY").ok();
    let size = std::fs::metadata(&path).expect("the recording is a file").len();
    let recording = Recording::open_path(&path).expect("the recording opens");
    let segments = recording.recorded_segments().to_vec();
    let branch = segments.first().map(|s| s.branch).expect("a recorded segment");
    let mut whole: Vec<(u32, i32, i32)> = segments
        .iter()
        .filter(|s| s.branch == branch)
        .filter_map(|s| {
            let first = recording.run(s.run).ok()?.first_hour;
            Some((s.run, first + i32::try_from(s.first).ok()?, first + i32::try_from(s.last).ok()?))
        })
        .collect();
    whole.sort_by_key(|&(_, a, _)| a);
    let (first, last) = (whole.first().expect("a stretch").1, whole.last().expect("a stretch").2);
    let from = env("BATTLEPLAN_P5B_FROM").map_or(first, |offset| first + offset);
    let to = env("BATTLEPLAN_P5B_TO").map_or(last, |offset| (first + offset).min(last));
    let span = Span::new(from, to).expect("a window inside the recording");
    let stretches: Vec<(u32, i32, i32)> = whole.iter().filter(|&&(_, a, b)| b >= from && a <= to).map(|&(run, a, b)| (run, a.max(from), b.min(to))).collect();
    let recorded: i64 = stretches.iter().map(|&(_, a, b)| i64::from(b - a + 1)).sum();
    let years = recorded as f64 / HOURS_PER_YEAR;
    let facts = Facts { tenures: std::sync::Arc::new(dataset::tenures::Tenures::read(&recording, &stretches)), ..Facts::default() };
    let countries = facts.tenures.list().iter().map(|t| t.slot).collect::<BTreeSet<u32>>().len();
    println!("P5B recording {size} bytes, branch {branch}, window {}..{} of {first}..{last}, {recorded} hours ({years:.3} years), {} stretches, {countries} country slots, slice {slice} h", span.first(), span.last(), stretches.len());
    let registrations: Vec<dataset::Registration> = catalogue::datasets().collect();
    if let Some(clock) = registrations.iter().copied().find(|r| r.name() == "players.clock") {
        let descriptor = clock.descriptor();
        let state = last_state(&recording, &stretches, span, &facts, clock, &descriptor.instance(descriptor.defaults()));
        println!("P5B players.clock at the window's last hour: {:?}", state.table.rows().iter().map(|r| (r.key.as_str().to_owned(), r.cells.clone())).collect::<Vec<_>>());
    }
    let mut all: Vec<Spent> = Vec::new();
    for registration in registrations.into_iter().filter(|r| r.seed() != Seed::HourBefore) {
        if only.as_deref().is_some_and(|only| !registration.name().contains(only)) {
            continue;
        }
        let descriptor = registration.descriptor();
        let instance = descriptor.instance(descriptor.defaults());
        let spent = measure(&recording, &stretches, span, &facts, registration, &instance, slice);
        println!(
            "P5B {:<34} {:<6} raw {:>11} B zstd {:>10} B {:>12.0} B/yr fold {:>8.1} us/h form {:>7.1} us/h points {:>9} max {:>6}/h changed {:>6} h rows {:>7} cells {:>8} fixed {}",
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
            spent.fixed_order,
        );
        all.push(spent);
    }
    let bytes: u64 = all.iter().map(|s| s.compressed).sum();
    let fold: u64 = all.iter().map(|s| s.fold_ns).sum();
    let form: u64 = all.iter().map(|s| s.form_ns).sum();
    let hours = (span.last() - span.first() + 1) as f64;
    all.sort_by(|a, b| b.compressed.cmp(&a.compressed));
    println!("P5B ten largest: {}", all.iter().take(10).map(|s| format!("{} {:.0} B/yr", s.name, s.compressed as f64 / years)).collect::<Vec<_>>().join("; "));
    println!(
        "P5B total {} forms: {bytes} B compressed in the window ({:.0} B/yr; the whole recording is {:.0} B/yr); fold {:.1} us and form {:.1} us per game hour, one thread",
        all.len(),
        bytes as f64 / years,
        size as f64 * HOURS_PER_YEAR / (last - first + 1) as f64,
        fold as f64 / 1000.0 / hours,
        form as f64 / 1000.0 / hours,
    );
}
