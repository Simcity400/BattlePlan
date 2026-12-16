use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::fold::{Dataset, Facts};
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Instance, Registration, State};
use replay_data::rows::{CasualtyLifetimeRow, CasualtyTotalRow, CountryLinkRow, FactionMemberRow, FactionRow, Recorded, TableId, TagHolderRow, TagNameRow};
use timeline::Span;
use views::{OptionValue, Program, Side, View};
use widget_data::model::{Cell, RowKey};
use widget_data::{Bound, Fixed, Value};
use widget_models::heat::Entry;

use crate::casualty_pairs::{self, NOT_AT_WAR};
use crate::casualty_totals::{self, NO_WAR_SINCE_GAP, PARTIAL, UNKNOWN_NOT_RECORDED};

#[derive(Clone, Copy)]
pub struct Variant {
    pub ids: u32,
    pub twins: u32,
}

pub const ORDINARY: Variant = Variant { ids: 7000, twins: 0 };
pub const TWINS: u32 = 7;
pub const COUNT: u32 = 8;
pub const HOURS: u32 = 120;
pub const MISSING: std::ops::Range<u32> = 100..104;

pub fn tag(slot: u32) -> String {
    format!("W{slot:02}")
}

pub fn key(slot: u32) -> String {
    format!("{}#{slot}", tag(slot))
}

pub fn id(variant: Variant, slot: u32, h: u32) -> u32 {
    variant.ids + if slot == 3 && h >= 60 { 100 + slot } else { slot }
}

fn old_three(variant: Variant) -> u32 {
    variant.ids + 3
}

pub fn twin(variant: Variant, at: u32) -> u32 {
    variant.ids + 200 + at
}

pub fn twin_factor(at: u32) -> i64 {
    i64::from(at) + 2
}

fn recorded_hour(h: u32) -> bool {
    !(45..50).contains(&h) && !MISSING.contains(&h)
}

pub fn sums(variant: Variant, h: u32) -> BTreeMap<(u32, u32), (i64, i64)> {
    let mut last = BTreeMap::new();
    for at in (0..=h).filter(|&at| recorded_hour(at)) {
        for row in lifetimes(variant, at) {
            last.insert((row.slot_a, row.id_a, row.slot_b, row.id_b, row.start_hour), (row.taken_a, row.taken_b));
        }
    }
    let mut out: BTreeMap<(u32, u32), (i64, i64)> = BTreeMap::new();
    for ((slot_a, id_a, slot_b, id_b, _), (taken_a, taken_b)) in last {
        let a = out.entry((slot_a, id_a)).or_default();
        *a = (a.0 + taken_b, a.1 + taken_a);
        let b = out.entry((slot_b, id_b)).or_default();
        *b = (b.0 + taken_a, b.1 + taken_b);
    }
    out
}

fn summed(identity: (u32, u32), h: u32) -> (i64, i64) {
    sums(ORDINARY, h).get(&identity).copied().unwrap_or_else(|| panic!("{identity:?} has no war relation by hour {h}"))
}

pub fn taken(slot: u32, h: u32) -> i64 {
    summed((slot, id(ORDINARY, slot, h)), h).1
}

pub fn dealt(slot: u32, h: u32) -> i64 {
    summed((slot, id(ORDINARY, slot, h)), h).0
}

pub fn partial(slot: u32, h: u32) -> bool {
    slot == 5 && h >= 80
}

pub fn totals(variant: Variant, h: u32) -> Vec<CasualtyTotalRow> {
    sums(variant, h)
        .into_iter()
        .map(|((slot, id), (dealt, taken))| CasualtyTotalRow {
            slot,
            id,
            dealt: Recorded::Value(dealt),
            taken: Recorded::Value(taken),
            unknown: if slot == 1 && (20..26).contains(&h) { Recorded::NotRecorded } else { Recorded::Value(i64::from(slot) * 10) },
            partial: u8::from(partial(slot, h)),
        })
        .collect()
}

fn life(a: (u32, u32), b: (u32, u32), start: i32, taken_a: i64, taken_b: i64) -> CasualtyLifetimeRow {
    CasualtyLifetimeRow { slot_a: a.0, id_a: a.1, slot_b: b.0, id_b: b.1, start_hour: start, taken_a, taken_b, unknown_a: 0, unknown_b: 0 }
}

pub fn lifetimes(variant: Variant, h: u32) -> Vec<CasualtyLifetimeRow> {
    let at = |slot: u32| (slot, id(variant, slot, h));
    let n = i64::from(h);
    let mut rows = vec![life(at(0), at(1), 0, 10 * n, 20 * n), life(at(2), (3, old_three(variant)), 0, n, 2 * n), life(at(4), at(5), 0, 7 * n, 8 * n)];
    if (5..=30).contains(&h) {
        rows.push(life(at(0), at(2), 5, 3 * n, 4 * n));
    }
    if h >= 70 {
        rows.push(life(at(1), at(3), 70, 5 * (n - 70), 6 * (n - 70)));
    }
    for j in 0..variant.twins {
        rows.push(life(at(j % 2), (3, twin(variant, j)), 0, n, twin_factor(j) * n));
    }
    rows
}

pub fn country_rows(variant: Variant, h: u32) -> (Vec<TagHolderRow>, Vec<TagNameRow>, Vec<CountryLinkRow>) {
    let mut holders: Vec<TagHolderRow> = (0..COUNT).map(|slot| holder(&tag(slot), slot, slot, id(variant, slot, h))).collect();
    let tags = (0..COUNT).map(|number| TagNameRow { number, tag: tag(number).into_bytes() }).collect();
    let mut links: Vec<CountryLinkRow> = (0..COUNT).map(|slot| CountryLinkRow { id: id(variant, slot, h), canonical_slot: slot }).collect();
    for at in 0..variant.twins {
        holders.push(holder(&tag(3), 3, 3, twin(variant, at)));
        links.push(CountryLinkRow { id: twin(variant, at), canonical_slot: 3 });
    }
    (holders, tags, links)
}

