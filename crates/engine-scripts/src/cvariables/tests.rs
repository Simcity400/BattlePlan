use super::*;
use engine_native_memory::memory::SliceMemory;

const BASE: usize = 0x1400_0000;
const CONTAINER: usize = BASE + 0x100;
const STORAGE_ADDRESS: usize = BASE + 0x200;
const TAIL: usize = 5;
const SLOTS: usize = 8 + TAIL;

fn fixture(count: u32) -> Vec<u8> {
    let mut bytes = vec![0; 0x1000];
    put64(&mut bytes, 0x100, (BASE + VTABLE_RVA.0) as u64);
    put64(&mut bytes, 0x118, STORAGE_ADDRESS as u64);
    put32(&mut bytes, 0x120, count);
    put32(&mut bytes, 0x124, 7);
    bytes[0x128] = TAIL as u8;
    bytes[0x200 + SLOTS * variable_hash_node::STRIDE + variable_hash_node::DISTANCE] = 0xff;
    bytes
}

fn put32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn put64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn node(bytes: &mut [u8], index: usize, hash: u32, key: &[u8], value: i64) {
    let offset = 0x200 + index * variable_hash_node::STRIDE;
    put32(bytes, offset, hash);
    bytes[offset + variable_hash_node::DISTANCE] = (index - (hash & 7) as usize + 1) as u8;
    put64(bytes, offset + 0x18, key.len() as u64);
    if key.len() <= 15 {
        bytes[offset + variable_hash_node::KEY..offset + variable_hash_node::KEY + key.len()]
            .copy_from_slice(key);
        put64(bytes, offset + 0x20, 15);
    } else {
        put64(
            bytes,
            offset + variable_hash_node::KEY,
            (BASE + 0x900) as u64,
        );
        bytes[0x900..0x900 + key.len()].copy_from_slice(key);
        put64(bytes, offset + 0x20, key.len() as u64);
    }
    put64(bytes, offset + variable_hash_node::VALUE, value as u64);
}

fn run(bytes: &[u8], output: &mut Vec<Row>, names: &mut Vec<u8>) -> NameWalk {
    walk(
        &SliceMemory { base: BASE, bytes },
        BASE,
        CONTAINER,
        output,
        names,
    )
}

#[test]
fn holes_probe_overflow_and_literal_bytes_preserve_exact_values() {
    let mut bytes = fixture(3);
    node(&mut bytes, 2, 2, b"", i64::MIN);
    node(&mut bytes, 7, 7, b"\xff\0x", -100_001);
    node(&mut bytes, 8, 7, b"long_variable_key_bytes", i64::MAX);
    let stale = 0x200 + variable_hash_node::STRIDE;
    bytes[stale + variable_hash_node::KEY..stale + variable_hash_node::KEY + 3]
        .copy_from_slice(b"old");
    put64(&mut bytes, stale + 0x18, 3);
    put64(&mut bytes, stale + 0x20, 15);
    let mut output = vec![Row::default(); 3];
    let mut names = vec![0; 64];
    let result = run(&bytes, &mut output, &mut names);
    assert_eq!(result.outcome, Outcome::Rows { len: 3 });
    assert_eq!(result.bytes_len, 26);
    assert_eq!(&names[..3], b"\xff\0x");
    assert_eq!(&names[3..26], b"long_variable_key_bytes");
    assert_eq!(
        output.iter().map(|row| row.value_raw).collect::<Vec<_>>(),
        [i64::MIN, -100_001, i64::MAX]
    );
    assert_eq!(output[0].name_len, 0);
}

#[test]
fn declared_count_probe_law_and_end_sentinel_are_all_checked() {
    let mut bytes = fixture(1);
    node(&mut bytes, 3, 3, b"x", 7);
    let original = bytes.clone();
    let mut output = vec![Row::default(); 2];
    let mut names = vec![0; 16];
    for (offset, replacement) in [
        (0x120, 0),
        (0x120, 2),
        (0x124, 6),
        (0x128, 4),
        (
            0x200 + SLOTS * variable_hash_node::STRIDE + variable_hash_node::DISTANCE,
            0,
        ),
        (
            0x200 + 3 * variable_hash_node::STRIDE + variable_hash_node::DISTANCE,
            2,
        ),
        (
            0x200 + 3 * variable_hash_node::STRIDE + variable_hash_node::DISTANCE,
            0xff,
        ),
    ] {
        bytes.copy_from_slice(&original);
        bytes[offset] = replacement;
        assert!(matches!(
            run(&bytes, &mut output, &mut names).outcome,
            Outcome::Unavailable { .. }
        ));
    }
}

