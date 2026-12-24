use crate::factors::{Factor, Factors};
use crate::rules::Rules;
use crate::targeting::Role;
use crate::ratio;
use game_base::fixed5::SCALE;

const FIFTEEN: i64 = 1 << 15;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Crews {
    pub raw: [Factors; 2],
    pub veteran: [Factors; 2],
}

const fn fifteen(value: i64) -> i64 {
    (value % SCALE) * FIFTEEN / SCALE + value / SCALE * FIFTEEN
}

const fn five(value: i64) -> i64 {
    let whole = value >> 15;
    ((((value - whole * FIFTEEN) * SCALE) + FIFTEEN / 2) >> 15) + whole * SCALE
}

pub(crate) fn reached(rules: &Rules, points: i64) -> i64 {
    level(rules, ratio(points, rules.learning.most))
}

pub fn level(rules: &Rules, experience: i64) -> i64 {
    rules.learning.levels.iter().take_while(|&&needed| needed <= experience).count().try_into().unwrap_or(i64::MAX)
}

pub fn bonus(rules: &Rules, crews: &Crews, level: i64, role: Role) -> Factors {
    let learning = &rules.learning;
    let (base, most) = (learning.base_level, i64::try_from(learning.levels.len()).unwrap_or(i64::MAX));
    let (share, held) = match level.cmp(&base) {
        std::cmp::Ordering::Less => (ratio((base - level) * SCALE, base * SCALE), &crews.raw),
        std::cmp::Ordering::Equal => return Factors::default(),
        std::cmp::Ordering::Greater => (ratio((level - base) * SCALE, (most - base) * SCALE), &crews.veteran),
    };
    let mut sum = Factors::default();
    sum.add_scaled(&held[0], share);
    if role == Role::Carrier {
        sum.add_scaled(&held[1], share);
    }
    sum
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gain {
    pub crew: i64,
    pub admiral: i64,
}

fn learnt(rules: &Rules, share: i64, own: &Factors) -> Gain {
    let learning = &rules.learning;
    let hour = (fifteen(learning.scale) * fifteen(learning.hourly)) >> 15;
    let gained = (hour * share) >> 15;
    let points = five(((gained + fifteen(own[Factor::ExperienceGain])) * fifteen(own[Factor::ExperienceGainFactor] + SCALE)) >> 15);
    Gain { crew: points, admiral: five(gained) }
}

pub fn fired(rules: &Rules, (ours, theirs): (usize, usize), at_convoy: bool, own: &Factors) -> Gain {
    let crowd = |count: usize| i64::try_from(count).unwrap_or(i64::MAX - 1) + 1;
    let odds = crowd(theirs) * FIFTEEN / crowd(ours);
    let odds = if at_convoy { (odds * fifteen(rules.learning.convoys)) >> 15 } else { odds };
    learnt(rules, (odds * fifteen(rules.learning.guns)) >> 15, own)
}

pub fn flown(rules: &Rules, sorties: i64, own: &Factors) -> Gain {
    learnt(rules, (fifteen(sorties) * fifteen(rules.learning.carriers)) >> 15, own)
}