pub fn campaign(variant: Variant) -> Campaign {
    let recording = recording(1, |synthetic, h| {
        let (holders, tags, links) = country_rows(variant, h);
        snapshot(synthetic, TableId::TagHolders, &holders);
        snapshot(synthetic, TableId::TagNames, &tags);
        snapshot(synthetic, TableId::CountryLinks, &links);
        snapshot(
            synthetic,
            TableId::Factions,
            &[
                FactionRow { id: 1, name: b"Amber League".to_vec(), ..Default::default() },
                FactionRow { id: 2, name: b"Cobalt Pact".to_vec(), ..Default::default() },
            ],
        );
        snapshot(
            synthetic,
            TableId::FactionMembers,
            &[
                FactionMemberRow { country: id(variant, 0, h), faction: 1, ..Default::default() },
                FactionMemberRow { country: id(variant, 2, h), faction: 1, ..Default::default() },
                FactionMemberRow { country: id(variant, 1, h), faction: 2, ..Default::default() },
            ],
        );
        if !MISSING.contains(&h) {
            snapshot(synthetic, TableId::CasualtyTotals, &totals(variant, h));
            snapshot(synthetic, TableId::CasualtyLifetimes, &lifetimes(variant, h));
        }
    });
    let last = i32::try_from(HOURS).unwrap() - 1;
    Campaign { facts: Facts::default(), recording, stretches: vec![(0, 0, 44), (0, 50, last)], span: Span::new(0, last).unwrap(), witnessed: BTreeMap::new() }
}

pub fn defaults(registration: Registration) -> Instance {
    let descriptor = registration.descriptor();
    descriptor.instance(descriptor.defaults())
}

fn stored(registration: Registration, variant: Variant) -> dataset_fixtures::shapes::Hours {
    dataset_fixtures::folded(&campaign(variant), registration, &defaults(registration))
}

pub fn states(dataset: &'static Dataset) -> BTreeMap<i32, State> {
    let registration = Registration::Chain(dataset);
    dataset_fixtures::states(&campaign(ORDINARY), registration, &defaults(registration))
}

pub fn cell<'s>(state: &'s State, row: &str, column: &str) -> Option<&'s Cell> {
    let t = &state.table;
    Some(t.cell(t.position(&RowKey::from(row))?, t.column(column)?))
}

pub fn known(n: i64) -> Cell {
    Cell::Value(Value::known(Fixed::from(n)))
}

pub fn at_least(cell: Option<&Cell>) -> Option<(Fixed, String)> {
    match cell? {
        Cell::Value(Value::Partial { value, reason, bound: Bound::AtLeast }) => Some((*value, reason.as_str().to_owned())),
        _ => None,
    }
}

pub fn not_recorded(cell: Option<&Cell>) -> Option<String> {
    match cell? {
        Cell::Value(Value::NotRecorded(why) | Value::NotApplicable(why)) => Some(why.as_str().to_owned()),
        _ => None,
    }
}

#[test]
fn casualty_totals_show_each_countrys_current_and_departed_identities_hour_by_hour() {
    let hours = states(&casualty_totals::DATASET);
    let at = |h: i32| hours.get(&h).unwrap_or_else(|| panic!("no state at hour {h}"));
    let ten = at(10);
    assert_eq!(ten.missing, None);
    assert_eq!(cell(ten, &key(0), "taken"), Some(&known(taken(0, 10))), "taken is the recorded total");
    assert_eq!(cell(ten, &key(0), "dealt"), Some(&known(dealt(0, 10))));
    assert_eq!(cell(ten, &key(0), "unknown"), Some(&known(0)), "a recorded zero is zero");
    assert!(ten.table.column("total").is_none(), "taken and dealt are two views of the same losses, so no figure adds them");
    assert_eq!(cell(ten, &key(0), "last-hour"), Some(&Cell::Empty), "a live country has no departure hour");
    for column in ["taken", "dealt", "unknown"] {
        assert_eq!(cell(ten, &key(7), column), Some(&known(0)), "a country never at war while the branch missed no hour took and dealt none: {column}");
    }
    assert_eq!(not_recorded(cell(at(22), &key(1), "unknown")).as_deref(), Some(UNKNOWN_NOT_RECORDED));
    assert_eq!(cell(at(22), &key(1), "taken"), Some(&known(taken(1, 22))), "an unrecorded unknown share leaves the known totals");
    assert_eq!(cell(at(55), &key(0), "taken"), Some(&known(taken(0, 55))), "a relation that ended before the gap stays counted after it");
    assert_eq!(at_least(cell(at(65), &key(3), "taken")), Some((Fixed::from(0), NO_WAR_SINCE_GAP.to_owned())), "the slot's new holder has no war relation yet, and the branch missed hours, so at least none");
    assert_eq!(cell(at(75), &key(3), "taken"), Some(&known(taken(3, 75))), "live holder keeps its own totals under TAG#slot");
    assert_eq!(cell(at(75), &key(3), "last-hour"), Some(&Cell::Empty));
    assert_eq!(cell(at(65), "W03#3@59", "taken"), Some(&known(summed((3, old_three(ORDINARY)), 65).1)), "departed holder keeps its own totals under TAG#slot@last");
    assert_eq!(cell(at(65), "W03#3@59", "last-hour"), Some(&known(59)), "departed holder carries its last witnessed hour");
    assert_eq!(at_least(cell(at(85), &key(5), "taken")), Some((Fixed::from(taken(5, 85)), PARTIAL.to_owned())), "history lost in a gap makes the totals lower bounds");
    assert_eq!(at_least(cell(at(85), &key(5), "unknown")), Some((Fixed::from(100), casualty_totals::UNKNOWN_UNREAD.to_owned())), "the share counted again after the gap is added to the one before it, and the gap's own hours make it a lower bound");
    assert_eq!(at_least(cell(at(92), &key(6), "dealt")), Some((Fixed::from(0), NO_WAR_SINCE_GAP.to_owned())), "a country with no war relation after hours the recording missed dealt at least none");
    assert_eq!(at_least(cell(at(92), &key(6), "unknown")), Some((Fixed::from(0), NO_WAR_SINCE_GAP.to_owned())));
    assert!(at(101).missing.as_deref().is_some_and(|why| why.starts_with("Casualties are")), "got {:?}", at(101).missing);
    assert!(hours.get(&47).is_none_or(|state| state.missing.is_some()), "the gap shows nothing");
    assert_eq!(cell(at(104), &key(0), "taken"), Some(&known(taken(0, 104))), "the hour after a refusal is whole again");
}

#[test]
fn an_hour_whose_casualties_were_not_read_leaves_a_country_at_war_with_no_one_at_exactly_none() {
    let last = i32::try_from(HOURS).unwrap() - 1;
    let unbroken = Campaign { stretches: vec![(0, 0, last)], ..campaign(ORDINARY) };
    let registration = Registration::Chain(&casualty_totals::DATASET);
    let hours = dataset_fixtures::states(&unbroken, registration, &defaults(registration));
    assert!(hours[&101].missing.is_some(), "the fixture refuses the hours whose casualties are missing");
    for column in ["taken", "dealt", "unknown"] {
        assert_eq!(cell(&hours[&110], &key(7), column), Some(&known(0)), "hours whose tables were refused are not a gap: a war relation outlives them and is read after them, so none is still none: {column}");
    }
}

