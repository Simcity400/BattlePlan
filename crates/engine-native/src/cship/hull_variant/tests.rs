use super::*;
use std::cell::RefCell;

const BASE: usize = 0x10_0000;
const VARIANT: usize = 0x20_0000;
const DEFINITION: usize = 0x30_0000;
const DATABASE: usize = 0x40_0000;
const LIST: usize = 0x50_0000;
const HANDLE: u64 = (17 << 32) | cequipment_variant::REFERENCE_TYPE as u64;
const TOKEN: u32 = 0x4321;

struct World {
    regions: Vec<(usize, Vec<u8>)>,
    reads: RefCell<Vec<(usize, usize)>>,
    fault: Option<(usize, usize)>,
}

impl World {
    fn fixture() -> Self {
        let mut world = Self {
            regions: vec![
                (VARIANT, vec![0; 0x500]),
                (DEFINITION, vec![0; 0x500]),
                (DATABASE, vec![0; 0x80]),
                (LIST, vec![0; 16]),
                (BASE + cequipment_database::SINGLETON_RVA.0, vec![0; 8]),
            ],
            reads: RefCell::new(Vec::new()),
            fault: None,
        };
        world.put(
            VARIANT,
            &(BASE as u64 + engine_native_parts::equipment_variant_identity::VTABLE_RVA.0 as u64).to_le_bytes(),
        );
        world.put(VARIANT + 8, &HANDLE.to_le_bytes());
        world.put(
            VARIANT + cequipment_variant::EQUIPMENT_TOKEN,
            &TOKEN.to_le_bytes(),
        );
        world.put(
            VARIANT + cequipment_variant::DEFINITION,
            &(DEFINITION as u64).to_le_bytes(),
        );
        world.put(
            DEFINITION,
            &(BASE as u64 + cequipment_type::VTABLE_RVA.0 as u64).to_le_bytes(),
        );
        world.put(DEFINITION + cequipment_type::TOKEN, &TOKEN.to_le_bytes());
        world.put(DEFINITION + DEFINITION_INDEX, &1_i32.to_le_bytes());
        world.put(
            BASE + cequipment_database::SINGLETON_RVA.0,
            &(DATABASE as u64).to_le_bytes(),
        );
        world.put(
            DATABASE,
            &(BASE as u64 + cequipment_database::VTABLE_RVA.0 as u64).to_le_bytes(),
        );
        world.put(DATABASE + DEFINITIONS, &(LIST as u64).to_le_bytes());
        world.put(DATABASE + DEFINITIONS + 8, &2_u32.to_le_bytes());
        world.put(DATABASE + DEFINITIONS + 12, &2_u32.to_le_bytes());
        world.put(LIST + 8, &(DEFINITION as u64).to_le_bytes());
        world.put(VARIANT + MODULE_COUNT, &i32::MIN.to_le_bytes());
        world.put(VARIANT + UPGRADE_LEVEL_SUM, &(-1_i32).to_le_bytes());
        world.put(VARIANT + MODULE_PRIORITY_SUM, &i32::MAX.to_le_bytes());
        world.put(VARIANT + cequipment_variant::VERSION, &[u8::MAX]);
        world.put(VARIANT + ORGANISATION_MARKER, &i32::MIN.to_le_bytes());
        world
    }

    fn put(&mut self, address: usize, bytes: &[u8]) {
        let (base, region) = self
            .regions
            .iter_mut()
            .find(|(base, region)| {
                address >= *base && address - *base <= region.len().saturating_sub(bytes.len())
            })
            .unwrap();
        let start = address - *base;
        region[start..start + bytes.len()].copy_from_slice(bytes);
    }

    fn source(&self) -> SelectedModelVariant {
        SelectedModelVariant {
            pointer: VARIANT,
            handle: HANDLE,
            definition: DEFINITION,
            token: TOKEN.to_le_bytes(),
        }
    }
}

impl Memory for World {
    fn copy(&self, address: usize, output: &mut [u8]) -> bool {
        let ordinal = self.reads.borrow().len();
        self.reads.borrow_mut().push((address, output.len()));
        let source = self.regions.iter().find_map(|(base, region)| {
            let start = address.checked_sub(*base)?;
            region.get(start..start.checked_add(output.len())?)
        });
        let Some(source) = source else { return false };
        if let Some((failed, partial)) = self.fault
            && ordinal == failed
        {
            let len = partial.min(output.len());
            output[..len].copy_from_slice(&source[..len]);
            return false;
        }
        output.copy_from_slice(source);
        true
    }
}

