use super::*;
use crate::flag_changes::{Counts, Watches};
use std::cell::RefCell;

struct Calls<'a> {
    bytes: &'a [u8],
    calls: RefCell<Vec<usize>>,
}

impl Memory for Calls<'_> {
    fn copy(&self, address: usize, output: &mut [u8]) -> bool {
        self.calls.borrow_mut().push(address);
        SliceMemory {
            base: 0,
            bytes: self.bytes,
        }
        .copy(address, output)
    }
}

const MANAGERS: [usize; 5] = [
    0xa000,
    0xa100,
    0xa200,
    0x6000 + ccharacter::FLAGS,
    0x6200 + ccharacter::FLAGS,
];
fn row(scope: usize) -> usize {
    0xb000 + scope * cscript_flag::STRIDE
}


struct Hour {
    outcome: Outcome,
    rows: Vec<ScopedFlag>,
    counts: Counts,
    manager_reads: usize,
}

fn walk(bytes: &[u8], store: &mut FlagStore, watches: &Watches) -> Hour {
    walk_with(bytes, store, watches).0
}

fn walk_with(bytes: &[u8], store: &mut FlagStore, watches: &Watches) -> (Hour, usize) {
    let memory = Calls {
        bytes,
        calls: RefCell::default(),
    };
    let mut rows = Vec::new();
    let mut scratch = Vec::new();
    let outcome = walk_flags(
        &memory,
        BASE,
        GAME,
        &mut rows,
        &mut scratch,
        Some(FlagReuse::begin(store, watches)),
    );
    rows.truncate(outcome.len());
    let calls = memory.calls.into_inner();
    let scope_reads = calls
        .iter()
        .filter(|&&address| {
            [
                cgame_state::GLOBAL_FLAGS,
                cgame_state::STATES,
                cgame_state::CHARACTER_MANAGER,
            ]
            .iter()
            .any(|&offset| address == GAME + offset)
                || (0x2200..0x2300).contains(&address)
                || (0x5000..0xc000).contains(&address)
        })
        .count();
    let manager_reads = calls
        .into_iter()
        .filter(|&address| {
            MANAGERS[..3]
                .iter()
                .any(|&manager| (manager..manager + cflag_manager::HEADER).contains(&address))
                || (0xb000..0xb000 + 4 * cscript_flag::STRIDE).contains(&address)
        })
        .count();
    (
        Hour {
            outcome,
            rows,
            counts: store.counts(),
            manager_reads,
        },
        scope_reads,
    )
}

fn set_value(bytes: &mut [u8], scope: usize, value: i16) {
    put(
        bytes,
        row(scope) + cscript_flag::VALUE,
        &value.to_le_bytes(),
    );
}

fn first_hour(bytes: &[u8], store: &mut FlagStore, watches: &Watches) -> Hour {
    let first = walk(bytes, store, watches);
    assert_eq!(first.outcome, Outcome::Rows { len: 4 });
    assert_eq!(
        (
            first.counts.read,
            first.counts.reused,
            first.counts.read_rows
        ),
        (5, 0, 4)
    );
    assert_ne!(first.manager_reads, 0);
    watches.boundary(false);
    first
}

#[test]
fn a_changed_scope_identity_is_read_afresh() {
    let _globals = crate::flag_changes::test_globals();
    let mut bytes = flag_scopes();
    let watches = Watches::enabled(16);
    let mut store = FlagStore::new();
    first_hour(&bytes, &mut store, &watches);
    put(&mut bytes, 0x6000 + ccharacter::ID, &46_u32.to_le_bytes());
    watches.roster_write();
    watches.boundary(false);
    let hour = walk(&bytes, &mut store, &watches);
    assert_eq!((hour.counts.read, hour.counts.reused), (1, 4));
    assert_eq!(
        (hour.rows[3].scope_kind, hour.rows[3].scope_id),
        (CHARACTER_SCOPE, 46)
    );
}

#[test]
fn a_failed_walk_holds_nothing() {
    let _globals = crate::flag_changes::test_globals();
    let mut bytes = flag_scopes();
    let watches = Watches::enabled(16);
    let mut store = FlagStore::new();
    first_hour(&bytes, &mut store, &watches);
    let mut broken = bytes.clone();
    let notification = watches.notify(MANAGERS[2], 9);
    put(&mut broken, 0x8000 + cstate::FLAGS, &0_u64.to_le_bytes());
    drop(notification);
    watches.boundary(false);
    let failed = walk(&broken, &mut store, &watches);
    assert!(matches!(failed.outcome, Outcome::Unavailable { .. }));
    set_value(&mut bytes, 0, 5);
    let hour = walk(&bytes, &mut store, &watches);
    assert_eq!((hour.counts.read, hour.counts.reused), (5, 0));
    assert_eq!(hour.rows[0].flag.value, 5);
}