#[test]
fn casualty_totals_are_keyed_by_slot_a_function_of_the_recording_and_pinned() {
    let registration = Registration::Chain(&casualty_totals::DATASET);
    assert_eq!(stored(registration, Variant { ids: 9000, ..ORDINARY }), stored(registration, ORDINARY), "totals are named through their slots and deterministic ordinals, so other ids on the same slots store the same bytes");
    let ordinary = campaign(ORDINARY);
    dataset_fixtures::shapes::property(&ordinary, registration, &defaults(registration), 16).unwrap();
}

const LOAD: u32 = 40;
const RENEWED: u32 = 70;
const NEW_WAR: u32 = 65;

fn ended(h: u32) -> i64 {
    i64::from(h.clamp(5, 20)) * i64::from(h >= 5)
}

fn loaded_campaign() -> Campaign {
    let recording = recording(1, |synthetic, h| {
        let (mut holders, mut tags, links) = country_rows(ORDINARY, h);
        if h >= LOAD {
            let dealt_again = |number: u32| match number {
                1 => 2,
                2 => 1,
                other => other,
            };
            holders.iter_mut().for_each(|row| row.number = dealt_again(row.number));
            tags.iter_mut().for_each(|row| row.number = dealt_again(row.number));
        }
        let id = |_: Variant, slot: u32, h: u32| id(ORDINARY, slot, h) + if slot == 1 && h >= RENEWED { 500 } else { 0 };
        let mut links = links;
        for (row, link) in holders.iter_mut().zip(links.iter_mut()) {
            row.id = id(ORDINARY, row.slot, h);
            link.id = row.id;
        }
        snapshot(synthetic, TableId::TagHolders, &holders);
        snapshot(synthetic, TableId::TagNames, &tags);
        snapshot(synthetic, TableId::CountryLinks, &links);
        let at = |slot: u32| (slot, id(ORDINARY, slot, h));
        let n = i64::from(h);
        let total = |slot: u32, dealt: i64, taken: i64, unknown: Recorded<i64>| CasualtyTotalRow { slot, id: id(ORDINARY, slot, h), dealt: Recorded::Value(dealt), taken: Recorded::Value(taken), unknown, partial: 0 };
        let running = if h < LOAD { Recorded::Value(n) } else { Recorded::NotRecorded };
        let mut lives = vec![CasualtyLifetimeRow { unknown_a: n, ..life(at(0), at(1), 0, 10 * n, 20 * n) }];
        let mut totals = vec![total(0, 20 * n, 10 * n, running.clone()), total(1, 10 * n, 20 * n, Recorded::Value(0))];
        if h < LOAD {
            if h >= 5 && h <= 20 {
                lives.push(CasualtyLifetimeRow { unknown_a: n - 5, unknown_b: n - 5, ..life(at(0), at(2), 5, 3 * n, 4 * n) });
            }
            if h >= 5 {
                let m = ended(h);
                totals = vec![total(0, 20 * n + 4 * m, 10 * n + 3 * m, running), total(1, 10 * n, 20 * n, Recorded::Value(0)), total(2, 3 * m, 4 * m, Recorded::Value(i64::from(h.min(20)) - 5))];
            }
        } else if h >= NEW_WAR {
            let k = n - i64::from(NEW_WAR);
            lives.push(CasualtyLifetimeRow { unknown_a: k, ..life(at(2), at(4), i32::try_from(NEW_WAR).unwrap(), 2 * k, 3 * k) });
            totals.push(total(2, 3 * 20 + 3 * k, 4 * 20 + 2 * k, Recorded::Value(k)));
            totals.push(total(4, 2 * k, 3 * k, Recorded::Value(0)));
        }
        snapshot(synthetic, TableId::CasualtyLifetimes, &lives);
        snapshot(synthetic, TableId::CasualtyTotals, &totals);
    });
    let last = 79;
    Campaign { facts: Facts::default(), recording, stretches: vec![(0, 0, 39), (0, 40, last)], span: Span::new(0, last).unwrap(), witnessed: BTreeMap::new() }
}

#[test]
fn casualty_totals_carry_across_a_load_with_a_war_that_ended_before_it() {
    let registration = Registration::Chain(&casualty_totals::DATASET);
    let hours = dataset_fixtures::states(&loaded_campaign(), registration, &defaults(registration));
    let before = &hours[&39];
    assert_eq!(cell(before, &key(0), "dealt"), Some(&known(20 * 39 + 4 * 20)), "before the load the ended war is counted");
    assert_eq!(cell(before, &key(2), "taken"), Some(&known(4 * 20)));
    let after = &hours[&60];
    assert_eq!(cell(after, &key(0), "dealt"), Some(&known(20 * 60 + 4 * 20)), "after the load the live war runs on from its start and the war that ended before the load stays counted");
    assert_eq!(cell(after, &key(0), "taken"), Some(&known(10 * 60 + 3 * 20)));
    assert_eq!(cell(after, &key(1), "dealt"), Some(&known(10 * 60)), "a war live across the load is counted once, its country named by the tag it holds after the load deals tag numbers again");
    assert_eq!(cell(after, &key(2), "dealt"), Some(&known(3 * 20)), "a country whose only war ended before the load keeps its totals");
    assert_eq!(cell(after, &key(2), "taken"), Some(&known(4 * 20)));
    assert_eq!(cell(before, &key(0), "unknown"), Some(&known(39)), "the recording began at a zero counter, so the unknown share is counted whole");
    assert_eq!(cell(after, &key(2), "unknown"), Some(&known(15)), "with no relation after the load its unknown share is the one it had");
    assert_eq!(not_recorded(cell(after, &key(0), "unknown")).as_deref(), Some(UNKNOWN_NOT_RECORDED), "a counter still running at the load leaves the run's share not recorded by the recorder, and the fold shows not recorded, never the share carried as if it were all");
    assert_eq!(cell(&hours[&75], &key(2), "unknown"), Some(&known(15 + 10)), "a war begun after the load starts its counter at zero, so the run counts its share whole and adds it to the share carried");
    let renewed = &hours[&75];
    assert_eq!(cell(renewed, &format!("{}#1@69", tag(1)), "dealt"), Some(&known(10 * 69)), "a departed identity keeps the tag its slot held, not the one its old tag number spelled before the load");
}

