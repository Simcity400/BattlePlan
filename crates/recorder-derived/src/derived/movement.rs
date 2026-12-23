
use std::collections::BTreeMap;

use content_reader_map::movement::MovementMap;
use replay_data::{rows::DivisionRow, rows::Recorded, rows::tables};
use replay_derive::{
    eta_derive, eta_derive::Defines, eta_derive::OrganisationDefines, eta_derive::RailDefines,
    eta_derive::frame_terms::FrameTerms, eta_derive::frame_terms::Geography,
    eta_derive::frame_terms::SubUnitContent,
};
use replay_frame::frame::DecodedFrame;

pub struct Content {
    pub map: MovementMap,
    pub defines: Defines,
    pub terrain_movement: Vec<i64>,
    pub regions: BTreeMap<u32, u32>,
    pub sub_units: Result<content_reader_script::sub_units::SubUnits, String>,
}

impl Content {
    pub fn read(layers: &content_reader_layers::ResolvedLayers) -> std::io::Result<Self> {
        let defines = content_reader_defines::defines::read(layers)?;
        let movement = content_reader_map::movement::MovementDefines::read(&defines)?;
        let terrain = content_reader_map::terrain::read_definitions(layers)?;
        let regions = content_reader_regions::regions::read(layers)?;
        Ok(Self {
            map: MovementMap::read(layers, &defines)?,
            defines: Defines {
                embark_distance: movement.embark_distance,
                transport_scale: movement.transport_scale,
                invasion_speed: movement.invasion_speed,
                outer_scale: movement.outer_scale,
                river_crossing_two: movement.river_crossing_two,
                river_crossing_three: movement.river_crossing_three,
                organisation: movement
                    .organisation
                    .ok()
                    .map(|(threshold, penalty)| OrganisationDefines { threshold, penalty }),
                rail: movement.rail.as_ref().ok().map(|rail| RailDefines {
                    speed: rail.speed,
                    maximum_level: rail.maximum_level,
                }),
                noncore_supply: movement
                    .noncore_supply
                    .each_ref()
                    .map(|value| value.as_ref().ok().copied()),
                combat_movement: movement.combat_movement.as_ref().ok().copied(),
            },
            terrain_movement: terrain
                .categories
                .iter()
                .map(|category| category.common_adjuster.movement)
                .collect(),
            regions: regions
                .regions
                .iter()
                .flat_map(|(&id, region)| region.provinces.iter().map(move |&p| (p, id)))
                .collect(),
            sub_units: content_reader_key_names::unit_leader::sub_units(layers)
                .map_err(|error| error.to_string()),
        })
    }
}

impl SubUnitContent for Content {
    fn special_forces(&self, name: &[u8]) -> Result<bool, String> {
        self.sub_units
            .as_ref()
            .map_err(Clone::clone)?
            .special_forces(name)
    }

    fn sub_unit_types(&self, name: &[u8]) -> Result<u64, String> {
        self.sub_units
            .as_ref()
            .map_err(Clone::clone)?
            .category(name)
    }
}

impl Geography for Content {
    fn terrain_index(&self, province: u32) -> Option<i32> {
        self.map.terrain(province).map(|terrain| terrain.index)
    }

    fn terrain_flags(&self, province: u32) -> Option<u8> {
        self.map.terrain(province).map(|terrain| terrain.flags)
    }

    fn terrain_movement(&self, index: i32) -> Option<i64> {
        usize::try_from(index)
            .ok()
            .and_then(|index| index.checked_sub(1))
            .and_then(|at| self.terrain_movement.get(at))
            .copied()
    }

    fn crossing_kind(&self, from: u32, to: u32) -> Option<u8> {
        self.map.crossing_kind(from, to)
    }

    fn region(&self, province: u32) -> Option<u32> {
        self.regions.get(&province).copied()
    }
}

