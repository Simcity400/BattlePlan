pub(super) mod combat;
mod commanders;
mod details;
mod history;
pub(super) mod management;
mod missions;
mod models;
mod movement;
mod results;
pub(in crate::native) mod sources;
mod supremacy;

use super::{Block, Game, Result, Snapshot, modifiers::Modifiers};
use engine_native::{
    ccountry, cfleet, cname_group_member as name, cship, ctask_force as task, cunit,
    modifier_accumulator,
};
use engine_native_memory::{
    Memory,
    country_identity::Country,
    cpdx_array::{self, Array},
    modifier_cache::Value,
};
use engine_native_naval::naval_management as management_inputs;
use engine_native_parts::cnaval_base_layout as base;
use engine_occupation::pdx_robin_hood_table;
use engine_sites::Rva;
use replay_data::rows::{
    FleetRow, NavalBaseRow, NavalRefitShipRow, NavalRepairBaseRow, NavalRepairFleetRow,
    NavalRepairQueueRow, Recorded, ShipNamingOperands, ShipRow, TableId, TableRows, TaskForceRow,
};

pub(super) const FLEET: Rva = Rva(0x446f300);
pub(super) const SHIP: Rva = Rva(0x4486a40);
const NAME_MEMBER: Rva = Rva(0x446e3f8);
const NAME_SHIP: usize = 0x40;
const SHIP_NAME: usize = 0x7f8;
pub(super) const FLEET_OWNER: usize = 0xa0;
const FLEET_LEADER: usize = 0xa8;
pub(super) const TASK_FORCES: usize = 0xb0;
const HOME_BASE: usize = 0xd0;
pub(super) const FLEET_NAME: usize = 0xd8;
pub(super) const TASK_FORCE_NAME: usize = 0x258;
const MISSION_TASK_FORCE: usize =
    task::NAVAL_MISSION + engine_native_parts::cnaval_mission::TASK_FORCE;
const SHIP_CATEGORY: usize = 0xd8;
const STRENGTH: usize = 0x6e8;
const ORGANISATION: usize = 0x6f0;
const EXPERIENCE: usize = 0x6f8;
pub(super) const SHIP_TASK_FORCE: usize = 0x718;
const ACQUIRED_MANPOWER: usize = 0x7e8;
const REQUIRED_MANPOWER: usize = 0x7ec;
const SHIP_REFIT_LINE: usize = 0x728;
const AUTOMATED_HOMEBASE: usize = 0xfc;
const INVALID_REFERENCE: Rva = Rva(0x454c704);

pub(super) const NAVY_MANAGER: Rva = Rva(0x44896b8);
pub(super) const STRATEGIC_NAVY: Rva = Rva(0x44895a8);
pub(super) const NAVAL_BASE: Rva = Rva(0x4489548);
pub(super) const STRATEGIC_NAVY_MANAGER: usize = 0x688;
pub(super) const BASES_BY_PROVINCE: usize = 0x20;
pub(super) const HOLDER_MANAGER: usize = 0x60;
const HEALTHY_LEVEL: usize = 0x14;
const LEVEL: usize = 0x18;
const COUNTRY_LIST: usize = 0x40;
type NavalBase = Block<{ COUNTRY_LIST + 16 }>;

fn add<const N: usize>(total: &mut [i64; N], values: [i64; N]) {
    for (term, value) in total.iter_mut().zip(values) {
        *term = term.wrapping_add(value);
    }
}

fn effective_terms<const N: usize>(
    game: &Game,
    definitions: Modifiers,
    address: usize,
    keys: &[u32; N],
) -> Result<[i64; N]> {
    let mut raw = [Value::default(); N];
    modifier_accumulator::lookup_many_at(game, address, keys, &mut raw)?;
    let mut values = [0; N];
    for (index, value) in raw.into_iter().enumerate() {
        if value.present {
            values[index] = definitions
                .registered_operands(game, keys[index])?
                .effective(value.raw);
        }
    }
    Ok(values)
}

