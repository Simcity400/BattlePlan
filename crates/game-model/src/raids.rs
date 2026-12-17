pub use game_base::raids::instance::{
    OUTCOME_CRITICAL_SUCCESS, OUTCOME_SUCCESS, PHASE_ENDED, PHASE_IN_PROGRESS,
};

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
