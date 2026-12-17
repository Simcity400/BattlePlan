use super::*;
use engine_land_inputs::{
    ncombat_log_cequipment_loss as loss, ncombat_log_cmanager as manager,
    ncombat_log_corders_group_logs as group,
};
use engine_native::cequipment_variant::{self as variant, pool as pool};
use engine_native_parts::equipment_entry;
use std::cell::Cell;


const GAME_STATE: usize = 0x1000;
const SIGNAL: i64 = 123;
const DATE: i32 = 60_759_374;

struct Fixture {
    blocks: BTreeMap<usize, Vec<u8>>,
    next: usize,
    unreadable: Option<usize>,
}
impl Memory for Fixture {
    fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
        if self
            .unreadable
            .is_some_and(|p| (address..address.saturating_add(destination.len())).contains(&p))
        {
            return false;
        }
        let Some((&start, bytes)) = self.blocks.range(..=address).next_back() else {
            return false;
        };
        let offset = address - start;
        let Some(source) = bytes.get(offset..offset + destination.len()) else {
            return false;
        };
        destination.copy_from_slice(source);
        true
    }
}
impl Fixture {
    fn new() -> Self {
        let mut f = Self {
            blocks: BTreeMap::from([(GAME_STATE, vec![0; 0x1000])]),
            next: 0x10000,
            unreadable: None,
        };
        f.managers(&[]);
        f
    }
    fn alloc(&mut self, size: usize) -> usize {
        let pointer = self.next;
        self.next += size + 16;
        self.blocks.insert(pointer, vec![0; size]);
        pointer
    }
    fn put(&mut self, address: usize, value: &[u8]) {
        let (&start, bytes) = self.blocks.range_mut(..=address).next_back().unwrap();
        bytes[address - start..address - start + value.len()].copy_from_slice(value);
    }
    fn word(&mut self, address: usize, value: u64) {
        self.put(address, &value.to_le_bytes());
    }
    fn int(&mut self, address: usize, value: i32) {
        self.put(address, &value.to_le_bytes());
    }
    fn array(&mut self, address: usize, pointer: usize, count: usize) {
        self.word(address, pointer as u64);
        self.int(address + 8, count as i32);
        self.int(address + 12, count as i32);
    }
    fn pointers(&mut self, address: usize, pointers: &[usize]) {
        let list = self.alloc(pointers.len() * 8);
        for (i, &pointer) in pointers.iter().enumerate() {
            self.word(list + i * 8, pointer as u64);
        }
        self.array(address, list, pointers.len());
    }
    fn managers(&mut self, countries: &[(u32, Vec<usize>)]) {
        let mut pointers = vec![0];
        for (country, groups) in countries {
            let p = self.alloc(manager::SIZE);
            self.word(p, manager::VTABLE_RVA.0 as u64);
            self.int(p + manager::COUNTRY, *country as i32);
            self.pointers(p + manager::GROUPS, groups);
            pointers.push(p);
        }
        self.pointers(
            GAME_STATE + engine_native::cgame_state::COMBAT_LOGS,
            &pointers,
        );
    }
    fn group(&mut self, id: u32) -> usize {
        let p = self.alloc(group::SIZE);
        self.word(p, group::VTABLE_RVA.0 as u64);
        self.word(
            p + group::GROUP,
            (u64::from(id) << 32) | u64::from(engine_native::corders_group::REFERENCE_TYPE),
        );
        p
    }
    fn manpower(&mut self, group: usize, values: &[[i32; 3]]) -> Vec<usize> {
        let pointers: Vec<_> = values
            .iter()
            .enumerate()
            .map(|(i, values)| {
                let p = self.alloc(native::MANPOWER_SIZE);
                self.word(p, native::MANPOWER_VTABLE_RVA.0 as u64);
                self.int(p + loss::DATE, DATE + i as i32);
                for (index, &value) in values.iter().enumerate() {
                    self.int(p + native::MANPOWER_LOSSES + index * 4, value);
                }
                p
            })
            .collect();
        self.pointers(group + native::MANPOWER, &pointers);
        pointers
    }
    fn equipment(&mut self, owner: usize, amounts: &[i64]) {
        let v = self.alloc(16);
        self.word(v, engine_native_parts::equipment_variant_identity::VTABLE_RVA.0 as u64);
        self.word(
            v + 8,
            u64::from(variant::REFERENCE_TYPE) | (u64::from(u32::MAX) << 32),
        );
        let items = self.alloc(amounts.len() * equipment_entry::STRIDE);
        for (i, &amount) in amounts.iter().enumerate() {
            self.word(items + i * equipment_entry::STRIDE, v as u64);
            self.word(
                items + i * equipment_entry::STRIDE + equipment_entry::AMOUNT,
                amount as u64,
            );
        }
        self.array(owner + pool::ITEMS, items, amounts.len());
        let allocation = self.alloc(24);
        self.word(allocation + 16, 1);
        self.array(owner + pool::ALLOCATIONS, allocation, 1);
    }
    fn month(&mut self, group: usize, kind: usize, amounts: &[i64]) {
        let p = self.alloc(loss::SIZE);
        self.word(p, loss::VTABLE_RVA.0 as u64);
        self.int(p + loss::DATE, DATE);
        self.int(
            p + loss::REASON,
            if kind < group::REASON_COUNT {
                kind as i32
            } else {
                0
            },
        );
        self.word(p + loss::POOL, pool::VTABLE_RVA.0 as u64);
        self.put(p + loss::POOL + pool::ALLOW_ZERO, &[1]);
        self.equipment(p + loss::POOL, amounts);
        self.pointers(group + event::ARRAYS[kind], &[p]);
    }
    fn references(&mut self, group: usize, sides: &[u8]) {
        let entries = self.alloc(sides.len() * 8);
        for (i, &side) in sides.iter().enumerate() {
            self.int(entries + i * 8, 0);
            self.put(entries + i * 8 + 4, &[side]);
        }
        self.array(group + native::REFERENCES, entries, sides.len());
    }
    fn battle(&mut self, count: i16) -> usize {
        self.blocks.insert(
            native::BATTLE_POOL_RVA.0,
            vec![0; 3 * engine_native_memory::cpdx_array::STRIDE],
        );
        let p = self.alloc(native::BATTLE_SIZE);
        self.word(p, native::BATTLE_VTABLE_RVA.0 as u64);
        self.int(p + native::BATTLE_DATE, DATE);
        self.int(p + native::BATTLE_PROVINCE, 53);
        self.put(p + native::BATTLE_FLAGS, &[2, 0, 1, 255]);
        for (i, offset) in [native::BATTLE_ATTACKER, native::BATTLE_DEFENDER]
            .into_iter()
            .enumerate()
        {
            let side = p + offset;
            self.word(side, native::SIDE_VTABLE_RVA.0 as u64);
            self.int(side + native::SIDE_MANPOWER, i32::MIN + i as i32);
            self.word(side + native::SIDE_AIR_FACTOR, i64::MIN as u64);
            self.word(side + native::SIDE_LEADER, 67 | (9 << 32));
            for offset in [
                native::SIDE_EQUIPMENT,
                native::SIDE_CAPTURED_BY_ENEMY,
                native::SIDE_RECOVERED,
            ] {
                self.word(side + offset, pool::VTABLE_RVA.0 as u64);
            }
            self.equipment(side + native::SIDE_EQUIPMENT, &[i64::MIN, 0, i64::MAX]);
            let modifiers = self.alloc(16);
            self.word(modifiers, native::MODIFIER_HOURS_VTABLE_RVA.0 as u64);
            self.int(modifiers + 8, -1);
            self.int(modifiers + 12, i32::MAX);
            self.array(side + native::SIDE_MODIFIERS, modifiers, 1);
            let countries = self.alloc(8);
            self.int(countries, 7);
            self.int(countries + 4, 7);
            self.array(side + native::SIDE_COUNTRIES, countries, 2);
        }
        self.array(native::BATTLE_POOL_RVA.0, p, 1);
        let counts = self.alloc(2);
        self.put(counts, &count.to_le_bytes());
        self.array(native::BATTLE_COUNTS_RVA.0, counts, 1);
        let used = self.alloc(1);
        self.put(used, &[u8::from(count > 0)]);
        self.array(native::BATTLE_USED_RVA.0, used, 1);
        p
    }
    fn complete(&mut self) -> (usize, usize) {
        let g = self.group(9);
        let manpower = self.manpower(g, &[[i32::MIN, 0, i32::MAX]])[0];
        self.month(g, 0, &[]);
        self.month(g, 5, &[i64::MIN, 0, i64::MAX]);
        let t = self.alloc(native::TEMPLATE_SIZE);
        self.word(t, native::TEMPLATE_VTABLE_RVA.0 as u64);
        self.word(t + native::TEMPLATE_REFERENCE, 52 | (7 << 32));
        self.int(t + native::TEMPLATE_DATE, DATE);
        self.int(t + native::TEMPLATE_WINS, -1);
        self.int(t + native::TEMPLATE_TOTAL, 5);
        self.pointers(g + native::TEMPLATES, &[t]);
        self.references(g, &[1, 0]);
        self.battle(2);
        self.managers(&[(7, vec![g])]);
        (g, manpower)
    }
}
fn witness(revision: u64, lost: u64) -> Option<history_events::Witness> {
    Some(history_events::Witness { revision, lost })
}
fn capture(
    state: &mut State,
    f: &impl Memory,
    signal: i64,
    w: Option<history_events::Witness>,
) -> Captured {
    state.begin_observed(signal, false, w);
    if let Err(reason) = state.acquire_observed(f, 0, GAME_STATE, || w) {
        state.refuse(reason);
    }
    let mut captured = Captured::new();
    state.snapshot(&mut captured);
    captured
}
fn views(c: &mut Conversion, batch: &Captured) -> Views {
    assert_eq!(batch.failure, None);
    c.apply(batch).unwrap();
    c.held.snapshot()
}

