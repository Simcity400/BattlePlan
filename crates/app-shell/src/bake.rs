use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};

use app_state::session::RecordingId;

use crate::pool::off_frame;

pub const NO_BAKER: &str = "The background bake (battleplan-bake) isn’t installed beside BattlePlan, so missing data can’t be prepared.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Order {
    pub program: PathBuf,
    pub args: Vec<OsString>,
}


pub fn order(program: &Path, recording: &Path, branch: u64, from: Option<i32>, cache: &Path, content_cache: &Path, joins: &std::collections::BTreeMap<u64, u64>) -> Order {
    let mut args: Vec<OsString> = vec![recording.into(), "--cache".into(), cache.into(), "--branch".into(), branch.to_string().into(), "--content-cache".into(), content_cache.into()];
    if let Some(hour) = from {
        args.extend(["--from".into(), hour.to_string().into()]);
    }
    for (segment, parent) in joins {
        args.extend(["--join".into(), format!("{segment}:{parent}").into()]);
    }
    Order { program: program.to_owned(), args }
}

pub const STILL_HELD: &str = "its timeline was still held";
pub const BUSY_TRIES: u32 = 6;
pub const BUSY_FIRST_WAIT: f64 = 1.0;

pub struct Retry {
    pub damage: dashboard_engine::Damage,
    pub tries: u32,
    pub since: f64,
}

struct Waiting {
    due: f64,
    generation: u64,
    retry: Retry,
}

#[derive(Default)]
pub struct Retries {
    waiting: Vec<Waiting>,
}

impl Retries {
    pub fn held(&mut self, now: f64, generation: u64, retry: Retry, reason: &str) -> Result<(), String> {
        if retry.tries >= BUSY_TRIES {
            return Err(format!("Couldn’t rebuild a damaged part of {}: {STILL_HELD} after {} tries over {:.0} seconds ({reason}), so BattlePlan stopped asking.", retry.damage.instance, retry.tries, now - retry.since));
        }
        let due = now + BUSY_FIRST_WAIT * f64::from(1u32 << (retry.tries - 1));
        self.waiting.push(Waiting { due, generation, retry: Retry { tries: retry.tries + 1, ..retry } });
        Ok(())
    }

    pub fn due(&mut self, now: f64, generation: u64) -> Vec<Retry> {
        self.waiting.extract_if(.., |waiting| waiting.due <= now || waiting.generation != generation).filter(|waiting| waiting.generation == generation).map(|waiting| waiting.retry).collect()
    }

    pub fn next(&self) -> Option<f64> {
        self.waiting.iter().map(|waiting| waiting.due).reduce(f64::min)
    }

    pub fn len(&self) -> usize {
        self.waiting.len()
    }

    pub fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }
}

pub const CLOSED: &str = "BattlePlan is closing, so no bake was started.";

#[derive(Default)]
pub struct Children {
    closed: bool,
    held: Vec<(RecordingId, u64, Child)>,
}

pub type Registry = Arc<Mutex<Children>>;

fn lock(registry: &Registry) -> std::sync::MutexGuard<'_, Children> {
    registry.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn start(registry: &Registry, recording: RecordingId, branch: u64, order: &Order) -> Result<u32, String> {
    off_frame();
    if !order.program.is_file() {
        return Err(NO_BAKER.into());
    }
    let mut command = Command::new(&order.program);
    command.args(&order.args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW};
        command.creation_flags(BELOW_NORMAL_PRIORITY_CLASS | CREATE_NO_WINDOW);
    }
    let mut held = lock(registry);
    if held.closed {
        return Err(CLOSED.into());
    }
    let child = command.spawn().map_err(|error| format!("Couldn’t start the background bake: {error}"))?;
    let pid = child.id();
    held.held.push((recording, branch, child));
    Ok(pid)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Starting,
    Running { pid: u32 },
    Ended { pid: u32, code: Option<i32> },
    Stopped { pid: u32 },
    Refused { why: String },
}

struct Bake {
    recording: RecordingId,
    branch: u64,
    state: State,
}

#[derive(Default)]
pub struct Bakes {
    bakes: Vec<Bake>,
    changed: bool,
    registry: Registry,
}

impl Bakes {
    pub fn registry(&self) -> Registry {
        Arc::clone(&self.registry)
    }

    pub fn changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    pub fn running(&self) -> bool {
        self.bakes.iter().any(|bake| matches!(bake.state, State::Running { .. } | State::Starting))
    }

    pub fn asked(&self, recording: &RecordingId, branch: u64) -> bool {
        self.bakes.iter().any(|bake| bake.recording == *recording && bake.branch == branch)
    }

    pub fn starting(&mut self, recording: RecordingId, branch: u64) {
        self.bakes.push(Bake { recording, branch, state: State::Starting });
    }

