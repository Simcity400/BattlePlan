use crate::dice::Dice;
use crate::factors::{Factor, Factors};
use crate::rules::Rules;
use crate::{ratio, scaled};
use game_base::fixed5::SCALE;

const LEAST_WEIGHT: i64 = 1_000;
const LARGEST_FLEET: i64 = 200;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Admiral {
    pub level: i32,
    pub effect: Factors,
    pub gained: Factors,
    pub experience: i64,
    pub costs: Vec<i64>,
    pub skills: [usize; 4],
    pub grades: [Vec<Factors>; 4],
    pub weights: [i64; 4],
    pub ships: i64,
    pub task_forces: i64,
    pub rests: i32,
}

pub fn attended(rules: &Rules, task_forces: i64) -> i64 {
    let most = rules.command.task_forces;
    if most > 0 && task_forces > most {
        SCALE - ratio((task_forces - most) * SCALE, most * SCALE).min(SCALE)
    } else {
        SCALE
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Lessons {
    pub from_ships: i64,
    pub fighting: i64,
    pub lost: i64,
}

impl Admiral {
    fn attention(&self, rules: &Rules, lessons: Lessons) -> i64 {
        let fleet = (self.ships - lessons.lost).max(lessons.fighting).min(LARGEST_FLEET);
        if fleet <= 0 {
            return 0;
        }
        scaled(attended(rules, self.task_forces), scaled(ratio(lessons.fighting * SCALE, fleet * SCALE), rules.command.gain))
    }

    pub(crate) fn learns(&mut self, rules: &Rules, lessons: Lessons, country: &Factors, dice: &mut Dice) {
        if self.costs.is_empty() {
            return;
        }
        let bonus = country[Factor::LeaderExperienceGain] + self.effect[Factor::LeaderExperienceGain];
        let hourly = scaled(bonus + SCALE, rules.command.hourly);
        self.experience += scaled(hourly, self.attention(rules, lessons));
        while self.costs.first().is_some_and(|&cost| cost < self.experience) {
            self.experience -= self.costs.remove(0);
            self.level += 1;
            for _ in 0..rules.command.picks {
                self.improves(rules, dice);
            }
        }
        self.experience += scaled(lessons.from_ships, rules.command.from_ships);
    }

    fn improves(&mut self, rules: &Rules, dice: &mut Dice) {
        let open = [0, 1, 2, 3].map(|skill: usize| {
            let weight = (rules.command.weights.get(skill).copied().unwrap_or(0) + self.weights[skill]).max(LEAST_WEIGHT);
            if self.skills[skill] + 1 < self.grades[skill].len() { weight } else { 0 }
        });
        let total: i64 = open.iter().sum();
        if total <= 0 {
            return;
        }
        let drawn = scaled(dice.roll(), total);
        let mut passed = 0;
        let picked = open.iter().position(|weight| {
            passed += weight;
            *weight > 0 && drawn <= passed
        });
        let Some(skill) = picked else { return };
        let (was, now) = (self.grades[skill][self.skills[skill]], self.grades[skill][self.skills[skill] + 1]);
        self.skills[skill] += 1;
        let share = attended(rules, self.task_forces);
        for held in [&mut self.effect, &mut self.gained] {
            held.add_scaled(&was, -share);
            held.add_scaled(&now, share);
        }
    }
}
