use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::envelope::Failure;

pub const DEFAULT: &str = "default";
pub const WINDOW: &str = "window";
pub const AGENT_DIR: &str = "BATTLEPLAN_AGENT_DIR";
pub const AGENT_NAME: &str = "BATTLEPLAN_AGENT";
pub const RECORD: &str = "session.json";
pub const LOCK: &str = "lock";
pub const LOG: &str = "host.log";

pub fn agent_dir() -> Result<PathBuf, Failure> {
    if let Some(dir) = std::env::var_os(AGENT_DIR).map(PathBuf::from).filter(|dir| !dir.as_os_str().is_empty()) {
        if !dir.is_absolute() {
            return Err(Failure::usage("args.invalid", format!("{AGENT_DIR} must be an absolute folder, not {}.", dir.display())));
        }
        return Ok(dir);
    }
    platform::Folders::from_env().data().map(|data| data.join("agent")).map_err(|error| Failure::failed("agent.folder", format!("BattlePlan's local data folder isn't known: {error}")))
}

pub fn agent_name() -> String {
    std::env::var(AGENT_NAME).ok().filter(|name| !name.trim().is_empty()).unwrap_or_else(|| "agent".to_owned())
}

pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 32 && id != WINDOW && id.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

pub fn folder(agent: &Path, id: &str) -> PathBuf {
    agent.join("sessions").join(id)
}

pub fn shared_cache(agent: &Path) -> PathBuf {
    agent.join("cache")
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub id: String,
    pub pid: u32,
    pub pipe: String,
    pub build: String,
    pub schema_version: u32,
    pub started: String,
    pub idle_minutes: u64,
    pub keep: bool,
    pub size: [u32; 2],
    pub scale: f32,
    pub gpu: serde_json::Value,
    #[serde(default)]
    pub started_by: Option<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Standing {
    Live(Record),
    Starting,
    Gone(Option<Record>),
}

pub struct Held {
    _lock: File,
}

pub fn hold(folder: &Path) -> io::Result<Option<Held>> {
    std::fs::create_dir_all(folder)?;
    lock(folder, true)
}

fn lock(folder: &Path, create: bool) -> io::Result<Option<Held>> {
    let file = File::options().create(create).truncate(false).read(true).write(true).open(folder.join(LOCK))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(Held { _lock: file })),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(error)) => Err(error),
    }
}

pub fn read(folder: &Path) -> Option<Record> {
    serde_json::from_slice(&std::fs::read(folder.join(RECORD)).ok()?).ok()
}

pub fn write(folder: &Path, record: &Record) -> io::Result<()> {
    let staged = folder.join(format!("{RECORD}.{}.tmp", std::process::id()));
    std::fs::write(&staged, serde_json::to_vec_pretty(record).map_err(io::Error::other)?)?;
    std::fs::rename(&staged, folder.join(RECORD))
}

pub fn standing(folder: &Path) -> Standing {
    let record = read(folder);
    match lock(folder, false) {
        Ok(Some(_released)) => Standing::Gone(record),
        Ok(None) => record.map_or(Standing::Starting, Standing::Live),
        Err(_) => Standing::Gone(record),
    }
}

pub fn list(agent: &Path) -> Vec<(String, Standing)> {
    let Ok(entries) = std::fs::read_dir(agent.join("sessions")) else { return Vec::new() };
    let mut out: Vec<(String, Standing)> = entries.flatten().filter(|entry| entry.path().is_dir()).filter_map(|entry| entry.file_name().into_string().ok().map(|id| (id, entry.path()))).filter(|(id, _)| valid_id(id)).map(|(id, path)| (id, standing(&path))).collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

pub fn pipe_name(agent: &Path, id: &str) -> Result<String, Failure> {
    crate::channel::endpoint("agent", &[agent.display().to_string().as_bytes(), id.as_bytes()]).map_err(|why| Failure::failed("session.pipe", why))
}

pub fn now() -> String {
    let seconds = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|elapsed| elapsed.as_secs()).unwrap_or(0);
    iso(seconds)
}

pub fn iso(seconds: u64) -> String {
    let days = seconds / 86_400;
    let rest = seconds % 86_400;
    let (year, month, day) = civil(days as i64);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", rest / 3600, rest % 3600 / 60, rest % 60)
}

fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_held_lock_is_live_a_released_one_is_gone_and_ids_are_checked() {
        let root = Scratch(std::env::temp_dir().join(format!("battleplan-agent-sessions-{}", std::process::id())));
        let folder = folder(&root.0, "one");
        assert_eq!(standing(&folder), Standing::Gone(None));
        assert!(!folder.exists(), "probing an unknown session must not add it to the session list");
        let held = hold(&folder).unwrap().expect("the first holder takes the lock");
        assert_eq!(standing(&folder), Standing::Starting, "a held lock without a record is a session starting");
        let record = Record { id: "one".into(), pid: 1, pipe: "p".into(), build: "b".into(), schema_version: 1, started: now(), idle_minutes: 15, keep: false, size: [1500, 950], scale: 1.0, gpu: serde_json::Value::Null, started_by: None };
        write(&folder, &record).unwrap();
        assert_eq!(standing(&folder), Standing::Live(record.clone()));
        drop(held);
        assert_eq!(standing(&folder), Standing::Gone(Some(record)), "a released lock is a session that ended or crashed");
        assert_eq!(list(&root.0).len(), 1);
        for (id, valid) in [("default", true), ("a-1", true), ("window", false), ("UPPER", false), ("", false), ("x".repeat(33).as_str(), false)] {
            assert_eq!(valid_id(id), valid, "{id}");
        }
        assert_eq!(iso(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso(951_782_400 + 3_661), "2000-02-29T01:01:01Z");
    }
}
