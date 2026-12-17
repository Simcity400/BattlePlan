use super::radar_symbols::{Centers, Field, Symbol};
use replay_data::rows::tables;
use replay_frame::frame::DecodedFrame;
use std::collections::BTreeMap;
use viewer_unit_reads::{air_range::{self, Sources}, air_registry_sources::AirRegistrySources};
use viewer_gpu::province_map::HeightField;

const GROUPS: usize = 128;
type Sample = ([i32; 2], i64, bool);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RangeField {
    pub ranges: Field,
    pub highlighted_bases: Vec<u64>,
}
impl std::ops::Deref for RangeField {
    type Target = Field;
    fn deref(&self) -> &Field {
        &self.ranges
    }
}
impl std::ops::DerefMut for RangeField {
    fn deref_mut(&mut self) -> &mut Field {
        &mut self.ranges
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
struct CarrierSamples {
    base: Option<u64>,
    samples: Vec<Sample>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fields {
    pub selected: RangeField,
    pub hovered: BTreeMap<(u32, i32), RangeField>,
    carriers: BTreeMap<u64, Result<CarrierSamples, String>>,
    carrier_heights: BTreeMap<[i32; 2], f32>,
    carrier_refusal: Option<String>,
}

impl Fields {
    pub fn shown(&self, hovered: Option<(u32, i32)>) -> &RangeField {
        hovered
            .and_then(|state| self.hovered.get(&state))
            .filter(|field| {
                !field.symbols.is_empty()
                    || !field.refused.is_empty()
                    || !field.highlighted_bases.is_empty()
            })
            .unwrap_or(&self.selected)
    }

    pub fn carrier_ranges(&self, forces: &[u64]) -> RangeField {
        let mut groups = Vec::new();
        let mut field = RangeField::default();
        for force in forces {
            let samples = self
                .carriers
                .get(force)
                .ok_or_else(|| {
                    self.carrier_refusal.clone().unwrap_or_else(|| {
                        "hovered task force is absent from the carrier census".into()
                    })
                })
                .and_then(|samples| samples.as_ref().map_err(Clone::clone));
            match samples {
                Ok(samples) => {
                    if let Some(base) = samples.base
                        && !field.highlighted_bases.contains(&base)
                    {
                        field.highlighted_bases.push(base);
                    }
                    for &(origin, radius, empty) in &samples.samples {
                        group(&mut groups, origin, radius, empty);
                    }
                }
                Err(reason) => {
                    field.refused.insert(reason, 1);
                }
            }
        }
        if !field.refused.is_empty() {
            return field;
        }
        if groups.is_empty() {
            field.ranges.clone_from(&self.selected.ranges);
            for &base in &self.selected.highlighted_bases {
                if !field.highlighted_bases.contains(&base) {
                    field.highlighted_bases.push(base);
                }
            }
            return field;
        }
        for (index, (origin, radius, empty)) in groups.into_iter().enumerate() {
            field.symbols.push(symbol(
                index,
                origin,
                radius,
                empty,
                self.carrier_heights[&origin],
            ));
        }
        field
    }
}

pub fn read_fields(
    frame: &DecodedFrame,
    viewer: u32,
    selected: &[u64],
    defines: air_range::Defines,
    centers: &Centers,
    centroids: &BTreeMap<u32, [i32; 2]>,
    heights: HeightField<'_>,
) -> Fields {
    let sources = air_range::FrameSources::new(frame);
    let registry = AirRegistrySources::read(frame)
        .map_err(|error| error.to_string())
        .and_then(|registry| {
            registry.ok_or_else(|| "air range base registry is incomplete".into())
        });
    let mut fields = Fields {
        selected: read_at(
            frame, selected, defines, centers, centroids, heights, None, &sources, &registry,
        ),
        ..Default::default()
    };
    let result = (|| -> Result<(), String> {
        let bases = frame
            .complete::<tables::AirBases>()
            .map_err(|error| error.to_string())?;
        let registrations = frame
            .complete::<tables::AirBaseRegistrations>()
            .map_err(|error| error.to_string())?;
        for registration in registrations.iter().filter(|row| row.slot == viewer) {
            let Some(base) = bases
                .binary_search_by_key(&registration.base, |row| row.id)
                .ok()
                .map(|at| &bases[at])
            else {
                continue;
            };
            let Some(state) = base.state else {
                continue;
            };
            if ![0, 1].contains(&base.kind) {
                continue;
            }
            let mut field = read_at(
                frame,
                &registration.wings,
                defines,
                centers,
                centroids,
                heights,
                Some(state),
                &sources,
                &registry,
            );
            if !field.highlighted_bases.contains(&base.id) {
                field.highlighted_bases.push(base.id);
            }
            if field.symbols.is_empty() && field.refused.is_empty() {
                field.ranges.clone_from(&fields.selected.ranges);
                for &selected in &fields.selected.highlighted_bases {
                    if !field.highlighted_bases.contains(&selected) {
                        field.highlighted_bases.push(selected);
                    }
                }
            }
            fields.hovered.insert((state, base.kind), field);
        }
        Ok(())
    })();
    if let Err(reason) = result {
        fields
            .selected
            .refused
            .insert(format!("hovered air-base ranges: {reason}"), 1);
    }
    if let Err(reason) = fields.read_carriers(
        frame, viewer, &sources, defines, centers, centroids, heights,
    ) {
        fields.carrier_refusal = Some(format!("hovered carrier ranges: {reason}"));
    }
    fields
}

impl Fields {
    #[expect(clippy::too_many_arguments, reason = "the frame, the viewer, the range sources and defines, and the map's centres and heights")]
    fn read_carriers(
        &mut self,
        frame: &DecodedFrame,
        viewer: u32,
        sources: &air_range::FrameSources<'_>,
        defines: air_range::Defines,
        centers: &Centers,
        centroids: &BTreeMap<u32, [i32; 2]>,
        heights: HeightField<'_>,
    ) -> Result<(), String> {
        let forces = frame
            .complete::<tables::TaskForces>()
            .map_err(|e| e.to_string())?;
        let ships = frame
            .complete::<tables::Ships>()
            .map_err(|e| e.to_string())?;
        let models = frame
            .complete::<tables::ShipModels>()
            .map_err(|e| e.to_string())?;
        let bases = frame
            .complete::<tables::AirBases>()
            .map_err(|e| e.to_string())?;
        let registrations = frame
            .complete::<tables::AirBaseRegistrations>()
            .map_err(|e| e.to_string())?;
        let mut rosters: BTreeMap<u64, Vec<_>> = BTreeMap::new();
        for ship in ships {
            let model = models
                .binary_search_by_key(&ship.id, |row| row.ship)
                .ok()
                .map(|at| &models[at]);
            rosters.entry(ship.task_force).or_default().push(model);
        }
        for force in forces {
            let result = (|| {
                let Some(roster) = rosters.get_mut(&force.id) else {
                    return Ok(CarrierSamples::default());
                };
                let Some(base) = carrier_base(roster)? else {
                    return Ok(CarrierSamples::default());
                };
                let Some(registration) = registrations
                    .binary_search_by_key(&(base, viewer), |row| (row.base, row.slot))
                    .ok()
                    .map(|at| &registrations[at])
                else {
                    return Ok(CarrierSamples::default());
                };
                let base = bases
                    .binary_search_by_key(&base, |row| row.id)
                    .ok()
                    .map(|at| &bases[at])
                    .ok_or("hovered carrier air base is absent from AirBases")?;
                let origin = if let Some(state) = base.state {
                    centers.get(state)?
                } else {
                    let ship = ships
                        .binary_search_by_key(&base.host, |row| row.id)
                        .ok()
                        .map(|at| &ships[at])
                        .ok_or("hovered air base's host ship is absent")?;
                    let host = forces
                        .binary_search_by_key(&ship.task_force, |row| row.id)
                        .ok()
                        .map(|at| &forces[at])
                        .ok_or("hovered air base's host task force is absent")?;
                    *centroids
                        .get(&host.province)
                        .ok_or("hovered carrier province is absent from content")?
                };
                self.carrier_heights.insert(
                    origin,
                    heights.native_height(origin[0] as f32, origin[1] as f32),
                );
                let mut samples = Vec::new();
                for &handle in &registration.wings {
                    let Some(wing) = sources.wing(handle)? else {
                        continue;
                    };
                    samples.push((
                        origin,
                        air_range::wing_range(wing, defines, sources)?,
                        wing.planes == 0,
                    ));
                }
                Ok(CarrierSamples {
                    base: Some(base.id),
                    samples,
                })
            })();
            self.carriers.insert(force.id, result);
        }
        Ok(())
    }
}

fn carrier_base(
    roster: &mut [Option<&replay_data::rows::ShipModelRow>],
) -> Result<Option<u64>, String> {
    use viewer_unit_reads::counter_order;
    if roster
        .iter()
        .any(|model| model.is_none_or(|model| model.counter.is_none()))
    {
        return Err("hovered task force's ordered ship operands are incomplete".into());
    }
    roster.sort_by_key(|model| model.unwrap().counter.as_ref().unwrap().roster_ordinal);
    Ok(roster
        .iter()
        .map(|model| model.unwrap())
        .find(|model| counter_order::is_carrier(model) == Some(true))
        .map(|model| model.counter.as_ref().unwrap().carrier_air_base)
        .filter(|base| *base != 0))
}

fn symbol(index: usize, [x, z]: [i32; 2], range: i64, empty: bool, height: f32) -> Symbol {
    Symbol {
        state: index as u32,
        country: 0,
        own: !empty,
        roster: true,
        position: [x as f32, height, z as f32],
        diameter: range.wrapping_mul(2) as f32 / 100_000.,
        angle: None,
    }
}

fn group(groups: &mut Vec<([i32; 2], i64, bool)>, origin: [i32; 2], range: i64, empty: bool) {
    if let Some((_, _, held)) = groups
        .iter_mut()
        .find(|(point, radius, _)| *point == origin && *radius == range)
    {
        *held |= empty;
    } else if groups.len() < GROUPS {
        groups.push((origin, range, empty));
    }
}

#[expect(clippy::too_many_arguments, reason = "the frame, the selection, the range defines and sources, and the map's centres and heights")]
fn read_at(
    frame: &DecodedFrame,
    selected: &[u64],
    defines: air_range::Defines,
    centers: &Centers,
    centroids: &BTreeMap<u32, [i32; 2]>,
    heights: HeightField<'_>,
    fixed_state: Option<u32>,
    sources: &air_range::FrameSources<'_>,
    registry: &Result<AirRegistrySources, String>,
) -> RangeField {
    let mut out = RangeField::default();
    if selected.is_empty() {
        return out;
    }
    let result = (|| -> Result<(), String> {
        let registry = if fixed_state.is_none() {
            Some(registry.as_ref().map_err(Clone::clone)?)
        } else {
            None
        };
        let mut groups = Vec::new();
        for &handle in selected {
            let Some(wing) = sources.wing(handle)? else {
                continue;
            };
            let base = registry.and_then(|registry| registry.bases.get(&wing.air_base));
            let origin = if let Some(state) = fixed_state.or(base.and_then(|base| base.state)) {
                centers.get(state)?
            } else {
                let Some(base) = base else {
                    continue;
                };
                let ships = frame
                    .complete::<tables::Ships>()
                    .map_err(|e| e.to_string())?;
                let Some(ship) = ships
                    .binary_search_by_key(&base.host, |row| row.id)
                    .ok()
                    .map(|at| &ships[at])
                else {
                    continue;
                };
                let forces = frame
                    .complete::<tables::TaskForces>()
                    .map_err(|e| e.to_string())?;
                let Some(force) = forces
                    .binary_search_by_key(&ship.task_force, |row| row.id)
                    .ok()
                    .map(|at| &forces[at])
                else {
                    continue;
                };
                *centroids
                    .get(&force.province)
                    .ok_or("air range carrier province is absent from content")?
            };
            let range = air_range::wing_range(wing, defines, sources)?;
            group(&mut groups, origin, range, wing.planes == 0);
            if !out.highlighted_bases.contains(&wing.air_base) {
                out.highlighted_bases.push(wing.air_base);
            }
        }
        for (index, ([x, z], range, empty)) in groups.into_iter().enumerate() {
            out.symbols.push(Symbol {
                state: index as u32,
                country: 0,
                own: !empty,
                roster: true,
                position: [
                    x as f32,
                    heights.native_height(x as f32, z as f32),
                    z as f32,
                ],
                diameter: range.wrapping_mul(2) as f32 / 100_000.,
                angle: None,
            });
        }
        Ok(())
    })();
    if let Err(reason) = result {
        out.symbols.clear();
        out.refused.insert(reason, 1);
    }
    out
}
