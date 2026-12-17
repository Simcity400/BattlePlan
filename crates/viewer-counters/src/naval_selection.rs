use replay_data::BranchId;
use replay_data::rows::tables;
use replay_frame::frame::DecodedFrame;
use std::{io, sync::Arc};

#[derive(Default)]
pub struct Selection {
    context: Option<BranchId>,
    fleets: Arc<Vec<u64>>,
}

impl Selection {
    pub fn fleets(&self) -> &Arc<Vec<u64>> {
        &self.fleets
    }
    pub fn clear(&mut self) -> bool {
        if self.fleets.is_empty() {
            return false;
        }
        self.fleets = Arc::default();
        true
    }
    pub fn click(&mut self, fleet: u64, shift: bool) -> bool {
        let before = Arc::clone(&self.fleets);
        let selected = Arc::make_mut(&mut self.fleets);
        if !shift {
            selected.clear();
        }
        if shift && let Some(at) = selected.iter().position(|&id| id == fleet) {
            selected.remove(at);
        } else if !selected.contains(&fleet) {
            selected.push(fleet);
        }
        *before != *self.fleets
    }
    pub fn context(&mut self, branch: BranchId) {
        if self.context != Some(branch) {
            self.clear();
            self.context = Some(branch);
        }
    }
    pub fn observe(&mut self, branch: BranchId, frame: &DecodedFrame) {
        self.context(branch);
        if let Ok(rows) = frame.complete::<tables::Fleets>() {
            Arc::make_mut(&mut self.fleets)
                .retain(|id| rows.binary_search_by_key(id, |row| row.id).is_ok());
        }
    }
}

