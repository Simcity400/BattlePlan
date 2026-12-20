pub(super) mod combat;
mod history;
mod movement;
mod orders;
mod railway;
mod speed;
mod status;
mod templates;

use super::{Block, Game, Result, Snapshot};
pub(super) use combat::NAVAL;
pub(in crate::native) use combat::results::{LandResults, Output};
use engine_deployment::manpower_value_entry;
use engine_native::{
    carmy, ccountry, cequipment_variant::pool::DivisionSource, cgame_state,
    creferenced_division_template as template, ctheatre, cunit,
};
use engine_native_memory::{country_identity::Country, cpdx_array::Array};
use engine_native_parts::unit_history_layout;
use engine_sites::Rva;
pub(super) use movement::subunit_stat;
use replay_data::rows::{
    ArmyIconInputRow, DivisionCensusRow, DivisionLandInputsRow, DivisionManpowerContributor,
    DivisionMovementRow, DivisionPanelStatsRow, DivisionRow, LandTheatreRow, LandUnitOrderRow,
    ProvinceUnitOrderRow, Recorded, SharedDivisionHistoryRow, StationedUnitRow, TableId, TableRows,
};

pub(super) const TABLES: &[TableId] = &[
    TableId::DivisionEquipment,
    TableId::NewDivisionEquipment,
    TableId::ArmyUpgradeGroups,
    TableId::ArmyUpgradeRequests,
    TableId::ArmyUpgradeDeliveries,
    TableId::ArmyUpgradeProduced,
    TableId::DivisionCensus,
    TableId::DivisionHistory,
    TableId::DivisionMovement,
    TableId::MovementStateTerms,
    TableId::CoreSupplyAccess,
    TableId::CountryUnitSpeedEntries,
    TableId::RiverRelations,
    TableId::DivisionTransportSpeeds,
    TableId::RailwayGunCounterInputs,
    TableId::OwnerTransportSpeeds,
    TableId::DivisionPanelStats,
    TableId::DivisionPanelSources,
    TableId::DivisionStatus,
    TableId::DivisionRetreatBans,
    TableId::DivisionLandInputs,
    TableId::Divisions,
    TableId::ArmyIconInputs,
    TableId::LandTheatres,
    TableId::StationedUnits,
    TableId::OrdersGroups,
    TableId::OrdersGroupCounterInputs,
    TableId::TheatreAreas,
    TableId::OrdersGroupMembers,
    TableId::ArmyGroupMembers,
    TableId::LandTheatreGroups,
    TableId::LandTheatreMembers,
    TableId::ArmyOrders,
    TableId::ArmyOrderPlans,
    TableId::InvasionPreparations,
    TableId::OrdersGroupPlans,
    TableId::Fronts,
    TableId::LeaderPortraits,
    TableId::LeaderPortraitPaths,
];

const ARMY: Rva = Rva(0x4424990);
const PROVINCE_CONTROLLER: usize = 0x1a8;
const ARMY_BODY: Rva = Rva(0x4424c18);
pub(super) const MANPOWER: Rva = Rva(0x4363cf0);
const TASK_FORCE: Rva = Rva(0x448ae88);
const TASK_FORCE_BODY: Rva = Rva(0x448b0f0);
const RAILWAY_GUN: Rva = Rva(0x43ead00);
const RAILWAY_GUN_BODY: Rva = Rva(0x43eaf48);
pub(super) const DIVISION_TEMPLATE: Rva = Rva(0x446e638);
pub(super) const NAME_MEMBER: Rva = Rva(0x446e3f8);
const THEATRE: Rva = Rva(0x448c668);
const VIEWER_UNITS: usize = 0x630;
const PROVINCE_STATE: usize = 0xe0;
const STATE_ID: usize = 0x48;
type Army = Block<{ unit_history_layout::CAREER_COUNTER + size_of::<i32>() }>;

#[derive(Default)]
pub(super) struct Land {
    divisions: Vec<DivisionRow>,
    history: Vec<SharedDivisionHistoryRow>,
    inputs: Vec<Result<DivisionLandInputsRow>>,
    movement: Vec<Result<DivisionMovementRow>>,
    panels: Vec<Result<DivisionPanelStatsRow>>,
    pub(super) equipment: Vec<DivisionSource>,
    icons: Vec<ArmyIconInputRow>,
    theatres: Vec<LandTheatreRow>,
    stationed: Vec<StationedUnitRow>,
    orders: orders::Orders,
    status: status::Status,
}

