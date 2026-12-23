
pub mod assignment;
pub mod compose;

pub const SCALE: i32 = 100_000;
pub(crate) const BAD_BELOW: i32 = 40_000;
pub(crate) const GOOD_ABOVE: i32 = 60_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SuperiorityState {
    Friendly,
    Contested,
    Enemy,
}

impl SuperiorityState {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Friendly => "Air Superiority",
            Self::Contested => "Contested",
            Self::Enemy => "Enemy Superiority",
        }
    }
}

pub fn view_share(friendly: i64, enemy: i64) -> Option<i32> {
    let f = i128::from(friendly).max(0);
    let total = f + i128::from(enemy).max(0);
    (total > 0).then(|| ((f * 10_000 + total / 2) / total) as i32)
}

pub fn superiority_state(friendly: i64, enemy: i64) -> Option<SuperiorityState> {
    if friendly < 0 || enemy < 0 {
        return None;
    }
    let total = i128::from(friendly) + i128::from(enemy);
    if total == 0 {
        return None;
    }
    let ratio = (i128::from(friendly) * i128::from(SCALE)) / total;
    Some(if ratio > i128::from(GOOD_ABOVE) {
        SuperiorityState::Friendly
    } else if ratio < i128::from(BAD_BELOW) {
        SuperiorityState::Enemy
    } else {
        SuperiorityState::Contested
    })
}

pub fn view_lead_and_total(friendly: i64, enemy: i64) -> (f64, i64) {
    let friendly = friendly.max(0);
    let enemy = enemy.max(0);
    let total = friendly.saturating_add(enemy);
    if total <= 0 {
        return (f64::INFINITY, 0);
    }
    ((friendly - enemy).abs() as f64 / total as f64, total)
}

pub fn sides_lead_and_total(scores: impl IntoIterator<Item = i64>) -> (f64, i64) {
    let mut total: i64 = 0;
    let mut first: i64 = 0;
    let mut second: i64 = 0;
    for score in scores {
        let score = score.max(0);
        if score <= 0 {
            continue;
        }
        total = total.saturating_add(score);
        if score > first {
            second = first;
            first = score;
        } else if score > second {
            second = score;
        }
    }
    if total <= 0 {
        return (f64::INFINITY, 0);
    }
    ((first - second) as f64 / total as f64, total)
}
