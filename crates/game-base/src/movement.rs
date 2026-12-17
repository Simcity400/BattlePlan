
pub fn air_defense_value(defense: i64, denominator: i64, reduction: i64) -> Result<i64, &'static str> {
    if defense == 0 {
        return Ok(0);
    }
    let power = crate::fixed5::power(defense, 150_000)?;
    let ratio = crate::fixed5::fraction(power, power.wrapping_add(denominator))?;
    Ok(ratio.wrapping_mul(reduction) / crate::fixed5::SCALE)
}

pub mod army {

    #[doc(hidden)]
    pub const MOVEMENT_ONE: i64 = 100_000;

    fn movement_product(a: i64, b: i64) -> i64 {
        a.wrapping_mul(b) / MOVEMENT_ONE
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    #[expect(
        clippy::large_enum_variant,
        reason = "capture keeps owned movement operands inline"
    )]
    pub enum MovementSpeedInputs {
        Fixed(i64),
        Scaled {
            speed: i64,
            scale: i64,
        },
        Normal {
            common: NormalSpeedOperands,
            edge: NormalEdgeOperands,
        },
    }
    impl Default for MovementSpeedInputs {
        fn default() -> Self {
            Self::Fixed(0)
        }
    }
    impl From<i64> for MovementSpeedInputs {
        fn from(value: i64) -> Self {
            Self::Fixed(value)
        }
    }
    impl MovementSpeedInputs {
        pub fn evaluate(self) -> i64 {
            match self {
                Self::Fixed(value) => value,
                Self::Scaled { speed, scale } => movement_product(speed, scale),
                Self::Normal { common, edge } => common.prepare().evaluate(edge),
            }
        }
        pub fn is_zero(self) -> bool {
            if let Self::Normal { common, edge } = self
                && common.bounded
                && edge.bounded()
            {
                return false;
            }
            self.evaluate() == 0
        }
    }

    #[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
    pub struct NormalSpeedOperands {
        modifier: NormalModifierOperands,
        base_speed: i64,
        organisation: Option<(i64, i64)>,
        fuel: Option<(i64, i64)>,
        outer_scale: i64,
        bounded: bool,
    }
    impl NormalSpeedOperands {
        pub fn prepare(self) -> PreparedNormalSpeed {
            PreparedNormalSpeed {
                modifier: self.modifier.evaluate(),
                base_speed: self.base_speed,
                organisation: self.organisation.map(|(ratio, penalty)| {
                    MOVEMENT_ONE
                        .wrapping_add(movement_product(MOVEMENT_ONE.wrapping_sub(ratio), penalty))
                }),
                fuel: self.fuel.map(|(ratio, minimum)| {
                    movement_product(MOVEMENT_ONE.wrapping_sub(minimum), ratio)
                        .wrapping_add(minimum)
                }),
                outer_scale: self.outer_scale,
            }
        }
    }
    #[derive(Clone, Copy)]
    pub struct PreparedNormalSpeed {
        pub modifier: i64,
        pub base_speed: i64,
        pub organisation: Option<i64>,
        pub fuel: Option<i64>,
        pub outer_scale: i64,
    }
    impl PreparedNormalSpeed {
        pub fn evaluate(self, edge: NormalEdgeOperands) -> i64 {
            let mut speed =
                movement_product(self.base_speed, self.modifier.wrapping_add(edge.evaluate()));
            if let Some(factor) = self.organisation {
                speed = movement_product(factor, speed);
            }
            if let Some(factor) = self.fuel {
                speed = movement_product(factor, speed);
            }
            movement_product(speed.max(MOVEMENT_ONE), self.outer_scale)
        }
    }

    #[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
    struct NormalModifierOperands {
        additive: i64,
        weather: [(i64, i64); 4],
        supply: (i64, i64),
        air: MovementAirOperands,
    }
    impl NormalModifierOperands {
        fn evaluate(self) -> i64 {
            let mut value = self.additive;
            for (acclimatization, modifier) in self.weather {
                value = value.wrapping_add(movement_product(acclimatization, modifier));
            }
            value
                .wrapping_add(movement_product(self.supply.0, self.supply.1))
                .wrapping_add(self.air.evaluate())
        }
    }

    #[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
    struct MovementAirOperands {
        fraction: i64,
        impact: i64,
        scale: i64,
        defense: i64,
    }
    impl MovementAirOperands {
        fn evaluate(self) -> i64 {
            movement_product(movement_product(self.impact, self.fraction), self.scale)
                .wrapping_add(self.defense)
                .min(0)
        }
    }

    #[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
    pub struct NormalEdgeOperands {
        pub additive: i64,
        pub river: Option<(i64, i64, i64)>,
    }
    impl NormalEdgeOperands {
        fn evaluate(self) -> i64 {
            let mut value = self.additive;
            if let Some((combined, mut adjustment, river)) = self.river {
                if adjustment < 0 {
                    adjustment = movement_product(combined, adjustment);
                }
                value = value
                    .wrapping_add(adjustment)
                    .wrapping_add(movement_product(
                        MOVEMENT_ONE.wrapping_add(combined).max(0),
                        river,
                    ));
            }
            value
        }
        fn bounded(self) -> bool {
            movement_bounded(self.additive, 100_000_000)
                && self.river.is_none_or(|(a, b, c)| {
                    [a, b, c]
                        .into_iter()
                        .all(|value| movement_bounded(value, 1_000_000))
                })
        }
    }

    fn movement_bounded(value: i64, bound: i64) -> bool {
        (-bound..=bound).contains(&value)
    }
}

