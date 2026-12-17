
use std::{collections::BTreeMap, io};

use replay_data::{
    rows::TaskForceCounterInputRow, rows::TaskForceMapMotionRow, rows::TaskForceRow, rows::tables,
};
use replay_frame::frame::DecodedFrame;

use crate::counter_move::{
    self,
    Motion,
    Position,
    RouteSample,
    RouteWorld,
    StackKindInputs,
    UnitRoute,
};
use viewer_foundation::{
    tables::rows,
    unit_rules::{ATTACKING, DEFENDING, PATROL, mission_active},
    movement_timing::MovementContent,
};
use viewer_runtime::unit_class::CounterClass;

#[derive(Clone, Debug, Default)]
pub struct TaskForceMotions {
    rows: Option<BTreeMap<u64, TaskForceMapMotionRow>>,
}

#[derive(Clone, Debug)]
pub struct Placement {
    pub kind: u32,
    pub position: Position,
    pub animator: Option<RouteSample>,
    pub unplaced_route: Option<&'static str>,
}

impl TaskForceMotions {
    pub fn read(frame: &DecodedFrame) -> io::Result<Self> {
        let table = rows::<tables::TaskForceMapMotion>(frame)?;
        if !table.is_complete() {
            return Ok(Self::default());
        }
        Ok(Self {
            rows: Some(
                table
                    .rows()
                    .iter()
                    .map(|row| (row.task_force, row.clone()))
                    .collect(),
            ),
        })
    }

    pub fn row(&self, force: u64) -> Result<&TaskForceMapMotionRow, &'static str> {
        self.rows
            .as_ref()
            .ok_or("task-force motion census incomplete")?
            .get(&force)
            .ok_or("task-force motion row absent")
    }

    pub fn visual(
        &self,
        force: &TaskForceRow,
        movement: Option<&MovementContent>,
        world: Option<&RouteWorld<'_>>,
        anchor: &dyn Fn(u32, u32) -> Option<[f32; 3]>,
        land: &dyn Fn(u32) -> bool,
        scale: &dyn Fn(u32, u32) -> f32,
    ) -> Result<Placement, &'static str> {
        let row = self.row(force.id)?;
        visual_of(force.province, &UnitRoute::task_force(row), movement, world, anchor, land, scale)
    }

    pub fn settled_origin(
        &self,
        force: &TaskForceRow,
        movement: Option<&MovementContent>,
        world: Option<&RouteWorld<'_>>,
        anchor: &dyn Fn(u32, u32) -> Option<[f32; 3]>,
        land: &dyn Fn(u32) -> bool,
    ) -> Result<[f32; 3], &'static str> {
        let placed = self.visual(force, movement, world, anchor, land, &|_, _| 1.0)?;
        if let Some(reason) = placed.unplaced_route {
            return Err(reason);
        }
        Ok(placed.position.at())
    }

    pub fn docked(&self, force: u64) -> Result<bool, &'static str> {
        self.row(force).map(|row| row.path.is_empty())
    }
}

pub fn visual_of(
    province: u32,
    route: &UnitRoute<'_>,
    movement: Option<&MovementContent>,
    world: Option<&RouteWorld<'_>>,
    anchor: &dyn Fn(u32, u32) -> Option<[f32; 3]>,
    land: &dyn Fn(u32) -> bool,
    scale: &dyn Fn(u32, u32) -> f32,
) -> Result<Placement, &'static str> {
    let class = CounterClass::TaskForce;
    let animator = if route.display_path().is_empty() {
        Some(RouteSample::default())
    } else {
        world.and_then(|world| {
            Motion::route_sample(
                province,
                route.display_path(),
                &|id| anchor(id, class.standstill(land(id))),
                world,
            )
        })
    };
    let placed = movement.and_then(|movement| {
        animator.and_then(|animator| {
            route.stack_kind_from_animator(province, &movement.map, animator.sample_count)
        })
    });
    let here = land(province);
    let kind = placed.unwrap_or_else(|| {
        counter_move::stack_kind(StackKindInputs {
            class,
            combat_role: route.combat_role,
            combat_count: route.combat_count,
            terrain_flags: u8::from(here),
            ..Default::default()
        })
    });
    let mut position = world
        .and_then(|world| route.position(province, kind, world, anchor))
        .or_else(|| {
            route
                .standing(province, here, kind, anchor)
                .map(Position::still)
        })
        .ok_or("task-force province has no unit-stack anchor")?;
    let standing_scale = |province| scale(province, class.standstill(land(province)));
    position.scale_route([
        standing_scale(province),
        route
            .display_path()
            .first()
            .map_or(1.0, |&next| standing_scale(next)),
    ]);
    Ok(Placement {
        kind,
        position,
        animator,
        unplaced_route: (placed.is_none() && !route.display_path().is_empty()).then_some(
            if movement.is_none() {
                "the content movement map is not loaded"
            } else {
                "the content movement map cannot place its route (a province without terrain, neighbours or a stack anchor, or a first step to a province that is not a neighbour)"
            },
        ),
    })
}

#[derive(Clone, Debug, Default)]
pub struct MissionSkips {
    inputs: BTreeMap<u64, (u8, u32)>,
    current_regions: Option<BTreeMap<u64, u32>>,
}

impl MissionSkips {
    pub fn read(frame: &DecodedFrame) -> io::Result<Self> {
        let missions = rows::<tables::TaskForceMissions>(frame)?;
        Ok(Self {
            inputs: rows::<tables::TaskForceCounterInputs>(frame)?
                .rows()
                .iter()
                .map(|row: &TaskForceCounterInputRow| {
                    (row.task_force, (row.is_in_regions, row.bombardment_region))
                })
                .collect(),
            current_regions: missions.is_complete().then(|| {
                missions
                    .rows()
                    .iter()
                    .map(|row| (row.task_force, row.current_region))
                    .collect()
            }),
        })
    }

    pub fn skip(&self, force: &TaskForceRow, kind: u32, region: Option<u32>) -> Option<bool> {
        let current = self.current_regions.as_ref().map(|regions| regions.get(&force.id).copied().unwrap_or(0));
        skip_of(kind, self.inputs.get(&force.id).copied(), force.mission, current, region)
    }

}

pub fn skip_of(kind: u32, inputs: Option<(u8, u32)>, mission: u32, current: Option<u32>, region: Option<u32>) -> Option<bool> {
    if kind == ATTACKING || kind == DEFENDING {
        return Some(false);
    }
    let (is_in_regions, bombardment_region) = inputs?;
    if !mission_active(is_in_regions, mission, bombardment_region) {
        return Some(false);
    }
    if mission != PATROL {
        return Some(true);
    }
    let current = current?;
    Some(current != 0 && Some(current) == region)
}
