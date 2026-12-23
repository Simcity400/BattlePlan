use crate::dice::Dice;
use crate::factors::{Factor, Factors};
use crate::rules::Rules;
use crate::{ratio, scaled};
use game_base::fixed5::SCALE;

const LEAST_WEIGHT: i64 = 1_000;
const LARGEST_FLEET: i64 = 200;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Admiral {
    pub experience: i64,
    pub costs: Vec<i64>,
    pub skills: [usize; 4],
    pub grades: [Vec<Factors>; 4],
    pub weights: [i64; 4],
    pub ships: i64,
    pub task_forces: i64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Lessons {
    pub from_ships: i64,
    pub fighting: i64,
    pub lost: i64,
}

impl Admiral {
    fn attention(&self, rules: &Rules, lessons: Lessons) -> i64 {
        let most = rules.command.task_forces;
        let spread = if most > 0 && self.task_forces > most {
            SCALE - ratio((self.task_forces - most) * SCALE, most * SCALE).min(SCALE)
        } else {
            SCALE
        };
        let fleet = (self.ships - lessons.lost).max(lessons.fighting).min(LARGEST_FLEET);
        if fleet <= 0 {
            return 0;
        }
        scaled(spread, scaled(ratio(lessons.fighting * SCALE, fleet * SCALE), rules.command.gain))
    }

    pub(crate) fn learns(&mut self, rules: &Rules, lessons: Lessons, bonuses: &Factors, dice: &mut Dice) -> Option<Factors> {
        if self.costs.is_empty() {
            return None;
        }
        let hourly = scaled(bonuses[Factor::LeaderExperienceGain] + SCALE, rules.command.hourly);
        self.experience += scaled(hourly, self.attention(rules, lessons));
        let mut change = None;
        while self.costs.first().is_some_and(|&cost| cost < self.experience) {
            self.experience -= self.costs.remove(0);
            let gained = change.get_or_insert_with(Factors::default);
            for _ in 0..rules.command.picks {
                self.improves(rules, gained, dice);
            }
        }
        self.experience += scaled(lessons.from_ships, rules.command.from_ships);
        change
    }

    fn improves(&mut self, rules: &Rules, gained: &mut Factors, dice: &mut Dice) {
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
        let grades = &self.grades[skill];
        gained.add_scaled(&grades[self.skills[skill]], -SCALE);
        self.skills[skill] += 1;
        gained.add(&grades[self.skills[skill]]);
    }
}
