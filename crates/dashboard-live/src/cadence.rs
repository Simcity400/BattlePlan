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

#[cfg(test)]
mod tests {
    use super::{Queued, Reads, next_read};
    use crate::core::Request;

    const AHEAD: i32 = crate::core::AHEAD as i32;
    const SPEED: f64 = 25.0;
    const FIRST: i32 = 60_812_000;

    struct Lane {
        pace: f64,
        start: f64,
        guess: f64,
        asks: Vec<i32>,
    }

    struct Played {
        read: Vec<Vec<i32>>,
        common: Vec<i32>,
    }

    fn play(lanes: &[Lane]) -> Played {
        let (seconds, tick) = (2.5, 0.001);
        let sources: Vec<(usize, i32)> = lanes.iter().enumerate().flat_map(|(at, lane)| lane.asks.iter().map(move |&ahead| (at, ahead))).collect();
        let mut read: Vec<Vec<i32>> = vec![Vec::new(); sources.len()];
        let mut landed: Vec<Vec<i32>> = vec![Vec::new(); sources.len()];
        let mut reads: Vec<Reads> = lanes.iter().map(|_| Reads::default()).collect();
        let mut busy: Vec<Option<(Vec<Request>, f64)>> = vec![None; lanes.len()];
        let mut guess: Vec<f64> = lanes.iter().map(|lane| lane.guess).collect();
        for step in 0..(seconds / tick) as usize {
            let now = step as f64 * tick;
            let clock = FIRST + (SPEED * now).floor() as i32;
            for (at, lane) in lanes.iter().enumerate() {
                if let Some((done, until)) = busy[at].take() {
                    if now < until {
                        busy[at] = Some((done, until));
                        continue;
                    }
                    for request in done.iter().filter(|request| request.hour >= clock) {
                        landed[request.source].push(request.hour);
                    }
                    guess[at] = guess[at] * 0.7 + lane.pace * 0.3;
                }
                if now < lane.start {
                    continue;
                }
                let mut batches: Vec<Vec<Request>> = Vec::new();
                for hour in clock + 1..=clock + AHEAD {
                    let asked = sources.iter().enumerate().filter(|&(source, &(of, ahead))| of == at && hour - clock <= ahead && !read[source].contains(&hour));
                    let batch: Vec<Request> = asked.map(|(source, _)| Request { source, hour, generation: 1, stretch: 0, serial: 0, window: None }).filter(|request| !reads[at].behind(1, request)).collect();
                    if !batch.is_empty() {
                        batches.push(batch);
                    }
                }
                let queued: Vec<Queued> = batches.iter().map(|batch| Queued { paused: false, page: 1, generation: 1, hour: batch[0].hour }).collect();
                let Some(next) = next_read(&queued, clock, SPEED, guess[at]) else { continue };
                for request in &batches[next] {
                    reads[at].read(1, request);
                    read[request.source].push(request.hour);
                }
                busy[at] = Some((batches[next].clone(), now + lane.pace));
            }
        }
        let mut common: Vec<i32> = landed[0].iter().copied().filter(|hour| landed.iter().all(|source| source.contains(hour))).map(|hour| hour - FIRST).collect();
        common.sort_unstable();
        let read = read.into_iter().map(|hours| hours.into_iter().map(|hour| hour - FIRST).collect()).collect();
        Played { read, common }
    }

    #[test]
    fn lanes_reading_at_different_paces_read_each_source_forward_and_land_common_hours_ahead_of_the_clock() {
        let lane = |pace: f64, start: f64| Lane { pace, start, guess: pace, asks: vec![AHEAD] };
        let cold = |pace: f64, guess: f64| Lane { pace, start: 0.0, guess, asks: vec![AHEAD] };
        let lagging = |pace: f64| Lane { pace, start: 0.0, guess: pace, asks: vec![AHEAD, AHEAD, 4] };
        for lanes in [
            vec![lane(0.17, 0.0), lane(0.27, 0.0)],
            vec![lane(0.17, 0.0), lane(0.27, 0.07)],
            vec![lane(0.2, 0.0), lane(0.2, 0.07)],
            vec![lane(0.15, 0.0), lane(0.45, 0.07)],
            vec![lane(0.05, 0.0), lane(0.3, 0.07)],
            vec![lane(0.04, 0.0), lane(0.1, 0.07), lane(0.3, 0.13)],
            vec![cold(0.16, 0.41), cold(0.29, 2.28)],
            vec![cold(0.05, 0.22), cold(0.1, 1.82)],
            vec![lagging(0.05), lane(0.05, 0.03)],
        ] {
            let said: Vec<(f64, f64, &[i32])> = lanes.iter().map(|lane| (lane.pace, lane.guess, &lane.asks[..])).collect();
            let Played { read, common } = play(&lanes);
            for hours in &read {
                assert!(hours.windows(2).all(|pair| pair[0] < pair[1]), "lanes taking (pace, first guess, hours asked ahead) {said:?} must read each source forward while playing, as a log window read before its last hour starts again from the campaign's start; one source read {hours:?}");
            }
            let hours: Vec<i32> = std::iter::once(0).chain(common.iter().copied()).chain(std::iter::once(62)).collect();
            let longest = hours.windows(2).map(|pair| pair[1] - pair[0]).max().unwrap_or(62);
            assert!(longest <= 16, "lanes taking (pace, first guess, hours asked ahead) {said:?} must have read every source at some common hour at least every 16 hours of a 25 h/s playback, or a widget joining them holds one picture until it spins; they shared only {common:?}");
        }
    }
}
