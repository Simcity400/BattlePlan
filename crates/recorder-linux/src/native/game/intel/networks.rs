use super::super::equipment::entries;
use super::{
    Array, Block, CaptureHour, Country, Game, Result, Rva, Snapshot, TableId, TableRows,
    country_slot,
};
use super::{MANAGER, STRATEGIC_MANAGER, STRATEGIC_OPERATIVE};
use engine_intelligence::{
    ccountry_intel_network as network, clocal_intel_network as local,
    cstrategic_operative as strategic, cstrategic_operative_manager as manager,
    csub_intel_network as subnet, intel_network_graph as graph, intel_network_graph_row as row,
    intel_network_graph_vertex as vertex, network_auxiliary as auxiliary, propaganda_history::Ring,
    strategic_operatives as mission,
};
use replay_data::rows::{
    DiplomaticPressure, IntelNetworkAuxiliaryRow, IntelNetworkRow, IntelNetworkSummaryRow,
    PropagandaEffortRow, StrategicOperativeRow, TradeInfluence,
};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

const NETWORK: Rva = Rva(0x4430020);
const LOCAL: Rva = Rva(0x4478168);
const SUBNETWORK: Rva = Rva(0x448a758);
pub(super) const TRADE: usize = 0xd0;
const PRESSURE: usize = 0x100;
const WEEKLY_DRIFT: usize = 0x118;
const MISSION_ACTIVITY: usize = 0x158;
const OPERATION_ACTIVITY: usize = 0x190;

struct Strategic {
    owner: u32,
    slot: u32,
    pointer: usize,
}

#[derive(Default)]
struct StrategicRoster {
    countries: Vec<Strategic>,
    unlinked: Vec<usize>,
}

#[derive(Hash, Eq, PartialEq)]
struct Occurrence {
    network: usize,
    owner: u32,
    target: u32,
    key: (u8, u32, u64),
}

struct Efforts {
    object: usize,
    ring: Ring,
    first: u64,
}

#[derive(Default)]
pub(in crate::native::game) struct History {
    occurrences: HashMap<Occurrence, u64>,
    last_id: u64,
    efforts: HashMap<u32, Efforts>,
}

impl History {
    fn occurrence(
        &mut self,
        previous: Option<&Self>,
        network: &network::Summary,
        entry: &auxiliary::Entry,
    ) -> Result<u64> {
        let key = Occurrence {
            network: network.native_pointer,
            owner: network.owner_country,
            target: network.target_country,
            key: entry.key(),
        };
        let id = if let Some(id) = previous.and_then(|history| history.occurrences.get(&key)) {
            *id
        } else {
            self.last_id = self
                .last_id
                .checked_add(1)
                .ok_or("native intelligence network occurrence id overflow")?;
            self.last_id
        };
        if self.occurrences.insert(key, id).is_some() {
            return Err("duplicate native intelligence network occurrence");
        }
        Ok(id)
    }
}

