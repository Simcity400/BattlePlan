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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_raid_is_launched_once_under_way_or_travelling_and_succeeds_only_when_ended_well() {
        assert!(launched(PHASE_IN_PROGRESS, None));
        assert!(launched(PHASE_ENDED, Some(12)));
        assert!(!launched(PHASE_ENDED, Some(0)));
        assert!(!launched(2, None));
        assert!(!launched(2, Some(i64::MAX)));
        assert!(!launched(2, Some(i64::MIN)));
        assert!(succeeded(PHASE_ENDED, OUTCOME_SUCCESS));
        assert!(succeeded(PHASE_ENDED, OUTCOME_CRITICAL_SUCCESS));
        assert!(!succeeded(PHASE_ENDED, 2));
        assert!(!succeeded(PHASE_IN_PROGRESS, OUTCOME_SUCCESS));
    }
}