pub fn base_members(frame: &DecodedFrame, viewer: u32, province: u32) -> io::Result<Vec<u64>> {
    let links = frame
        .complete::<tables::CountryLinks>()
        .map_err(|e| io::Error::other(e.to_string()))?;
    let scores = frame
        .complete::<tables::CountryGameScoreInputs>()
        .map_err(|e| io::Error::other(e.to_string()))?;
    let country = scores
        .iter()
        .find(|row| {
            links
                .binary_search_by_key(&row.country, |link| link.id)
                .ok()
                .is_some_and(|at| links[at].canonical_slot == viewer)
        })
        .ok_or_else(|| io::Error::other("viewing navy's fleet roster is absent"))?;
    if !country.navy_error.is_empty() {
        return Err(io::Error::other("viewing navy's fleet roster is unreadable"));
    }
    if country.fleets.is_empty() {
        return Ok(Vec::new());
    }
    let forces = frame
        .complete::<tables::TaskForces>()
        .map_err(|e| io::Error::other(e.to_string()))?;
    let ships = frame
        .complete::<tables::Ships>()
        .map_err(|e| io::Error::other(e.to_string()))?;
    let queue = frame
        .complete::<tables::NavalRepairQueue>()
        .map_err(|e| io::Error::other(e.to_string()))?;
    let queued: std::collections::HashSet<u64> = queue
        .iter()
        .filter(|row| row.province == province)
        .filter_map(|row| {
            ships
                .binary_search_by_key(&row.ship, |ship| ship.id)
                .ok()
                .map(|at| ships[at].task_force)
        })
        .collect();
    let viewing_fleets: std::collections::HashSet<u64> = country
        .fleets
        .iter()
        .map(|occurrence| occurrence.fleet)
        .collect();
    let mut fleet_forces: std::collections::HashMap<u64, Vec<u64>> =
        std::collections::HashMap::with_capacity(viewing_fleets.len());
    let mut contributing_fleets: std::collections::HashSet<u64> = std::collections::HashSet::new();
    for force in forces {
        if viewing_fleets.contains(&force.fleet) {
            fleet_forces.entry(force.fleet).or_default().push(force.id);
            if force.province == province || queued.contains(&force.id) {
                contributing_fleets.insert(force.fleet);
            }
        }
    }
    if contributing_fleets.is_empty() {
        return Ok(Vec::new());
    }
    let (fleet_inputs, truncated_missing) =
        match viewer_foundation::tables::rows::<tables::FleetCounterInputs>(frame)? {
            viewer_foundation::tables::Available::Complete(rows) => (rows, None),
            viewer_foundation::tables::Available::Truncated { rows, missing } => {
                (rows, Some(missing))
            }
            viewer_foundation::tables::Available::Unavailable { reason } => {
                return Err(io::Error::other(format!(
                    "fleet task-force order is unavailable: {reason}"
                )));
            }
            viewer_foundation::tables::Available::NotRecorded { mode } => {
                return Err(io::Error::other(format!(
                    "fleet task-force order is unavailable: not recorded in a {mode} recording"
                )));
            }
        };
    let mut members = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for occurrence in &country.fleets {
        if !contributing_fleets.contains(&occurrence.fleet) {
            continue;
        }
        let roster = fleet_inputs
            .binary_search_by_key(&occurrence.fleet, |row| row.fleet)
            .ok()
            .map(|at| &fleet_inputs[at])
            .ok_or_else(|| match truncated_missing {
                Some(missing) => io::Error::other(format!(
                    "fleet task-force order is unavailable: viewing navy's fleet is absent from truncated FleetCounterInputs ({missing} missing rows)"
                )),
                None => io::Error::other(
                    "fleet task-force order is unavailable: viewing navy's fleet is absent from FleetCounterInputs",
                ),
            })?;
        let listed: std::collections::HashSet<u64> = roster.task_forces.iter().copied().collect();
        if let Some(expected) = fleet_forces.get(&occurrence.fleet)
            && expected.iter().any(|id| !listed.contains(id))
        {
            return Err(io::Error::other(
                "fleet task-force order is unavailable: FleetCounterInputs is missing a task force of the viewing navy's fleet",
            ));
        }
        for &handle in &roster.task_forces {
            let force = forces
                .binary_search_by_key(&handle, |force| force.id)
                .ok()
                .map(|at| &forces[at])
                .ok_or_else(|| {
                    io::Error::other("fleet task-force order has an unresolved task-force handle")
                })?;
            if force.fleet != occurrence.fleet {
                return Err(io::Error::other(
                    "fleet task-force order is contradictory: FleetCounterInputs lists a task force belonging to another fleet",
                ));
            }
            if (force.province == province || queued.contains(&force.id)) && seen.insert(force.id) {
                members.push(force.id);
            }
        }
    }
    Ok(members)
}

pub fn mission_members(
    frame: &DecodedFrame,
    viewer: u32,
    region: u32,
    kind: u32,
) -> io::Result<Vec<u64>> {
    if kind == 0 || kind > i32::MAX as u32 {
        return Ok(Vec::new());
    }
    let links = frame
        .complete::<tables::CountryLinks>()
        .map_err(|e| io::Error::other(e.to_string()))?;
    let ledger = frame
        .complete::<tables::NavalMissionLedgers>()
        .map_err(|e| io::Error::other(e.to_string()))?;
    let forces = frame
        .complete::<tables::TaskForces>()
        .map_err(|e| io::Error::other(e.to_string()))?;
    let mut members = Vec::new();
    for row in ledger.iter().filter(|row| row.region == region) {
        let slot = links
            .binary_search_by_key(&row.owner, |link| link.id)
            .ok()
            .map(|at| links[at].canonical_slot)
            .ok_or_else(|| io::Error::other("naval mission ledger owner is unresolved"))?;
        if slot != viewer {
            continue;
        }
        for &handle in &row.task_forces {
            let force = forces
                .binary_search_by_key(&handle, |force| force.id)
                .ok()
                .map(|at| &forces[at])
                .ok_or_else(|| io::Error::other("naval mission registration has no task force"))?;
            if force.mission == kind {
                members.push(handle);
            }
        }
    }
    Ok(members)
}
