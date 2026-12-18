use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Work {
    pub job: u64,
    pub generation: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum FrameKeyKind {
    #[default]
    Screen,
    Recorded,
    GapCard,
    SkipCutCard,
    Still,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct FrameKey {
    pub job: u64,
    pub generation: u64,
    pub frame_index: u64,
    pub kind: FrameKeyKind,
    pub axis_hour: Option<i32>,
    pub fraction_bits: u64,
}

impl FrameKey {
    pub fn new(work: Work, frame_index: u64, kind: FrameKeyKind, axis_hour: Option<i32>, fraction: f64) -> Self {
        Self {
            job: work.job,
            generation: work.generation,
            frame_index,
            kind,
            axis_hour,
            fraction_bits: canonical_fraction_bits(fraction),
        }
    }

    pub fn screen(frame_index: u64) -> Self {
        Self::new(Work::default(), frame_index, FrameKeyKind::Screen, None, 0.0)
    }

    pub fn work(self) -> Work {
        Work { job: self.job, generation: self.generation }
    }

    pub fn fraction(self) -> f64 {
        f64::from_bits(self.fraction_bits)
    }
}

pub fn canonical_fraction_bits(fraction: f64) -> u64 {
    if fraction == 0.0 {
        0.0_f64.to_bits()
    } else {
        fraction.to_bits()
    }
}
