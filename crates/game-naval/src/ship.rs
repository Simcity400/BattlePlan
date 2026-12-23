use crate::damage::Part;
use crate::encounter::Mission;
use crate::factors::{Factor, Factors};
use crate::retreat::Risk;
use crate::rules::{Rules, Sailing};
use crate::targeting::Role;
use crate::{Weapon, ratio, scaled};
use game_base::fixed5::SCALE;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub strength: i64,
    pub organisation: i64,
    pub morale: i64,
    pub reliability: i64,
    pub light_attack: i64,
    pub heavy_attack: i64,
    pub torpedo_attack: i64,
    pub depth_charges: i64,
    pub anti_air: i64,
    pub light_piercing: i64,
    pub heavy_piercing: i64,
    pub armour: i64,
    pub speed: i64,
    pub surface_detection: i64,
    pub submarine_detection: i64,
    pub surface_visibility: i64,
    pub submarine_visibility: i64,
    pub profile_factor: i64,
    pub light_hit_chance: i64,
    pub heavy_hit_chance: i64,
    pub torpedo_hit_chance: i64,
    pub torpedo_reduction: i64,
    pub torpedo_critical: i64,
    pub carrier_size: i64,
    pub carrier_surface_detection: i64,
    pub carrier_submarine_detection: i64,
    pub mine_sweeping: i64,
    pub crew: i32,
    pub cost: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stat {
    Strength,
    Organisation,
    Morale,
    Reliability,
    LightAttack,
    HeavyAttack,
    TorpedoAttack,
    DepthCharges,
    AntiAir,
    LightPiercing,
    HeavyPiercing,
    Armour,
    Speed,
    SurfaceDetection,
    SubmarineDetection,
    SurfaceVisibility,
    SubmarineVisibility,
    LightHitChance,
    HeavyHitChance,
    TorpedoHitChance,
    TorpedoReduction,
    TorpedoCritical,
    CarrierSize,
    CarrierSurfaceDetection,
    CarrierSubmarineDetection,
    MineSweeping,
    Cost,
}

impl Stat {
    pub const ALL: [(Self, &'static str); 27] = [
        (Self::Strength, "max_strength"),
        (Self::Organisation, "max_organisation"),
        (Self::Morale, "default_morale"),
        (Self::Reliability, "reliability"),
        (Self::LightAttack, "lg_attack"),
        (Self::HeavyAttack, "hg_attack"),
        (Self::TorpedoAttack, "torpedo_attack"),
        (Self::DepthCharges, "sub_attack"),
        (Self::AntiAir, "anti_air_attack"),
        (Self::LightPiercing, "lg_armor_piercing"),
        (Self::HeavyPiercing, "hg_armor_piercing"),
        (Self::Armour, "armor_value"),
        (Self::Speed, "naval_speed"),
        (Self::SurfaceDetection, "surface_detection"),
        (Self::SubmarineDetection, "sub_detection"),
        (Self::SurfaceVisibility, "surface_visibility"),
        (Self::SubmarineVisibility, "sub_visibility"),
        (Self::LightHitChance, "naval_light_gun_hit_chance_factor"),
        (Self::HeavyHitChance, "naval_heavy_gun_hit_chance_factor"),
        (Self::TorpedoHitChance, "naval_torpedo_hit_chance_factor"),
        (Self::TorpedoReduction, "naval_torpedo_damage_reduction_factor"),
        (Self::TorpedoCritical, "naval_torpedo_enemy_critical_chance_factor"),
        (Self::CarrierSize, "carrier_size"),
        (Self::CarrierSurfaceDetection, "carrier_surface_detection"),
        (Self::CarrierSubmarineDetection, "carrier_sub_detection"),
        (Self::MineSweeping, "mines_sweeping"),
        (Self::Cost, "build_cost_ic"),
    ];
}

impl Stats {
    pub const fn held(&mut self, stat: Stat) -> &mut i64 {
        match stat {
            Stat::Strength => &mut self.strength,
            Stat::Organisation => &mut self.organisation,
            Stat::Morale => &mut self.morale,
            Stat::Reliability => &mut self.reliability,
            Stat::LightAttack => &mut self.light_attack,
            Stat::HeavyAttack => &mut self.heavy_attack,
            Stat::TorpedoAttack => &mut self.torpedo_attack,
            Stat::DepthCharges => &mut self.depth_charges,
            Stat::AntiAir => &mut self.anti_air,
            Stat::LightPiercing => &mut self.light_piercing,
            Stat::HeavyPiercing => &mut self.heavy_piercing,
            Stat::Armour => &mut self.armour,
            Stat::Speed => &mut self.speed,
            Stat::SurfaceDetection => &mut self.surface_detection,
            Stat::SubmarineDetection => &mut self.submarine_detection,
            Stat::SurfaceVisibility => &mut self.surface_visibility,
            Stat::SubmarineVisibility => &mut self.submarine_visibility,
            Stat::LightHitChance => &mut self.light_hit_chance,
            Stat::HeavyHitChance => &mut self.heavy_hit_chance,
            Stat::TorpedoHitChance => &mut self.torpedo_hit_chance,
            Stat::TorpedoReduction => &mut self.torpedo_reduction,
            Stat::TorpedoCritical => &mut self.torpedo_critical,
            Stat::CarrierSize => &mut self.carrier_size,
            Stat::CarrierSurfaceDetection => &mut self.carrier_surface_detection,
            Stat::CarrierSubmarineDetection => &mut self.carrier_submarine_detection,
            Stat::MineSweeping => &mut self.mine_sweeping,
            Stat::Cost => &mut self.cost,
        }
    }

