use super::distribution;
use serde_json::{Value, json};

pub(crate) fn due_us(index: u64, refresh_hz: f64) -> f64 {
    index as f64 * 1e6 / refresh_hz
}

pub(crate) fn late_start(index: u64, due_us: f64, reached_us: f64) -> bool {
    index > 0 && reached_us > due_us
}

pub(crate) fn head(from: i32, speed: f64, elapsed_s: f64, last: i32) -> f64 {
    (f64::from(from) + elapsed_s * speed).min(f64::from(last))
}

pub(crate) fn seek_back_end(back: i32, speed: f64, seconds: f64, last: i32) -> f64 {
    (f64::from(back) + seconds * speed).min(f64::from(last))
}

pub(crate) fn split(head: f64) -> (i32, f64) {
    let hour = head.floor();
    (hour as i32, head - hour)
}

pub(crate) fn new_hour(previous: Option<i32>, drawn: Option<i32>) -> bool {
    drawn.is_some() && drawn != previous
}

#[derive(Clone, Debug)]
pub(crate) struct Frame {
    pub due_us: f64,
    pub start_us: f64,
    pub work_us: f64,
    pub gpu_wait_us: f64,
    pub interval_us: Option<f64>,
    pub acquire_us: Option<f64>,
    pub thread_us: Option<f64>,
    pub head_hour: f64,
    pub drawn_hour: Option<i32>,
    pub oldest_hour: Option<i32>,
    pub overlay_hour: Option<i32>,
    pub made: Option<u64>,
    pub late_start: bool,
    pub new_hour: bool,
}

impl Frame {
    pub(crate) fn lag_hours(&self) -> Option<f64> {
        self.oldest_hour
            .map(|oldest| self.head_hour - f64::from(oldest))
    }

    pub(crate) fn clock_lag_hours(&self) -> Option<f64> {
        self.drawn_hour
            .map(|drawn| self.head_hour - f64::from(drawn))
    }

    pub(crate) fn late_ms(&self, speed: f64) -> Option<f64> {
        self.lag_hours().filter(|_| speed > 0.0).map(|hours| hours / speed * 1e3)
    }

    pub(crate) fn overlay_behind_hours(&self) -> Option<f64> {
        self.drawn_hour
            .zip(self.overlay_hour)
            .map(|(drawn, overlay)| f64::from(drawn) - f64::from(overlay))
    }
}

pub(crate) fn summary(frames: &[Frame], refresh_hz: f64, end_us: f64, speed: f64) -> Value {
    let interval = 1e6 / refresh_hz;
    let warmup = frames
        .iter()
        .position(|frame| frame.drawn_hour.is_some())
        .unwrap_or(frames.len());
    let measured = &frames[warmup..];
    let warmup_ms = measured.first().map(|frame| frame.start_us / 1e3);
    let thread = measured
        .iter()
        .map(|frame| frame.thread_us)
        .collect::<Option<Vec<_>>>()
        .unwrap_or_default();
    let late_starts = (warmup.max(1)..frames.len()).filter(|&k| frames[k].late_start);
    let unexplained = late_starts
        .clone()
        .filter(|&k| {
            let before = &frames[k - 1];
            before.start_us + before.work_us + before.gpu_wait_us <= frames[k].due_us
        })
        .count();
    let behind: Vec<f64> = measured.iter().filter_map(Frame::overlay_behind_hours).collect();
    let behind_ms = if speed > 0.0 { behind.iter().map(|hours| hours / speed * 1e3).collect() } else { Vec::new() };
    let overlay_moved = measured
        .windows(2)
        .filter(|pair| pair[0].overlay_hour.is_some() && pair[1].overlay_hour.is_some())
        .filter(|pair| pair[0].overlay_hour != pair[1].overlay_hour)
        .count();
    let mut publications: Vec<(u64, Option<i32>)> = Vec::new();
    for frame in measured.iter() {
        match frame.made {
            Some(made) if publications.last().is_none_or(|(last, _)| *last != made) => publications.push((made, frame.oldest_hour)),
            _ => {}
        }
    }
    let with_a_new_hour = publications
        .windows(2)
        .filter(|pair| pair[1].1.is_some() && pair[1].1 != pair[0].1)
        .count();
    let mut shown = measured
        .iter()
        .filter_map(|frame| frame.drawn_hour)
        .collect::<Vec<_>>();
    shown.sort_unstable();
    shown.dedup();
    let mut longest = None::<f64>;
    let mut since = None::<f64>;
    for frame in measured.iter().filter(|frame| frame.new_hour) {
        if let Some(since) = since {
            longest = Some(longest.unwrap_or(0.0).max(frame.start_us - since));
        }
        since = Some(frame.start_us);
    }
    if let Some(since) = since {
        longest = Some(longest.unwrap_or(0.0).max(end_us - since));
    }
    let seconds = warmup_ms.map(|ms| (end_us - ms * 1e3) / 1e6);
    json!({
        "frames": frames.len(),
        "seconds": end_us / 1e6,
        "warmup_frames": warmup,
        "warmup_ms": warmup_ms,
        "measured_frames": measured.len(),
        "measured_seconds": seconds,
        "work_us": distribution(measured.iter().map(|frame| frame.work_us).collect()),
        "thread_us": distribution(thread),
        "gpu_wait_us": distribution(measured.iter().map(|frame| frame.gpu_wait_us).collect()),
        "interval_us": distribution(measured.iter().filter_map(|frame| frame.interval_us).collect()),
        "acquire_us": distribution(measured.iter().filter_map(|frame| frame.acquire_us).collect()),
        "intervals_over_one_and_a_half_frames": measured.iter().filter_map(|frame| frame.interval_us).filter(|us| *us > interval * 1.5).count(),
        "late_frames": measured.iter().filter(|frame| frame.work_us > interval).count(),
        "late_starts": late_starts.count(),
        "late_starts_unexplained": unexplained,
        "speed_hours_per_second": speed,
        "lag_hours": distribution(measured.iter().filter_map(Frame::lag_hours).collect()),
        "late_ms": distribution(measured.iter().filter_map(|frame| frame.late_ms(speed)).collect()),
        "publications": publications.len(),
        "publications_per_second": seconds.filter(|s| *s > 0.0).map(|s| publications.len() as f64 / s),
        "publications_with_a_new_hour": with_a_new_hour,
        "publications_with_a_new_hour_per_second": seconds.filter(|s| *s > 0.0).map(|s| with_a_new_hour as f64 / s),
        "head_behind_the_clock_hours": distribution(measured.iter().filter_map(Frame::clock_lag_hours).collect()),
        "overlay_behind_hours": distribution(behind),
        "overlay_behind_ms": distribution(behind_ms),
        "overlay_new_hour_frames": overlay_moved,
        "drawn_past_head_frames": measured.iter().filter(|frame| frame.lag_hours().is_some_and(|lag| lag < 0.0)).count(),
        "shown_hours": shown.len(),
        "new_hour_frames": measured.iter().filter(|frame| frame.new_hour).count(),
        "shown_hours_per_second": seconds.filter(|s| *s > 0.0).map(|s| shown.len() as f64 / s),
        "longest_without_a_new_hour_ms": longest.map(|us| us / 1e3),
    })
}
