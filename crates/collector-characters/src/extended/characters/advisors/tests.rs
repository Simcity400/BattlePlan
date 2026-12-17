use super::super::tests::{ADDRESS, IMAGE};
#[cfg(test)]
use super::super::{
    characters_test_kit as kit,
    tests::{CHARACTERS, literal, minimal_capacities, pointer, put},
};
use super::*;
use std::collections::BTreeMap;

#[derive(Default)]
pub struct Observer {
    epoch: u64,
    clock: u64,
    changed: BTreeMap<usize, u64>,
    enabled: bool,
}
impl Observer {
    pub fn new() -> Self {
        Self {
            enabled: true,
            ..Default::default()
        }
    }
    #[cfg(test)]
    fn change(&mut self, character: usize) {
        self.clock += 1;
        self.changed.insert(
            ADDRESS + character + ccharacter::ADVISOR_MAP_HEAD,
            self.clock,
        );
    }
}
impl Changes for Observer {
    fn quiet(&self) -> Option<(u64, u64)> {
        self.enabled.then_some((self.epoch, self.clock))
    }
    fn revision(&self, map: usize) -> Option<(u64, u64)> {
        self.enabled
            .then_some((self.epoch, *self.changed.get(&map).unwrap_or(&0)))
    }
}
pub fn context() -> CharactersCopyContext {
    CharactersCopyContext {
        force_full: false,
        base: IMAGE,
        game_state: ADDRESS,
        active: PART_MASKS[2],
    }
}
#[cfg(test)]
fn cache_for(bytes: &[u8]) -> Cache {
    let demand = cadvisor::modifier_demand(&kit::memory(bytes), IMAGE, ADDRESS).unwrap();
    let mut cache = Cache::with_modifier_demand(demand);
    cache.sections = [
        Section::with_capacity(16, 2048, 16),
        Section::with_capacity(16, 2048, 16),
    ];
    cache
}

#[cfg(test)]
fn assert_fresh(cache: &Section, bytes: &[u8]) {
    for entry in &cache.current.entries {
        for row in &cache.current.rows[entry.rows.clone()] {
            assert_eq!(row.modifier_start, row.slot_start + row.slot_len);
            assert!(row.modifier_start >= entry.bytes.start);
        }
    }
    let mut captured = Captured::with_capacities(&minimal_capacities());
    let direct = walk_family(
        &kit::memory(bytes),
        IMAGE,
        ADDRESS,
        captured.family().select(PART_MASKS[2]),
        None,
        None,
    )[2];
    assert_eq!(cache.result.outcome, direct.outcome);
    assert_eq!(cache.result.bytes_len, direct.bytes_len);
    assert_eq!(cache.result.required_bytes, direct.required_bytes);
    let definition = |row: &cadvisor::Row| cadvisor::Row {
        modifier_start: 0,
        modifier_len: 0,
        modifier_recorded: false,
        modifier_failure: None,
        tooltip_start: 0,
        tooltip_len: 0,
        tooltip_recorded: false,
        tooltip_failure: None,
        ..*row
    };
    assert_eq!(
        cache.current.rows[..direct.outcome.len()]
            .iter()
            .map(definition)
            .collect::<Vec<_>>(),
        captured.advisors.rows.rows[..direct.outcome.len()]
            .iter()
            .map(definition)
            .collect::<Vec<_>>()
    );
    assert_eq!(
        cache.current.bytes[..direct.bytes_len],
        captured.advisors.bytes.first[..direct.bytes_len]
    );
}

#[cfg(test)]
fn assert_outer_fresh(cache: &Cache, bytes: &[u8]) {
    assert_outer_matches(cache, &kit::memory(bytes));
}
#[cfg(test)]
fn assert_outer_matches(cache: &Cache, memory: &impl Memory) {
    let mut captured = Captured::with_capacities(&minimal_capacities());
    cache.decode(&mut captured);
    let mut direct = Captured::with_capacities(&minimal_capacities());
    let expected = walk_family(
        memory,
        IMAGE,
        ADDRESS,
        direct.family().select(PART_MASKS[2]),
        None,
        None,
    )[2];
    assert_eq!(cache.result.outcome, expected.outcome);
    direct.advisors.primary(expected);
    assert_eq!(captured.advisors_table(), direct.advisors_table());
}
#[test]
fn unregistered_maps_cannot_use_a_control_only_certificate() {
    let _globals = crate::extended::characters::test_globals();
    struct Unwatched;
    impl Changes for Unwatched {
        fn quiet(&self) -> Option<(u64, u64)> {
            Some((0, 0))
        }
        fn revision(&self, _map: usize) -> Option<(u64, u64)> {
            None
        }
    }
    let mut bytes = super::super::tests::section_fixture();
    let mut cache = cache_for(&bytes);
    for idea in [b"first".as_slice(), b"second", b"third"] {
        literal(&mut bytes, kit::ADV_ROLE + cadvisor::IDEA_TOKEN, idea);
        cache.capture(&kit::memory(&bytes), context(), &Unwatched, None);
        assert_eq!(cache.counts.planned, 0);
        assert_eq!(cache.counts.read, 2);
        assert_outer_fresh(&cache, &bytes);
        cache.prepare();
    }
}
#[cfg(test)]
fn warm(cache: &mut Cache, bytes: &[u8], observer: &Observer) {
    for _ in 0..3 {
        cache.capture(&kit::memory(bytes), context(), observer, None);
        assert_outer_fresh(cache, bytes);
        cache.prepare();
    }
    assert_eq!(cache.counts.planned, 2);
}

