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
