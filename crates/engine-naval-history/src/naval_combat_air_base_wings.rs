
use engine_sites::Rva;
use engine_native_memory::{Memory, cpdx_array::Array, read, walk::Outcome};
use engine_native_air::{cair_base, ccountry_air_container};
use engine_native_parts::{cair_wing_pool, creference_registry};
use std::{
    collections::HashSet,
    hash::{BuildHasherDefault, Hasher},
};

#[derive(Default)]
struct HandleHasher(u64);

impl Hasher for HandleHasher {
    fn finish(&self) -> u64 {
        let mut x = self.0;
        x ^= x >> 33;
        x = x.wrapping_mul(0xff51_afd7_ed55_8ccd);
        x ^= x >> 33;
        x = x.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
        x ^ (x >> 33)
    }
    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 = self.0.rotate_left(8) ^ u64::from(byte);
        }
    }
    fn write_u64(&mut self, value: u64) {
        self.0 = value;
    }
}

#[derive(Debug, Default)]
pub struct UniqueHandles {
    order: Vec<u64>,
    members: HashSet<u64, BuildHasherDefault<HandleHasher>>,
}

impl UniqueHandles {
    pub fn try_with_capacity(capacity: usize) -> std::io::Result<Self> {
        let mut handles = Self::default();
        handles.try_reserve(capacity)?;
        Ok(handles)
    }
    pub fn clear(&mut self) {
        self.order.clear();
        self.members.clear();
    }
    pub fn try_insert(&mut self, handle: u64) -> std::io::Result<()> {
        if self.order.len() == self.order.capacity()
            || self.members.len() == self.members.capacity()
        {
            if self.members.contains(&handle) {
                return Ok(());
            }
            crate::allocation::reserve(&mut self.order, 1)?;
            crate::allocation::reserve_set(&mut self.members, 1)?;
        }
        if self.members.insert(handle) {
            self.order.push(handle);
        }
        Ok(())
    }
    pub fn as_slice(&self) -> &[u64] {
        &self.order
    }
    pub fn len(&self) -> usize {
        self.order.len()
    }
    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }
    pub fn capacity(&self) -> usize {
        self.order.capacity().min(self.members.capacity())
    }
    pub fn try_reserve(&mut self, capacity: usize) -> std::io::Result<()> {
        let additional = capacity.saturating_sub(self.order.len());
        crate::allocation::reserve(&mut self.order, additional)?;
        let additional = capacity.saturating_sub(self.members.len());
        crate::allocation::reserve_set(&mut self.members, additional)
    }
    pub fn allocated_bytes(&self) -> usize {
        self.order.capacity() * size_of::<u64>() + self.members.capacity() * (size_of::<u64>() + 1)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Row {
    pub base: u64,
    pub wings_start: usize,
    pub wings_len: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Walk {
    pub outcome: Outcome,
    pub wings_len: usize,
    pub required_wings: usize,
}

pub fn walk(
    memory: &impl Memory,
    module_base: usize,
    base_handles: &UniqueHandles,
    rows: &mut Vec<Row>,
    wings: &mut Vec<u64>,
) -> Walk {
    walk_buffer(
        memory,
        module_base,
        base_handles,
        engine_native_memory::walk::Buffer::Growing(rows),
        engine_native_memory::walk::Buffer::Growing(wings),
    )
}

fn walk_buffer(
    memory: &impl Memory,
    module_base: usize,
    base_handles: &UniqueHandles,
    mut rows: engine_native_memory::walk::Buffer<'_, Row>,
    mut wings: engine_native_memory::walk::Buffer<'_, u64>,
) -> Walk {
    let mut state = State::default();
    let result = (|| {
        rows.ensure(base_handles.len())?;
        for &handle in base_handles.as_slice() {
            if handle == 0 || handle as u32 != engine_native_parts::cair_base_layout::TYPE {
                return Err("naval combat air base handle invalid");
            }
            let pointer = creference_registry::resolve(memory, module_base, handle)?
                .ok_or("naval combat air base unresolved")?;
            let start = state.wings_len;
            let fits = state.len < rows.len();
            read_base(
                memory,
                module_base,
                handle,
                pointer,
                &mut wings,
                fits,
                &mut state,
            )?;
            if fits && state.required_wings - state.completed_wings <= wings.len() - start {
                rows[state.len] = Row {
                    base: handle,
                    wings_start: start,
                    wings_len: state.wings_len - start,
                };
                state.len += 1;
            } else {
                state.wings_len = start;
                state.unread_rows = state
                    .unread_rows
                    .checked_add(1)
                    .ok_or("naval combat air base omitted count overflow")?;
            }
            state.completed_wings = state.required_wings;
        }
        Ok(if state.unread_rows == 0 {
            Outcome::Rows { len: state.len }
        } else {
            Outcome::Truncated {
                len: state.len,
                unread_rows: state.unread_rows,
            }
        })
    })();
    Walk {
        outcome: result.unwrap_or_else(|reason| Outcome::Unavailable { reason }),
        wings_len: state.wings_len,
        required_wings: state.required_wings,
    }
}

#[derive(Default)]
struct State {
    len: usize,
    unread_rows: u32,
    wings_len: usize,
    required_wings: usize,
    completed_wings: usize,
}

fn read_base(
    memory: &impl Memory,
    module_base: usize,
    handle: u64,
    pointer: usize,
    wings: &mut engine_native_memory::walk::Buffer<'_, u64>,
    store: bool,
    state: &mut State,
) -> Result<(), &'static str> {
    vtable(memory, module_base, pointer, engine_native_parts::cair_base_layout::VTABLE_RVA)?;
    if field(memory, pointer, engine_native_parts::cair_base_layout::HANDLE)? != handle {
        return Err("naval combat air base registry identity mismatch");
    }
    let containers = array(memory, pointer, cair_base::REGISTERED_CONTAINERS)?;
    for container_index in 0..containers.count {
        let container = member_pointer(memory, containers, container_index)?;
        if container == 0 {
            return Err("dense air base container pointer null");
        }
        vtable(
            memory,
            module_base,
            container,
            ccountry_air_container::VTABLE_RVA,
        )?;
        let pools = array(memory, container, ccountry_air_container::POOLS)?;
        for pool_index in 0..pools.count {
            let pool = member_pointer(memory, pools, pool_index)?;
            if pool == 0 {
                return Err("dense air base pool pointer null");
            }
            vtable(memory, module_base, pool, cair_wing_pool::VTABLE_RVA)?;
            let members = array(memory, pool, cair_wing_pool::WINGS)?;
            if store {
                wings.ensure(
                    state
                        .wings_len
                        .checked_add(members.count as usize)
                        .ok_or("dense air base wing length overflow")?,
                )?;
            }
            for wing_index in 0..members.count {
                let wing = member_pointer(memory, members, wing_index)?;
                if wing == 0 {
                    return Err("dense air base wing pointer null");
                }
                vtable(memory, module_base, wing, engine_native_parts::cair_wing_layout::VTABLE_RVA)?;
                vtable(
                    memory,
                    module_base,
                    wing.checked_add(engine_native_parts::cair_wing_layout::SECONDARY)
                        .ok_or("dense air base wing pointer overflow")?,
                    engine_native_parts::cair_wing_layout::SECONDARY_VTABLE_RVA,
                )?;
                let id = field(memory, wing, engine_native_parts::cair_wing_layout::REFERENCE_TYPE)?;
                if id == 0 || id as u32 != engine_native_parts::cair_wing_layout::TYPE {
                    return Err("dense air base wing handle invalid");
                }
                state.required_wings = state
                    .required_wings
                    .checked_add(1)
                    .ok_or("dense air base wing demand overflow")?;
                if store && let Some(destination) = wings.get_mut(state.wings_len) {
                    *destination = id;
                    state.wings_len += 1;
                }
            }
        }
    }
    Ok(())
}

fn field(memory: &impl Memory, pointer: usize, offset: usize) -> Result<u64, &'static str> {
    pointer
        .checked_add(offset)
        .and_then(|at| read::<u64>(memory, at))
        .ok_or("dense air base field unreadable")
}

fn array(memory: &impl Memory, pointer: usize, offset: usize) -> Result<Array, &'static str> {
    pointer
        .checked_add(offset)
        .and_then(|at| Array::read(memory, at, 8))
        .ok_or("dense air base vector unreadable or invalid")
}

fn member_pointer(memory: &impl Memory, array: Array, index: u32) -> Result<usize, &'static str> {
    array
        .element(index, 8)
        .and_then(|at| read::<u64>(memory, at))
        .and_then(|pointer| usize::try_from(pointer).ok())
        .ok_or("dense air base member pointer unreadable or overflow")
}

fn vtable(
    memory: &impl Memory,
    module_base: usize,
    pointer: usize,
    key: Rva,
) -> Result<(), &'static str> {
    let expected = engine_sites::at(module_base, key).ok_or("module address overflow")? as u64;
    if read::<u64>(memory, pointer) == Some(expected) {
        Ok(())
    } else {
        Err("dense air base object vtable mismatch")
    }
}
