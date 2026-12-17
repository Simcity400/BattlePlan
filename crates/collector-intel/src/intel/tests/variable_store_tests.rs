use super::*;
use crate::variable_changes::{Counts, Watches};
use engine_scripts::variable_hash_node as node;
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

const SLOTS: usize = 8 + 5;
const STORES: [usize; 5] = [
    0xc000,
    0xc100,
    0xc200,
    0x6000 + ccharacter::VARIABLES,
    0x6200 + ccharacter::VARIABLES,
];
fn storage(store: usize) -> usize {
    0xd000 + store * 0x400
}
const KEYS: [&[u8]; 5] = [
    b"global_variable_with_a_long_name",
    b"country_var",
    b"state_var",
    b"char_var",
    b"other_var",
];
const HEAP_KEY: usize = 0xf800;

fn set_value(bytes: &mut [u8], store: usize, value: i64) {
    put(bytes, storage(store) + node::VALUE, &value.to_le_bytes());
}

fn set_seed(bytes: &mut [u8], store: usize, seed: u32) {
    put(bytes, STORES[store] + cvariables::SEED, &seed.to_le_bytes());
}

fn add_variable(bytes: &mut [u8], store: usize, key: &[u8], value: i64) {
    let slot = storage(store) + node::STRIDE;
    put(bytes, slot, &1_u32.to_le_bytes());
    bytes[slot + node::DISTANCE] = 1;
    bytes[slot + node::KEY..slot + node::KEY + key.len()].copy_from_slice(key);
    put(bytes, slot + 0x18, &(key.len() as u64).to_le_bytes());
    put(bytes, slot + 0x20, &15_u64.to_le_bytes());
    put(bytes, slot + node::VALUE, &value.to_le_bytes());
    put(
        bytes,
        STORES[store] + cvariables::ENTRY_COUNT,
        &2_u32.to_le_bytes(),
    );
}

fn erase_variable(bytes: &mut [u8], store: usize) {
    let slot = storage(store) + node::STRIDE;
    bytes[slot..slot + node::STRIDE].fill(0);
    put(
        bytes,
        STORES[store] + cvariables::ENTRY_COUNT,
        &1_u32.to_le_bytes(),
    );
}

fn empty_store(bytes: &mut [u8], container: usize, seed: u32) {
    put(
        bytes,
        container,
        &((BASE + cvariables::VTABLE_RVA.0) as u64).to_le_bytes(),
    );
    put(bytes, container + cvariables::SEED, &seed.to_le_bytes());
    put(
        bytes,
        container + cvariables::STORAGE,
        &((BASE + cvariables::EMPTY_STORAGE_RVA.0) as u64).to_le_bytes(),
    );
}

fn variable_scopes() -> Vec<u8> {
    let mut bytes = flag_scopes();
    bytes.resize(0x10000, 0);
    for (store, (root, offset)) in [
        (Some(GAME), cgame_state::GLOBAL_VARIABLES),
        (Some(0x4000), ccountry::VARIABLES),
        (Some(0x8000), cstate::VARIABLES),
        (None, STORES[3]),
        (None, STORES[4]),
    ]
    .into_iter()
    .enumerate()
    {
        let container = match root {
            Some(root) => {
                put(
                    &mut bytes,
                    root + offset,
                    &(STORES[store] as u64).to_le_bytes(),
                );
                STORES[store]
            }
            None => offset,
        };
        put(
            &mut bytes,
            container,
            &((BASE + cvariables::VTABLE_RVA.0) as u64).to_le_bytes(),
        );
        put(
            &mut bytes,
            container + cvariables::SEED,
            &(1000 + store as u32).to_le_bytes(),
        );
        let nodes = storage(store);
        put(
            &mut bytes,
            container + cvariables::STORAGE,
            &(nodes as u64).to_le_bytes(),
        );
        put(
            &mut bytes,
            container + cvariables::ENTRY_COUNT,
            &1_u32.to_le_bytes(),
        );
        put(
            &mut bytes,
            container + cvariables::BUCKET_MASK,
            &7_u32.to_le_bytes(),
        );
        bytes[container + cvariables::PROBE_TAIL] = 5;
        bytes[nodes + SLOTS * node::STRIDE + node::DISTANCE] = u8::MAX;
        bytes[nodes + node::DISTANCE] = 1;
        let key = KEYS[store];
        put(&mut bytes, nodes + 0x18, &(key.len() as u64).to_le_bytes());
        if key.len() <= 15 {
            bytes[nodes + node::KEY..nodes + node::KEY + key.len()].copy_from_slice(key);
            put(&mut bytes, nodes + 0x20, &15_u64.to_le_bytes());
        } else {
            put(
                &mut bytes,
                nodes + node::KEY,
                &(HEAP_KEY as u64).to_le_bytes(),
            );
            bytes[HEAP_KEY..HEAP_KEY + key.len()].copy_from_slice(key);
            put(&mut bytes, nodes + 0x20, &(key.len() as u64).to_le_bytes());
        }
        put(
            &mut bytes,
            nodes + node::VALUE,
            &(100_000 * (store as i64 + 1)).to_le_bytes(),
        );
    }
    bytes
}

type Published = (
    cvariables::ScopeWalk,
    Vec<cvariables::ScopeRow>,
    Vec<cvariables::Row>,
    Vec<u8>,
);

struct Hour {
    walk: cvariables::ScopeWalk,
    scopes: Vec<cvariables::ScopeRow>,
    entries: Vec<cvariables::Row>,
    names: Vec<u8>,
    counts: Counts,
    delta: VariableDelta,
    node_reads: usize,
    stores_read: Vec<usize>,
    character_reads: usize,
}

type ScopeVariables = (cvariables::Scope, Option<u32>, Vec<(Vec<u8>, i64)>);

