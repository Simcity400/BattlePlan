use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use app_state::Token;
use app_state::export::Exporting;

use super::{Control, CANCELLED};

#[derive(Default)]
struct Live {
    closing: bool,
    held: bool,
    next: u64,
    running: Vec<(u64, Option<Token>, Control)>,
}

#[derive(Clone, Default)]
pub struct Previews(Arc<(Mutex<Live>, Condvar)>);

pub struct Preview {
    id: u64,
    pub control: Control,
    previews: Previews,
}

impl Previews {
    fn live(&self) -> MutexGuard<'_, Live> {
        self.0 .0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn begin(&self) -> Result<Preview, String> {
        self.queue(None).start()
    }

    pub(crate) fn queue(&self, token: Option<Token>) -> Preview {
        let mut live = self.live();
        let id = live.next;
        live.next += 1;
        let control = Control::default();
        live.running.push((id, token, control.clone()));
        Preview { id, control, previews: self.clone() }
    }

    pub(crate) fn cancel_superseded(&self, state: &Exporting) {
        let current = match state {
            Exporting::Configuring { preview, .. } => preview.rendering(),
            _ => None,
        };
        let mut live = self.live();
        let before = live.running.len();
        live.running.retain(|(_, token, control)| {
            let keep = token.is_none() || *token == current;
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
            let queued = previews.queue(Some(*token));
            previews.cancel_superseded(export.state());
            queued
        };
        export.step(open.clone());
        let first = request(&mut export, ExportEvent::Preview).start().expect("the dialog preview");
        let whole = request(&mut export, ExportEvent::PreviewWhole).start().expect("the crop preview");
        assert!(first.control.cancelled());
        export.step(ExportEvent::Seek(25));
        previews.cancel_superseded(export.state());
        assert!(whole.control.cancelled());

        let queued = request(&mut export, ExportEvent::Preview);
        export.step(ExportEvent::Dismiss);
        previews.cancel_superseded(export.state());
        assert_eq!(queued.start().err().as_deref(), Some(CANCELLED));

        export.step(open);
        export.step(ExportEvent::Destination("clip.mp4".into()));
        let running = request(&mut export, ExportEvent::Preview).start().expect("the new preview");
        export.step(ExportEvent::Start);
        assert!(export.running());
        previews.cancel_superseded(export.state());
        assert!(running.control.cancelled());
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