#[test]
fn fresh_modifier_cache_changes_without_an_advisor_mutation_hook() {
    let _globals = crate::extended::characters::test_globals();
    use super::super::tests::array;
    let mut bytes = super::super::tests::section_fixture();
    let data = 0x8a00;
    array(
        &mut bytes,
        kit::ADV_ROLE + cadvisor::MODIFIER_ENTRIES,
        data,
        2,
    );
    put(&mut bytes, data, 7_u32.to_le_bytes());
    put(&mut bytes, data + 8, i64::MIN.to_le_bytes());
    put(&mut bytes, data + 16, 7_u32.to_le_bytes());
    put(&mut bytes, data + 24, i64::MAX.to_le_bytes());
    let observer = Observer::new();
    let mut cache = cache_for(&bytes);
    warm(&mut cache, &bytes, &observer);
    put(&mut bytes, data + 8, (-1_i64).to_le_bytes());
    cache.capture(&kit::memory(&bytes), context(), &observer, None);
    assert_eq!(cache.counts.planned, 2);
    assert_outer_fresh(&cache, &bytes);
    let mut captured = Captured::with_capacities(&minimal_capacities());
    bytes.fill(0);
    cache.decode(&mut captured);
    let TableView::Complete(TableRows::AdvisorRoles(rows)) = captured.advisors_table() else {
        panic!("complete advisor roles");
    };
    let cache = rows[0]
        .modifier_cache
        .require("AdvisorRoles.modifier_cache")
        .unwrap()
        .as_ref()
        .unwrap();
    assert_eq!(
        cache.entries,
        [
            replay_data::rows::CachedModifier {
                definition: 7,
                value: -1,
            },
            replay_data::rows::CachedModifier {
                definition: 7,
                value: i64::MAX,
            },
        ]
    );
}

#[test]
fn independent_plans_refresh_country_mutations_aliases_and_roster_growth() {
    let _globals = crate::extended::characters::test_globals();
    use super::super::tests::{MANAGER, array};
    let mut bytes = super::super::tests::section_fixture();
    let mut observer = Observer::new();
    let mut cache = cache_for(&bytes);
    warm(&mut cache, &bytes, &observer);
    array(
        &mut bytes,
        MANAGER + ccharacter_manager::DYNAMIC_CHARACTERS,
        0x8800,
        2,
    );
    pointer(&mut bytes, 0x8808, 0x2300);
    cache.capture(&kit::memory(&bytes), context(), &observer, None);
    assert_eq!(cache.sections[0].counts.planned, 1);
    assert_eq!(cache.sections[1].counts.planned, 0);
    assert_outer_fresh(&cache, &bytes);
    warm(&mut cache, &bytes, &observer);
    put(
        &mut bytes,
        CHARACTERS[0] + ccharacter::COUNTRY,
        99_u32.to_le_bytes(),
    );
    cache.capture(&kit::memory(&bytes), context(), &observer, None);
    assert_eq!(cache.sections[0].counts.planned, 1);
    assert_eq!(cache.sections[1].counts.planned, 1);
    assert_outer_fresh(&cache, &bytes);
    warm(&mut cache, &bytes, &observer);
    literal(&mut bytes, kit::ADV_ROLE + cadvisor::IDEA_TOKEN, b"changed");
    observer.change(CHARACTERS[0]);
    cache.capture(&kit::memory(&bytes), context(), &observer, None);
    assert_eq!(cache.sections[0].counts.read, 1);
    assert_eq!(cache.sections[1].counts.planned, 1);
    assert_outer_fresh(&cache, &bytes);
    pointer(&mut bytes, 0x8800, CHARACTERS[0]);
    cache.capture(&kit::memory(&bytes), context(), &observer, None);
    assert_outer_fresh(&cache, &bytes);
    warm(&mut cache, &bytes, &observer);
    observer.epoch += 1;
    cache.capture(&kit::memory(&bytes), context(), &observer, None);
    assert_eq!(cache.counts.reused, 0);
    assert_outer_fresh(&cache, &bytes);
}


