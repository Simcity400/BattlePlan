use crate::{model::Reply, panel::Area, recordings::Library, snapshot::Snapshot, tray, worker::Recorder};
use replay::campaign::recorded::{OpenControl, Recorded};
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdatingRecording {
    pub quantity: String,
    pub hover: Option<String>,
}

pub enum AppEvent {
    Status(Box<Snapshot>),
    Recordings,
    Settings,
    Tray,
    Open { prompted: bool },
    Toggle(Option<Area>, u32),
    Menu(tray::Item),
    Update(Box<app_update::UpdateState>),
    Updating(Option<UpdatingRecording>),
    Reply(String, Box<Reply>),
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
    library: Library,
    tray: Mutex<tray::Tray>,
    updates: OnceLock<Result<Arc<app_update::Updates>, String>>,
    updating: Mutex<Option<UpdatingRecording>>,
    cancel_updates: Arc<AtomicBool>,
}

impl Host {
    pub fn new(send: Send, recorder: Arc<Recorder>) -> Self {
        Self(Arc::new(Shared {
            send,
            recorder,
            library: Library::default(),
            tray: Mutex::default(),
            updates: OnceLock::new(),
            updating: Mutex::new(None),
            cancel_updates: Arc::new(AtomicBool::new(false)),
        }))
    }

    pub fn send(&self, event: AppEvent) {
        (self.0.send)(event);
    }

    pub fn recorder(&self) -> &Arc<Recorder> {
        &self.0.recorder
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

    pub fn updating(&self) -> Option<UpdatingRecording> {
        self.0.updating.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub fn set_updating(&self, updating: Option<UpdatingRecording>) {
        *self.0.updating.lock().unwrap_or_else(PoisonError::into_inner) = updating.clone();
        self.send(AppEvent::Updating(updating));
    }

    pub fn cancel_updates(&self) {
        self.0.cancel_updates.store(true, Ordering::Release);
    }

    pub fn open_recorded(&self, path: &Path) -> io::Result<Recorded> {
        let host = self.clone();
        let control = OpenControl {
            cancel: Some(Arc::clone(&self.0.cancel_updates)),
            progress: Some(Arc::new(move |update| {
                host.set_updating(Some(UpdatingRecording {
                    quantity: update.quantity(),
                    hover: update.hover_stale_names(),
                }));
            })),
        };
        let result = Recorded::open_path_with(path, &control);
        if self.updating().is_some() {
            self.set_updating(None);
        }
        result
    }
}
