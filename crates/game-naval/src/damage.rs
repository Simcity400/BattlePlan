use crate::dice::Dice;
use crate::rules::Rules;
use crate::{ratio, rounded, scaled};
use game_base::fixed5::SCALE;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Blow {
    pub strength: i64,
    pub organisation: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub key: String,
    pub weight: i64,
    pub limit: Option<u32>,
    pub hits: u32,
    pub strength_factor: i64,
    pub strength_loss: i64,
    pub organisation_factor: i64,
    pub organisation_loss: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hull {
    pub strength: i64,
    pub maximum_strength: i64,
    pub organisation: i64,
    pub maximum_organisation: i64,
    pub reliability: i64,
    pub part_vulnerability: i64,
    pub experience: i64,
    pub crew: i32,
    pub full_crew: i32,
    pub crew_loss_bonus: i64,
    pub parts: Vec<Part>,
}

impl Hull {
    fn full_strength(&self) -> i64 {
        self.maximum_strength.max(100)
    }

    pub fn strength_ratio(&self) -> i64 {
        ratio(self.strength, self.full_strength())
    }

    pub const fn sunk(&self) -> bool {
        self.strength <= 0
    }

    pub(crate) fn sails(&mut self, gained: i64, cost: i64, least: i64) {
        let organisation = self.organisation + gained;
        let spare = (organisation - scaled(self.maximum_organisation, least)).max(0);
        self.organisation = (organisation - cost.min(spare)).clamp(0, self.maximum_organisation);
    }

    pub(crate) fn rebuilt(&mut self, strength: i64, reliability: i64, organisation: i64) {
        let (before, after) = (self.full_strength(), strength.max(100));
        if before != after {
            self.strength = ratio(scaled(after, self.strength), before);
        }
        self.maximum_strength = strength;
        self.strength = self.strength.min(after);
        self.reliability = reliability;
        self.maximum_organisation = organisation;
        self.organisation = self.organisation.min(organisation);
    }

    pub(crate) fn strike_part(&mut self, part_chance: i64, blow: &mut Blow, dice: &mut Dice) -> Option<usize> {
        if self.parts.is_empty() {
            return None;
        }
        if self.reliability > 0 {
            let chance = ratio(scaled(part_chance, self.part_vulnerability), self.reliability);
            if chance < SCALE && chance <= dice.roll() {
                return None;
            }
        }
        let open: Vec<usize> = (0..self.parts.len())
            .filter(|&at| self.parts[at].limit.is_none_or(|limit| self.parts[at].hits < limit))
            .collect();
        let &last = open.last()?;
        let mut drawn = scaled(dice.roll(), open.iter().map(|&at| self.parts[at].weight).sum());
        let struck = open
            .into_iter()
            .find(|&at| {
                drawn -= self.parts[at].weight;
                drawn < 0
            })
            .unwrap_or(last);
        let part = &mut self.parts[struck];
        part.hits += 1;
        blow.strength = part.strength_loss + scaled(part.strength_factor, blow.strength);
        blow.organisation = part.organisation_loss + scaled(part.organisation_factor, blow.organisation);
        Some(struck)
    }

    pub(crate) fn take(&mut self, rules: &Rules, blow: Blow) -> i64 {
        let before = self.strength;
        let full = self.full_strength();
        let survivors = (self.strength - scaled(blow.strength, rules.experience_loss)).clamp(0, full);
        let kept = if self.strength < 1 { SCALE } else { ratio(survivors, self.strength) };
        self.experience = scaled(kept, self.experience.max(0));
        let loss = self.crew_loss_bonus + SCALE;
        if blow.strength > 0 && self.full_crew > 0 && loss > 0 {
            let aboard = i64::from(self.full_crew);
            let floor = rounded(scaled(aboard * SCALE, rules.crew_floor));
            let crew = i64::from(self.crew);
            if floor < crew {
                let share = scaled(ratio(blow.strength, full), loss);
                let lost = rounded(scaled(aboard * share, rules.crew_loss)).min(crew - floor);
                self.crew = i32::try_from(crew - lost).unwrap_or(self.crew);
            }
        }
        self.strength = (self.strength - blow.strength).clamp(0, full);
        self.organisation = (self.organisation - blow.organisation).clamp(0, self.maximum_organisation.max(0));
        before - self.strength
    }
}