    pub fn of(mut self, stat: Stat) -> i64 {
        *self.held(stat)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Course {
    pub hunting: i64,
    pub coming: i64,
    pub fighting: i64,
    pub ordered_out: i64,
}

impl Course {
    pub fn of(rules: &Sailing, mission: Mission, leaving: bool, country: &Factors) -> Self {
        let strikes = mission == Mission::StrikeForce;
        let share = if strikes { SCALE + country[Factor::StrikeForceMovement] } else { SCALE };
        let [near, away] = [&rules.near, &rules.away].map(|costs| scaled(share, costs[mission as usize]));
        Self { hunting: if strikes { 0 } else { near }, coming: away, fighting: if leaving { away } else { near }, ordered_out: rules.away[Mission::Hold as usize] }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Lead {
    pub factors: Factors,
    pub attack: i64,
    pub night_attack: i64,
    pub rests: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ship {
    pub name: String,
    pub design: u32,
    pub country: u32,
    pub role: Role,
    pub pride: bool,
    pub stats: Stats,
    pub factors: Factors,
    pub attack_bonus: i64,
    pub defence_bonus: i64,
    pub speed_bonus: i64,
    pub fuel: i64,
    pub strength_ratio: i64,
    pub organisation_ratio: i64,
    pub crew_ratio: i64,
    pub experience: i64,
    pub parts: Vec<Part>,
    pub part_factors: Vec<Factors>,
    pub part_penalties: Vec<Vec<(Stat, i64)>>,
    pub part_vulnerability: i64,
    pub offensive: bool,
    pub risk: Risk,
    pub convoy_raider: bool,
    pub stance: usize,
    pub exposure: i64,
    pub admiral: Option<usize>,
    pub leads: Arc<[Lead]>,
    pub course: Course,
    pub ordered_out: Option<i32>,
    pub squad: usize,
    pub support_need: i64,
    pub supports: Vec<(usize, i64)>,
    pub rescue_chance: i64,
    pub rescue_factor: i64,
}

impl Ship {
    pub fn unled(&self) -> Factors {
        let mut factors = self.factors;
        if let Some(lead) = self.admiral.and_then(|admiral| self.leads.get(admiral)).filter(|lead| lead.rests == 0) {
            factors.add_scaled(&lead.factors, -SCALE);
        }
        factors
    }

    pub fn condition(&self, parts: &[Part]) -> Stats {
        let mut stats = self.stats;
        for (part, penalties) in parts.iter().zip(&self.part_penalties) {
            for &(stat, penalty) in penalties {
                let kept = (i64::from(part.hits) * penalty + SCALE).max(0);
                let held = stats.held(stat);
                *held = scaled(kept, *held);
            }
        }
        stats
    }

    pub fn maximum_organisation(&self, stats: &Stats, factors: &Factors) -> i64 {
        if self.role == Role::Convoy {
            return stats.organisation.max(100);
        }
        let share = factors[Factor::OrganisationFactor] + factors[Factor::MaximumOrganisation] + SCALE;
        scaled(share, stats.organisation + factors[Factor::Organisation]).max(100)
    }

    fn role_bonus(&self, factors: &Factors, defence: bool) -> i64 {
        let factor = match (self.role, defence) {
            (Role::Submarine, false) => Factor::SubmarineAttackFactor,
            (Role::Submarine, true) => Factor::SubmarineDefenceFactor,
            (Role::Capital, false) => Factor::CapitalAttackFactor,
            (Role::Capital, true) => Factor::CapitalDefenceFactor,
            (Role::Screen, false) => Factor::ScreenAttackFactor,
            (Role::Screen, true) => Factor::ScreenDefenceFactor,
            _ => return 0,
        };
        factors[factor]
    }

    fn attacking(&self, factors: &Factors, base: i64, no_fuel: i64, scene: &Scene) -> i64 {
        let base = if self.role == Role::Submarine { base + factors[Factor::SubmarineAttack] } else { base };
        if base == 0 {
            return 0;
        }
        if self.role == Role::Convoy {
            return base;
        }
        let bonus = self.role_bonus(factors, false)
            + scaled(factors[Factor::NightAttack], scene.darkness)
            + factors[Factor::Damage]
            + self.attack_bonus
            + scene.admiral_attack
            + scene.pride_attack
            + if self.fuel < SCALE { scaled(SCALE - self.fuel, no_fuel) } else { 0 };
        scaled(bonus + SCALE, base).max(0)
    }

    pub fn attack(&self, rules: &Rules, stats: &Stats, factors: &Factors, weapon: Weapon, scene: &Scene) -> i64 {
        let (base, no_fuel) = match weapon {
            Weapon::HeavyGuns => (stats.heavy_attack, rules.no_fuel_attack),
            Weapon::LightGuns => (stats.light_attack, rules.no_fuel_attack),
            Weapon::Torpedoes => (stats.torpedo_attack, rules.no_fuel_torpedo),
        };
        self.attacking(factors, base, no_fuel, scene)
    }

    pub fn depth_charges(&self, rules: &Rules, stats: &Stats, factors: &Factors, scene: &Scene) -> i64 {
        self.attacking(factors, stats.depth_charges, rules.no_fuel_attack, scene)
    }

    pub fn armour(&self, stats: &Stats, factors: &Factors, scene: &Scene) -> i64 {
        if stats.armour == 0 || self.role == Role::Convoy {
            return stats.armour;
        }
        let bonus = self.role_bonus(factors, true)
            + factors[Factor::Defence]
            + self.defence_bonus
            + scene.pride_defence;
        scaled(bonus + SCALE, stats.armour).max(0)
    }

    pub fn speed(&self, rules: &Rules, stats: &Stats, factors: &Factors) -> i64 {
        let empty = if self.fuel < SCALE { scaled(SCALE - self.fuel, rules.no_fuel_speed) } else { 0 };
        scaled((factors[Factor::Speed] + self.speed_bonus + empty + SCALE).max(10_000), stats.speed)
    }

    pub fn visibility(&self, stats: &Stats, factors: &Factors) -> i64 {
        let base = if self.role == Role::Submarine { stats.submarine_visibility } else { stats.surface_visibility };
        scaled(factors[Factor::Visibility] + SCALE, base).max(0)
    }

    pub fn profile(&self, rules: &Rules, stats: &Stats, factors: &Factors) -> i64 {
        if self.role == Role::Convoy {
            return rules.convoy_profile;
        }
        let speed = scaled(self.speed(rules, stats, factors), rules.profile_speed_factor);
        let exposed = scaled(scaled(self.visibility(stats, factors), rules.profile_factor), stats.profile_factor);
        ratio(exposed, speed.max(10_000) + rules.profile_speed_base)
    }

    pub fn submarine_detection(&self, stats: &Stats, factors: &Factors) -> i64 {
        let share = factors[Factor::Detection] + factors[Factor::SubmarineDetection] + SCALE;
        scaled(share, stats.submarine_detection).max(0)
    }

    pub fn surface_detection(&self, stats: &Stats, factors: &Factors) -> i64 {
        scaled(factors[Factor::Detection] + SCALE, stats.surface_detection).max(0)
    }

    pub fn anti_air(&self, stats: &Stats, factors: &Factors) -> i64 {
        scaled(stats.anti_air + factors[Factor::AntiAir], factors[Factor::AntiAirFactor] + SCALE)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Scene {
    pub darkness: i64,
    pub admiral_attack: i64,
    pub pride_attack: i64,
    pub pride_defence: i64,
}
