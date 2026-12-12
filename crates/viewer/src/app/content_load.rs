use content_reader_layers::stop::Stop;
use job_priority::SpawnCarried as _;
use std::sync::{Mutex, MutexGuard, mpsc};

pub(crate) static LANE: Lane = Lane::new();

pub(crate) struct Lane(Mutex<()>);

impl Lane {
    pub(crate) const fn new() -> Self {
        Self(Mutex::new(()))
    }

    pub(crate) fn turn(&self) -> MutexGuard<'_, ()> {
        self.0.lock().unwrap_or_else(|error| error.into_inner())
    }
}

pub(crate) struct Load<T> {
    receiver: mpsc::Receiver<Result<T, String>>,
    stop: Stop,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl<T> Load<T> {
    pub(crate) fn try_recv(&self) -> Result<Result<T, String>, mpsc::TryRecvError> {
        self.receiver.try_recv()
    }

    pub(crate) fn request_stop(&self) {
        self.stop.request();
    }

    pub(crate) fn shutdown(mut self) {
        self.stop.request();
        let handle = self.handle.take();
        drop(self);
        if let Some(handle) = handle {
            let _ = handle.join();
        }
    }

    #[cfg(test)]
    pub(crate) fn of(receiver: mpsc::Receiver<Result<T, String>>) -> Self {
        Self { receiver, stop: Stop::default(), handle: None }
    }

    #[cfg(test)]
    fn wait(&self) -> Result<T, String> {
        self.receiver.recv().unwrap_or_else(|_| Err("the load ended without a result".into()))
    }
}

impl<T> Drop for Load<T> {
    fn drop(&mut self) {
        self.stop.request();
    }
}

pub(crate) fn start<T: Send + 'static>(
    lane: &'static Lane,
    wake: impl FnOnce() + Send + 'static,
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> std::io::Result<Load<T>> {
    let (sender, receiver) = mpsc::channel();
    let stop = Stop::default();
    let job = stop.clone();
    let handle = std::thread::Builder::new()
        .name("native map content".into())
        .spawn_carried(move || {
            if job.requested() {
                return;
            }
            let turn = lane.turn();
            if job.requested() {
                drop(work);
                drop(turn);
                return;
            }
            let entered = job.enter();
            let result = work();
            drop(entered);
            let unwanted = if job.requested() { Some(result) } else { sender.send(result).err().map(|unsent| unsent.0) };
            let sent = unwanted.is_none();
            drop(unwanted);
            drop(turn);
            if sent {
                wake();
            }
        })?;
    Ok(Load { receiver, stop, handle: Some(handle) })
}

#[cfg(test)]
mod tests;
