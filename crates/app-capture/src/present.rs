#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Pace {
    Wait(f64),
    Step { dt: f64, skipped: u64 },
}

pub struct Pacer {
    fifo: bool,
    shown: u64,
    played: f64,
}

impl Pacer {
    pub fn new(fifo: bool) -> Self {
        Pacer { fifo, shown: 0, played: 0.0 }
    }

    pub fn shown(&self) -> u64 {
        self.shown
    }

    pub fn played(&self) -> f64 {
        self.played
    }

    pub fn pace(&mut self, elapsed: f64) -> Pace {
        let (target, skipped) = if self.fifo {
            let due = (elapsed * 60.0).floor() as u64 + 1;
            if due <= self.shown {
                return Pace::Wait(self.shown as f64 / 60.0 - elapsed);
            }
            let skipped = due - self.shown - 1;
            self.shown = due;
            ((due - 1) as f64 / 60.0, skipped)
        } else {
            self.shown += 1;
            (elapsed, 0)
        };
        let dt = (target - self.played).max(0.0);
        self.played = self.played.max(target);
        Pace::Step { dt, skipped }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Acquired {
    Frame,
    Suboptimal,
    Timeout,
    Occluded,
    Outdated,
    Lost,
    Validation,
}

impl Acquired {
    pub fn of(c: &wgpu::CurrentSurfaceTexture) -> Self {
        match c {
            wgpu::CurrentSurfaceTexture::Success(_) => Acquired::Frame,
            wgpu::CurrentSurfaceTexture::Suboptimal(_) => Acquired::Suboptimal,
            wgpu::CurrentSurfaceTexture::Timeout => Acquired::Timeout,
            wgpu::CurrentSurfaceTexture::Occluded => Acquired::Occluded,
            wgpu::CurrentSurfaceTexture::Outdated => Acquired::Outdated,
            wgpu::CurrentSurfaceTexture::Lost => Acquired::Lost,
            wgpu::CurrentSurfaceTexture::Validation => Acquired::Validation,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SurfaceAction {
    Draw,
    DrawThenReconfigure,
    Skip,
    Reconfigure,
    Recreate,
    End(&'static str),
}

#[derive(Default)]
pub struct SurfaceState {
    lost: bool,
}

impl SurfaceState {
    pub fn after(&mut self, a: Acquired) -> SurfaceAction {
        let lost = self.lost;
        match a {
            Acquired::Frame | Acquired::Suboptimal => self.lost = false,
            Acquired::Lost => self.lost = true,
            _ => {}
        }
        match a {
            Acquired::Frame => SurfaceAction::Draw,
            Acquired::Suboptimal => SurfaceAction::DrawThenReconfigure,
            Acquired::Timeout | Acquired::Occluded => SurfaceAction::Skip,
            Acquired::Outdated => SurfaceAction::Reconfigure,
            Acquired::Lost if lost => SurfaceAction::End("surface lost"),
            Acquired::Lost => SurfaceAction::Recreate,
            Acquired::Validation => SurfaceAction::End("surface validation error"),
        }
    }
}

pub fn present_mode(fifo: bool, offered: &[wgpu::PresentMode]) -> Result<wgpu::PresentMode, String> {
    let want = if fifo { wgpu::PresentMode::Fifo } else { wgpu::PresentMode::Immediate };
    if offered.contains(&want) { Ok(want) } else { Err(format!("present mode {want:?} is unsupported by this surface, which offers {offered:?}")) }
}

pub fn interval_summary(intervals: &mut [f64]) -> Option<[f64; 4]> {
    if intervals.is_empty() {
        return None;
    }
    intervals.sort_by(f64::total_cmp);
    let pct = |p: f64| intervals[((intervals.len() - 1) as f64 * p).round() as usize];
    Some([pct(0.5), pct(0.95), pct(0.99), pct(1.0)])
}
