use replay_data::{BranchId, rows::tables};
use replay_frame::frame::DecodedFrame;
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    sync::Arc,
};

#[derive(Default)]
pub struct Selection {
    context: Option<BranchId>,
    wings: Arc<Vec<u64>>,
    bases: Arc<Vec<u64>>,
}

#[derive(Clone)]
pub struct BaseTarget {
    base: u64,
    members: Vec<u64>,
    occupied: bool,
}

impl Selection {
    pub fn wings(&self) -> &Arc<Vec<u64>> {
        &self.wings
    }

    pub fn bases(&self) -> &Arc<Vec<u64>> {
        &self.bases
    }

    pub fn mission_click(
        &mut self,
        frame: &DecodedFrame,
        members: &[u64],
        shift: bool,
    ) -> io::Result<bool> {
        let wings = frame
            .complete::<tables::AirWings>()
            .map_err(|error| io::Error::other(error.to_string()))?;
        let witnesses = frame
            .complete::<tables::AirReferenceWitnesses>()
            .map_err(|error| io::Error::other(error.to_string()))?;
        let before = Arc::clone(&self.wings);
        let changed = self.click(members, shift);
        let mut bases_changed = false;
        let bases = Arc::make_mut(&mut self.bases);
        for &handle in self.wings.iter() {
            if shift && before.contains(&handle) {
                continue;
            }
            if let Ok(at) = wings.binary_search_by_key(&handle, |wing| wing.id) {
                let base = wings[at].air_base;
                if base != 0
                    && witnesses
                        .binary_search_by_key(&base, |row| row.handle)
                        .ok()
                        .is_some_and(|at| witnesses[at].base_kind.is_some())
                    && !bases.contains(&base)
                {
                    bases.push(base);
                    bases_changed = true;
                }
            }
        }
        Ok(changed || bases_changed)
    }

    pub fn clear_bases(&mut self) -> bool {
        if self.bases.is_empty() {
            return false;
        }
        self.bases = Arc::default();
        true
    }

    pub fn grid_click(
        &mut self,
        frame: &DecodedFrame,
        members: &[u64],
        shift: bool,
    ) -> io::Result<bool> {
        let wings = frame.complete::<tables::AirWings>().map_err(unavailable)?;
        let witnesses = frame
            .complete::<tables::AirReferenceWitnesses>()
            .map_err(unavailable)?;
        let live: Vec<_> = members
            .iter()
            .filter_map(|handle| {
                let at = wings.binary_search_by_key(handle, |wing| wing.id).ok()?;
                Some((*handle, wings[at].air_base))
            })
            .collect();
        if live.is_empty() {
            return Ok(false);
        }
        let before = (Arc::clone(&self.wings), Arc::clone(&self.bases));
        if !shift {
            self.clear();
        }
        for (handle, base) in live {
            let selected = Arc::make_mut(&mut self.wings);
            if let Some(at) = selected.iter().position(|&selected| selected == handle) {
                selected.remove(at);
            } else {
                selected.push(handle);
                if base != 0
                    && witnesses
                        .binary_search_by_key(&base, |row| row.handle)
                        .ok()
                        .is_some_and(|at| witnesses[at].base_kind.is_some())
                {
                    let bases = Arc::make_mut(&mut self.bases);
                    if !bases.contains(&base) {
                        bases.push(base);
                    }
                }
            }
        }
        Ok(*before.0 != *self.wings || *before.1 != *self.bases)
    }

    pub fn box_click(
        &mut self,
        frame: &DecodedFrame,
        members: &[u64],
        shift: bool,
    ) -> io::Result<bool> {
        let wings = frame.complete::<tables::AirWings>().map_err(unavailable)?;
        let witnesses = frame
            .complete::<tables::AirReferenceWitnesses>()
            .map_err(unavailable)?;
        let before = (Arc::clone(&self.wings), Arc::clone(&self.bases));
        if !shift {
            self.clear();
        }
        for &handle in members {
            let Ok(at) = wings.binary_search_by_key(&handle, |wing| wing.id) else {
                continue;
            };
            if self.wings.contains(&handle) {
                continue;
            }
            Arc::make_mut(&mut self.wings).push(handle);
            let base = wings[at].air_base;
            if base != 0
                && witnesses
                    .binary_search_by_key(&base, |row| row.handle)
                    .ok()
                    .is_some_and(|at| witnesses[at].base_kind.is_some())
                && !self.bases.contains(&base)
            {
                Arc::make_mut(&mut self.bases).push(base);
            }
        }
        if *before.0 == *self.wings && *before.1 == *self.bases {
            (self.wings, self.bases) = before;
            return Ok(false);
        }
        Ok(true)
    }

    pub fn base_click(
        &mut self,
        frame: &DecodedFrame,
        target: BaseTarget,
        shift: bool,
    ) -> io::Result<bool> {
        let BaseTarget {
            base,
            members,
            occupied,
        } = target;
        let wings = frame.complete::<tables::AirWings>().map_err(unavailable)?;
        let members: Vec<_> = members
            .into_iter()
            .map(|handle| {
                let at = wings
                    .binary_search_by_key(&handle, |wing| wing.id)
                    .map_err(|_| io::Error::other("registered air-base wing is absent"))?;
                Ok((handle, wings[at].air_base))
            })
            .collect::<io::Result<_>>()?;
        let before = (Arc::clone(&self.wings), Arc::clone(&self.bases));
        if !shift {
            self.clear();
        }
        if !occupied {
            let bases = Arc::make_mut(&mut self.bases);
            if !bases.contains(&base) {
                bases.push(base);
            }
        }
        let mut selected: BTreeSet<_> = self.wings.iter().copied().collect();
        for (handle, pool_base) in members {
            if selected.insert(handle) {
                Arc::make_mut(&mut self.wings).push(handle);
                let bases = Arc::make_mut(&mut self.bases);
                if pool_base != 0 && !bases.contains(&pool_base) {
                    bases.push(pool_base);
                }
            }
        }
        Ok(*before.0 != *self.wings || *before.1 != *self.bases)
    }

