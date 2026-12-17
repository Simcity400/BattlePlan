
#[derive(Default)]
pub struct RenderDelta {
    samples: [f32; 32],
    next: usize,
    last_time: Option<f32>,
}

impl RenderDelta {
    pub fn advance(&mut self, now: f32) -> f32 {
        let previous = self.last_time.replace(now);
        let Some(previous) = previous else {
            return 0.0;
        };
        if now < previous {
            self.samples.fill(0.0);
            self.next = 0;
            return 0.0;
        }
        if now == previous {
            return 0.0;
        }
        self.admit(now - previous)
    }

    fn admit(&mut self, frame_time: f32) -> f32 {
        self.samples[self.next] = frame_time;
        self.next = (self.next + 1) % self.samples.len();
        self.samples.sort_unstable_by(f32::total_cmp);
        let mut sum = 0.0_f32;
        for &sample in &self.samples[3..29] {
            sum += sample;
        }
        ((sum / 26.0) * 0.5 + frame_time * 0.5).clamp(0.0, 0.5)
    }
}
