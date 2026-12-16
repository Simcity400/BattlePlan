
use super::{
    ANTI_AIR_BASE, BASE_ORGANISATION, DEFINITION_VALID, EQUIPMENT_POOL, FALLBACK_SPRITE,
    FORMATION_FLAGS, MODEL_NUMBER, SUBUNIT_DEFINITION, SUBUNIT_INDEX, TASK_FORCE,
};
use engine_native_memory::{
    Memory,
    cpdx_array::Array,
    memory::{Raw, RecordLayout, RecordSources, scalar_from_bytes},
    msvc_string,
};
use crate::{
    cequipment_variant::{self, pool as cequipment_variant_pool},
    cgame_state,
    ctask_force,
    cunit,
};
use engine_native_parts::equipment_entry;
use std::cmp::Ordering;

const WIDTH: usize = msvc_string::STRIDE;

const WEATHER_FACTOR: usize = 0x270;
const MODIFIERS: usize = 0x750;
const EXPERIENCE: usize = 0x8f8;
const CRITICALS: usize = 0x918;
const PROVINCE_DEFINITION: usize = 0xc8;

const SHIP: [(usize, usize); 16] = [
    (0, 16),
    (EQUIPMENT_POOL, 8),
    (EQUIPMENT_POOL + cequipment_variant_pool::ITEMS, 16),
    (SUBUNIT_DEFINITION, 12),
    (DEFINITION_VALID, 1),
    (FALLBACK_SPRITE, msvc_string::STRIDE),
    (ANTI_AIR_BASE, 8),
    (WEATHER_FACTOR, 8),
    (BASE_ORGANISATION, 16),
    (SUBUNIT_INDEX, 4),
    (FORMATION_FLAGS, 8),
    (TASK_FORCE, 16),
    (MODIFIERS, 16),
    (MODEL_NUMBER, 4),
    (EXPERIENCE, 8),
    (CRITICALS, 16),
];

fn ship_fields() -> &'static [(usize, usize); 16] {
    const UPDATED: [(usize, usize); 16] =
        engine_native_memory::memory::postern_spans(SHIP, super::MAXIMUM_SPEED);
    if engine_sites::postern_1_20_2() {
        &UPDATED
    } else {
        &SHIP
    }
}

const SHIP_TASK_FORCE: usize = 11;
const SHIP_SPRITE: usize = 5;
const SHIP_MEDALS: usize = 14;
const SHIP_POOL: usize = 1;
const SHIP_POOL_ITEMS: usize = 2;
const SHIP_SUBUNIT: usize = 3;

const POOL_ENTRIES: usize = 8;
const POOL_BYTES: usize = POOL_ENTRIES * equipment_entry::STRIDE;

const VARIANT: [(usize, usize); 8] = [
    (0, 16),
    (cequipment_variant::EQUIPMENT_TOKEN, 4),
    (0xc4, 4),
    (cequipment_variant::DEFINITION, 8),
    (cequipment_variant::CLASSIFIER_FLAGS, 8),
    (0x414, 8),
    (cequipment_variant::VERSION, 1),
    (0x4b0, 4),
];

fn variant_fields() -> &'static [(usize, usize); 8] {
    const UPDATED: [(usize, usize); 8] = engine_native_memory::memory::postern_spans(
        VARIANT,
        cequipment_variant::MAXIMUM_SPEED_STAT,
    );
    if engine_sites::postern_1_20_2() {
        &UPDATED
    } else {
        &VARIANT
    }
}

const NAVAL_POWER: [(usize, usize); 3] = [
    (super::naval_power::HEAVY_ATTACK, 8),
    (super::naval_power::SPEED_RANGE, 16),
    (super::naval_power::CARRIER_SIZE, 8),
];
const VARIANT_FLAGS: usize = 4;

fn naval_power_fields(variant: &Object<8, 16>) -> Option<[(usize, usize); 3]> {
    if variant.completed <= VARIANT_FLAGS {
        return None;
    }
    let mut fields = NAVAL_POWER;
    fields[2].0 = engine_sites::after_strength(fields[2].0);
    fields[2].0 += usize::from(
        variant.word(VARIANT_FLAGS) as u64 & super::naval_power::CARRIER_SIZE_SELECTOR != 0,
    ) * 8;
    Some(fields)
}

fn same_naval_power(variant: &Object<8, 16>, left: &Object<3, 16>, right: &Object<3, 16>) -> bool {
    if left.pointer == 0 && right.pointer == 0 {
        return true;
    }
    naval_power_fields(variant).is_some_and(|fields| left.same(right, &fields))
}
const VARIANT_SLOTS: usize = 16;

const SPRITE_BYTES: usize = super::MODEL_TEXT_CAPACITY + 1;

const MEDAL_MODIFIERS: usize = 0x1b0;

const TASK: [(usize, usize); 7] = [
    (0, 8),
    (cunit::HANDLE, 8),
    (cunit::ROSTER_OWNER, 4),
    (cunit::LOCATION, 8),
    (ctask_force::FLEET, 8),
    (MINE_EXPOSURE, 8),
    (ctask_force::ATTACHED_HEADQUARTERS, 16),
];
pub(crate) const MINE_EXPOSURE: usize = 0x650;
const TASK_MODIFIERS: usize = 0x668;
const TASK_LOCATION: usize = 3;

const LOCATION: [(usize, usize); 2] = [(0, 8), (PROVINCE_DEFINITION, 8)];

const GLOBALS: [(usize, usize); 1] = [(0, 8)];

#[doc(hidden)]
#[derive(Clone, Copy)]
pub enum Lookup<'a> {
    Served(&'a [u8]),
    Failed,
    Source,
}

pub trait Served {
    fn lookup(&self, address: usize, len: usize) -> Lookup<'_>;

    #[inline]
    fn bounds(&self) -> Option<(usize, usize)> {
        None
    }
}

pub fn task_force_fields_from(memory: &impl Memory, pointer: usize) -> Option<TaskForceFields> {
    if pointer == 0 {
        return None;
    }
    let vtable = engine_native_memory::read::<u64>(memory, pointer)?;
    let handle = engine_native_memory::read::<u64>(memory, pointer.checked_add(cunit::HANDLE)?)?;
    let roster_owner =
        engine_native_memory::read::<u32>(memory, pointer.checked_add(cunit::ROSTER_OWNER)?)?;
    let location =
        engine_native_memory::read::<u64>(memory, pointer.checked_add(cunit::LOCATION)?)? as usize;
    let fleet =
        engine_native_memory::read::<u64>(memory, pointer.checked_add(ctask_force::FLEET)?)?
            as usize;
    let mine_exposure =
        engine_native_memory::read::<u64>(memory, pointer.checked_add(MINE_EXPOSURE)?)?;
    let hq = engine_native_memory::read::<[u8; 16]>(
        memory,
        pointer.checked_add(ctask_force::ATTACHED_HEADQUARTERS)?,
    )?;
    Some(TaskForceFields {
        pointer,
        vtable,
        handle,
        roster_owner,
        location,
        fleet,
        mine_exposure,
        modifiers: pointer.saturating_add(TASK_MODIFIERS),
        influences_count: Array::from_header(hq, 8).map(|array| array.count),
    })
}