fn scalar(game: &Game, definitions: Modifiers, address: usize, key: u32) -> Result<i64> {
    let [term] = effective_terms(game, definitions, address, &[key])?;
    Ok(term)
}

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
    let unreadable = body.field::<u32>(COUNTRY_LIST + cpdx_array::COUNT)? != 0
        && body.pointer(COUNTRY_LIST)? == 0;
    let countries = if unreadable {
        Vec::new()
    } else {
        let list = Array::from_header(body.field(COUNTRY_LIST)?, 4)
            .ok_or("invalid native naval base countries")?;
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
    pub(super) fn cached_ship_name(&self, ship: usize) -> Result<Option<Vec<u8>>> {
        Navy::ship_name(self, ship).map(|entry| entry.0)
    }

    pub(super) fn naval_bases(
        &self,
        state: usize,
        provinces: Array,
        tags: Array,
        reserved: &[u8],
    ) -> Result<[TableRows; 3]> {
        let manager = self.pointer(state, STRATEGIC_NAVY_MANAGER)?;
        self.check(
            manager,
            NAVY_MANAGER,
            "native strategic navy manager mismatch",
        )?;
        let registry = manager + BASES_BY_PROVINCE;
        let mut rows = Vec::new();
        let mut repairs = Vec::new();
        let mut queue = Vec::new();
        let mut ships = Vec::new();
        pdx_robin_hood_table::visit(self, registry, |entry| {
            let body = NavalBase::read(self, entry.value)?;
            if body.pointer(0)? != self.site(NAVAL_BASE)? || entry.key >= provinces.count {
                return Err("native naval base type or province mismatch");
            }
            let holder = body.pointer(base::HOLDER)?;
            self.check(
                holder,
                STRATEGIC_NAVY,
                "native naval base holder type mismatch",
            )?;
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
            let settings =
                management_inputs::base_settings_authenticated(self, entry.value, &mut ships)?;
            repairs.push(NavalRepairBaseRow {
                province: entry.key,
                priority: settings.priority,
                allocated_dockyards: settings.dockyards,
            });
            queue.extend(
                ships
                    .iter()
                    .enumerate()
                    .map(|(ordinal, &ship)| NavalRepairQueueRow {
                        province: entry.key,
                        ordinal: ordinal as u32,
                        ship,
                    }),
            );
            Ok(())
        })?;
        rows.sort_unstable_by_key(|row| row.province);
        if rows
            .windows(2)
            .any(|pair| pair[0].province == pair[1].province)
        {
            return Err("duplicate native naval base province");
        }
        repairs.sort_unstable_by_key(|row| row.province);
        queue.sort_unstable_by_key(|row| (row.province, row.ordinal));
        Ok([
            TableRows::NavalBases(rows),
            TableRows::NavalRepairBases(repairs),
            TableRows::NavalRepairQueue(queue),
        ])
    }
}

#[derive(Default)]
pub(super) struct Navy {
    fleets: Vec<FleetRow>,
    forces: Vec<TaskForceRow>,
    ships: Vec<ShipRow>,
    models: models::Models,
    tasks: Vec<(u64, usize)>,
    fleet_rosters: Vec<movement::FleetRoster>,
    repair_fleets: Vec<NavalRepairFleetRow>,
    refits: Vec<NavalRefitShipRow>,
    extra: Snapshot,
    independent: Snapshot,
}