impl Hour {
    fn rows(&self) -> Vec<ScopeVariables> {
        self.scopes
            .iter()
            .map(|scope| {
                let entries = &self.entries[scope.entries_start..][..scope.entries_len];
                (
                    scope.scope,
                    scope.seed,
                    entries
                        .iter()
                        .map(|entry| {
                            (
                                self.names[entry.start()..][..entry.len()].to_vec(),
                                entry.value_raw,
                            )
                        })
                        .collect(),
                )
            })
            .collect()
    }

    fn published(&self) -> Published {
        (
            self.walk,
            self.scopes.clone(),
            self.entries.clone(),
            self.names.clone(),
        )
    }
}

fn fresh(bytes: &[u8]) -> Published {
    let memory = SliceMemory { base: 0, bytes };
    let (mut scopes, mut entries, mut names) = (Vec::new(), Vec::new(), Vec::new());
    let walk =
        cvariables::walk_scopes(&memory, BASE, GAME, &mut scopes, &mut entries, &mut names);
    scopes.truncate(walk.outcome.len());
    entries.truncate(walk.entries_len);
    names.truncate(walk.bytes_len);
    (walk, scopes, entries, names)
}

fn walk(bytes: &[u8], store: &mut VariableStore, watches: &Watches) -> Hour {
    let memory = Calls {
        bytes,
        calls: RefCell::default(),
    };
    let (mut scopes, mut entries, mut names) = (Vec::new(), Vec::new(), Vec::new());
    let mut reuse = VariableReuse::begin(store, watches);
    let walk = match reuse.quiet_hour(&memory, BASE, GAME, &mut scopes, &mut entries, &mut names) {
        Some(walk) => walk,
        None => cvariables::walk_scopes_carried(
            &memory,
            BASE,
            GAME,
            engine_native_memory::walk::Buffer::Growing(&mut scopes),
            engine_native_memory::walk::Buffer::Growing(&mut entries),
            engine_native_memory::walk::Buffer::Growing(&mut names),
            &mut reuse,
        ),
    };
    scopes.truncate(walk.outcome.len());
    entries.truncate(walk.entries_len);
    names.truncate(walk.bytes_len);
    let mut delta = VariableDelta::default();
    if matches!(walk.outcome, Outcome::Rows { .. }) {
        reuse.finish(true, &scopes, &entries, &names, &mut delta);
    } else {
        reuse.finish(false, &[], &[], &[], &mut delta);
    }
    let calls = memory.calls.into_inner();
    let node_reads = calls
        .iter()
        .filter(|&&address| {
            (0xd000..0xd000 + 5 * 0x400).contains(&address)
                || (HEAP_KEY..HEAP_KEY + 0x100).contains(&address)
        })
        .count();
    let stores_read = (0..STORES.len())
        .filter(|&store| {
            calls
                .iter()
                .any(|&address| (STORES[store]..STORES[store] + 0x30).contains(&address))
        })
        .collect();
    let character_reads = calls
        .iter()
        .filter(|&&address| (0x5000..0x6400).contains(&address))
        .count();
    Hour {
        walk,
        scopes,
        entries,
        names,
        counts: store.counts(),
        delta,
        node_reads,
        stores_read,
        character_reads,
    }
}

fn first_hour(bytes: &[u8], store: &mut VariableStore, watches: &Watches) -> Hour {
    let first = walk(bytes, store, watches);
    assert_eq!(first.walk.outcome, Outcome::Rows { len: 5 });
    assert_eq!(
        (
            first.counts.read,
            first.counts.reused,
            first.counts.read_rows
        ),
        (5, 0, 5)
    );
    assert_ne!(first.node_reads, 0);
    assert_eq!(first.stores_read, [0, 1, 2, 3, 4]);
    assert!(!first.counts.quiet);
    watches.boundary(false);
    first
}

fn settled(bytes: &[u8], store: &mut VariableStore, watches: &Watches) -> Hour {
    let first = first_hour(bytes, store, watches);
    let settle = walk(bytes, store, watches);
    assert!(settle.counts.quiet);
    assert_eq!(
        (
            settle.counts.visited,
            settle.counts.read,
            settle.counts.reused
        ),
        (5, 0, 5)
    );
    assert_eq!(settle.stores_read, [0, 1, 2, 3, 4]);
    assert_eq!(settle.node_reads, 0);
    assert_eq!(settle.published(), first.published());
    watches.boundary(false);
    first
}

fn site(name: &str) -> usize {
    engine_mutations::script_variable_mutations::MUTATIONS
        .iter()
        .position(|(site, _, _)| site.name == name)
        .expect("variable site")
}

#[test]
fn quiet_hours_visit_no_store_and_publish_a_fresh_walks_rows() {
    let bytes = variable_scopes();
    let watches = Watches::enabled(16);
    let mut store = VariableStore::new();
    settled(&bytes, &mut store, &watches);
    let expected = fresh(&bytes);
    for _ in 0..3 {
        let quiet = walk(&bytes, &mut store, &watches);
        assert!(quiet.counts.quiet);
        assert_eq!(
            (
                quiet.counts.visited,
                quiet.counts.read,
                quiet.counts.reused,
                quiet.counts.reused_rows
            ),
            (0, 0, 5, 5)
        );
        assert!(quiet.stores_read.is_empty());
        assert_eq!((quiet.node_reads, quiet.character_reads), (0, 0));
        assert_eq!(quiet.published(), expected);
        watches.boundary(false);
    }
}