fn encoded(views: &Views) -> Vec<Vec<u8>> {
    views
        .iter()
        .map(|view| {
            let mut bytes = Vec::new();
            view.as_ref().unwrap().encode_rows(&mut bytes).unwrap();
            bytes
        })
        .collect()
}
fn captured_entries(
    state: &mut State,
    f: &impl Memory,
    w: Option<history_events::Witness>,
    entries: &[history_events::Logged],
) -> Captured {
    state.begin_observed(SIGNAL, false, w);
    if !state.full
        && let Err(reason) = state.incremental(SIGNAL, entries)
    {
        state.recover(reason);
    }
    if let Err(reason) = state.acquire_observed(f, 0, GAME_STATE, || w) {
        state.refuse(reason);
    }
    let mut batch = Captured::new();
    state.snapshot(&mut batch);
    batch
}
fn logged(facts: &[event::Fact]) -> Vec<history_events::Logged> {
    facts
        .iter()
        .enumerate()
        .map(|(order, &fact)| history_events::Logged {
            order: order as u64 + 1,
            signal: SIGNAL,
            fact,
        })
        .collect()
}
struct NoFullWalk<'a>(&'a Fixture);
impl Memory for NoFullWalk<'_> {
    fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
        assert_ne!(
            address,
            GAME_STATE + engine_native::cgame_state::COMBAT_LOGS,
            "incremental hour walked retained history"
        );
        self.0.copy(address, destination)
    }
}