pub struct GatheredObject<const N: usize> {
    object: Object<N>,
    fields: [(usize, usize); N],
}

impl<const N: usize> GatheredObject<N> {
    pub fn gather(memory: &impl Memory, pointer: usize, fields: [(usize, usize); N]) -> Self {
        debug_assert!(fields.iter().all(|&(_, len)| len <= WIDTH));
        debug_assert!(
            fields
                .windows(2)
                .all(|pair| pair[0].0 + pair[0].1 <= pair[1].0)
        );
        Self {
            object: Object::gather(memory, pointer, fields),
            fields,
        }
    }

    pub fn complete(&self) -> bool {
        self.object.completed >= N
    }

    pub fn memory<'a, M: Memory>(&'a self, source: &'a M) -> GatheredMemory<'a, M, Self> {
        GatheredMemory {
            source,
            fields: self,
        }
    }
}

impl<const N: usize> Served for GatheredObject<N> {
    fn lookup(&self, address: usize, len: usize) -> Lookup<'_> {
        self.object.lookup(&self.fields, address, len)
    }

    #[inline]
    fn bounds(&self) -> Option<(usize, usize)> {
        if self.object.pointer == 0 || N == 0 {
            return Some((0, 0));
        }
        let lo = self.object.pointer.checked_add(self.fields[0].0)?;
        let last = self.fields[N - 1];
        let hi = self.object.pointer.checked_add(last.0)?.checked_add(last.1)?;
        Some((lo, hi))
    }
}

#[derive(Clone, Copy)]
struct Object<const N: usize, const W: usize = WIDTH> {
    pointer: usize,
    completed: usize,
    bytes: [[u8; W]; N],
}

impl<const N: usize, const W: usize> Object<N, W> {
    const NONE: Self = Self {
        pointer: 0,
        completed: 0,
        bytes: [[0; W]; N],
    };

    fn gather(memory: &impl Memory, pointer: usize, fields: [(usize, usize); N]) -> Self {
        if pointer == 0 {
            return Self::NONE;
        }
        let mut object = Self {
            pointer,
            completed: 0,
            bytes: [[0; W]; N],
        };
        let addresses = fields.map(|(offset, _)| pointer.checked_add(offset).unwrap_or(0));
        let mut index = 0;
        let mut destinations = object.bytes.each_mut().map(|bytes| {
            let len = fields[index].1;
            index += 1;
            &mut bytes[..len]
        });
        object.completed = memory
            .copy_scattered_prefetched(addresses, &mut destinations)
            .min(N);
        object
    }

    fn same(&self, other: &Self, fields: &[(usize, usize); N]) -> bool {
        self.pointer == other.pointer
            && self.completed == other.completed
            && fields[..self.completed.min(N)]
                .iter()
                .enumerate()
                .all(|(index, &(_, len))| self.bytes[index][..len] == other.bytes[index][..len])
    }

    fn word(&self, index: usize) -> usize {
        if index < self.completed {
            usize::try_from(u64::from_le_bytes(
                self.bytes[index][..8].try_into().unwrap(),
            ))
            .unwrap_or(0)
        } else {
            0
        }
    }

    #[inline]
    fn lookup(&self, fields: &[(usize, usize); N], address: usize, len: usize) -> Lookup<'_> {
        if self.pointer == 0 || len == 0 {
            return Lookup::Source;
        }
        let Some(offset) = address.checked_sub(self.pointer) else {
            return Lookup::Source;
        };
        let Some(&(last_start, last_width)) = fields.last() else {
            return Lookup::Source;
        };
        let Some(end) = offset.checked_add(len) else {
            return Lookup::Source;
        };
        if offset >= last_start + last_width {
            return Lookup::Source;
        }
        let Some(index) = fields
            .partition_point(|&(start, _)| start <= offset)
            .checked_sub(1)
        else {
            return Lookup::Source;
        };
        let (start, width) = fields[index];
        if end > start + width {
            return Lookup::Source;
        }
        match index.cmp(&self.completed) {
            Ordering::Less => Lookup::Served(&self.bytes[index][offset - start..end - start]),
            Ordering::Equal if offset == start && len == width => Lookup::Failed,
            _ => Lookup::Source,
        }
    }
}

#[derive(Clone, Copy)]
struct Heap {
    spans: [(usize, usize); 2],
    completed: usize,
    pool: [u8; POOL_BYTES],
    sprite: [u8; SPRITE_BYTES],
}

impl Heap {
    const NONE: Self = Self {
        spans: [(0, 0); 2],
        completed: 0,
        pool: [0; POOL_BYTES],
        sprite: [0; SPRITE_BYTES],
    };

    fn gather(memory: &impl Memory, base: usize, ship: &Object<16>) -> Self {
        let mut heap = Self::NONE;
        let vtable = engine_sites::at(base, cequipment_variant_pool::VTABLE_RVA).unwrap_or(0);
        if ship.completed > SHIP_POOL_ITEMS
            && ship.word(SHIP_POOL) == vtable
            && let Some(array) = Array::from_header(
                ship.bytes[SHIP_POOL_ITEMS][..16].try_into().unwrap(),
                equipment_entry::STRIDE,
            )
            .filter(|array| (1..=POOL_ENTRIES).contains(&(array.count as usize)))
        {
            heap.spans[0] = (array.data, array.count as usize * equipment_entry::STRIDE);
        }
        if ship.completed > SHIP_SPRITE
            && let Some(span) = msvc_string::heap_span(&ship.bytes[SHIP_SPRITE])
                .filter(|&(_, len)| len <= SPRITE_BYTES)
        {
            heap.spans[1] = span;
        }
        if heap.spans.iter().all(|&(_, len)| len == 0) {
            return heap;
        }
        let [(_, pool), (_, sprite)] = heap.spans;
        heap.completed = memory
            .copy_scattered_prefetched(
                heap.spans.map(|(address, _)| address),
                &mut [&mut heap.pool[..pool], &mut heap.sprite[..sprite]],
            )
            .min(2);
        heap
    }

    fn bytes(&self, index: usize) -> &[u8] {
        let len = self.spans[index].1;
        if index == 0 {
            &self.pool[..len]
        } else {
            &self.sprite[..len]
        }
    }

    fn entries(&self) -> Option<&[u8]> {
        (self.spans[0].1 != 0 && self.completed > 0).then(|| self.bytes(0))
    }

