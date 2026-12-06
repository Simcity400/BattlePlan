use std::collections::BTreeMap;

use recording::{Candidate, Choices, Evidence, Run, RunId};

use super::{Histories, chosen};

fn run(id: u32, spool: u64, first: i32, last: i32, parent: Option<(u32, i32)>) -> Run {
    let parent = parent.map(|(run, hour)| Candidate { run: RunId(run), hour, evidence: Evidence::Process });
    Run { id: RunId(id), first, last, live: false, loaded: None, parent, carried: false, candidates: Vec::new(), spool_branch: Some(spool) }
}

#[test]
fn a_history_is_named_by_the_spool_branch_that_began_it_and_runs_on_through_every_session_continuing_it() {
    let none = Choices::default();
    let continued = [run(0, 1, 0, 23, None), run(1, 2, 24, 47, Some((0, 24)))];
    let histories = Histories::of(&continued, &none);
    assert_eq!(histories.main(), Ok((1, RunId(1))), "a session going on after the last hour of the one before continues its history");
    assert_eq!(histories.tip_of(1), Ok(RunId(1)));
    assert_eq!(histories.tip_of(2), Err("the recording holds no such branch"), "a spool branch that goes on with another history is refused as the older format refuses it");
    assert_eq!(histories.tip_of(3), Err("the recording holds no such branch"), "a number no session has is refused as the older format refuses it");

    let forked = [run(0, 1, 0, 47, None), run(1, 2, 24, 47, Some((0, 24)))];
    let histories = Histories::of(&forked, &none);
    assert_eq!(histories.main(), Ok((2, RunId(1))), "a load back into a session begins a history of its own");
    assert_eq!(histories.tip_of(1), Ok(RunId(0)));
    assert_eq!(histories.tip_of(2), Ok(RunId(1)));

    let twice = [run(0, 1, 0, 23, None), run(1, 2, 24, 47, Some((0, 24))), run(2, 3, 30, 47, Some((0, 24)))];
    let histories = Histories::of(&twice, &none);
    assert_eq!(histories.tip_of(1), Ok(RunId(1)), "the first spool branch going on from a session continues it");
    assert_eq!(histories.tip_of(3), Ok(RunId(2)), "a later one begins its own history");
    assert_eq!(histories.main(), Ok((3, RunId(2))));
}

#[test]
fn a_join_names_sessions_by_their_spool_branches_and_a_choice_no_session_offers_is_ignored() {
    let mut child = run(1, 2, 24, 47, Some((0, 24)));
    child.candidates = vec![Candidate { run: RunId(2), hour: 24, evidence: Evidence::Unconfirmed }];
    let runs = [run(0, 1, 0, 47, None), child, run(2, 3, 0, 47, None)];
    let choices = chosen(&runs, &BTreeMap::from([(2, 3)]));
    assert_eq!(choices.parents.get(&RunId(1)), Some(&Some(Candidate { run: RunId(2), hour: 24, evidence: Evidence::Chosen })));
    let histories = Histories::of(&runs, &choices);
    assert_eq!(histories.main(), Ok((3, RunId(2))), "a session chosen as a parent and loaded back into keeps its own history");
    assert!(chosen(&runs, &BTreeMap::from([(2, 9), (7, 1)])).parents.is_empty());
}