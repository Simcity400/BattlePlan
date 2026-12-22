use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use replay::campaign::tighten::{Outcome, tighten};

use crate::host::Host;
use crate::recordings::saved_files;
use crate::worker::recordings_changed;

const SETTLE: Duration = Duration::from_secs(60);
const LEAVE: Duration = Duration::from_secs(2);

#[derive(Default)]
pub struct Tightening {
    closed: Option<Instant>,
    pass: Option<(Arc<AtomicBool>, JoinHandle<()>)>,
}

impl Tightening {
    pub fn stop(&mut self) {
        self.closed = None;
        if let Some((stop, _)) = self.pass.take() {
            stop.store(true, Ordering::Release);
        }
    }

    pub fn quit(&mut self) {
        let Some((stop, thread)) = self.pass.take() else { return };
        stop.store(true, Ordering::Release);
        let asked = Instant::now();
        while !thread.is_finished() && asked.elapsed() < LEAVE {
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    pub fn game_closed(&mut self, host: &Host, root: &Path) {
        if self.pass.is_some() || self.closed.get_or_insert_with(Instant::now).elapsed() < SETTLE {
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        let (told, host, root) = (Arc::clone(&stop), host.clone(), root.to_owned());
        let spawned = std::thread::Builder::new().name("recording tightening".to_owned()).spawn(move || {
            if let Err(error) = job_priority::worker(true) {
                eprintln!("Saved recordings are not packed tighter: {error}");
                return;
            }
            pass(&host, &root, &told);
        });
        match spawned {
            Ok(thread) => self.pass = Some((stop, thread)),
            Err(error) => {
                eprintln!("Saved recordings are not packed tighter: {error}");
                self.closed = None;
            }
        }
    }
}

fn pass(host: &Host, root: &Path, stop: &AtomicBool) {
    let mut files: Vec<PathBuf> = saved_files(root, true).0;
    files.sort_by_cached_key(|path| std::cmp::Reverse(std::fs::metadata(path).and_then(|held| held.modified()).ok()));
    for path in files {
        if stop.load(Ordering::Acquire) {
            return;
        }
        match tighten(&path, stop) {
            Ok(Outcome::Done { before, after }) => {
                println!("{} packed tighter: {before} to {after} bytes", path.display());
                recordings_changed(host);
            }
            Ok(Outcome::Already | Outcome::Unfit) => {}
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => return,
            Err(error) => eprintln!("{} was left as it was: {error}", path.display()),
        }
    }
}
