use super::{Array, Block, Country, Game, Result, Snapshot};
use engine_native::{ccountry_supply_system as supply, cgame_state};
use engine_native_memory::{Memory, read};
use engine_native_parts::{hub_motorization_entry as setting, supply_node_record as node};
use engine_sites::Rva;
use replay_data::rows::{FloatingHarborDeploymentRow, HubMotorizationRow, TableId, TableRows};

const SYSTEM: Rva = Rva(0x43ba3c8);
const SYSTEM_SECONDARY: Rva = Rva(0x43ba410);
const COUNTRY: Rva = Rva(0x43b97e8);
const COUNTRY_SECONDARY: Rva = Rva(0x43b9860);
const SUPPLY_SYSTEM: usize = 0x3d0;
const SYSTEMS: usize = 0x100;
const COMPANIONS: usize = 0x118;
const COMPANION_STRIDE: usize = 0x310;
const HUBS: usize = 0x178;
const DEPLOYMENTS: usize = 0x1a0;
type Supply = Block<{ DEPLOYMENTS + 16 }>;

impl Game {
    fn supply_systems(&self, state: usize, countries: &[Country]) -> Result<Vec<(Country, Supply)>> {
        let root = self.pointer(state, SUPPLY_SYSTEM)?;
        self.check(root, SYSTEM, "native supply system type mismatch")?;
        self.check(
            root + supply::world::SECONDARY_BASE,
            SYSTEM_SECONDARY,
            "native supply system secondary type mismatch",
        )?;
        let slots = self.array(state, cgame_state::COUNTRIES, 8)?;
        let systems = self.array(root, SYSTEMS, 8)?;
        let companions = self.array(root, COMPANIONS, COMPANION_STRIDE)?;
        if systems.count != slots.count || companions.count != slots.count {
            return Err("native supply system rosters disagree with countries");
        }
        let mut rows = Vec::with_capacity(countries.len());
        for &country in countries {
            let slot = country.canonical_slot;
            let address = systems.element(slot, 8).ok_or("native supply country slot missing")?;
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
        let systems = self.supply_systems(state, countries);
        snapshot.scheduled(TableId::HubMotorization, hour, full, || {
            hubs(self, systems.as_deref().map_err(|&reason| reason)?, links)
        });
        snapshot.record(
            TableId::FloatingHarborDeployments,
            systems.and_then(|rows| harbors(self, &rows)),
        );
    }
}

fn harbors(memory: &impl Memory, systems: &[(Country, Supply)]) -> Result<TableRows> {
    let mut rows = Vec::new();
    for (country, body) in systems {
        let deployments = Array::from_header(body.field(DEPLOYMENTS)?, supply::FLOATING_HARBOR_DEPLOYMENT_STRIDE)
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

fn hubs(memory: &impl Memory, systems: &[(Country, Supply)], links: Array) -> Result<TableRows> {
    let mut rows = Vec::new();
    for (country, body) in systems {
        let nodes = Array::from_header(body.field(HUBS)?, node::STRIDE).ok_or("invalid native hub settings list")?;
        for node_index in 0..nodes.count {
            let pointer = nodes
                .element(node_index, node::STRIDE)
                .ok_or("native hub outside settings list")?;
            let hub = Block::<{ node::STRIDE }>(read(memory, pointer).ok_or("native hub settings unreadable")?);
            let entries = Array::from_header(hub.field(node::MOTORIZATION_DATA)?, setting::STRIDE)
                .ok_or("invalid native motorization list")?;
            for map_entry_index in 0..entries.count {
                let entry = entries
                    .element(map_entry_index, setting::STRIDE)
                    .ok_or("native motorization setting outside hub list")?;
                let data =
                    Block::<{ setting::STRIDE }>(read(memory, entry).ok_or("unreadable native hub motorization")?);
                let actor = data.field(0)?;
                let link = links.element(actor, 4).and_then(|at| read::<u32>(memory, at));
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
    let key = |row: &HubMotorizationRow| (row.owner, row.province as u32, row.node_type as u32, row.actor);
    rows.sort_unstable_by_key(key);
    if rows.windows(2).any(|pair| key(&pair[0]) == key(&pair[1])) {
        return Err("duplicate native motorization setting");
    }
    Ok(TableRows::HubMotorization(rows))
}

#[test]
fn recorder_oracle_native_supply_preserves_slot_identity_and_refuses_unknown_actors() {
    use engine_native_memory::memory::SliceMemory;
    let country = Country {
        id: 4,
        canonical_slot: 2,
        pointer: 0x800,
    };
    let mut data = [0; 0x200];
    let mut body = Block([0; size_of::<Supply>()]);
    let header = |bytes: &mut [u8], pointer: u64| {
        bytes[..8].copy_from_slice(&pointer.to_le_bytes());
        bytes[8..12].copy_from_slice(&1_u32.to_le_bytes());
        bytes[12..16].copy_from_slice(&1_u32.to_le_bytes());
    };
    header(&mut body.0[0x178..], 0x1000);
    header(&mut body.0[0x1a0..], 0x1100);
    data[0..4].copy_from_slice(&957_u32.to_le_bytes());
    data[4] = 3;
    header(&mut data[0x10..], 0x1040);
    data[0x40] = 1;
    data[0x44] = 2;
    data[0x84] = 2;
    data[0x148..0x14c].copy_from_slice(&4677_i32.to_le_bytes());
    data[0x160] = 5;
    let memory = SliceMemory {
        base: 0x1000,
        bytes: &data,
    };
    let rows = [(country, body)];
    let links = Array { data: 0x1080, count: 5 };
    let TableRows::HubMotorization(hubs_read) = hubs(&memory, &rows, links).unwrap() else {
        unreachable!()
    };
    assert_eq!(
        hubs_read,
        [HubMotorizationRow {
            owner: 4,
            actor: 1,
            province: 957,
            node_type: 3,
            level: 2,
            ..Default::default()
        }]
    );
    let TableRows::FloatingHarborDeployments(deployments) = harbors(&memory, &rows).unwrap() else {
        unreachable!()
    };
    assert_eq!(
        deployments,
        [FloatingHarborDeploymentRow {
            country: 2,
            ordinal: 0,
            province: 4677,
            status: 5
        }]
    );
    assert!(hubs(&memory, &rows, Array { count: 1, ..links }).is_err());
}
