use std::sync::Arc;

use dataset::commands::Placement;
use dataset::testing::{HourPlan, Plan, RunPlan};
use dataset::{Facts, Registration};
use recording_facts::commands::{LinePiece, Records, Scanned};

use super::{EVERY, KEPT_BYTES, Walks};

const HOURS: i32 = 8 * EVERY + 100;

fn commanded(plan: &Plan, first: i32, last: i32, scanned: &Arc<Scanned>) -> dataset::Commands {
    let packets = plan.packets();
    let records = Records { sessions: packets.sessions, branches: Vec::new(), controls: Arc::from(packets.controls) };
    let scanned = Arc::clone(scanned);
    dataset::Commands::lazy(move || {
        let pieces = [LinePiece { segment: dataset::testing::COMMANDS_BRANCH, first_hour: first, last_hour: last, declared: first, shares_first: false }];
        let index = recording_facts::commands::index(&records, &pieces, dataset::testing::COMMANDS_BRANCH, &scanned).expect("the packets index");
        recording_facts::commands::of_index(&index, Some((first, last)), Arc::new(|from, _, raws: &[u32]| raws.iter().map(|&raw| (raw, vec![(from, Placement::Placed(raw - 100))])).collect()))
    })
}

fn walked(name: &str) -> &'static dataset::Dataset {
    match catalogue::dataset(name) {
        Some(Registration::Chain(dataset)) => dataset,
        _ => panic!("{name} is a catalogued chain dataset"),
    }
}

#[test]
fn an_ask_of_a_walked_dataset_folds_only_the_hours_since_its_nearest_checkpoint_scans_the_packets_once_and_keeps_bounded_checkpoints() {
    let plan = Plan::new(vec![RunPlan::new(vec![HourPlan::recorded(Vec::new()); usize::try_from(HOURS).unwrap()])]);
    let (first, last) = (plan.first_hour(), plan.first_hour() + HOURS - 1);
    let scanned = Arc::new(Scanned::default());
    let facts = Facts { commands: Arc::new(commanded(&plan, first, last, &scanned)), ..Facts::default() };
    let stretch = (first, last);
    for name in ["players.apm", "players.player-apm", "players.clock"] {
        let dataset = walked(name);
        let instance = dataset.descriptor.instance(dataset.descriptor.defaults());
        let walks = Walks::default();
        let packets_before = scanned.packets();
        let ask = |hour: i32| {
            let before = walks.walking().hours;
            let state = walks.state(dataset, &instance, &facts, stretch, hour).unwrap_or_else(|why| panic!("{name} at hour {hour}: {why}"));
            (state, walks.walking().hours - before)
        };

        let (_, opening) = ask(last);
        let scanned_first = scanned.packets() - packets_before;
        let far = first + HOURS / 3 + 17;
        let (jumped, jump) = ask(far);
        let (_, forward) = ask(far + 1);
        let (_, again) = ask(far + 1);
        let (_, step_back) = ask(far);
        let walking = walks.walking();
        println!(
            "BOUND {name} on a line of {HOURS} hours: first ask folded {opening} hours and scanned {scanned_first} packets; a far jump back folded {jump}; playing forward one hour folded {forward}; the same hour again folded {again}; one hour back folded {step_back}; packets scanned after the first ask {}; checkpoints {} holding {} bytes (cap {KEPT_BYTES})",
            scanned.packets() - packets_before - scanned_first,
            walking.checkpoints,
            walking.kept
        );
        assert_eq!(opening, u64::try_from(HOURS).unwrap(), "{name}: the first ask of a session folds the stretch up to the hour asked, once");
        assert!(jump < u64::try_from(EVERY).unwrap(), "{name}: a far jump folds only from its nearest checkpoint: {jump} hours");
        assert_eq!(forward, 1, "{name}: playing forward folds only the new hour");
        assert_eq!(again, 0, "{name}: the same hour asked again folds nothing");
        assert!(step_back < u64::try_from(EVERY).unwrap(), "{name}: a step back folds only from its nearest checkpoint");
        assert_eq!(scanned.packets() - packets_before - scanned_first, 0, "{name}: no ask after the first scans a packet");
        assert!(walking.kept <= KEPT_BYTES && walking.checkpoints > 0, "{name}: checkpoints are kept, and within their cap");

        let cap = (walking.kept / 2).max(1);
        let capped = Walks::with_limits(cap);
        let _ = capped.state(dataset, &instance, &facts, stretch, last).expect("a capped walk");
        let capped_walking = capped.walking();
        assert!(capped_walking.kept <= cap && capped_walking.checkpoints > 0 && capped_walking.checkpoints < walking.checkpoints, "{name}: a smaller cap bounds kept checkpoints ({} bytes, {} checkpoints against {} under {cap})", capped_walking.kept, capped_walking.checkpoints, walking.checkpoints);

        let unbroken = Walks::default();
        let whole = unbroken.state(dataset, &instance, &facts, stretch, far).expect("an unbroken walk");
        assert_eq!(*jumped, *whole, "{name}: a state taken up from a checkpoint is the state of an unbroken walk");
    }
    assert_eq!(scanned.packets(), u64::try_from(HOURS).unwrap(), "the line's packets, one an hour, were scanned once");
}