fn unknown_across_a_load(load: i32) -> Campaign {
    let runs = [(0, 5), (load, u32::try_from(10 - load).unwrap())];
    let recording = dataset::testing::recording_runs(&runs, |synthetic, run, ordinal| {
        let h = if run == 0 { ordinal } else { u32::try_from(load).unwrap() + ordinal };
        let (holders, tags, links) = country_rows(ORDINARY, h);
        snapshot(synthetic, TableId::TagHolders, &holders);
        snapshot(synthetic, TableId::TagNames, &tags);
        snapshot(synthetic, TableId::CountryLinks, &links);
        let at = |slot: u32| (slot, id(ORDINARY, slot, h));
        let n = i64::from(h);
        let late = (n - 5).max(0);
        let lives = [
            CasualtyLifetimeRow { unknown_a: n, ..life(at(0), at(1), 0, 10 * n, 20 * n) },
            CasualtyLifetimeRow { unknown_a: late, ..life(at(2), at(3), 0, n, 2 * n) },
        ];
        let first_read = if run == 0 { 0 } else { i64::from(load) };
        let counted = |counter: i64, at_first_read: i64| if at_first_read == 0 { Recorded::Value(counter) } else { Recorded::NotRecorded };
        let total = |slot: u32, dealt: i64, taken: i64, unknown: Recorded<i64>| CasualtyTotalRow { slot, id: id(ORDINARY, slot, h), dealt: Recorded::Value(dealt), taken: Recorded::Value(taken), unknown, partial: 0 };
        let totals = [
            total(0, 20 * n, 10 * n, counted(n - first_read, first_read)),
            total(1, 10 * n, 20 * n, Recorded::Value(0)),
            total(2, 2 * n, n, counted(late - (first_read - 5).max(0), (first_read - 5).max(0))),
            total(3, n, 2 * n, Recorded::Value(0)),
        ];
        snapshot(synthetic, TableId::CasualtyLifetimes, &lives);
        snapshot(synthetic, TableId::CasualtyTotals, &totals);
    });
    Campaign { facts: Facts::default(), recording, stretches: vec![(0, 0, 4), (1, load, 9)], span: Span::new(0, 9).unwrap(), witnessed: BTreeMap::new() }
}

#[test]
fn casualty_totals_lose_no_unknown_attackers_in_the_first_hour_of_a_run_after_a_load() {
    let registration = Registration::Chain(&casualty_totals::DATASET);
    let instance = defaults(registration);
    let campaign = unknown_across_a_load(4);
    let at_load = |handed: i32| dataset_fixtures::across_a_load(&campaign, registration, &instance, (0, 0), (1, 4, 9), handed).state.expect("a table");
    let (before, taken_up) = (at_load(3), at_load(4));
    assert_eq!(before, taken_up, "handed the hour before the load or the hour of the load, the table is the same: the recorder counts a run's unknown share only from a zero counter at its first read, so the run's share holds every hour of the game's own counter");
    assert_eq!(not_recorded(cell(&before, &key(0), "unknown")).as_deref(), Some(UNKNOWN_NOT_RECORDED), "a counter already running at the load is not recorded for the run, never a count short of the parent's last hour");
    assert_eq!(cell(&before, &key(2), "unknown"), Some(&known(4)), "a counter still at zero at the load is the game's own count");
    assert_eq!(cell(&before, &key(0), "taken"), Some(&known(90)), "dealt and taken are the game's own counters read again whole");

    let late = dataset_fixtures::states(&unknown_across_a_load(5), registration, &instance);
    assert_eq!(not_recorded(cell(&late[&9], &key(0), "unknown")).as_deref(), Some(UNKNOWN_NOT_RECORDED), "a run that starts the hour after its parent's last is not recorded where the counter already ran");
    assert_eq!(cell(&late[&9], &key(2), "unknown"), Some(&known(4)), "and where it did not, the run's count is the game's whole count, so its first hour is not lost");
}

#[test]
fn casualty_pairs_sum_each_direction_and_keep_departed_identities_hour_by_hour() {
    let hours = states(&casualty_pairs::DATASET);
    let at = |h: i32| hours.get(&h).unwrap_or_else(|| panic!("no state at hour {h}"));
    let ten = at(10);
    assert_eq!(ten.missing, None);
    assert_eq!(cell(ten, "0>1", "dealt"), Some(&known(200)), "the first country dealt what the second took");
    assert_eq!(cell(ten, "1>0", "dealt"), Some(&known(100)));
    assert_eq!(cell(ten, "0>2", "dealt"), Some(&known(40)));
    assert_eq!(cell(ten, "2>3", "dealt"), Some(&known(20)), "a relation with the slot's holder of the hour counts");
    assert_eq!(not_recorded(cell(ten, &key(7), "dealt")).as_deref(), Some(NOT_AT_WAR), "every country holding a slot has its own row: not at war");
    assert!(ten.table.position(&RowKey::from("7>0")).is_none(), "no pair without a war relation");
    assert_eq!(cell(at(40), "0>2", "dealt"), Some(&known(120)), "an ended relation keeps its last count until the stretch ends");
    assert_eq!(cell(at(40), "2>0", "dealt"), Some(&known(90)));
    assert_eq!(cell(at(55), "0>2", "dealt"), Some(&known(120)), "a relation that ended before the gap stays counted after it");
    assert_eq!(cell(at(55), "0>1", "dealt"), Some(&known(1100)), "a living relation's counter runs from the war's start");
    assert_eq!(cell(at(65), "2>3", "dealt"), Some(&known(130)), "departed holder keeps its own pair under its departed entity");
    assert_eq!(cell(at(65), "W03#3@59", "last-hour"), Some(&known(59)), "departed holder has its own owner row dated to hour 59");
    assert_eq!(cell(at(65), &key(3), "last-hour"), Some(&Cell::Empty), "live holder has its own live owner row");
    assert!(at(65).table.position(&RowKey::from("2>3.1")).is_none(), "former holder's relations are never given to the slot's new country");
    assert_eq!(cell(at(75), "1>3.1", "dealt"), Some(&known(30)), "the slot's new country has its own relations under its own entity");
    assert_eq!(cell(at(75), "3.1>1", "dealt"), Some(&known(25)));
    assert_eq!(at_least(cell(at(85), "4>5", "dealt")), Some((Fixed::from(680), PARTIAL.to_owned())), "a pair with a country whose history fell in a gap is a lower bound");
    assert_eq!(at_least(cell(at(85), "5>4", "dealt")).map(|(v, _)| v), Some(Fixed::from(595)));
    assert!(at(101).missing.as_deref().is_some_and(|why| why.starts_with("Casualties between countries are")), "got {:?}", at(101).missing);
    assert_eq!(cell(at(104), "0>1", "dealt"), Some(&known(2080)), "the hour after a refusal reads the relations again");
    assert_eq!(cell(at(104), "1>3.1", "dealt"), Some(&known(204)));
}

#[test]
fn casualty_pairs_are_a_running_total_a_function_of_the_recording_and_pinned() {
    let registration = Registration::Chain(&casualty_pairs::DATASET);
    assert_eq!(stored(registration, Variant { ids: 9000, ..ORDINARY }), stored(registration, ORDINARY), "pairs are keyed by slot and deterministic ordinal, so other ids store the same bytes");
    let ordinary = campaign(ORDINARY);
    dataset_fixtures::shapes::property(&ordinary, registration, &defaults(registration), 16).unwrap();
    dataset_fixtures::read_again_at_a_load(&ordinary, registration, &defaults(registration), (0, 0), 30, 40);
}