#[test]
fn a_flag_write_rereads_its_manager_and_a_roster_write_walks_every_scope() {
    let _globals = crate::flag_changes::test_globals();
    let mut bytes = flag_scopes();
    let watches = Watches::enabled(16);
    let mut store = FlagStore::new();
    walk_with(&bytes, &mut store, &watches);
    let held = store.witnessed().unwrap();
    watches.boundary(false);
    let notification = watches.notify(MANAGERS[1], 0);
    set_value(&mut bytes, 1, 7);
    drop(notification);
    watches.boundary(false);
    let (written, reads) = walk_with(&bytes, &mut store, &watches);
    assert!(written.counts.quiet);
    assert_eq!((written.counts.read, written.counts.reused), (1, 4));
    let renewed = store.witnessed().unwrap();
    assert_ne!(renewed, held);
    assert_eq!(reads, written.manager_reads);
    assert_ne!(written.manager_reads, 0);
    assert_eq!(written.rows[1].flag.value, 7);
    assert_eq!(
        written.rows,
        walk(&bytes, &mut FlagStore::new(), &watches).rows
    );
    watches.boundary(false);
    let (quiet, reads) = walk_with(&bytes, &mut store, &watches);
    assert!(quiet.counts.quiet);
    assert_eq!(reads, 0);
    assert_eq!(quiet.rows, written.rows);
    assert_eq!(store.witnessed(), Some(renewed));
    watches.boundary(false);
    let character = 0x6400;
    put(&mut bytes, 0x5110, &(character as u64).to_le_bytes());
    let historical = 0x5000 + ccharacter_manager::HISTORICAL_CHARACTERS;
    put(&mut bytes, historical + 8, &3_u32.to_le_bytes());
    put(&mut bytes, historical + 12, &3_u32.to_le_bytes());
    put(
        &mut bytes,
        character,
        &((BASE + ccharacter::VTABLE_RVA.0) as u64).to_le_bytes(),
    );
    put(
        &mut bytes,
        character + ccharacter::TYPE,
        &ccharacter::REFERENCE_TYPE.to_le_bytes(),
    );
    put(
        &mut bytes,
        character + ccharacter::ID,
        &47_u32.to_le_bytes(),
    );
    put(
        &mut bytes,
        character + ccharacter::FLAGS,
        &((BASE + cflag_manager::VTABLE_RVA.0) as u64).to_le_bytes(),
    );
    put(
        &mut bytes,
        character + ccharacter::FLAGS + cflag_manager::ROWS,
        &(row(3) as u64).to_le_bytes(),
    );
    for field in [cflag_manager::SLOT_COUNT, cflag_manager::ENTRY_COUNT] {
        put(
            &mut bytes,
            character + ccharacter::FLAGS + field,
            &1_i32.to_le_bytes(),
        );
    }
    let (stale, _) = walk_with(&bytes, &mut store, &watches);
    assert!(stale.counts.quiet);
    watches.boundary(false);
    watches.roster_write();
    watches.boundary(false);
    let (appended, reads) = walk_with(&bytes, &mut store, &watches);
    assert!(!appended.counts.quiet);
    assert_ne!(reads, 0);
    assert_eq!((appended.counts.read, appended.counts.reused), (2, 4));
    assert_eq!(appended.outcome, Outcome::Rows { len: 5 });
    assert_eq!(
        appended.rows,
        walk(&bytes, &mut FlagStore::new(), &watches).rows
    );
    watches.boundary(false);
    put(
        &mut bytes,
        historical + engine_native_memory::cpdx_array::COUNT,
        &2_u32.to_le_bytes(),
    );
    watches.roster_write();
    watches.boundary(false);
    let (removed, reads) = walk_with(&bytes, &mut store, &watches);
    assert!(!removed.counts.quiet);
    assert_ne!(reads, 0);
    assert_eq!((removed.counts.read, removed.counts.reused), (0, 5));
    assert_eq!(removed.outcome, Outcome::Rows { len: 4 });
    assert_eq!(
        removed.rows,
        walk(&bytes, &mut FlagStore::new(), &watches).rows
    );
}

#[test]
fn a_quiet_hour_needs_the_held_countries_in_walk_order() {
    let _globals = crate::flag_changes::test_globals();
    let bytes = flag_scopes();
    let memory = SliceMemory {
        base: 0,
        bytes: &bytes,
    };
    assert!(same_countries(&memory, BASE, GAME, &[(0x4000, 2)]));
    assert!(!same_countries(&memory, BASE, GAME, &[(0x4000, 3)]));
    assert!(!same_countries(&memory, BASE, GAME, &[(0x4100, 2)]));
    assert!(!same_countries(&memory, BASE, GAME, &[]));
    assert!(!same_countries(
        &memory,
        BASE,
        GAME,
        &[(0x4000, 2), (0x4000, 2)]
    ));
}

