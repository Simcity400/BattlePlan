use super::{Block, Game, Result};
use engine_native::{ccountry, cfleet, cname_group_member as name, cship, ctask_force as task, cunit};
use engine_native_memory::{
    Memory,
    country_identity::Country,
    cpdx_array::{self, Array},
};
use engine_native_parts::cnaval_base_layout as base;
use engine_occupation::pdx_robin_hood_table;
use engine_sites::Rva;
use replay_data::rows::{FleetRow, NavalBaseRow, Recorded, ShipNamingOperands, ShipRow, TableRows, TaskForceRow};

pub(super) const FLEET: Rva = Rva(0x446f300);
pub(super) const SHIP: Rva = Rva(0x4486a40);
const NAME_MEMBER: Rva = Rva(0x446e3f8);
const NAME_SHIP: usize = 0x40;
const SHIP_NAME: usize = 0x7f8;
const FLEET_OWNER: usize = 0xa0;
const FLEET_LEADER: usize = 0xa8;
pub(super) const TASK_FORCES: usize = 0xb0;
const HOME_BASE: usize = 0xd0;
const FLEET_NAME: usize = 0xd8;
const MISSION_TASK_FORCE: usize = 0x368;
const SHIP_CATEGORY: usize = 0xd8;
const STRENGTH: usize = 0x6e8;
const ORGANISATION: usize = 0x6f0;
const EXPERIENCE: usize = 0x6f8;
pub(super) const SHIP_TASK_FORCE: usize = 0x718;
const ACQUIRED_MANPOWER: usize = 0x7e8;
const REQUIRED_MANPOWER: usize = 0x7ec;

const NAVY_MANAGER: Rva = Rva(0x44896b8);
const STRATEGIC_NAVY: Rva = Rva(0x44895a8);
const NAVAL_BASE: Rva = Rva(0x4489548);
const STRATEGIC_NAVY_MANAGER: usize = 0x688;
const BASES_BY_PROVINCE: usize = 0x20;
const HOLDER_MANAGER: usize = 0x60;
const HEALTHY_LEVEL: usize = 0x14;
const LEVEL: usize = 0x18;
const COUNTRY_LIST: usize = 0x40;
type NavalBase = Block<{ COUNTRY_LIST + 16 }>;

fn base_row(
    memory: &impl Memory,
    body: &NavalBase,
    province: u32,
    country: u32,
    tag: impl FnMut(u32) -> Option<Vec<u8>>,
) -> Result<NavalBaseRow> {
    if province == 0 || body.field::<u32>(base::PROVINCE_ID)? != province {
        return Err("native naval base differs from its province key");
    }
    let unreadable = body.field::<u32>(COUNTRY_LIST + cpdx_array::COUNT)? != 0 && body.pointer(COUNTRY_LIST)? == 0;
    let countries = if unreadable {
        Vec::new()
    } else {
        let list = Array::from_header(body.field(COUNTRY_LIST)?, 4).ok_or("invalid native naval base countries")?;
        super::cores::words(memory, list)?
    };
    let country_tags = countries.iter().copied().map(tag).collect();
    Ok(NavalBaseRow {
        province,
        country,
        level: body.field(LEVEL)?,
        healthy_level: body.field(HEALTHY_LEVEL)?,
        countries,
        countries_unreadable: unreadable,
        country_tags: Recorded::Value(country_tags),
    })
}

impl Game {
    pub(super) fn naval_bases(
        &self,
        state: usize,
        provinces: Array,
        tags: Array,
        reserved: &[u8],
    ) -> Result<TableRows> {
        let manager = self.pointer(state, STRATEGIC_NAVY_MANAGER)?;
        self.check(manager, NAVY_MANAGER, "native strategic navy manager mismatch")?;
        let registry = manager + BASES_BY_PROVINCE;
        let mut rows = Vec::new();
        pdx_robin_hood_table::visit(self, registry, |entry| {
            let body = NavalBase::read(self, entry.value)?;
            if body.pointer(0)? != self.site(NAVAL_BASE)? || entry.key >= provinces.count {
                return Err("native naval base type or province mismatch");
            }
            let holder = body.pointer(base::HOLDER)?;
            self.check(holder, STRATEGIC_NAVY, "native naval base holder type mismatch")?;
            if self.pointer(holder, HOLDER_MANAGER)? != manager {
                return Err("native naval base belongs to a different manager");
            }
            let country = self.field(holder, base::HOLDER_COUNTRY)?;
            rows.push(base_row(self, &body, entry.key, country, |raw| {
                if raw == 0 {
                    return Some(reserved.to_vec());
                }
                self.text(tags.element(raw, 32)?).ok()
            })?);
            Ok(())
        })?;
        rows.sort_unstable_by_key(|row| row.province);
        if rows.windows(2).any(|pair| pair[0].province == pair[1].province) {
            return Err("duplicate native naval base province");
        }
        Ok(TableRows::NavalBases(rows))
    }
}

#[test]
fn recorder_oracle_native_naval_bases_preserve_access_order_damage_and_unreadable_rosters() {
    use engine_native_memory::memory::SliceMemory;
    let memory = SliceMemory {
        base: 0x1000,
        bytes: &[4, 0, 0, 0, 0, 0, 0, 0, 4, 0, 0, 0],
    };
    let mut body = Block([0; size_of::<NavalBase>()]);
    body.0[0x10..0x14].copy_from_slice(&53_u32.to_le_bytes());
    body.0[0x14..0x18].copy_from_slice(&2_i32.to_le_bytes());
    body.0[0x18..0x1c].copy_from_slice(&5_i32.to_le_bytes());
    body.0[0x40..0x48].copy_from_slice(&0x1000_u64.to_le_bytes());
    body.0[0x48..0x4c].copy_from_slice(&3_u32.to_le_bytes());
    body.0[0x4c..0x50].copy_from_slice(&3_u32.to_le_bytes());
    let row = base_row(&memory, &body, 53, 24, |id| Some(vec![id as u8])).unwrap();
    assert_eq!((row.healthy_level, row.level, row.country), (2, 5, 24));
    assert_eq!(row.countries, [4, 0, 4]);
    assert_eq!(row.country_tags, Recorded::Value(Some(vec![vec![4], vec![0], vec![4]])));
    assert!(base_row(&memory, &body, 54, 24, |_| None).is_err());
    body.0[0x40..0x48].fill(0);
    let row = base_row(&memory, &body, 53, 24, |_| None).unwrap();
    assert!(row.countries_unreadable && row.countries.is_empty());
}

