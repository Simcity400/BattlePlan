use std::collections::HashMap;

pub mod assignment;
pub mod compose;
pub mod fuel;

pub const SCALE: i32 = 100_000;
pub const BAD_BELOW: i32 = 40_000;
pub const GOOD_ABOVE: i32 = 60_000;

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SideLead {
    Leading { side: u32, share_bp: i32 },
    Contested,
    NoActivity,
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

pub fn region_lead_and_total(cell: &compose::Cell, pairs: Option<&[compose::Pair]>) -> (f64, i64) {
    let Some(pairs) = pairs else {
        return (f64::INFINITY, 0);
    };
    let by_raw: HashMap<u32, &compose::Pair> = pairs.iter().map(|pair| (pair.raw, pair)).collect();
    match cell {
        compose::Cell::View { row: Some(raw), .. } => {
            let Some(pair) = by_raw.get(raw) else {
                return (f64::INFINITY, 0);
            };
            view_lead_and_total(pair.friendly, pair.enemy)
        }
        compose::Cell::Sides(cell) if cell.unknown.is_empty() => {
            let mut scores = Vec::with_capacity(cell.parts.len());
            for (_, _, raw) in &cell.parts {
                let Some(pair) = by_raw.get(raw) else {
                    return (f64::INFINITY, 0);
                };
                scores.push(pair.friendly);
            }
            sides_lead_and_total(scores)
        }
        _ => (f64::INFINITY, 0),
    }
}

pub fn sides_lead(parts: impl IntoIterator<Item = (u32, i128)>) -> SideLead {
    let mut total: i128 = 0;
    let mut best: Option<(u32, i128)> = None;
    for (side, raw) in parts {
        let score = raw.max(0);
        total += score;
        if best.is_none_or(|(_, top)| score > top) {
            best = Some((side, score));
        }
    }
    match best {
        Some((side, score)) if total > 0 && score * 2 > total => SideLead::Leading { side, share_bp: ((score * 10_000 + total / 2) / total) as i32 },
        _ if total > 0 => SideLead::Contested,
        _ => SideLead::NoActivity,
    }
}
