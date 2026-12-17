
use engine_sites::Rva;
use engine_native_memory::{
    Memory,
    cpdx_array::Array,
    memory::Raw,
    read,
    read_slice,
    walk::Outcome,
};
use engine_native::{ccountry, cgame_state};
use crate::{
    clocal_intel_network,
    cstrategic_operative,
    cstrategic_operative_manager,
    csub_intel_network,
    intel_network_graph,
    intel_network_graph_row,
    intel_network_graph_vertex,
};

pub const VTABLE_RVA: Rva = Rva(0x2a1_dcd8);
pub const TARGET: usize = 0x08;
pub const CONSTRUCTOR_RVA: Rva = Rva(0x125_ccf0);
pub const LOCAL_NETWORK: usize = 0x10;
pub const SUBNETWORKS_DATA: usize = 0x78;
pub const STATIC_SOURCE_REFERENCE: usize = 0xa8;
pub const COVERED_CORE_STATES: usize = 0xc0;
pub const CONTROLLED_STRENGTH_SUM: usize = 0xd0;
pub const MAX_STATE_STRENGTH: usize = 0xe0;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub native_ordinal: u32,
    pub owner_country: u32,
    pub target_country: u32,
    pub state_id: i32,
    pub strength_raw: Option<i64>,
    pub subnetwork_selector: i32,
    pub local_strength_raw: i64,
    pub gain_raw: i64,
    pub gain_from_operatives_raw: i64,
    pub gain_from_adjacency_raw: i64,
    pub local_quiet: u8,
    pub gain_factor_raw: Option<i64>,
    pub strength_target_raw: Option<i64>,
    pub target_from_operatives_raw: Option<i64>,
    pub target_from_counterintelligence_raw: Option<i64>,
    pub subnetwork_quiet: u8,
}

#[derive(Clone, Copy)]
struct Subnetwork {
    strength_raw: i64,
    gain_factor_raw: i64,
    strength_target_raw: i64,
    target_from_operatives_raw: i64,
    target_from_counterintelligence_raw: i64,
    quiet: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub native_pointer: usize,
    pub owner_country: u32,
    pub target_country: u32,
    pub ordinal: u32,
    pub covered_core_states: i32,
    pub covered_controlled_states: i32,
    pub covered_worth: i32,
    pub controlled_strength_sum: i64,
    pub core_strength_sum: i64,
    pub max_state_strength: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NetworkWalk {
    pub states: Outcome,
    pub summaries: Outcome,
}

#[derive(Default)]
pub struct SummaryCache {
    rows: Vec<Summary>,
}

impl SummaryCache {
    pub const fn new() -> Self {
        Self { rows: Vec::new() }
    }
    pub fn allocated_bytes(&self) -> usize {
        self.rows.capacity() * std::mem::size_of::<Summary>()
    }
    pub fn invalidate(&mut self) {
        self.rows.clear();
    }
}

pub fn walk_with_cached_summaries(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    states: &mut Vec<Row>,
    summary_rows: &mut Vec<Summary>,
    cache: &mut SummaryCache,
    refresh: bool,
) -> NetworkWalk {
    let mut summary = SummaryCapture {
        output: engine_native_memory::walk::Buffer::Growing(summary_rows),
        len: 0,
        failure: None,
        held: if refresh { &[] } else { &cache.rows },
        fresh: false,
    };
    let states = walk_inner(
        memory,
        base,
        game_state,
        engine_native_memory::walk::Buffer::Growing(states),
        Some(&mut summary),
    );
    let summaries = if let Some(reason) = summary.failure {
        Outcome::Unavailable { reason }
    } else if matches!(states, Outcome::Rows { .. }) {
        Outcome::Rows { len: summary.len }
    } else {
        Outcome::Unavailable {
            reason: "intel network summary census incomplete",
        }
    };
    let changed_cache = refresh || summary.fresh;
    if let Outcome::Rows { len } = summaries {
        if !changed_cache {
            return NetworkWalk { states, summaries };
        }
        let captured = &summary_rows[..len];
        if engine_allocation::resize_default(&mut cache.rows, len).is_err() {
            cache.rows.clear();
            return NetworkWalk {
                states,
                summaries: Outcome::Unavailable {
                    reason: "intel network summary cache allocation failed",
                },
            };
        }
        cache.rows.copy_from_slice(captured);
        cache.rows.sort_unstable_by_key(|row| row.native_pointer);
    } else if refresh {
        cache.rows.clear();
    }
    NetworkWalk { states, summaries }
}

struct SummaryCapture<'a> {
    output: engine_native_memory::walk::Buffer<'a, Summary>,
    len: usize,
    failure: Option<&'static str>,
    held: &'a [Summary],
    fresh: bool,
}

