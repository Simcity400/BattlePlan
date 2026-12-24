use super::{Columns, Roster, rows};
use replay_data::rows::TableId;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
use viewer_layer_core::playhead_host::mirror::{Cell, Mirror, Mirrors};
use viewer_runtime::unit_rules::mission_active;
use viewer_unit_history::unit_history::naval_patrol::{Mission, Sources, Waters};
use viewer_unit_models::unit_models::{ModelReport, patrol};

#[derive(Default)]
pub(super) struct Patrols {
    missions: BTreeMap<u32, Vec<(u64, i32)>>,
    near: BTreeSet<u32>,
    rosters: BTreeMap<u64, Arc<Roster>>,
    stale: BTreeSet<u64>,
    given: BTreeMap<u32, Vec<Mission>>,
    pub staged: Option<Sources>,
    pub report: ModelReport,
}

impl Patrols {
    pub fn read(&mut self, mirrors: &Mirrors, columns: &Columns, ours: u32) {
        self.missions = Self::missions(mirrors, columns, ours).unwrap_or_default();
        let patrolling: BTreeSet<u64> = self.missions.values().flatten().map(|&(force, _)| force).collect();
        self.rosters.retain(|force, _| patrolling.contains(force));
        self.stale.retain(|force| patrolling.contains(force));
    }

    fn missions(mirrors: &Mirrors, columns: &Columns, ours: u32) -> Option<BTreeMap<u32, Vec<(u64, i32)>>> {
        let table = |table| rows(mirrors.get(table));
        let (ledgers, forces, inputs) = (table(TableId::NavalMissionLedgers)?, table(TableId::TaskForces)?, table(TableId::TaskForceCounterInputs)?);
        let links = mirrors.get(TableId::CountryLinks)?;
        let active = |id: u64| {
            let (force, input) = (forces.slot(u128::from(id))?, inputs.slot(u128::from(id))?);
            let mission = forces.number(columns.mission, force).value()?;
            let bombarded = inputs.number(columns.bombardment_region, input).value().unwrap_or(0);
            mission_active(inputs.number(columns.is_in_regions, input).value()?, mission, bombarded)
                .then_some((id, inputs.number(columns.mission_regions, input).value().unwrap_or(0)))
        };
        let owned = |owner: u32| links.slot(u128::from(owner)).and_then(|slot| links.number(columns.link_slot, slot).value()) == Some(ours);
        let ledger = |ledgers: &Mirror, slot: u32| {
            let key = ledgers.key(slot).filter(|key| owned((key >> 32) as u32))?;
            let Cell::Value(bytes) = ledgers.list(columns.ledger_forces, slot) else { return None };
            let missions: Vec<_> = bytes.chunks_exact(8).filter_map(|id| active(u64::from_le_bytes(id.try_into().ok()?))).collect();
            (!missions.is_empty()).then_some((key as u32, missions))
        };
        Some(ledgers.rows().filter_map(|slot| ledger(ledgers, slot)).collect())
    }

    pub fn admit(&mut self, waters: &Waters, nears: impl Fn(u32) -> bool) {
        self.near = self.missions.keys().copied().filter(|&region| waters.provinces(region).iter().any(|&province| nears(province))).collect();
    }

    pub fn clear(&mut self) {
        (self.missions, self.near, self.rosters, self.stale) = Default::default();
    }

    fn near(&self) -> impl Iterator<Item = (u32, &Vec<(u64, i32)>)> {
        self.near.iter().filter_map(|region| Some((*region, self.missions.get(region)?)))
    }

    pub fn forces(&self) -> Vec<u64> {
        self.near().flat_map(|(_, missions)| missions).map(|&(force, _)| force).collect()
    }

    pub fn owed(&self) -> bool {
        self.near().flat_map(|(_, missions)| missions).any(|(force, _)| self.stale.contains(force) || !self.rosters.contains_key(force))
    }

    pub fn doubt(&mut self, force: u64) {
        self.stale.insert(force);
    }

    pub fn doubt_all(&mut self) {
        self.stale.extend(self.rosters.keys());
    }

    pub fn take(&mut self, force: u64, roster: &Arc<Roster>) {
        self.stale.remove(&force);
        self.rosters.insert(force, Arc::clone(roster));
    }

    pub fn stage(&mut self, waters: &Arc<Waters>) -> bool {
        let mut report = ModelReport::default();
        let mut regions = BTreeMap::new();
        for (region, missions) in self.near() {
            let missions: Vec<Mission> = missions.iter().filter_map(|&(force, regions)| patrol(force, regions, self.rosters.get(&force)?.as_ref().as_ref()?, &mut report)).collect();
            if !missions.is_empty() {
                regions.insert(region, missions);
            }
        }
        if regions == self.given {
            return false;
        }
        (self.given, self.report) = (regions.clone(), report);
        self.staged = Some(Sources { waters: Arc::clone(waters), regions });
        true
    }
}