#[test]
fn scoped_walk_keeps_alias_identity_literal_keys_and_authenticated_empty_scopes() {
    let mut bytes = scope_fixture();
    let seeds = [0, u32::MAX, 1, 0x8000_0000, 9];
    for (container, seed) in [
        0xa000,
        0xb000,
        0xc000,
        0x8000 + ccharacter::VARIABLES,
        0x9000 + ccharacter::VARIABLES,
    ]
    .into_iter()
    .zip(seeds)
    {
        put32(&mut bytes, container + SEED, seed);
    }
    let mut scopes = vec![ScopeRow::default(); 5];
    let mut entries = vec![Row::default(); 4];
    let mut names = vec![0; 6];
    let captured = walk_scopes(
        &SliceMemory {
            base: BASE,
            bytes: &bytes,
        },
        BASE,
        BASE + 0x1000,
        &mut scopes,
        &mut entries,
        &mut names,
    );
    assert_eq!(
        captured,
        ScopeWalk {
            outcome: Outcome::Rows { len: 5 },
            entries_len: 4,
            required_entries: 4,
            bytes_len: 6,
            required_bytes: 6
        }
    );
    assert_eq!(
        scopes.iter().map(|row| row.scope).collect::<Vec<_>>(),
        [
            Scope::Global,
            Scope::Country(2),
            Scope::State(1),
            Scope::Character(44),
            Scope::Character(45)
        ]
    );
    assert_eq!(scopes[2].entries_len, 0);
    assert_eq!(scopes[4].entries_len, 0);
    assert_eq!(scopes.iter().map(|row| row.seed).collect::<Vec<_>>(), seeds.map(Some));
    assert_eq!(
        entries.iter().map(|row| row.value_raw).collect::<Vec<_>>(),
        [i64::MIN, i64::MAX, -100001, 300_000]
    );
    assert_eq!(names, [b'g', b'g', 0xff, 0, b'x', b'c']);
    assert_eq!(entries.iter().map(|row| row.name_start).collect::<Vec<_>>(), [0, 1, 2, 5]);
}

#[test]
fn the_scope_count_counts_every_scope_and_a_bad_later_scope_invalidates_everything() {
    let mut bytes = scope_fixture();
    let mut scopes = vec![ScopeRow::default(); 5];
    let mut entries = vec![Row::default(); 4];
    let mut names = vec![0; 6];
    let captured = count_scopes(
        &SliceMemory {
            base: BASE,
            bytes: &bytes,
        },
        BASE,
        BASE + 0x1000,
    );
    assert_eq!(
        captured.outcome,
        Outcome::Truncated {
            len: 0,
            unread_rows: 5
        }
    );
    assert_eq!((captured.required_entries, captured.required_bytes), (4, 6));
    put64(&mut bytes, 0x7000 + cstate::VARIABLES, 0);
    let captured = walk_scopes(
        &SliceMemory {
            base: BASE,
            bytes: &bytes,
        },
        BASE,
        BASE + 0x1000,
        &mut scopes,
        &mut entries,
        &mut names,
    );
    assert_eq!(
        captured.outcome,
        Outcome::Unavailable {
            reason: "script variable scope root is null"
        }
    );
    assert_eq!((captured.entries_len, captured.bytes_len), (0, 0));
}