#[test]
fn identities_sharing_a_tag_and_a_slot_from_a_whole_hour_are_numbered_in_identity_order() {
    let variant = Variant { twins: TWINS, ..ORDINARY };
    let totals_registration = Registration::Chain(&casualty_totals::DATASET);
    let pairs_registration = Registration::Chain(&casualty_pairs::DATASET);
    let totals = dataset_fixtures::states(&campaign(variant), totals_registration, &defaults(totals_registration));
    let pairs = dataset_fixtures::states(&campaign(variant), pairs_registration, &defaults(pairs_registration));
    for h in [1, 20, 40, 55] {
        let (totals, pairs) = (&totals[&h], &pairs[&h]);
        let row = |ordinal: u32| format!("{}#3.{ordinal}", tag(3));
        assert_eq!(cell(totals, &row(0), "taken"), Some(&known(taken(3, u32::try_from(h).unwrap()))), "hour {h}: the slot's lowest identity is its first");
        for j in 0..TWINS {
            assert_eq!(cell(totals, &row(j + 1), "taken"), Some(&known(twin_factor(j) * i64::from(h))), "hour {h}: twin {j} is numbered by its identity");
            assert_eq!(cell(pairs, &format!("3.{}>{}", j + 1, j % 2), "dealt"), Some(&known(i64::from(h))), "hour {h}: twin {j}'s pair is numbered by its identity");
            assert_eq!(cell(pairs, &format!("{}>3.{}", j % 2, j + 1), "dealt"), Some(&known(twin_factor(j) * i64::from(h))), "hour {h}: twin {j}'s pair is numbered by its identity");
        }
    }
}

fn keys<C>(rows: &widget_data::model::Table<C>) -> Vec<&str> {
    rows.rows().iter().map(|row| row.key.as_str()).collect()
}

fn bar_name(model: &widget_models::bars::BarsModel, row_key: &str) -> String {
    let at = model.rows.position(&RowKey::from(row_key)).unwrap_or_else(|| panic!("no bar row {row_key}"));
    let col = model.rows.column(widget_models::bars::col::NAME).unwrap();
    model.rows.cell(at, col).text().and_then(|t| t.text()).map(|s| s.as_str().to_owned()).unwrap_or_default()
}