pub fn tables() -> impl Iterator<Item = replay_data::rows::TableId> {
    use replay_data::{rows::TableId::DivisionMovement, rows::TableId::Divisions};
    [Divisions, DivisionMovement]
        .into_iter()
        .chain(replay_derive::eta_derive::frame_terms::TABLES)
}

struct Edge {
    location: u32,
    first: u32,
    path: Vec<u32>,
    numerator: i64,
    speed: Result<i64, String>,
    distance: Option<i64>,
    key: MovementRowKey,
}

#[derive(Default)]
pub(crate) struct Checker {
    content: Option<Result<Content, String>>,
    previous: Option<(replay_data::BranchId, i32, BTreeMap<u64, Edge>)>,
    pub matched: u64,
    pub matched_later: u64,
    pub matched_clipped: u64,
    pub differed: u64,
    pub stalled: u64,
    pub refused: BTreeMap<String, u64>,
    listed: Vec<String>,
    differences: BTreeMap<String, u64>,
}

impl Checker {
    pub fn new(content: Result<Content, String>) -> Self {
        Self {
            content: Some(content),
            ..Self::default()
        }
    }

    pub fn observe(&mut self, frame: &DecodedFrame) {
        let Some(Ok(content)) = self.content.as_ref() else {
            return;
        };
        let current = edges(frame, content);
        if let Some((branch, hour, previous)) = self.previous.take()
            && branch == frame.branch
            && hour.checked_add(1) == Some(frame.hour)
        {
            for (division, before) in &previous {
                let Some(after) = current.get(division) else {
                    continue;
                };
                if after.location != before.location
                    || after.first != before.first
                    || after.path != before.path
                    || after.numerator < before.numerator
                {
                    continue;
                }
                let step = after.numerator.wrapping_sub(before.numerator);
                match &before.speed {
                    Err(reason) => *self.refused.entry(reason.clone()).or_default() += 1,
                    Ok(_) if step == 0 => self.stalled += 1,
                    Ok(speed)
                        if progress_matches(
                            before.numerator,
                            after.numerator,
                            *speed,
                            before.distance,
                        ) =>
                    {
                        self.matched += 1;
                        self.matched_clipped += u64::from(*speed != step);
                    }
                    Ok(_)
                        if after.speed.as_ref().is_ok_and(|speed| {
                            progress_matches(
                                before.numerator,
                                after.numerator,
                                *speed,
                                before.distance,
                            )
                        }) =>
                    {
                        self.matched_later += 1;
                        self.matched_clipped +=
                            u64::from(after.speed.as_ref().is_ok_and(|speed| *speed != step));
                    }
                    Ok(speed) => {
                        self.differed += 1;
                        let kind = classify(frame, *division, &before.key);
                        *self.differences.entry(kind.clone()).or_default() += 1;
                        if self.listed.len() < super::LISTED {
                            self.listed.push(format!(
                                "division {division:#x} hour {}: derived {speed}, stepped {step} ({kind})",
                                frame.hour - 1
                            ));
                        }
                    }
                }
            }
        }
        self.previous = Some((frame.branch, frame.hour, current));
    }

    pub fn print(&self) {
        match &self.content {
            Some(Err(reason)) => println!("division movement speed: content refused: {reason}"),
            _ => {
                println!(
                    "division movement speed against the next hour's numerator step: {} equal, {} equal with the next hour's terms only, {} differing, {} stalled, {} refused",
                    self.matched,
                    self.matched_later,
                    self.differed,
                    self.stalled,
                    self.refused.values().sum::<u64>()
                );
                for (kind, count) in &self.differences {
                    println!("  differing with {kind}: {count}");
                }
                println!(
                    "  equal steps clipped at the first-edge distance: {}",
                    self.matched_clipped
                );
                for (reason, count) in &self.refused {
                    println!("  refused ({reason}): {count}");
                }
                for line in &self.listed {
                    println!("  difference: {line}");
                }
            }
        }
    }