#[test]
fn a_hooked_write_rereads_only_its_store() {
    let mut bytes = variable_scopes();
    let watches = Watches::enabled(16);
    let mut store = VariableStore::new();
    let first = settled(&bytes, &mut store, &watches);
    let notification = watches.notify(STORES[1], site("get_mutable_value"));
    set_value(&mut bytes, 1, -5);
    drop(notification);
    let hour = walk(&bytes, &mut store, &watches);
    assert!(hour.counts.quiet);
    assert_eq!(
        (hour.counts.visited, hour.counts.read, hour.counts.reused),
        (1, 1, 4)
    );
    assert_eq!(hour.stores_read, [1]);
    assert_eq!(hour.node_reads, 1);
    let mut expected = first.rows();
    expected[1].2[0].1 = -5;
    assert_eq!(hour.rows(), expected);
    assert_eq!(hour.published(), fresh(&bytes));
    watches.boundary(false);
    let quiet = walk(&bytes, &mut store, &watches);
    assert_eq!(
        (quiet.counts.visited, quiet.counts.read, quiet.counts.reused),
        (0, 0, 5)
    );
    assert_eq!(quiet.published(), fresh(&bytes));
}

#[test]
fn carried_rows_equal_a_fresh_walk_when_a_store_grows_and_shrinks() {
    let mut bytes = variable_scopes();
    let watches = Watches::enabled(16);
    let mut store = VariableStore::new();
    settled(&bytes, &mut store, &watches);
    let insert = watches.notify(STORES[1], site("get_mutable_value"));
    add_variable(&mut bytes, 1, b"second", 42);
    drop(insert);
    let write = watches.notify(STORES[3], site("get_mutable_value"));
    set_value(&mut bytes, 3, 7);
    drop(write);
    let grown = walk(&bytes, &mut store, &watches);
    assert!(grown.counts.quiet);
    assert_eq!((grown.counts.visited, grown.counts.read), (2, 2));
    assert_eq!(grown.walk.entries_len, 6);
    assert_eq!(grown.published(), fresh(&bytes));
    watches.boundary(false);
    let carried = walk(&bytes, &mut store, &watches);
    assert_eq!(carried.counts.visited, 0);
    assert_eq!(carried.published(), fresh(&bytes));
    watches.boundary(false);
    let erase = watches.notify(STORES[1], site("erase_variable"));
    erase_variable(&mut bytes, 1);
    drop(erase);
    let shrunk = walk(&bytes, &mut store, &watches);
    assert!(shrunk.counts.quiet);
    assert_eq!(shrunk.walk.entries_len, 5);
    assert_eq!(shrunk.published(), fresh(&bytes));
}

#[test]
fn an_ended_context_marks_the_store_whose_seed_it_changed() {
    let mut bytes = variable_scopes();
    let watches = Watches::enabled(16);
    let mut store = VariableStore::new();
    settled(&bytes, &mut store, &watches);
    let notification = watches.notify(STORES[1], site("end_effect_execute"));
    set_seed(&mut bytes, 1, 77);
    drop(notification);
    let hour = walk(&bytes, &mut store, &watches);
    assert!(hour.counts.quiet);
    assert_eq!(hour.stores_read, [1]);
    assert_eq!(hour.scopes[1].seed, Some(77));
    assert_eq!(hour.published(), fresh(&bytes));
}

#[test]
fn a_seed_no_hook_saw_is_carried_by_a_quiet_hour() {
    let mut bytes = variable_scopes();
    let watches = Watches::enabled(16);
    let mut store = VariableStore::new();
    settled(&bytes, &mut store, &watches);
    set_seed(&mut bytes, 2, 99);
    let stale = walk(&bytes, &mut store, &watches);
    assert!(stale.counts.quiet);
    assert_eq!(stale.scopes[2].seed, Some(1002));
}

#[test]
fn a_walk_reads_afresh_a_seed_no_hook_saw() {
    let mut bytes = variable_scopes();
    let watches = Watches::enabled(16);
    let mut store = VariableStore::new();
    settled(&bytes, &mut store, &watches);
    set_seed(&mut bytes, 2, 55);
    watches.roster_write();
    let hour = walk(&bytes, &mut store, &watches);
    assert!(!hour.counts.quiet);
    assert_eq!((hour.counts.read, hour.counts.reused), (1, 4));
    assert!(!watches.poisoned());
    assert_eq!(hour.scopes[2].seed, Some(55));
    assert_eq!(hour.published(), fresh(&bytes));
}

#[test]
fn an_exception_walks_every_scope_for_one_hour() {
    let mut bytes = variable_scopes();
    let watches = Watches::enabled(16);
    let mut store = VariableStore::new();
    settled(&bytes, &mut store, &watches);
    watches.exception();
    set_seed(&mut bytes, 2, 31);
    let hour = walk(&bytes, &mut store, &watches);
    assert!(!hour.counts.quiet);
    assert_eq!(hour.stores_read, [0, 1, 2, 3, 4]);
    assert_eq!((hour.counts.read, hour.counts.reused), (0, 5));
    assert!(!watches.poisoned());
    assert_eq!(hour.scopes[2].seed, Some(31));
    assert_eq!(hour.published(), fresh(&bytes));
    watches.boundary(false);
    let after = walk(&bytes, &mut store, &watches);
    assert!(after.counts.quiet);
    assert_eq!(after.counts.visited, 0);
    assert_eq!(after.published(), fresh(&bytes));
}

