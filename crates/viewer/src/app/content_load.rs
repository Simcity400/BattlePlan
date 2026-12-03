use job_priority::SpawnCarried as _;
use std::sync::mpsc;

pub(crate) static LANE: Lane = Lane::new();

pub(crate) struct Lane;

impl Lane {
    pub(crate) const fn new() -> Self {
        Self
    }
}

pub(crate) struct Load<T> {
    receiver: mpsc::Receiver<Result<T, String>>,
}

impl<T> Load<T> {
    pub(crate) fn try_recv(&self) -> Result<Result<T, String>, mpsc::TryRecvError> {
        self.receiver.try_recv()
    }

    #[cfg(test)]
    pub(crate) fn of(receiver: mpsc::Receiver<Result<T, String>>) -> Self {
        Self { receiver }
    }

    #[cfg(test)]
    fn wait(&self) -> Result<T, String> {
        self.receiver.recv().unwrap_or_else(|_| Err("the load ended without a result".into()))
    }
}

pub(crate) fn start<T: Send + 'static>(
    _lane: &'static Lane,
    wake: impl FnOnce() + Send + 'static,
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> std::io::Result<Load<T>> {
    let (sender, receiver) = mpsc::channel();
    std::thread::Builder::new()
        .name("native map content".into())
        .spawn_carried(move || {
            let _ = sender.send(work());
            wake();
        })?;
    Ok(Load { receiver })
}

#[cfg(test)]
mod tests;
