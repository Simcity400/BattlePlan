
pub(crate) mod driver;
mod window;

use crate::{Options, embed};
use eframe::wgpu;
use job_priority::SpawnCarried as _;
use std::{
    any::Any,
    ffi::OsString,
    io,
    panic::{self, AssertUnwindSafe},
    sync::{Arc, Mutex, mpsc},
    thread,
};

pub use window::{Inputs, Window};


pub(crate) const STACK_BYTES: usize = 64 << 20;

#[derive(Clone, Debug, PartialEq)]
pub enum Ending {
    Closed,
    DeviceLost(String),
    Failed(String),
}

impl Ending {
    pub(crate) fn into_error(self) -> io::Error {
        match self {
            Self::Closed => io::Error::other("The map closed"),
            Self::DeviceLost(reason) | Self::Failed(reason) => io::Error::other(reason),
        }
    }
}

#[derive(Clone, Default)]
pub struct Lost(Arc<Mutex<Option<String>>>);

impl Lost {
    pub fn reason(&self) -> Option<String> {
        self.0.lock().unwrap_or_else(|error| error.into_inner()).clone()
    }

    fn lose(&self, reason: String) {
        self.0
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get_or_insert(reason);
    }

    pub fn watch(&self, device: &wgpu::Device, wake: impl Fn() + Send + 'static) {
        let lost = self.clone();
        device.set_device_lost_callback(move |reason, message| {
            let detail = if message.is_empty() { String::new() } else { format!(": {message}") };
            lost.lose(format!("The map lost its graphics device: {reason:?}{detail}"));
            wake();
        });
        let lost = self.clone();
        device.on_uncaptured_error(Arc::new(move |error: wgpu::Error| {
            if lost.reason().is_none() {
                panic!("wgpu error: {error}\n");
            }
        }));
    }
}

fn panic_message(payload: &(dyn Any + Send)) -> &str {
    payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("a panic without a message")
}

thread_local! {
    static PANICKED_AT: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

fn note_panic_locations() {
    static INSTALLED: std::sync::Once = std::sync::Once::new();
    INSTALLED.call_once(|| {
        let previous = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            let at = info.location().map(|at| format!("{}:{}", at.file(), at.line()));
            PANICKED_AT.with(|held| *held.borrow_mut() = at);
            previous(info);
        }));
    });
}

pub(crate) fn contain<T>(lost: &Lost, run: impl FnOnce() -> Result<T, String>) -> Result<T, Ending> {
    note_panic_locations();
    PANICKED_AT.with(|held| held.borrow_mut().take());
    let result = panic::catch_unwind(AssertUnwindSafe(run));
    if let Some(reason) = lost.reason() {
        return Err(Ending::DeviceLost(reason));
    }
    match result {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(reason)) => Err(Ending::Failed(reason)),
        Err(payload) => {
            let message = panic_message(&*payload);
            Err(Ending::Failed(match PANICKED_AT.with(|held| held.borrow_mut().take()) {
                Some(at) => format!("The map stopped: {message} (at {at})"),
                None => format!("The map stopped: {message}"),
            }))
        }
    }
}

pub fn spawn<T: 'static>(
    name: &str,
    run: impl FnOnce(&Lost) -> Result<T, String> + Send + 'static,
    ended: impl FnOnce(Result<T, Ending>) + Send + 'static,
) -> io::Result<()> {
    thread::Builder::new()
        .name(name.into())
        .stack_size(STACK_BYTES)
        .spawn_carried(move || {
            let lost = Lost::default();
            ended(contain(&lost, || run(&lost)));
        })?;
    Ok(())
}

pub(crate) fn run<T: Send + 'static>(
    name: &str,
    run: impl FnOnce(&Lost) -> Result<T, String> + Send + 'static,
) -> io::Result<Result<T, Ending>> {
    let (sent, ended) = mpsc::sync_channel(1);
    spawn(name, run, move |result| {
        let _ = sent.send(result);
    })?;
    ended.recv().map_err(|_| io::Error::other("The map’s thread ended without saying how"))
}

pub(crate) fn window_dump(args: impl Iterator<Item = OsString>, open: crate::OpenCampaign) -> io::Result<()> {
    let options = Options::parse(args, open)?;
    if !options.window_dump || options.out.is_none() || options.replay.is_none() {
        return Err(io::Error::other("--window-dump needs a recording and --out"));
    }
    let (mut config, config_error) = match dashboard_core::config::Config::load() {
        Ok(config) => (config, None),
        Err(error) => (dashboard_core::config::Config::default(), Some(error.to_string())),
    };
    if let Some(path) = &options.game_dir {
        config.game_dir = path.clone();
    }
    if let Some(path) = &options.user_dir {
        config.user_dir = path.clone();
    }
    dump_window(config, options, config_error)
}

pub(crate) fn dump_window(
    config: dashboard_core::config::Config,
    options: Options,
    config_error: Option<String>,
) -> io::Result<()> {
    let background = crate::background_window(std::env::var_os("BATTLEPLAN_VIEWER_PROFILE_BACKGROUND").as_deref());
    let size = options.size;
    windowed("BattlePlan", size, background, "map (window dump)", move |window, inputs, lost| {
        let failure: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let setup = embed::Setup::from_parts(config, options, config_error);
        driver::run(window, inputs, lost, setup, Arc::clone(&failure), None)?;
        match failure.lock().unwrap_or_else(|error| error.into_inner()).take() {
            Some(error) => Err(error),
            None => Ok(()),
        }
    })
}

pub(crate) fn interactive(
    config: dashboard_core::config::Config,
    options: Options,
    config_error: Option<String>,
) -> io::Result<()> {
    let size = options.size;
    windowed("BattlePlan map", size, false, "map (standalone)", move |window, inputs, lost| {
        let failure: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let setup = embed::Setup::from_parts(config, options, config_error);
        driver::run(window, inputs, lost, setup, Arc::clone(&failure), Some(driver::Transport::default()))?;
        match failure.lock().unwrap_or_else(|error| error.into_inner()).take() {
            Some(error) => Err(error),
            None => Ok(()),
        }
    })
}

pub(crate) fn paced_window(
    size: [u32; 2],
    job: impl FnOnce(&Window, Inputs) -> io::Result<()> + Send + 'static,
) -> io::Result<()> {
    windowed("BattlePlan map (paced)", size, false, "map (harness)", move |window, inputs, _lost| {
        job(window, inputs).map_err(|error| error.to_string())
    })
}

fn windowed(
    title: &str,
    size: [u32; 2],
    background: bool,
    name: &'static str,
    job: impl FnOnce(&Window, Inputs, &Lost) -> Result<(), String> + Send + 'static,
) -> io::Result<()> {
    let (sent, ended) = mpsc::sync_channel(1);
    window::run(title, size, background, move |window, inputs| {
        let closing = window.clone();
        let refused = sent.clone();
        let spawned = spawn(
            name,
            move |lost| {
                viewer_runtime::worker_priority::frame_priority();
                job(&window, inputs, lost)
            },
            move |result| {
                closing.destroy();
                let _ = sent.send(result);
            },
        );
        if let Err(error) = spawned {
            let _ = refused.send(Err(Ending::Failed(format!("The map’s thread didn’t start: {error}"))));
        }
    })?;
    ended
        .recv()
        .map_err(|_| io::Error::other("The map’s thread ended without saying how"))?
        .map_err(Ending::into_error)
}
