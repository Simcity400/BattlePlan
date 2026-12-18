use super::*;
use crate::{carmy, ctheatre, cunit};
use engine_native_parts::{carmy_group, ctheater_group};
use engine_native_memory::memory::SliceMemory;

const ARMY: usize = 0x1000;
const GROUP: usize = 0x2000;
const THEATRE_PTR: usize = 0x3000;
const THEATER_GROUP_PTR: usize = 0x3100;
const LEADER_PTR: usize = 0x3200;
const D1: usize = 0x4000;
const D2: usize = 0x5000;
const D3: usize = 0x6000;
const MEMBERS: usize = 0x7000;
const CHILDREN: usize = 0x7100;
const REGULAR_ROSTER: usize = 0x7200;
const ARMY_ROSTER: usize = 0x7300;

fn p32(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}
fn p64(bytes: &mut [u8], at: usize, value: u64) {
    bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
}
fn vector(bytes: &mut [u8], at: usize, data: usize, count: u32) {
    p64(bytes, at, data as u64);
    p32(bytes, at + 8, count);
    p32(bytes, at + 12, count);
}
fn handle(id: u32, kind: u32) -> u64 {
    (u64::from(id) << 32) | u64::from(kind)
}
fn division(bytes: &mut [u8], at: usize, id: u32, group: usize) {
    p64(bytes, at, carmy::VTABLE_RVA.0 as u64);
    p64(
        bytes,
        at + carmy::SECONDARY_BASE,
        carmy::SECONDARY_VTABLE_RVA.0 as u64,
    );
    p64(bytes, at + cunit::HANDLE, handle(id, 4713));
    p64(bytes, at + carmy::ORDERS_GROUP, group as u64);
}

fn fixture() -> Vec<u8> {
    let mut bytes = vec![0; 0x9000];
    p64(&mut bytes, THEATRE_PTR, ctheatre::VTABLE_RVA.0 as u64);
    vector(
        &mut bytes,
        THEATRE_PTR + ctheatre::ORDERS_GROUP_DATA,
        REGULAR_ROSTER,
        1,
    );
    vector(
        &mut bytes,
        THEATRE_PTR + ctheatre::ARMY_GROUP_DATA,
        ARMY_ROSTER,
        1,
    );
    p64(&mut bytes, REGULAR_ROSTER, ARMY as u64);
    p64(&mut bytes, ARMY_ROSTER, GROUP as u64);
    p64(
        &mut bytes,
        THEATRE_PTR + 8,
        handle(2, ctheatre::REFERENCE_TYPE),
    );
    p64(
        &mut bytes,
        THEATER_GROUP_PTR,
        ctheater_group::VTABLE_RVA.0 as u64,
    );
    p64(
        &mut bytes,
        THEATER_GROUP_PTR + 8,
        handle(45, ctheater_group::REFERENCE_TYPE),
    );
    p64(
        &mut bytes,
        LEADER_PTR,
        crate::carmy_leader::VTABLE_RVA.0 as u64,
    );
    p64(&mut bytes, LEADER_PTR + 8, handle(279, 4713));

    p64(&mut bytes, GROUP, carmy_group::VTABLE_RVA.0 as u64);
    p64(&mut bytes, GROUP + HANDLE, handle(431, REFERENCE_TYPE));
    bytes[GROUP + IS_ARMY_GROUP] = 1;
    bytes[GROUP + MOTORIZATION_LEVEL] = 3;
    p32(&mut bytes, GROUP + COUNTRY, 7);
    p64(&mut bytes, GROUP + THEATRE, THEATRE_PTR as u64);
    p64(&mut bytes, GROUP + THEATER_GROUP, THEATER_GROUP_PTR as u64);
    vector(&mut bytes, GROUP + MEMBER_DATA, MEMBERS, 0);
    vector(&mut bytes, GROUP + carmy_group::MEMBER_DATA, CHILDREN, 1);
    p64(&mut bytes, CHILDREN, ARMY as u64);

    p64(&mut bytes, ARMY, VTABLE_RVA.0 as u64);
    p64(&mut bytes, ARMY + HANDLE, handle(57, REFERENCE_TYPE));
    p32(&mut bytes, ARMY + COUNTRY, 7);
    p64(&mut bytes, ARMY + THEATRE, THEATRE_PTR as u64);
    p64(&mut bytes, ARMY + THEATER_GROUP, THEATER_GROUP_PTR as u64);
    p64(&mut bytes, ARMY + PARENT, GROUP as u64);
    p64(&mut bytes, ARMY + LEADER, LEADER_PTR as u64);
    p64(
        &mut bytes,
        ARMY + HQ_PROVIDER,
        (D1 + corders_group_member::HOST_OFFSET) as u64,
    );
    vector(&mut bytes, ARMY + MEMBER_DATA, MEMBERS, 2);
    p64(
        &mut bytes,
        MEMBERS,
        (D1 + corders_group_member::HOST_OFFSET) as u64,
    );
    p64(
        &mut bytes,
        MEMBERS + 8,
        (D2 + corders_group_member::HOST_OFFSET) as u64,
    );
    division(&mut bytes, D1, 12456, ARMY);
    division(&mut bytes, D2, 14578, ARMY);
    division(&mut bytes, D3, 20427, 0);
    bytes
}

