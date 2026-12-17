use super::Processor;
use collector_spool::spooling::HistoryReply;
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Write},
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, MOVEFILE_REPLACE_EXISTING,
    MOVEFILE_WRITE_THROUGH, MoveFileExW,
};

const POLL: Duration = Duration::from_millis(100);

#[derive(Default)]
struct Retry {
    next: Option<Instant>,
    failures: u32,
}
impl Retry {
    fn ready(&self, now: Instant) -> bool {
        self.next.is_none_or(|next| now >= next)
    }
    fn failed(&mut self, now: Instant) {
        self.failures = self.failures.saturating_add(1);
        let delay = POLL.saturating_mul(1 << self.failures.saturating_sub(1).min(9));
        self.next = Some(now + delay.min(Duration::from_secs(30)));
    }
}

#[derive(Default)]
struct RequestState {
    reply: Option<HistoryReply>,
    retry: Retry,
}
#[derive(Default)]
struct HistoryRequests {
    states: BTreeMap<PathBuf, RequestState>,
    loans: BTreeMap<String, String>,
    stopped: Option<Arc<AtomicBool>>,
}

enum Command {
    Begin(String),
    Retake(String, Option<File>),
}
enum Response {
    Began(io::Result<(HistoryReply, Option<File>)>),
    Retaken(Option<File>),
}
#[derive(Default)]
struct Mailbox {
    command: Option<Command>,
    response: Option<Response>,
    fence: Option<u64>,
    refresh_failed: bool,
}
pub(super) struct SpoolHistory(Arc<Mutex<Mailbox>>);
impl SpoolHistory {
    pub(super) fn poll<'a>(
        &self,
        processor: &mut Processor,
        frames: &collector_workers::frame_fence::Frames,
        owned: impl IntoIterator<Item = &'a std::sync::atomic::AtomicU64>,
    ) {
        self.poll_fenced_with(Some((frames, owned)), |text| {
            // SAFETY: The spool supplies the same session's fence and slots for the history
            // request.
            unsafe { processor.try_history_request(text) }
        });
        self.restore_with(|campaign, file|
        // SAFETY: The originating spool has cleared this request through its capture and writer
        // fence.
        unsafe { processor.exchange_history_lease(campaign, file) });
    }

    pub(super) fn take_refresh_failure(&self) -> bool {
        self.0
            .try_lock()
            .is_ok_and(|mut mailbox| std::mem::take(&mut mailbox.refresh_failed))
    }

    fn poll_fenced_with<'a>(
        &self,
        frames: Option<(
            &collector_workers::frame_fence::Frames,
            impl IntoIterator<Item = &'a std::sync::atomic::AtomicU64>,
        )>,
        mut begin: impl FnMut(&str) -> io::Result<Option<(HistoryReply, Option<File>)>>,
    ) {
        let Ok(mut mailbox) = self.0.try_lock() else {
            return;
        };
        let Mailbox { command, fence, .. } = &mut *mailbox;
        let Some(Command::Begin(text)) = command.as_ref() else {
            return;
        };
        if let Some((frames, owned)) = frames
            && matches!(text.split_whitespace().nth(1), Some("close" | "release"))
            &&
            // SAFETY: The originating session supplies its own frame slots and fence.
            unsafe { frames.pending(*fence.get_or_insert_with(|| frames.snapshot()), owned) }
        {
            return;
        }
        *fence = None;
        let result =
            begin(text).and_then(|reply| reply.ok_or_else(|| io::ErrorKind::WouldBlock.into()));
        mailbox.command = None;
        mailbox.response = Some(Response::Began(result));
    }

    fn restore_with(&self, restore: impl FnOnce(&str, Option<File>) -> Option<File>) {
        let Ok(mut mailbox) = self.0.try_lock() else {
            return;
        };
        if !matches!(mailbox.command, Some(Command::Retake(..))) {
            return;
        }
        let Some(Command::Retake(campaign, file)) = mailbox.command.take() else {
            unreachable!()
        };
        mailbox.response = Some(Response::Retaken(restore(&campaign, file)));
    }
}