#[test]
fn the_butterfly_ranks_by_casualties_dealt_and_the_race_by_casualties_taken_support_unknown_attackers_and_show_departed_identities() {
    let totals = states(&casualty_totals::DATASET);
    for view in [&crate::casualties::BUTTERFLY, &crate::casualties::RACE] {
        assert_eq!((view.kind, view.title, view.group), ("casualties", "Casualties", "Army"), "the old app's kind, title and page");
        assert_eq!(view.hosted(), Ok(()), "{}", view.view);
    }
    assert_eq!((crate::casualties::BUTTERFLY.view, crate::casualties::BUTTERFLY.label, crate::casualties::RACE.view, crate::casualties::RACE.label), ("butterfly", "Butterfly", "race", "Race"));
    let Program::BarsAt(butterfly) = crate::casualties::BUTTERFLY.program else { panic!("the butterfly is BarsAt") };
    let Program::BarsAt(race) = crate::casualties::RACE.program else { panic!("the race is BarsAt") };
    let empty_beside = views::Beside::new(&[], &[]);

    let top = |view: &'static View| view.options([("top".to_owned(), OptionValue::Count(Some(3)))]).unwrap();
    let state = &totals[&10];
    let model = butterfly(&top(&crate::casualties::BUTTERFLY), state, &dataset::rows::population(state), &empty_beside, 10).unwrap();
    let mut by_dealt: Vec<(i128, String)> = (0..state.table.len())
        .filter_map(|i| Some((state.table.cell(i, state.table.column(casualty_totals::DEALT.key)?).value()?.measured()?.trunc(), state.table.rows()[i].key.as_str().to_owned())))
        .collect();
    by_dealt.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let expected: Vec<String> = by_dealt.into_iter().take(3).map(|(_, k)| k).collect();
    assert_eq!(keys(&model.rows)[..3], expected[..], "the countries that dealt the most casualties first, as the footer says");
    assert!(model.spec.0.top == Some(3) && keys(&model.rows).len() > 3, "the model holds every ranked country and the widget draws its Top, or more where an expanded plate has room");
    assert_eq!((model.spec.0.order, widget_data::frame::said(&model.spec.0.foot).as_str(), model.spec.0.ratio), (Some(widget_models::bars::Head::Right), "Top 3 By Casualties Dealt", Some((widget_models::bars::RatioTone::HigherIsBetter, views::chart::RATIO_DECIMALS))));
    let (left, right) = (model.rows.column(widget_models::bars::col::LEFT).unwrap(), model.rows.column(widget_models::bars::col::RIGHT).unwrap());
    assert_eq!(model.rows.cell(0, left).value().and_then(Value::measured), Some(Fixed::from(taken(0, 10))), "casualties taken on the left");
    assert_eq!(model.rows.cell(0, right).value().and_then(Value::measured), Some(Fixed::from(dealt(0, 10))), "casualties dealt on the right");

    let with_unknown = crate::casualties::BUTTERFLY
        .options([("includeUnknown".to_owned(), OptionValue::Toggle(true)), ("top".to_owned(), OptionValue::Count(Some(10)))])
        .unwrap();
    let model_u = butterfly(&with_unknown, state, &dataset::rows::population(state), &empty_beside, 10).unwrap();
    let four = model_u.rows.position(&RowKey::from(key(4).as_str())).unwrap();
    assert_eq!(model_u.rows.cell(four, left).value().and_then(Value::measured), Some(Fixed::from(taken(4, 10) + 40)), "including unknown attackers adds slot 4's unknown share (40) to casualties taken");

    let race_unknown = crate::casualties::RACE
        .options([("includeUnknown".to_owned(), OptionValue::Toggle(true)), ("top".to_owned(), OptionValue::Count(Some(10)))])
        .unwrap();
    let state_22 = &totals[&22];
    let race_22 = race(&race_unknown, state_22, &dataset::rows::population(state_22), &empty_beside, 22).unwrap();
    let val_col = race_22.rows.column(widget_models::bars::col::VALUE).unwrap();
    let w01_pos = race_22.rows.position(&RowKey::from(key(1).as_str())).unwrap();
    assert!(
        matches!(race_22.rows.cell(w01_pos, val_col).value(), Some(Value::NotRecorded(why)) if why.as_str() == UNKNOWN_NOT_RECORDED),
        "when unknown is unrecorded and includeUnknown is on, taken becomes not recorded"
    );

    let after_gap = &totals[&55];
    let population = dataset::rows::population(after_gap);
    let race_55 = race(&race_unknown, after_gap, &population, &empty_beside, 55).unwrap();
    let butterfly_55 = butterfly(&with_unknown, after_gap, &population, &empty_beside, 55).unwrap();
    for (model, column) in [(&race_55, val_col), (&butterfly_55, left)] {
        let row = model.rows.position(&RowKey::from(key(4).as_str())).unwrap();
        assert_eq!(
            at_least(Some(model.rows.cell(row, column))),
            Some((Fixed::from(taken(4, 55) + 80), casualty_totals::UNKNOWN_UNREAD.to_owned())),
            "the ongoing war has an exact counter, but unknown attackers were counted only outside the gap"
        );
    }

    let state_75 = &totals[&75];
    let colours = Arc::new([("W03#3".to_owned(), [30, 90, 160])].into());
    let all_75 = crate::casualties::BUTTERFLY.options([("top".to_owned(), OptionValue::Count(Some(20)))]).unwrap().with_country_colours(Some(colours));
    let model_75 = butterfly(&all_75, state_75, &dataset::rows::population(state_75), &empty_beside, 75).unwrap();
    let paint = model_75.rows.column(widget_models::bars::col::PAINT).unwrap();
    for key in ["W03#3", "W03#3@59"] {
        let row = model_75.rows.position(&RowKey::from(key)).unwrap();
        assert_eq!(model_75.rows.cell(row, paint).paint(), Some(widget_data::Paint::rgb([30, 90, 160])), "{key} uses the campaign colour");
    }
    assert_ne!(bar_name(&model_75, "W03#3"), bar_name(&model_75, "W03#3@59"), "live and departed W03 are disambiguated");
    assert!(bar_name(&model_75, "W03#3@59").contains("(to "), "departed W03 carries its departure date: {}", bar_name(&model_75, "W03#3@59"));

    let mut custom_table = widget_data::model::Table::new(casualty_totals::table_columns());
    let text = |s: &str| Cell::Text(widget_data::TextValue::from_option(Some(s), dataset::rows::reason("n")));
    custom_table
        .push(
            RowKey::from("KAA#0"),
            vec![text("KAA"), Cell::Empty, Cell::Empty, text("KAA"), known(100), known(9_000), known(0), Cell::Empty],
        )
        .unwrap();
    custom_table
        .push(
            RowKey::from("KBB#1"),
            vec![text("KBB"), Cell::Empty, Cell::Empty, text("KBB"), known(500), known(100), known(0), Cell::Empty],
        )
        .unwrap();
    custom_table
        .push(
            RowKey::from("KCC#2"),
            vec![text("KCC"), Cell::Empty, Cell::Empty, text("KCC"), known(300), known(0), known(1_000), Cell::Empty],
        )
        .unwrap();
    let custom = State::new(custom_table);
    let b_opts = crate::casualties::BUTTERFLY.options(Vec::new()).unwrap();
    let r_opts = crate::casualties::RACE.options(Vec::new()).unwrap();
    let b_rank = butterfly(&b_opts, &custom, &dataset::rows::population(&custom), &empty_beside, 10).unwrap();
    let r_rank = race(&r_opts, &custom, &dataset::rows::population(&custom), &empty_beside, 10).unwrap();
    assert_eq!(keys(&b_rank.rows), ["KAA#0", "KBB#1", "KCC#2"], "butterfly ranks by dealt (9,000 > 100 > 0), and a top list keeps KCC, which dealt none but took 300: either side holding something keeps a row");
    let mut fresh_table = widget_data::model::Table::new(casualty_totals::table_columns());
    for key in ["KAA#0", "KBB#1"] {
        fresh_table.push(RowKey::from(key), vec![text(key), Cell::Empty, Cell::Empty, text(key), known(0), known(0), known(0), Cell::Empty]).unwrap();
    }
    let fresh = State::new(fresh_table);
    let b_fresh = butterfly(&top(&crate::casualties::BUTTERFLY), &fresh, &dataset::rows::population(&fresh), &empty_beside, 10).unwrap();
    assert_eq!(keys(&b_fresh.rows), ["KAA#0", "KBB#1"], "when every country's recorded total is zero, as just after a load, the top list shows those zeros instead of nothing");
    let r_fresh = race(&top(&crate::casualties::RACE), &fresh, &dataset::rows::population(&fresh), &empty_beside, 10).unwrap();
    assert!(r_fresh.spec.0.empty.is_none() && keys(&r_fresh.rows).len() == 2 && r_fresh.spec.0.top == Some(3), "and so does the race, its Top kept for the widget to draw: {:?}", keys(&r_fresh.rows));
    assert_eq!(keys(&r_rank.rows), ["KBB#1", "KCC#2", "KAA#0"], "race ranks by taken (500 > 300 > 100)");
    let unknown = |view: &'static View| view.options([("includeUnknown".to_owned(), OptionValue::Toggle(true))]).unwrap();
    let b_unknown = butterfly(&unknown(&crate::casualties::BUTTERFLY), &custom, &dataset::rows::population(&custom), &empty_beside, 10).unwrap();
    let r_unknown = race(&unknown(&crate::casualties::RACE), &custom, &dataset::rows::population(&custom), &empty_beside, 10).unwrap();
    assert_eq!(keys(&b_unknown.rows), ["KAA#0", "KBB#1", "KCC#2"], "unknown attackers add to casualties taken, so the butterfly still ranks by dealt");
    assert_eq!((b_unknown.spec.0.order, widget_data::frame::said(&b_unknown.spec.0.foot).as_str()), (Some(widget_models::bars::Head::Right), "Top 10 By Casualties Dealt"), "the footer and the arrow name the dealt head the rows are ranked by");
    assert_eq!(keys(&r_unknown.rows), ["KBB#1", "KCC#2", "KAA#0"], "with unknown attackers shown the race still ranks by attributed taken");
    let value = r_unknown.rows.column(widget_models::bars::col::VALUE).unwrap();
    assert_eq!(r_unknown.rows.cell(1, value).value().and_then(Value::measured), Some(Fixed::from(1_300)), "and KCC's bar shows its taken with the unknown share added");
}

fn entry<'m>(model: &'m widget_models::heat::MatrixModel, row: &str, column: &str) -> &'m Entry {
    let at = model.rows.position(&RowKey::from(row)).unwrap_or_else(|| panic!("no matrix row {row}"));
    let entries = model.rows.get(at, model.rows.column("cells").unwrap()).unwrap().entries();
    match entries.binary_search_by(|(k, _)| (**k).cmp(column)) {
        Ok(i) => &entries[i].1,
        Err(_) => model.rows.get(at, model.rows.column("absent").unwrap()).unwrap().entry().unwrap(),
    }
}

