pub const PHASE_IN_PROGRESS: i32 = 4;
pub const PHASE_ENDED: i32 = 5;
pub const OUTCOME_SUCCESS: i32 = 3;
pub const OUTCOME_CRITICAL_SUCCESS: i32 = 4;

pub fn finite(raw: i64) -> bool {
    (raw as u64).wrapping_add(0x7fff_ffff_ffff_fffe) < 0xffff_ffff_ffff_fffd
}

pub fn launched(phase: i32, travelled: Option<i64>) -> bool {
    phase == PHASE_IN_PROGRESS || travelled.is_some_and(|distance| distance != 0 && finite(distance))
}

pub fn successful(outcome: i32) -> bool {
    matches!(outcome, OUTCOME_SUCCESS | OUTCOME_CRITICAL_SUCCESS)
}

pub fn succeeded(phase: i32, outcome: i32) -> bool {
    phase == PHASE_ENDED && successful(outcome)
}
