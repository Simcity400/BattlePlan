use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

use recorder_platform::ahead;
use replay::campaign::tighten::{Outcome, tighten};

use crate::commands::REPLAY_EXECUTABLE;
use crate::host::Host;
use crate::recordings::saved_files;
use crate::worker::recordings_changed;

const SETTLE: Duration = Duration::from_secs(60);
const LEAVE: Duration = Duration::from_secs(2);

type Pass = (Arc<AtomicBool>, JoinHandle<()>);

static PASS: Mutex<Option<Pass>> = Mutex::new(None);

fn running() -> MutexGuard<'static, Option<Pass>> {
    PASS.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn leave() {
    let Some((stop, thread)) = running().take() else { return };
    stop.store(true, Ordering::Release);
    let asked = Instant::now();
    while !thread.is_finished() && asked.elapsed() < LEAVE {
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[derive(Default)]
pub(crate) struct Tightening {
    closed: Option<Instant>,
    played: Option<SystemTime>,
}

impl Tightening {
    pub(crate) fn game_open(&mut self) {
        self.played.get_or_insert_with(SystemTime::now);
        self.stop();
    }

    pub fn stop(&mut self) {
        self.closed = None;
        if let Some((stop, _)) = running().take() {
            stop.store(true, Ordering::Release);
        }
    }

    pub(crate) fn game_closed(&mut self, host: &Host, root: &Path) {
        let mut running = running();
        if running.is_some() || self.closed.get_or_insert_with(Instant::now).elapsed() < SETTLE {
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        let (told, host, root, played) = (Arc::clone(&stop), host.clone(), root.to_owned(), self.played.take());
        let spawned = std::thread::Builder::new().name("recording tightening".to_owned()).spawn(move || {
            if let Err(error) = job_priority::worker(true) {
                eprintln!("Saved recordings are not packed tighter: {error}");
                return;
            }
            pass(&host, &root, played, &told);
        });
        match spawned {
            Ok(thread) => *running = Some((stop, thread)),
            Err(error) => {
                eprintln!("Saved recordings are not packed tighter: {error}");
                self.closed = None;
            }
        }
    }
}

fn pass(host: &Host, root: &Path, played: Option<SystemTime>, stop: &AtomicBool) {
    let saved = |path: &PathBuf| std::fs::metadata(path).and_then(|held| held.modified()).ok();
    let mut files: Vec<PathBuf> = saved_files(root, true).0;
    files.sort_by_cached_key(|path| std::cmp::Reverse(saved(path)));
    let app = std::env::current_exe().map(|recorder| recorder.with_file_name(REPLAY_EXECUTABLE)).ok().filter(|app| app.is_file());
    if let (Some(app), Some(played)) = (app, played) {
        let ended = || stop.load(Ordering::Acquire) || ahead::on_battery();
        for path in files.iter().filter(|path| saved(path) >= Some(played)) {
            if let Err(error) = ahead::run_until(ahead::command(&app, app_update::current_version(), path), &ended) {
                eprintln!("{}'s analytics are not worked out ahead: {error}", path.display());
            }
        }
    }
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