fn expected() -> HullVariantInputs {
    HullVariantInputs {
        definition_index: Some(1),
        module_count: Some(i32::MIN),
        upgrade_level_sum: Some(-1),
        module_priority_sum: Some(i32::MAX),
        version: Some(u8::MAX),
        organisation_marker: Some(i32::MIN),
    }
}

#[test]
fn current_tuple_preserves_signed_words_unsigned_version_and_fixed_budget() {
    let world = World::fixture();
    assert_eq!(
        read_hull_variant(&world, BASE, &world.source(), &mut ModelMemo::default()),
        Some(expected())
    );
    let reads = world.reads.borrow();
    assert_eq!(
        (reads.len(), reads.iter().map(|(_, len)| len).sum::<usize>()),
        (14, 101)
    );
    assert_eq!(reads.iter().filter(|(at, _)| *at == LIST + 8).count(), 1);
    assert!(!reads.iter().any(|(at, _)| *at == LIST));
}

#[test]
fn changed_full_handle_token_or_selected_definition_refuses_the_whole_packet() {
    for (address, bytes) in [
        (VARIANT, 0_u64.to_le_bytes().to_vec()),
        (VARIANT + 8, (HANDLE + (1 << 32)).to_le_bytes().to_vec()),
        (
            VARIANT + cequipment_variant::EQUIPMENT_TOKEN,
            (TOKEN + 1).to_le_bytes().to_vec(),
        ),
        (
            VARIANT + cequipment_variant::DEFINITION,
            (DEFINITION as u64 + 8).to_le_bytes().to_vec(),
        ),
    ] {
        let mut world = World::fixture();
        world.put(address, &bytes);
        assert_eq!(
            read_hull_variant(&world, BASE, &world.source(), &mut ModelMemo::default()),
            None
        );
        assert!(world.reads.borrow().len() <= 3);
    }
}

fn native_null_world() -> World {
    let mut world = World::fixture();
    world.regions.push((
        BASE + NULL_DEFINITION_SINGLETON_RVA.0,
        (DEFINITION as u64).to_le_bytes().to_vec(),
    ));
    world.put(
        DEFINITION,
        &(BASE as u64 + NULL_DEFINITION_VTABLE_RVA.0 as u64).to_le_bytes(),
    );
    world.put(
        DEFINITION + cequipment_type::TOKEN,
        &engine_sites::FixedToken::NullDefinition.id().to_le_bytes(),
    );
    world.put(
        VARIANT + cequipment_variant::EQUIPMENT_TOKEN,
        &engine_sites::FixedToken::NullDefinition.id().to_le_bytes(),
    );
    world.put(DEFINITION + DEFINITION_INDEX, &(-1_i32).to_le_bytes());
    world
}

fn native_null_source(world: &World) -> SelectedModelVariant {
    SelectedModelVariant {
        token: engine_sites::FixedToken::NullDefinition.id().to_le_bytes(),
        ..world.source()
    }
}

#[test]
fn registered_variant_with_actual_null_definition_keeps_minus_one_and_raw_terms() {
    let world = native_null_world();
    let mut wanted = expected();
    wanted.definition_index = Some(-1);
    assert_eq!(
        read_hull_variant(
            &world,
            BASE,
            &native_null_source(&world),
            &mut ModelMemo::default()
        ),
        Some(wanted)
    );
    let reads = world.reads.borrow();
    assert_eq!(
        (reads.len(), reads.iter().map(|(_, len)| len).sum::<usize>()),
        (12, 70)
    );
    assert!(
        !reads
            .iter()
            .any(|(at, _)| *at == BASE + cequipment_database::SINGLETON_RVA.0 || *at == LIST)
    );
}

#[test]
fn a_distinct_authenticated_source_replaces_only_the_fixed_last_observation() {
    let mut world = World::fixture();
    let mut memo = ModelMemo::default();
    assert_eq!(
        read_hull_variant(&world, BASE, &world.source(), &mut memo),
        Some(expected())
    );
    let count = world.reads.borrow().len();
    let mut source = world.source();
    source.handle += 1 << 32;
    world.put(VARIANT + 8, &source.handle.to_le_bytes());
    world.put(VARIANT + MODULE_COUNT, &7_i32.to_le_bytes());
    let mut wanted = expected();
    wanted.module_count = Some(7);
    assert_eq!(
        read_hull_variant(&world, BASE, &source, &mut memo),
        Some(wanted)
    );
    assert_eq!(world.reads.borrow().len(), count + 14);
    let count = world.reads.borrow().len();
    assert_eq!(
        read_hull_variant(&world, BASE, &source, &mut memo),
        Some(wanted)
    );
    assert_eq!(world.reads.borrow().len(), count);
}
