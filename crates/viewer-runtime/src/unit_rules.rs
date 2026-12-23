use replay_data::rows::TaskForceCounterInputRow;

pub fn idle(path_count: u32, combat_count: u32) -> bool {
    (path_count as i32) <= 0 && (combat_count as i32) <= 0
}

pub fn mission_active(is_in_regions: u8, mission: u32, bombardment_region: u32) -> bool {
    if is_in_regions == 0 {
        return false;
    }
    match mission {
        0 | 2 | 8 => false,
        9 => bombardment_region != 0,
        1..=7 => true,
        _ => false,
    }
}

pub fn leader_directory_path(tag: &[u8], picture: &[u8]) -> Option<Vec<u8>> {
    if tag.is_empty() || picture.is_empty() {
        return None;
    }
    let mut path = LEADER_DIRECTORY.as_bytes().to_vec();
    path.extend_from_slice(tag);
    path.push(b'/');
    path.extend_from_slice(picture);
    Some(path)
}

pub const PATROL: u32 = 1;
pub(crate) const LEADER_DIRECTORY: &str = "gfx/leaders/";
pub const STANDSTILL: u32 = 0;
pub const ATTACKING: u32 = 9;
pub const DEFENDING: u32 = 10;
pub const SHIP_IN_PORT: u32 = 19;
pub const PAIRED_ONLY_GROUP: u32 = u32::MAX;

pub fn needs_regions(mission: u32) -> bool {
    matches!(mission, 1..=6 | 9)
}

pub fn effective_mission(mission: u32, detached_activity: i32, detached_mission: i32) -> u32 {
    if detached_activity == 0 {
        mission
    } else {
        detached_mission as u32
    }
}

pub fn engagement_refused(
    required_flag: u8,
    engagement_rule: i32,
    mission: u32,
    aggression: &[i64],
) -> Option<bool> {
    let refused = if required_flag != 0 {
        true
    } else {
        *aggression.get(usize::try_from(engagement_rule).ok()?)? < 1
    };
    Some(refused && matches!(mission, 2 | 3))
}

#[derive(Clone, Copy, Debug)]
pub struct NavalMember<'a> {
    pub visible: bool,
    pub own: bool,
    pub mission: u32,
    pub has_fleet: bool,
    pub inputs: Option<&'a TaskForceCounterInputRow>,
    pub fleet_regions: Option<i32>,
    pub pride: Option<bool>,
}