    pub fn clear(&mut self) -> bool {
        if self.wings.is_empty() && self.bases.is_empty() {
            return false;
        }
        self.wings = Arc::default();
        self.bases = Arc::default();
        true
    }

    pub fn click(&mut self, members: &[u64], shift: bool) -> bool {
        let before = Arc::clone(&self.wings);
        let wings = Arc::make_mut(&mut self.wings);
        let mut present: BTreeSet<_> = wings.iter().copied().collect();
        if shift && !wings.is_empty() && members.iter().all(|wing| present.contains(wing)) {
            let removed: BTreeSet<_> = members.iter().copied().collect();
            wings.retain(|wing| !removed.contains(wing));
        } else {
            if !shift {
                wings.clear();
                present.clear();
            }
            for &wing in members {
                if present.insert(wing) {
                    wings.push(wing);
                }
            }
        }
        if *before == *self.wings {
            self.wings = before;
            false
        } else {
            true
        }
    }

    pub fn context(&mut self, branch: BranchId) {
        if self.context != Some(branch) {
            self.clear();
            self.context = Some(branch);
        }
    }

    pub fn observe(
        &mut self,
        branch: BranchId,
        viewer: u32,
        frame: &DecodedFrame,
    ) {
        self.context(branch);
        if let Ok(rows) = frame.complete::<tables::AirWings>() {
            Arc::make_mut(&mut self.wings)
                .retain(|wing| rows.binary_search_by_key(wing, |row| row.id).is_ok());
        }
        if let Ok(rows) = frame.complete::<tables::AirBaseRegistrations>() {
            Arc::make_mut(&mut self.bases).retain(|base| {
                rows.binary_search_by_key(&(*base, viewer), |row| (row.base, row.slot))
                    .is_ok()
            });
        }
    }
}

fn unavailable(error: impl std::fmt::Display) -> io::Error {
    io::Error::other(error.to_string())
}

pub fn base_target(
    frame: &DecodedFrame,
    viewer: u32,
    province: u32,
    kind: i32,
) -> io::Result<Option<BaseTarget>> {
    let provinces = frame.complete::<tables::Provinces>().map_err(unavailable)?;
    let state = provinces
        .binary_search_by_key(&province, |row| row.id)
        .map(|at| provinces[at].state)
        .map_err(|_| io::Error::other("clicked air-base province is absent"))?;
    let flags = frame
        .complete::<tables::StateFlags>()
        .map_err(unavailable)?;
    if flags
        .binary_search_by_key(&state, |row| row.state)
        .ok()
        .is_some_and(|at| flags[at].demilitarized != 0)
    {
        return Ok(None);
    }
    let bases = frame.complete::<tables::AirBases>().map_err(unavailable)?;
    let mut bases = bases
        .iter()
        .filter(|base| base.state == Some(state) && base.kind == kind);
    let Some(base) = bases.next() else {
        return Ok(None);
    };
    if bases.next().is_some() {
        return Err(io::Error::other(
            "clicked state has multiple air bases of the same kind",
        ));
    }
    let registrations = frame
        .complete::<tables::AirBaseRegistrations>()
        .map_err(unavailable)?;
    let Some(row) = registrations
        .binary_search_by_key(&(base.id, viewer), |row| (row.base, row.slot))
        .ok()
        .map(|at| &registrations[at])
        .filter(|row| row.capacity_raw > 0)
    else {
        return Ok(None);
    };
    let wings = frame.complete::<tables::AirWings>().map_err(unavailable)?;
    let mut occupied = false;
    for handle in &row.wings {
        let at = wings
            .binary_search_by_key(handle, |wing| wing.id)
            .map_err(|_| io::Error::other("registered air-base wing is absent"))?;
        occupied |= wings[at].planes > 0;
    }
    Ok(Some(BaseTarget {
        base: base.id,
        members: row.wings.clone(),
        occupied,
    }))
}

pub fn mission_members(
    frame: &DecodedFrame,
    viewer: u32,
    region: u32,
    mission: usize,
) -> io::Result<Vec<u64>> {
    if mission >= 18 {
        return Err(io::Error::other(
            "air mission kind is outside the native enumeration",
        ));
    }
    let wings = frame
        .complete::<tables::AirWings>()
        .map_err(|error| io::Error::other(error.to_string()))?;
    let links = frame
        .complete::<tables::CountryLinks>()
        .map_err(|error| io::Error::other(error.to_string()))?;
    let registrations = frame
        .complete::<tables::AirRegionalMissions>()
        .map_err(|error| io::Error::other(error.to_string()))?;
    let wings: BTreeMap<_, _> = wings.iter().map(|wing| (wing.id, wing)).collect();
    let links: BTreeMap<_, _> = links
        .iter()
        .map(|link| (link.id, link.canonical_slot))
        .collect();
    let mut members = Vec::new();
    for row in registrations {
        let wing = wings
            .get(&row.wing)
            .ok_or_else(|| io::Error::other("registered air wing is absent"))?;
        if links.get(&wing.owner) == Some(&viewer)
            && wing.mission_region == Some(region)
            && wing.mission_mask & (1 << mission) != 0
        {
            members.push((row.ordinal, row.wing));
        }
    }
    members.sort_by_key(|(ordinal, _)| *ordinal);
    Ok(members.into_iter().map(|(_, wing)| wing).collect())
}
