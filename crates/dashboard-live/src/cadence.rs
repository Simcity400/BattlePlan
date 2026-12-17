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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Queued {
    pub paused: bool,
    pub page: u64,
    pub generation: u64,
    pub hour: i32,
}

pub fn next_read(queued: &[Queued], clock: i32, speed: f64, pace: f64) -> Option<usize> {
    let lead = if speed > 0.0 && pace >= 0.005 { (speed * pace).ceil() as i32 } else { 0 };
    let reachable = clock.saturating_add(lead);
    let grid = lead.max(1).cast_unsigned().next_power_of_two().trailing_zeros();
    let rank = |q: &Queued| {
        let reach = q.paused || q.hour >= reachable;
        let aligned = if q.paused { 0 } else { q.hour.cast_unsigned().trailing_zeros().min(grid) };
        (q.paused, q.page, q.generation, reach, aligned, if reach { -i64::from(q.hour) } else { i64::from(q.hour) })
    };
    queued.iter().enumerate().max_by_key(|(_, q)| rank(q)).map(|(at, _)| at)
}

#[derive(Debug, Default)]
pub struct Reads(std::collections::HashMap<(u64, crate::core::SourceId), (u64, u64, i32)>);

impl Reads {
    pub fn behind(&self, page: u64, request: &crate::core::Request) -> bool {
        request.generation != 0 && self.0.get(&(page, request.source)).is_some_and(|&(generation, stretch, hour)| generation == request.generation && (request.stretch, request.hour) <= (stretch, hour))
    }

    pub fn read(&mut self, page: u64, request: &crate::core::Request) {
        if request.generation == 0 {
            return;
        }
        let read = (request.generation, request.stretch, request.hour);
        let newest = self.0.entry((page, request.source)).or_insert(read);
        if read > *newest {
            *newest = read;
        }
    }

    pub fn forget(&mut self) {
        self.0.clear();
    }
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