#[test]
fn unchanged_roles_skip_payload_reads_but_country_stays_current() {
    let _globals = crate::extended::characters::test_globals();
    let mut bytes = kit::mapped_fixture();
    let mut cache = Section::with_capacity(8, 512, 8);
    let observer = Observer::new();
    cache.capture(&kit::memory(&bytes), context(), &observer);
    assert_fresh(&cache, &bytes);
    put(
        &mut bytes,
        CHARACTERS[0] + ccharacter::COUNTRY,
        99_u32.to_le_bytes(),
    );
    cache.capture(&kit::memory(&bytes), context(), &observer);
    assert_fresh(&cache, &bytes);
    assert_eq!(
        (cache.counts.reused, cache.counts.read, cache.counts.roles),
        (3, 0, 1)
    );
    assert_eq!(cache.current.rows[0].country, 99);
    bytes.fill(0);
    let mut output = Captured::with_capacities(&minimal_capacities());
    cache.decode(&mut output);
    assert_eq!(output.advisors.rows.rows[0].country, 99);
}
#[test]
fn fresh_control_faults_and_dirty_role_faults_never_reuse_stale_success() {
    let _globals = crate::extended::characters::test_globals();
    let bytes = kit::mapped_fixture();
    let mut observer = Observer::new();
    struct Fault<'a> {
        bytes: &'a [u8],
        address: usize,
        attempts: Cell<usize>,
    }
    impl Memory for Fault<'_> {
        fn copy(&self, address: usize, output: &mut [u8]) -> bool {
            if address <= self.address && self.address < address + output.len() {
                self.attempts.set(self.attempts.get() + 1);
                return false;
            }
            kit::memory(self.bytes).copy(address, output)
        }
    }
    for address in [
        ADDRESS + CHARACTERS[0] + ccharacter::COUNTRY,
        ADDRESS + CHARACTERS[0] + ccharacter::ADVISOR_MAP_HEAD,
        ADDRESS + 0x2430,
        ADDRESS + kit::ADV_ROLE + cadvisor::IDEA_TOKEN,
    ] {
        let mut cache = Section::with_capacity(8, 512, 8);
        cache.capture(&kit::memory(&bytes), context(), &observer);
        observer.change(CHARACTERS[0]);
        let fault = Fault {
            bytes: &bytes,
            address,
            attempts: Cell::new(0),
        };
        cache.capture(&fault, context(), &observer);
        assert!(matches!(cache.result.outcome, Outcome::Unavailable { .. }));
        assert_eq!(fault.attempts.get(), 1);
        assert!(!cache.valid);
    }
}

#[test]
fn tooltip_keys_stay_fresh_under_definition_reuse() {
    let _globals = crate::extended::characters::test_globals();
    let mut bytes = super::super::tests::section_fixture();
    let table = kit::ADV_ROLE + cadvisor::TOOLTIP_KEYS + 8;
    pointer(&mut bytes, table, 0x8b00);
    put(&mut bytes, table + 8, 1_u32.to_le_bytes());
    put(&mut bytes, table + 12, 3_u32.to_le_bytes());
    put(&mut bytes, 0x8b04, [1]);
    literal(&mut bytes, 0x8b08, b"first");
    let observer = Observer::new();
    let mut cache = cache_for(&bytes);
    warm(&mut cache, &bytes, &observer);
    literal(&mut bytes, 0x8b08, b"later");
    cache.capture(&kit::memory(&bytes), context(), &observer, None);
    assert_eq!(cache.counts.planned, 2);
    let mut captured = Captured::with_capacities(&minimal_capacities());
    cache.decode(&mut captured);
    let TableView::Complete(TableRows::AdvisorRoles(rows)) = captured.advisors_table() else {
        panic!("tooltip capture keeps roles");
    };
    assert_eq!(
        rows[0].tooltip_keys,
        replay_data::rows::Recorded::Value(Some(vec![b"later".to_vec()]))
    );
    assert_outer_fresh(&cache, &bytes);
}



#[cfg(test)]
struct Counting<'a> {
    bytes: &'a [u8],
    ranges: Vec<std::ops::Range<usize>>,
    reads: std::sync::atomic::AtomicUsize,
}
#[cfg(test)]
impl<'a> Counting<'a> {
    #[cfg(test)]
    pub fn new(bytes: &'a [u8], ranges: Vec<std::ops::Range<usize>>) -> Self {
        Self {
            bytes,
            ranges,
            reads: Default::default(),
        }
    }
    #[cfg(test)]
    fn reads(&self) -> usize {
        self.reads.load(std::sync::atomic::Ordering::Relaxed)
    }
}
#[cfg(test)]
impl Memory for Counting<'_> {
    fn copy(&self, address: usize, output: &mut [u8]) -> bool {
        let start = address.wrapping_sub(ADDRESS);
        let end = start.saturating_add(output.len());
        if self
            .ranges
            .iter()
            .any(|range| start < range.end && range.start < end)
        {
            self.reads
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        kit::memory(self.bytes).copy(address, output)
    }
}

