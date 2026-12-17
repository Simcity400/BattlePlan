use replay_settings::publication::ReplaceError;
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
};

const WAIT: Duration = Duration::from_secs(180);
const RETURN_WAIT: Duration = WAIT;
static NEXT: AtomicU64 = AtomicU64::new(0);
type Loans = BTreeMap<(PathBuf, String), HistoryRequest>;
static LOANS: OnceLock<Mutex<Loans>> = OnceLock::new();
fn loans() -> &'static Mutex<Loans> {
    LOANS.get_or_init(Mutex::default)
}

pub(super) fn open_shared(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .open(path)
}

fn read_shared(path: &Path) -> io::Result<String> {
    let mut text = String::new();
    open_shared(path)?.read_to_string(&mut text)?;
    Ok(text)
}

fn publish(path: &Path, bytes: &[u8]) -> io::Result<()> {
    publish_with(path, bytes, replay_settings::publication::replace_file).map_err(io::Error::from)
}

fn publish_with(
    path: &Path,
    bytes: &[u8],
    replace: impl FnOnce(&Path, &Path) -> Result<(), ReplaceError>,
) -> Result<(), ReplaceError> {
    let temporary = path.with_extension(format!(
        "{}.tmp",
        path.extension().unwrap_or_default().to_string_lossy()
    ));
    File::create(&temporary)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_all()
        })
        .map_err(ReplaceError::Unrenamed)?;
    replace(&temporary, path)
}

#[derive(Clone)]
pub(super) struct HistoryRequest {
    directory: PathBuf,
    token: String,
    action: String,
    campaign: String,
}

impl HistoryRequest {
    pub(super) fn publish(session: &Path, action: &str, subject: &str) -> Result<Self, String> {
        Self::publish_using(session, action, subject, replay_settings::publication::replace_file)
    }

    fn publish_using(
        session: &Path,
        action: &str,
        subject: &str,
        replace: impl FnOnce(&Path, &Path) -> Result<(), ReplaceError>,
    ) -> Result<Self, String> {
        let directory = session.join("history-requests");
        fs::create_dir_all(&directory).map_err(|e| super::failure_text(&directory, e))?;
        let request = Self {
            directory,
            token: format!(
                "{:020}-{}",
                NEXT.fetch_add(1, Ordering::Relaxed),
                std::process::id()
            ),
            action: action.to_owned(),
            campaign: subject.to_owned(),
        };
        let mut pending = super::locked(loans());
        let key = (request.directory.clone(), request.campaign.clone());
        let loan = matches!(action, "lend" | "release");
        if loan && pending.contains_key(&key) {
            return Err(format!(
                "campaign {subject} still has an unresolved history return"
            ));
        }
        let path = request.path("request");
        let published = publish_with(
            &path,
            format!("{} {action} {subject}", request.token).as_bytes(),
            replace,
        );
        if loan && !matches!(published, Err(ReplaceError::Unrenamed(_))) {
            pending.insert(key, request.clone());
        }
        published.map_err(|e| super::failure_text(&path, e))?;
        Ok(request)
    }

    pub(super) fn lent(session: &Path, campaign: &str) -> Option<Self> {
        super::locked(loans())
            .get(&(session.join("history-requests"), campaign.to_owned()))
            .cloned()
    }

    pub(super) fn retry_returns(
        session: &Path,
        campaign: &str,
        stopped: &AtomicBool,
    ) -> Result<(), String> {
        if let Some(previous) = Self::lent(session, campaign) {
            previous.retake(stopped)?;
        }
        Ok(())
    }

    pub(super) fn retire_session(session: &Path, collector_absent: bool, process_exited: bool) {
        if collector_absent || process_exited {
            let directory = session.join("history-requests");
            super::locked(loans()).retain(|(owner, _), _| *owner != directory);
        }
    }

    fn path(&self, extension: &str) -> PathBuf {
        self.directory.join(&self.token).with_extension(extension)
    }

    fn answer(&self, returning: bool) -> Option<Result<(), String>> {
        if self.directory.join("detached").exists() {
            return Some(if returning {
                Ok(())
            } else {
                Err(format!(
                    "collector detached before {} was acknowledged",
                    self.action
                ))
            });
        }
        let path = self.path(if returning { "returned" } else { "ack" });
        let text = read_shared(&path)
            .or_else(|_| {
                read_shared(
                    &self
                        .directory
                        .parent()
                        .unwrap()
                        .join("history-completed")
                        .join(path.file_name().unwrap()),
                )
            })
            .ok()?;
        match text.split_once(' ') {
            Some((token, "ok")) if token == self.token => Some(Ok(())),
            Some((token, answer)) if token == self.token && answer.starts_with("refused ") => {
                Some(Err(answer[8..].to_owned()))
            }
            _ => None,
        }
    }

    pub(super) fn wait(&self, stopped: &AtomicBool) -> Result<(), String> {
        self.wait_with(
            false,
            WAIT,
            Instant::now,
            || stopped.load(Ordering::Acquire),
            || {
                std::thread::sleep(Duration::from_millis(50));
            },
        )
    }

    fn wait_with(
        &self,
        returning: bool,
        budget: Duration,
        mut now: impl FnMut() -> Instant,
        mut stopped: impl FnMut() -> bool,
        mut pause: impl FnMut(),
    ) -> Result<(), String> {
        let began = now();
        let deadline = began + budget;
        loop {
            if !returning && stopped() {
                return Err(format!(
                    "{} cancelled: the capture ended first",
                    self.action
                ));
            }
            if let Some(answer) = self.answer(returning) {
                return answer;
            }
            if now() >= deadline || (returning && stopped()) {
                let stage = if returning { "retake" } else { &self.action };
                let detail = read_shared(&self.path("waiting")).unwrap_or_default();
                return Err(format!(
                    "{stage} acknowledgement pending at {} after {:.0} s; durable request retained{}",
                    self.path(if returning { "return" } else { "request" })
                        .display(),
                    now().saturating_duration_since(began).as_secs_f64(),
                    if detail.is_empty() {
                        String::new()
                    } else {
                        format!(": {detail}")
                    },
                ));
            }
            pause();
        }
    }

    pub(super) fn return_history(&self) -> Result<(), String> {
        let path = self.path("return");
        if !path.exists() {
            publish(&path, self.token.as_bytes()).map_err(|e| super::failure_text(&path, e))?;
        }
        Ok(())
    }

    pub(super) fn retake(&self, stopped: &AtomicBool) -> Result<(), String> {
        if matches!(self.answer(true), Some(Ok(()))) {
            self.forget();
            return Ok(());
        }
        self.return_history()?;
        let result = self.wait_with(
            true,
            RETURN_WAIT,
            Instant::now,
            || stopped.load(Ordering::Acquire),
            || {
                std::thread::sleep(Duration::from_millis(50));
            },
        );
        if result.is_ok() {
            self.forget();
        }
        result
    }

    fn forget(&self) {
        let mut pending = super::locked(loans());
        let key = (self.directory.clone(), self.campaign.clone());
        if pending
            .get(&key)
            .is_some_and(|request| request.token == self.token)
        {
            pending.remove(&key);
        }
    }
}
