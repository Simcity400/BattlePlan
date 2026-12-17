
use viewer_foundation::tables::whole_rows;
use super::MovementContent;
use engine_railways::crailway_manager::fresh_inputs;
use content_reader_unit_path::{unit_path::CounterRequest, unit_path::Fact};
use replay_data::{
    rows::DivisionMovementRow, rows::DivisionRow, rows::ProvinceRow, rows::RailCooldownRow,
    rows::TableSchema, rows::tables,
};
use replay_frame::frame::DecodedFrame;
use std::collections::BTreeMap;
use std::sync::OnceLock;
use viewer_unit_reads::movement_reads::Moves;
use viewer_foundation::movement_timing::{HourTerms, operands};

pub(super) struct Inputs<'a> {
    pub(super) frame: &'a DecodedFrame,
    pub(super) hour: i32,
    pub(super) content: &'a MovementContent,
    naval: OnceLock<super::naval::NavalInputs<'a>>,
    railway: OnceLock<Fact<BTreeMap<u64, &'a replay_data::rows::RailwayGunCounterInputRow>>>,
    movement: OnceLock<Fact<BTreeMap<u64, &'a DivisionMovementRow>>>,
    divisions: Fact<BTreeMap<u64, &'a DivisionRow>>,
    provinces: Fact<BTreeMap<u32, &'a ProvinceRow>>,
    links: Fact<BTreeMap<u32, u32>>,
    countries: Fact<BTreeMap<u32, u32>>,
    cooldowns: Fact<BTreeMap<u32, &'a RailCooldownRow>>,
    edges: Fact<BTreeMap<(u32, u32), i32>>,
}

pub(super) fn index<T: TableSchema, K: Ord>(
    frame: &DecodedFrame,
    key: impl Fn(&T::Row) -> K,
) -> Fact<BTreeMap<K, &T::Row>> {
    let rows = whole_rows::<T>(frame)?;
    let mut indexed = BTreeMap::new();
    for row in rows {
        if indexed.insert(key(row), row).is_some() {
            return Err(format!("fresh ETA {:?} contains duplicate keys", T::ID));
        }
    }
    Ok(indexed)
}

pub(super) fn available<T>(domain: &Fact<T>) -> Fact<&T> {
    domain.as_ref().map_err(Clone::clone)
}

impl<'a> Inputs<'a> {
    pub(super) fn frame(&self) -> &'a DecodedFrame {
        self.frame
    }
    pub(super) fn new(frame: &'a DecodedFrame, content: &'a MovementContent) -> Self {
        let links = index::<tables::CountryLinks, _>(frame, |row| row.id).map(|rows| {
            rows.into_iter()
                .map(|(id, row)| (id, row.canonical_slot))
                .collect()
        });
        let countries = index::<tables::Countries, _>(frame, |row| row.id).and_then(|rows| {
            let mut slots = BTreeMap::new();
            for (id, row) in rows {
                if slots.insert(row.canonical_slot, id).is_some() {
                    return Err("fresh ETA Countries contains duplicate keys".into());
                }
            }
            Ok(slots)
        });
        let edges = index::<tables::RailEdges, _>(frame, |row| (row.from, row.to)).map(|rows| {
            rows.into_iter()
                .map(|(edge, row)| (edge, row.level))
                .collect()
        });
        Self {
            frame,
            hour: frame.hour,
            content,
            naval: OnceLock::new(),
            railway: OnceLock::new(),
            movement: OnceLock::new(),
            divisions: index::<tables::Divisions, _>(frame, |row| row.id),
            provinces: index::<tables::Provinces, _>(frame, |row| row.id),
            links,
            countries,
            cooldowns: index::<tables::RailCooldowns, _>(frame, |row| row.province),
            edges,
        }
    }

    pub(super) fn route_identities(&self) -> Fact<()> {
        available(&self.provinces)?;
        available(&self.links)?;
        available(&self.countries)?;
        Ok(())
    }

    pub(super) fn directed_rail_percentage(&self, from: u32, to: u32) -> Fact<i64> {
        let defines = available(&self.content.rail)?;
        if let Some(row) = available(&self.cooldowns)?.get(&from) {
            let edge = if row.cooldown_ticks <= 0 {
                available(&self.edges)?.get(&(from, to)).copied()
            } else {
                None
            };
            let health = if row.cooldown_ticks <= 0 && edge.is_some() {
                (*row
                    .building
                    .require("RailCooldowns.building")?)
                .map(|state| fresh_inputs::RailwayBuildingState {
                    building: state
                        .building
                        .map(|health| fresh_inputs::RailwayBuildingHealth {
                            level: health.level,
                            healthy: health.healthy,
                            partial: health.partial,
                        }),
                })
            } else {
                None
            };
            fresh_inputs::directed_percentage(
                row.cooldown_ticks,
                edge,
                health,
                defines.maximum_level,
            )
            .map_err(str::to_owned)
        } else {
            Ok(0)
        }
    }

    pub(super) fn naval(&self) -> &super::naval::NavalInputs<'a> {
        self.naval
            .get_or_init(|| super::naval::NavalInputs::new(self.frame))
    }

    pub(super) fn railway(
        &self,
        handle: u64,
    ) -> Fact<&'a replay_data::rows::RailwayGunCounterInputRow> {
        available(self.railway.get_or_init(|| {
            index::<tables::RailwayGunCounterInputs, _>(self.frame, |row| row.gun)
        }))?
        .get(&handle)
        .copied()
        .ok_or_else(|| format!("fresh ETA railway gun {handle} is not recorded"))
    }
}