fn roots() -> [Root; 2] {
    [
        Root {
            pointer: ARMY,
            handle: handle(57, REFERENCE_TYPE),
            country: 7,
        },
        Root {
            pointer: GROUP,
            handle: handle(431, REFERENCE_TYPE),
            country: 7,
        },
    ]
}

fn run(
    bytes: &[u8],
    capacity: [usize; 3],
) -> (
    OrderOfBattleWalk,
    Vec<GroupRow>,
    Vec<MemberRow>,
    Vec<ChildRow>,
) {
    run_memory(&SliceMemory { base: 0, bytes }, capacity, 2)
}

fn run_memory(
    memory: &impl Memory,
    capacity: [usize; 3],
    scratch_capacity: usize,
) -> (
    OrderOfBattleWalk,
    Vec<GroupRow>,
    Vec<MemberRow>,
    Vec<ChildRow>,
) {
    let mut groups = vec![GroupRow::default(); capacity[0]];
    let mut members = vec![MemberRow::default(); capacity[1]];
    let mut children = vec![ChildRow::default(); capacity[2]];
    let mut roster_scratch = vec![RosterEntry::default(); scratch_capacity];
    let walk = walk_order_of_battle(
        memory,
        0,
        &roots(),
        &mut OrderOfBattle {
            groups: &mut groups,
            members: &mut members,
            children: &mut children,
            roster_scratch: &mut roster_scratch,
        },
    );
    (walk, groups, members, children)
}

#[test]
fn identity_membership_and_child_vectors_keep_native_order_and_null_pointers() {
    let bytes = fixture();
    let (walk, groups, members, children) = run(&bytes, [4, 4, 4]);
    assert_eq!(walk.groups, Outcome::Rows { len: 2 });
    assert_eq!(walk.members, Outcome::Rows { len: 2 });
    assert_eq!(walk.children, Outcome::Rows { len: 1 });
    assert_eq!(
        groups[0],
        GroupRow {
            handle: handle(57, REFERENCE_TYPE),
            country: 7,
            is_army_group: 0,
            motorization_level: 0,
            theatre: handle(2, ctheatre::REFERENCE_TYPE),
            theatre_ordinal: Some(0),
            theater_group: handle(45, ctheater_group::REFERENCE_TYPE),
            parent: handle(431, REFERENCE_TYPE),
            leader: handle(279, 4713),
            hq_provider: handle(12456, 4713),
            pointer: ARMY,
            name_start: 0,
            name_len: 0,
            name_known: false,
        }
    );
    assert_eq!(
        groups[1],
        GroupRow {
            handle: handle(431, REFERENCE_TYPE),
            country: 7,
            is_army_group: 1,
            motorization_level: 3,
            theatre: handle(2, ctheatre::REFERENCE_TYPE),
            theatre_ordinal: Some(0),
            theater_group: handle(45, ctheater_group::REFERENCE_TYPE),
            parent: 0,
            leader: 0,
            hq_provider: 0,
            pointer: GROUP,
            name_start: 0,
            name_len: 0,
            name_known: false,
        }
    );
    assert_eq!(
        &members[..2],
        &[
            MemberRow {
                group: handle(57, REFERENCE_TYPE),
                ordinal: 0,
                unit: handle(12456, 4713),
            },
            MemberRow {
                group: handle(57, REFERENCE_TYPE),
                ordinal: 1,
                unit: handle(14578, 4713),
            },
        ]
    );
    assert_eq!(
        children[0],
        ChildRow {
            group: handle(431, REFERENCE_TYPE),
            ordinal: 0,
            child: handle(57, REFERENCE_TYPE),
        }
    );
}

