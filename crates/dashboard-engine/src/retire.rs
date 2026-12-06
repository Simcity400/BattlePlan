use std::sync::mpsc::{self, Sender};
use std::sync::OnceLock;

static DROPPER: OnceLock<Sender<Box<dyn FnOnce() + Send>>> = OnceLock::new();

fn sender() -> &'static Sender<Box<dyn FnOnce() + Send>> {
    DROPPER.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Box<dyn FnOnce() + Send>>();
        let _ = std::thread::Builder::new().name("dashboard-retire".to_owned()).spawn(move || {
            while let Ok(task) = rx.recv() {
                task();
            }
        });
        tx
    })
}

pub fn drop_bg<T: Send + 'static>(value: T) {
    let _ = sender().send(Box::new(move || drop(value)));
}

#[cfg(test)]
pub(crate) fn drained() {
    let (done, wait) = mpsc::channel();
    let _ = sender().send(Box::new(move || {
        let _ = done.send(());
    }));
    let _ = wait.recv();
}
