pub struct Random(u64);

impl Random {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ 0x2545_f491_4f6c_dd1d)
    }

    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    pub fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }

    pub fn between(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * (self.below(1 << 20) as f32 / (1 << 20) as f32)
    }

    pub fn length(&mut self, high: f32) -> f32 {
        match self.below(4) {
            0 => self.between(0.0, high).round(),
            1 => (self.between(0.0, high) * 2.0).round() / 2.0,
            2 => (self.between(0.0, high) * 1.25).round() / 1.25,
            _ => self.between(0.0, high),
        }
    }

    pub fn pick<'a, T>(&mut self, all: &'a [T]) -> &'a T {
        &all[self.below(all.len())]
    }

    pub fn text(&mut self, most: usize) -> String {
        const WORDS: [&str; 24] = ["", "GER", "Afrikakorps", "3×", "×12", "7.", "a", "Kampfgruppe-Nord", "über", "the", "of", "Infantry", "Equipment", "\u{4f60}\u{597d}", "0.5%", "C:\\Games\\mod", "path/to/file_name.txt", "very_long_name_without_any_break_at_all_in_it", "\n", "  ", "e\u{301}", "\u{1f1e9}\u{1f1ea}", "don't", "1,234.5"];
        let count = self.below(most + 1);
        let mut out = String::new();
        for _ in 0..count {
            out.push_str(*self.pick(&WORDS));
            if !self.one_in(6) {
                out.push(' ');
            }
        }
        if self.one_in(2) { out.trim_end().to_owned() } else { out }
    }
}
