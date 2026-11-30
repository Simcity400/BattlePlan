use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use app_state::Token;
use app_state::map::{Camera, CameraMode, MapSurface};
use app_state::session::RecordingId;
use viewer::embed;

pub const NO_CAMPAIGN: &str = "No campaign is shown, so the map has nothing to open.";
pub const NOT_BUILT: &str = "Map widgets and the pop-out map aren’t built in the native app yet.";
pub const STOPPED: &str = "The map stopped";
pub const COULD_NOT_OPEN: &str = "The map couldn’t open this campaign";
pub const DEVICE_LOST: &str = "The graphics device was lost, so the map was closed. Try again to reopen it.";

pub struct Folders {
    pub game: Option<PathBuf>,
    pub user: Option<PathBuf>,
}

struct Held {
    token: Token,
    recording: RecordingId,
    map: Box<embed::Map>,
    camera: Camera,
    shown: Option<embed::Shown>,
    followed: bool,
    fog: Option<bool>,
}

pub struct MapView {
    page: Option<Held>,
    retiring: Vec<Held>,
    wake: Arc<dyn Fn(Duration) + Send + Sync>,
    pub refused: Option<String>,
    pub opened: u64,
    pub destroyed: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Showing {
    pub recording: RecordingId,
    pub shown: Option<(u64, i32, bool)>,
}

fn opened(gpu: &embed::Gpu, format: wgpu::TextureFormat, path: &Path, folders: &Folders, wake: &Arc<dyn Fn(Duration) + Send + Sync>) -> Result<embed::Map, String> {
    let setup = embed::Setup::open(path).map_err(|error| error.to_string())?;
    let setup = match (&folders.game, &folders.user) {
        (Some(game), Some(user)) => setup.folders(game, user),
        _ => setup,
    };
    let wake = Arc::clone(wake);
    Ok(embed::Map::open(gpu, format, setup, move |delay| wake(delay)))
}

impl MapView {
    pub fn new(wake: Arc<dyn Fn(Duration) + Send + Sync>) -> Self {
        Self { page: None, retiring: Vec::new(), wake, refused: None, opened: 0, destroyed: 0 }
    }

    pub fn create(&mut self, surface: MapSurface, token: Token, camera: Camera, shown: Option<(&RecordingId, &Path)>, gpu: &embed::Gpu, format: wgpu::TextureFormat, folders: &Folders) -> Result<(), String> {
        if surface != MapSurface::Page {
            return Err(NOT_BUILT.into());
        }
        let (recording, path) = shown.ok_or(NO_CAMPAIGN)?;
        self.drop_page();
        let mut map = opened(gpu, format, path, folders, &self.wake)?;
        apply(&mut map, &camera);
        self.opened += 1;
        self.page = Some(Held { token, recording: recording.clone(), map: Box::new(map), camera, shown: None, followed: false, fog: None });
        Ok(())
    }

    pub fn configure(&mut self, token: Token, camera: Camera) {
        if let Some(held) = self.page.as_mut().filter(|held| held.token == token) {
            apply(&mut held.map, &camera);
            held.camera = camera;
        }
    }

    pub fn destroy(&mut self, token: Token) {
        if self.page.as_ref().is_some_and(|held| held.token == token) {
            self.drop_page();
        }
    }

    fn drop_page(&mut self) {
        if self.page.take().is_some() {
            self.destroyed += 1;
        }
    }

    pub fn lose_device(&mut self) -> Option<Token> {
        let token = self.page.as_ref().map(|held| held.token);
        self.drop_page();
        token
    }

    pub fn follow(&mut self, shown: Option<(&RecordingId, &Path)>, gpu: &embed::Gpu, format: wgpu::TextureFormat, folders: &Folders) -> Option<(Token, String)> {
        let held = self.page.as_ref()?;
        let (recording, path) = shown?;
        if held.recording == *recording {
            return None;
        }
        let (token, camera) = (held.token, held.camera.clone());
        self.drop_page();
        match opened(gpu, format, path, folders, &self.wake) {
            Ok(mut map) => {
                apply(&mut map, &camera);
                self.opened += 1;
                self.page = Some(Held { token, recording: recording.clone(), map: Box::new(map), camera, shown: None, followed: false, fog: None });
                None
            }
            Err(why) => Some((token, why)),
        }
    }

    pub fn showing(&self) -> Option<Showing> {
        self.page.as_ref().map(|held| Showing { recording: held.recording.clone(), shown: held.shown.map(|shown| (shown.branch, shown.hour, shown.stale)) })
    }

    pub fn input(&mut self, event: egui::Event) {
        if let Some(held) = &mut self.page {
            held.map.input(event);
        }
    }

    pub fn frame(&mut self, view: embed::View) -> (Option<(Token, String)>, Option<Duration>) {
        let Some(held) = self.page.as_mut() else { return (None, None) };
        let output = held.map.frame(view);
        let repaint = output.repaint;
        held.followed |= view.sample.is_some();
        if output.shown.is_some() {
            held.shown = output.shown;
        }
        self.refused = output.clock_refused.clone();
        let Some(why) = held.map.failure() else { return (None, repaint) };
        let (token, ever) = (held.token, held.shown.is_some());
        if let Some(held) = self.page.take() {
            self.retiring.push(held);
            self.destroyed += 1;
        }
        (Some((token, if ever { format!("{STOPPED}: {why}") } else { why })), repaint)
    }

    pub fn prepare(&mut self, encoder: &mut wgpu::CommandEncoder, size: [u32; 2]) -> Vec<wgpu::CommandBuffer> {
        let mut buffers: Vec<wgpu::CommandBuffer> = self.retiring.iter_mut().flat_map(|held| held.map.prepare(encoder, size)).collect();
        buffers.extend(self.page.as_mut().map(|held| held.map.prepare(encoder, size)).unwrap_or_default());
        buffers
    }

    pub fn retired(&mut self) {
        self.retiring.clear();
    }

    pub fn render(&mut self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView) {
        if let Some(held) = &mut self.page {
            held.map.render(encoder, target);
        }
    }

    pub fn fog(&mut self, fog: bool) {
        if let Some(held) = &mut self.page
            && held.fog != Some(fog)
        {
            held.fog = Some(fog);
            held.map.configure(&dashboard_core::protocol::MapOptions { fog, ..Default::default() });
        }
    }

    pub fn is_open(&self) -> bool {
        self.page.is_some()
    }
}

fn apply(map: &mut embed::Map, camera: &Camera) {
    let aircraft = match camera.mode {
        CameraMode::Fly => camera.aircraft.clone(),
        CameraMode::Map | CameraMode::Walk => None,
    };
    map.fly_aircraft(aircraft);
}
