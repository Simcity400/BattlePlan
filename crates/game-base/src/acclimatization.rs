#[derive(Clone, Copy, Debug)]
pub struct Strongest<C> {
    winner: Option<(C, i64)>,
}

impl<C: Copy> Default for Strongest<C> {
    fn default() -> Self {
        Self::new()
    }
}

impl<C: Copy> Strongest<C> {
    pub const fn new() -> Self {
        Self { winner: None }
    }

    pub fn offer(&mut self, category: C, weight: i64) {
        if weight > self.winner.map_or(0, |(_, highest)| highest) {
            self.winner = Some((category, weight));
        }
    }

    pub fn winner(&self) -> Option<(C, i64)> {
        self.winner
    }
}

pub fn shows(weight: i64, maximum: i64, show_at: i64) -> bool {
    weight >= maximum.wrapping_mul(show_at) / 100_000
}

pub fn movement_factor(weight: i64, maximum: i64, category_factor: i64) -> i64 {
    const ONE: i64 = 100_000;
    let guarded = (weight as u64).wrapping_add(0x7fff_ffff_ffff_fffe) > 0xffff_ffff_ffff_fffc;
    let fraction = if maximum == 0 || guarded {
        0xffff_ffff
    } else {
        weight.wrapping_mul(ONE).wrapping_div(maximum)
    };
    let scaled = fraction.wrapping_mul(category_factor) / ONE;
    if scaled < 0 {
        ONE
    } else {
        ONE - scaled.min(ONE)
    }
}

pub fn camouflage<C: Copy>(
    entries: impl IntoIterator<Item = (C, i64)>,
    maximum: i64,
    show_at: i64,
) -> Option<C> {
    let mut strongest = Strongest::new();
    for (category, weight) in entries {
        strongest.offer(category, weight);
    }
    let (category, weight) = strongest.winner()?;
    shows(weight, maximum, show_at).then_some(category)
}