#[test]
fn incremental_wartime_hours_read_only_changed_slots_and_never_walk_retained_groups() {
    let mut f = Fixture::new();
    let (g, manpower) = f.complete();
    let mut state = State::new();
    let mut c = Conversion::new();
    assert!(
        views(&mut c, &capture(&mut state, &f, SIGNAL, witness(0, 0)))
            .iter()
            .all(Result::is_ok)
    );
    for hour in 1..=24 {
        f.int(manpower + native::MANPOWER_LOSSES, hour);
        let mut facts = Vec::new();
        event::last_manpower(&f, 0, g, &mut |fact| facts.push(fact)).unwrap();
        facts.push(event::Fact {
            kind: event::COUNT,
            root: 0,
            ..Default::default()
        });
        let batch = captured_entries(
            &mut state,
            &NoFullWalk(&f),
            witness(hour as u64, 0),
            &logged(&facts),
        );
        assert!(!batch.full);
        assert_eq!(batch.batch.counts, [(0, 2)]);
        let actual = views(&mut c, &batch);
        let expected = capture(&mut State::new(), &f, SIGNAL, witness(hour as u64, 0));
        assert_eq!(
            encoded(&actual),
            encoded(&views(&mut Conversion::new(), &expected))
        );
    }
}

#[test]
fn loss_rebuilds_every_retained_table_at_the_same_hour_without_changing_native_values() {
    let mut f = Fixture::new();
    f.complete();
    let mut state = State::new();
    let mut c = Conversion::new();
    let before = views(&mut c, &capture(&mut state, &f, SIGNAL, witness(1, 0)));
    assert!(before.iter().all(|v| !v.as_ref().unwrap().is_empty()));
    let batch = capture(&mut state, &f, SIGNAL, witness(1, 2));
    assert!(batch.full);
    let after = views(&mut c, &batch);
    for (old, new) in before.iter().zip(&after) {
        assert_eq!(old.as_ref().unwrap(), new.as_ref().unwrap());
    }
    let TableRows::CombatLogManpower(manpower) = after[2].as_ref().unwrap().as_ref() else {
        panic!()
    };
    assert_eq!(
        (
            manpower[0].losses_0,
            manpower[0].losses_1,
            manpower[0].losses_2
        ),
        (i32::MIN, 0, i32::MAX)
    );
    let TableRows::CombatLogTemplates(templates) = after[3].as_ref().unwrap().as_ref() else {
        panic!()
    };
    assert_eq!((templates[0].wins, templates[0].total), (-1, 5));
    let TableRows::CombatLogReferences(references) = after[4].as_ref().unwrap().as_ref() else {
        panic!()
    };
    assert_eq!(references.len(), 2);
    assert_eq!(references[0].battle, references[1].battle);
    assert_ne!(references[0].attacker, references[1].attacker);
    let TableRows::CombatLogBattles(battles) = after[5].as_ref().unwrap().as_ref() else {
        panic!()
    };
    assert_eq!(battles[0].flags, [2, 0, 1, 255]);
    let TableRows::CombatLogBattleEquipment(equipment) = after[8].as_ref().unwrap().as_ref() else {
        panic!()
    };
    assert_eq!(
        equipment.iter().map(|r| r.amount_raw).collect::<Vec<_>>(),
        [i64::MIN, 0, i64::MAX, i64::MIN, 0, i64::MAX]
    );
}