pub mod unit {

    #[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
    pub struct EtaLeg {
        pub distance: i64,
        pub speed: EtaSpeed,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum EtaSpeed {
        Fixed(i64),
        Scaled { speed: i64, scale: i64 },
        Normal(super::army::NormalEdgeOperands),
    }
    impl Default for EtaSpeed {
        fn default() -> Self {
            Self::Fixed(0)
        }
    }
    impl From<i64> for EtaSpeed {
        fn from(value: i64) -> Self {
            Self::Fixed(value)
        }
    }
    impl EtaSpeed {
        fn evaluate(
            self,
            normal: Option<super::army::PreparedNormalSpeed>,
        ) -> Result<i64, &'static str> {
            Ok(match self {
                Self::Fixed(value) => value,
                Self::Scaled { speed, scale } => {
                    super::army::MovementSpeedInputs::Scaled { speed, scale }.evaluate()
                }
                Self::Normal(edge) => normal
                    .ok_or("ETA normal speed inputs missing")?
                    .evaluate(edge),
            })
        }
    }

    #[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
    pub struct EtaInputs {
        pub division: u64,
        pub next: u32,
        pub destination: u32,
        pub path_total: u32,
        pub leg_start: usize,
        pub leg_len: usize,
        pub next_leg_count: usize,
        pub numerator: i64,
        pub current_speed: EtaSpeed,
        pub normal: Option<super::army::NormalSpeedOperands>,
    }

    pub fn eta_ratio(value: i64, divisor: i64) -> Result<i64, &'static str> {
        if divisor == 0
            || (value as u64).wrapping_add(0x7fff_ffff_ffff_fffe) >= 0xffff_ffff_ffff_fffd
        {
            return Ok(0xffff_ffff);
        }
        value
            .wrapping_mul(100_000)
            .checked_div(divisor)
            .ok_or("ETA native signed division overflows")
    }

    fn eta_route_duration(
        legs: &[EtaLeg],
        normal: Option<super::army::PreparedNormalSpeed>,
        progress: impl FnOnce() -> Result<i64, &'static str>,
    ) -> Result<i64, &'static str> {
        let mut duration = 0_i64;
        for leg in legs {
            let speed = leg.speed.evaluate(normal)?;
            if speed == 0 {
                return Ok(0);
            }
            duration = duration.wrapping_add(eta_ratio(leg.distance, speed)?);
        }
        Ok(duration.wrapping_sub(progress()?))
    }

    pub fn eta_remaining(input: &EtaInputs, legs: &[EtaLeg]) -> Result<(i64, i64), &'static str> {
        if input.next_leg_count > 1
            || input.next_leg_count > input.leg_len
            || input.leg_len > input.path_total as usize
        {
            return Err("ETA owned leg counts invalid");
        }
        let end = input
            .leg_start
            .checked_add(input.leg_len)
            .ok_or("ETA owned leg range overflow")?;
        let legs = legs
            .get(input.leg_start..end)
            .ok_or("ETA owned leg range invalid")?;
        if input.path_total == 0 {
            return Ok((0, 0));
        }
        if input.next == 0 || input.destination == 0 {
            return Err("ETA owned route endpoints missing");
        }
        let normal = input.normal.map(super::army::NormalSpeedOperands::prepare);
        let progress = std::cell::OnceCell::new();
        let evaluate = |legs: &[EtaLeg]| {
            eta_route_duration(legs, normal, || {
                *progress.get_or_init(|| {
                    input
                        .current_speed
                        .evaluate(normal)
                        .and_then(|speed| eta_ratio(input.numerator, speed))
                })
            })
        };
        Ok((evaluate(&legs[..input.next_leg_count])?, evaluate(legs)?))
    }

    pub fn eta_hours(duration: i64) -> i64 {
        let quotient = duration / 100_000;
        if duration == quotient * 100_000 {
            return quotient;
        }
        quotient
            .wrapping_add(i64::from(duration > 0))
            .wrapping_mul(100_000)
            / 100_000
    }
}
