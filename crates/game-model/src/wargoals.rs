#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum GoalState {
    AtWar,
    Ready,
    InUse,
    Expired,
    Unknown,
}

pub fn goal_state(at_war: Option<bool>, available: bool, expires: Option<i32>, hour: i32) -> GoalState {
    let Some(at_war) = at_war else { return GoalState::Unknown };
    if at_war {
        GoalState::AtWar
    } else if expires.is_some_and(|expires| expires <= hour) {
        GoalState::Expired
    } else if available {
        GoalState::Ready
    } else {
        GoalState::InUse
    }
}

pub fn justification_paused(pay_upfront: bool, daily_cost_raw: i64, political_power_raw: Option<i64>) -> Option<bool> {
    if pay_upfront || daily_cost_raw <= 0 {
        return Some(false);
    }
    political_power_raw.map(|power| power < daily_cost_raw)
}
