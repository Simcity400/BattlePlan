use std::collections::HashMap;

pub mod assignment;
pub mod compose;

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

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::sync::Arc;

    #[test]
    fn air_superiority_share_state_lead_and_composition_rules_match_game() {
        assert_eq!(view_share(0, 0), None);
        assert_eq!(view_share(-7, -3), None);
        assert_eq!(view_share(-7, 43), Some(0));
        assert_eq!(view_share(371_000, 129_000), Some(7_420));
        assert_eq!(view_share(1, 2), Some(3_333));
        assert_eq!(view_share(2, 1), Some(6_667));
        assert_eq!(view_share(i64::MAX, i64::MAX), Some(5_000));

        assert_eq!(superiority_state(0, 0), None);
        assert_eq!(superiority_state(-1, 50_000), None);
        assert_eq!(superiority_state(60_000, 40_000), Some(SuperiorityState::Contested));
        assert_eq!(superiority_state(60_001, 39_999), Some(SuperiorityState::Friendly));
        assert_eq!(superiority_state(40_000, 60_000), Some(SuperiorityState::Contested));
        assert_eq!(superiority_state(39_999, 60_001), Some(SuperiorityState::Enemy));
        assert_eq!(SuperiorityState::Friendly.label(), "Air Superiority");
        assert_eq!(SuperiorityState::Contested.label(), "Contested");
        assert_eq!(SuperiorityState::Enemy.label(), "Enemy Superiority");

        let (close_lead, close_total) = view_lead_and_total(310_000, 290_000);
        let (wide_lead, wide_total) = view_lead_and_total(870_000, 130_000);
        assert_eq!(close_total, 600_000);
        assert_eq!(wide_total, 1_000_000);
        assert!(close_lead < wide_lead);
        assert_eq!(view_lead_and_total(0, 0), (f64::INFINITY, 0));

        let pairs = [
            compose::Pair { tag: "KQA".into(), raw: 11, friendly: 310_000, enemy: 290_000 },
            compose::Pair { tag: "KQB".into(), raw: 22, friendly: 290_000, enemy: 310_000 },
        ];
        let view_cell = compose::Cell::View { side: None, leader: Some("KQA".into()), row: Some(11) };
        assert_eq!(region_lead_and_total(&view_cell, Some(&pairs)), (close_lead, 600_000));
        let sides_cell = compose::Cell::Sides(compose::SidesCell {
            parts: vec![(0, "KQA".into(), 11), (1, "KQB".into(), 22)],
            ..compose::SidesCell::default()
        });
        assert_eq!(region_lead_and_total(&sides_cell, Some(&pairs)), (20_000.0 / 600_000.0, 600_000));
        let unknown_cell = compose::Cell::Sides(compose::SidesCell {
            parts: vec![(0, "KQA".into(), 11)],
            unknown: vec![1],
            ..compose::SidesCell::default()
        });
        assert_eq!(region_lead_and_total(&unknown_cell, Some(&pairs)), (f64::INFINITY, 0));

        let big = 1_i128 << 53;
        assert_eq!(sides_lead([(0, big + 1), (1, big)]), SideLead::Leading { side: 0, share_bp: 5_000 });
        assert_eq!(sides_lead([(0, 410), (1, 410)]), SideLead::Contested);
        assert_eq!(sides_lead([]), SideLead::NoActivity);

        let present: BTreeSet<String> = ["KQA", "KQB", "KQC"].into_iter().map(String::from).collect();
        let members = [(7_u64, ["KQA", "KQB"].into_iter().map(String::from).collect())].into();
        let leaders = [(7_u64, (0_usize, "KQA"))].into();
        let sides = assignment::roster(members, &leaders, vec![("KQA".into(), "KQC".into())], &present).unwrap();
        let roster = compose::Roster::new(&sides);
        let operands = compose::Operands {
            identity_known: true,
            present: Arc::new(present),
            witnessed: ["KQA", "KQC"].into_iter().collect(),
            invalid: Default::default(),
            complete: true,
            unresolved: false,
        };
        let composed = compose::Compose::new(Some(&roster), &operands, compose::View::Sides);
        let cell = composed.cell(Some(&[
            compose::Pair { tag: "KQA".into(), raw: 11, friendly: 530_000, enemy: 170_000 },
            compose::Pair { tag: "KQB".into(), raw: 12, friendly: 210_000, enemy: 170_000 },
            compose::Pair { tag: "KQC".into(), raw: 13, friendly: 170_000, enemy: 530_000 },
        ]));
        let compose::Cell::Sides(sides_out) = cell else { panic!("expected sides cell") };
        let tags: Vec<&str> = sides_out.parts.iter().map(|(_, tag, _)| tag.as_str()).collect();
        assert_eq!(tags, ["KQA", "KQC"]);
    }
}
