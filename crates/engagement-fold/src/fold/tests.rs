use super::*;
use crate::form::AtHour;
use crate::testing::{campaign, runs};

fn folded(fold: &mut Recording, step: &crate::testing::Step) -> AtHour {
    fold.hour(step.hour, step.frame.as_ref(), step.load, step.restart);
    AtHour::of(fold)
}

#[test]
fn the_campaign_holds_a_load_a_gap_a_combat_that_ends_and_a_flag_that_changes() {
    let steps = campaign();
    let mut fold = Recording::new(false);
    let hours: Vec<AtHour> = steps.iter().map(|step| folded(&mut fold, step)).collect();
    assert!(steps.first().is_some_and(|step| step.load));
    assert!(steps.windows(2).any(|pair| pair[1].hour > pair[0].hour + 1), "an hour is missing");
    assert!(steps.iter().any(|step| step.frame.is_none()), "an hour is unreadable");
    let ended = hours.windows(2).any(|pair| pair[0].sides[LAND].keys().any(|key| !pair[1].sides[LAND].contains_key(key)) && !pair[1].sides[LAND].is_empty());
    assert!(ended, "a combat ends while another goes on");
    for kind in [LAND, NAVAL] {
        let changed = hours.windows(2).any(|pair| pair[0].sides[kind].iter().any(|(key, value)| pair[1].sides[kind].get(key).is_some_and(|now| now != value && *now != Engaged::Unknown && *value != Engaged::Unknown)));
        assert!(changed, "a side of kind {kind} changes its engaged flag part-way");
    }
    assert!(hours.iter().any(|at| at.player == Some(crate::testing::OBSERVED)), "the player changes country");
    assert!(hours.iter().any(|at| at.icons[NAVAL_ICON].values().any(|kept| matches!(kept, Kept::Frame(_)))), "an icon keeps a frame");
}

#[test]
fn a_recording_fold_handed_over_after_any_hour_continues_as_if_unbroken() {
    let steps = campaign();
    let mut unbroken = Recording::new(false);
    let truth: Vec<AtHour> = steps.iter().map(|step| folded(&mut unbroken, step)).collect();
    for stop in 0..steps.len() {
        let mut fold = Recording::new(false);
        for step in &steps[..=stop] {
            folded(&mut fold, step);
        }
        let mut bytes = Vec::new();
        fold.put(&mut bytes).expect("the fold hands its state over");
        let mut taken = Recording::take(&bytes).expect("the handed-over state reads");
        let mut again = Vec::new();
        taken.put(&mut again).expect("the taken state hands over again");
        assert_eq!(again, bytes, "handed over after hour {}: the state does not hand over to the same bytes", steps[stop].hour);
        for (at, step) in steps.iter().enumerate().skip(stop + 1) {
            assert_eq!(folded(&mut taken, step), truth[at], "handed over after hour {}, differs at hour {}", steps[stop].hour, step.hour);
        }
    }
}

#[test]
fn a_run_folded_from_its_own_first_hour_equals_the_branch_fold_wherever_it_is_not_marked_borrowed() {
    let steps = campaign();
    let mut branch = Recording::new(false);
    let truth: Vec<AtHour> = steps.iter().map(|step| folded(&mut branch, step)).collect();
    let runs = runs(&steps);
    assert!(runs.len() > 2, "the campaign is written as several runs");
    let mut compared = 0;
    for (at, run) in runs.iter().enumerate() {
        let mut fold = Recording::new(at > 0);
        for &step in run {
            let mut own = folded(&mut fold, &steps[step]);
            if own.borrowed {
                continue;
            }
            own.borrowed = truth[step].borrowed;
            assert_eq!(own, truth[step], "run {at} differs from the branch at hour {} without marking it borrowed", steps[step].hour);
            compared += 1;
        }
    }
    assert!(compared + 4 > steps.len(), "almost every hour is the run's own: {compared} of {}", steps.len());
}
