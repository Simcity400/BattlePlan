use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Extent {
    pub first: i32,
    pub last: i32,
}

impl Extent {
    pub fn holds(&self, position: f64) -> bool {
        position.is_finite() && position >= f64::from(self.first) && position <= f64::from(self.last)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub branch: u64,
    pub position: f64,
    pub playing: bool,
    pub hours_per_second: f64,
    pub generation: u64,
}

impl Sample {
    pub fn hour(&self) -> i32 {
        self.position.floor() as i32
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused(pub String);

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refused {}

pub fn outside(branch: u64, extent: Extent, position: f64) -> Option<Refused> {
    if !position.is_finite() {
        return Some(Refused(format!("Position {position} is not a finite hour")));
    }
    (!extent.holds(position)).then(|| Refused(format!("Position {position} is outside branch {branch} ({}..{})", extent.first, extent.last)))
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Opened {
    branch: u64,
    extent: Extent,
    position: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clock {
    opened: Option<Opened>,
    playing: bool,
    hours_per_second: f64,
    generation: u64,
}

impl Clock {
    pub fn new(hours_per_second: f64) -> Result<Self, Refused> {
        let mut clock = Self { opened: None, playing: false, hours_per_second: 1.0, generation: 0 };
        clock.set_speed(hours_per_second)?;
        Ok(clock)
    }

    pub fn open(&mut self, branch: u64, extent: Extent, position: f64) -> Result<(), Refused> {
        if extent.first > extent.last {
            return Err(Refused(format!("Branch {branch} holds no hour ({}..{})", extent.first, extent.last)));
        }
        if let Some(refused) = outside(branch, extent, position) {
            return Err(refused);
        }
        self.opened = Some(Opened { branch, extent, position });
        self.generation += 1;
        self.playing &= position < f64::from(extent.last);
        Ok(())
    }

    pub fn extend(&mut self, branch: u64, extent: Extent) -> Result<(), Refused> {
        if extent.first > extent.last {
            return Err(Refused(format!("Branch {branch} holds no hour ({}..{})", extent.first, extent.last)));
        }
        let Some(opened) = &mut self.opened else { return Err(Refused("The clock has no branch open".into())) };
        if opened.branch != branch {
            return Err(Refused(format!("Branch {branch} is not open")));
        }
        if let Some(refused) = outside(branch, extent, opened.position) {
            return Err(refused);
        }
        opened.extent = extent;
        self.playing &= opened.position < f64::from(extent.last);
        Ok(())
    }

    pub fn seek(&mut self, position: f64) -> Result<(), Refused> {
        let Some(opened) = &mut self.opened else { return Err(Refused("The clock has no branch open".into())) };
        if let Some(refused) = outside(opened.branch, opened.extent, position) {
            return Err(refused);
        }
        opened.position = position;
        self.generation += 1;
        self.playing &= position < f64::from(opened.extent.last);
        Ok(())
    }

    pub fn play(&mut self) {
        self.playing = self.opened.is_some_and(|opened| opened.position < f64::from(opened.extent.last));
    }

    pub fn pause(&mut self) {
        self.playing = false;
    }

    pub fn set_speed(&mut self, hours_per_second: f64) -> Result<(), Refused> {
        if !(hours_per_second.is_finite() && hours_per_second > 0.0) {
            return Err(Refused(format!("Speed {hours_per_second} hours a second cannot play")));
        }
        self.hours_per_second = hours_per_second;
        Ok(())
    }

    pub fn advance(&mut self, seconds: f64) {
        let Some(opened) = &mut self.opened else { return };
        if !self.playing || !(seconds.is_finite() && seconds > 0.0) {
            return;
        }
        let last = f64::from(opened.extent.last);
        let position = opened.position + seconds * self.hours_per_second;
        if position.is_finite() && position < last {
            opened.position = position;
        } else {
            opened.position = last;
            self.playing = false;
        }
    }

    pub fn sample(&self) -> Option<Sample> {
        let opened = self.opened?;
        Some(Sample { branch: opened.branch, position: opened.position, playing: self.playing, hours_per_second: self.hours_per_second, generation: self.generation })
    }

    pub fn extent(&self) -> Option<Extent> {
        self.opened.map(|opened| opened.extent)
    }

    pub fn hours_per_second(&self) -> f64 {
        self.hours_per_second
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXTENT: Extent = Extent { first: 0, last: 11 };

    #[derive(Clone, Copy, Debug)]
    enum Op {
        Open(u64, f64),
        Seek(f64),
        Play,
        Pause,
        Speed(f64),
        Advance(f64),
    }

    fn apply(clock: &mut Clock, op: Op) -> Result<(), Refused> {
        match op {
            Op::Open(branch, position) => clock.open(branch, EXTENT, position),
            Op::Seek(position) => clock.seek(position),
            Op::Play => {
                clock.play();
                Ok(())
            }
            Op::Pause => {
                clock.pause();
                Ok(())
            }
            Op::Speed(speed) => clock.set_speed(speed),
            Op::Advance(seconds) => {
                clock.advance(seconds);
                Ok(())
            }
        }
    }

    fn at(branch: u64, position: f64, playing: bool, hours_per_second: f64, generation: u64) -> Option<Sample> {
        Some(Sample { branch, position, playing, hours_per_second, generation })
    }

    #[test]
    fn each_operation_gives_its_sample() {
        use Op::*;
        let rows: &[(Op, Result<(), &str>, Option<Sample>)] = &[
            (Play, Ok(()), None),
            (Advance(1.0), Ok(()), None),
            (Seek(3.0), Err("The clock has no branch open"), None),
            (Open(1, 2.0), Ok(()), at(1, 2.0, false, 2.0, 1)),
            (Advance(1.0), Ok(()), at(1, 2.0, false, 2.0, 1)),
            (Play, Ok(()), at(1, 2.0, true, 2.0, 1)),
            (Advance(1.5), Ok(()), at(1, 5.0, true, 2.0, 1)),
            (Speed(0.0), Err("Speed 0 hours a second cannot play"), at(1, 5.0, true, 2.0, 1)),
            (Speed(-1.0), Err("Speed -1 hours a second cannot play"), at(1, 5.0, true, 2.0, 1)),
            (Speed(f64::INFINITY), Err("Speed inf hours a second cannot play"), at(1, 5.0, true, 2.0, 1)),
            (Speed(4.0), Ok(()), at(1, 5.0, true, 4.0, 1)),
            (Advance(f64::NAN), Ok(()), at(1, 5.0, true, 4.0, 1)),
            (Advance(-1.0), Ok(()), at(1, 5.0, true, 4.0, 1)),
            (Seek(12.0), Err("Position 12 is outside branch 1 (0..11)"), at(1, 5.0, true, 4.0, 1)),
            (Seek(f64::NAN), Err("Position NaN is not a finite hour"), at(1, 5.0, true, 4.0, 1)),
            (Seek(8.0), Ok(()), at(1, 8.0, true, 4.0, 2)),
            (Advance(10.0), Ok(()), at(1, 11.0, false, 4.0, 2)),
            (Play, Ok(()), at(1, 11.0, false, 4.0, 2)),
            (Seek(4.75), Ok(()), at(1, 4.75, false, 4.0, 3)),
            (Play, Ok(()), at(1, 4.75, true, 4.0, 3)),
            (Seek(11.0), Ok(()), at(1, 11.0, false, 4.0, 4)),
            (Seek(10.0), Ok(()), at(1, 10.0, false, 4.0, 5)),
            (Play, Ok(()), at(1, 10.0, true, 4.0, 5)),
            (Open(2, 3.0), Ok(()), at(2, 3.0, true, 4.0, 6)),
            (Pause, Ok(()), at(2, 3.0, false, 4.0, 6)),
            (Open(3, -1.0), Err("Position -1 is outside branch 3 (0..11)"), at(2, 3.0, false, 4.0, 6)),
        ];
        let mut clock = Clock::new(2.0).unwrap();
        for (at, (op, result, sample)) in rows.iter().enumerate() {
            assert_eq!(apply(&mut clock, *op).map_err(|refused| refused.0), result.map_err(str::to_owned), "row {at}: {op:?}");
            assert_eq!(clock.sample(), *sample, "row {at}: {op:?}");
        }
        assert_eq!(Clock::new(0.0), Err(Refused("Speed 0 hours a second cannot play".into())));
        assert_eq!(Clock::new(1.0).unwrap().open(1, Extent { first: 5, last: 3 }, 4.0), Err(Refused("Branch 1 holds no hour (5..3)".into())));
        let mut live = Clock::new(2.0).unwrap();
        live.open(1, Extent { first: 0, last: 10 }, 5.0).unwrap();
        let before = live.sample().unwrap();
        live.extend(1, Extent { first: 0, last: 20 }).unwrap();
        let after = live.sample().unwrap();
        assert_eq!(after.generation, before.generation, "extending a live branch keeps its generation");
        assert_eq!(live.extent(), Some(Extent { first: 0, last: 20 }));
    }

    #[test]
    fn every_sample_is_finite_inside_its_extent_and_a_playing_clock_can_still_advance() {
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let values = [-1.0, 0.0, 0.25, 4.75, 10.999, 11.0, 11.5, f64::NAN, f64::INFINITY, -f64::INFINITY, 1e300];
        for _ in 0..2_000 {
            let mut clock = Clock::new(1.0).unwrap();
            for _ in 0..40 {
                let value = values[(next() % values.len() as u64) as usize];
                let op = match next() % 6 {
                    0 => Op::Open(next() % 3, value),
                    1 => Op::Seek(value),
                    2 => Op::Play,
                    3 => Op::Pause,
                    4 => Op::Speed(value),
                    _ => Op::Advance(value),
                };
                let before = clock.sample();
                if apply(&mut clock, op).is_err() {
                    assert_eq!(clock.sample(), before, "a refused {op:?} changes nothing");
                }
                if let Some(sample) = clock.sample() {
                    assert!(EXTENT.holds(sample.position), "{op:?} gave {sample:?}");
                    assert!(sample.hours_per_second.is_finite() && sample.hours_per_second > 0.0, "{op:?} gave {sample:?}");
                    assert!(!sample.playing || sample.position < f64::from(EXTENT.last), "{op:?} gave {sample:?}");
                }
            }
        }
    }
}