#[test]
fn a_failed_recovery_stays_unavailable_and_retries_at_the_first_readable_hour() {
    let mut f = Fixture::new();
    let (_, p) = f.complete();
    let mut state = State::new();
    let mut c = Conversion::new();
    assert!(
        views(&mut c, &capture(&mut state, &f, SIGNAL, witness(1, 0)))
            .iter()
            .all(Result::is_ok)
    );
    f.unreadable = Some(p + native::MANPOWER_LOSSES);
    let failed = capture(&mut state, &f, SIGNAL, witness(2, 2));
    assert!(
        failed
            .outcomes()
            .iter()
            .all(|o| matches!(o, Outcome::Unavailable { .. }))
    );
    assert!(!state.available);
    f.unreadable = None;
    let recovered = capture(&mut state, &f, SIGNAL, witness(2, 2));
    assert!(recovered.full);
    assert!(views(&mut c, &recovered).iter().all(|v| v.is_ok()));
}

#[test]
fn prune_reset_and_load_replace_old_groups_and_reused_battle_slots_exactly() {
    let mut f = Fixture::new();
    let (old, _) = f.complete();
    let mut state = State::new();
    let mut c = Conversion::new();
    assert!(
        views(&mut c, &capture(&mut state, &f, SIGNAL, witness(1, 0)))
            .iter()
            .all(Result::is_ok)
    );
    f.month(old, 5, &[]);
    f.references(old, &[0]);
    let reused = f.battle(1);
    f.int(reused + native::BATTLE_DATE, DATE + 1);
    f.int(reused + native::BATTLE_PROVINCE, 99);
    let batch = capture(&mut state, &f, SIGNAL, witness(5, 1));
    let rows = views(&mut c, &batch);
    assert_eq!(rows[4].as_ref().unwrap().len(), 1);
    assert!(rows[6].as_ref().unwrap().is_empty());
    let TableRows::CombatLogBattles(battles) = rows[5].as_ref().unwrap().as_ref() else {
        panic!()
    };
    assert_eq!(battles[0].reference_count, 1);
    assert_eq!((battles[0].date, battles[0].province), (DATE + 1, 99));
    f.managers(&[]);
    for at in [
        native::BATTLE_POOL_RVA.0,
        native::BATTLE_COUNTS_RVA.0,
        native::BATTLE_USED_RVA.0,
    ] {
        f.int(at + 12, 0);
    }
    assert!(
        views(&mut c, &capture(&mut state, &f, SIGNAL, witness(6, 2)))
            .iter()
            .all(|v| v.as_ref().unwrap().is_empty())
    );
    let replacement = old;
    f.put(replacement, &vec![0; group::SIZE]);
    f.word(replacement, group::VTABLE_RVA.0 as u64);
    f.word(
        replacement + group::GROUP,
        (19 << 32) | u64::from(engine_native::corders_group::REFERENCE_TYPE),
    );
    f.manpower(replacement, &[[0, -1, 0]]);
    f.managers(&[(1_500, vec![replacement])]);
    let loaded = capture(&mut state, &f, SIGNAL + 1, witness(6, 2));
    assert!(loaded.full);
    let rows = views(&mut c, &loaded);
    assert_eq!(rows[0].as_ref().unwrap().len(), 1);
    assert!(rows[4].as_ref().unwrap().is_empty());
    assert!(rows[5].as_ref().unwrap().is_empty());
    assert!(rows[6].as_ref().unwrap().is_empty());
}

