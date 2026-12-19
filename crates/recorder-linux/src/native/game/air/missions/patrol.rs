use super::{
    AIR_MISSION, AirMissionInputRow, Game, Recorded, Registered, Result, Rva, WING_MODIFIERS, Wing,
    air_mission, cgame_state, modifier_accumulator,
};
use crate::native::game::air::{MAXIMUM_SPEED, MISSION_REGION};
use engine_executable::modifier_keys::{AIR_ATTACK_FACTOR, AIR_DEFENCE_FACTOR};

const SPOTTING_FACTORS: Rva = Rva(0x45b3878);
const SPOTTING_DEFINITION: Rva = Rva(0x44677b0);
const DISRUPTION: usize = 0xa8;
const SURFACE_DETECTION: usize = 0x13;
const SUBMARINE_DETECTION: usize = 0x14;
const ATTACK: usize = 0x30;
const DEFENCE: usize = 0x2f;

impl Game {
    pub(super) fn spotting_mission(&self, mask: u32) -> Result<bool> {
        if !mask.is_power_of_two() || mask as i32 <= 0 {
            return Ok(false);
        }
        let address = self.site(SPOTTING_FACTORS)?;
        self.check(
            address + 0x18,
            SPOTTING_DEFINITION,
            "native air mission spotting definition mismatch",
        )?;
        let factors = self.array(address, 0, 8)?;
        let Some(factor) = factors.element(mask.trailing_zeros(), 8) else {
            return Ok(false);
        };
        Ok(self.field::<i64>(factor, 0)? != 0)
    }

    pub(super) fn patrol_inputs(
        &self,
        state: usize,
        registration: &Registered<'_>,
        body: &Wing,
        stats: Option<usize>,
        row: &mut AirMissionInputRow,
    ) -> Result<()> {
        let stat = |index: usize| {
            Recorded::Value(stats.and_then(|pointer| self.field(pointer, index * 8).ok()))
        };
        row.detection_stat_13 = stat(SURFACE_DETECTION);
        row.detection_stat_14 = stat(SUBMARINE_DETECTION);
        let mask: u32 = body.field(AIR_MISSION + air_mission::CURRENT_TYPE)?;
        if mask & 0x1f7fa == 0 {
            return Ok(());
        }
        let disruption = body.field(AIR_MISSION + DISRUPTION)?;
        row.patrol_disruption_raw = Recorded::Value(Some(disruption));
        let count = body.field::<i32>(AIR_MISSION + air_mission::EFFECTIVE_AIRCRAFTS)?;
        if disruption == 0 || mask & 0x4400 != 0 || count <= 0 {
            return Ok(());
        }
        row.patrol_attack_raw = stat(ATTACK);
        row.patrol_defence_raw = stat(DEFENCE);
        row.patrol_speed_raw = Recorded::Value(Some(body.field(MAXIMUM_SPEED)?));
        let modifiers = registration.mission - AIR_MISSION + WING_MODIFIERS;
        let raw = |key| {
            Recorded::Value(
                modifier_accumulator::lookup_requested_at(self, modifiers, key)
                    .ok()
                    .map(|entry| entry.raw),
            )
        };
        row.patrol_wing_attack_raw = raw(AIR_ATTACK_FACTOR);
        row.patrol_wing_defence_raw = raw(AIR_DEFENCE_FACTOR);
        let region = body.pointer(MISSION_REGION)?;
        let regions = self.array(state, cgame_state::STRATEGIC_REGIONS, 8)?;
        if region != 0 && self.mission_region(region, regions)? == registration.wing.mission_region
        {
            row.patrol_night_applied_raw =
                Recorded::Value(self.suspended_night(state, region).ok().flatten());
        }
        Ok(())
    }
}