struct Remote {
    mailbox: Arc<Mutex<Mailbox>>,
    stop: Arc<AtomicBool>,
    replay_directory: PathBuf,
}
impl Remote {
    fn exchange(&self, command: Command) -> io::Result<Response> {
        if self.stop.load(Ordering::Acquire) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        {
            let mut mailbox = self.mailbox.lock().unwrap();
            assert!(mailbox.command.is_none() && mailbox.response.is_none());
            mailbox.command = Some(command);
        }
        loop {
            if self.stop.load(Ordering::Acquire) {
                return Err(io::ErrorKind::Interrupted.into());
            }
            if let Some(response) = self.mailbox.lock().unwrap().response.take() {
                return Ok(response);
            }
            std::thread::park_timeout(Duration::from_millis(10));
        }
    }
    fn begin(&self, text: &str) -> io::Result<HistoryReply> {
        let Response::Began(result) = self.exchange(Command::Begin(text.to_owned()))? else {
            unreachable!()
        };
        let (reply, lease) = result?;
        drop(lease);
        Ok(reply)
    }
    fn retake(&self, campaign: &str) -> io::Result<()> {
        use replay_files::recording_files;
        let path = match recording_files::unsaved_recording(
            &self.replay_directory,
            campaign.as_bytes(),
        )? {
            Some(path) => Some(path),
            None => recording_files::recording_of(&self.replay_directory, campaign.as_bytes())?,
        };
        let lease = path
            .map(|path| collector_spool::history::lease(&path))
            .transpose()?;
        let Response::Retaken(previous) =
            self.exchange(Command::Retake(campaign.to_owned(), lease))?
        else {
            unreachable!()
        };
        drop(previous);
        Ok(())
    }
}