#[test]
fn missing_or_changed_writer_witness_refuses_instead_of_publishing_a_partial_baseline() {
    let mut f = Fixture::new();
    f.complete();
    let mut state = State::new();
    let batch = capture(&mut state, &f, SIGNAL, None);
    assert!(
        batch
            .outcomes()
            .iter()
            .all(|o| matches!(o, Outcome::Unavailable { .. }))
    );
    state.begin_observed(SIGNAL, false, witness(1, 0));
    let observations = Cell::new(0);
    let result = state.acquire_observed(&f, 0, GAME_STATE, || {
        observations.set(observations.get() + 1);
        witness(observations.get(), 0)
    });
    state.refuse(result.unwrap_err());
    let mut failed = Captured::new();
    state.snapshot(&mut failed);
    assert!(
        failed
            .outcomes()
            .iter()
            .all(|o| matches!(o, Outcome::Unavailable { .. }))
    );
    let recovered = capture(&mut state, &f, SIGNAL, witness(2, 0));
    assert_eq!(recovered.failure, None);
    assert!(recovered.full);
}

#[test]
fn a_skipped_conversion_requests_a_fresh_native_baseline_even_without_another_writer() {
    let mut f = Fixture::new();
    f.complete();
    let mut state = State::new();
    let mut c = Conversion::new();
    let retry = AtomicBool::new(false);
    let first = capture(&mut state, &f, SIGNAL, witness(1, 0));
    let expected = first.convert(&mut c, &retry);
    capture(&mut state, &f, SIGNAL, witness(1, 0));
    let skipped = capture(&mut state, &f, SIGNAL, witness(1, 0));
    assert!(skipped.convert(&mut c, &retry).iter().all(Result::is_err));
    assert!(retry.load(Ordering::Acquire));
    state.begin_observed(SIGNAL, retry.swap(false, Ordering::AcqRel), witness(1, 0));
    state
        .acquire_observed(&f, 0, GAME_STATE, || witness(1, 0))
        .unwrap();
    let mut recovered = Captured::new();
    state.snapshot(&mut recovered);
    assert!(recovered.full);
    let actual = recovered.convert(&mut c, &retry);
    for (old, new) in expected.iter().zip(&actual) {
        assert_eq!(old.as_ref().unwrap(), new.as_ref().unwrap());
    }
    assert!(!retry.load(Ordering::Acquire));
}

