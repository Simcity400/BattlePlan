use super::*;
use std::{cell::Cell, collections::BTreeMap};

#[derive(Default)]
struct Map {
    spans: BTreeMap<usize, Vec<u8>>,
    reads: Cell<usize>,
    null_reads: Cell<usize>,
}
impl Memory for Map {
    fn copy(&self, address: usize, output: &mut [u8]) -> bool {
        self.reads.set(self.reads.get() + 1);
        if address == 0 {
            self.null_reads.set(self.null_reads.get() + 1);
            return false;
        }
        let Some((&start, bytes)) = self.spans.range(..=address).next_back() else {
            return false;
        };
        let Some(source) = bytes.get(address - start..address - start + output.len()) else {
            return false;
        };
        output.copy_from_slice(source);
        true
    }
}


#[test]
fn carrier_capacity_acquires_primary_ship_formation_and_reached_module_paths() {
    use engine_native_air::cair_base;
    use engine_native_parts::{
        cair_wing_pool,
        creference_registry as registry,
        csub_unit_definition,
    };
    use engine_native::cship;
    const WING: usize = 0x10000;
    const POOL: usize = 0x20000;
    const BASE: usize = 0x30000;
    const SHIP: usize = 0x40000;
    const DEFINITION: usize = 0x50000;
    let base_ref = 1_u64 << 32 | u64::from(engine_native_parts::cair_base_layout::TYPE);
    let ship_ref = 2_u64 << 32 | u64::from(cship::HANDLE_TYPE);
    let mut refs = registry::test_support::Fixture::new(engine_native_parts::cair_base_layout::TYPE);
    assert_ne!(
        registry::test_support::Fixture::index(base_ref),
        registry::test_support::Fixture::index(ship_ref)
    );
    refs.put(
        registry::LOW_ROOTS_RVA.0 + cship::HANDLE_TYPE as usize * 8,
        &0x1000_u64.to_le_bytes(),
    );
    refs.put(0x1000 + registry::COUNT, &2_u32.to_le_bytes());
    refs.entry(
        registry::test_support::Fixture::index(base_ref),
        1,
        base_ref,
        BASE as u64,
    );
    refs.entry(
        registry::test_support::Fixture::index(ship_ref),
        1,
        ship_ref,
        SHIP as u64,
    );
    let mut memory = Map::default();
    for (address, len) in [
        (WING, 0x40),
        (POOL, 0x48),
        (BASE, 0x90),
        (SHIP, 0x803),
        (DEFINITION, 0x610),
        (0x60000, 16),
        (0x70000, 0xc8),
        (0x80000, 16),
        (0x90000, 0x2d1),
    ] {
        memory.span(address, len);
    }
    memory.put(WING + engine_native_parts::cair_wing_layout::POOL, &(POOL as u64).to_le_bytes());
    memory.put(POOL, &(cair_wing_pool::VTABLE_RVA.0 as u64).to_le_bytes());
    memory.put(
        POOL + cair_wing_pool::AIR_BASE_REFERENCE,
        &base_ref.to_le_bytes(),
    );
    memory.put(
        POOL + cair_wing_pool::DEFINITION,
        &(DEFINITION as u64).to_le_bytes(),
    );
    memory.put(BASE, &(engine_native_parts::cair_base_layout::VTABLE_RVA.0 as u64).to_le_bytes());
    memory.put(BASE + engine_native_parts::cair_base_layout::HOST_REFERENCE, &ship_ref.to_le_bytes());
    memory.put(BASE + cair_base::CAPACITY, &(-7_i32).to_le_bytes());
    memory.put(SHIP, &(cship::VTABLE_RVA.0 as u64).to_le_bytes());
    memory.put(SHIP + cship::HANDLE, &ship_ref.to_le_bytes());
    memory.put(
        DEFINITION,
        &(csub_unit_definition::VTABLE_RVA.0 as u64).to_le_bytes(),
    );
    for kind in 0..4 {
        memory.put(
            DEFINITION + 0x600 + kind * 4,
            &((kind as i32 + 1) * 32).to_le_bytes(),
        );
    }
    memory.array(SHIP + 0x60, 0x60000, 1);
    memory.put(0x60000, &0x70000_u64.to_le_bytes());
    memory.array(0x70000 + 0xb8, 0x80000, 1);
    memory.put(0x80000 + 8, &0x90000_u64.to_le_bytes());
    memory.put(0x90000 + 0x2d0, &[1]);
    struct Joined<'a>(&'a Map, &'a registry::test_support::Fixture);
    impl Memory for Joined<'_> {
        fn copy(&self, address: usize, output: &mut [u8]) -> bool {
            self.0.copy(address, output) || self.1.copy(address, output)
        }
    }
    let mut registry = engine_native_parts::creference_registry::HeaderResolver::default();
    for (formation, cached, module, expected) in [
        (0x80, 0, 0, 128),
        (0, 1, 0, 64),
        (0, 1, 1, 96),
        (0, 0, 0, 96),
    ] {
        memory.put(SHIP + cship::FORMATION_FLAGS, &[formation]);
        memory.put(SHIP + 0x802, &[cached]);
        memory.put(SHIP + 0x801, &[module]);
        assert_eq!(
            super::air::capacity(&Joined(&memory, &refs), 0, WING, &mut registry),
            Ok(expected)
        );
    }
    memory.put(DEFINITION + 0x5a8, &(1_u64 << 33).to_le_bytes());
    assert_eq!(
        super::air::capacity(&Joined(&memory, &refs), 0, WING, &mut registry),
        Ok(-7)
    );
}
impl Map {
    fn span(&mut self, address: usize, count: usize) {
        self.spans.insert(address, vec![0; count]);
    }
    fn put(&mut self, address: usize, value: &[u8]) {
        let (&start, bytes) = self.spans.range_mut(..=address).next_back().unwrap();
        bytes[address - start..address - start + value.len()].copy_from_slice(value);
    }
    fn array(&mut self, address: usize, data: usize, count: u32) {
        self.put(address, &(data as u64).to_le_bytes());
        self.put(address + 8, &count.to_le_bytes());
        self.put(address + 12, &count.to_le_bytes());
    }
}