#[test]
fn a_store_created_or_destroyed_walks_every_scope() {
    type Change = fn(&mut Vec<u8>, &Watches);
    let changes: [(&str, Change); 4] = [
        ("release", |_, watches| drop(watches.release(STORES[2]))),
        ("roster character", |bytes, watches| {
            let historical = 0x5000 + ccharacter_manager::HISTORICAL_CHARACTERS;
            put(bytes, historical + 8, &3_u32.to_le_bytes());
            put(bytes, historical + 12, &3_u32.to_le_bytes());
            put(bytes, 0x5110, &0x6400_u64.to_le_bytes());
            put(
                bytes,
                0x6400,
                &((BASE + ccharacter::VTABLE_RVA.0) as u64).to_le_bytes(),
            );
            put(
                bytes,
                0x6400 + ccharacter::TYPE,
                &ccharacter::REFERENCE_TYPE.to_le_bytes(),
            );
            put(bytes, 0x6400 + ccharacter::ID, &46_u32.to_le_bytes());
            empty_store(bytes, 0x6400 + ccharacter::VARIABLES, 46);
            watches.roster_write();
        }),
        ("state slot", |bytes, _| {
            put(
                bytes,
                0x8800,
                &((BASE + cstate::VTABLE_RVA.0) as u64).to_le_bytes(),
            );
            put(bytes, 0x8800 + cstate::ID, &2_u32.to_le_bytes());
            put(bytes, 0x8800 + cstate::VARIABLES, &0xc300_u64.to_le_bytes());
            empty_store(bytes, 0xc300, 2);
            put(bytes, 0x2210, &0x8800_u64.to_le_bytes());
        }),
        ("country census", |bytes, _| {
            put(bytes, 0x4000 + ccountry::ID, &1_u32.to_le_bytes());
        }),
    ];
    for (name, change) in changes {
        let mut bytes = variable_scopes();
        let watches = Watches::enabled(16);
        let mut store = VariableStore::new();
        settled(&bytes, &mut store, &watches);
        change(&mut bytes, &watches);
        let hour = walk(&bytes, &mut store, &watches);
        assert!(!hour.counts.quiet, "{name}");
        assert_eq!(hour.stores_read, [0, 1, 2, 3, 4], "{name}");
        assert_eq!(hour.published(), fresh(&bytes), "{name}");
        assert!(!watches.poisoned(), "{name}");
        watches.boundary(false);
        let after = walk(&bytes, &mut store, &watches);
        assert!(after.counts.quiet, "{name}");
        assert_eq!(after.published(), fresh(&bytes), "{name}");
    }
}

#[test]
fn a_changed_header_or_scope_identity_is_read_afresh() {
    let mut bytes = variable_scopes();
    let watches = Watches::enabled(16);
    let mut store = VariableStore::new();
    first_hour(&bytes, &mut store, &watches);
    put(&mut bytes, 0x6000 + ccharacter::ID, &46_u32.to_le_bytes());
    watches.roster_write();
    let grow = watches.notify(STORES[2], site("get_mutable_value"));
    let moved = storage(5);
    bytes.copy_within(storage(2)..storage(2) + 0x300, moved);
    put(
        &mut bytes,
        STORES[2] + cvariables::STORAGE,
        &(moved as u64).to_le_bytes(),
    );
    drop(grow);
    let hour = walk(&bytes, &mut store, &watches);
    assert!(!hour.counts.quiet);
    assert_eq!((hour.counts.read, hour.counts.reused), (2, 3));
    assert_eq!(hour.scopes[3].scope, cvariables::Scope::Character(46));
    assert_eq!(hour.published(), fresh(&bytes));
}

#[test]
fn a_failed_walk_holds_nothing() {
    let mut bytes = variable_scopes();
    let watches = Watches::enabled(16);
    let mut store = VariableStore::new();
    first_hour(&bytes, &mut store, &watches);
    let mut broken = bytes.clone();
    put(
        &mut broken,
        0x8000 + cstate::VARIABLES,
        &0_u64.to_le_bytes(),
    );
    watches.roster_write();
    let failed = walk(&broken, &mut store, &watches);
    assert!(matches!(failed.walk.outcome, Outcome::Unavailable { .. }));
    set_value(&mut bytes, 0, 5);
    let hour = walk(&bytes, &mut store, &watches);
    assert!(!hour.counts.quiet);
    assert_eq!((hour.counts.read, hour.counts.reused), (5, 0));
    assert_eq!(hour.rows()[0].2[0].1, 5);
}

#[test]
fn a_renewed_quiet_hour_patches_only_its_visited_stores_in_place() {
    let mut bytes = variable_scopes();
    let watches = Watches::enabled(16);
    let mut store = VariableStore::new();
    settled(&bytes, &mut store, &watches);
    let copies = store.full_copies();
    let write = watches.notify(STORES[1], site("get_mutable_value"));
    set_value(&mut bytes, 1, -5);
    drop(write);
    let written = walk(&bytes, &mut store, &watches);
    assert!(written.counts.quiet);
    assert_eq!(written.published(), fresh(&bytes));
    assert_eq!(store.full_copies(), copies);
    watches.boundary(false);
    let carried = walk(&bytes, &mut store, &watches);
    assert_eq!(carried.counts.visited, 0);
    assert_eq!(carried.published(), fresh(&bytes));
    watches.boundary(false);
    let insert = watches.notify(STORES[1], site("get_mutable_value"));
    add_variable(&mut bytes, 1, b"second", 42);
    drop(insert);
    let grown = walk(&bytes, &mut store, &watches);
    assert!(grown.counts.quiet);
    assert_eq!(grown.published(), fresh(&bytes));
    assert_eq!(store.full_copies(), copies);
    watches.boundary(false);
    let carried = walk(&bytes, &mut store, &watches);
    assert_eq!(carried.counts.visited, 0);
    assert_eq!(carried.published(), fresh(&bytes));
}

