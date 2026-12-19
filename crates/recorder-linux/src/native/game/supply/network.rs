use super::super::{
    PROVINCE,
    cores::words,
    equipment::{entries, visit_entries},
    read_blocks,
};
use super::{
    ALLOCATED_TRAINS, ALLOCATED_TRUCKS, Array, Block, Country, Game, HubMotorizationRow, Memory,
    NODES, REQUIRED_TRAINS, REQUIRED_TRUCKS_RAW, Result, Snapshot, Supply, TableId, TableRows,
    cgame_state, supply,
};
use engine_native::{cequipment_variant, cprovince, creference_registry};
use engine_native_land::{supply_node as node, supply_parent_map::Map, supply_route::LinuxRoutes};
use engine_sites::Rva;
use replay_data::rows::{
    ByteRun, Recorded, SliceReadRow, SparseBytes, SupplyNodeRow, TrainAllocation, TrainInventoryRow,
};
use std::collections::{HashMap, HashSet};

const PARENTS: usize = 0x18;
const RELATED_CONTROLLERS: usize = 0xc0;
const TRUCK_RATIO: usize = 0x128;
const CONTROLLER: usize = 0x1a8;
const VARIANT_DEFINITION: usize = 0x3f8;
const TRUCK_COST: Rva = Rva(0x45b4ce8);
const TRUCK_COST_TYPE: Rva = Rva(0x446b950);

struct Network<'a> {
    game: &'a Game,
    root: usize,
    controllers: Vec<Option<u32>>,
    systems: &'a [(Country, Supply)],
}

pub(super) fn capture(
    game: &Game,
    state: usize,
    systems: Result<&[(Country, Supply)]>,
    links: Array,
    hubs: Option<&[HubMotorizationRow]>,
    hour: i32,
    snapshot: &mut Snapshot,
) {
    let network = systems.and_then(|systems| {
        Ok(Network {
            game,
            root: game.supply_root(state)?,
            controllers: controllers(game, state)?,
            systems,
        })
    });
    let network = network.as_ref().map_err(|&reason| reason);
    let nodes = network.and_then(Network::nodes);
    let trains = network.and_then(|network| network.trains(links, hubs));
    for (table, result) in [
        (TableId::SupplyNodes, nodes),
        (TableId::TrainInventory, trains),
    ] {
        if result.is_ok()
            && let Ok(systems) = systems
        {
            snapshot
                .reads
                .extend(systems.iter().map(|(country, _)| SliceReadRow {
                    table: table.index() as u32,
                    owner: country.id,
                    sample_hour: hour,
                }));
        }
        snapshot.record(table, result);
    }
}

fn controllers(game: &Game, state: usize) -> Result<Vec<Option<u32>>> {
    let provinces = game.slots(state, cgame_state::PROVINCES)?;
    let mut controllers = vec![None; provinces.len()];
    let class = game.site(PROVINCE)?;
    read_blocks::<{ CONTROLLER + 4 }>(
        game.pid,
        provinces.get(1..).unwrap_or_default(),
        |index, _, body| {
            let id = index + 1;
            if body.pointer(0)? != class || body.field::<u32>(cprovince::ID)? != id as u32 {
                return Err("native supply province identity mismatch");
            }
            controllers[id] = Some(body.field(CONTROLLER)?);
            Ok(())
        },
    )?;
    Ok(controllers)
}