fn scope_fixture() -> Vec<u8> {
    let mut bytes = vec![0; 0xd000];
    for (offset, data, count) in [
        (cgame_state::COUNTRIES, 0x2000, 3),
        (cgame_state::COUNTRY_LINKS, 0x2100, 3),
        (cgame_state::STATES, 0x2200, 3),
    ] {
        put64(&mut bytes, 0x1000 + offset, (BASE + data) as u64);
        put32(&mut bytes, 0x1000 + offset + 8, count);
        put32(&mut bytes, 0x1000 + offset + 12, count);
    }
    for slot in [1, 2] {
        put64(&mut bytes, 0x2000 + slot * 8, (BASE + 0x4000) as u64);
        put32(&mut bytes, 0x2100 + slot * 4, 1);
    }
    put64(&mut bytes, 0x4000, (BASE + ccountry::VTABLE_RVA.0) as u64);
    put32(&mut bytes, 0x4000 + ccountry::ID, 2);
    put64(&mut bytes, 0x2208, (BASE + 0x7000) as u64);
    put64(&mut bytes, 0x7000, (BASE + cstate::VTABLE_RVA.0) as u64);
    put32(&mut bytes, 0x7000 + cstate::ID, 1);
    for (root, offset, container, count) in [
        (0x1000, cgame_state::GLOBAL_VARIABLES, 0xa000, 1),
        (0x4000, ccountry::VARIABLES, 0xb000, 2),
        (0x7000, cstate::VARIABLES, 0xc000, 0),
    ] {
        let mut block = fixture(count);
        if count != 0 {
            node(
                &mut block,
                0,
                0,
                b"g",
                if count == 1 { i64::MIN } else { i64::MAX },
            );
        }
        if count == 2 {
            node(&mut block, 1, 1, b"\xff\0x", -100001);
        }
        bytes[container - 0x100..container + 0xf00].copy_from_slice(&block);
        put64(&mut bytes, root + offset, (BASE + container) as u64);
        put64(
            &mut bytes,
            container + STORAGE,
            (BASE + container + 0x100) as u64,
        );
    }
    let container = 0x8000 + ccharacter::VARIABLES;
    let mut block = fixture(1);
    node(&mut block, 0, 0, b"c", 300_000);
    bytes[container - 0x100..container + 0xf00].copy_from_slice(&block);
    put64(
        &mut bytes,
        container + STORAGE,
        (BASE + container + 0x100) as u64,
    );
    let empty = 0x9000 + ccharacter::VARIABLES;
    put64(&mut bytes, empty, (BASE + VTABLE_RVA.0) as u64);
    put64(
        &mut bytes,
        empty + STORAGE,
        (BASE + EMPTY_STORAGE_RVA.0) as u64,
    );
    put64(
        &mut bytes,
        0x1000 + cgame_state::CHARACTER_MANAGER,
        (BASE + 0x5000) as u64,
    );
    put64(
        &mut bytes,
        0x5000,
        (BASE + ccharacter_manager::VTABLE_RVA.0) as u64,
    );
    let historical = 0x5000 + ccharacter_manager::HISTORICAL_CHARACTERS;
    put64(&mut bytes, historical, (BASE + 0x5100) as u64);
    put32(&mut bytes, historical + 8, 2);
    put32(&mut bytes, historical + 12, 2);
    for (index, (character, id)) in [(0x8000_usize, 44_u32), (0x9000, 45)]
        .into_iter()
        .enumerate()
    {
        put64(&mut bytes, 0x5100 + index * 8, (BASE + character) as u64);
        put64(
            &mut bytes,
            character,
            (BASE + ccharacter::VTABLE_RVA.0) as u64,
        );
        put32(
            &mut bytes,
            character + ccharacter::TYPE,
            ccharacter::REFERENCE_TYPE,
        );
        put32(&mut bytes, character + ccharacter::ID, id);
    }
    bytes
}

#[test]
fn scoped_seed_failure_preserves_entries_and_distinguishes_unknown_from_zero() {
    struct SeedFault<'a>(SliceMemory<'a>);
    impl Memory for SeedFault<'_> {
        fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
            if address == BASE + 0xb000 + SEED && destination.len() == 4 {
                false
            } else {
                self.0.copy(address, destination)
            }
        }
    }
    let bytes = scope_fixture();
    let mut scopes = vec![ScopeRow::default(); 5];
    let mut entries = vec![Row::default(); 4];
    let mut names = vec![0; 6];
    let captured = walk_scopes(
        &SeedFault(SliceMemory {
            base: BASE,
            bytes: &bytes,
        }),
        BASE,
        BASE + 0x1000,
        &mut scopes,
        &mut entries,
        &mut names,
    );
    assert_eq!(captured.outcome, Outcome::Rows { len: 5 });
    assert_eq!(captured.entries_len, 4);
    assert_eq!(scopes[0].seed, Some(0));
    assert_eq!(scopes[1].seed, None);
    assert_eq!(scopes[1].entries_len, 2);
    assert_eq!(entries[1].value_raw, i64::MAX);
    assert_eq!(names, [b'g', b'g', 0xff, 0, b'x', b'c']);
}