    fn lookup(&self, address: usize, len: usize) -> Lookup<'_> {
        for (index, &(start, width)) in self.spans.iter().enumerate() {
            if width == 0 || len == 0 {
                continue;
            }
            let Some(offset) = address.checked_sub(start) else {
                continue;
            };
            if offset.checked_add(len).is_none_or(|end| end > width) {
                continue;
            }
            return match index.cmp(&self.completed) {
                Ordering::Less => Lookup::Served(&self.bytes(index)[offset..offset + len]),
                Ordering::Equal if offset == 0 && len == width => Lookup::Failed,
                _ => Lookup::Source,
            };
        }
        Lookup::Source
    }

    fn same(&self, other: &Self) -> bool {
        self.spans == other.spans
            && self.completed == other.completed
            && (0..self.completed.min(2)).all(|index| self.bytes(index) == other.bytes(index))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TaskForceFields {
    pub pointer: usize,
    pub vtable: u64,
    pub handle: u64,
    pub roster_owner: u32,
    pub location: usize,
    pub fleet: usize,
    pub mine_exposure: u64,
    pub modifiers: usize,
    pub influences_count: Option<u32>,
}

#[derive(Clone)]
pub struct HeldShip {
    ship: Object<16>,
    heap: Heap,
    variant0: Object<8, 16>,
    extra_variants: Option<Box<[Object<8, 16>]>>,
    naval_power: Object<3, 16>,
    naval_power_index: Option<u8>,
    overflow_incomplete: bool,
}

#[derive(Clone, Copy)]
pub struct HeldVariant(Object<8, 16>, Object<3, 16>);

impl HeldVariant {
    pub fn pointer(&self) -> usize {
        self.0.pointer
    }

    pub fn same(&self, other: &Self) -> bool {
        self.0.same(&other.0, &VARIANT) && same_naval_power(&self.0, &self.1, &other.1)
    }

    pub fn complete(&self) -> bool {
        variant_complete(&self.0) && (self.1.pointer == 0 || self.1.completed == NAVAL_POWER.len())
    }
}

impl HeldShip {
    #[inline]
    fn variant_at(&self, index: usize) -> Option<&Object<8, 16>> {
        if index == 0 {
            Some(&self.variant0)
        } else {
            self.extra_variants
                .as_deref()
                .and_then(|extra| extra.get(index - 1))
        }
    }

    #[inline]
    fn naval_at(&self, index: usize) -> Object<3, 16> {
        if self.naval_power_index == Some(index as u8) {
            self.naval_power
        } else {
            Object::NONE
        }
    }

    pub fn variants_complete(&self) -> bool {
        !self.overflow_incomplete
            && pool_complete(&self.ship, &self.heap)
            && variant_complete(&self.variant0)
            && self
                .extra_variants
                .as_deref()
                .unwrap_or(&[])
                .iter()
                .all(variant_complete)
            && (self.naval_power.pointer == 0 || self.naval_power.completed == NAVAL_POWER.len())
    }

    pub fn revalidation_complete(&self) -> bool {
        self.ship.completed == SHIP.len()
            && pool_complete(&self.ship, &self.heap)
            && msvc_string::heap_span(&self.ship.bytes[SHIP_SPRITE])
                .is_none_or(|span| self.heap.completed > 1 && self.heap.spans[1] == span)
    }

    pub fn variants(&self) -> [HeldVariant; POOL_ENTRIES] {
        std::array::from_fn(|index| {
            HeldVariant(
                self.variant_at(index).copied().unwrap_or(Object::NONE),
                self.naval_at(index),
            )
        })
    }

    pub fn task_force(&self) -> usize {
        self.ship.word(SHIP_TASK_FORCE)
    }

    pub fn carrier_air_base(&self) -> usize {
        if self.ship.completed > SHIP_TASK_FORCE {
            u64::from_le_bytes(self.ship.bytes[SHIP_TASK_FORCE][8..16].try_into().unwrap()) as usize
        } else {
            0
        }
    }

    pub fn medal_store(&self) -> usize {
        self.ship.word(SHIP_MEDALS)
    }

    pub fn accumulators(&self) -> [usize; 2] {
        let store = self.medal_store();
        [
            self.ship.pointer.saturating_add(engine_sites::after_strength(MODIFIERS)),
            if store == 0 {
                0
            } else {
                store.saturating_add(MEDAL_MODIFIERS)
            },
        ]
    }

    pub fn same(&self, other: &Self) -> bool {
        self.revalidation_complete()
            && other.revalidation_complete()
            && self.ship.same(&other.ship, &SHIP)
            && self.heap.same(&other.heap)
    }

    pub fn same_model(&self, other: &Self, class_id: i32) -> bool {
        let class = super::CLASS_DATABASE_ID - SUBUNIT_DEFINITION;
        self.revalidation_complete()
            && other.revalidation_complete()
            && self.ship.pointer == other.ship.pointer
            && self.ship.bytes[SHIP_SUBUNIT][class..class + size_of::<i32>()]
                == class_id.to_le_bytes()
            && SHIP.iter().enumerate().all(|(index, &(offset, len))| {
                if matches!(offset, WEATHER_FACTOR | MODIFIERS | EXPERIENCE | CRITICALS) {
                    return true;
                }
                let start = if offset == BASE_ORGANISATION {
                    super::MAXIMUM_STRENGTH - BASE_ORGANISATION
                } else {
                    0
                };
                self.ship.bytes[index][start..len] == other.ship.bytes[index][start..len]
            })
            && self.heap.same(&other.heap)
    }
}

fn variant_complete(variant: &Object<8, 16>) -> bool {
    variant.pointer == 0 || variant.completed == VARIANT.len()
}

fn pool_complete(ship: &Object<16>, heap: &Heap) -> bool {
    ship.completed > SHIP_POOL_ITEMS
        && Array::from_header(
            ship.bytes[SHIP_POOL_ITEMS][..16].try_into().unwrap(),
            equipment_entry::STRIDE,
        )
        .is_some_and(|array| {
            array.count == 0
                || heap.completed > 0
                    && heap.spans[0] == (array.data, array.count as usize * equipment_entry::STRIDE)
        })
}

pub struct ShipFields {
    base: usize,
    ship: Object<16>,
    task: Object<7>,
    location: Object<2>,
    globals: Object<1>,
    heap: Heap,
    variants: [Object<8, 16>; VARIANT_SLOTS],
    naval_variants: [Object<3, 16>; VARIANT_SLOTS],
    naval_power: bool,
    next_variant: usize,
    current: [Option<usize>; POOL_ENTRIES],
    current_power: Option<usize>,
}

impl ShipFields {
    pub fn new(base: usize) -> Self {
        Self {
            base,
            ship: Object::NONE,
            task: Object::NONE,
            location: Object::NONE,
            globals: Object::NONE,
            heap: Heap::NONE,
            variants: [Object::NONE; VARIANT_SLOTS],
            naval_variants: [Object::NONE; VARIANT_SLOTS],
            naval_power: false,
            next_variant: 0,
            current: [None; POOL_ENTRIES],
            current_power: None,
        }
    }

    pub fn enable_naval_power(&mut self) {
        self.naval_power = true;
    }

    pub fn visit(&mut self, memory: &impl Memory, ship: usize) {
        self.ship = Object::gather(memory, ship, *ship_fields());
        self.visit_shared(memory);
        self.heap = Heap::gather(memory, self.base, &self.ship);
        self.visit_variants(memory);
    }

    pub fn visit_held(&mut self, memory: &impl Memory, held: &HeldShip) {
        if !held.revalidation_complete() {
            self.visit(memory, held.ship.pointer);
            return;
        }
        self.ship = held.ship;
        self.visit_shared(memory);
        self.heap = held.heap;
        self.visit_variants(memory);
    }

    pub fn visit_held_certified(&mut self, memory: &impl Memory, held: &HeldShip) {
        if !held.revalidation_complete() {
            self.visit(memory, held.ship.pointer);
            return;
        }
        self.ship = held.ship;
        self.visit_shared(memory);
        self.heap = held.heap;
        self.current = [None; POOL_ENTRIES];
        self.current_power = None;
        for index in 0..POOL_ENTRIES {
            let variant = held.variant_at(index).copied().unwrap_or(Object::NONE);
            if variant.pointer == 0 {
                continue;
            }
            let power = held.naval_at(index);
            let slot = self.slot(variant.pointer).unwrap_or_else(|slot| slot);
            self.variants[slot] = variant;
            self.naval_variants[slot] = power;
            self.current[index] = Some(slot);
            if power.pointer != 0 {
                self.current_power = Some(index);
            }
        }
    }

    pub fn task_force(&self) -> Option<TaskForceFields> {
        let word =
            |index: usize| u64::from_le_bytes(self.task.bytes[index][..8].try_into().unwrap());
        (self.task.pointer != 0 && self.task.completed == TASK.len()).then(|| TaskForceFields {
            pointer: self.task.pointer,
            vtable: word(0),
            handle: word(1),
            roster_owner: u32::from_le_bytes(self.task.bytes[2][..4].try_into().unwrap()),
            location: word(3) as usize,
            fleet: word(4) as usize,
            mine_exposure: word(5),
            modifiers: self.task.pointer.saturating_add(TASK_MODIFIERS),
            influences_count: Array::from_header(
                self.task.bytes[6][..16].try_into().unwrap(),
                8,
            )
            .map(|array| array.count),
        })
    }

    pub fn game_state(&self) -> Option<usize> {
        (self.globals.pointer != 0 && self.globals.completed == GLOBALS.len())
            .then(|| self.globals.word(0))
    }

    pub fn held(&self) -> HeldShip {
        let variants = self.current_variants();
        let last_extra = variants[1..]
            .iter()
            .rposition(|v| v.pointer != 0)
            .map(|i| i + 1)
            .unwrap_or(0);
        let (extra_variants, overflow_incomplete) = if last_extra == 0 {
            (None, false)
        } else {
            let boxed = engine_allocation::advisory(|| {
                let mut vec = engine_allocation::vec(last_extra).ok()?;
                vec.extend_from_slice(&variants[1..=last_extra]);
                engine_allocation::boxed_slice(vec).ok()
            });
            match boxed {
                Some(extra) => (Some(extra), false),
                None => (None, true),
            }
        };
        let (naval_power_index, naval_power) = match self.current_power {
            Some(index) => {
                let power = self.current[index].map_or(Object::NONE, |slot| self.naval_variants[slot]);
                if power.pointer != 0 {
                    (Some(index as u8), power)
                } else {
                    (None, Object::NONE)
                }
            }
            None => (None, Object::NONE),
        };
        HeldShip {
            ship: self.ship,
            heap: self.heap,
            variant0: variants[0],
            extra_variants,
            naval_power,
            naval_power_index,
            overflow_incomplete,
        }
    }

    pub fn held_variants_unchanged(&mut self, memory: &impl Memory, held: &HeldShip) -> bool {
        let heap = held.heap;
        self.visit_variants_of(memory, &heap);
        held.variants_complete() && self.same_variant_observations(held)
    }

    pub fn held_variant_unchanged(&mut self, memory: &impl Memory, held: &HeldVariant) -> bool {
        if !variant_complete(&held.0) {
            return false;
        }
        if held.pointer() == 0 {
            return true;
        }
        let slot = self.variant(memory, held.pointer());
        if held.1.pointer != 0 {
            self.naval_variant(memory, slot);
        }
        variant_complete(&self.variants[slot])
            && self.variants[slot].same(&held.0, &VARIANT)
            && (held.1.pointer == 0
                || same_naval_power(&self.variants[slot], &self.naval_variants[slot], &held.1)
                    && self.naval_variants[slot].completed == NAVAL_POWER.len())
    }

    pub fn same_variants(&self, held: &HeldShip) -> bool {
        held.variants_complete()
            && pool_complete(&self.ship, &self.heap)
            && self.same_variant_observations(held)
    }

    fn same_variant_observations(&self, held: &HeldShip) -> bool {
        let current_variants = self.current_variants();
        let current_naval = self.current_naval_variants();
        (0..POOL_ENTRIES).all(|index| {
            let current = &current_variants[index];
            let held_var = held.variant_at(index).copied().unwrap_or(Object::NONE);
            variant_complete(current) && current.same(&held_var, &VARIANT)
        }) && (0..POOL_ENTRIES).all(|index| {
            let current = &current_naval[index];
            let held_power = held.naval_at(index);
            (current.pointer == 0 || current.completed == NAVAL_POWER.len())
                && same_naval_power(&current_variants[index], current, &held_power)
        })
    }

    fn current_naval_variants(&self) -> [Object<3, 16>; POOL_ENTRIES] {
        std::array::from_fn(|index| {
            if self.current_power == Some(index) {
                self.current[index].map_or(Object::NONE, |slot| self.naval_variants[slot])
            } else {
                Object::NONE
            }
        })
    }

    fn current_variants(&self) -> [Object<8, 16>; POOL_ENTRIES] {
        self.current
            .map(|slot| slot.map_or(Object::NONE, |slot| self.variants[slot]))
    }

    pub fn task_force_of(
        &mut self,
        memory: &impl Memory,
        held: &HeldShip,
    ) -> Option<TaskForceFields> {
        self.visit_task_only(memory, held.task_force());
        self.task_force()
    }

    pub fn ensure_globals(&mut self, memory: &impl Memory) {
        if self.globals.pointer == 0 {
            let singleton = engine_sites::at(self.base, cgame_state::SINGLETON_RVA).unwrap_or(0);
            self.globals = Object::gather(memory, singleton, GLOBALS);
        }
    }

    pub fn task_force_at(
        &mut self,
        memory: &impl Memory,
        pointer: usize,
    ) -> Option<TaskForceFields> {
        self.visit_task_only(memory, pointer);
        self.task_force()
    }

    pub fn gather_task_forces(
        &mut self,
        memory: &impl Memory,
        pointers: &[usize],
        out: &mut [Option<TaskForceFields>],
    ) {
        self.ensure_globals(memory);
        const TASK_COALESCED: [(usize, usize); 5] = [
            (0, cunit::HANDLE + 8),
            (cunit::ROSTER_OWNER, cunit::LOCATION + 8 - cunit::ROSTER_OWNER),
            (ctask_force::FLEET, 8),
            (MINE_EXPOSURE, 8),
            (ctask_force::ATTACHED_HEADQUARTERS, 16),
        ];
        const TASK_FIELDS: [engine_native_memory::memory::RecordField; 5] =
            engine_native_memory::memory::packed_fields(TASK_COALESCED);
        const TASK_STRIDE: usize = engine_native_memory::memory::packed_stride(TASK_COALESCED);
        const TASK_LAYOUT: engine_native_memory::memory::RecordLayout<'static> =
            engine_native_memory::memory::RecordLayout::new(&TASK_FIELDS, TASK_STRIDE)
                .expect("valid task force batch layout");
        const OFF_VTABLE: usize = 0;
        const OFF_HANDLE: usize = cunit::HANDLE;
        const OFF_ROSTER_OWNER: usize = TASK_FIELDS[1].destination_offset;
        const OFF_LOCATION: usize =
            TASK_FIELDS[1].destination_offset + (cunit::LOCATION - cunit::ROSTER_OWNER);
        const OFF_FLEET: usize = TASK_FIELDS[2].destination_offset;
        const OFF_MINE_EXPOSURE: usize = TASK_FIELDS[3].destination_offset;
        const OFF_HQ: usize = TASK_FIELDS[4].destination_offset;
        const BATCH: usize = 64;
        let mut bytes = [0u8; BATCH * TASK_STRIDE];
        let mut complete = [false; BATCH];
        for (ptrs, dsts) in pointers.chunks(BATCH).zip(out.chunks_mut(BATCH)) {
            engine_native_memory::memory::gather_records_once(
                memory,
                ptrs,
                &TASK_LAYOUT,
                &mut bytes[..ptrs.len() * TASK_STRIDE],
                &mut complete[..ptrs.len()],
                engine_native_memory::batch_fallback::Batch::TaskForceGathers,
            );
            for (i, (&ptr, dst)) in ptrs.iter().zip(dsts.iter_mut()).enumerate() {
                if ptr != 0 && complete[i] {
                    let b = &bytes[i * TASK_STRIDE..(i + 1) * TASK_STRIDE];
                    *dst = Some(TaskForceFields {
                        pointer: ptr,
                        vtable: u64::from_le_bytes(b[OFF_VTABLE..OFF_VTABLE + 8].try_into().unwrap()),
                        handle: u64::from_le_bytes(b[OFF_HANDLE..OFF_HANDLE + 8].try_into().unwrap()),
                        roster_owner: u32::from_le_bytes(
                            b[OFF_ROSTER_OWNER..OFF_ROSTER_OWNER + 4].try_into().unwrap(),
                        ),
                        location: u64::from_le_bytes(
                            b[OFF_LOCATION..OFF_LOCATION + 8].try_into().unwrap(),
                        ) as usize,
                        fleet: u64::from_le_bytes(b[OFF_FLEET..OFF_FLEET + 8].try_into().unwrap())
                            as usize,
                        mine_exposure: u64::from_le_bytes(
                            b[OFF_MINE_EXPOSURE..OFF_MINE_EXPOSURE + 8].try_into().unwrap(),
                        ),
                        modifiers: ptr.saturating_add(TASK_MODIFIERS),
                        influences_count: Array::from_header(
                            b[OFF_HQ..OFF_HQ + 16].try_into().unwrap(),
                            8,
                        )
                        .map(|array| array.count),
                    });
                } else {
                    *dst = self.task_force_at(memory, ptr);
                }
            }
        }
    }

    pub fn visit_location(&mut self, memory: &impl Memory) {
        let location = self.task.word(TASK_LOCATION);
        if location != self.location.pointer {
            self.location = Object::gather(memory, location, LOCATION);
        }
    }

    fn visit_shared(&mut self, memory: &impl Memory) {
        self.visit_task(memory, self.ship.word(SHIP_TASK_FORCE));
    }

    fn visit_task(&mut self, memory: &impl Memory, task: usize) {
        self.visit_task_only(memory, task);
        self.visit_location(memory);
    }

    fn visit_task_only(&mut self, memory: &impl Memory, task: usize) {
        if self.globals.pointer == 0 {
            let singleton = engine_sites::at(self.base, cgame_state::SINGLETON_RVA).unwrap_or(0);
            self.globals = Object::gather(memory, singleton, GLOBALS);
        }
        if task != self.task.pointer {
            self.task = Object::gather(memory, task, TASK);
        }
    }

    fn visit_variants(&mut self, memory: &impl Memory) {
        let heap = self.heap;
        self.visit_variants_of(memory, &heap);
    }

    fn visit_variants_of(&mut self, memory: &impl Memory, heap: &Heap) {
        self.current = [None; POOL_ENTRIES];
        self.current_power = None;
        let Some(copied) = heap.entries() else {
            return;
        };
        let count = copied.len() / equipment_entry::STRIDE;
        let mut entries = [0; POOL_BYTES];
        entries[..copied.len()].copy_from_slice(copied);
        let entry = |index: usize| {
            let bytes = &entries[index * equipment_entry::STRIDE..];
            (
                u64::from_le_bytes(bytes[..8].try_into().unwrap()) as usize,
                i64::from_le_bytes(bytes[8..16].try_into().unwrap()),
            )
        };
        let mut selected = 0;
        for index in 1..count {
            if entry(index).1 > entry(selected).1 {
                selected = index;
            }
        }
        for index in 0..count {
            let (variant, amount) = entry(index);
            if variant != 0 && (amount > 0 || index == selected) {
                self.current[index] = Some(self.variant(memory, variant));
            }
        }
        if self.naval_power
            && let Some(slot) = self.current[selected]
        {
            self.current_power = Some(selected);
            self.naval_variant(memory, slot);
        }
    }

    fn variant(&mut self, memory: &impl Memory, variant: usize) -> usize {
        match self.slot(variant) {
            Ok(slot) => slot,
            Err(slot) => {
                self.variants[slot] = Object::gather(memory, variant, *variant_fields());
                self.naval_variants[slot] = Object::NONE;
                slot
            }
        }
    }

    fn slot(&mut self, variant: usize) -> Result<usize, usize> {
        if let Some(slot) = self
            .variants
            .iter()
            .position(|kept| kept.pointer == variant)
        {
            return Ok(slot);
        }
        while self.current.contains(&Some(self.next_variant)) {
            self.next_variant = (self.next_variant + 1) % VARIANT_SLOTS;
        }
        let slot = self.next_variant;
        self.next_variant = (slot + 1) % VARIANT_SLOTS;
        Err(slot)
    }

    fn naval_variant(&mut self, memory: &impl Memory, slot: usize) {
        if !self.naval_power || self.naval_variants[slot].pointer != 0 {
            return;
        }
        let original = &self.variants[slot];
        let Some(fields) = naval_power_fields(original) else {
            return;
        };
        let Some(expected) = engine_sites::at(self.base, engine_native_parts::equipment_variant_identity::VTABLE_RVA) else {
            return;
        };
        let header: [u8; 16] = original.bytes[0][..16]
            .try_into()
            .expect("variant identity span");
        if engine_native_parts::equipment_variant_identity::identity_from_header(expected, header).is_err() {
            return;
        }
        self.naval_variants[slot] = Object::gather(memory, original.pointer, fields);
    }

    pub fn memory<'a, M: Memory>(&'a self, source: &'a M) -> GatheredMemory<'a, M> {
        GatheredMemory {
            source,
            fields: self,
        }
    }
}

impl Served for ShipFields {
    fn lookup(&self, address: usize, len: usize) -> Lookup<'_> {
        match self.ship.lookup(ship_fields(), address, len) {
            Lookup::Source => {}
            found => return found,
        }
        match self.task.lookup(&TASK, address, len) {
            Lookup::Source => {}
            found => return found,
        }
        match self.location.lookup(&LOCATION, address, len) {
            Lookup::Source => {}
            found => return found,
        }
        match self.globals.lookup(&GLOBALS, address, len) {
            Lookup::Source => {}
            found => return found,
        }
        match self.heap.lookup(address, len) {
            Lookup::Source => {}
            found => return found,
        }
        for &slot in self.current.iter().flatten() {
            match self.variants[slot].lookup(variant_fields(), address, len) {
                Lookup::Source => {}
                found => return found,
            }
            let Some(fields) = naval_power_fields(&self.variants[slot]) else {
                continue;
            };
            match self.naval_variants[slot].lookup(&fields, address, len) {
                Lookup::Source => {}
                found => return found,
            }
        }
        Lookup::Source
    }
}

