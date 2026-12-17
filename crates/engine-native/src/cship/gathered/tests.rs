use super::*;
use engine_native_memory::{memory::{SliceMemory}};

const IMAGE: usize = 0x1000_0000;
const SHIP_A: usize = IMAGE + 0x1000;



#[test]
fn model_comparison_excludes_only_organisation_inputs_and_requires_complete_observations() {
    let kept = HeldShip {
        ship: Object {
            pointer: SHIP_A,
            completed: SHIP.len(),
            ..Object::NONE
        },
        heap: Heap::NONE,
        variant0: Object::NONE,
        extra_variants: None,
        naval_power: Object::NONE,
        naval_power_index: None,
        overflow_incomplete: false,
    };
    assert!(kept.same_model(&kept, 0));
    assert!(
        !kept.same_model(&kept, 1),
        "current census class still authenticates"
    );
    for (index, &(offset, len)) in SHIP.iter().enumerate() {
        for byte in 0..len {
            let mut fresh = kept.clone();
            fresh.ship.bytes[index][byte] ^= 1;
            let organisation_only =
                matches!(offset, WEATHER_FACTOR | MODIFIERS | EXPERIENCE | CRITICALS)
                    || offset == BASE_ORGANISATION
                        && byte < super::super::MAXIMUM_STRENGTH - BASE_ORGANISATION;
            assert_eq!(
                fresh.same_model(&kept, 0),
                organisation_only,
                "field {index}, byte {byte}"
            );
        }
    }
    let mut fresh = kept.clone();
    fresh.ship.completed -= 1;
    assert!(!fresh.same_model(&kept, 0));
    assert!(!kept.same_model(&fresh, 0));
    fresh = kept;
    fresh.heap = Heap {
        completed: 1,
        spans: [(IMAGE, 8), (0, 0)],
        ..Heap::NONE
    };
    let mut changed = fresh.clone();
    changed.heap.pool[0] = 1;
    assert!(
        !fresh.same_model(&changed, 0),
        "pool payloads are model inputs"
    );
    changed = fresh.clone();
    changed.heap.spans[0].0 += 8;
    assert!(
        !fresh.same_model(&changed, 0),
        "pool allocation identity still matches"
    );
}

#[test]
fn worker_power_fields_invalidate_variant_reuse_without_widening_ordinary_gathers() {
    let pointer = 0x1000;
    let mut bytes = vec![0; 0x2000];
    bytes[pointer..pointer + 8]
        .copy_from_slice(&(engine_native_parts::equipment_variant_identity::VTABLE_RVA.0 as u64).to_le_bytes());
    bytes[pointer + 8..pointer + 16].copy_from_slice(
        &((1_u64 << 32) | u64::from(cequipment_variant::REFERENCE_TYPE)).to_le_bytes(),
    );
    let memory = SliceMemory {
        base: 0,
        bytes: &bytes,
    };
    let mut ordinary = ShipFields::new(0);
    let slot = ordinary.variant(&memory, pointer);
    assert_eq!(ordinary.naval_variants[slot].pointer, 0);
    let mut first = ShipFields::new(0);
    first.enable_naval_power();
    let slot = first.variant(&memory, pointer);
    first.naval_variant(&memory, slot);
    let held = HeldVariant(first.variants[slot], first.naval_variants[slot]);
    bytes[pointer + super::super::naval_power::CARRIER_SIZE
        ..pointer + super::super::naval_power::CARRIER_SIZE + 8]
        .copy_from_slice(&123_i64.to_le_bytes());
    let memory = SliceMemory {
        base: 0,
        bytes: &bytes,
    };
    let mut current = ShipFields::new(0);
    current.enable_naval_power();
    assert!(!current.held_variant_unchanged(&memory, &held));
}
