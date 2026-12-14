use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use app_state::Token;
use app_state::export::Exporting;

use super::{Control, CANCELLED};

enum Request {
    Independent,
    Dialog(Token),
    SizeProbe,
}

#[derive(Default)]
struct Live {
    closing: bool,
    held: bool,
    next: u64,
    running: Vec<(u64, Request, Control)>,
}

#[derive(Clone, Default)]
pub struct Previews(Arc<(Mutex<Live>, Condvar)>);

pub struct Preview {
    pub(crate) id: u64,
    pub control: Control,
    previews: Previews,
}

impl Previews {
    fn live(&self) -> MutexGuard<'_, Live> {
        self.0 .0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn begin(&self) -> Result<Preview, String> {
        self.register(Request::Independent).start()
    }

    pub(crate) fn queue(&self, token: Token) -> Preview {
        self.register(Request::Dialog(token))
    }

    pub(crate) fn queue_size_probe(&self) -> Preview {
        self.register(Request::SizeProbe)
    }

    fn register(&self, request: Request) -> Preview {
        let mut live = self.live();
        let id = live.next;
        live.next += 1;
        let control = Control::default();
        live.running.push((id, request, control.clone()));
        Preview { id, control, previews: self.clone() }
    }

    pub(crate) fn cancel_superseded(&self, state: &Exporting, size_probe: Option<u64>) {
        let current = match state {
            Exporting::Configuring { preview, .. } => preview.rendering(),
            _ => None,
        };
        let mut live = self.live();
        let before = live.running.len();
        live.running.retain(|(id, request, control)| {
            let keep = match request {
                Request::Independent => true,
                Request::Dialog(token) => Some(*token) == current,
                Request::SizeProbe => Some(*id) == size_probe,
            };
            if !keep {
                control.cancel();
            }
            keep
        });
        if live.running.len() != before {
            drop(live);
            self.0 .1.notify_all();
        }
    }

    pub fn hold(&self) {
        self.live().held = true;
    }

    pub fn close(&self) {
        let mut live = self.live();
        live.closing = true;
        for (_, _, control) in &live.running {
            control.cancel();
        }
        drop(live);
        self.0 .1.notify_all();
    }
}

impl Preview {
    pub(crate) fn start(self) -> Result<Self, String> {
        let mut live = self.previews.live();
        while live.held && !live.closing && !self.control.cancelled() {
            live = self.previews.0 .1.wait(live).unwrap_or_else(PoisonError::into_inner);
        }
        if live.closing || self.control.cancelled() {
            return Err(CANCELLED.to_owned());
        }
        drop(live);
        Ok(self)
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        self.previews.live().running.retain(|(id, _, _)| *id != self.id);
    }
}

pub struct PreviewTask {
    pub token: Token,
    pub queued: Preview,
    pub inputs: super::Inputs,
    pub reader: Arc<crate::io::Reader>,
    pub device: super::Device,
    pub text: Arc<scene_text::TextSystem>,
    pub art: Box<dyn FnOnce() -> Option<Arc<dyn crate::art::Loader>> + Send>,
    pub published: Arc<crate::publish::Published>,
    pub work: video_export::Work,
    pub hour: i32,
}

pub struct PreviewDone {
    pub token: Token,
    pub result: Result<super::PreviewTexture, String>,
    pub render_ms: f64,
}

#[derive(Default)]
struct WorkerState {
    pending: Option<PreviewTask>,
    running: bool,
    clear: bool,
    shutdown: bool,
}