#[test]
fn a_member_that_is_not_an_authenticated_unit_fails_every_table() {
    let mut bytes = fixture();
    p64(&mut bytes, MEMBERS, (D3 + 1) as u64);
    let (walk, ..) = run(&bytes, [4, 4, 4]);
    assert!(matches!(walk.members, Outcome::Unavailable { .. }));
    assert!(matches!(walk.groups, Outcome::Unavailable { .. }));

    let mut bytes = fixture();
    p32(&mut bytes, D2 + 8, 13);
    let (walk, ..) = run(&bytes, [4, 4, 4]);
    assert_eq!(
        walk.members,
        Outcome::Unavailable {
            reason: "orders group member host is not a class-zero army"
        }
    );
    assert!(matches!(walk.groups, Outcome::Unavailable { .. }));

    let mut bytes = fixture();
    p64(&mut bytes, D2 + carmy::ORDERS_GROUP, GROUP as u64);
    let (walk, ..) = run(&bytes, [4, 4, 4]);
    assert_eq!(
        walk.members,
        Outcome::Unavailable {
            reason: "orders group member does not point back at its group"
        }
    );

    let mut bytes = fixture();
    p64(&mut bytes, MEMBERS + 8, 0);
    let (walk, ..) = run(&bytes, [4, 4, 4]);
    assert_eq!(
        walk.members,
        Outcome::Unavailable {
            reason: "orders group vector entry unreadable or null"
        }
    );
}

#[test]
fn theatre_ordinals_follow_raw_roster_order_and_preserve_absence() {
    let mut bytes = fixture();
    bytes[GROUP + IS_ARMY_GROUP] = 0;
    p64(&mut bytes, GROUP, VTABLE_RVA.0 as u64);
    p64(&mut bytes, ARMY + PARENT, 0);
    vector(
        &mut bytes,
        THEATRE_PTR + ctheatre::ORDERS_GROUP_DATA,
        REGULAR_ROSTER,
        2,
    );
    vector(&mut bytes, THEATRE_PTR + ctheatre::ARMY_GROUP_DATA, 0, 0);
    p64(&mut bytes, REGULAR_ROSTER, GROUP as u64);
    p64(&mut bytes, REGULAR_ROSTER + 8, ARMY as u64);
    let (walk, groups, ..) = run(&bytes, [4, 4, 4]);
    assert_eq!(walk.groups, Outcome::Rows { len: 2 });
    assert_eq!(groups[0].theatre_ordinal, Some(1));
    assert_eq!(groups[1].theatre_ordinal, Some(0));

    vector(
        &mut bytes,
        THEATRE_PTR + ctheatre::ORDERS_GROUP_DATA,
        REGULAR_ROSTER,
        1,
    );
    let (walk, groups, ..) = run(&bytes, [4, 4, 4]);
    assert_eq!(walk.groups, Outcome::Rows { len: 2 });
    assert_eq!(groups[0].theatre_ordinal, None);
    assert_eq!(groups[1].theatre_ordinal, Some(0));

    p64(&mut bytes, ARMY + THEATRE, 0);
    let (walk, groups, ..) = run(&bytes, [4, 4, 4]);
    assert_eq!(walk.groups, Outcome::Rows { len: 2 });
    assert_eq!(groups[0].theatre, 0);
    assert_eq!(groups[0].theatre_ordinal, None);
}