#[test]
fn retained_history_recovers_independently_of_unreadable_own_equipment_payloads() {
    let mut f = Fixture::new();
    let (g, _) = f.complete();
    f.month(g, 0, &[17]);
    let months = engine_native_memory::cpdx_array::Array::read(&f, g + group::REASONS, 8).unwrap();
    let month = engine_native_memory::read::<u64>(&f, months.data).unwrap() as usize;
    let equipment = engine_native_memory::cpdx_array::Array::read(
        &f,
        month + loss::POOL + pool::ITEMS,
        equipment_entry::STRIDE,
    )
    .unwrap();
    f.unreadable = Some(equipment.data);
    let mut memo = manager::VariantMemo::default();
    let own = manager::walk(
        &f,
        0,
        GAME_STATE,
        |_| Some(manager::Months::All),
        &mut vec![manager::Row::default()],
        &mut memo,
    );
    assert!(matches!(own, Outcome::Unavailable { .. }));
    let mut state = State::new();
    let recovered = capture(&mut state, &f, SIGNAL, witness(3, 2));
    let mut c = Conversion::new();
    assert!(
        views(&mut c, &recovered)
            .iter()
            .all(|v| !v.as_ref().unwrap().is_empty())
    );
}

#[test]
fn witnessed_release_and_slot_reuse_stay_incremental_and_byte_identical() {
    let mut f = Fixture::new();
    let (g, _) = f.complete();
    let mut state = State::new();
    let mut c = Conversion::new();
    assert!(
        views(&mut c, &capture(&mut state, &f, SIGNAL, witness(0, 0)))
            .iter()
            .all(Result::is_ok)
    );
    let p = f.battle(2);
    f.int(p + native::BATTLE_PROVINCE, 99);
    let mut facts = vec![
        event::Fact {
            kind: event::PREFIX_REMOVED,
            root: g as u64,
            item: 8,
            values: [2, 0, 0, 0, 0],
        },
        event::Fact {
            kind: event::RELEASE,
            root: 0,
            ..Default::default()
        },
    ];
    event::battle(&f, 0, p, 1234, &mut |fact| facts.push(fact)).unwrap();
    facts.push(event::Fact {
        kind: event::SLOT,
        root: 1234,
        item: 0,
        ..Default::default()
    });
    facts.push(event::Fact {
        kind: event::REFERENCE,
        root: g as u64,
        item: 0,
        values: [0, 1, 0, 0, 0],
    });
    facts.push(event::Fact {
        kind: event::REFERENCE,
        root: g as u64,
        item: 1,
        values: [0, 0, 0, 0, 0],
    });
    facts.push(event::Fact {
        kind: event::COUNT,
        root: 0,
        ..Default::default()
    });
    let batch = captured_entries(&mut state, &NoFullWalk(&f), witness(1, 0), &logged(&facts));
    assert!(!batch.full);
    let actual = views(&mut c, &batch);
    let expected = capture(&mut State::new(), &f, SIGNAL, witness(1, 0));
    assert_eq!(
        encoded(&actual),
        encoded(&views(&mut Conversion::new(), &expected))
    );
}

#[test]
fn a_reference_count_update_alone_cannot_authenticate_slot_reuse() {
    let mut f = Fixture::new();
    f.complete();
    let mut state = State::new();
    let mut c = Conversion::new();
    let initial = capture(&mut state, &f, SIGNAL, witness(0, 0));
    let expected = encoded(&views(&mut c, &initial));
    let entries = logged(&[
        event::Fact {
            kind: event::COUNT,
            root: 0,
            ..Default::default()
        },
        event::Fact {
            kind: event::SLOT,
            root: 1234,
            item: 0,
            ..Default::default()
        },
    ]);
    let batch = captured_entries(&mut state, &f, witness(1, 0), &entries);
    assert!(batch.full);
    assert_eq!(expected, encoded(&views(&mut c, &batch)));
}