impl Network<'_> {
    fn nodes(&self) -> Result<TableRows> {
        let mut rows = Vec::new();
        let mut routes = LinuxRoutes::read(self.game, &self.game.image, self.root)?;
        let mut seen = HashSet::new();
        for (country, system) in self.systems {
            let companion = system.pointer(supply::COMPANION)?;
            let nodes = self.game.array(companion, NODES, node::STRIDE)?;
            if nodes.count == 0 {
                continue;
            }
            let parents = Map::parents(self.game, companion + PARENTS)?;
            let start = rows.len();
            seen.clear();
            visit_entries::<{ node::STRIDE }>(self.game, nodes, |ordinal, body| {
                let index = body.field(node::INDEX)?;
                if ordinal != index {
                    return Err("native supply node index mismatch");
                }
                let province = body.field(node::PROVINCE)?;
                seen.insert(province);
                rows.push(SupplyNodeRow {
                    country: country.id,
                    index,
                    province,
                    kind: body.field(node::KIND)?,
                    flag: body.field(node::FLAG)?,
                    available: body.field(node::AVAILABLE)?,
                    consumed: body.field(node::CONSUMED)?,
                    ..Default::default()
                });
                Ok(())
            })?;
            let mut next = start;
            while next < rows.len() {
                let row = &mut rows[next];
                next += 1;
                row.parent = parents.parent(self.game, row.province)?;
                if row.parent < 1 {
                    continue;
                }
                let parent = row.parent as u32;
                let edge = routes.edge(self.game, parent, row.province, &mut row.path)?;
                if row
                    .path
                    .iter()
                    .any(|&id| id == 0 || id as usize >= self.controllers.len())
                {
                    return Err("native supply route outside province roster");
                }
                row.route_from = edge.from;
                row.route_to = edge.to;
                row.break_after = edge.break_after;
                if seen.insert(parent) {
                    rows.push(SupplyNodeRow {
                        country: country.id,
                        index: SupplyNodeRow::VERTEX | parent,
                        province: parent,
                        ..Default::default()
                    });
                }
            }
            rows[start + nodes.count as usize..].sort_unstable_by_key(|row| row.province);
        }
        Ok(TableRows::SupplyNodes(rows))
    }

    fn trains(&self, links: Array, hubs: Option<&[HubMotorizationRow]>) -> Result<TableRows> {
        let mut rows = Vec::with_capacity(self.systems.len());
        let demand = hubs.and_then(|hubs| self.truck_demand(links, hubs).ok());
        for (country, system) in self.systems {
            let companion = system.pointer(supply::COMPANION)?;
            let nodes = self.game.array(companion, NODES, node::STRIDE)?;
            let controllers = self.game.array(companion, RELATED_CONTROLLERS, 1)?;
            let allocated = system.field::<i32>(ALLOCATED_TRUCKS)?;
            let required = self.game.field::<i64>(companion, REQUIRED_TRUCKS_RAW)?;
            let ratio = self.game.field::<i64>(companion, TRUCK_RATIO)?;
            let expected = if required == 0 {
                Some(100_000)
            } else {
                i64::from(allocated)
                    .checked_mul(10_000_000_000)
                    .and_then(|n| n.checked_div(required))
                    .map(|n| n.min(100_000))
            };
            let verified = demand.as_ref().and_then(|values| values.get(&country.id))
                == Some(&required)
                && expected == Some(ratio);
            rows.push(TrainInventoryRow {
                country: country.id,
                node_count: nodes.count,
                allocations: allocations(self.game, system)?,
                controller_access: access(self.game, controllers)?,
                allocated_trucks: Recorded::Value(Some(allocated)),
                required_trucks_raw: Recorded::Value(verified.then_some(required)),
                required_trains: Recorded::Value(Some(
                    self.game.field(companion, REQUIRED_TRAINS)?,
                )),
            });
        }
        Ok(TableRows::TrainInventory(rows))
    }

    fn truck_demand(&self, links: Array, hubs: &[HubMotorizationRow]) -> Result<HashMap<u32, i64>> {
        use supply::world;
        let cost = self.game.site(TRUCK_COST)?;
        self.game.check(
            cost + 8,
            TRUCK_COST_TYPE,
            "native truck cost define mismatch",
        )?;
        let cost = self.game.field::<i64>(cost, 0)?;
        if cost < 0 {
            return Err("native truck cost negative");
        }
        let foreign = self.game.array(
            self.root,
            world::FOREIGN_SOURCE_DATA,
            world::FOREIGN_SOURCE_STRIDE,
        )?;
        let links = words(self.game, links)?;
        let resolve = |id: u32| {
            links
                .get(id as usize)
                .copied()
                .ok_or("native supply country missing")
        };
        let mut levels = HashMap::new();
        for hub in hubs {
            levels.insert(
                (hub.owner, hub.province, hub.node_type, resolve(hub.actor)?),
                hub.level,
            );
        }
        let mut demand = HashMap::new();
        for (owner, system) in self.systems {
            let companion = system.pointer(supply::COMPANION)?;
            let nodes = self.game.array(companion, NODES, node::STRIDE)?;
            let mut relevant = Vec::new();
            visit_entries::<{ node::STRIDE }>(self.game, nodes, |_, body| {
                let kind = body.field::<u32>(node::KIND)?;
                if !matches!(kind, node::KIND_SUPPLY_HUB | node::KIND_NAVAL_BASE) {
                    return Ok(());
                }
                let id = body.field::<u32>(node::PROVINCE)?;
                let controller = self
                    .controllers
                    .get(id as usize)
                    .copied()
                    .flatten()
                    .ok_or("native supply hub province missing")?;
                if resolve(controller)? != owner.canonical_slot {
                    return Ok(());
                }
                let overrides = Array::from_header(body.field(node::MOTORIZATION_OVERRIDES)?, 8)
                    .ok_or("invalid native supply motorization overrides")?;
                let overrides = entries(self.game, overrides, |data: Block<8>| {
                    Ok((data.field::<u32>(0)?, data.field::<u8>(4)?))
                })?;
                relevant.push((id as i32, kind as i32, overrides));
                Ok(())
            })?;
            demand.insert(owner.canonical_slot, (owner.id, relevant));
        }
        let mut values = HashMap::new();
        for (country, _) in self.systems {
            let slot = country.canonical_slot;
            let source = foreign
                .element(slot, world::FOREIGN_SOURCE_STRIDE)
                .ok_or("native supply source missing")?;
            let related = self
                .game
                .array(source, world::FOREIGN_SOURCE_RELATED_COUNTRIES, 4)?;
            let mut total = 0_i64;
            for id in words(self.game, related)? {
                let (owner, nodes) = demand
                    .get(&resolve(id)?)
                    .ok_or("native supply source country missing")?;
                for (province, kind, overrides) in nodes {
                    let level = overrides
                        .iter()
                        .find(|(actor, _)| *actor == slot)
                        .map(|(_, level)| *level)
                        .or_else(|| levels.get(&(*owner, *province, *kind, slot)).copied())
                        .unwrap_or(0);
                    if level > 2 {
                        return Err("unsupported native motorization level");
                    }
                    let trucks = cost
                        .checked_mul(i64::from(level) * 50_000)
                        .ok_or("native truck cost overflow")?
                        / 100_000;
                    total = total
                        .checked_add(trucks)
                        .ok_or("native truck requirement overflow")?;
                }
            }
            values.insert(country.id, total);
        }
        Ok(values)
    }
}

