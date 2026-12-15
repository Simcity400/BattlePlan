mod combat;
mod movement;
mod orders;
mod templates;

use super::{Block, Game, Result, Snapshot};
use engine_deployment::manpower_value_entry;
use engine_native::{
    carmy, ccountry, cequipment_variant::pool::DivisionSource, cgame_state, creferenced_division_template as template,
    ctheatre, cunit,
};
use engine_native_memory::{country_identity::Country, cpdx_array::Array};
use engine_sites::Rva;
use replay_data::rows::{
    ArmyIconInputRow, DivisionCensusRow, DivisionLandInputsRow, DivisionManpowerContributor, DivisionMovementRow,
    DivisionPanelStatsRow, DivisionRow, LandTheatreRow, LandUnitOrderRow, ProvinceUnitOrderRow, Recorded,
    StationedUnitRow, TableId, TableRows,
};

pub(super) const TABLES: &[TableId] = &[
    TableId::DivisionEquipment,
    TableId::DivisionCensus,
    TableId::DivisionMovement,
    TableId::DivisionPanelStats,
    TableId::DivisionLandInputs,
    TableId::Divisions,
    TableId::ArmyIconInputs,
    TableId::LandTheatres,
    TableId::StationedUnits,
    TableId::OrdersGroups,
    TableId::OrdersGroupMembers,
    TableId::ArmyGroupMembers,
    TableId::LandTheatreGroups,
    TableId::LandTheatreMembers,
    TableId::ArmyOrders,
];

const ARMY: Rva = Rva(0x4424990);
const ARMY_BODY: Rva = Rva(0x4424c18);
const MANPOWER: Rva = Rva(0x4363cf0);
const TASK_FORCE: Rva = Rva(0x448ae88);
const TASK_FORCE_BODY: Rva = Rva(0x448b0f0);
const RAILWAY_GUN: Rva = Rva(0x43ead00);
const RAILWAY_GUN_BODY: Rva = Rva(0x43eaf48);
const DIVISION_TEMPLATE: Rva = Rva(0x446e638);
const THEATRE: Rva = Rva(0x448c668);
const VIEWER_UNITS: usize = 0x630;
type Army = Block<{ carmy::SEPARATE_COUNTER + 1 }>;

#[derive(Default)]
pub(super) struct Land {
    divisions: Vec<DivisionRow>,
    inputs: Vec<Result<DivisionLandInputsRow>>,
    movement: Vec<Result<DivisionMovementRow>>,
    panels: Vec<Result<DivisionPanelStatsRow>>,
    pub(super) equipment: Vec<DivisionSource>,
    icons: Vec<ArmyIconInputRow>,
    theatres: Vec<LandTheatreRow>,
    stationed: Vec<StationedUnitRow>,
    orders: orders::Orders,
}

impl Game {
    pub(super) fn battles(&self, state: usize, provinces: Array, snapshot: &mut Snapshot) {
        self.naval_combats(state, snapshot);
        snapshot.record(
            TableId::LandCombats,
            self.land_combats(state, provinces).map(TableRows::LandCombats),
        );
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
                let list = Array::from_header(body.field(offset)?, 8).ok_or("invalid native province unit list")?;
                if list.count == 0 {
                    return Ok(Vec::new());
                }
                let mut handles = Vec::with_capacity(list.count as usize);
                for pointer in self.read_slots(list)? {
                    let (handle, class) = self.unit(pointer)?;
                    if (offset == NAVAL_OCCUPANTS && class != 1) || self.pointer(pointer, cunit::LOCATION)? != *province
                    {
                        return Err("native province unit roster backlink mismatch");
                    }
                    if engine_native_parts::creference_registry::resolve_linux(self, &self.image, handle)?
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
        let array = Array::from_header(body.field(carmy::MANPOWER_DATA)?, manpower_value_entry::STRIDE)
            .ok_or("invalid native division manpower list")?;
        let mut manpower = Vec::new();
        manpower_value_entry::visit_array(self, array, array.count as usize, |_, country, amount| {
            manpower.push(DivisionManpowerContributor { country, amount });
            Ok(())
        })?;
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
            *count = count.checked_add(1).ok_or("native division count overflow")?;
        }
        Ok(TableRows::DivisionCensus(counts.into_values().collect()))
    }