impl Navy {
    fn ship_name(
        game: &Game,
        ship: usize,
    ) -> Result<(Option<Vec<u8>>, Option<ShipNamingOperands>)> {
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

    pub(super) fn country(
        &mut self,
        game: &Game,
        country: Country,
        provinces: Array,
    ) -> Result<()> {
        let province = |object, offset| match game.pointer(object, offset)? {
            0 => Ok(0),
            pointer => game.province_id(pointer, provinces),
        };
        let fleets = game.pointers(country.pointer, ccountry::FLEETS)?;
        if fleets.is_empty() {
            return Ok(());
        }
        let invalid = game.field::<u64>(game.site(INVALID_REFERENCE)?, 0)?;
        for fleet in fleets {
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
            self.repair_fleets.push(NavalRepairFleetRow {
                fleet: id,
                automated_homebase: game.field(fleet, AUTOMATED_HOMEBASE)?,
            });
            let first_task = self.forces.len();
            for force in game.pointers(fleet, TASK_FORCES)? {
                let (handle, class) = game.unit(force)?;
                if class != 1
                    || game.pointer(force, task::FLEET)? != fleet
                    || game.pointer(force, MISSION_TASK_FORCE)? != force
                {
                    return Err("native task force or fleet backlink mismatch");
                }
                self.tasks.push((handle, force));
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
                let ships = game.pointers(force, task::SHIPS)?;
                super::read_blocks(game.pid, &ships, |ordinal, ship, body: models::Ship| {
                    let id: u64 = body.field(cship::HANDLE)?;
                    if body.pointer(0)? != game.site(SHIP)?
                        || id as u32 != cship::HANDLE_TYPE
                        || id >> 32 == 0
                        || body.pointer(SHIP_TASK_FORCE)? != force
                    {
                        return Err("native ship or task force backlink mismatch");
                    }
                    let (name, naming) = Self::ship_name(game, ship).unwrap_or_default();
                    self.models.add(game, id, ship, &body, ordinal as u32);
                    let line = body.field::<u64>(SHIP_REFIT_LINE)?;
                    if line != 0 && line != invalid {
                        self.refits.push(NavalRefitShipRow { ship: id, line });
                    }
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
                    Ok(())
                })?;
            }
            self.fleet_rosters.push(movement::FleetRoster {
                id,
                pointer: fleet,
                entries: first_task..self.forces.len(),
            });
        }
        Ok(())
    }

    pub(super) fn history(
        &mut self,
        game: &Game,
        state: usize,
        roster: &[Country],
        provinces: Array,
        hour: i32,
        full: bool,
    ) {
        self.tasks.sort_unstable_by_key(|&(handle, _)| handle);
        self.movement(game, state, provinces);
        self.independent.group(
            [TableId::NavalCombatTransfers, TableId::NavalTransferUnits],
            game.naval_transfers(state),
        );
        game.naval_management(&self.tasks, provinces, &self.refits, &mut self.extra);
        let navies = game.navy_roster(state, roster);
        let navies = navies.as_deref().map_err(|&reason| reason);
        game.strategic_navies(state, navies, hour, full, &mut self.independent);
        let ledgers = navies.and_then(|rows| game.mission_ledgers(rows, &self.tasks));
        let inputs = ledgers
            .as_deref()
            .map_err(|&reason| reason)
            .and_then(|ledgers| self.missions(game, state, navies?, ledgers));
        self.extra.group(missions::TABLES, inputs);
        self.extra.record(
            TableId::NavalMissionLedgers,
            ledgers.map(TableRows::NavalMissionLedgers),
        );
        game.naval_history(state, hour, full, &mut self.independent);
        game.naval_results(state, &mut self.independent);
    }

    pub(super) fn publish(mut self, outcome: Result<()>, snapshot: &mut Snapshot) {
        snapshot.extend(self.independent);
        if let Err(reason) = outcome {
            let tables = [
                TableId::Fleets,
                TableId::TaskForces,
                TableId::Ships,
                TableId::ShipModels,
                TableId::NavalRepairFleets,
                TableId::NavalRefitShips,
                TableId::NavalRefitProgress,
                TableId::NavalRepairTaskForces,
                TableId::NavalRepairChildren,
                TableId::NavalTaskForceComposition,
                TableId::TaskForceMissions,
                TableId::FleetCounterInputs,
                TableId::TaskForceCounterInputs,
                TableId::TaskForceMapMotion,
                TableId::NavalMissionLedgers,
            ];
            snapshot.unavailable.extend(
                tables
                    .into_iter()
                    .chain(missions::TABLES)
                    .map(|table| (table, reason)),
            );
            return;
        }
        snapshot.extend(self.extra);
        snapshot.record(TableId::ShipModels, self.models.finish());
        self.fleets.sort_unstable_by_key(|row| row.id);
        self.forces.sort_unstable_by_key(|row| row.id);
        self.ships.sort_unstable_by_key(|row| row.id);
        self.repair_fleets.sort_unstable_by_key(|row| row.fleet);
        self.refits.sort_unstable_by_key(|row| row.ship);
        snapshot.tables.extend([
            TableRows::Fleets(self.fleets),
            TableRows::TaskForces(self.forces),
            TableRows::Ships(self.ships),
            TableRows::NavalRepairFleets(self.repair_fleets),
            TableRows::NavalRefitShips(self.refits),
        ]);
    }
}