fn margin_value(model: &widget_models::heat::MatrixModel, row: &str) -> Option<Value> {
    let at = model.rows.position(&RowKey::from(row))?;
    let col = model.rows.column("margin")?;
    model.rows.get(at, col)?.base().value().cloned()
}

fn head_name(model: &widget_models::heat::MatrixModel, row: &str) -> String {
    let at = model.rows.position(&RowKey::from(row)).unwrap_or_else(|| panic!("no matrix row {row}"));
    let col = model.rows.column("name").unwrap();
    model.rows.get(at, col).unwrap().base().text().and_then(|t| t.text()).map(|s| s.as_str().to_owned()).unwrap_or_default()
}

#[test]
fn the_matrix_shows_departed_identities_a_total_and_one_order_on_both_axes() {
    let view = &crate::casualties_between::MATRIX;
    assert_eq!((view.kind, view.view, view.title, view.label, view.group), ("casualties-between", "matrix", "Casualties Between Countries", "Matrix", "Army"));
    assert_eq!(view.hosted(), Ok(()));
    let Program::HeatMatrix(project) = view.program else { panic!("the matrix is a heat matrix") };
    let pairs = states(&casualty_pairs::DATASET);
    let beside_at = |_: i32| [];

    let sides_10 = beside_at(10);
    let beside_10 = views::Beside::new(view.beside(), &sides_10);
    let options = view.options([("top".to_owned(), OptionValue::Count(Some(4)))]).unwrap();
    let model = project(&options, &pairs[&10], &dataset::rows::population(&pairs[&10]), &beside_10, 10).unwrap();
    assert_eq!(model.spec.0.margin.as_ref().map(|m| &*m.header), Some("Total"));
    assert_eq!(entry(&model, &key(0), &key(1)), &Entry::Value(Value::known(Fixed::from(200))), "row dealt to column");
    assert_eq!(entry(&model, &key(1), &key(0)), &Entry::Value(Value::known(Fixed::from(100))));
    assert_eq!(margin_value(&model, &key(0)), Some(Value::known(Fixed::from(240))), "the Total is dealt across all opponents");
    let order = keys(&model.rows);
    assert_eq!(order, keys(&model.columns), "rows and columns share one order, so Self sits on the diagonal");
    let outside = (0..COUNT).map(key).find(|k| !order.contains(&k.as_str())).expect("a country beyond the top four");
    let following = view.options([("top".to_owned(), OptionValue::Count(Some(4))), ("follow".to_owned(), OptionValue::Country(Some(Arc::from(outside.split('#').next().unwrap()))))]).unwrap();
    let followed = project(&following, &pairs[&10], &dataset::rows::population(&pairs[&10]), &beside_10, 10).unwrap();
    assert_eq!(followed.spec.0.followed, Some(RowKey::from(outside.as_str())), "the matrix names its Always Show row, so the layout keeps it in sight");
    let dealt: Vec<i128> = order.iter().map(|k| margin_value(&model, k).and_then(|v| v.measured()).map_or(0, |v| v.trunc())).collect();
    assert!(dealt.windows(2).all(|w| w[0] >= w[1]), "most casualties dealt first: {order:?} {dealt:?}");
    let tips = widget_models::heat::cell_tips(&model, model.rows.position(&RowKey::from(key(0).as_str())).unwrap(), &key(1));
    assert!(tips.iter().any(|t| t.label.ends_with(&format!("\u{2192} {}", head_name(&model, &key(0)))) && t.value == widget_data::tooltip::TipValue::Figure("100".into())), "the hover gives the other direction too: {tips:?}");
    let manual = view.options([("top".to_owned(), OptionValue::Count(Some(4))), ("countryOrder".to_owned(), OptionValue::Rows(vec![Arc::from(order[2]), Arc::from(order[0])]))]).unwrap();
    let reordered = project(&manual, &pairs[&10], &dataset::rows::population(&pairs[&10]), &beside_10, 10).unwrap();
    assert_eq!(keys(&reordered.rows)[..2], [order[2], order[0]], "a saved manual order leads; the rest follow in rank");
    assert_eq!(keys(&reordered.rows), keys(&reordered.columns));

    let touching = view.options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from(tag(1).as_str())]))]).unwrap();
    let m_touch = project(&touching, &pairs[&10], &dataset::rows::population(&pairs[&10]), &beside_10, 10).unwrap();
    assert_eq!(keys(&m_touch.rows), [key(1)], "chosen countries are exactly the countries shown, so a removed one stays removed");
    assert_eq!(margin_value(&m_touch, &key(1)), margin_value(&model, &key(1)), "with anyone, the Total counts every opponent");

    let between = view
        .options([
            ("countries".to_owned(), OptionValue::Countries(vec![Arc::from(tag(0).as_str()), Arc::from(tag(1).as_str())])),
            ("between".to_owned(), OptionValue::Choice(Arc::from("between"))),
        ])
        .unwrap();
    let m_between = project(&between, &pairs[&10], &dataset::rows::population(&pairs[&10]), &beside_10, 10).unwrap();
    let mut bet_keys = keys(&m_between.rows);
    bet_keys.sort_unstable();
    assert_eq!(bet_keys, [key(0), key(1)], "between mode restricts axes to chosen countries");
    assert_eq!(entry(&m_between, &key(0), &key(1)), &Entry::Value(Value::known(Fixed::from(200))));
    assert_eq!(margin_value(&m_between, &key(0)), Some(Value::known(Fixed::from(200))), "only between them, the Total counts the shown countries alone");

    let sides_75 = beside_at(75);
    let beside_75 = views::Beside::new(view.beside(), &sides_75);
    let all_75 = view.options([("top".to_owned(), OptionValue::Count(Some(20)))]).unwrap();
    let m_75 = project(&all_75, &pairs[&75], &dataset::rows::population(&pairs[&75]), &beside_75, 75).unwrap();
    assert!(m_75.rows.position(&RowKey::from("W03#3")).is_some(), "live W03 is on the matrix axis");
    assert!(m_75.rows.position(&RowKey::from("W03#3@59")).is_some(), "departed W03 is on the matrix axis");
    assert_eq!(entry(&m_75, &key(2), "W03#3@59"), &Entry::Value(Value::known(Fixed::from(150))), "departed W03 keeps its pair with W02");
    assert_eq!(entry(&m_75, &key(1), "W03#3"), &Entry::Value(Value::known(Fixed::from(30))), "live W03 keeps its pair with W01");
    assert_ne!(head_name(&m_75, "W03#3"), head_name(&m_75, "W03#3@59"), "live and departed W03 labels are disambiguated");
    assert!(head_name(&m_75, "W03#3@59").contains("(to "), "departed label includes departure date: {}", head_name(&m_75, "W03#3@59"));

    let refused = &pairs[&101];
    assert!(project(&options, refused, &dataset::rows::population(refused), &beside_10, 101).unwrap_err().to_string().starts_with("Casualties between countries are"));
}