impl Game {
    pub(super) fn attrition_roster(&self, country: usize) -> Result<Vec<usize>> {
        let mut positive = Vec::new();
        for pointer in self.pointers(country, ccountry::DIVISIONS)? {
            if self.unit(pointer)?.1 != 0 {
                return Err("native attrition roster contains a non-division");
            }
            if self.field::<i64>(pointer, carmy::COUNTER_ATTRITION)? > 0 {
                positive.push(pointer);
            }
        }
        Ok(positive)
    }

    pub(super) fn battles(
        &self,
        state: usize,
        provinces: Array,
        countries: &[Country],
        snapshot: &mut Snapshot,
    ) {
        self.naval_combats(state, snapshot);
        self.land_battles(state, provinces, countries, snapshot);
        snapshot.record(TableId::LandUnitOrder, self.land_unit_order(state));
    }

    pub(super) fn province_units<const N: usize>(
        &self,
        provinces: &[(u32, usize, Block<N>)],
        slots: usize,
    ) -> Result<TableRows> {
        const OCCUPANTS: usize = 0x100;
        const NAVAL_OCCUPANTS: usize = 0x118;
        if provinces.len() + 1 != slots {
            return Err("missing native province unit roster");
        }
        let mut rows = Vec::with_capacity(provinces.len());
        for (id, province, body) in provinces {
            let units = |offset| {
                let list = Array::from_header(body.field(offset)?, 8)
                    .ok_or("invalid native province unit list")?;
                if list.count == 0 {
                    return Ok(Vec::new());
                }
                let mut handles = Vec::with_capacity(list.count as usize);
                for pointer in self.read_slots(list)? {
                    let (handle, class) = self.unit(pointer)?;
                    if (offset == NAVAL_OCCUPANTS && class != 1)
                        || self.pointer(pointer, cunit::LOCATION)? != *province
                    {
                        return Err("native province unit roster backlink mismatch");
                    }
                    if engine_native::creference_registry::resolve_linux(self, &self.image, handle)?
                        != pointer.checked_add(carmy::SECONDARY_BASE)
                    {
                        return Err("native province unit registry identity mismatch");
                    }
                    handles.push(handle);
                }
                Ok(handles)
            };
            rows.push(ProvinceUnitOrderRow {
                province: *id,
                mixed: units(OCCUPANTS)?,
                naval: units(NAVAL_OCCUPANTS)?,
            });
        }
        Ok(TableRows::ProvinceUnitOrder(rows))
    }

    fn land_unit_order(&self, state: usize) -> Result<TableRows> {
        let mut units = Vec::new();
        for pointer in self.pointers(state, VIEWER_UNITS)? {
            let (handle, class) = self.unit(pointer)?;
            if class != 1 {
                units.push(handle);
            }
        }
        Ok(TableRows::LandUnitOrder(vec![LandUnitOrderRow {
            units: Recorded::Value(Some(units)),
        }]))
    }

    fn land_inputs(&self, division: u64, body: &Army) -> Result<DivisionLandInputsRow> {
        if body.pointer(carmy::MANPOWER_VALUES)? != self.site(MANPOWER)? {
            return Err("native division manpower type mismatch");
        }
        let array = Array::from_header(
            body.field(carmy::MANPOWER_DATA)?,
            manpower_value_entry::STRIDE,
        )
        .ok_or("invalid native division manpower list")?;
        let mut manpower = Vec::new();
        manpower_value_entry::visit_array(
            self,
            array,
            array.count as usize,
            |_, country, amount| {
                manpower.push(DivisionManpowerContributor { country, amount });
                Ok(())
            },
        )?;
        Ok(DivisionLandInputsRow {
            division,
            manpower,
            naval_transfer: body.pointer(carmy::NAVAL_TRANSFER_MEMBERSHIP)? != 0,
            ..Default::default()
        })
    }

