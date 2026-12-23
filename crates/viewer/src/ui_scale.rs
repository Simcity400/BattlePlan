use eframe::wgpu;
use job_priority::SpawnCarried as _;
use std::sync::{
    Arc, Mutex, OnceLock,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

use dashboard_core::protocol::MAP_UI_SCALE_RANGE;
use content_reader_settings::{settings::Desktop, settings::Display};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Setting {
    #[default]
    MatchGame,
    Manual(f32),
}

pub(crate) const PRESENTATION_FILTER: wgpu::FilterMode = wgpu::FilterMode::Linear;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Raster {
    pub ui_scale: f32,
    pub stretch: f32,
}

impl Raster {
    pub fn direct(ui_scale: f32) -> Self {
        Self {
            ui_scale,
            stretch: 1.0,
        }
    }

    pub fn screen_scale(self) -> f32 {
        self.ui_scale * self.stretch
    }

    pub fn target(self, physical: [u32; 2]) -> [u32; 2] {
        physical.map(|extent| (extent as f32 / self.stretch).round().max(1.0) as u32)
    }
}

impl Setting {
    pub(crate) fn resolve_raster(
        self,
        display: Result<&Display, &str>,
        monitors: Result<&[Result<Desktop, String>], &str>,
    ) -> (Raster, Option<String>) {
        let (screen_scale, note) = self.resolve(display, monitors);
        (Raster::direct(screen_scale), note)
    }

    pub fn resolve(
        self,
        display: Result<&Display, &str>,
        monitors: Result<&[Result<Desktop, String>], &str>,
    ) -> (f32, Option<String>) {
        let fallback = |why: String| {
            (
                1.0,
                Some(format!(
                    "Map UI scale: {why}; drawing the map interface at 1.0."
                )),
            )
        };
        let display = match (self, display) {
            (Self::Manual(scale), _) => return (scale, None),
            (Self::MatchGame, Ok(display)) => display,
            (Self::MatchGame, Err(error)) => {
                return fallback(format!(
                    "the game's display settings are unavailable ({error})"
                ));
            }
        };
        let monitors = match monitors {
            Ok(monitors) => monitors,
            Err(error) => return fallback(format!("the monitors are unavailable ({error})")),
        };
        match display.screen_scale_result(monitors) {
            Ok(scale) if viewer_gpu::ui_scale::valid(scale) => (scale, None),
            Ok(scale) => fallback(format!(
                "the game's scale works out to {scale}, outside the viewer's {:.1}-{:.1}",
                MAP_UI_SCALE_RANGE.start(),
                MAP_UI_SCALE_RANGE.end()
            )),
            Err(why) => fallback(why),
        }
    }
}

struct MonitorState {
    generation: AtomicU64,
    monitors: Mutex<Arc<Result<Vec<Result<Desktop, String>>, String>>>,
    reading: AtomicBool,
    again: AtomicBool,
}

fn monitor_state() -> &'static MonitorState {
    static STATE: OnceLock<MonitorState> = OnceLock::new();
    STATE.get_or_init(|| MonitorState {
        generation: AtomicU64::new(0),
        monitors: Mutex::new(Arc::new(Err("the monitors have not been read yet".into()))),
        reading: AtomicBool::new(false),
        again: AtomicBool::new(false),
    })
}

pub(crate) fn refresh_monitors(wake: impl Fn() + Send + 'static) {
    let state = monitor_state();
    state.again.store(true, Ordering::Release);
    if state.reading.swap(true, Ordering::AcqRel) {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("monitors".into())
        .spawn_carried(move || {
            let state = monitor_state();
            loop {
                while state.again.swap(false, Ordering::AcqRel) {
                    let read = viewer_runtime::errors::caught(content_reader_settings::settings::desktops)
                        .map_err(|why| format!("reading the monitors panicked: {why}"))
                        .and_then(|read| read.map_err(|error| error.to_string()));
                    *state
                        .monitors
                        .lock()
                        .unwrap_or_else(|error| error.into_inner()) = Arc::new(read);
                    state.generation.fetch_add(1, Ordering::AcqRel);
                }
                state.reading.store(false, Ordering::Release);
                if !state.again.load(Ordering::Acquire)
                    || state.reading.swap(true, Ordering::AcqRel)
                {
                    break;
                }
            }
            wake();
        });
    if spawned.is_err() {
        state.reading.store(false, Ordering::Release);
    }
}

pub(crate) fn monitors_generation() -> u64 {
    monitor_state().generation.load(Ordering::Acquire)
}

pub fn monitors() -> Arc<Result<Vec<Result<Desktop, String>>, String>> {
    Arc::clone(
        &monitor_state()
            .monitors
            .lock()
            .unwrap_or_else(|error| error.into_inner()),
    )
}