    pub(super) fn country(&mut self, game: &Game, country: Country, links: Array, provinces: Array) -> Result<()> {
        let theatres = game.pointers(country.pointer, ccountry::THEATRES)?;
        for (ordinal, &theatre) in theatres.iter().enumerate() {
            let id = game.reference(theatre, THEATRE, ctheatre::REFERENCE_TYPE)?;
            let owner = game.field(theatre, ctheatre::OWNER)?;
            if game.field::<u32>(links.element(owner, 4).ok_or("native theatre owner missing")?, 0)?
                != country.canonical_slot
            {
                return Err("native theatre owner differs from country roster");
            }
            self.theatres.push(LandTheatreRow {
                id,
                owner,
                ordinal: ordinal as u32,
                volunteers_theatre: game.field(theatre, ctheatre::VOLUNTEERS_THEATRE)?,
            });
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
            self.orders.theatre(game, theatre, id)?;
        }
        for pointer in game.pointers(country.pointer, ccountry::DIVISIONS)? {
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
            let template = game.reference(template_pointer, DIVISION_TEMPLATE, template::REFERENCE_TYPE)?;
            let reveal_skip = if template_pointer == 0 {
                0
            } else {
                game.field(template_pointer, template::REVEAL_SKIP)?
            };
            let theatre = body.pointer(cunit::THEATRE)?;
            if theatre != 0 && !theatres.contains(&theatre) {
                return Err("native division theatre outside country roster");
            }
            self.inputs.push(game.land_inputs(id, &body));
            self.movement.push(game.division_movement(id, &body, provinces, links));
            self.panels.push(game.panel_stats(id, &body));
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
                theatre: Recorded::Value(Some(game.reference(theatre, THEATRE, ctheatre::REFERENCE_TYPE)?)),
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
        self.icons.sort_unstable_by_key(|row| row.division);
        self.theatres.sort_unstable_by_key(|row| row.id);
        self.stationed.sort_unstable_by_key(|row| (row.theatre, row.ordinal));
        let movement: Result<Vec<_>> = self.movement.into_iter().collect();
        snapshot.record(
            TableId::DivisionMovement,
            movement.map(|mut rows| {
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
            TableRows::ArmyIconInputs(self.icons),
            TableRows::LandTheatres(self.theatres),
            TableRows::StationedUnits(self.stationed),
        ]);
        self.orders.publish(game, snapshot);
    }
}

#[test]
fn recorder_oracle_native_division_census_counts_expeditionaries_for_their_owner() {
    let roster = [Country {
        id: 2,
        pointer: 1,
        canonical_slot: 2,
    }];
    let mut land = Land::default();
    land.divisions.push(DivisionRow {
        roster_owner: 2,
        expeditionary_owner: 1,
        orders_group: 42,
        ..Default::default()
    });
    let TableRows::DivisionCensus(rows) = land.census(&roster, 3).unwrap() else {
        unreachable!()
    };
    assert_eq!(
        rows[0],
        DivisionCensusRow {
            country: 1,
            grouped: 1,
            ungrouped: 0
        }
    );
    assert_eq!(
        rows[1],
        DivisionCensusRow {
            country: 2,
            grouped: 0,
            ungrouped: 0
        }
    );
    land.divisions[0].expeditionary_owner = u32::MAX;
    land.divisions[0].orders_group = 0;
    let TableRows::DivisionCensus(rows) = land.census(&roster, 3).unwrap() else {
        unreachable!()
    };
    assert_eq!(
        rows,
        [DivisionCensusRow {
            country: 2,
            grouped: 0,
            ungrouped: 1
        }]
    );
    land.divisions[0].expeditionary_owner = 3;
    assert!(land.census(&roster, 3).is_err());
}