#[test]
fn quiet_snapshot_publishes_cow_changes_without_copying_flat_arenas() {
    let mut bytes = variable_scopes();
    let watches = Watches::enabled(16);
    let mut store = VariableStore::new();
    let first = settled(&bytes, &mut store, &watches);
    let _ = first;
    let copies = store.full_copies();

    let memory = SliceMemory {
        base: 0,
        bytes: &bytes,
    };
    let mut reuse = VariableReuse::begin(&mut store, &watches);
    let (walk, quiet_snap) = reuse
        .quiet_hour_snapshot(&memory, BASE, GAME)
        .expect("settled hour uses quiet snapshot");
    let mut delta = VariableDelta::default();
    reuse.finish_quiet(&mut delta);
    assert_eq!(walk.outcome, Outcome::Rows { len: 5 });
    assert!(delta.same_scopes);
    assert!(delta.changed.is_empty());
    assert_eq!(store.full_copies(), copies);
    watches.boundary(false);

    let insert = watches.notify(STORES[1], site("get_mutable_value"));
    add_variable(&mut bytes, 1, b"cow_var", 99);
    drop(insert);
    let memory = SliceMemory {
        base: 0,
        bytes: &bytes,
    };
    let mut reuse = VariableReuse::begin(&mut store, &watches);
    let (walk, grown_snap) = reuse
        .quiet_hour_snapshot(&memory, BASE, GAME)
        .expect("grown quiet hour uses COW snapshot");
    reuse.finish_quiet(&mut delta);
    assert_eq!(walk.outcome, Outcome::Rows { len: 5 });
    assert_eq!(delta.changed, [1]);
    assert_eq!(store.full_copies(), copies);
    assert_eq!(quiet_snap.get(1).unwrap().2.len(), 1);
    assert_eq!(grown_snap.get(1).unwrap().2.len(), 2);
    let (_, _, grown_entries, grown_names) = grown_snap.get(1).unwrap();
    assert_eq!(
        grown_entries
            .iter()
            .map(|e| (&grown_names[e.start()..e.start() + e.len()], e.value_raw))
            .collect::<Vec<_>>(),
        vec![(&b"country_var"[..], 200_000), (&b"cow_var"[..], 99)]
    );
}

#[test]
fn a_refused_variable_worker_buffer_leaves_the_serial_walk_available() {
    let mut bytes = variable_scopes();
    let watches = Watches::enabled(16);
    let mut store = VariableStore::new();
    settled(&bytes, &mut store, &watches);
    {
        let _write = watches.notify(STORES[0], site("get_mutable_value"));
        set_value(&mut bytes, 0, 200);
    }
    let memory = SliceMemory { base: 0, bytes: &bytes };
    let dispatch = |mut shards: Vec<VariableShard>| {
        let (_, terminal) = engine_allocation::contained(|| {
            collector_test_support::with_allocations_denied(|| {
                for shard in &mut shards {
                    shard.capture(&memory, BASE);
                }
            });
        });
        assert!(!terminal, "optional worker buffers must not stop acquisition");
        Some(shards)
    };
    let mut reuse = VariableReuse::begin(&mut store, &watches);
    reuse.prepare_shards(2, &dispatch);
    assert!(reuse.quiet_hour_snapshot(&memory, BASE, GAME).is_none());
    let (mut scopes, mut entries, mut names) = (Vec::new(), Vec::new(), Vec::new());
    let walk = cvariables::walk_scopes_carried(
        &memory, BASE, GAME,
        engine_native_memory::walk::Buffer::Growing(&mut scopes),
        engine_native_memory::walk::Buffer::Growing(&mut entries),
        engine_native_memory::walk::Buffer::Growing(&mut names),
        &mut reuse,
    );
    assert_eq!(walk.outcome, Outcome::Rows { len: 5 });
    assert_eq!(entries[scopes[0].entries_start].value_raw, 200);
}

#[test]
fn refusing_the_first_deferred_read_requests_a_fresh_roster_walk() {
    use engine_native_memory::walk::Buffer;
    let mut bytes = variable_scopes();
    let watches = Watches::enabled(16);
    let mut store = VariableStore::new();
    settled(&bytes, &mut store, &watches);
    {
        let _write = watches.notify(STORES[0], site("get_mutable_value"));
        set_value(&mut bytes, 0, 200);
    }
    watches.roster_write();
    let memory = SliceMemory { base: 0, bytes: &bytes };
    let (_, mut scopes, mut entries, mut names) = fresh(&bytes);
    let mut reuse = VariableReuse::begin(&mut store, &watches);
    reuse.prepare_shards(2, &|_| panic!("no shard should have been admitted"));
    assert!(reuse.quiet_hour_snapshot(&memory, BASE, GAME).is_none());
    assert!(reuse.enable_shallow());
    let walk = collector_test_support::with_allocations_denied(|| {
        cvariables::walk_scopes_carried(
            &memory, BASE, GAME, Buffer::Exact(&mut scopes),
            Buffer::Exact(&mut entries), Buffer::Exact(&mut names), &mut reuse,
        )
    });
    assert_eq!(walk.outcome, Outcome::Rows { len: 5 });
    assert!(reuse.finish_reads(true).is_none());
}