#[test]
fn a_walked_window_that_opens_at_its_stretch_s_first_hour_after_checkpoints_were_kept_reads_every_hour_of_it() {
    let hours = 3 * EVERY;
    let plan = Plan::new(vec![RunPlan::new(vec![HourPlan::recorded(Vec::new()); usize::try_from(hours).unwrap()])]);
    let (first, last) = (plan.first_hour(), plan.first_hour() + hours - 1);
    let facts = Facts { commands: Arc::new(commanded(&plan, first, last, &Arc::new(Scanned::default()))), ..Facts::default() };
    for name in ["players.apm", "players.player-apm", "players.clock"] {
        let dataset = walked(name);
        let instance = dataset.descriptor.instance(dataset.descriptor.defaults());
        let walks = Walks::default();
        walks.state(dataset, &instance, &facts, (first, last), last).unwrap_or_else(|why| panic!("{name}: {why}"));
        assert!(walks.walking().checkpoints > 0, "{name}: the first walk keeps checkpoints");
        let through = first + 47;
        let timeline = walks.timeline(dataset, &instance, &facts, &[(0, first, last)], first, through).unwrap_or_else(|why| panic!("{name}: {why}"));
        assert_eq!(timeline.iter().map(|(hour, _)| *hour).collect::<Vec<_>>(), (first..=through).collect::<Vec<_>>(), "{name}: the window holds every hour from its stretch's first");
    }
}

#[test]
fn a_cancelled_walk_preserves_partial_progress_for_the_next_ask() {
    let hours = 2 * EVERY + 50;
    let plan = Plan::new(vec![RunPlan::new(vec![HourPlan::recorded(Vec::new()); usize::try_from(hours).unwrap()])]);
    let (first, last) = (plan.first_hour(), plan.first_hour() + hours - 1);
    let facts = Facts { commands: Arc::new(commanded(&plan, first, last, &Arc::new(Scanned::default()))), ..Facts::default() };
    let dataset = walked("players.clock");
    let instance = dataset.descriptor.instance(dataset.descriptor.defaults());
    let walks = Walks::default();
    let checks = std::cell::Cell::new(0u32);
    let cancelled = walks
        .state_until(dataset, &instance, &facts, (first, last), last, || {
            let n = checks.get();
            checks.set(n + 1);
            n >= 2
        })
        .expect("cancellation is not an error");
    assert!(cancelled.is_none(), "a walk cancels promptly once its predicate fires");
    let partial = walks.walking().hours;
    assert!(partial > 0 && partial < u64::try_from(hours).unwrap(), "partial walk stopped early after {partial} hours");
    let finished = walks.state(dataset, &instance, &facts, (first, last), last).expect("resumed walk finishes");
    assert_eq!(walks.walking().hours, u64::try_from(hours).unwrap(), "resuming reuses the partial walk without refolding earlier hours");
    let unbroken = Walks::default().state(dataset, &instance, &facts, (first, last), last).expect("unbroken walk");
    assert_eq!(*finished, *unbroken, "resumed state matches an unbroken walk");

    for _ in 0..4 {
        let checks = std::cell::Cell::new(0u32);
        let res = walks
            .timeline_until(dataset, &instance, &facts, &[(0, first, last)], first, last, || {
                let n = checks.get();
                checks.set(n + 1);
                n >= 2
            })
            .expect("cancelled timeline is not an error");
        assert!(res.is_none());
        assert!(walks.retained_walks() <= 1, "repeated cancellations keep at most one walk per instance and stretch");
    }
    walks.clear_walks();
    assert_eq!(walks.retained_walks(), 0, "clear_walks releases retained live cursors");
}
