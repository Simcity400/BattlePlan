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