#[test]
fn by_opponent_shows_live_and_departed_opponents() {
    let view = &crate::casualties_between::OPPONENTS;
    assert_eq!((view.kind, view.view, view.label, view.family), ("casualties-between", "opponents", "By Opponent", views::Family::Bars));
    assert_eq!(view.hosted(), Ok(()));
    assert!(view.unbound(&view.options(Vec::new()).unwrap()).is_some(), "the view asks for a country first");
    let Program::BarsAt(project) = view.program else { panic!("by opponent is bars") };
    let pairs = states(&casualty_pairs::DATASET);
    let empty_beside = views::Beside::new(&[], &[]);
    let chosen = |slot: u32| view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from(tag(slot).as_str()))))]).unwrap();

    let state = &pairs[&10];
    let model = project(&chosen(0), state, &dataset::rows::population(state), &empty_beside, 10).unwrap();
    assert_eq!(keys(&model.rows), [key(1), key(2)], "the opponent with the most casualties both ways first");
    let (left, right) = (model.rows.column(widget_models::bars::col::LEFT).unwrap(), model.rows.column(widget_models::bars::col::RIGHT).unwrap());
    assert_eq!(model.rows.cell(0, left).value().and_then(Value::measured), Some(Fixed::from(100)), "taken from them on the left");
    assert_eq!(model.rows.cell(0, right).value().and_then(Value::measured), Some(Fixed::from(200)), "dealt to them on the right");
    assert_eq!(
        model.spec.0.caption.as_ref().and_then(|c| c.text()).map(|s| s.as_str()),
        Some("Dealt in total: 240"),
        "caption shows subject's total dealt"
    );
    assert_eq!(project(&chosen(7), state, &dataset::rows::population(state), &empty_beside, 10).unwrap().spec.0.empty.as_ref().map(|e| e.label()), Some(crate::casualties_between::NO_OPPONENT), "a country never at war says so, as a fact and not as an unread one");

    let state_75 = &pairs[&75];
    let w02_opponents = project(&chosen(2), state_75, &dataset::rows::population(state_75), &empty_beside, 75).unwrap();
    assert_eq!(keys(&w02_opponents.rows), ["W03#3@59", "W00#0"], "W02 sees its departed opponent W03#3@59, and W00, whose war with it ended before the gap");
    let w03_opponents = project(&chosen(3), state_75, &dataset::rows::population(state_75), &empty_beside, 75).unwrap();
    assert_eq!(keys(&w03_opponents.rows), [key(1)], "live W03 sees only its own opponent W01, not the former holder's W02");

    let refused = &pairs[&101];
    assert!(project(&chosen(0), refused, &dataset::rows::population(refused), &empty_beside, 101).unwrap_err().to_string().starts_with("Casualties between countries are"));
}

fn text_cell(s: &str) -> Cell {
    Cell::Text(widget_data::TextValue::Known(widget_data::Text::new(s).unwrap()))
}

fn table_of(columns: &[dataset::ColumnSpec], rows: Vec<(String, Vec<Cell>)>) -> State {
    let mut t = widget_data::model::Table::new(columns.iter().map(|c| widget_data::model::Column::new(c.key, c.label)).collect());
    for (k, cells) in rows {
        t.push(RowKey::new(k), cells).unwrap();
    }
    State::new(t)
}

#[test]
fn a_pair_fought_in_two_wars_drills_by_war_and_one_war_is_named_in_its_hover() {
    let view = &crate::casualties_between::MATRIX;
    let Program::HeatMatrix(project) = view.program else { panic!("the matrix is a heat matrix") };
    let pairs = states(&casualty_pairs::DATASET);
    let (a, b) = (key(0), key(1));
    let named = "60765687.0";
    let own = "own:60771605.0";
    let row = |owner: &str, part: Option<&str>, parent: Option<&str>, name: &str, v: i64| {
        let cells = vec![
            text_cell(owner),
            part.map_or(Cell::Empty, text_cell),
            parent.map_or(Cell::Empty, text_cell),
            if name.is_empty() { Cell::Empty } else { text_cell(name) },
            Cell::Empty,
            Cell::Empty,
            Cell::Value(Value::known(Fixed::from(v))),
            Cell::Empty,
            Cell::Empty,
        ];
        (format!("{owner}/{}/{}", parent.unwrap_or(""), part.unwrap_or("")), cells)
    };
    let breakdown = table_of(&crate::casualty_breakdown::COLUMNS, vec![
        row(&b, None, None, "B", 200),
        row(&b, Some(named), None, "Spanish Civil War", 120),
        row(&b, Some(&a), Some(named), "Alpha", 120),
        row(&b, Some(own), None, "War With Alpha", 80),
        row(&b, Some(&a), Some(own), "Alpha", 80),
        row(&a, None, None, "A", 100),
        row(&a, Some(named), None, "Spanish Civil War", 100),
        row(&a, Some(&b), Some(named), "Beta", 100),
    ]);
    let sides = [Side::Without("no names".into()), Side::Read(Arc::new(breakdown))];
    let beside = views::Beside::new(view.beside(), &sides);
    let options = view.options([("top".to_owned(), OptionValue::Count(Some(4)))]).unwrap();
    let model = project(&options, &pairs[&10], &dataset::rows::population(&pairs[&10]), &beside, 10).unwrap();
    let at = |r: &str| model.rows.position(&RowKey::from(r)).unwrap();
    let parts = model.rows.get(at(&a), model.rows.column("parts").unwrap()).unwrap().parts();
    let wars = parts.iter().find(|(c, _)| **c == *b).map(|(_, p)| p.iter().map(|p| (p.name.text().unwrap().as_str().to_owned(), p.value.clone())).collect::<Vec<_>>());
    assert_eq!(wars, Some(vec![("Spanish Civil War".to_owned(), Value::known(Fixed::from(120))), ("War With Alpha".to_owned(), Value::known(Fixed::from(80)))]), "two wars drill, largest first, each named by the casualty dataset");
    let tips = widget_models::heat::cell_tips(&model, at(&b), &a);
    assert!(tips.iter().any(|t| t.label == "War" && t.value == widget_data::tooltip::TipValue::Text("Spanish Civil War".into())), "one war names itself in the hover and does not drill: {tips:?}");
    assert!(model.rows.get(at(&b), model.rows.column("parts").unwrap()).unwrap().parts().is_empty());
}