#[cfg(test)]
fn first_role_entries(cache: &Cache) -> Vec<replay_data::rows::CachedModifier> {
    let mut captured = Captured::with_capacities(&minimal_capacities());
    cache.decode(&mut captured);
    let TableView::Complete(TableRows::AdvisorRoles(rows)) = captured.advisors_table() else {
        panic!("complete advisor roles");
    };
    rows[0]
        .modifier_cache
        .require("AdvisorRoles.modifier_cache")
        .unwrap()
        .as_ref()
        .unwrap()
        .entries
        .clone()
}

#[cfg(test)]
fn two_entry_cache() -> (Vec<u8>, std::ops::Range<usize>) {
    use super::super::tests::array;
    let mut bytes = super::super::tests::section_fixture();
    let data = 0x8a00;
    array(
        &mut bytes,
        kit::ADV_ROLE + cadvisor::MODIFIER_ENTRIES,
        data,
        2,
    );
    put(&mut bytes, data, 7_u32.to_le_bytes());
    put(&mut bytes, data + 8, (-5_i64).to_le_bytes());
    put(&mut bytes, data + 16, 8_u32.to_le_bytes());
    put(&mut bytes, data + 24, 9_i64.to_le_bytes());
    (bytes, data..data + 32)
}

#[cfg(test)]
fn entry(definition: u32, value: i64) -> replay_data::rows::CachedModifier {
    replay_data::rows::CachedModifier { definition, value }
}

#[test]
fn certified_advisor_modifiers_are_carried_until_a_hooked_rebuild() {
    let _globals = crate::extended::characters::test_globals();
    use collector_observers::character_changes::Watches;
    static WATCHES: Watches = Watches::new();
    WATCHES.enable(64);
    let (mut bytes, data) = two_entry_cache();
    let role = kit::ADV_ROLE;
    let watched = || {
        vec![
            role + cadvisor::MODIFIER_ENTRIES..role + cadvisor::MODIFIER_ENTRIES + 16,
            data.clone(),
            role + cadvisor::TOOLTIP_KEYS..role + cadvisor::TOOLTIP_KEYS + 24,
        ]
    };
    let observer = Observer::new();
    let mut cache = cache_for(&bytes);
    cache.modifiers.roles = RoleObservation::with(&WATCHES);
    cache.capture(&kit::memory(&bytes), context(), &observer, None);
    let roles = cache.result.outcome.len() as u64;
    assert!(roles >= 1);
    assert_eq!(
        (
            cache.modifiers.role_counts.reused,
            cache.modifiers.role_counts.read
        ),
        (0, roles)
    );
    assert_outer_fresh(&cache, &bytes);
    cache.prepare();
    let quiet = Counting::new(&bytes, watched());
    cache.capture(&quiet, context(), &observer, None);
    assert_eq!(quiet.reads(), 0, "a carried role is not read");
    assert_eq!(
        (
            cache.modifiers.role_counts.reused,
            cache.modifiers.role_counts.read
        ),
        (roles, 0)
    );
    assert_outer_fresh(&cache, &bytes);
    assert_eq!(first_role_entries(&cache), [entry(7, -5), entry(8, 9)]);
    put(&mut bytes, data.start + 8, (-1_i64).to_le_bytes());
    cache.capture(&kit::memory(&bytes), context(), &observer, None);
    assert_eq!(first_role_entries(&cache), [entry(7, -5), entry(8, 9)]);
    drop(WATCHES.notify(
        Some(ADDRESS + CHARACTERS[0]),
        engine_mutations::character_role_mutations::ADVISOR_MODIFIERS,
    ));
    let rebuilt = Counting::new(&bytes, watched());
    cache.capture(&rebuilt, context(), &observer, None);
    assert!(rebuilt.reads() > 0);
    assert_eq!(cache.modifiers.role_counts.read, 1);
    assert_eq!(cache.modifiers.role_counts.reused, roles - 1);
    assert_outer_fresh(&cache, &bytes);
    assert_eq!(first_role_entries(&cache), [entry(7, -1), entry(8, 9)]);
    WATCHES.boundary(true);
    cache.capture(&kit::memory(&bytes), context(), &observer, None);
    assert_eq!(
        (
            cache.modifiers.role_counts.reused,
            cache.modifiers.role_counts.read
        ),
        (0, roles)
    );
    assert_outer_fresh(&cache, &bytes);
}
