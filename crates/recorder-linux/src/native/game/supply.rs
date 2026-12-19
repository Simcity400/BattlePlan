pub(super) mod logistics;
mod network;
pub(super) mod occupation;
pub(super) mod rail;

use super::{Array, Block, Country, Game, Result, Snapshot, complete};
use engine_map_air::foreign_homebase_node as homebase;
use engine_native::{ccountry_supply_system as supply, cgame_state};
use engine_native_memory::{Memory, read, walk::Buffer};
use engine_native_parts::{hub_motorization_entry as setting, supply_node_record as node};
use engine_railways::{disrupted_supply_bucket, sprovince_supply_data};
use engine_sites::Rva;
use replay_data::rows::{
    DisruptedSupplyRow, FloatingHarborDeploymentRow, ForeignHomebaseRow, HubMotorizationRow,
    ProvinceSupplyRow, TableId, TableRows,
};

const SYSTEM: Rva = Rva(0x43ba3c8);
const SYSTEM_SECONDARY: Rva = Rva(0x43ba410);
const COUNTRY: Rva = Rva(0x43b97e8);
const COUNTRY_SECONDARY: Rva = Rva(0x43b9860);
const SUPPLY_SYSTEM: usize = 0x3d0;
const SYSTEMS: usize = 0x100;
const COMPANIONS: usize = 0x118;
const COMPANION_STRIDE: usize = 0x310;
const DISRUPTED_BUCKETS: usize = 0x88;
const ALLOCATED_TRAINS: usize = 0x110;
const ALLOCATED_TRUCKS: usize = 0x128;
const REQUIRED_TRUCKS: usize = 0xb8;
const NODES: usize = 0xa8;
const REQUIRED_TRUCKS_RAW: usize = 0x120;
const REQUIRED_TRAINS: usize = 0x130;
const ROUTES_SUBTYPE_ZERO: usize = 0x2b0;
const HUBS: usize = 0x178;
const DEPLOYMENTS: usize = 0x1a0;
const FOREIGN_HOMEBASES: usize = 0x1d0;
type Supply = Block<{ FOREIGN_HOMEBASES + 16 }>;

impl Game {
    pub(super) fn supply_root(&self, state: usize) -> Result<usize> {
        let root = self.pointer(state, SUPPLY_SYSTEM)?;
        self.check(root, SYSTEM, "native supply system type mismatch")?;
        self.check(
            root + supply::world::SECONDARY_BASE,
            SYSTEM_SECONDARY,
            "native supply system secondary type mismatch",
        )?;
        Ok(root)
    }

    pub(super) fn supply_systems(
        &self,
        state: usize,
        root: usize,
        countries: &[Country],
    ) -> Result<Vec<(Country, Supply)>> {
        let slots = self.array(state, cgame_state::COUNTRIES, 8)?;
        let systems = self.array(root, SYSTEMS, 8)?;
        let companions = self.array(root, COMPANIONS, COMPANION_STRIDE)?;
        if systems.count != slots.count || companions.count != slots.count {
            return Err("native supply system rosters disagree with countries");
        }
        let mut rows = Vec::with_capacity(countries.len());
        for &country in countries {
            let slot = country.canonical_slot;
            let address = systems
                .element(slot, 8)
                .ok_or("native supply country slot missing")?;
            let companion = companions
                .element(slot, COMPANION_STRIDE)
                .ok_or("native supply companion missing")?;
            let body = Supply::read(self, self.pointer(address, 0)?)?;
            if body.pointer(0)? != self.site(COUNTRY)?
                || body.pointer(supply::SECONDARY_BASE)? != self.site(COUNTRY_SECONDARY)?
                || body.pointer(supply::SUPPLY_SYSTEM)? != root
                || body.pointer(supply::COUNTRY)? != country.pointer
                || body.pointer(supply::COMPANION)? != companion
            {
                return Err("native supply system type or ownership mismatch");
            }
            rows.push((country, body));
        }
        Ok(rows)
    }