    pub fn started(&mut self, recording: &RecordingId, branch: u64, pid: Result<u32, String>, wanted: bool) {
        self.changed = true;
        let found = self.bakes.iter_mut().find(|bake| bake.recording == *recording && bake.branch == branch && bake.state == State::Starting);
        match (found, pid) {
            (Some(bake), Ok(pid)) if wanted => bake.state = State::Running { pid },
            (Some(bake), Ok(pid)) => {
                bake.state = State::Stopped { pid };
                kill(&self.registry, |held_pid| held_pid == pid);
            }
            (None, Ok(pid)) => kill(&self.registry, |held_pid| held_pid == pid),
            (Some(bake), Err(why)) => bake.state = State::Refused { why },
            (None, Err(_)) => {}
        }
    }

    pub fn poll(&mut self) {
        let mut held = lock(&self.registry);
        let mut ended = Vec::new();
        held.held.retain_mut(|(_, _, child)| match child.try_wait() {
            Ok(Some(status)) => {
                ended.push((child.id(), status.code()));
                false
            }
            _ => true,
        });
        drop(held);
        for (pid, code) in ended {
            if let Some(bake) = self.bakes.iter_mut().find(|bake| bake.state == State::Running { pid }) {
                bake.state = State::Ended { pid, code };
                self.changed = true;
            }
        }
    }

    pub fn stop(&mut self, recording: &RecordingId) {
        self.bakes.retain(|bake| bake.recording != *recording);
        self.changed = true;
        let recording = recording.clone();
        let mut held = lock(&self.registry);
        for (_, _, child) in held.held.iter_mut().filter(|(owner, _, _)| *owner == recording) {
            let _ = child.kill();
            let _ = child.wait();
        }
        held.held.retain(|(owner, _, _)| *owner != recording);
    }

    pub fn stop_all(&mut self) {
        let mut held = lock(&self.registry);
        held.closed = true;
        for (_, _, child) in &mut held.held {
            let _ = child.kill();
            let _ = child.wait();
        }
        held.held.clear();
        drop(held);
        for bake in &mut self.bakes {
            if let State::Running { pid } = bake.state {
                bake.state = State::Stopped { pid };
            }
        }
    }

    pub fn of(&self, recording: &RecordingId) -> Option<(u64, &State)> {
        self.bakes.iter().rev().find(|bake| bake.recording == *recording).map(|bake| (bake.branch, &bake.state))
    }

    pub fn all(&self) -> impl Iterator<Item = (&RecordingId, u64, &State)> {
        self.bakes.iter().map(|bake| (&bake.recording, bake.branch, &bake.state))
    }
}

fn kill(registry: &Registry, which: impl Fn(u32) -> bool) {
    let mut held = lock(registry);
    for (_, _, child) in held.held.iter_mut().filter(|(_, _, child)| which(child.id())) {
        let _ = child.kill();
        let _ = child.wait();
    }
    held.held.retain(|(_, _, child)| !which(child.id()));
}

impl Drop for Bakes {
    fn drop(&mut self) {
        self.stop_all();
    }
}

pub fn beside(exe: &Path) -> PathBuf {
    let name = if cfg!(windows) { "battleplan-bake.exe" } else { "battleplan-bake" };
    exe.with_file_name(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lingering() -> Order {
        if cfg!(windows) {
            let root = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_default();
            Order { program: root.join("System32").join("PING.EXE"), args: ["-n", "30", "127.0.0.1"].map(OsString::from).into() }
        } else {
            Order { program: PathBuf::from("/bin/sleep"), args: vec!["30".into()] }
        }
    }

    #[test]
    fn exit_reaps_a_bake_whose_spawn_reply_is_pending() {
        let mut bakes = Bakes::default();
        let recording = RecordingId("r".into());
        bakes.starting(recording.clone(), 1);
        let registry = bakes.registry();
        let pid = start(&registry, recording.clone(), 1, &lingering()).expect("the stand-in bake starts");
        assert!(lock(&registry).held.iter().any(|(_, _, child)| child.id() == pid), "the child has an owner the instant it exists");
        bakes.stop_all();
        assert!(lock(&registry).held.is_empty(), "exit stopped and reaped it before its reply was delivered");
        assert_eq!(start(&registry, recording, 1, &lingering()), Err(CLOSED.to_owned()), "and nothing starts after exit");
    }

    #[test]
    fn the_bake_is_asked_for_the_shown_branch_into_the_app_s_own_cache() {
        let root = std::env::temp_dir();
        let (exe, recording, cache, content) = (root.join("bake.exe"), root.join("r.battleplan"), root.join("data"), root.join("viewer"));
        let order = order(&exe, &recording, 7, Some(40), &cache, &content, &[(3, 2)].into());
        let args: Vec<OsString> = [recording.as_os_str(), "--cache".as_ref(), cache.as_os_str(), "--branch".as_ref(), "7".as_ref(), "--content-cache".as_ref(), content.as_os_str(), "--from".as_ref(), "40".as_ref(), "--join".as_ref(), "3:2".as_ref()].into_iter().map(OsString::from).collect();
        assert_eq!(order, Order { program: exe.clone(), args });
        assert_eq!(start(&Registry::default(), RecordingId("r".into()), 7, &order).err().as_deref(), Some(NO_BAKER), "a missing baker is named, never silent");
    }
}