impl Game {
    pub(super) fn networks(
        &self,
        state: usize,
        countries: &[Country],
        links: Array,
        capture: CaptureHour<'_>,
        snapshot: &mut Snapshot,
    ) {
        let CaptureHour { hour, full, .. } = capture;
        let previous = capture.previous.map(|history| &history.intel);
        let mut history = History {
            last_id: previous.map_or(0, |prior| prior.last_id),
            ..Default::default()
        };
        let objects = self.strategic_roster(state, countries, links);
        let roster = objects
            .as_ref()
            .map(|roster| roster.countries.as_slice())
            .map_err(|&reason| reason);
        snapshot.scheduled(TableId::StrategicOperatives, hour, full, || {
            self.strategic_rows(roster?, links)
        });
        let summaries = roster.and_then(|entries| self.network_roster(entries, links));
        snapshot.scheduled(TableId::PropagandaEfforts, hour, full, || {
            self.propaganda_rows(objects?, previous, &mut history)
        });
        let networks = summaries.as_deref().map_err(|&reason| reason);
        snapshot.group(
            [TableId::IntelContributions, TableId::IntelSources],
            networks.and_then(|rows| self.source_rows(state, countries, links, rows)),
        );
        let mut rows = Vec::new();
        let details = networks
            .and_then(|seeds| self.network_details(seeds, previous, &mut history, &mut rows));
        let status = details.as_ref().map(|_| ()).map_err(|&reason| reason);
        snapshot.record(TableId::IntelNetworkAuxiliaries, details);
        snapshot.scheduled(TableId::IntelNetworks, hour, full, || {
            status.map(|_| TableRows::IntelNetworks(rows))
        });
        snapshot.scheduled(TableId::IntelNetworkSummaries, hour, full, || {
            let summaries = networks?
                .iter()
                .map(|seed| IntelNetworkSummaryRow {
                    owner_country: seed.owner_country,
                    target_country: seed.target_country,
                    ordinal: seed.ordinal,
                    covered_core_states: seed.covered_core_states,
                    covered_controlled_states: seed.covered_controlled_states,
                    covered_worth: seed.covered_worth,
                    controlled_strength_sum: seed.controlled_strength_sum,
                    core_strength_sum: seed.core_strength_sum,
                    max_state_strength: seed.max_state_strength,
                })
                .collect();
            Ok(TableRows::IntelNetworkSummaries(summaries))
        });
        snapshot.research.intel = history;
    }

    fn propaganda_rows(
        &self,
        roster: StrategicRoster,
        previous: Option<&History>,
        current: &mut History,
    ) -> Result<TableRows> {
        let mut objects = roster.countries;
        for (slot, pointer) in roster.unlinked.into_iter().enumerate() {
            if pointer != 0 {
                objects.push(self.strategic_object(slot as u32, pointer)?);
            }
        }
        objects.sort_unstable_by_key(|object| object.slot);
        let mut seen = HashSet::new();
        let mut rows = Vec::new();
        for object in objects {
            if !seen.insert(object.pointer) {
                return Err("duplicate native propaganda object");
            }
            let history = Ring::read(self, object.pointer)?;
            let prior = previous
                .and_then(|old| old.efforts.get(&object.slot))
                .filter(|old| {
                    old.object == object.pointer
                        && old.ring.data == history.data
                        && old.ring.capacity == history.capacity
                });
            let first = if let Some(prior) = prior {
                let dropped =
                    (history.begin + history.capacity - prior.ring.begin) % history.capacity;
                prior
                    .first
                    .checked_add(u64::from(dropped))
                    .ok_or("native propaganda sequence overflow")?
            } else {
                0
            };
            for ordinal in 0..history.len() {
                let effort = history.effort(self, ordinal)?;
                rows.push(PropagandaEffortRow {
                    slot: object.slot,
                    country: object.owner,
                    sequence: first
                        .checked_add(u64::from(ordinal))
                        .ok_or("native propaganda sequence overflow")?,
                    stability: effort.stability,
                    war_support: effort.war_support,
                    derived_drift: 0,
                });
            }
            rows.push(PropagandaEffortRow {
                slot: object.slot,
                country: object.owner,
                sequence: u64::MAX,
                stability: self.field(object.pointer, WEEKLY_DRIFT)?,
                war_support: self.field(object.pointer, WEEKLY_DRIFT + 8)?,
                derived_drift: 0,
            });
            if history != Ring::read(self, object.pointer)? {
                return Err("native propaganda history changed during capture");
            }
            current.efforts.insert(
                object.slot,
                Efforts {
                    object: object.pointer,
                    ring: history,
                    first,
                },
            );
        }
        Ok(TableRows::PropagandaEfforts(rows))
    }

