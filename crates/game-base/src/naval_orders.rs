const MISSIONS: [&str; 10] = [
    "NAVAL_MISSION_NAME_HOLD",
    "NAVAL_MISSION_NAME_PATROL",
    "NAVAL_MISSION_NAME_STRIKE_FORCE",
    "NAVAL_MISSION_NAME_CONVOY_RAIDING",
    "NAVAL_MISSION_NAME_CONVOY_ESCORT",
    "NAVAL_MISSION_NAME_MINES_PLANTING",
    "NAVAL_MISSION_NAME_MINES_SWEEPING",
    "NAVAL_MISSION_NAME_TRAINING",
    "NAVAL_MISSION_NAME_RESERVE_FLEET",
    "NAVAL_MISSION_NAME_NAVAL_INVASION_SUPPORT",
];

pub fn mission_name(mission: u32) -> Option<&'static str> {
    MISSIONS.get(usize::try_from(mission).ok()?).copied()
}

pub fn engagement_name(rule: i32) -> String {
    format!("SHIP_ENGAGEMENT_BUTTON_AGGRESSIVENESS_{}", rule.wrapping_add(1))
}
