#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dice {
    seed: u32,
    rolls: u32,
}

impl Dice {
    pub const fn new(seed: u32) -> Self {
        Self { seed, rolls: 0 }
    }

    pub const fn roll(&mut self) -> i64 {
        (self.draw() % 100_000) as i64
    }

    pub fn choose(&mut self, weights: &[i64]) -> Option<usize> {
        let total: i64 = weights.iter().sum();
        let mut drawn = i64::try_from((i128::from(self.draw()) * i128::from(total)) >> 31).unwrap_or(i64::MAX);
        weights.iter().position(|&weight| {
            drawn -= weight;
            weight > 0 && drawn < 0
        })
    }

    const fn draw(&mut self) -> u32 {
        let mut mixed = self.rolls.wrapping_mul(0xb529_7a4d).wrapping_add(self.seed);
        mixed = ((mixed >> 8) ^ mixed).wrapping_add(0x68e3_1da4);
        mixed = ((mixed << 8) ^ mixed).wrapping_mul(0x1b56_c4e9);
        mixed = ((mixed >> 8) ^ mixed).wrapping_mul(0x92d6_8ca2);
        self.rolls = self.rolls.wrapping_add(1);
        ((mixed >> 8) ^ mixed) & 0x7fff_ffff
    }
}