    pub(super) fn unit(&self, object: usize) -> Result<(u64, u32)> {
        let header = Block::<32>(self.field(object, 0)?);
        let class = header.field(cunit::CLASS)?;
        let (primary, secondary) = match class {
            0 => (ARMY, ARMY_BODY),
            1 => (TASK_FORCE, TASK_FORCE_BODY),
            13 => (RAILWAY_GUN, RAILWAY_GUN_BODY),
            _ => return Err("unsupported native unit class"),
        };
        let handle: u64 = header.field(cunit::HANDLE)?;
        if header.pointer(0)? != self.site(primary)?
            || header.pointer(carmy::SECONDARY_BASE)? != self.site(secondary)?
            || handle >> 32 == 0
        {
            return Err("native unit identity mismatch");
        }
        Ok((handle, class))
    }
}

impl Land {
    pub(super) fn census(&self, roster: &[Country], link_count: u32) -> Result<TableRows> {
        let mut counts = std::collections::BTreeMap::new();
        for country in roster {
            counts.insert(
                country.id,
                DivisionCensusRow {
                    country: country.id,
                    ..Default::default()
                },
            );
        }
        for division in &self.divisions {
            let country = if division.expeditionary_owner as i32 > 0 {
                division.expeditionary_owner
            } else {
                division.roster_owner
            };
            if country >= link_count {
                return Err("native division owner outside country links");
            }
            let row = counts.entry(country).or_insert_with(|| DivisionCensusRow {
                country,
                ..Default::default()
            });
            let count = if division.orders_group == 0 {
                &mut row.ungrouped
            } else {
                &mut row.grouped
            };
            *count = count
                .checked_add(1)
                .ok_or("native division count overflow")?;
        }
        Ok(TableRows::DivisionCensus(counts.into_values().collect()))
    }

    pub(super) fn country(
        &mut self,
        game: &Game,
        country: Country,
        links: Array,
        provinces: Array,
    ) -> Result<()> {
        let theatres = game.pointers(country.pointer, ccountry::THEATRES)?;
        for (ordinal, &theatre) in theatres.iter().enumerate() {
            let id = game.reference(theatre, THEATRE, ctheatre::REFERENCE_TYPE)?;
            let owner = game.field(theatre, ctheatre::OWNER)?;
            if game.field::<u32>(
                links
                    .element(owner, 4)
                    .ok_or("native theatre owner missing")?,
                0,
            )? != country.canonical_slot
            {
                return Err("native theatre owner differs from country roster");
            }
            let volunteers_theatre = game.field(theatre, ctheatre::VOLUNTEERS_THEATRE)?;
            self.theatres.push(LandTheatreRow {
                id,
                owner,
                ordinal: ordinal as u32,
                volunteers_theatre,
            });
            self.orders.theatre(game, theatre, id)?;
            if !ctheatre::records_stationed_units(volunteers_theatre) {
                continue;
            }
            self.orders.volunteer_theatres.push((id, theatre));
            for (index, unit) in game
                .pointers(theatre, ctheatre::STATIONED_UNIT_DATA)?
                .into_iter()
                .enumerate()
            {
                self.stationed.push(StationedUnitRow {
                    theatre: id,
                    ordinal: index as u32,
                    unit: game.unit(unit)?.0,
                });
            }
        }
        for (ordinal, pointer) in game
            .pointers(country.pointer, ccountry::DIVISIONS)?
            .into_iter()
            .enumerate()
        {
            let body = Army::read(game, pointer)?;
            let id: u64 = body.field(cunit::HANDLE)?;
            if body.pointer(0)? != game.site(ARMY)?
                || body.pointer(carmy::SECONDARY_BASE)? != game.site(ARMY_BODY)?
                || body.field::<u32>(cunit::CLASS)? != 0
                || id >> 32 == 0
            {
                return Err("native division type mismatch");
            }
            let roster_owner = body.field(cunit::ROSTER_OWNER)?;
            let link = links
                .element(roster_owner, 4)
                .ok_or("native division owner outside roster")?;
            if game.field::<u32>(link, 0)? != country.canonical_slot {
                return Err("native division owner differs from country roster");
            }
            let template_pointer = body.pointer(carmy::STANDARD_TEMPLATE)?;
            let template = game.reference(
                template_pointer,
                DIVISION_TEMPLATE,
                template::REFERENCE_TYPE,
            )?;
            let reveal_skip = if template_pointer == 0 {
                0
            } else {
                game.field(template_pointer, template::REVEAL_SKIP)?
            };
            let theatre = body.pointer(cunit::THEATRE)?;
            if theatre != 0 && !theatres.contains(&theatre) {
                return Err("native division theatre outside country roster");
            }
            self.capture_history(game, pointer, id, &body, provinces);
            let inputs = game.land_inputs(id, &body);
            let movement = game.division_movement(id, &body, provinces, links);
            let stats = game.division_stats(&body);
            let panel = stats
                .as_ref()
                .map_err(|&reason| reason)
                .and_then(|stats| movement::panel(id, stats));
            self.status.capture(
                game,
                status::Division {
                    pointer,
                    id,
                    ordinal: ordinal as u32,
                    country,
                    links,
                    provinces,
                    body: &body,
                    inputs: inputs.as_ref().ok(),
                    movement: movement.as_ref().ok(),
                    stats: stats.as_ref().ok(),
                    panel: panel.as_ref().ok(),
                },
            );
            self.inputs.push(inputs);
            self.movement.push(movement);
            self.panels.push(panel);
            self.equipment.push(DivisionSource {
                pointer,
                division: id,
                template,
                country: country.id,
            });
            self.divisions.push(DivisionRow {
                id,
                roster_owner,
                logical_owner: body.field(cunit::LOGICAL_OWNER)?,
                expeditionary_owner: body.field(cunit::EXPEDITIONARY_OWNER)?,
                province: game.province_id(body.pointer(cunit::LOCATION)?, provinces)?,
                template,
                reveal_skip,
                hit_points: body.field(carmy::STRENGTH)?,
                organisation: body.field(carmy::ORGANISATION)?,
                orders_group: game.orders_group(body.pointer(carmy::ORDERS_GROUP)?)?,
                theatre: Recorded::Value(Some(game.reference(
                    theatre,
                    THEATRE,
                    ctheatre::REFERENCE_TYPE,
                )?)),
            });
            self.icons.push(ArmyIconInputRow {
                division: id,
                separate_counter: body.field(carmy::SEPARATE_COUNTER)?,
                alternate_template: game.reference(
                    body.pointer(carmy::FAKE_INTEL_TEMPLATE)?,
                    DIVISION_TEMPLATE,
                    template::REFERENCE_TYPE,
                )?,
            });
        }
        Ok(())
    }

