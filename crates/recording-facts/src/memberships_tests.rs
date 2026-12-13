use std::collections::HashMap;
use std::sync::Arc;

use dataset::tenures::{Tenure, Tenures};
use replay_data::rows::GroupSpanRow as Span;

use crate::memberships::{Counted, Memberships, NO_MEMBERS_HOUR, NO_MEMBERS_YET, Of, RunSpans, UNAVAILABLE, UNNAMED_FACTION, UNRECORDED_EVER, UNRECORDED_HOUR};

fn key(kind: u8, group: u32, value: u32) -> u128 {
    u128::from(kind) << 96 | u128::from(group) << 64 | u128::from(value) << 32
}

fn tenure(slot: u32, tag: &str, first: i32, last: i32) -> Tenure {
    Tenure { slot, tag: Arc::from(tag), first, last }
}

fn tags(members: Result<Vec<Arc<str>>, String>) -> Result<Vec<String>, String> {
    members.map(|list| list.iter().map(|tag| tag.to_string()).collect())
}

fn campaign() -> Memberships {
    let holders = Tenures::new(vec![tenure(1, "GER", 0, 99), tenure(2, "ITA", 0, 99), tenure(3, "JAP", 0, 99), tenure(4, "ENG", 0, 99), tenure(5, "FRA", 0, 59), tenure(5, "VIC", 60, 99)]);
    let before = RunSpans {
        first: 0,
        last: 39,
        spans: vec![
            (key(Span::MEMBER, Span::HUMANS, 1), 0, 39),
            (key(Span::PRESENT, 7, 0), 0, 39),
            (key(Span::NAME, 7, 70), 0, 39),
            (key(Span::MEMBER, 7, 1), 0, 39),
            (key(Span::MEMBER, 7, 2), 20, 39),
            (key(Span::WAR, 1, 4), 10, 39),
            (key(Span::MEMBER, 8, 4), 0, 39),
            (key(Span::MEMBER, 8, 5), 0, 39),
        ],
        factions: HashMap::from([(7, 900), (8, 901)]),
        names: HashMap::from([(70, Some("Axis".to_owned()))]),
    };
    let loaded = RunSpans {
        first: 40,
        last: 99,
        spans: vec![
            (key(Span::MEMBER, Span::HUMANS, 4), 40, 99),
            (key(Span::PRESENT, 3, 0), 40, 99),
            (key(Span::MEMBER, 3, 1), 40, 99),
            (key(Span::MEMBER, 3, 3), 70, 99),
            (key(Span::WAR, 4, 1), 40, 99),
            (key(Span::WAR, 3, 4), 80, 99),
            (key(Span::MEMBER, 8, 4), 40, 99),
            (key(Span::MEMBER, 8, 5), 40, 59),
            (key(Span::UNOBSERVED, Span::FACTIONS, 0), 90, 92),
        ],
        factions: HashMap::from([(3, 900), (8, 901)]),
        names: HashMap::new(),
    };
    Memberships::assemble(&[before, loaded], &holders)
}

fn duplicate_tags() -> Memberships {
    let holders = Tenures::new(vec![
        tenure(4, "ENG", 0, 99),
        tenure(7, "ZZB", 0, 99),
        tenure(8, "ZZB", 10, 59),
        tenure(8, "NEW", 70, 99),
        tenure(9, "JAP", 0, 99),
        tenure(10, "ZZB", 71, 71),
    ]);
    let run = RunSpans {
        first: 0,
        last: 99,
        spans: vec![
            (key(Span::MEMBER, Span::HUMANS, 7), 0, 99),
            (key(Span::MEMBER, Span::HUMANS, 8), 10, 25),
            (key(Span::MEMBER, 1, 7), 0, 99),
            (key(Span::MEMBER, 1, 8), 15, 25),
            (key(Span::WAR, 4, 8), 12, 20),
            (key(Span::WAR, 7, 9), 14, 30),
            (key(Span::WAR, 8, 9), 70, 99),
        ],
        factions: HashMap::from([(1, 900)]),
        names: HashMap::new(),
    };
    Memberships::assemble(&[run], &holders)
}

#[test]
fn a_faction_s_members_are_dated_across_a_change_of_members_and_across_a_load() {
    let held = campaign();
    let axis = Of::Faction(900);
    assert_eq!(tags(held.members(axis, Counted::AtHour, 10)), Ok(vec!["GER".to_owned()]), "before Italy joins");
    assert_eq!(tags(held.members(axis, Counted::AtHour, 25)), Ok(vec!["GER".to_owned(), "ITA".to_owned()]), "after Italy joins");
    assert_eq!(tags(held.members(axis, Counted::AtHour, 45)), Ok(vec!["GER".to_owned()]), "after the load the faction keeps its id under another number, and Italy is gone");
    assert_eq!(tags(held.members(axis, Counted::AtHour, 75)), Ok(vec!["GER".to_owned(), "JAP".to_owned()]), "Japan joins after the load");
    assert_eq!(tags(held.members(axis, Counted::AtHour, 91)), Err(UNRECORDED_HOUR.to_owned()), "factions unobserved");
    assert_eq!(held.faction_name(900, 75), "Axis", "the last recorded name holds after the load");
    assert_eq!(held.faction_name(901, 5), UNNAMED_FACTION);
    assert_eq!(held.factions().collect::<Vec<_>>(), [900, 901]);

    let held = duplicate_tags();
    assert_eq!(tags(held.members(axis, Counted::AtHour, 9)), Ok(vec!["ZZB".to_owned()]));
    assert_eq!(tags(held.members(axis, Counted::AtHour, 10)), Ok(vec!["ZZB#7".to_owned()]), "even a nonmember can hold the same tag");
    assert_eq!(tags(held.members(axis, Counted::AtHour, 15)), Ok(vec!["ZZB#7".to_owned(), "ZZB#8".to_owned()]));
    assert_eq!(tags(held.members(axis, Counted::AtHour, 60)), Ok(vec!["ZZB".to_owned()]), "the current holder is unambiguous again");
    assert_eq!(tags(held.members(axis, Counted::AtHour, 71)), Ok(vec!["ZZB#7".to_owned()]), "a later overlap lasts just one hour");
    assert_eq!(tags(held.members(axis, Counted::AtHour, 72)), Ok(vec!["ZZB".to_owned()]));
}