    fn strategic_roster(
        &self,
        state: usize,
        countries: &[Country],
        links: Array,
    ) -> Result<StrategicRoster> {
        let manager = self.pointer(state, STRATEGIC_MANAGER)?;
        if manager == 0 {
            return Ok(StrategicRoster::default());
        }
        self.check(
            manager,
            MANAGER,
            "native strategic operative manager mismatch",
        )?;
        let mut unlinked = self.slots(manager, manager::OPERATIVES_DATA)?;
        let mut linked = Vec::new();
        for country in countries {
            let slot = country.canonical_slot;
            let entry = unlinked
                .get_mut(slot as usize)
                .ok_or("native strategic operative slot out of range")?;
            let pointer = std::mem::take(entry);
            if pointer == 0 {
                continue;
            }
            let object = self.strategic_object(slot, pointer)?;
            if country_slot(self, links, object.owner)? != slot {
                return Err("native strategic operative owner mismatch");
            }
            linked.push(object);
        }
        Ok(StrategicRoster {
            countries: linked,
            unlinked,
        })
    }

    fn strategic_object(&self, slot: u32, pointer: usize) -> Result<Strategic> {
        self.check(
            pointer,
            STRATEGIC_OPERATIVE,
            "native strategic operative type mismatch",
        )?;
        Ok(Strategic {
            owner: self.field(pointer, strategic::OWNER)?,
            slot,
            pointer,
        })
    }

    fn strategic_rows(&self, objects: &[Strategic], links: Array) -> Result<TableRows> {
        let mut rows = Vec::new();
        for object in objects {
            let pointer = object.pointer;
            let mut trade_influence = Vec::new();
            self.intel_map::<{ mission::TRADE_STRIDE }>(pointer + TRADE, links, |owner, entry| {
                trade_influence.push(TradeInfluence {
                    owner,
                    value: entry.field(mission::TRADE_VALUE)?,
                });
                Ok(())
            })?;
            let mut diplomatic_pressure = Vec::new();
            self.intel_map::<{ mission::PRESSURE_STRIDE }>(
                pointer + PRESSURE,
                links,
                |owner, entry| {
                    diplomatic_pressure.push(DiplomaticPressure {
                        owner,
                        acceptance: entry.field(mission::PRESSURE_ACCEPTANCE)?,
                        tension: entry.field(mission::PRESSURE_TENSION)?,
                    });
                    Ok(())
                },
            )?;
            let mut rosters = [const { Vec::new() }; 5];
            for ((_, offset), roster) in mission::MISSION_ROSTERS.into_iter().zip(&mut rosters) {
                let list = self.array(pointer, offset, 8)?;
                *roster = entries::<8, _>(self, list, |item| {
                    let handle = item.field(0)?;
                    Ok(self.operative_reference(handle)?.map_or(0, |_| handle))
                })?;
                if list != self.array(pointer, offset, 8)? {
                    return Err("native strategic mission roster changed during capture");
                }
            }
            rows.push(StrategicOperativeRow {
                mission_rosters: Some(Arc::new(rosters)).into(),
                country: object.owner,
                slot: object.slot,
                mission_activity: self.field(pointer, MISSION_ACTIVITY)?,
                operation_activity: self.field(pointer, OPERATION_ACTIVITY)?,
                trade_influence,
                diplomatic_pressure,
            });
        }
        Ok(TableRows::StrategicOperatives(rows))
    }