impl SummaryCapture<'_> {
    fn visit(
        &mut self,
        memory: &impl Memory,
        network: usize,
        owner: u32,
        target: u32,
        ordinal: u32,
    ) {
        if self.failure.is_some() {
            return;
        }
        let result = (|| {
            if !self.output.ensure(
                self.len
                    .checked_add(1)
                    .ok_or("intel network summary demand overflow")?,
            )? {
                return Err("intel network summary storage unavailable");
            }
            let held = self
                .held
                .binary_search_by_key(&network, |row| row.native_pointer)
                .ok()
                .map(|index| self.held[index])
                .filter(|row| row.owner_country == owner && row.target_country == target);
            self.output[self.len] = if let Some(held) = held {
                Summary { ordinal, ..held }
            } else {
                self.fresh = true;
                let coverage = field::<[u8; 12]>(memory, network, COVERED_CORE_STATES)?;
                let strengths = field::<[u8; 24]>(memory, network, CONTROLLED_STRENGTH_SUM)?;
                let count = |index: usize| {
                    i32::from_le_bytes(coverage[index * 4..index * 4 + 4].try_into().unwrap())
                };
                let strength = |index: usize| {
                    i64::from_le_bytes(strengths[index * 8..index * 8 + 8].try_into().unwrap())
                };
                Summary {
                    native_pointer: network,
                    owner_country: owner,
                    target_country: target,
                    ordinal,
                    covered_core_states: count(0),
                    covered_controlled_states: count(1),
                    covered_worth: count(2),
                    controlled_strength_sum: strength(0),
                    core_strength_sum: strength(1),
                    max_state_strength: strength(2),
                }
            };
            self.len += 1;
            Ok(())
        })();
        self.failure = result.err();
    }
}

pub fn count(memory: &impl Memory, base: usize, game_state: usize) -> Outcome {
    walk_buffer(memory, base, game_state, engine_native_memory::walk::Buffer::Count)
}

pub fn walk(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    output: &mut Vec<Row>,
) -> Outcome {
    walk_buffer(
        memory,
        base,
        game_state,
        engine_native_memory::walk::Buffer::Growing(output),
    )
}

pub fn walk_buffer(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    output: engine_native_memory::walk::Buffer<'_, Row>,
) -> Outcome {
    walk_inner(memory, base, game_state, output, None)
}