#[test]
fn refused_flag_watches_read_fresh_instead_of_certifying_a_quiet_hour() {
    let _globals = crate::flag_changes::test_globals();
    use crate::flag_changes::Changes;
    let mut bytes = flag_scopes();
    let watches = Watches::enabled(1);
    for receiver in 1..=16_384 {
        let _ = watches.sequence(receiver);
    }
    assert!(
        MANAGERS
            .iter()
            .all(|&manager| watches.sequence(manager).is_none())
    );
    let mut store = FlagStore::new();
    let (first, _) = walk_with(&bytes, &mut store, &watches);
    assert_eq!(first.outcome, Outcome::Rows { len: 4 });
    watches.boundary(false);
    set_value(&mut bytes, 1, 7);
    let (fresh, reads) = walk_with(&bytes, &mut store, &watches);
    assert!(!fresh.counts.quiet);
    assert_eq!((fresh.counts.read, fresh.counts.reused), (5, 0));
    assert_ne!(reads, 0);
    assert_eq!(fresh.rows[1].flag.value, 7);
}

#[test]
fn a_marked_flag_read_refusal_never_publishes_the_held_table() {
    let _globals = crate::flag_changes::test_globals();
    let mut bytes = flag_scopes();
    let watches = Watches::enabled(16);
    let mut store = FlagStore::new();
    walk_with(&bytes, &mut store, &watches);
    watches.boundary(false);
    let notification = watches.notify(MANAGERS[1], 0);
    put(&mut bytes, MANAGERS[1], &0_u64.to_le_bytes());
    drop(notification);
    watches.boundary(false);
    let (refused, _) = walk_with(&bytes, &mut store, &watches);
    let fresh = walk(&bytes, &mut FlagStore::new(), &watches);
    assert_eq!(
        refused.outcome,
        Outcome::Unavailable {
            reason: "flag manager vtable mismatch"
        }
    );
    assert_eq!(refused.outcome, fresh.outcome);
    assert_eq!(refused.rows, fresh.rows);
    assert!(refused.rows.is_empty());
    assert!(!refused.counts.quiet);
    put(
        &mut bytes,
        MANAGERS[1],
        &((BASE + cflag_manager::VTABLE_RVA.0) as u64).to_le_bytes(),
    );
    watches.boundary(false);
    let (recovered, _) = walk_with(&bytes, &mut store, &watches);
    assert_eq!((recovered.counts.read, recovered.counts.reused), (5, 0));
    assert_eq!(recovered.outcome, Outcome::Rows { len: 4 });
}

#[test]
fn a_daily_expiry_mark_refreshes_the_countdown_and_removal_only() {
    let _globals = crate::flag_changes::test_globals();
    let mut bytes = flag_scopes();
    put(
        &mut bytes,
        row(1) + cscript_flag::REMAINING_DAYS,
        &2_i16.to_le_bytes(),
    );
    let watches = Watches::enabled(16);
    let mut store = FlagStore::new();
    let (first, _) = walk_with(&bytes, &mut store, &watches);
    watches.boundary(false);
    let (quiet, reads) = walk_with(&bytes, &mut store, &watches);
    assert!(quiet.counts.quiet);
    assert_eq!(quiet.rows, first.rows);
    assert_eq!(reads, 0);
    for remaining in [1_i16, 0] {
        let notification = watches.notify(MANAGERS[1], 3);
        put(
            &mut bytes,
            row(1) + cscript_flag::REMAINING_DAYS,
            &remaining.to_le_bytes(),
        );
        if remaining == 0 {
            put(
                &mut bytes,
                MANAGERS[1] + cflag_manager::ENTRY_COUNT,
                &0_i32.to_le_bytes(),
            );
        }
        drop(notification);
        watches.boundary(false);
        let (expired, _) = walk_with(&bytes, &mut store, &watches);
        assert!(expired.counts.quiet);
        assert_eq!((expired.counts.read, expired.counts.reused), (1, 4));
        assert_eq!(FlagStore::visited_scopes(), [1]);
        assert_eq!(
            expired.outcome,
            Outcome::Rows {
                len: if remaining == 0 { 3 } else { 4 }
            }
        );
        if remaining != 0 {
            assert_eq!(expired.rows[1].flag.remaining_days, remaining);
        }
        assert_eq!(
            expired.rows,
            walk(&bytes, &mut FlagStore::new(), &watches).rows
        );
    }
}