    pub fn failures(&self) -> [u64; 2] {
        match &self.content {
            Some(Err(_)) => [0, 1],
            _ => [0, 0],
        }
    }
}

fn progress_matches(before: i64, after: i64, speed: i64, distance: Option<i64>) -> bool {
    let advanced = before.wrapping_add(speed).max(0);
    after == advanced || distance.is_some_and(|distance| after == distance && advanced >= distance)
}

fn classify(frame: &DecodedFrame, division: u64, movement: &MovementRowKey) -> String {
    let status = frame
        .complete::<tables::DivisionStatus>()
        .ok()
        .and_then(|rows| {
            rows.binary_search_by_key(&division, |row| row.division)
                .ok()
                .map(|at| &rows[at])
        });
    let mut terms = Vec::new();
    match status {
        Some(status) => {
            if matches!(status.out_of_supply_days, Recorded::Value(Some(days)) if days != 0) {
                terms.push("days out of supply");
            }
            if status
                .recorded_supply_ratio_bounds()
                .is_some_and(|[_, high]| high < 100_000)
            {
                terms.push("partial supply");
            }
        }
        None => terms.push("no status"),
    }
    if movement.fuel_limited {
        terms.push("fuel");
    }
    if movement.retreat {
        terms.push("retreat");
    }
    if let Some(status) = status {
        match &status.commander_modifiers {
            Recorded::Value(Some(entries)) if entries[1].is_some() => {
                terms.push("commander armour speed entry");
            }
            Recorded::Value(Some(entries)) if entries.iter().any(Option::is_some) => {
                terms.push("commander");
            }
            _ => {}
        }
    }
    if terms.is_empty() {
        "none of these".into()
    } else {
        terms.join(", ")
    }
}

struct MovementRowKey {
    fuel_limited: bool,
    retreat: bool,
}

fn edges(frame: &DecodedFrame, content: &Content) -> BTreeMap<u64, Edge> {
    let mut edges = BTreeMap::new();
    let (Ok(movement), Ok(divisions)) = (
        frame.complete::<tables::DivisionMovement>(),
        frame.complete::<tables::Divisions>(),
    ) else {
        return edges;
    };
    let divisions: BTreeMap<u64, &DivisionRow> =
        divisions.iter().map(|row| (row.id, row)).collect();
    let terms = FrameTerms::new(frame);
    for row in movement {
        let (Some(&first), Some(division)) = (row.path.first(), divisions.get(&row.division))
        else {
            continue;
        };
        if row.path_total == 0 || division.province == 0 || first == 0 {
            continue;
        }
        let mut fuel_limited = false;
        let speed = terms.with_terms(division, row, content, &content.defines, |terms| {
            let speed = eta_derive::edge_speed_with(
                || eta_derive::base_speed(terms),
                division.province,
                first,
                terms,
                &content.defines,
            )?;
            if terms.fuel.is_some() {
                let without_fuel = eta_derive::SpeedTerms {
                    modifier: terms.modifier,
                    edge: terms.edge,
                    organisation: terms.organisation,
                    fuel: None,
                    base_speed: terms.base_speed,
                };
                fuel_limited = eta_derive::edge_speed_with(
                    || eta_derive::base_speed(&without_fuel),
                    division.province,
                    first,
                    &without_fuel,
                    &content.defines,
                )? != speed;
            }
            Ok(speed)
        });
        edges.insert(
            row.division,
            Edge {
                location: division.province,
                first,
                path: row.path.clone(),
                numerator: row.numerator,
                speed,
                distance: content
                    .map
                    .terrain(division.province)
                    .zip(content.map.terrain(first))
                    .and_then(|(from, to)| {
                        if from.flags & 3 == 0 && to.flags & 1 != 0 {
                            Some(content.defines.embark_distance)
                        } else {
                            content.map.distance(division.province, first)
                        }
                    }),
                key: MovementRowKey {
                    fuel_limited,
                    retreat: row.retreat != 0,
                },
            },
        );
    }
    edges
}
