use crate::calendar::{DAYS_PER_YEAR, HOUR_EPOCH, HOURS_PER_DAY};

pub const ACTIVE_ROSTER: u8 = 0;

pub const CAPTURED: u32 = 0;
pub const COOLDOWN: u32 = 1;
pub const DISBANDED: u32 = 2;
pub const MISSION: u32 = 3;
pub const OPERATION: u32 = 4;
pub const KILLED: u32 = 5;

pub const COUNTER_INTELLIGENCE: u32 = 3;

pub const OPERATIVE_CATEGORY: i32 = 3;
pub const OPERATIVE_ROLE: u32 = 4;

pub const NULL_CAPTURE_HOUR: i32 = HOUR_EPOCH + DAYS_PER_YEAR * HOURS_PER_DAY;

pub fn capture_progress(captured_hour: i32, now: i32, duration: i32) -> (i32, f32) {
    let captured_day = captured_hour.wrapping_sub(HOUR_EPOCH) / HOURS_PER_DAY;
    let now_day = now.wrapping_sub(HOUR_EPOCH) / HOURS_PER_DAY;
    let remaining = captured_day.wrapping_sub(now_day).wrapping_add(duration);
    let elapsed = now_day.wrapping_sub(captured_day).max(0);
    let denominator = elapsed.wrapping_add(remaining).max(1);
    (remaining, elapsed as f32 / denominator as f32)
}

pub fn cooldown_remaining(kind: u32, end: i32, now: i32) -> i32 {
    if kind == 0 {
        return 0;
    }
    let end = end.wrapping_sub(HOUR_EPOCH);
    let now = now.wrapping_sub(HOUR_EPOCH);
    end.wrapping_add(23_i32.wrapping_sub(now)) / HOURS_PER_DAY
}

pub fn skill_progress(experience_raw: i64, cost: i32) -> i64 {
    let denominator = i64::from(cost) * 100_000;
    if denominator != 0 && (experience_raw as u64).wrapping_add(0x7fff_ffff_ffff_fffe) < 0xffff_ffff_ffff_fffd {
        experience_raw.wrapping_mul(100_000) / denominator
    } else {
        0xffff_ffff
    }
}

pub fn terminal(assignment: u32) -> bool {
    matches!(assignment, DISBANDED | KILLED)
}

pub fn working(roster_kind: u8, assignment: u32, action_variant: Option<u32>, operation: Option<u64>) -> bool {
    if roster_kind != ACTIVE_ROSTER || assignment == CAPTURED {
        return false;
    }
    match assignment {
        MISSION => action_variant.is_some_and(|variant| variant != 0),
        OPERATION => operation.is_some_and(|operation| operation != 0),
        _ => false,
    }
}

pub fn counts_at_home(assignment: u32, action_variant: Option<u32>) -> bool {
    assignment == MISSION && action_variant == Some(COUNTER_INTELLIGENCE)
}

pub fn mission_key(variant: u32) -> Option<&'static str> {
    Some(match variant {
        0 => "OPERATIVE_MISSION_NO_MISSION",
        1 => "OPERATIVE_MISSION_BUILD_INTEL_NETWORK",
        2 => "OPERATIVE_MISSION_QUIET_INTEL_NETWORK",
        3 => "OPERATIVE_MISSION_COUNTER_INTELLIGENCE",
        4 => "OPERATIVE_MISSION_ROOT_OUT_RESISTANCE",
        5 => "OPERATIVE_MISSION_BOOST_IDEOLOGY",
        6 => "OPERATIVE_MISSION_CONTROL_TRADE",
        7 => "OPERATIVE_MISSION_DIPLOMATIC_PRESSURE",
        8 => "OPERATIVE_MISSION_PROPAGANDA",
        _ => return None,
    })
}

pub fn cooldown_key(kind: u32) -> Option<&'static str> {
    match kind {
        2 => Some("OPERATIVE_HARMED_IN_MISSION"),
        3 => Some("OPERATIVE_FORCED_INTO_HIDING"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_operative_works_abroad_only_on_a_chosen_mission_or_a_named_operation() {
        assert!(working(ACTIVE_ROSTER, MISSION, Some(1), None));
        assert!(!working(ACTIVE_ROSTER, MISSION, Some(0), None));
        assert!(!working(ACTIVE_ROSTER, MISSION, None, None));
        assert!(working(ACTIVE_ROSTER, OPERATION, None, Some(9)));
        assert!(!working(ACTIVE_ROSTER, OPERATION, None, Some(0)));
        assert!(!working(ACTIVE_ROSTER, OPERATION, None, None));
        assert!(!working(1, MISSION, Some(1), None));
        assert!(!working(ACTIVE_ROSTER, CAPTURED, Some(1), Some(9)));
        assert!(!working(ACTIVE_ROSTER, COOLDOWN, Some(1), Some(9)));
        assert!(counts_at_home(MISSION, Some(COUNTER_INTELLIGENCE)));
        assert!(!counts_at_home(OPERATION, Some(COUNTER_INTELLIGENCE)));
        assert!(terminal(DISBANDED) && terminal(KILLED) && !terminal(COOLDOWN));
        assert_eq!(mission_key(9), None);
        assert_eq!(cooldown_key(1), None);
        assert_eq!(NULL_CAPTURE_HOUR, 43_808_760);
        let (remaining, progress) = capture_progress(HOUR_EPOCH + 240, HOUR_EPOCH + 480, 47);
        assert_eq!(remaining, 37);
        assert!((progress - (10.0 / 47.0)).abs() < 1e-6);
        assert_eq!(cooldown_remaining(2, HOUR_EPOCH + 60, HOUR_EPOCH), 3);
        assert_eq!(cooldown_remaining(0, HOUR_EPOCH + 60, HOUR_EPOCH), 0);
        assert_eq!(skill_progress(7_500_000, 300), 25_000);
        assert_eq!(skill_progress(7_500_000, 0), 0xffff_ffff);
    }
}
