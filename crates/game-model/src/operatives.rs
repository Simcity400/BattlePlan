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
    }
}
