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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_goal_state_puts_war_first_and_expiry_before_readiness_and_a_justification_pauses_only_when_it_cannot_pay() {
        assert_eq!(goal_state(None, true, Some(5), 10), GoalState::Unknown);
        assert_eq!(goal_state(Some(true), true, Some(5), 10), GoalState::AtWar);
        assert_eq!(goal_state(Some(false), true, Some(10), 10), GoalState::Expired);
        assert_eq!(goal_state(Some(false), true, Some(11), 10), GoalState::Ready);
        assert_eq!(goal_state(Some(false), false, None, 10), GoalState::InUse);
        assert_eq!(justification_paused(true, 50, Some(0)), Some(false));
        assert_eq!(justification_paused(false, 0, None), Some(false));
        assert_eq!(justification_paused(false, 50, Some(49)), Some(true));
        assert_eq!(justification_paused(false, 50, Some(50)), Some(false));
        assert_eq!(justification_paused(false, 50, None), None);
    }
}
