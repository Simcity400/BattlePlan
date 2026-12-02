use crate::{compress::Jobs, model::Reply, panel::Area, recordings::Library, snapshot::Snapshot, tray, worker::Recorder};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

pub enum AppEvent {
    Status(Box<Snapshot>),
    Recordings,
    Settings,
    Tray,
    Open { prompted: bool },
    Toggle(Option<Area>),
    Menu(tray::Item),
    Update(Box<app_update::UpdateState>),
    Reply(String, Reply),
    Access(egui_winit::accesskit_winit::Event),
    Exit,
}

impl From<egui_winit::accesskit_winit::Event> for AppEvent {
    fn from(event: egui_winit::accesskit_winit::Event) -> Self {
        Self::Access(event)
    }
}

pub type Send = Box<dyn Fn(AppEvent) + std::marker::Send + Sync>;

#[derive(Clone)]
pub struct Host(Arc<Shared>);

struct Shared {
    send: Send,
    recorder: Arc<Recorder>,
    jobs: Arc<Jobs>,
    library: Library,
    tray: Mutex<tray::Tray>,
    updates: OnceLock<Result<Arc<app_update::Updates>, String>>,
}

impl Host {
    pub fn new(send: Send, recorder: Arc<Recorder>, jobs: Arc<Jobs>) -> Self {
        Self(Arc::new(Shared { send, recorder, jobs, library: Library::default(), tray: Mutex::default(), updates: OnceLock::new() }))
    }

    pub fn send(&self, event: AppEvent) {
        (self.0.send)(event);
    }

    pub fn recorder(&self) -> &Arc<Recorder> {
        &self.0.recorder
    }

    pub fn jobs(&self) -> &Arc<Jobs> {
        &self.0.jobs
    }

    pub fn library(&self) -> &Library {
        &self.0.library
    }

    pub fn tray(&self) -> MutexGuard<'_, tray::Tray> {
        self.0.tray.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn status(&self, snapshot: &Snapshot) {
        self.send(AppEvent::Status(Box::new(snapshot.clone())));
    }

    pub fn open_panel(&self, prompted: bool) {
        self.send(AppEvent::Open { prompted });
    }

    pub fn updates_started(&self, updates: Result<Arc<app_update::Updates>, String>) {
        let _ = self.0.updates.set(updates);
    }

    pub fn updates(&self) -> Option<Result<Arc<app_update::Updates>, String>> {
        self.0.updates.get().cloned()
    }
}