    pub(super) fn intel_map<const N: usize>(
        &self,
        header: usize,
        links: Array,
        mut visit: impl FnMut(u32, Block<N>) -> Result<()>,
    ) -> Result<()> {
        let map = Block::<17>::read(self, header)?;
        let data = map.pointer(0)?;
        let count = map.field::<u32>(8)?;
        let mask = map.field::<u32>(12)?;
        let overflow = map.field::<u8>(16)?;
        if mask == 0 && overflow == 0 && count == 0 {
            return Ok(());
        }
        let buckets = mask
            .checked_add(1)
            .ok_or("native intelligence map mask overflow")?;
        if data == 0
            || !buckets.is_power_of_two()
            || !(2..=1 << 30).contains(&buckets)
            || u32::from(overflow) != buckets.trailing_zeros() + 2
            || count > buckets
        {
            return Err("native intelligence map geometry invalid");
        }
        let slots = buckets as usize + usize::from(overflow);
        if self.field::<u8>(data + slots * N, mission::ENTRY_PROBE)? != u8::MAX {
            return Err("native intelligence map sentinel missing");
        }
        let mut present = 0;
        for index in 0..slots {
            let entry = Block::<N>::read(self, data + index * N)?;
            let distance = entry.field::<u8>(mission::ENTRY_PROBE)?;
            if distance == 0 {
                continue;
            }
            let home = entry.field::<u32>(mission::ENTRY_HASH)? & mask;
            if distance > overflow || home as usize + usize::from(distance) - 1 != index {
                return Err("native intelligence map probe distance invalid");
            }
            let owner = entry.field(mission::ENTRY_COUNTRY)?;
            if owner != 0 {
                country_slot(self, links, owner)?;
            }
            visit(owner, entry)?;
            present += 1;
        }
        if count != present {
            return Err("native intelligence map count mismatch");
        }
        Ok(())
    }

    fn network_roster(&self, objects: &[Strategic], links: Array) -> Result<Vec<network::Summary>> {
        let mut summaries = Vec::new();
        for object in objects {
            let mut seen = HashSet::new();
            let networks = self.pointers(object.pointer, strategic::NETWORKS_DATA)?;
            for (ordinal, pointer) in networks.into_iter().enumerate() {
                self.check(
                    pointer,
                    NETWORK,
                    "native intelligence network type mismatch",
                )?;
                let target = self.field(pointer, network::TARGET)?;
                let slot = country_slot(self, links, target)?;
                if slot == object.slot || !seen.insert(slot) {
                    return Err("invalid native intelligence network target");
                }
                summaries.push(network::Summary {
                    native_pointer: pointer,
                    owner_country: object.owner,
                    target_country: target,
                    ordinal: ordinal as u32,
                    covered_core_states: self.field(pointer, network::COVERED_CORE_STATES)?,
                    covered_controlled_states: self
                        .field(pointer, network::COVERED_CORE_STATES + 4)?,
                    covered_worth: self.field(pointer, network::COVERED_CORE_STATES + 8)?,
                    controlled_strength_sum: self
                        .field(pointer, network::CONTROLLED_STRENGTH_SUM)?,
                    core_strength_sum: self.field(pointer, network::CONTROLLED_STRENGTH_SUM + 8)?,
                    max_state_strength: self.field(pointer, network::MAX_STATE_STRENGTH)?,
                });
            }
        }
        Ok(summaries)
    }

    fn network_details(
        &self,
        seeds: &[network::Summary],
        previous: Option<&History>,
        history: &mut History,
        rows: &mut Vec<IntelNetworkRow>,
    ) -> Result<TableRows> {
        let mut output = Vec::new();
        let mut entries = Vec::new();
        let mut states = Vec::new();
        for seed in seeds {
            states.clear();
            self.network_states(seed, rows, &mut states)?;
            states.sort_unstable_by_key(|state| state.selector);
            let layout = auxiliary::Layout {
                network_vtable: self.site(NETWORK)? as u64,
                local_vtable: self.site(LOCAL)? as u64,
                subnetwork_vtable: Some(self.site(SUBNETWORK)? as u64),
                state_id: super::visibility::STATE_ID,
                edges: auxiliary::EdgeList::EmbeddedHead,
            };
            auxiliary::acquire_with_layout(self, &layout, seed, &states, &mut entries)?;
            for entry in &entries {
                output.push(IntelNetworkAuxiliaryRow {
                    owner: seed.owner_country,
                    target: seed.target_country,
                    id: history.occurrence(previous, seed, entry)?,
                    kind: entry.kind,
                    subnetwork: entry.subnetwork,
                    ordinal: entry.ordinal,
                    country: entry.country,
                    count_a: entry.count_a,
                    count_b: entry.count_b,
                    count_c: entry.count_c,
                    first: entry.first,
                    second: entry.second,
                    third: entry.third,
                });
            }
        }
        Ok(TableRows::IntelNetworkAuxiliaries(output))
    }

