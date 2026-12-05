pub const STRIDES: [i32; 8] = [1, 2, 3, 4, 6, 8, 12, 24];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clock {
    pub position: f64,
    pub speed: f64,
    pub frame_rate: f64,
    pub playing: bool,
    pub generation: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cadence {
    pub stride: i32,
    pub hour: i32,
    pub slot: i32,
    pub next: Option<i32>,
    pub fraction: f32,
}

pub fn stride(speed: f64, frame_rate: f64) -> i32 {
    if !(speed > 0.0) || !(frame_rate > 0.0) {
        return 1;
    }
    let per_frame = speed / frame_rate;
    STRIDES.iter().copied().find(|&s| f64::from(s) >= per_frame - 1e-9).unwrap_or(24)
}

pub fn on_grid(hour: i32, stride: i32) -> i32 {
    let (hour, stride) = (i64::from(hour), i64::from(stride.max(1)));
    i32::try_from(hour - (hour - (stride - 1)).rem_euclid(stride)).unwrap_or(i32::MIN)
}

pub fn cadence(clock: &Clock) -> Cadence {
    let floor = clock.position.floor();
    let hour = if floor >= f64::from(i32::MAX) { i32::MAX } else if floor <= f64::from(i32::MIN) { i32::MIN } else { floor as i32 };
    if !clock.playing {
        return Cadence { stride: 1, hour, slot: hour, next: None, fraction: 0.0 };
    }
    let stride = stride(clock.speed, clock.frame_rate);
    let slot = on_grid(hour, stride);
    if clock.speed >= clock.frame_rate {
        return Cadence { stride, hour, slot, next: None, fraction: 0.0 };
    }
    let fraction = (clock.position - f64::from(hour)).clamp(0.0, 1.0) as f32;
    Cadence { stride, hour, slot, next: hour.checked_add(1), fraction }
}