pub struct GatheredMemory<'a, M, F = ShipFields> {
    source: &'a M,
    fields: &'a F,
}

impl<'a, M: Memory, F: Served> GatheredMemory<'a, M, F> {
    pub(crate) fn new(source: &'a M, fields: &'a F) -> Self {
        Self { source, fields }
    }

    fn copy_mixed<const N: usize>(
        &self,
        addresses: [usize; N],
        destinations: &mut [&mut [u8]; N],
        prefetched: bool,
    ) -> usize {
        let mut failed = N;
        let mut any_served = false;
        let mut any_live = false;
        let bounds = self.fields.bounds();
        let lookups: [Lookup<'_>; N] = std::array::from_fn(|index| {
            let len = destinations[index].len();
            if len == 0 {
                return Lookup::Source;
            }
            let address = addresses[index];
            let lookup = if let Some((lo, hi)) = bounds
                && (address < lo || address >= hi)
            {
                Lookup::Source
            } else {
                self.fields.lookup(address, len)
            };
            match lookup {
                Lookup::Served(_) => any_served = true,
                Lookup::Failed => {
                    if failed == N {
                        failed = index;
                    }
                }
                Lookup::Source => {
                    if failed == N {
                        any_live = true;
                    }
                }
            }
            lookup
        });
        if !any_served && failed == N {
            return if prefetched {
                self.source
                    .copy_scattered_prefetched(addresses, destinations)
            } else {
                self.source.copy_scattered(addresses, destinations)
            };
        }
        let copied = if any_live {
            let mut spans = destinations.iter_mut().enumerate();
            let mut live_spans: [&mut [u8]; N] = std::array::from_fn(|_| {
                let (index, destination) = spans.next().unwrap();
                if index < failed && matches!(lookups[index], Lookup::Source) {
                    &mut **destination
                } else {
                    &mut []
                }
            });
            if prefetched {
                self.source
                    .copy_scattered_prefetched(addresses, &mut live_spans)
            } else {
                self.source.copy_scattered(addresses, &mut live_spans)
            }
        } else {
            N
        };
        let stop = copied.min(failed);
        for (destination, lookup) in destinations.iter_mut().zip(lookups).take(stop) {
            if let Lookup::Served(bytes) = lookup {
                destination.copy_from_slice(bytes);
            }
        }
        stop
    }
}

