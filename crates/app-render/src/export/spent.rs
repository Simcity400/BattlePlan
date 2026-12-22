use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

pub const PROFILE_ENV: &str = "BATTLEPLAN_EXPORT_PROFILE";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Open,
    Device,
    Art,
    Painter,
    First,
    Probe,
    State,
    Waiting,
    Draw,
    Gpu,
    Encode,
    Finish,
    Publish,
}

impl Part {
    const ALL: [Part; 13] = [Part::Open, Part::Device, Part::Art, Part::Painter, Part::First, Part::Probe, Part::State, Part::Waiting, Part::Draw, Part::Gpu, Part::Encode, Part::Finish, Part::Publish];

    fn name(self) -> &'static str {
        match self {
            Part::Open => "open",
            Part::Device => "device",
            Part::Art => "art",
            Part::Painter => "painter",
            Part::First => "first-state",
            Part::Probe => "probe",
            Part::State => "state",
            Part::Waiting => "state-waiting",
            Part::Draw => "draw",
            Part::Gpu => "gpu-and-copy",
            Part::Encode => "encode",
            Part::Finish => "finish",
            Part::Publish => "publish",
        }
    }
}

#[derive(Default)]
struct Sum {
    nanos: AtomicU64,
    times: AtomicU64,
}

pub struct Spent {
    began: Instant,
    frames: AtomicU64,
    moving: AtomicU64,
    parts: [Sum; Part::ALL.len()],
}

impl Default for Spent {
    fn default() -> Self {
        Spent { began: Instant::now(), frames: AtomicU64::new(0), moving: AtomicU64::new(0), parts: Default::default() }
    }
}

impl Spent {
    pub fn time<T>(&self, part: Part, work: impl FnOnce() -> T) -> T {
        let began = Instant::now();
        let out = work();
        self.add(part, began.elapsed());
        out
    }

    pub fn add(&self, part: Part, took: Duration) {
        let sum = &self.parts[part as usize];
        sum.nanos.fetch_add(took.as_nanos() as u64, Ordering::Relaxed);
        sum.times.fetch_add(1, Ordering::Relaxed);
    }

    pub fn moved(&self, frames: u64, took: Duration) {
        self.frames.fetch_add(frames, Ordering::Relaxed);
        self.moving.fetch_add(took.as_nanos() as u64, Ordering::Relaxed);
    }

    pub fn told(&self) {
        if std::env::var_os(PROFILE_ENV).is_some_and(|on| !on.is_empty() && on != "0") {
            eprintln!("export profile {self}");
        }
    }
}

impl fmt::Display for Spent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ms = |nanos: u64| nanos as f64 / 1e6;
        write!(f, "wall {:.1} ms", self.began.elapsed().as_secs_f64() * 1000.0)?;
        let (frames, moving) = (self.frames.load(Ordering::Relaxed), ms(self.moving.load(Ordering::Relaxed)));
        if frames > 0 {
            write!(f, "; {frames} frames after the first in {moving:.1} ms = {:.1} fps", frames as f64 * 1000.0 / moving.max(f64::MIN_POSITIVE))?;
        }
        for part in Part::ALL {
            let sum = &self.parts[part as usize];
            let times = sum.times.load(Ordering::Relaxed);
            if times > 0 {
                let total = ms(sum.nanos.load(Ordering::Relaxed));
                write!(f, "; {} {total:.1} ms / {times} = {:.2}", part.name(), total / times as f64)?;
            }
        }
        Ok(())
    }
}
