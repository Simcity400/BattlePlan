use std::ops::{Index, IndexMut};

macro_rules! factors {
    ($($variant:ident = $name:literal;)+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Factor { $($variant),+ }

        impl Factor {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            pub const fn name(self) -> &'static str {
                match self { $(Self::$variant => $name),+ }
            }
        }
    };
}

factors! {
    HitChance = "naval_hit_chance";
    HeavyHitChance = "naval_heavy_gun_hit_chance_factor";
    LightHitChance = "naval_light_gun_hit_chance_factor";
    TorpedoHitChance = "naval_torpedo_hit_chance_factor";
    Damage = "naval_damage_factor";
    Defence = "naval_defense_factor";
    CriticalChance = "naval_critical_score_chance_factor";
    CriticalReceived = "critical_receive_chance";
    CriticalEffect = "naval_critical_effect_factor";
    TorpedoCriticalReceived = "naval_torpedo_enemy_critical_chance_factor";
    TorpedoReduction = "naval_torpedo_damage_reduction_factor";
    TorpedoReveal = "naval_torpedo_reveal_chance_factor";
    TorpedoPenetration = "naval_torpedo_screen_penetration_factor";
    TorpedoCooldown = "naval_torpedo_cooldown_factor";
    SubmarineAttack = "submarine_attack";
    SubmarineAttackFactor = "navy_submarine_attack_factor";
    SubmarineDefenceFactor = "navy_submarine_defence_factor";
    CapitalAttackFactor = "navy_capital_ship_attack_factor";
    CapitalDefenceFactor = "navy_capital_ship_defence_factor";
    ScreenAttackFactor = "navy_screen_attack_factor";
    ScreenDefenceFactor = "navy_screen_defence_factor";
    NightAttack = "naval_night_attack";
    AntiAir = "navy_anti_air_attack";
    AntiAirFactor = "navy_anti_air_attack_factor";
    Detection = "naval_detection";
    SubmarineDetection = "navy_submarine_detection_factor";
    Visibility = "navy_visibility";
    Speed = "naval_speed_factor";
    Organisation = "navy_org";
    OrganisationFactor = "navy_org_factor";
    MaximumOrganisation = "max_organisation";
    CrewLoss = "navy_casualty_on_hit";
    ExperienceGain = "experience_gain_navy_unit";
    ExperienceGainFactor = "experience_gain_navy_unit_factor";
    LeaderExperienceGain = "experience_gain_factor";
    Attrition = "naval_attrition";
    Morale = "naval_morale";
    MoraleFactor = "naval_morale_factor";
    StrikeForceMovement = "strike_force_movement_org_loss";
    RetreatChance = "naval_retreat_chance";
    LaterRetreatChance = "naval_retreat_chance_after_initial_combat";
    EnemyRetreatChance = "naval_enemy_retreat_chance";
    RetreatSpeed = "naval_retreat_speed";
    LaterRetreatSpeed = "naval_retreat_speed_after_initial_combat";
    SubmarineRetreatSpeed = "sub_retreat_speed";
    ConvoyRetreatSpeed = "convoy_retreat_speed";
    Positioning = "positioning";
    EnemyInitialPositioning = "naval_enemy_positioning_in_initial_attack";
    FleetSizePenalty = "naval_enemy_fleet_size_ratio_penalty_factor";
    ScreeningEfficiency = "screening_efficiency";
    ScreeningWithoutScreens = "screening_without_screens";
    Coordination = "naval_coordination";
    ShipsAtStart = "ships_at_battle_start";
    PrideAttack = "naval_has_potf_in_combat_attack";
    PrideDefence = "naval_has_potf_in_combat_defense";
    WeatherPenalty = "navy_weather_penalty";
    SortieEfficiency = "sortie_efficiency";
    FighterSortieEfficiency = "fighter_sortie_efficiency";
    CarrierTraffic = "carrier_traffic";
    BombingTargeting = "air_bombing_targetting";
    NavalStrikeEfficiency = "air_nav_efficiency";
    AirAttack = "air_attack_factor";
    AirDefence = "air_defence_factor";
    AirDefenceAtHome = "air_home_defence_factor";
    AirDefenceAway = "air_power_projection_factor";
    AirNight = "air_night_penalty";
    AirWeather = "air_weather_penalty";
    AceSpeed = "air_maximum_speed_factor";
    AceEffect = "ace_effectiveness_factor";
    AceBonuses = "air_ace_bonuses_factor";
    AceChance = "air_ace_generation_chance_factor";
    CarrierNightTraffic = "carrier_night_traffic";
    CarrierCapacityPenalty = "carrier_capacity_penalty_reduction";
    CarrierAirAttack = "navy_carrier_air_attack_factor";
    CarrierAirTargeting = "navy_carrier_air_targetting_factor";
    CarrierAirAgility = "navy_carrier_air_agility_factor";
    NavalStrike = "naval_strike";
    NavalStrikeAttack = "naval_strike_attack_factor";
    NavalStrikeTargeting = "naval_strike_targetting_factor";
    NavalStrikeAgility = "naval_strike_agility_factor";
    SpottingChance = "spotting_chance";
    NightSpottingChance = "night_spotting_chance";
    Rescue = "naval_ship_recovery_chance";
    RescueFactor = "naval_ship_recovery_chance_factor";
    MineReduction = "naval_mines_effect_reduction";
    MineDamage = "naval_mines_damage_factor";
    Accidents = "naval_accidents_chance";
    MineHitChance = "naval_mine_hit_chance";
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Factors([i64; Factor::ALL.len()]);

impl Default for Factors {
    fn default() -> Self {
        Self([0; Factor::ALL.len()])
    }
}

impl Index<Factor> for Factors {
    type Output = i64;

    fn index(&self, factor: Factor) -> &i64 {
        &self.0[factor as usize]
    }
}

impl IndexMut<Factor> for Factors {
    fn index_mut(&mut self, factor: Factor) -> &mut i64 {
        &mut self.0[factor as usize]
    }
}

impl Factors {
    pub fn add(&mut self, other: &Self) {
        for (held, more) in self.0.iter_mut().zip(other.0) {
            *held = held.wrapping_add(more);
        }
    }

    pub fn add_scaled(&mut self, other: &Self, factor: i64) {
        for (held, more) in self.0.iter_mut().zip(other.0) {
            *held = held.wrapping_add(crate::scaled(more, factor));
        }
    }

    pub fn named(name: &str) -> Option<Factor> {
        Factor::ALL.iter().copied().find(|factor| factor.name() == name)
    }

    pub fn iter(&self) -> impl Iterator<Item = (Factor, i64)> + '_ {
        Factor::ALL.iter().map(|&factor| (factor, self[factor])).filter(|&(_, value)| value != 0)
    }
}