#[test]
fn anyone_ever_counts_each_member_that_had_joined_by_the_hour_under_the_tag_it_holds_then() {
    let held = campaign();
    let allies = Of::Faction(901);
    assert_eq!(tags(held.members(allies, Counted::AtHour, 65)), Ok(vec!["ENG".to_owned()]), "France left at hour 59");
    assert_eq!(tags(held.members(allies, Counted::Ever, 65)), Ok(vec!["ENG".to_owned(), "VIC".to_owned()]), "France's slot is held by Vichy at hour 65");
    assert_eq!(tags(held.members(Of::Faction(900), Counted::Ever, 50)), Ok(vec!["GER".to_owned(), "ITA".to_owned()]), "Italy had joined before the load");
    assert_eq!(tags(held.members(Of::Faction(900), Counted::Ever, 95)), Err(UNRECORDED_EVER.to_owned()), "from the first unrecorded hour on, Anyone ever is not known, as in the old app");

    let held = duplicate_tags();
    for group in [Of::Humans, Of::Faction(900)] {
        assert_eq!(tags(held.members(group, Counted::Ever, 75)), Ok(vec!["ZZB#7".to_owned(), "ZZB#8".to_owned()]), "a later occupant of a vacant slot never joined");
    }
    assert_eq!(tags(held.members(Of::War("ZZB#8"), Counted::Ever, 75)), Ok(vec!["ENG".to_owned()]));
    assert_eq!(tags(held.members(Of::War("ZZB"), Counted::Ever, 75)), Ok(vec!["JAP".to_owned()]), "the sole remaining holder had a different enemy");
    assert_eq!(tags(held.members(Of::War("ENG"), Counted::Ever, 75)), Ok(vec!["ZZB#8".to_owned()]));
}

#[test]
fn human_players_and_a_war_s_enemies_are_read_at_the_hour() {
    let held = campaign();
    assert_eq!(tags(held.members(Of::Humans, Counted::AtHour, 5)), Ok(vec!["GER".to_owned()]));
    assert_eq!(tags(held.members(Of::Humans, Counted::AtHour, 60)), Ok(vec!["ENG".to_owned()]), "after the load another country is played");
    assert_eq!(tags(held.members(Of::War("GER"), Counted::AtHour, 5)), Err(NO_MEMBERS_HOUR.to_owned()));
    assert_eq!(tags(held.members(Of::War("GER"), Counted::AtHour, 20)), Ok(vec!["ENG".to_owned()]));
    assert_eq!(tags(held.members(Of::War("ENG"), Counted::AtHour, 85)), Ok(vec!["GER".to_owned(), "JAP".to_owned()]), "a war joined from either side");
    assert_eq!(tags(held.members(Of::War("ITA"), Counted::Ever, 5)), Err(NO_MEMBERS_YET.to_owned()));
    assert_eq!(tags(held.members(Of::Faction(5), Counted::AtHour, 5)), Err(UNAVAILABLE.to_owned()), "a faction the recording never held");

    let held = duplicate_tags();
    assert_eq!(tags(held.members(Of::War("ZZB#8"), Counted::AtHour, 15)), Ok(vec!["ENG".to_owned()]));
    assert_eq!(tags(held.members(Of::War("ZZB#7"), Counted::AtHour, 15)), Ok(vec!["JAP".to_owned()]));
    assert_eq!(tags(held.members(Of::War("ENG"), Counted::AtHour, 15)), Ok(vec!["ZZB#8".to_owned()]));
    assert_eq!(tags(held.members(Of::Humans, Counted::AtHour, 15)), Ok(vec!["ZZB#7".to_owned(), "ZZB#8".to_owned()]));
    assert_eq!(tags(held.members(Of::War("ZZB#8"), Counted::AtHour, 75)), Err(NO_MEMBERS_HOUR.to_owned()));
    assert!(held.members(Of::War("ZZB"), Counted::AtHour, 15).unwrap_err().contains("ZZB"));
}

#[test]
fn unknown_holders_make_every_group_unavailable_with_the_reason() {
    let held = Memberships::assemble(&[], &Tenures::unavailable("holders were not read"));
    assert_eq!(tags(held.members(Of::Humans, Counted::AtHour, 0)), Err("Country groups are not known: holders were not read".to_owned()));
}

#[test]
fn valid_range_spans_between_membership_transitions() {
    let held = campaign();
    let (lo, hi) = held.valid_range(20);
    assert!(lo <= 20 && 20 <= hi, "valid_range contains the queried hour: ({lo}, {hi})");
    assert!(hi > lo, "quiet periods span multiple hours instead of invalidating every hour: ({lo}, {hi})");
    let at_20 = tags(held.members(Of::Faction(900), Counted::AtHour, 20));
    for hour in lo..=hi {
        assert_eq!(tags(held.members(Of::Faction(900), Counted::AtHour, hour)), at_20, "faction membership is constant across valid_range at hour {hour}");
    }
}
