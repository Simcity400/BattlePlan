use super::{Block, Game, Result, Rva, TableRows};
use crate::native::game::{
    BUILDING, BUILDING_STATUS, PROVINCE, STATE, air::STATE_ID, buildings::OWNER, read_blocks,
};
use engine_native::{
    cbuilding,
    cprovince::{self, buildings},
    craid_target as target, creference_registry, cstate,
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
        let scope = target::row_from_arms_located(
            self,
            &body.field(offset)?,
            OWNER,
            STATE_ID,
            |site| {
                self.image.at(match site {
                    cbuilding::VTABLE_RVA => BUILDING,
                    buildings::VTABLE_RVA => BUILDING_STATUS,
                    cprovince::VTABLE_RVA => PROVINCE,
                    cstate::VTABLE_RVA => STATE,
                    _ => return None,
                })
            },
            |handle| self.raid_captor(handle).map_err(|_| ()),
        )?;
        if scope.leader_refused {
            return Err("native raid target captor unavailable");
        }
        Ok(RaidScope {
            province: scope.province,
            leader_province: scope.leader_province,
            state: scope.state,
            building_type: scope.building_type,
            building_location: scope.building_location,
            building_country: scope.building_country,
            building_flags: scope.building_flags,
            leader_reference: scope.leader_reference,
            leader_country: scope.leader_country,
        })
    }

    fn raid_captor(&self, handle: u64) -> Result<Option<i32>> {
        let Some(leader) = creference_registry::resolve_linux(self, &self.image, handle)? else {
            return Ok(None);
        };
        self.check(leader, ARMY_LEADER, "invalid native raid target leader")?;
        self.field(leader, CAPTOR_COUNTRY).map(Some)
    }
}