pub struct PreviewWorker {
    shared: Arc<(Mutex<WorkerState>, Condvar)>,
    done: std::sync::mpsc::Receiver<PreviewDone>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl PreviewWorker {
    pub fn spawn(wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let shared = Arc::new((Mutex::new(WorkerState::default()), Condvar::new()));
        let worker_shared = Arc::clone(&shared);
        let (tx, rx) = std::sync::mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("export-preview".to_owned())
            .stack_size(app_base::pool::FRAME_STACK)
            .spawn(move || {
                let mut session: Option<super::PreviewSession> = None;
                loop {
                    let task = {
                        let mut state = worker_shared.0.lock().unwrap_or_else(PoisonError::into_inner);
                        loop {
                            if state.shutdown {
                                drop(state);
                                drop(session);
                                return;
                            }
                            if state.clear {
                                state.clear = false;
                                state.pending = None;
                                drop(state);
                                session = None;
                                state = worker_shared.0.lock().unwrap_or_else(PoisonError::into_inner);
                                worker_shared.1.notify_all();
                                continue;
                            }
                            if let Some(task) = state.pending.take() {
                                state.running = true;
                                break task;
                            }
                            state = worker_shared.1.wait(state).unwrap_or_else(PoisonError::into_inner);
                        }
                    };
                    let started = std::time::Instant::now();
                    let token = task.token;
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<super::PreviewTexture, String> {
                        let preview = task.queued.start()?;
                        let key = super::PreviewKey::of(&task.inputs, &task.reader);
                        let reuse = session.as_ref().is_some_and(|held| held.matches(&key));
                        if !reuse {
                            session = None;
                            let art = (task.art)();
                            let built = super::PreviewSession::new(
                                key,
                                task.inputs,
                                task.reader,
                                task.device,
                                task.text,
                                art,
                                task.published,
                                &preview.control,
                                task.work,
                            )?;
                            session = Some(built);
                        } else if let Some(held) = session.as_mut() {
                            held.update_dynamic(&task.inputs.job);
                        }
                        let held = session.as_mut().expect("preview session built above");
                        held.render(task.hour, task.work, &preview.control)
                    }))
                    .unwrap_or_else(|_| Err("The export preview stopped unexpectedly".to_owned()));
                    if let Err(ref why) = result
                        && why != CANCELLED
                    {
                        session = None;
                    }
                    let render_ms = started.elapsed().as_secs_f64() * 1000.0;
                    let _ = tx.send(PreviewDone { token, result, render_ms });
                    (wake)();
                    let mut state = worker_shared.0.lock().unwrap_or_else(PoisonError::into_inner);
                    state.running = false;
                    worker_shared.1.notify_all();
                }
            })
            .expect("export-preview worker thread");
        Self { shared, done: rx, thread: Some(thread) }
    }

    pub fn submit(&self, task: PreviewTask) {
        let mut state = self.shared.0.lock().unwrap_or_else(PoisonError::into_inner);
        state.clear = false;
        state.pending = Some(task);
        self.shared.1.notify_all();
    }

    pub fn clear(&self) {
        let mut state = self.shared.0.lock().unwrap_or_else(PoisonError::into_inner);
        state.pending = None;
        state.clear = true;
        self.shared.1.notify_all();
    }

    pub fn clear_sync(&self) {
        let mut state = self.shared.0.lock().unwrap_or_else(PoisonError::into_inner);
        state.pending = None;
        state.clear = true;
        self.shared.1.notify_all();
        while state.running || state.clear {
            state = self.shared.1.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
        drop(state);
        while self.done.try_recv().is_ok() {}
    }

    pub fn in_flight(&self) -> bool {
        let state = self.shared.0.lock().unwrap_or_else(PoisonError::into_inner);
        state.pending.is_some() || state.running
    }

    pub fn wait_idle(&self) {
        let mut state = self.shared.0.lock().unwrap_or_else(PoisonError::into_inner);
        while state.pending.is_some() || state.running {
            state = self.shared.1.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
    }

    pub fn finished(&self) -> Vec<PreviewDone> {
        let mut out = Vec::new();
        while let Ok(done) = self.done.try_recv() {
            out.push(done);
        }
        out
    }

    pub fn shutdown(&mut self) {
        {
            let mut state = self.shared.0.lock().unwrap_or_else(PoisonError::into_inner);
            state.pending = None;
            state.shutdown = true;
            self.shared.1.notify_all();
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for PreviewWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_state::Machine;
    use app_state::export::{Export, ExportEffect, ExportEvent, Framed, Target};

    #[test]
    fn the_dialog_retires_queued_and_running_previews_when_replaced_dismissed_or_exporting() {
        let previews = Previews::default();
        let unrelated = previews.begin().expect("a thumbnail");
        let mut export = Export::default();
        let open = ExportEvent::Configure {
            recording: app_state::session::RecordingId("campaign".to_owned()),
            branch: 1,
            extent: playback_clock::Extent { first: 0, last: 100 },
            target: Target::Map,
            framed: Framed::default(),
        };
        let request = |export: &mut Export, event| {
            let effects = export.step(event).effects();
            let [ExportEffect::RenderPreview { token, .. }] = effects.as_slice() else { panic!("expected a preview") };
            let queued = previews.queue(*token);
            previews.cancel_superseded(export.state(), None);
            queued
        };
        export.step(open.clone());
        let first = request(&mut export, ExportEvent::Preview).start().expect("the dialog preview");
        export.step(ExportEvent::Seek(10));
        export.step(ExportEvent::Seek(20));
        previews.cancel_superseded(export.state(), None);
        assert!(!first.control.cancelled(), "continuous seeking lets a compatible dialog preview finish instead of starving it");
        let Some(first_token) = (match export.state() {
            Exporting::Configuring { preview, .. } => preview.rendering(),
            _ => None,
        }) else {
            panic!("the compatible preview stays active")
        };
        let follow_up = export.step(ExportEvent::PreviewShown { token: first_token }).effects();
        let [ExportEffect::RenderPreview { token: coalesced_token, job }] = follow_up.as_slice() else {
            panic!("finishing a compatible render immediately schedules one coalesced render for the latest hour")
        };
        assert_eq!(job.preview_hour(), 20);
        let coalesced = previews.queue(*coalesced_token).start().expect("the coalesced preview");
        previews.cancel_superseded(export.state(), None);
        assert!(!coalesced.control.cancelled());
        let whole = request(&mut export, ExportEvent::PreviewWhole).start().expect("the crop preview");
        assert!(coalesced.control.cancelled());
        export.step(ExportEvent::Seek(25));
        previews.cancel_superseded(export.state(), None);
        assert!(whole.control.cancelled());

        let queued = request(&mut export, ExportEvent::Preview);
        let first = previews.queue_size_probe().start().expect("a file size estimate");
        let estimate = previews.queue_size_probe();
        previews.cancel_superseded(export.state(), Some(estimate.id));
        assert!(first.control.cancelled(), "a new sample replaces the first estimate");
        assert!(!estimate.control.cancelled() && !queued.control.cancelled());
        export.step(ExportEvent::Dismiss);
        previews.cancel_superseded(export.state(), None);
        assert_eq!(queued.start().err().as_deref(), Some(CANCELLED));
        assert_eq!(estimate.start().err().as_deref(), Some(CANCELLED));

        export.step(open);
        export.step(ExportEvent::Destination("clip.mp4".into()));
        let running = request(&mut export, ExportEvent::Preview).start().expect("the new preview");
        let sizing = previews.queue_size_probe().start().expect("a new estimate");
        export.step(ExportEvent::Start);
        assert!(export.running());
        previews.cancel_superseded(export.state(), None);
        assert!(running.control.cancelled());
        assert!(sizing.control.cancelled());
        assert!(!unrelated.control.cancelled());
    }

    #[test]
    fn closing_cancels_running_previews_frees_held_ones_and_refuses_new_ones() {
        let previews = Previews::default();
        let running = previews.begin().unwrap_or_else(|why| panic!("{why}"));
        previews.hold();
        let held = std::thread::spawn({
            let previews = previews.clone();
            move || previews.begin().map(drop)
        });
        previews.close();
        assert!(running.control.cancelled(), "a preview already running is cancelled");
        assert_eq!(held.join().ok(), Some(Err(CANCELLED.to_owned())), "a preview held at its start is let go as cancelled");
        assert_eq!(previews.begin().err().as_deref(), Some(CANCELLED), "nothing new starts once the app closes");
        drop(running);
        assert!(previews.live().running.is_empty(), "a finished preview leaves the list");
    }
}