#[derive(Default)]
pub(super) struct Navy {
    fleets: Vec<FleetRow>,
    forces: Vec<TaskForceRow>,
    ships: Vec<ShipRow>,
}

impl Navy {
    fn ship_name(game: &Game, ship: usize) -> Result<(Option<Vec<u8>>, Option<ShipNamingOperands>)> {
        let member = game.pointer(ship, SHIP_NAME)?;
        let body = Block::<{ name::INPUT_SPAN }>::read(game, member)?;
        if body.pointer(0)? != game.site(NAME_MEMBER)? || body.pointer(NAME_SHIP)? != ship {
            return Err("native ship name member belongs to another ship");
        }
        let cached = body.text(game, member, name::CACHED_NAME).ok();
        let naming = || -> Result<ShipNamingOperands> {
            let equipment = match body.pointer(name::NAMING_EQUIPMENT)? {
                0 => None,
                variant => Some(game.variant(variant)?),
            };
            Ok(ShipNamingOperands {
                kind: body.field(name::TYPE)?,
                order: body.field(name::ORDER)?,
                ordered: body.field(name::FLAG_A)?,
                override_name: body.text(game, member, name::OVERRIDE_NAME)?,
                programmatic: body.field(name::FLAG_B)?,
                equipment,
            })
        };
        Ok((cached, naming().ok()))
    }

    pub(super) fn country(&mut self, game: &Game, country: Country, provinces: Array) -> Result<()> {
        let province = |object, offset| match game.pointer(object, offset)? {
            0 => Ok(0),
            pointer => game.province_id(pointer, provinces),
        };
        for fleet in game.pointers(country.pointer, ccountry::FLEETS)? {
            let id = game.reference(fleet, FLEET, cfleet::HANDLE_TYPE)?;
            if game.pointer(fleet, FLEET_OWNER)? != country.pointer {
                return Err("native fleet belongs to another country");
            }
            self.fleets.push(FleetRow {
                id,
                owner: country.id,
                home_base: province(fleet, HOME_BASE)?,
                name: Recorded::Value(Some(game.text(fleet + FLEET_NAME)?)),
                leader: Recorded::Value(Some(game.field(fleet, FLEET_LEADER)?)),
            });
            for force in game.pointers(fleet, TASK_FORCES)? {
                let (handle, class) = game.unit(force)?;
                if class != 1
                    || game.pointer(force, task::FLEET)? != fleet
                    || game.pointer(force, MISSION_TASK_FORCE)? != force
                {
                    return Err("native task force or fleet backlink mismatch");
                }
                self.forces.push(TaskForceRow {
                    id: handle,
                    fleet: id,
                    roster_owner: game.field(force, cunit::ROSTER_OWNER)?,
                    logical_owner: game.field(force, cunit::LOGICAL_OWNER)?,
                    expeditionary_owner: game.field(force, cunit::EXPEDITIONARY_OWNER)?,
                    province: province(force, cunit::LOCATION)?,
                    mission: game.field(force, task::MISSION)?,
                    route_count: game.field(force, cunit::ORDINARY_ROUTE_COUNT)?,
                    combat_references: game.field(force, cunit::COMBAT_REFERENCE_COUNT)?,
                });
                for ship in game.pointers(force, task::SHIPS)? {
                    let body = Block::<{ REQUIRED_MANPOWER + 4 }>(game.field(ship, 0)?);
                    let id: u64 = body.field(cship::HANDLE)?;
                    if body.pointer(0)? != game.site(SHIP)?
                        || id as u32 != cship::HANDLE_TYPE
                        || id >> 32 == 0
                        || body.pointer(SHIP_TASK_FORCE)? != force
                    {
                        return Err("native ship or task force backlink mismatch");
                    }
                    let (name, naming) = Self::ship_name(game, ship).unwrap_or_default();
                    self.ships.push(ShipRow {
                        id,
                        task_force: handle,
                        strength: body.field(STRENGTH)?,
                        organisation: body.field(ORGANISATION)?,
                        experience: body.field(EXPERIENCE)?,
                        category: body.field(SHIP_CATEGORY)?,
                        sunk_convoys: body.field(cship::SUNK_CONVOYS)?,
                        class_id: body.field(cship::CLASS_DATABASE_ID)?,
                        acquired_manpower: Recorded::Value(Some(body.field(ACQUIRED_MANPOWER)?)),
                        required_manpower: Recorded::Value(Some(body.field(REQUIRED_MANPOWER)?)),
                        name: Recorded::Value(name),
                        naming: Recorded::Value(naming),
                    });
                }
            }
        }
        Ok(())
    }

    pub(super) fn tables(mut self) -> [TableRows; 3] {
        self.fleets.sort_unstable_by_key(|row| row.id);
        self.forces.sort_unstable_by_key(|row| row.id);
        self.ships.sort_unstable_by_key(|row| row.id);
        [
            TableRows::Fleets(self.fleets),
            TableRows::TaskForces(self.forces),
            TableRows::Ships(self.ships),
        ]
    }
}