    pub(super) fn supply(
        &self,
        state: usize,
        countries: &[Country],
        links: Array,
        hour: i32,
        full: bool,
        snapshot: &mut Snapshot,
    ) {
        self.construction(state, countries, hour, full, snapshot);
        occupation::capture(self, state, countries, links, hour, full, snapshot);
        let root = self.supply_root(state);
        snapshot.record(
            TableId::ProvinceSupply,
            root.and_then(|root| provinces(self, root, state)),
        );
        let systems = root.and_then(|root| self.supply_systems(state, root, countries));
        let systems = systems.as_deref().map_err(|&reason| reason);
        logistics::capture(
            self,
            state,
            (countries, systems),
            links,
            hour,
            full,
            snapshot,
        );
        let hubs = systems.and_then(|systems| hubs(self, systems, links));
        network::capture(
            self,
            state,
            systems,
            links,
            hubs.as_deref().ok(),
            hour,
            snapshot,
        );
        snapshot.scheduled(TableId::HubMotorization, hour, full, || {
            hubs.map(TableRows::HubMotorization)
        });
        snapshot.scheduled(TableId::DisruptedSupply, hour, full, || {
            disrupted(self, systems?)
        });
        snapshot.scheduled(TableId::ForeignHomebases, hour, full, || {
            foreign_homebases(self, systems?)
        });
        snapshot.record(
            TableId::FloatingHarborDeployments,
            systems.and_then(|rows| harbors(self, rows)),
        );
    }
}

fn provinces(game: &Game, root: usize, state: usize) -> Result<TableRows> {
    let mut rows = Vec::new();
    let outcome =
        sprovince_supply_data::walk_provinces(game, root, state, Buffer::Growing(&mut rows));
    Ok(TableRows::ProvinceSupply(
        complete(outcome, rows)?
            .into_iter()
            .map(|row| ProvinceSupplyRow {
                province: row.province,
                controller_index: row.controller_index,
                capital_country_index: row.capital_country_index,
                supply_node_level: row.supply_node_level,
                naval_base_level: row.naval_base_level,
                flags: row.flags,
            })
            .collect(),
    ))
}

fn disrupted(game: &Game, systems: &[(Country, Supply)]) -> Result<TableRows> {
    let mut rows = Vec::new();
    for (country, body) in systems {
        let mut entries = Vec::new();
        let outcome = disrupted_supply_bucket::read_buckets(
            game,
            body.field(DISRUPTED_BUCKETS)?,
            country.id,
            Buffer::Growing(&mut entries),
        );
        rows.extend(
            complete(outcome, entries)?
                .into_iter()
                .map(|row| DisruptedSupplyRow {
                    country: row.country,
                    province: row.province,
                    node_type: row.node_type,
                    value: row.value,
                }),
        );
    }
    rows.sort_unstable_by_key(|row| (row.country, row.province, row.node_type));
    Ok(TableRows::DisruptedSupply(rows))
}

fn foreign_homebases(game: &Game, systems: &[(Country, Supply)]) -> Result<TableRows> {
    let mut rows = Vec::new();
    for (country, body) in systems {
        let bases = Array::from_header(body.field(FOREIGN_HOMEBASES)?, homebase::STRIDE)
            .ok_or("invalid native foreign homebase list")?;
        for ordinal in 0..bases.count {
            let address = bases
                .element(ordinal, homebase::STRIDE)
                .ok_or("native foreign homebase outside list")?;
            let data = Block::<{ homebase::STRIDE }>::read(game, address)?;
            let province = data.field::<u32>(homebase::PROVINCE)?;
            let base = data.field::<u8>(homebase::BASE)?;
            if province == 0 || province != data.field::<u32>(homebase::PROVINCE_COPY)? || base > 1
            {
                return Err("native foreign homebase identity or flag mismatch");
            }
            rows.push(ForeignHomebaseRow {
                country: country.id,
                ordinal,
                province,
                supply: data.field(homebase::SUPPLY)?,
                start: data.field(homebase::START)?,
                penalty: data.field(homebase::PENALTY)?,
                added_penalty: data.field(homebase::ADDED_PENALTY)?,
                duration: data.field(homebase::DURATION)?,
                hours: data.field(homebase::HOURS)?,
                decay: data.field(homebase::DECAY)?,
                base,
                source: data.text(game, address, homebase::SOURCE)?,
            });
        }
    }
    Ok(TableRows::ForeignHomebases(rows))
}