fn walk_inner(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    mut output: engine_native_memory::walk::Buffer<'_, Row>,
    mut summaries: Option<&mut SummaryCapture<'_>>,
) -> Outcome {
    let result = (|| {
        let countries = ccountry::Reader::new(memory, base, game_state)?;
        let manager = pointer(memory, game_state, cgame_state::STRATEGIC_OPERATIVE_MANAGER)?;
        if manager == 0 {
            return Ok(Outcome::Rows { len: 0 });
        }
        let strategic = array(
            memory,
            manager,
            cstrategic_operative_manager::OPERATIVES_DATA,
            8,
        )?;
        let mut len = 0_usize;
        let mut unread_rows = 0_u32;
        let mut seen = engine_native_memory::slot_set::SlotSet::new();
        for slot in 1..countries.count() {
            let Some(country) = countries.at(slot)? else {
                continue;
            };
            let operative = strategic
                .element(slot, 8)
                .and_then(|address| read::<u64>(memory, address))
                .and_then(|pointer| usize::try_from(pointer).ok())
                .ok_or("intel strategic operative slot unreadable or outside the vector")?;
            if operative == 0 {
                continue;
            }
            vtable(memory, base, operative, cstrategic_operative::VTABLE_RVA)?;
            let owner = field::<u32>(memory, operative, cstrategic_operative::OWNER)?;
            if countries.resolve(owner)?.pointer != country.pointer {
                return Err("intel strategic owner does not match country slot");
            }
            let networks = array(memory, operative, cstrategic_operative::NETWORKS_DATA, 8)?;
            seen.clear();
            for network_slot in 0..networks.count {
                let network = element_pointer(memory, networks, network_slot)?;
                vtable(memory, base, network, VTABLE_RVA)?;
                let target = field::<u32>(memory, network, TARGET)?;
                let target_country = countries.resolve(target)?;
                if target_country.pointer == country.pointer {
                    return Err("intel network target equals its owner");
                }
                if seen.insert(target_country.canonical_slot, || {
                    for previous in 0..network_slot {
                        let earlier = element_pointer(memory, networks, previous)?;
                        let earlier_target = field::<u32>(memory, earlier, TARGET)?;
                        if countries.resolve(earlier_target)?.pointer == target_country.pointer {
                            return Ok(true);
                        }
                    }
                    Ok(false)
                })? {
                    return Err("duplicate intel network target for owner");
                }
                if let Some(summaries) = summaries.as_deref_mut() {
                    summaries.visit(memory, network, owner, target, network_slot);
                }
                let local = network
                    .checked_add(LOCAL_NETWORK)
                    .ok_or("intel address overflow")?;
                vtable(memory, base, local, clocal_intel_network::VTABLE_RVA)?;
                let graph = pointer(memory, local, clocal_intel_network::GRAPH)?;
                if graph == 0 {
                    return Err("intel graph is null");
                }
                let begin = pointer(memory, graph, intel_network_graph::ROWS_BEGIN)?;
                let end = pointer(memory, graph, intel_network_graph::ROWS_END)?;
                let row_bytes = end.checked_sub(begin).ok_or("intel graph range reversed")?;
                if row_bytes % intel_network_graph_row::STRIDE != 0
                    || (row_bytes != 0 && begin == 0)
                {
                    return Err("intel graph row range invalid");
                }
                let row_count = row_bytes / intel_network_graph_row::STRIDE;
                let vertices = array(
                    memory,
                    graph,
                    intel_network_graph::VERTICES_DATA,
                    intel_network_graph_vertex::STRIDE,
                )?;
                let subnetworks = array(
                    memory,
                    network,
                    SUBNETWORKS_DATA,
                    csub_intel_network::STRIDE,
                )?;
                let quiet = array(memory, local, clocal_intel_network::QUIET_DATA, 1)?;
                output.ensure(
                    len.checked_add(vertices.count as usize)
                        .ok_or("intel network row demand overflow")?,
                )?;
                let mut previous_state = None;
                let mut vertex_index = 0;
                while vertex_index < vertices.count {
                    if len == output.len() {
                        unread_rows = unread_rows
                            .checked_add(vertices.count - vertex_index)
                            .ok_or("intel unread row count overflow")?;
                        break;
                    }
                    const BATCH: usize = 64;
                    let count = BATCH
                        .min((vertices.count - vertex_index) as usize)
                        .min(output.len() - len);
                    let vertex = vertices
                        .element(vertex_index, intel_network_graph_vertex::STRIDE)
                        .ok_or("intel vertex address overflow")?;
                    let mut vertex_bytes = [0_u8; BATCH * intel_network_graph_vertex::STRIDE];
                    if !read_slice(
                        memory,
                        vertex,
                        &mut vertex_bytes[..count * intel_network_graph_vertex::STRIDE],
                    ) {
                        return Err("intel vertex unreadable");
                    }
                    let mut selector_addresses = [0; BATCH];
                    for (index, bytes) in vertex_bytes[..count * intel_network_graph_vertex::STRIDE]
                        .chunks_exact(intel_network_graph_vertex::STRIDE)
                        .enumerate()
                    {
                        let state_id = i32::from_le_bytes(bytes[..4].try_into().unwrap());
                        let row_index = u64::from_le_bytes(bytes[8..].try_into().unwrap());
                        if state_id <= 0
                            || previous_state.is_some_and(|previous| previous >= state_id)
                        {
                            return Err("intel state ids are invalid or not strictly ordered");
                        }
                        previous_state = Some(state_id);
                        let row_index =
                            usize::try_from(row_index).map_err(|_| "intel row index overflow")?;
                        if row_index >= row_count {
                            return Err("intel graph row index outside rows");
                        }
                        selector_addresses[index] = row_index
                            .checked_mul(intel_network_graph_row::STRIDE)
                            .and_then(|offset| begin.checked_add(offset))
                            .and_then(|address| {
                                address.checked_add(intel_network_graph_row::SUBNETWORK_SELECTOR)
                            })
                            .ok_or("intel graph row address overflow")?;
                    }
                    const ROW_END: usize = intel_network_graph_row::STATE_ID + 4
                        - intel_network_graph_row::SUBNETWORK_SELECTOR;
                    let row_field = |bytes: &[u8], offset: usize| {
                        let at = offset - intel_network_graph_row::SUBNETWORK_SELECTOR;
                        i64::from_le_bytes(bytes[at..at + 8].try_into().unwrap())
                    };
                    let mut selectors = [[0_u8; ROW_END]; BATCH];
                    let mut fields = selectors.iter_mut().enumerate();
                    let mut destinations = std::array::from_fn(|_| {
                        let (index, bytes) = fields.next().unwrap();
                        &mut bytes[..if index < count { ROW_END } else { 0 }]
                    });
                    if memory.copy_scattered(selector_addresses, &mut destinations) != BATCH {
                        return Err("intel graph selector unreadable");
                    }
                    let mut strength_addresses = [0; BATCH];
                    let mut quiet_addresses = [0; BATCH];
                    for (index, bytes) in selectors[..count].iter().enumerate() {
                        const STATE_AT: usize = intel_network_graph_row::STATE_ID
                            - intel_network_graph_row::SUBNETWORK_SELECTOR;
                        let row_state =
                            i32::from_le_bytes(bytes[STATE_AT..STATE_AT + 4].try_into().unwrap());
                        let at = index * intel_network_graph_vertex::STRIDE;
                        let vertex_state =
                            i32::from_le_bytes(vertex_bytes[at..at + 4].try_into().unwrap());
                        if row_state != vertex_state {
                            return Err("intel graph row state differs from its vertex");
                        }
                        let selector = i32::from_le_bytes(bytes[..4].try_into().unwrap());
                        if selector >= 0 {
                            strength_addresses[index] = subnetworks
                                .element(selector as u32, csub_intel_network::STRIDE)
                                .ok_or("intel subnetwork selector outside array")?;
                            if (selector as u32) < quiet.count {
                                quiet_addresses[index] = quiet
                                    .element(selector as u32, 1)
                                    .ok_or("intel quiet list address overflow")?;
                            }
                        }
                    }
                    const SUBNETWORK_END: usize = csub_intel_network::QUIET + 1;
                    let subnetwork_field = |bytes: &[u8], offset: usize| {
                        i64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
                    };
                    let mut strengths = [[0_u8; SUBNETWORK_END]; BATCH];
                    let mut fields = strengths.iter_mut().enumerate();
                    let mut destinations = std::array::from_fn(|_| {
                        let (index, bytes) = fields.next().unwrap();
                        &mut bytes[..if strength_addresses[index] != 0 {
                            SUBNETWORK_END
                        } else {
                            0
                        }]
                    });
                    if memory.copy_scattered(strength_addresses, &mut destinations) != BATCH {
                        return Err("intel subnetwork strength unreadable");
                    }
                    let mut quiet_bytes = [[0_u8; 1]; BATCH];
                    let mut fields = quiet_bytes.iter_mut().enumerate();
                    let mut destinations = std::array::from_fn(|_| {
                        let (index, bytes) = fields.next().unwrap();
                        &mut bytes[..usize::from(quiet_addresses[index] != 0)]
                    });
                    if memory.copy_scattered(quiet_addresses, &mut destinations) != BATCH {
                        return Err("intel quiet list unreadable");
                    }
                    let expected_vtable =
                        engine_sites::at(base, csub_intel_network::VTABLE_RVA)
                            .ok_or("intel module address overflow")? as u64;
                    for index in 0..count {
                        let row = &selectors[index];
                        let selector = i32::from_le_bytes(row[..4].try_into().unwrap());
                        let subnetwork = if selector < 0 {
                            None
                        } else {
                            let bytes = &strengths[index];
                            if u64::from_le_bytes(bytes[..8].try_into().unwrap()) != expected_vtable
                            {
                                return Err("intel network object vtable mismatch");
                            }
                            Some(Subnetwork {
                                strength_raw: subnetwork_field(bytes, csub_intel_network::STRENGTH),
                                gain_factor_raw: subnetwork_field(
                                    bytes,
                                    csub_intel_network::GAIN_FACTOR,
                                ),
                                strength_target_raw: subnetwork_field(
                                    bytes,
                                    csub_intel_network::STRENGTH_TARGET,
                                ),
                                target_from_operatives_raw: subnetwork_field(
                                    bytes,
                                    csub_intel_network::TARGET_FROM_OPERATIVES,
                                ),
                                target_from_counterintelligence_raw: subnetwork_field(
                                    bytes,
                                    csub_intel_network::TARGET_FROM_COUNTERINTELLIGENCE,
                                ),
                                quiet: bytes[csub_intel_network::QUIET],
                            })
                        };
                        let at = index * intel_network_graph_vertex::STRIDE;
                        output[len] = Row {
                            native_ordinal: u64::from_le_bytes(
                                vertex_bytes[at + 8..at + 16].try_into().unwrap(),
                            ) as u32,
                            owner_country: owner,
                            target_country: target,
                            state_id: i32::from_le_bytes(
                                vertex_bytes[at..at + 4].try_into().unwrap(),
                            ),
                            strength_raw: subnetwork.map(|sub| sub.strength_raw),
                            subnetwork_selector: selector,
                            local_strength_raw: row_field(
                                row,
                                intel_network_graph_row::STATE_STRENGTH,
                            ),
                            gain_raw: row_field(row, intel_network_graph_row::GAIN),
                            gain_from_operatives_raw: row_field(
                                row,
                                intel_network_graph_row::GAIN_FROM_OPERATIVES,
                            ),
                            gain_from_adjacency_raw: row_field(
                                row,
                                intel_network_graph_row::GAIN_FROM_ADJACENCY,
                            ),
                            local_quiet: if quiet_addresses[index] != 0 {
                                quiet_bytes[index][0]
                            } else {
                                0
                            },
                            gain_factor_raw: subnetwork.map(|sub| sub.gain_factor_raw),
                            strength_target_raw: subnetwork.map(|sub| sub.strength_target_raw),
                            target_from_operatives_raw: subnetwork
                                .map(|sub| sub.target_from_operatives_raw),
                            target_from_counterintelligence_raw: subnetwork
                                .map(|sub| sub.target_from_counterintelligence_raw),
                            subnetwork_quiet: subnetwork.map_or(0, |sub| sub.quiet),
                        };
                        len += 1;
                    }
                    vertex_index += count as u32;
                }
            }
        }
        Ok(if unread_rows == 0 {
            Outcome::Rows { len }
        } else {
            Outcome::Truncated { len, unread_rows }
        })
    })();
    result.unwrap_or_else(|reason| Outcome::Unavailable { reason })
}