    pub(super) fn publish(mut self, game: &Game, snapshot: &mut Snapshot) {
        self.divisions.sort_unstable_by_key(|row| row.id);
        self.history
            .sort_unstable_by_key(|row| (row.division, row.list, row.ordinal));
        self.icons.sort_unstable_by_key(|row| row.division);
        self.theatres.sort_unstable_by_key(|row| row.id);
        self.stationed
            .sort_unstable_by_key(|row| (row.theatre, row.ordinal));
        let transport = self.orders.publish(game, snapshot, &self.status);
        let movement: Result<Vec<_>> = self.movement.into_iter().collect();
        snapshot.record(
            TableId::DivisionMovement,
            movement.map(|mut rows| {
                for row in &mut rows {
                    row.order_transport = Recorded::Value(transport.get(&row.division).copied());
                }
                rows.sort_unstable_by_key(|row| row.division);
                TableRows::DivisionMovement(rows)
            }),
        );
        let panels: Result<Vec<_>> = self.panels.into_iter().collect();
        snapshot.record(
            TableId::DivisionPanelStats,
            panels.map(|mut rows| {
                rows.sort_unstable_by_key(|row| row.division);
                TableRows::DivisionPanelStats(rows)
            }),
        );
        let inputs: Result<Vec<_>> = self.inputs.into_iter().collect();
        snapshot.record(
            TableId::DivisionLandInputs,
            inputs.map(|mut rows| {
                rows.sort_unstable_by_key(|row| row.division);
                TableRows::DivisionLandInputs(rows)
            }),
        );
        let tables = &mut snapshot.tables;
        tables.extend([
            TableRows::Divisions(self.divisions),
            TableRows::DivisionHistory(self.history),
            TableRows::ArmyIconInputs(self.icons),
            TableRows::LandTheatres(self.theatres),
            TableRows::StationedUnits(self.stationed),
        ]);
        self.status.publish(snapshot);
    }
}
