use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use super::{Control, CANCELLED};

#[derive(Default)]
struct Live {
    closing: bool,
    held: bool,
    next: u64,
    running: Vec<(u64, Control)>,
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
        let mut live = self.live();
        while live.held && !live.closing {
            live = self.0 .1.wait(live).unwrap_or_else(PoisonError::into_inner);
        }
        if live.closing {
            return Err(CANCELLED.to_owned());
        }
        let id = live.next;
        live.next += 1;
        let control = Control::default();
        live.running.push((id, control.clone()));
        Ok(Preview { id, control, previews: self.clone() })
    }

    pub fn hold(&self) {
        self.live().held = true;
    }

    pub fn close(&self) {
        let mut live = self.live();
        live.closing = true;
        for (_, control) in &live.running {
            control.cancel();
        }
        drop(live);
        self.0 .1.notify_all();
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        self.previews.live().running.retain(|(id, _)| *id != self.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