impl viewer_unit_reads::movement_reads::CounterFacts for Inputs<'_> {
    fn rail_connected(&self, from: u32, to: u32) -> Fact<bool> {
        for province in [from, to] {
            if self
                .content
                .map
                .terrain(province)
                .ok_or_else(|| format!("fresh ETA province {province} has no content terrain"))?
                .flags
                & 1
                == 0
            {
                return Ok(false);
            }
        }
        let nodes = available(&self.cooldowns)?;
        let (Some(source), Some(target)) = (nodes.get(&from), nodes.get(&to)) else {
            return Ok(false);
        };
        for row in [source, target] {
            if row.cooldown_ticks != 0 {
                return Ok(false);
            }
            let selected = row
                .building
                .require("RailCooldowns.building")?
                .as_ref()
                .ok_or("fresh ETA railway selected building was refused")?;
            if selected.building.is_none_or(|health| health.level <= 0) {
                return Ok(false);
            }
        }
        Ok(available(&self.edges)?.contains_key(&(from, to)))
    }

    fn rail_orders_group(&self, handle: u64) -> Fact<u64> {
        let fresh = self
            .railway(handle)?
            .fresh
            .require("RailwayGunCounterInputs.fresh")?
            .as_ref()
            .ok_or("fresh ETA railway inputs were refused")?;
        if !fresh.sample_hour.fresh_at(self.hour) {
            return Err("fresh ETA railway group is not from the frame hour".into());
        }
        fresh
            .orders_group
            .ok_or_else(|| "fresh ETA railway orders group was refused".into())
    }

    fn naval_access(&self, _: &Moves<'_, '_>, _: u64, _: u32) -> Fact<bool> {
        Err(super::task_force::ADMISSION_UNRECORDED.into())
    }
    fn all_submarine(&self, _: u64) -> Fact<bool> {
        Err(super::task_force::ADMISSION_UNRECORDED.into())
    }
    fn hostile_allows(&self, _: &Moves<'_, '_>, _: u64, _: u32) -> Fact<bool> {
        Err(super::task_force::ADMISSION_UNRECORDED.into())
    }
}

impl<'a> Inputs<'a> {
    pub(super) fn movement(&self, handle: u64) -> Fact<&'a DivisionMovementRow> {
        available(
            self.movement.get_or_init(|| {
                index::<tables::DivisionMovement, _>(self.frame, |row| row.division)
            }),
        )?
        .get(&handle)
        .copied()
        .ok_or_else(|| format!("fresh ETA division {handle:#x} has no DivisionMovement row"))
    }

    pub(super) fn derive_to(
        &self,
        moves: &Moves<'_, '_>,
        handle: u64,
        target: u32,
        local_option: bool,
    ) -> Fact<super::CounterPreview> {
        let movement = self.movement(handle)?;
        let division = *available(&self.divisions)?
            .get(&handle)
            .ok_or_else(|| format!("fresh ETA division {handle:#x} is not recorded"))?;
        self.route_identities()?;
        let route = moves.counter_route(
            handle,
            target,
            CounterRequest {
                strategic: movement.strategic_redeployment != 0,
                local_option,
                class: Default::default(),
            },
        )?;
        let duration = if route.is_empty() {
            Ok(0)
        } else {
            let map = &self.content.map;
            let defines = &self.content.defines;
            HourTerms::new(self.frame).with_route_terms(
                division,
                movement,
                &route,
                self.content,
                defines,
                |terms| {
                    replay_derive::eta_derive::estimate_route(
                        movement,
                        division.province,
                        &route,
                        |id| operands(map, id),
                        |from, to| map.distance(from, to),
                        terms,
                        defines,
                    )
                },
            )
        };
        Ok(super::CounterPreview { duration, route })
    }
}