pub(super) struct HistoryWorker {
    stop: Arc<AtomicBool>,
    released: Arc<AtomicBool>,
    thread: Option<JoinHandle<io::Result<()>>>,
    thread_id: u32,
}
impl HistoryWorker {
    pub(super) fn start(
        session: PathBuf,
        replay_directory: PathBuf,
        refresh: Option<fn()>,
    ) -> io::Result<(Self, SpoolHistory)> {
        let mailbox = Arc::new(Mutex::new(Mailbox::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let released = Arc::new(AtomicBool::new(false));
        let id = Arc::new(AtomicU32::new(0));
        let worker_id = Arc::clone(&id);
        let worker_released = Arc::clone(&released);
        let remote = Remote {
            mailbox: Arc::clone(&mailbox),
            stop: Arc::clone(&stop),
            replay_directory,
        };
        let thread = std::thread::Builder::new()
            .name("hoi4-history".into())
            .spawn(move || {
                collector_workers::private_heap::off_hold_path();
                let _phase =
                    collector_memory::terminal::enter(collector_memory::terminal::Phase::History);
                // SAFETY: The owning worker adjusts only its own thread's priority.
                unsafe { collector_workers::priority::OwnPriority::new().follow(false) };
                worker_id.store(
                    unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() },
                    Ordering::Release,
                );
                let mut requests = HistoryRequests {
                    stopped: Some(Arc::clone(&remote.stop)),
                    ..HistoryRequests::default()
                };
                let mut refresh_requests = super::RefreshRequests::default();
                while !remote.stop.load(Ordering::Acquire) {
                    if let Err(error) = requests.poll_with(
                        &session,
                        &mut (),
                        Instant::now,
                        |_, text| remote.begin(text),
                        |_, campaign| remote.retake(campaign),
                    ) {
                        collector_memory::terminal::observe(&error);
                    }
                    if let Some(accept) = refresh {
                        let _status = collector_memory::terminal::enter(
                            collector_memory::terminal::Phase::Status,
                        );
                        if let Err(error) = refresh_requests.poll(&session, accept) {
                            collector_memory::terminal::observe(&error);
                            remote.mailbox.lock().unwrap().refresh_failed = true;
                        }
                    }
                    std::thread::park_timeout(POLL);
                }
                let (command, response) = {
                    let mut mailbox = remote.mailbox.lock().unwrap();
                    (mailbox.command.take(), mailbox.response.take())
                };
                drop((command, response));
                if worker_released.load(Ordering::Acquire) {
                    detached(&session)
                } else {
                    Ok(())
                }
            })?;
        while id.load(Ordering::Acquire) == 0 && !thread.is_finished() {
            std::thread::yield_now();
        }
        Ok((
            Self {
                stop,
                released,
                thread: Some(thread),
                thread_id: id.load(Ordering::Acquire),
            },
            SpoolHistory(mailbox),
        ))
    }
    pub(super) fn thread_id(&self) -> u32 {
        self.thread_id
    }
    pub(super) fn finish(&mut self) -> io::Result<()> {
        self.released.store(true, Ordering::Release);
        self.join()
    }
    fn join(&mut self) -> io::Result<()> {
        self.stop.store(true, Ordering::Release);
        match self.thread.take() {
            Some(thread) => {
                thread.thread().unpark();
                thread
                    .join()
                    .map_err(|_| io::Error::other("history worker panicked"))?
            }
            None => Ok(()),
        }
    }
}
impl Drop for HistoryWorker {
    fn drop(&mut self) {
        let _ = self.join();
    }
}

fn temporary_path(path: &Path) -> PathBuf {
    path.with_extension(format!(
        "{}.tmp",
        path.extension().unwrap_or_default().to_string_lossy()
    ))
}

fn publish(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let temporary = temporary_path(path);
    let mut file = File::create(&temporary)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    let from: Vec<u16> = temporary.as_os_str().encode_wide().chain(Some(0)).collect();
    let to: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    if unsafe {
        MoveFileExW(
            from.as_ptr(),
            to.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    } == 0
    {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn retry_marker(
    mut write: impl FnMut() -> io::Result<()>,
    mut pause: impl FnMut(Duration),
) -> io::Result<()> {
    for delay in [10, 20, 0] {
        match write() {
            Err(_) if delay != 0 => pause(Duration::from_millis(delay)),
            result => return result,
        }
    }
    unreachable!()
}
fn detached(session: &Path) -> io::Result<()> {
    let directory = session.join("history-requests");
    retry_marker(
        || {
            fs::create_dir_all(&directory)?;
            publish(&directory.join("detached"), b"history leases released")
        },
        std::thread::sleep,
    )
    .map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("{}: {error}", directory.join("detached").display()),
        )
    })
}

fn archive(session: &Path, path: &Path) -> io::Result<()> {
    let completed = session.join("history-completed");
    fs::create_dir_all(&completed)?;
    for extension in [
        "ack",
        "returned",
        "return",
        "waiting",
        "ack.tmp",
        "returned.tmp",
        "return.tmp",
        "waiting.tmp",
        "request.tmp",
        "request",
    ] {
        let source = path.with_extension(extension);
        match fs::rename(&source, completed.join(source.file_name().unwrap())) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            result => result?,
        }
    }
    Ok(())
}

fn completed(session: &Path, path: &Path, extension: &str) -> PathBuf {
    session
        .join("history-completed")
        .join(path.with_extension(extension).file_name().unwrap())
}

