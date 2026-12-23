use crate::dice::Dice;
use crate::rules::Rules;
use crate::{ratio, scaled};
use game_base::fixed5::SCALE;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Search {
    pub enemy_detection: i64,
    pub visibility: i64,
    pub positioning: i64,
}

impl Search {
    fn exposed(&self, rules: &Rules) -> i64 {
        let lost = rules.reveal_positioning_penalty - scaled(rules.reveal_positioning_penalty, self.positioning);
        scaled(lost + SCALE, self.visibility)
    }

    fn found(rules: &Rules, detection: i64, visibility: i64, dice: &mut Dice) -> bool {
        let stealth = (rules.stealth_base - visibility).max(10_000);
        let chance = ratio(scaled(detection, rules.reveal_detection), stealth).min(SCALE);
        dice.roll() <= chance
    }

    pub fn spotted(&self, rules: &Rules, dice: &mut Dice) -> bool {
        self.enemy_detection > 0 && Self::found(rules, self.enemy_detection, self.exposed(rules), dice)
    }

    pub(crate) fn betrayed_by_torpedoes(&self, rules: &Rules, reveal_bonus: i64, dice: &mut Dice) -> bool {
        self.enemy_detection > 0
            && Self::found(
                rules,
                scaled(self.enemy_detection, rules.reveal_torpedo_firing),
                scaled(reveal_bonus + SCALE, self.exposed(rules)),
                dice,
            )
    }
}