#[test]
fn variable_shards_preserve_scope_order_and_values_across_quiet_and_roster_reads() {
    use engine_native_memory::walk::Buffer;
    let mut bytes = variable_scopes();
    let watches = Watches::enabled(16);
    let mut store = VariableStore::new();
    settled(&bytes, &mut store, &watches);
    for roster in [false, true] {
        for index in [0, 1, 3] {
            let _write = watches.notify(STORES[index], site("get_mutable_value"));
            set_value(&mut bytes, index, 100 + index as i64 + i64::from(roster));
        }
        if roster {
            watches.roster_write();
        }
        let memory = SliceMemory { base: 0, bytes: &bytes };
        let dispatch = |mut shards: Vec<VariableShard>| {
            assert_eq!(shards.len(), 2);
            for shard in shards.iter_mut().rev() {
                shard.capture(&memory, BASE);
            }
            shards.reverse();
            Some(shards)
        };
        let mut reuse = VariableReuse::begin(&mut store, &watches);
        reuse.prepare_shards(2, &dispatch);
        let mut delta = VariableDelta::default();
        let snapshot = if roster {
            assert!(reuse.quiet_hour_snapshot(&memory, BASE, GAME).is_none());
            assert!(reuse.enable_shallow());
            let (mut rows, mut entries, mut names) = (Vec::new(), Vec::new(), Vec::new());
            let walk = cvariables::walk_scopes_carried(
                &memory, BASE, GAME, Buffer::Growing(&mut rows),
                Buffer::Growing(&mut entries), Buffer::Growing(&mut names), &mut reuse,
            );
            assert_eq!(walk.outcome, Outcome::Rows { len: 5 });
            reuse.finish_reads(true).unwrap();
            reuse.finish_shallow(true, &rows[..5], &entries, &names, &mut delta).unwrap().1
        } else {
            let (_, snapshot) = reuse.quiet_hour_snapshot(&memory, BASE, GAME).unwrap();
            reuse.finish_quiet(&mut delta);
            snapshot
        };
        assert_eq!(delta.changed, [0, 1, 3]);
        for (index, key) in KEYS.iter().enumerate() {
            let (_, _, entries, names) = snapshot.get(index).unwrap();
            assert_eq!(
                &names[entries[0].start()..entries[0].start() + entries[0].len()],
                *key
            );
            if [0, 1, 3].contains(&index) {
                assert_eq!(entries[0].value_raw, 100 + index as i64 + i64::from(roster));
            }
        }
        watches.boundary(false);
        assert_eq!(walk(&bytes, &mut store, &watches).published(), fresh(&bytes));
        watches.boundary(false);
    }

    for index in [0, 3] {
        let _write = watches.notify(STORES[index], site("get_mutable_value"));
        set_value(&mut bytes, index, 200 + index as i64);
    }
    let memory = SliceMemory { base: 0, bytes: &bytes };
    let incomplete = |mut shards: Vec<VariableShard>| {
        shards.pop();
        for shard in &mut shards {
            shard.capture(&memory, BASE);
        }
        Some(shards)
    };
    let mut reuse = VariableReuse::begin(&mut store, &watches);
    reuse.prepare_shards(2, &incomplete);
    assert!(reuse.quiet_hour_snapshot(&memory, BASE, GAME).is_none());
    let (mut rows, mut entries, mut names) = (Vec::new(), Vec::new(), Vec::new());
    let walk = cvariables::walk_scopes_carried(
        &memory, BASE, GAME, Buffer::Growing(&mut rows),
        Buffer::Growing(&mut entries), Buffer::Growing(&mut names), &mut reuse,
    );
    assert_eq!(walk.outcome, Outcome::Rows { len: 5 });
    for index in [0, 3] {
        assert_eq!(entries[rows[index].entries_start].value_raw, 200 + index as i64);
    }
}

#[test]
fn a_capture_lists_the_scopes_that_may_differ_from_the_held_one() {
    let mut bytes = variable_scopes();
    let watches = Watches::enabled(16);
    let mut store = VariableStore::new();
    let first = first_hour(&bytes, &mut store, &watches);
    assert_eq!(first.delta.since, None);
    let mut held = first.delta.generation.expect("a complete capture is held");
    let mut next = |bytes: &[u8], store: &mut VariableStore| {
        let hour = walk(bytes, store, &watches);
        watches.boundary(false);
        assert_eq!(hour.delta.since, Some(held));
        held = hour.delta.generation.expect("a complete capture is held");
        hour
    };
    let settle = next(&bytes, &mut store);
    assert!(settle.counts.quiet);
    assert!(settle.delta.changed.is_empty());
    let quiet = next(&bytes, &mut store);
    assert!(quiet.counts.quiet && quiet.delta.same_scopes);
    assert!(quiet.delta.changed.is_empty());

    let notification = watches.notify(STORES[1], site("get_mutable_value"));
    set_value(&mut bytes, 1, -5);
    drop(notification);
    let written = next(&bytes, &mut store);
    assert!(written.counts.quiet && written.delta.same_scopes);
    assert_eq!(written.delta.changed, [1]);

    watches.exception();
    set_seed(&mut bytes, 2, 31);
    let reseeded = next(&bytes, &mut store);
    assert!(!reseeded.counts.quiet && reseeded.delta.same_scopes);
    assert_eq!((reseeded.counts.read, reseeded.counts.reused), (0, 5));
    assert!(reseeded.delta.changed.is_empty());
    assert_eq!(reseeded.delta.seed_only, [2]);

    let historical = 0x5000 + ccharacter_manager::HISTORICAL_CHARACTERS;
    put(&mut bytes, historical + 8, &3_u32.to_le_bytes());
    put(&mut bytes, historical + 12, &3_u32.to_le_bytes());
    put(&mut bytes, 0x5110, &0x6400_u64.to_le_bytes());
    put(
        &mut bytes,
        0x6400,
        &((BASE + ccharacter::VTABLE_RVA.0) as u64).to_le_bytes(),
    );
    put(
        &mut bytes,
        0x6400 + ccharacter::TYPE,
        &ccharacter::REFERENCE_TYPE.to_le_bytes(),
    );
    put(&mut bytes, 0x6400 + ccharacter::ID, &46_u32.to_le_bytes());
    empty_store(&mut bytes, 0x6400 + ccharacter::VARIABLES, 46);
    watches.roster_write();
    let joined = next(&bytes, &mut store);
    assert!(!joined.counts.quiet && !joined.delta.same_scopes);
    assert_eq!(joined.scopes[5].scope, cvariables::Scope::Character(46));
    assert_eq!(joined.delta.changed, [5]);
    assert_eq!(joined.published(), fresh(&bytes));
}