impl<M: Memory, F: Served> Memory for GatheredMemory<'_, M, F> {
    fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
        match self.fields.lookup(address, destination.len()) {
            Lookup::Served(bytes) => {
                destination.copy_from_slice(bytes);
                true
            }
            Lookup::Failed => false,
            Lookup::Source => self.source.copy(address, destination),
        }
    }

    fn read_scalar<T: Raw>(&self, address: usize) -> Option<T> {
        match self.fields.lookup(address, size_of::<T>()) {
            Lookup::Served(bytes) => scalar_from_bytes(bytes),
            Lookup::Failed => None,
            Lookup::Source => self.source.read_scalar(address),
        }
    }

    fn prefetch(&self, address: usize, len: usize) {
        self.source.prefetch(address, len);
    }

    fn copy_scattered<const N: usize>(
        &self,
        addresses: [usize; N],
        destinations: &mut [&mut [u8]; N],
    ) -> usize {
        self.copy_mixed(addresses, destinations, false)
    }

    fn copy_scattered_prefetched<const N: usize>(
        &self,
        addresses: [usize; N],
        destinations: &mut [&mut [u8]; N],
    ) -> usize {
        self.copy_mixed(addresses, destinations, true)
    }

    fn copy_records(
        &self,
        sources: RecordSources<'_>,
        layout: &RecordLayout<'_>,
        destination: &mut [u8],
    ) -> usize {
        let address = |row: usize, field: &engine_native_memory::memory::RecordField| {
            sources
                .pointer(row)
                .filter(|&pointer| pointer != 0)
                .and_then(|pointer| pointer.checked_add(field.source_offset))
                .filter(|&address| address.checked_add(field.len).is_some())
        };
        let gathered = if let Some((lo, hi)) = self.fields.bounds() {
            if lo == hi {
                false
            } else {
                let mut min_off = usize::MAX;
                let mut max_end = 0usize;
                for field in layout.fields() {
                    if field.len != 0 {
                        min_off = min_off.min(field.source_offset);
                        max_end = max_end.max(field.source_offset.saturating_add(field.len));
                    }
                }
                min_off < max_end
                    && (0..sources.len()).any(|row| {
                        sources
                            .pointer(row)
                            .filter(|&pointer| pointer != 0)
                            .is_some_and(|pointer| {
                                let row_lo = pointer.saturating_add(min_off);
                                let row_hi = pointer.saturating_add(max_end);
                                row_lo < hi
                                    && row_hi > lo
                                    && layout.fields().iter().any(|field| {
                                        field.len != 0
                                            && address(row, field).is_some_and(|address| {
                                                !matches!(
                                                    self.fields.lookup(address, field.len),
                                                    Lookup::Source
                                                )
                                            })
                                    })
                            })
                    })
            }
        } else {
            (0..sources.len()).any(|row| {
                layout.fields().iter().any(|field| {
                    field.len != 0
                        && address(row, field).is_some_and(|address| {
                            !matches!(self.fields.lookup(address, field.len), Lookup::Source)
                        })
                })
            })
        };
        if !gathered {
            return self.source.copy_records(sources, layout, destination);
        }
        let Some(count) = layout.count(sources, destination.len()) else {
            return 0;
        };
        if count == 0 || layout.fields().iter().all(|field| field.len == 0) {
            return count;
        }
        let mut completed = 0;
        for row in 0..sources.len() {
            for field in layout.fields() {
                if field.len != 0 {
                    let Some(address) = address(row, field) else {
                        return completed;
                    };
                    let start = row * layout.stride() + field.destination_offset;
                    if !self.copy(address, &mut destination[start..start + field.len]) {
                        return completed;
                    }
                }
                completed += 1;
            }
        }
        completed
    }

    fn authenticated_countries(
        &self,
        base: usize,
        game_state: usize,
    ) -> Option<engine_native_memory::country_identity::AuthenticatedRoster<'_>> {
        self.source.authenticated_countries(base, game_state)
    }

    fn authenticated_reserved_country(
        &self,
        base: usize,
        game_state: usize,
    ) -> Option<Result<engine_native_memory::country_identity::Country, &'static str>> {
        self.source.authenticated_reserved_country(base, game_state)
    }

    fn authenticated_reserved_country_observation(
        &self,
        base: usize,
        game_state: usize,
    ) -> Option<engine_native_memory::country_identity::ReservedCountryObservation> {
        self.source
            .authenticated_reserved_country_observation(base, game_state)
    }

    fn modifier_accumulator_value(
        &self,
        address: usize,
        key: u32,
    ) -> Option<Result<engine_native_memory::modifier_cache::Value, &'static str>> {
        self.source.modifier_accumulator_value(address, key)
    }

    fn modifier_definitions(&self) -> Option<&engine_native_memory::modifier_cache::PassDefinitions> {
        self.source.modifier_definitions()
    }
}

