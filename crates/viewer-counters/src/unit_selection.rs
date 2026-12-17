
use std::{collections::BTreeSet, sync::Arc};
use viewer_native_gui::counter_hovers::unit_hits::Hit;
use viewer_runtime::unit_handle::Unit;

use replay_data::{BranchId, rows::tables};
use replay_frame::frame::DecodedFrame;

#[derive(Default)]
pub struct Selection {
    context: Option<BranchId>,
    units: Arc<BTreeSet<Unit>>,
    ordered: Arc<Vec<Unit>>,
}

impl Selection {
    pub fn units(&self) -> &Arc<BTreeSet<Unit>> {
        &self.units
    }

    pub fn ordered_units(&self) -> &Arc<Vec<Unit>> {
        &self.ordered
    }

    pub fn clear(&mut self) -> bool {
        if self.units.is_empty() && self.ordered.is_empty() {
            return false;
        }
        self.units = Arc::default();
        self.ordered = Arc::default();
        true
    }

    pub fn click(&mut self, hit: Option<&Hit>, shift: bool) -> bool {
        let hit = hit.filter(|hit| hit.ours);
        let before = Arc::clone(&self.units);
        let before_order = Arc::clone(&self.ordered);
        if let Some(hit) = hit {
            let units = Arc::make_mut(&mut self.units);
            let ordered = Arc::make_mut(&mut self.ordered);
            if !shift {
                units.clear();
                ordered.clear();
            }
            for unit in hit.units() {
                if shift && units.remove(&unit) {
                    ordered.retain(|selected| *selected != unit);
                } else if units.insert(unit) {
                    ordered.push(unit);
                }
            }
        } else if !shift {
            self.clear();
        }
        let changed = *before != *self.units || *before_order != *self.ordered;
        if !changed {
            self.units = before;
            self.ordered = before_order;
        }
        changed
    }

    pub fn select_box(&mut self, units: impl IntoIterator<Item = Unit>, shift: bool) -> bool {
        let before = (Arc::clone(&self.units), Arc::clone(&self.ordered));
        if !shift {
            self.units = Arc::default();
            self.ordered = Arc::default();
        }
        for unit in units {
            if !self.units.contains(&unit) {
                Arc::make_mut(&mut self.units).insert(unit);
                Arc::make_mut(&mut self.ordered).push(unit);
            }
        }
        self.keep_unless_changed(before)
    }

    pub fn model_click(
        &mut self,
        picked: Unit,
        mates: &[Unit],
        ours: bool,
        shift: bool,
        theatre: &dyn Fn(Unit) -> Result<u64, &'static str>,
    ) -> (bool, Option<&'static str>) {
        let before = (Arc::clone(&self.units), Arc::clone(&self.ordered));
        if shift && self.units.contains(&picked) {
            Arc::make_mut(&mut self.units).remove(&picked);
            Arc::make_mut(&mut self.ordered).retain(|unit| *unit != picked);
            return (true, None);
        }
        if !shift {
            self.units = Arc::default();
            self.ordered = Arc::default();
        }
        let kind = |unit: &Unit| std::mem::discriminant(unit);
        let anchor = self.ordered.first().copied().unwrap_or(picked);
        let mut withheld = None;
        if ours && kind(&anchor) == kind(&picked) {
            let admitted: Result<Vec<Unit>, &'static str> = match picked {
                Unit::TaskForce(_) => Ok(mates.to_vec()),
                Unit::Division(_) | Unit::RailwayGun(_) => theatre(anchor).and_then(|home| {
                    mates.iter().filter_map(|&unit| theatre(unit).map(|at| (at == home).then_some(unit)).transpose()).collect()
                }),
            };
            match admitted {
                Ok(admitted) => {
                    for unit in admitted {
                        if !self.units.contains(&unit) {
                            Arc::make_mut(&mut self.units).insert(unit);
                            Arc::make_mut(&mut self.ordered).push(unit);
                        }
                    }
                }
                Err(why) => withheld = Some(why),
            }
        }
        (self.keep_unless_changed(before), withheld)
    }

    fn keep_unless_changed(&mut self, before: (Arc<BTreeSet<Unit>>, Arc<Vec<Unit>>)) -> bool {
        let changed = *before.0 != *self.units || *before.1 != *self.ordered;
        if !changed {
            (self.units, self.ordered) = before;
        }
        changed
    }

    pub fn context(&mut self, branch: BranchId) -> bool {
        if self.context == Some(branch) {
            return false;
        }
        self.context = Some(branch);
        self.clear()
    }

    pub fn observe(&mut self, branch: BranchId, frame: &DecodedFrame) -> bool {
        let mut changed = self.context(branch);
        if self.units.is_empty() {
            return changed;
        }
        let divisions = frame.complete::<tables::Divisions>().ok();
        let guns = frame.complete::<tables::RailwayGunCounterInputs>().ok();
        let forces = frame.complete::<tables::TaskForces>().ok();
        let present =
            |unit: &Unit| match unit {
                Unit::Division(handle) => divisions
                    .is_none_or(|rows| rows.binary_search_by_key(handle, |row| row.id).is_ok()),
                Unit::RailwayGun(handle) => {
                    guns.is_none_or(|rows| rows.binary_search_by_key(handle, |row| row.gun).is_ok())
                }
                Unit::TaskForce(handle) => forces
                    .is_none_or(|rows| rows.binary_search_by_key(handle, |row| row.id).is_ok()),
            };
        if self.units.iter().any(|unit| !present(unit)) {
            Arc::make_mut(&mut self.units).retain(present);
            Arc::make_mut(&mut self.ordered).retain(present);
            changed = true;
        }
        changed
    }
}