#[test]
fn the_lent_variables_job_publishes_the_residual_walks_rows() {
    let bytes = variable_scopes();
    let memory = SliceMemory {
        base: 0,
        bytes: &bytes,
    };
    let context = CaptureContext {
        base: BASE,
        game_state: GAME,
        hour: 1,
        force_full: true,
    };
    let (_, mut together) = small();
    let (_, mut apart) = small();
    for _ in 0..2 {
        together.capture_residual(&memory, context, None, None);
        let mut part = apart.take_variables();
        let left = apart.capture_residual(&memory, context, None, None);
        assert_eq!(left.ticks[8], 0, "the residual capture walked a lent table");
        part.capture(&memory, context, None, None);
        apart.restore_variables(part);
        assert_eq!(together.outcomes()[8], Outcome::Rows { len: 5 });
        assert_eq!(apart.outcomes()[8], together.outcomes()[8]);
        assert_eq!(apart.tables()[8], together.tables()[8]);
        let len = together.variables.outcome.len();
        assert_eq!(apart.variables.rows[..len], together.variables.rows[..len]);
        assert_eq!(
            apart.variable_entries.first[..apart.variable_entries.len],
            together.variable_entries.first[..together.variable_entries.len]
        );
        assert_eq!(
            apart.variable_names.first[..apart.variable_names.len],
            together.variable_names.first[..together.variable_names.len]
        );
    }
    let mut part = apart.take_variables();
    part.fail(context, "script variable acquisition panicked");
    apart.restore_variables(part);
    assert_eq!(
        apart.outcomes()[8],
        Outcome::Unavailable {
            reason: "script variable acquisition panicked"
        }
    );
}

#[test]
fn value_only_write_skips_heap_name_reads_while_structural_write_rewalks() {
    let mut bytes = variable_scopes();
    let watches = Watches::enabled(32);
    let mut store = VariableStore::new();
    settled(&bytes, &mut store, &watches);
    let capture_snapshot = |bytes: &[u8], store: &mut VariableStore, sharded: bool| {
        let memory = Calls {
            bytes,
            calls: RefCell::new(Vec::new()),
        };
        let dispatch = |mut shards: Vec<VariableShard>| {
            for shard in &mut shards {
                shard.capture(&memory, BASE);
            }
            Some(shards)
        };
        let mut reuse = VariableReuse::begin(store, &watches);
        if sharded {
            reuse.prepare_shards(2, &dispatch);
        }
        let mut delta = VariableDelta::default();
        let (_, snap) = reuse
            .quiet_hour_snapshot(&memory, BASE, GAME)
            .expect("quiet snapshot");
        reuse.finish_quiet(&mut delta);
        (snap, memory.calls.into_inner(), delta)
    };

    let (initial, _, _) = capture_snapshot(&bytes, &mut store, false);
    let (_, _, init_entries, init_names, init_id) = initial.get_with_id(0).unwrap();
    assert_eq!(init_entries.len(), 1);
    assert_eq!(
        &init_names[init_entries[0].start()..init_entries[0].start() + init_entries[0].len()],
        KEYS[0]
    );

    for (sharded, value) in [(false, 4242_i64), (true, 5353_i64)] {
        let notification = watches.notify(STORES[0], site("get_mutable_value"));
        set_value(&mut bytes, 0, value);
        drop(notification);
        let (after_value, calls, delta) = capture_snapshot(&bytes, &mut store, sharded);
        assert_eq!(delta.changed, [0]);
        assert!(
            !calls.iter().any(|&addr| addr >= HEAP_KEY && addr < HEAP_KEY + 64),
            "value-only mutation (sharded={sharded}) should skip heap CString reads, saw calls: {calls:x?}"
        );
        let (_, _, val_entries, val_names, val_id) = after_value.get_with_id(0).unwrap();
        assert_eq!(val_entries[0].value_raw, value);
        assert_eq!(
            &val_names[val_entries[0].start()..val_entries[0].start() + val_entries[0].len()],
            KEYS[0]
        );
        assert_eq!(val_id, init_id);
    }

    let replacement = b"global_variable_with_a_new__name";
    assert_eq!(replacement.len(), KEYS[0].len());
    let notification = watches.notify(STORES[0], site("erase_variable"));
    put(&mut bytes, HEAP_KEY, replacement);
    set_value(&mut bytes, 0, 9999);
    drop(notification);
    let (after_struct, calls, delta) = capture_snapshot(&bytes, &mut store, false);
    assert_eq!(delta.changed, [0]);
    assert!(
        calls.iter().any(|&addr| addr >= HEAP_KEY && addr < HEAP_KEY + 64),
        "structural mutation must re-read heap CString"
    );
    let (_, _, struct_entries, struct_names, struct_id) = after_struct.get_with_id(0).unwrap();
    assert_eq!(struct_entries[0].value_raw, 9999);
    assert_eq!(
        &struct_names
            [struct_entries[0].start()..struct_entries[0].start() + struct_entries[0].len()],
        replacement
    );
    assert_ne!(struct_id, init_id);
}