fn allocations(game: &Game, system: &Supply) -> Result<Vec<TrainAllocation>> {
    use supply::train_entry as entry;
    let trains = Array::from_header(system.field(ALLOCATED_TRAINS)?, entry::STRIDE)
        .ok_or("invalid native train list")?;
    entries(game, trains, |data: Block<{ entry::STRIDE }>| {
        let variant = data.field::<u64>(entry::VARIANT)?;
        if variant != 0 {
            if variant as u32 != cequipment_variant::REFERENCE_TYPE {
                return Err("invalid native allocated train variant type");
            }
            let pointer = creference_registry::resolve_linux(game, &game.image, variant)?
                .ok_or("unresolved native allocated train variant")?;
            if game.variant(pointer)? != variant || game.pointer(pointer, VARIANT_DEFINITION)? == 0
            {
                return Err("native allocated train variant mismatch");
            }
        }
        Ok(TrainAllocation {
            variant,
            count: data.field(entry::COUNT)?,
        })
    })
}

fn access(game: &Game, controllers: Array) -> Result<SparseBytes> {
    let mut bytes = engine_allocation::filled(controllers.count as usize, 0_u8)
        .map_err(|_| "cannot allocate native controller access")?;
    if !bytes.is_empty() && !game.copy(controllers.data, &mut bytes) {
        return Err("native supply controller access unreadable");
    }
    let mut runs = Vec::new();
    let mut index = 0;
    for run in bytes.split(|&b| b == 0) {
        if !run.is_empty() {
            runs.push(ByteRun {
                start: index as u32,
                bytes: run.to_vec(),
            });
        }
        index += run.len() + 1;
    }
    Ok(SparseBytes {
        len: controllers.count,
        runs,
    })
}