#[test]
fn native_wing_uses_retained_active_count_signed_rates_and_wrapping_daily_projection() {
    let mut input = AirInputs {
        reached: true,
        mission_first: 1,
        mission_selected: 1,
        active_count: 7,
        planes: 999,
        base_fuel: 100_000,
        air_weight: 100_000,
        mission_cost: 100_000,
        period: 2,
        ..Default::default()
    };
    assert_eq!(wing_rate(&input, &[]), Ok(700_000));
    input.active_count = -3;
    assert_eq!(wing_rate(&input, &[]), Ok(-300_000));
    input.mission_selected = 0;
    input.planes = 2;
    assert_eq!(wing_rate(&input, &[]), Ok(200_000));
    input.country_modifier.effective = -200_000;
    assert_eq!(wing_rate(&input, &[]), Ok(0));
    input.reached = false;
    assert_eq!(wing_rate(&input, &[]), Ok(0));
    assert_eq!(daily_required(i64::MAX), -24);
    assert_eq!(daily_required(i64::MIN), 0);
    assert!(capacity_gate(1, 0, 100_000));
    assert!(!capacity_gate(1, 0, 100_001));
}

#[test]
fn context_keeps_native_slot_province_multiplicity_threshold_and_period_law() {
    let mut input = AirInputs {
        reached: true,
        mission_selected: 1,
        active_count: 1,
        base_fuel: 100_000,
        air_weight: 100_000,
        mission_cost: 100_000,
        period: 1,
        region: Some(7),
        context_counts: [2; 24],
        context_thresholds: [50_000; 24],
        ..Default::default()
    };
    let weather: Vec<_> = (0..24)
        .flat_map(|slot| {
            [Weather {
                slot,
                selector: 17,
                coefficients: [100_000, 0, 0],
                cell: [75_000, 0, 0],
                scale: 100_000,
                ..Default::default()
            }; 2]
        })
        .collect();
    assert_eq!(wing_rate(&input, &weather), Ok(100_000));
    input.period = 0;
    assert_eq!(wing_rate(&input, &weather), Ok(0));
    assert!(wing_rate(&input, &weather[..47]).is_err());
    let mut wrong_order = weather.clone();
    wrong_order[0].slot = 1;
    assert!(wing_rate(&input, &wrong_order).is_err());
    let sums = context_sums(&input.context_counts, &weather).unwrap();
    assert_eq!(sums, [150_000; 24]);
    let wrapped: Vec<_> = (0..24)
        .map(|slot| Weather {
            slot,
            coefficients: [i64::MAX, 100_000, i64::MAX],
            cell: [2, 100_000, 100_000],
            subtract: -1,
            scale: 100_000,
            ..Default::default()
        })
        .collect();
    assert_eq!(context_sums(&[1; 24], &wrapped), Ok([100_000; 24]));
    for count in [i32::MIN, -1, 0, 2] {
        input.context_counts = [count; 24];
        let samples = if count > 0 { &weather[..] } else { &[] };
        let sums = context_sums(&input.context_counts, samples).unwrap();
        for (active, fuel, weight, cost) in [(7, 1, 100_000, 33_333), (-3, i64::MAX, i64::MIN, -1)]
        {
            input.active_count = active;
            input.base_fuel = fuel;
            input.air_weight = weight;
            input.mission_cost = cost;
            for period in [0, 1] {
                input.period = period;
                assert_eq!(
                    wing_rate(&input, samples),
                    wing_rate_with_context(&input, Some(&sums))
                );
            }
        }
    }
}