#[test]
fn flat_base_interns_shared_names_and_compacts_overrides() {
    use crate::intel::variable_store::{FlatBase, HeldScope};
    let mut all_names = Vec::new();
    let mut all_entries = Vec::new();
    let mut rows = Vec::new();
    for scope_id in 0..40u32 {
        let entries_start = all_entries.len();
        for name in [b"shared_var_alpha".as_slice(), b"shared_var_beta".as_slice()] {
            let start = all_names.len() as u32;
            all_names.extend_from_slice(name);
            all_entries.push(cvariables::Row {
                name_start: start,
                name_len: name.len() as u32,
                value_raw: i64::from(scope_id) * 100,
            });
        }
        rows.push(cvariables::ScopeRow {
            scope: cvariables::Scope::Country(scope_id + 1),
            entries_start,
            entries_len: 2,
            seed: Some(scope_id),
        });
    }
    let flat = FlatBase::from_flat(&rows, &all_entries, &all_names).expect("flat base");
    assert_eq!(
        flat.names.len(),
        b"shared_var_alpha".len() + b"shared_var_beta".len()
    );
    let mut snap = VariableSnapshot::from_base(flat).expect("snapshot");
    let (_, _, e0, n0, id0) = snap.get_with_id(0).unwrap();
    let (_, _, e1, n1, _) = snap.get_with_id(1).unwrap();
    assert_eq!(e0[0].name_start, e1[0].name_start);
    assert_eq!(&n0[e0[0].start()..e0[0].start() + e0[0].len()], b"shared_var_alpha");
    assert_eq!(&n1[e1[1].start()..e1[1].start() + e1[1].len()], b"shared_var_beta");
    let updated = HeldScope::from_normalized(
        cvariables::Scope::Country(1),
        Some(99),
        &[
            cvariables::Row {
                name_start: 0,
                name_len: b"shared_var_alpha".len() as u32,
                value_raw: 777,
            },
            cvariables::Row {
                name_start: b"shared_var_alpha".len() as u32,
                name_len: b"shared_var_beta".len() as u32,
                value_raw: 888,
            },
        ],
        b"shared_var_alphashared_var_beta",
    )
    .unwrap();
    let updated_id = updated.names_id;
    assert_ne!(updated_id, id0);
    assert!(snap.replace(0, updated).is_some());
    snap.compact();
    let (_, seed, ce, cn, cid) = snap.get_with_id(0).unwrap();
    assert_eq!(seed, Some(99));
    assert_eq!(cid, updated_id);
    assert_eq!(ce[0].value_raw, 777);
    assert_eq!(ce[1].value_raw, 888);
    assert_eq!(&cn[ce[0].start()..ce[0].start() + ce[0].len()], b"shared_var_alpha");
    assert_eq!(&cn[ce[1].start()..ce[1].start() + ce[1].len()], b"shared_var_beta");
}

#[test]
fn first_walk_publishes_snapshot_for_meta_baseline_on_hour_one() {
    use replay_frame::frame::{BaselineRetention, FrameEncoder, FrameInput, Metrics};

    let bytes = variable_scopes();
    let memory = SliceMemory {
        base: 0,
        bytes: &bytes,
    };
    let mut store = VariableStore::new();
    let mut cap = Capacities::default();
    cap.raise_for_script_variables(VariableDemand {
        scopes: 16,
        entries: 64,
        bytes: 512,
    });
    let mut capture = Captured::with_capacities(&cap);
    let mut encoder = FrameEncoder::new();
    let mut scratch = ScriptVariableComparison::default();

    for hour in 0..=1 {
        walk_variables(
            &memory,
            BASE,
            GAME,
            &mut capture.variables,
            &mut capture.variable_entries,
            &mut capture.variable_names,
            &mut capture.variable_snapshot,
            &mut capture.variable_delta,
            Some(&mut store),
            None,
        );
        if hour == 0 {
            assert!(
                capture.variable_snapshot.is_some(),
                "hour 0 full walk must publish its shallow snapshot for hour 1 meta-baseline diffing"
            );
        }
        let baselines = VariableBaselines {
            scopes: encoder
                .slice_baseline(TableId::ScriptVariables, 1, hour, false)
                .and_then(|(token, rows)| Some((token, rows.rows::<tables::ScriptVariables>()?))),
            names: encoder
                .slice_baseline(TableId::ScriptVariableNames, 1, hour, false)
                .and_then(|(token, rows)| {
                    Some((token, rows.rows::<tables::ScriptVariableNames>()?))
                }),
            values: encoder
                .slice_baseline(TableId::ScriptVariableValues, 1, hour, false)
                .and_then(|(token, rows)| {
                    Some((token, rows.rows::<tables::ScriptVariableValues>()?))
                }),
            values_token: encoder.untracked_slice_token(
                TableId::ScriptVariableValues,
                1,
                hour,
                false,
            ),
        };
        let stamp = Some((encoder.identity(), 1, hour));
        let [scopes, names, values] =
            capture.variables_inputs(capture.variables.outcome, baselines, stamp, &mut scratch);
        if hour == 1 {
            assert!(
                matches!(scratch.work.map(|w| w.path), Some(Path::Changes)),
                "hour 1 with Meta retention must diff against hour 0 snapshot, got {:?}",
                scratch.work.map(|w| w.path)
            );
        }
        let mut frame = FrameInput {
            branch: 1,
            hour,
            tables: std::array::from_fn(|_| unavailable("fixture table").into()),
            metrics: Metrics::default(),
        };
        frame.tables[TableId::ScriptVariables.index()] = scopes;
        frame.tables[TableId::ScriptVariableNames.index()] = names;
        frame.tables[TableId::ScriptVariableValues.index()] = values;
        let mut encoded = std::array::from_fn(|_| None);
        let prepared = encoder
            .prepare_contained_keeping(
                frame,
                false,
                &mut encoded,
                |table| table != TableId::ScriptVariableValues,
                |_, _| Ok(String::new()),
            )
            .unwrap();
        encoder
            .commit_retiring_mode(prepared, |table| {
                if table == TableId::ScriptVariableValues {
                    BaselineRetention::Meta
                } else {
                    BaselineRetention::Full
                }
            })
            .unwrap();
    }
}
