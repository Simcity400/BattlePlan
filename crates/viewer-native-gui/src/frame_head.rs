
use viewer_gpu::icon_tracks::Head;
use viewer_runtime::simulation_rate;

pub const KEEP: f64 = 0.125;

pub(crate) const BEHIND_MOST: f64 = 1.0;

pub const PULL: f64 = 0.125;

const JUMPED: f64 = 4.0;

#[derive(Clone, Copy, Debug, Default)]
pub struct FrameHead {
    at: Option<f64>,
    clock: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub clock: f64,
    pub published: Option<i32>,
    pub speed: f64,
    pub moving: bool,
}

impl FrameHead {
    pub fn take(&mut self, frame: Frame) -> Head {
        let interval = interval_hours(frame.speed);
        let advance = frame.clock - self.clock;
        let steady = frame.moving && interval > 0.0 && (0.0..interval * JUMPED).contains(&advance);
        let Some(at) = self.at.filter(|_| steady) else {
            return self.stand(frame.clock);
        };
        let target = frame
            .published
            .map_or(frame.clock, |hour| (f64::from(hour) - interval * KEEP).min(frame.clock))
            .max(frame.clock - interval * BEHIND_MOST);
        let error = ((target - at) / interval).clamp(-1.0, 1.0);
        let moved = (at + advance * (1.0 + error * PULL)).clamp(at, frame.clock);
        if viewer_runtime::checks::HOUR.on() {
            judge(at, moved, advance, frame.clock, interval);
        }
        self.clock = frame.clock;
        self.at = Some(moved);
        split(moved)
    }

    fn stand(&mut self, clock: f64) -> Head {
        self.clock = clock;
        self.at = Some(clock);
        split(clock)
    }

    pub fn forget(&mut self) {
        self.at = None;
        self.clock = 0.0;
    }

    pub fn hour(&self) -> Option<f64> {
        self.at
    }
}

fn judge(was: f64, now: f64, advance: f64, clock: f64, interval: f64) {
    viewer_runtime::checks::HOUR.judged();
    let step = now - was;
    if advance > 0.0 && step <= 0.0 {
        viewer_runtime::checks::HOUR.found("the frame's head", format!("held at {was} while playback advanced {advance} hours"));
    }
    if step > advance * (1.0 + PULL) + 1e-6 {
        viewer_runtime::checks::HOUR.found("the frame's head", format!("advanced {step} hours where playback advanced {advance}"));
    }
    if clock - now > interval * BEHIND_MOST + advance + 1e-6 {
        viewer_runtime::checks::HOUR.found(
            "the frame's head",
            format!("stands {} hours behind the clock, past the {} it is allowed", clock - now, interval * BEHIND_MOST),
        );
    }
}

pub fn shown(head: Head, published: Option<i32>) -> Head {
    match published {
        Some(hour) if head.hour > hour || (head.hour == hour && head.fraction > 0.0) => Head { hour, fraction: 0.0 },
        _ => head,
    }
}

fn interval_hours(speed: f64) -> f64 {
    if speed > 0.0 {
        speed * simulation_rate::interval().as_secs_f64()
    } else {
        0.0
    }
}

fn split(at: f64) -> Head {
    let hour = at.floor();
    Head { hour: hour as i32, fraction: (at - hour) as f32 }
}