#[test]
fn theatre_rosters_reject_wrong_subtype_backlink_duplicates_and_unknown_roots() {
    for (pointer, expected) in [
        (GROUP, "theatre roster group subtype mismatch"),
        (D3, "theatre roster group absent from census"),
    ] {
        let mut bytes = fixture();
        p64(&mut bytes, REGULAR_ROSTER, pointer as u64);
        let (walk, ..) = run(&bytes, [4, 4, 4]);
        assert_eq!(walk.groups, Outcome::Unavailable { reason: expected });
    }
    let mut bytes = fixture();
    p64(&mut bytes, ARMY + THEATRE, 0);
    vector(
        &mut bytes,
        THEATRE_PTR + ctheatre::ARMY_GROUP_DATA,
        ARMY_ROSTER,
        2,
    );
    p64(&mut bytes, ARMY_ROSTER + 8, ARMY as u64);
    let (walk, ..) = run(&bytes, [4, 4, 4]);
    assert_eq!(
        walk.groups,
        Outcome::Unavailable {
            reason: "theatre roster group backlink mismatch"
        }
    );

    let mut bytes = fixture();
    vector(
        &mut bytes,
        THEATRE_PTR + ctheatre::ORDERS_GROUP_DATA,
        REGULAR_ROSTER,
        2,
    );
    p64(&mut bytes, REGULAR_ROSTER + 8, ARMY as u64);
    let (walk, ..) = run(&bytes, [4, 4, 4]);
    assert_eq!(
        walk.groups,
        Outcome::Unavailable {
            reason: "duplicate group in theatre roster"
        }
    );

    let mut bytes = fixture();
    bytes[GROUP + IS_ARMY_GROUP] = 0;
    p64(&mut bytes, GROUP, VTABLE_RVA.0 as u64);
    p64(&mut bytes, ARMY + PARENT, 0);
    let (walk, ..) = run(&bytes, [4, 4, 4]);
    assert_eq!(
        walk.groups,
        Outcome::Unavailable {
            reason: "theatre roster group subtype mismatch"
        }
    );
}

#[test]
fn referenced_objects_are_authenticated_and_primary_country_is_retained() {
    for (offset, value) in [
        (THEATRE_PTR, 7_u64),
        (THEATER_GROUP_PTR, 1),
        (LEADER_PTR, 1),
    ] {
        let mut bytes = fixture();
        p64(&mut bytes, offset, value);
        let (walk, ..) = run(&bytes, [4, 4, 4]);
        assert!(
            matches!(walk.groups, Outcome::Unavailable { .. }),
            "{offset:#x}"
        );
    }
    let mut bytes = fixture();
    bytes[GROUP + IS_ARMY_GROUP] = 0;
    let (walk, ..) = run(&bytes, [4, 4, 4]);
    assert_eq!(
        walk.groups,
        Outcome::Unavailable {
            reason: "orders group parent is not an army group"
        }
    );
    let mut bytes = fixture();
    p32(&mut bytes, ARMY + COUNTRY, 9);
    let (walk, groups, ..) = run(&bytes, [4, 4, 4]);
    assert_eq!(walk.groups, Outcome::Rows { len: 2 });
    assert_eq!(groups[0].country, 7);
}

#[test]
fn an_empty_census_is_an_empty_order_of_battle() {
    let bytes = fixture();
    let mut groups = vec![GroupRow::default(); 2];
    let mut members = vec![MemberRow::default(); 2];
    let mut children = vec![ChildRow::default(); 2];
    let mut roster_scratch = vec![RosterEntry::default(); 2];
    let walk = walk_order_of_battle(
        &SliceMemory {
            base: 0,
            bytes: &bytes,
        },
        0,
        &[],
        &mut OrderOfBattle {
            groups: &mut groups,
            members: &mut members,
            children: &mut children,
            roster_scratch: &mut roster_scratch,
        },
    );
    assert_eq!(walk.groups, Outcome::Rows { len: 0 });
    assert_eq!(walk.members, Outcome::Rows { len: 0 });
    assert_eq!(walk.children, Outcome::Rows { len: 0 });
}