const SWITCHED_BATCH_MAX: usize = 64;

struct SwitchedBatch<const N: usize> {
    fields: [(usize, usize); N],
    record_fields: [engine_native_memory::memory::RecordField; N],
    stride: usize,
    pointers: [usize; SWITCHED_BATCH_MAX],
    count: usize,
    total_copied: usize,
    buf: Vec<u8>,
    active: Option<(usize, usize)>,
}

impl<const N: usize> SwitchedBatch<N> {
    fn new(fields: [(usize, usize); N]) -> Self {
        let mut stride = 0usize;
        let record_fields = std::array::from_fn(|i| {
            let (source_offset, len) = fields[i];
            let destination_offset = stride;
            stride += len;
            engine_native_memory::memory::RecordField {
                source_offset,
                destination_offset,
                len,
            }
        });
        Self {
            fields,
            record_fields,
            stride,
            pointers: [0; SWITCHED_BATCH_MAX],
            count: 0,
            total_copied: 0,
            buf: Vec::new(),
            active: None,
        }
    }

    fn gather(&mut self, source: &impl Memory, pointers: &[usize]) -> bool {
        self.count = 0;
        self.total_copied = 0;
        self.active = None;
        if N == 0 || pointers.is_empty() || pointers.len() > SWITCHED_BATCH_MAX {
            return false;
        }
        if pointers.contains(&0) {
            return false;
        }
        let needed = pointers.len().saturating_mul(self.stride);
        if self.buf.len() < needed {
            let extra = needed - self.buf.len();
            if self.buf.try_reserve(extra).is_err() {
                return false;
            }
            self.buf.resize(needed, 0);
        }
        let Some(layout) = RecordLayout::new(&self.record_fields, self.stride) else {
            return false;
        };
        let copied = source.copy_records(
            RecordSources::Pointers(pointers),
            &layout,
            &mut self.buf[..needed],
        );
        self.pointers[..pointers.len()].copy_from_slice(pointers);
        self.count = pointers.len();
        self.total_copied = copied;
        true
    }