fn harbors(memory: &impl Memory, systems: &[(Country, Supply)]) -> Result<TableRows> {
    let mut rows = Vec::new();
    for (country, body) in systems {
        let deployments = Array::from_header(
            body.field(DEPLOYMENTS)?,
            supply::FLOATING_HARBOR_DEPLOYMENT_STRIDE,
        )
        .ok_or("invalid native floating harbor list")?;
        for ordinal in 0..deployments.count {
            let pointer = deployments
                .element(ordinal, supply::FLOATING_HARBOR_DEPLOYMENT_STRIDE)
                .ok_or("native floating harbor outside deployment list")?;
            let deployment = Block::<{ supply::FLOATING_HARBOR_DEPLOYMENT_STRIDE }>(
                read(memory, pointer).ok_or("unreadable native floating harbor deployment")?,
            );
            rows.push(FloatingHarborDeploymentRow {
                country: country.canonical_slot,
                ordinal,
                province: deployment.field(supply::FLOATING_HARBOR_PROVINCE)?,
                status: deployment.field(supply::FLOATING_HARBOR_STATUS)?,
            });
        }
    }
    rows.sort_unstable_by_key(|row| (row.country, row.ordinal));
    Ok(TableRows::FloatingHarborDeployments(rows))
}

fn hubs(
    memory: &impl Memory,
    systems: &[(Country, Supply)],
    links: Array,
) -> Result<Vec<HubMotorizationRow>> {
    let mut rows = Vec::new();
    for (country, body) in systems {
        let nodes = Array::from_header(body.field(HUBS)?, node::STRIDE)
            .ok_or("invalid native hub settings list")?;
        for node_index in 0..nodes.count {
            let pointer = nodes
                .element(node_index, node::STRIDE)
                .ok_or("native hub outside settings list")?;
            let hub = Block::<{ node::STRIDE }>(
                read(memory, pointer).ok_or("native hub settings unreadable")?,
            );
            let entries = Array::from_header(hub.field(node::MOTORIZATION_DATA)?, setting::STRIDE)
                .ok_or("invalid native motorization list")?;
            for map_entry_index in 0..entries.count {
                let entry = entries
                    .element(map_entry_index, setting::STRIDE)
                    .ok_or("native motorization setting outside hub list")?;
                let data = Block::<{ setting::STRIDE }>(
                    read(memory, entry).ok_or("unreadable native hub motorization")?,
                );
                let actor = data.field(0)?;
                let link = links
                    .element(actor, 4)
                    .and_then(|at| read::<u32>(memory, at));
                if link.is_none_or(|slot| slot == 0 || slot >= links.count) {
                    return Err("native motorization actor outside country roster");
                }
                rows.push(HubMotorizationRow {
                    owner: country.id,
                    actor,
                    node_index,
                    map_entry_index,
                    province: hub.field(node::PROVINCE)?,
                    node_type: hub.field(node::PROVINCE + 4)?,
                    level: data.field(setting::LEVEL)?,
                });
            }
        }
    }
    let key = |row: &HubMotorizationRow| {
        (
            row.owner,
            row.province as u32,
            row.node_type as u32,
            row.actor,
        )
    };
    rows.sort_unstable_by_key(key);
    if rows.windows(2).any(|pair| key(&pair[0]) == key(&pair[1])) {
        return Err("duplicate native motorization setting");
    }
    Ok(rows)
}
