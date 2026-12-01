pub const MISSIONS: usize = 18;

pub const MISSION_KEYS: [&str; MISSIONS] = [
    "AIRWING_MISSION_TYPE_AIR_SUPERIORITY",
    "AIRWING_MISSION_TYPE_CAS",
    "AIRWING_MISSION_TYPE_INTERCEPTION",
    "AIRWING_MISSION_TYPE_STRATEGIC_BOMBER",
    "AIRWING_MISSION_TYPE_NAVAL_BOMBER",
    "AIRWING_MISSION_TYPE_DROP_NUKE",
    "AIRWING_MISSION_TYPE_PARADROP",
    "AIRWING_MISSION_TYPE_NAVAL_KAMIKAZE",
    "AIRWING_MISSION_TYPE_PORT_STRIKE",
    "AIRWING_MISSION_TYPE_ATTACK_LOGISTICS",
    "AIRWING_MISSION_TYPE_AIR_SUPPLY",
    "AIRWING_MISSION_TYPE_TRAINING",
    "AIRWING_MISSION_TYPE_NAVAL_MINE_PLANTING",
    "AIRWING_MISSION_TYPE_NAVAL_MINE_SWEEPING",
    "AIRWING_MISSION_TYPE_RECON",
    "AIRWING_MISSION_TYPE_NAVAL_PATROL",
    "AIRWING_MISSION_TYPE_BARRAGE",
    "AIRWING_MISSION_TYPE_SAM",
];

pub fn mission_key(bit: usize) -> Option<&'static str> {
    MISSION_KEYS.get(bit).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn air_mission_keys_cover_all_eighteen_recorded_bits() {
        assert_eq!(MISSION_KEYS.len(), MISSIONS);
        assert_eq!(mission_key(0), Some("AIRWING_MISSION_TYPE_AIR_SUPERIORITY"));
        assert_eq!(mission_key(17), Some("AIRWING_MISSION_TYPE_SAM"));
        assert_eq!(mission_key(18), None);
    }
}