    fn select(&mut self, pointer: usize) -> bool {
        if self.count == 0 || pointer == 0 {
            self.active = None;
            return false;
        }
        let next_hint = self.active.map_or(0, |(row, _)| row + 1);
        let row = if next_hint < self.count && self.pointers[next_hint] == pointer {
            next_hint
        } else if let Some(row) = self.pointers[..self.count].iter().position(|&p| p == pointer) {
            row
        } else {
            self.active = None;
            return false;
        };
        let complete_rows = self.total_copied / N;
        let completed = match row.cmp(&complete_rows) {
            Ordering::Less => N,
            Ordering::Equal => self.total_copied % N,
            Ordering::Greater => {
                self.active = None;
                return false;
            }
        };
        self.active = Some((row, completed));
        true
    }
}

impl<const N: usize> Served for SwitchedBatch<N> {
    fn lookup(&self, address: usize, len: usize) -> Lookup<'_> {
        let Some((row, completed)) = self.active else {
            return Lookup::Source;
        };
        let pointer = self.pointers[row];
        if pointer == 0 || len == 0 {
            return Lookup::Source;
        }
        let Some(offset) = address.checked_sub(pointer) else {
            return Lookup::Source;
        };
        let Some(end) = offset.checked_add(len) else {
            return Lookup::Source;
        };
        if self
            .fields
            .last()
            .is_none_or(|&(start, width)| offset >= start + width)
        {
            return Lookup::Source;
        }
        let Some(index) = self
            .fields
            .partition_point(|&(start, _)| start <= offset)
            .checked_sub(1)
        else {
            return Lookup::Source;
        };
        let (start, width) = self.fields[index];
        if end > start + width {
            return Lookup::Source;
        }
        match index.cmp(&completed) {
            Ordering::Less => {
                let base = row * self.stride + self.record_fields[index].destination_offset;
                Lookup::Served(&self.buf[base + (offset - start)..base + (end - start)])
            }
            Ordering::Equal if offset == start && len == width => Lookup::Failed,
            _ => Lookup::Source,
        }
    }

    #[inline]
    fn bounds(&self) -> Option<(usize, usize)> {
        let Some((row, _)) = self.active else {
            return Some((0, 0));
        };
        let pointer = self.pointers[row];
        if pointer == 0 || N == 0 {
            return Some((0, 0));
        }
        let lo = pointer.checked_add(self.fields[0].0)?;
        let last = self.fields[N - 1];
        let hi = pointer.checked_add(last.0)?.checked_add(last.1)?;
        Some((lo, hi))
    }
}