    fn network_states(
        &self,
        seed: &network::Summary,
        rows: &mut Vec<IntelNetworkRow>,
        states: &mut Vec<auxiliary::State>,
    ) -> Result<()> {
        let pointer = seed.native_pointer;
        let local = pointer + network::LOCAL_NETWORK;
        self.check(
            local,
            LOCAL,
            "native local intelligence network type mismatch",
        )?;
        let graph = self.pointer(local, local::GRAPH)?;
        if graph == 0 {
            return Err("native intelligence network graph missing");
        }
        let (start, row_count) = auxiliary::EdgeList::EmbeddedHead.rows(self, graph)?;
        let subnets = self.array(pointer, network::SUBNETWORKS_DATA, subnet::STRIDE)?;
        let quiet = self.array(local, local::QUIET_DATA, 1)?;
        let vertices = self.array(graph, graph::VERTICES_DATA, vertex::STRIDE)?;
        let mut previous = 0;
        for ordinal in 0..vertices.count {
            let vertex = vertices
                .element(ordinal, vertex::STRIDE)
                .ok_or("native intelligence vertex out of range")?;
            let state_id = self.field(vertex, vertex::STATE_ID)?;
            let index = self.field::<u64>(vertex, 8)? as usize;
            if state_id <= previous || index >= row_count as usize {
                return Err("invalid or unordered native intelligence vertex");
            }
            previous = state_id;
            let row = Block::<{ row::STRIDE }>::read(self, start + index * row::STRIDE)?;
            if state_id != row.field::<i32>(row::STATE_ID)? {
                return Err("native intelligence graph row state mismatch");
            }
            let selector = row.field::<i32>(row::SUBNETWORK_SELECTOR)?;
            states.push(auxiliary::State {
                ordinal: index as u32,
                state: state_id,
                selector,
            });
            let sub = if let Ok(index) = u32::try_from(selector) {
                let address = subnets
                    .element(index, subnet::STRIDE)
                    .ok_or("native intelligence subnetwork selector out of range")?;
                self.check(
                    address,
                    SUBNETWORK,
                    "native intelligence subnetwork type mismatch",
                )?;
                Some(address)
            } else {
                None
            };
            let value = |offset| {
                sub.map(|address| self.field::<i64>(address, offset))
                    .transpose()
            };
            let local_quiet = quiet
                .element(selector as u32, 1)
                .map(|address| self.field(address, 0))
                .transpose()?
                .unwrap_or(0);
            rows.push(IntelNetworkRow {
                owner_country: seed.owner_country,
                target_country: seed.target_country,
                state_id,
                strength_raw: value(subnet::STRENGTH)?,
                subnetwork_selector: selector,
                local_strength_raw: row.field(row::STATE_STRENGTH)?,
                gain_raw: row.field(row::GAIN)?,
                gain_from_operatives_raw: row.field(row::GAIN_FROM_OPERATIVES)?,
                gain_from_adjacency_raw: row.field(row::GAIN_FROM_ADJACENCY)?,
                local_quiet,
                gain_factor_raw: value(subnet::GAIN_FACTOR)?,
                strength_target_raw: value(subnet::STRENGTH_TARGET)?,
                target_from_operatives_raw: value(subnet::TARGET_FROM_OPERATIVES)?,
                target_from_counterintelligence_raw: value(
                    subnet::TARGET_FROM_COUNTERINTELLIGENCE,
                )?,
                subnetwork_quiet: sub
                    .map(|address| self.field(address, subnet::QUIET))
                    .transpose()?
                    .unwrap_or(0),
            });
        }
        Ok(())
    }
}
