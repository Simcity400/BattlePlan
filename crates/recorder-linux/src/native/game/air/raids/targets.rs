use super::{Block, Game, Result, Rva, TableRows};
use crate::native::game::{
    BUILDING, BUILDING_STATUS, PROVINCE, STATE, air::STATE_ID, buildings::OWNER, read_blocks,
};
use engine_native::{
    cbuilding,
    cprovince::{self, buildings},
    craid_target as target, creference_registry,
};
use engine_native_memory::{Memory, cpdx_array::Array};
use engine_raid_inputs::raid_target_statuses as status;
use replay_data::rows::{RaidScope, RaidTargetStatusRow};

const ARMY_LEADER: Rva = Rva(0x43eb9a8);
const CAPTOR_COUNTRY: usize = 0xf5c;

impl Game {
    pub(super) fn raid_target_statuses(&self, system: usize) -> Result<TableRows> {
        let targets = self.pointers(system, status::TARGETS)?;
        let mut rows = Vec::with_capacity(targets.len());
        read_blocks::<{ status::DETECTED + 16 }>(self.pid, &targets, |ordinal, _, body| {
            let valid = body.field(status::VALID)?;
            if valid > 1 {
                return Err("invalid native raid target valid flag");
            }
            let bytes = Array::from_header(body.field(status::DETECTED)?, 1)
                .ok_or("invalid native raid detection array")?;
            let mut detected = vec![0; bytes.count as usize];
            if !detected.is_empty() && !self.copy(bytes.data, &mut detected) {
                return Err("unreadable native raid target detection");
            }
            rows.push(RaidTargetStatusRow {
                ordinal: ordinal as u32,
                valid,
                scope: self.raid_scope(&body, status::SCOPE)?,
                detected,
            });
            Ok(())
        })?;
        Ok(TableRows::RaidTargetStatuses(rows))
    }

    pub(super) fn raid_province(&self, pointer: usize) -> Result<u32> {
        if pointer == 0 {
            return Ok(0);
        }
        self.check(pointer, PROVINCE, "invalid native raid province")?;
        self.field(pointer, cprovince::ID)
    }

    pub(super) fn raid_scope<const N: usize>(
        &self,
        body: &Block<N>,
        offset: usize,
    ) -> Result<RaidScope> {
        let building = body.pointer(offset + target::BUILDING)?;
        let state = body.pointer(offset + target::STATE_ARM)?;
        let mut scope = RaidScope {
            province: self.raid_province(body.pointer(offset + target::PROVINCE_ARM)?)?,
            leader_province: self
                .raid_province(body.pointer(offset + target::LEADER_PROVINCE_ARM)?)?,
            leader_reference: body.field(offset + target::LEADER_REFERENCE)?,
            ..Default::default()
        };
        if state != 0 {
            self.check(state, STATE, "invalid native raid target state")?;
            scope.state = self.field(state, STATE_ID)?;
        }
        if building != 0 {
            let building = Block::<{ OWNER + 8 }>::read(self, building)?;
            if building.pointer(0)? != self.site(BUILDING)? {
                return Err("invalid native raid target building");
            }
            let status = Block::<{ buildings::COUNTRY + 4 }>::read(self, building.pointer(OWNER)?)?;
            if status.pointer(0)? != self.site(BUILDING_STATUS)? {
                return Err("invalid native raid target building status");
            }
            scope.building_type = building.field(cbuilding::TYPE_ID)?;
            scope.building_location = status.field(buildings::ID)?;
            scope.building_country = status.field(buildings::COUNTRY)?;
            scope.building_flags = status.field(buildings::FLAGS)?;
        }
        if target::reads_leader(building != 0, scope.province, scope.state)
            && let Some(leader) =
                creference_registry::resolve_linux(self, &self.image, scope.leader_reference)?
        {
            self.check(leader, ARMY_LEADER, "invalid native raid target leader")?;
            scope.leader_country = Some(self.field(leader, CAPTOR_COUNTRY)?);
        }
        Ok(scope)
    }
}