struct SwitchedState<const N: usize> {
    current: GatheredObject<N>,
    batch: SwitchedBatch<N>,
}

impl<const N: usize> Served for SwitchedState<N> {
    #[inline]
    fn lookup(&self, address: usize, len: usize) -> Lookup<'_> {
        if self.batch.active.is_some() {
            self.batch.lookup(address, len)
        } else {
            self.current.lookup(address, len)
        }
    }

    #[inline]
    fn bounds(&self) -> Option<(usize, usize)> {
        if self.batch.active.is_some() {
            self.batch.bounds()
        } else {
            self.current.bounds()
        }
    }
}

pub struct SwitchedObject<'a, M, const N: usize> {
    source: &'a M,
    fields: [(usize, usize); N],
    state: std::cell::RefCell<SwitchedState<N>>,
}

impl<'a, M: Memory, const N: usize> SwitchedObject<'a, M, N> {
    pub fn new(source: &'a M, fields: [(usize, usize); N]) -> Self {
        Self {
            source,
            fields,
            state: std::cell::RefCell::new(SwitchedState {
                current: GatheredObject::gather(source, 0, fields),
                batch: SwitchedBatch::new(fields),
            }),
        }
    }

    pub fn select_batch(&self, pointers: &[usize]) -> bool {
        self.state.borrow_mut().batch.gather(self.source, pointers)
    }

    pub fn select(&self, pointer: usize) {
        let mut state = self.state.borrow_mut();
        if !state.batch.select(pointer) {
            state.current = GatheredObject::gather(self.source, pointer, self.fields);
        }
    }

    pub fn complete(&self) -> bool {
        let state = self.state.borrow();
        if let Some((_, completed)) = state.batch.active {
            completed >= N
        } else {
            state.current.object.completed >= N
        }
    }
}

impl<M: Memory, const N: usize> Memory for SwitchedObject<'_, M, N> {
    fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
        let state = self.state.borrow();
        GatheredMemory::new(self.source, &*state).copy(address, destination)
    }

    fn read_scalar<T: Raw>(&self, address: usize) -> Option<T> {
        let state = self.state.borrow();
        GatheredMemory::new(self.source, &*state).read_scalar(address)
    }

    fn prefetch(&self, address: usize, len: usize) {
        self.source.prefetch(address, len);
    }

    fn copy_scattered<const K: usize>(
        &self,
        addresses: [usize; K],
        destinations: &mut [&mut [u8]; K],
    ) -> usize {
        let state = self.state.borrow();
        GatheredMemory::new(self.source, &*state).copy_scattered(addresses, destinations)
    }

    fn copy_scattered_prefetched<const K: usize>(
        &self,
        addresses: [usize; K],
        destinations: &mut [&mut [u8]; K],
    ) -> usize {
        let state = self.state.borrow();
        GatheredMemory::new(self.source, &*state).copy_scattered_prefetched(addresses, destinations)
    }

    fn copy_records(
        &self,
        sources: RecordSources<'_>,
        layout: &RecordLayout<'_>,
        destination: &mut [u8],
    ) -> usize {
        let state = self.state.borrow();
        GatheredMemory::new(self.source, &*state).copy_records(sources, layout, destination)
    }

    fn authenticated_countries(
        &self,
        base: usize,
        game_state: usize,
    ) -> Option<engine_native_memory::country_identity::AuthenticatedRoster<'_>> {
        self.source.authenticated_countries(base, game_state)
    }

    fn authenticated_reserved_country(
        &self,
        base: usize,
        game_state: usize,
    ) -> Option<Result<engine_native_memory::country_identity::Country, &'static str>> {
        self.source.authenticated_reserved_country(base, game_state)
    }

    fn authenticated_reserved_country_observation(
        &self,
        base: usize,
        game_state: usize,
    ) -> Option<engine_native_memory::country_identity::ReservedCountryObservation> {
        self.source
            .authenticated_reserved_country_observation(base, game_state)
    }

    fn modifier_accumulator_value(
        &self,
        address: usize,
        key: u32,
    ) -> Option<Result<engine_native_memory::modifier_cache::Value, &'static str>> {
        self.source.modifier_accumulator_value(address, key)
    }

    fn modifier_definitions(&self) -> Option<&engine_native_memory::modifier_cache::PassDefinitions> {
        self.source.modifier_definitions()
    }
}

#[cfg(test)]
pub(super) struct FaultAt<'a, M> {
    pub(super) source: &'a M,
    pub(super) fault: Option<usize>,
    pub(super) reads: std::cell::RefCell<Vec<(usize, usize)>>,
    pub(super) failed: std::cell::RefCell<Vec<(usize, usize)>>,
}

#[cfg(test)]
impl<'a, M> FaultAt<'a, M> {
    pub(super) fn new(source: &'a M, fault: Option<usize>) -> Self {
        Self {
            source,
            fault,
            reads: std::cell::RefCell::new(Vec::new()),
            failed: std::cell::RefCell::new(Vec::new()),
        }
    }

    pub(super) fn retried(&self) -> bool {
        let failed = self.failed.borrow();
        failed
            .iter()
            .enumerate()
            .any(|(index, read)| failed[..index].contains(read))
    }

    pub(super) fn edges(&self) -> Vec<usize> {
        let mut edges: Vec<usize> = self
            .reads
            .borrow()
            .iter()
            .flat_map(|&(address, len)| [address, address + len.max(1) - 1])
            .collect();
        edges.sort_unstable();
        edges.dedup();
        edges
    }
}

#[cfg(test)]
impl<M: Memory> Memory for FaultAt<'_, M> {
    fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
        self.reads.borrow_mut().push((address, destination.len()));
        let touched = self.fault.is_some_and(|fault| {
            address <= fault && fault < address.saturating_add(destination.len())
        });
        if touched || !self.source.copy(address, destination) {
            self.failed.borrow_mut().push((address, destination.len()));
            return false;
        }
        true
    }
}

#[cfg(test)]
mod tests;
