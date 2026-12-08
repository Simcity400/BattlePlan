use std::collections::BTreeMap;

use recording::{Candidate, Evidence, Run, RunId};

use super::{NO_JOIN, chosen};

fn run(id: u32, first: i32, last: i32, parent: Option<(u32, i32)>) -> Run {
    let parent = parent.map(|(run, hour)| Candidate { run: RunId(run), hour, evidence: Evidence::Process });
    Run { id: RunId(id), first, last, live: false, loaded: None, parent, carried: false, candidates: Vec::new(), spool_branch: Some(u64::from(id) + 1) }
}

#[test]
fn a_join_names_the_child_and_parent_runs_as_the_app_does_and_a_choice_no_run_offers_is_refused() {
    let mut child = run(1, 24, 47, Some((0, 24)));
    child.candidates = vec![Candidate { run: RunId(2), hour: 24, evidence: Evidence::Unconfirmed }];
    let runs = [run(0, 0, 47, None), child, run(2, 0, 47, None)];
    let choices = chosen(&runs, &BTreeMap::from([(1, 2)])).unwrap();
    assert_eq!(choices.parents.get(&RunId(1)), Some(&Some(Candidate { run: RunId(2), hour: 24, evidence: Evidence::Chosen })), "--join 1:2 picks run 2 as run 1's parent, by the run ids `recording branches` lists");
    assert!(chosen(&runs, &BTreeMap::from([(1, 0)])).is_ok(), "the recorded parent is a choice too");
    for (child, parent) in [(1, 9), (7, 1)] {
        let refused = chosen(&runs, &BTreeMap::from([(child, parent)])).unwrap_err();
        assert!(refused.starts_with(NO_JOIN), "a run or parent the recording doesn't offer is refused by name, not ignored: {refused}");
    }
    assert!(chosen(&runs, &BTreeMap::new()).unwrap().parents.is_empty());
}
