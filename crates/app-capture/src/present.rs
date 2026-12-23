use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Pace {
    Wait(f64),
    Step { dt: f64, skipped: u64 },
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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refused {
    Again,
    Anew,
    End,
}

pub const SET_UP_WITHIN: Duration = Duration::from_secs(5);

#[derive(Default)]
pub struct SurfaceState {
    lost: bool,
    refused: Option<Duration>,
}

impl SurfaceState {
    pub fn refused(&mut self, now: Duration) -> Refused {
        match self.refused {
            None => {
                self.refused = Some(now);
                Refused::Again
            }
            Some(since) if now.saturating_sub(since) >= SET_UP_WITHIN => Refused::End,
            Some(_) => Refused::Anew,
        }
    }

    pub fn is_refused(&self) -> bool {
        self.refused.is_some()
    }

    pub fn set_up(&mut self) {
        self.refused = None;
    }

    pub fn after(&mut self, a: Acquired, device_lost: bool) -> SurfaceAction {
        let lost = self.lost;
        match a {
            Acquired::Frame | Acquired::Suboptimal => self.lost = false,
            Acquired::Lost => self.lost = true,
            Acquired::Validation if device_lost => self.lost = true,
            _ => {}
        }
        match a {
            Acquired::Frame => SurfaceAction::Draw,
            Acquired::Suboptimal => SurfaceAction::DrawThenReconfigure,
            Acquired::Timeout | Acquired::Occluded => SurfaceAction::Skip,
            Acquired::Outdated => SurfaceAction::Reconfigure,
            Acquired::Lost if lost => SurfaceAction::End("surface lost"),
            Acquired::Lost => SurfaceAction::Recreate,
            Acquired::Validation if device_lost && lost => SurfaceAction::End("the graphics driver failed again as soon as it was started anew"),
            Acquired::Validation if device_lost => SurfaceAction::Skip,
            Acquired::Validation => SurfaceAction::End("surface validation error"),
        }
    }
}

pub fn present_mode(fifo: bool, offered: &[wgpu::PresentMode]) -> Result<wgpu::PresentMode, String> {
    let want = if fifo { wgpu::PresentMode::Fifo } else { wgpu::PresentMode::Immediate };
    if offered.contains(&want) { Ok(want) } else { Err(format!("present mode {want:?} is unsupported by this surface, which offers {offered:?}")) }
}