impl HistoryRequests {
    fn poll_with<P>(
        &mut self,
        session: &Path,
        processor: &mut P,
        mut now: impl FnMut() -> Instant,
        mut begin: impl FnMut(&mut P, &str) -> io::Result<HistoryReply>,
        mut retake: impl FnMut(&mut P, &str) -> io::Result<()>,
    ) -> io::Result<()> {
        let directory = session.join("history-requests");
        let entries = match fs::read_dir(&directory) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            entries => entries?,
        };
        let mut paths = Vec::new();
        let mut failure = None;
        for entry in entries {
            match entry {
                Ok(entry)
                    if entry
                        .path()
                        .extension()
                        .is_some_and(|extension| extension == "request") =>
                {
                    paths.push(entry.path())
                }
                Ok(entry) => {
                    let path = entry.path();
                    if let Some((token, _)) = path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .and_then(|name| name.split_once('.'))
                    {
                        let request = directory.join(token).with_extension("request");
                        if completed(session, &request, "returned").exists()
                            || completed(session, &request, "request").exists()
                        {
                            paths.push(request);
                        }
                    }
                }
                Err(error) => {
                    failure.get_or_insert(error);
                }
            }
        }
        paths.sort();
        paths.dedup();
        for path in paths {
            if self
                .stopped
                .as_ref()
                .is_some_and(|stopped| stopped.load(Ordering::Acquire))
            {
                break;
            }
            let state = self.states.entry(path.clone()).or_default();
            if !state.retry.ready(now()) {
                continue;
            }
            let result = Self::process(
                session,
                &path,
                state,
                &mut self.loans,
                processor,
                &mut begin,
                &mut retake,
            );
            match result {
                Ok(true) => {
                    self.states.remove(&path);
                }
                Ok(false) => {
                    state.retry = Retry::default();
                }
                Err(error) => {
                    state.retry.failed(now());
                    let _ = publish(
                        &path.with_extension("waiting"),
                        error.to_string().as_bytes(),
                    );
                    failure.get_or_insert(error);
                }
            }
        }
        failure.map_or(Ok(()), Err)
    }

    fn process<P>(
        session: &Path,
        path: &Path,
        state: &mut RequestState,
        loans: &mut BTreeMap<String, String>,
        processor: &mut P,
        begin: &mut impl FnMut(&mut P, &str) -> io::Result<HistoryReply>,
        retake: &mut impl FnMut(&mut P, &str) -> io::Result<()>,
    ) -> io::Result<bool> {
        if path.with_extension("returned").exists()
            || completed(session, path, "returned").exists()
            || (completed(session, path, "request").exists()
                && completed(session, path, "ack").exists())
        {
            archive(session, path)?;
            return Ok(true);
        }
        let mut file = fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .open(path)?;
        let mut text = String::new();
        std::io::Read::read_to_string(&mut file, &mut text)?;
        drop(file);
        let mut words = text.split_whitespace();
        let (Some(token), Some(action), Some(campaign)) =
            (words.next(), words.next(), words.next())
        else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid history request",
            ));
        };
        if path.file_stem().is_none_or(|stem| stem != token) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "history token differs from journal",
            ));
        }
        let campaign = collector_spool::spooling::campaign_name(campaign.as_bytes())?;
        let loan = matches!(action, "lend" | "release");
        if path.with_extension("return").exists() {
            if loans.get(&campaign).is_some_and(|owner| owner == token) {
                retake(processor, &campaign)?;
                loans.remove(&campaign);
            }
            publish(
                &path.with_extension("returned"),
                format!("{token} ok").as_bytes(),
            )?;
            archive(session, path)?;
            return Ok(true);
        }
        if path.with_extension("ack").exists() || completed(session, path, "ack").exists() {
            if !loan {
                archive(session, path)?;
            }
            return Ok(!loan);
        }
        if loan && loans.contains_key(&campaign) && state.reply.is_none() {
            return Ok(false);
        }
        if state.reply.is_none() {
            let reply = begin(processor, &text)?;
            if loan && matches!(&reply, HistoryReply::Ready(ack) if ack == &format!("{token} ok")) {
                loans.insert(campaign.clone(), token.to_owned());
            }
            state.reply = Some(reply);
        }
        let ack = match state.reply.as_ref().unwrap() {
            HistoryReply::Ready(ack) => ack.clone(),
            HistoryReply::Closing { token, receipt } => match receipt.result() {
                None => return Ok(false),
                Some(Ok(())) => format!("{token} ok"),
                Some(Err(_)) => format!("{token} refused its segment could not be closed"),
            },
        };
        publish(&path.with_extension("ack"), ack.as_bytes())?;
        if !loan {
            archive(session, path)?;
        }
        Ok(!loan)
    }
}
