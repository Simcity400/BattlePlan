use std::sync::Arc;

use widget_core::{Bound, Fixed, Reason, TextValue, Value};
use widget_models::upgrades::{Branch, Held, Lead, Tree, Upgrade, Work};

use super::{State, latest, state};

fn reason(text: &str) -> Reason {
    Reason::new(text).unwrap()
}

fn hour(n: i128) -> Value {
    Value::known(Fixed::integer(n))
}

fn upgrade(key: &str, levels: u32, held: Held, work: Option<Work>) -> Upgrade {
    Upgrade { key: Arc::from(key), name: TextValue::NotRecorded(reason("unnamed")), art: None, levels, held, work }
}

fn work(level: i128) -> Work {
    Work { level: hour(level), done: hour(6), cost: hour(22), left: hour(16), started: hour(100), unit: Arc::from("Days") }
}

#[test]
fn a_medallion_is_held_quiet_waking_or_missing_by_its_levels_its_work_and_the_agency() {
    let held = Held::Levels(vec![hour(10)]);
    let none = Held::Levels(Vec::new());
    assert_eq!(state(&upgrade("a", 2, held.clone(), None), true), State::Held);
    assert_eq!(state(&upgrade("a", 2, held, Some(work(2))), true), State::Held, "a later level in progress keeps the medallion lit");
    assert_eq!(state(&upgrade("a", 2, none.clone(), Some(work(1))), true), State::Waking, "a first level in progress half-wakes it");
    assert_eq!(state(&upgrade("a", 2, none.clone(), None), true), State::Quiet);
    assert_eq!(state(&upgrade("a", 2, none, Some(work(1))), false), State::Quiet, "an agency not created shows nothing taken or worked on");
    assert_eq!(state(&upgrade("a", 2, Held::NotRecorded(reason("levels not read")), None), true), State::Missing);
}

#[test]
fn the_latest_upgrade_is_the_level_reached_last_and_an_upper_bound_counts_at_its_bound() {
    let late = Value::partial(Fixed::integer(300), reason("seen late"), Bound::Partial);
    let branch = |key: &str, upgrades| Branch { key: Arc::from(key), name: TextValue::NotRecorded(reason("unnamed")), upgrades };
    let tree = Tree {
        lead: Lead { flag: None, name: TextValue::NotRecorded(reason("unnamed")), sub: TextValue::NotRecorded(reason("unnamed")), status: None, figures: Vec::new(), work: None },
        branches: Ok(vec![
            branch("intel", vec![upgrade("a", 3, Held::Levels(vec![hour(10), hour(200)]), None), upgrade("b", 1, Held::NotRecorded(reason("not read")), None)]),
            branch("ops", vec![upgrade("c", 1, Held::Levels(vec![late]), None), upgrade("d", 1, Held::Levels(Vec::new()), Some(work(1)))]),
        ]),
    };
    let at = latest(&tree).expect("a level was reached");
    assert_eq!((at.branch, at.upgrade, at.level), (1, 0, 0));
}