fn field<T: Raw>(memory: &impl Memory, object: usize, offset: usize) -> Result<T, &'static str> {
    object
        .checked_add(offset)
        .and_then(|address| read(memory, address))
        .ok_or("intel network field unreadable or address overflow")
}

fn pointer(memory: &impl Memory, object: usize, offset: usize) -> Result<usize, &'static str> {
    usize::try_from(field::<u64>(memory, object, offset)?).map_err(|_| "intel pointer overflow")
}

fn array(
    memory: &impl Memory,
    object: usize,
    offset: usize,
    stride: usize,
) -> Result<Array, &'static str> {
    object
        .checked_add(offset)
        .and_then(|address| Array::read(memory, address, stride))
        .ok_or("intel array unreadable or invalid")
}

fn element_pointer(memory: &impl Memory, array: Array, index: u32) -> Result<usize, &'static str> {
    array
        .element(index, 8)
        .and_then(|address| read::<u64>(memory, address))
        .and_then(|pointer| usize::try_from(pointer).ok())
        .filter(|&pointer| pointer != 0)
        .ok_or("intel roster pointer unreadable, null or outside array")
}

fn vtable(
    memory: &impl Memory,
    base: usize,
    object: usize,
    key: Rva,
) -> Result<(), &'static str> {
    let expected = engine_sites::at(base, key).ok_or("intel module address overflow")?;
    if read::<u64>(memory, object) == Some(expected as u64) {
        Ok(())
    } else {
        Err("intel network object vtable mismatch")
    }
}
