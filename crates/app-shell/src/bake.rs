use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use app_state::session::RecordingId;

use crate::pool::off_frame;

pub const NO_BAKER: &str = "The background bake (battleplan-bake) isn’t installed beside BattlePlan, so missing data can’t be prepared.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Order {
    pub program: PathBuf,
    pub args: Vec<OsString>,
}

pub struct Content<'a> {
    pub game: &'a Path,
    pub user: &'a Path,
    pub cache: &'a Path,
}

pub fn order(program: &Path, recording: &Path, branch: u64, cache: &Path, content: Option<Content<'_>>) -> Order {
    let mut args: Vec<OsString> = vec![recording.into(), "--cache".into(), cache.into(), "--branch".into(), branch.to_string().into()];
    if let Some(content) = content {
        args.extend(["--game".into(), content.game.into(), "--user".into(), content.user.into(), "--content-cache".into(), content.cache.into()]);
    }
    Order { program: program.to_owned(), args }
}

pub fn start(order: &Order) -> Result<Child, String> {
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
    command.spawn().map_err(|error| format!("Couldn’t start the background bake: {error}"))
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
    child: Option<Child>,
    state: State,
}

#[derive(Default)]
pub struct Bakes {
    bakes: Vec<Bake>,
    changed: bool,
}

impl Bakes {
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
        self.bakes.push(Bake { recording, branch, child: None, state: State::Starting });
    }

    pub fn started(&mut self, recording: &RecordingId, branch: u64, child: Result<Child, String>, wanted: bool) {
        self.changed = true;
        let Some(bake) = self.bakes.iter_mut().find(|bake| bake.recording == *recording && bake.branch == branch && bake.state == State::Starting) else {
            if let Ok(mut child) = child {
                let _ = child.kill();
            }
            return;
        };
        match child {
            Ok(mut child) if !wanted => {
                let pid = child.id();
                let _ = child.kill();
                bake.state = State::Stopped { pid };
                bake.child = Some(child);
            }
            Ok(child) => {
                bake.state = State::Running { pid: child.id() };
                bake.child = Some(child);
            }
            Err(why) => bake.state = State::Refused { why },
        }
    }

    pub fn poll(&mut self) {
        for bake in &mut self.bakes {
            let Some(child) = &mut bake.child else { continue };
            if let Ok(Some(status)) = child.try_wait() {
                let pid = child.id();
                if let State::Running { .. } = bake.state {
                    bake.state = State::Ended { pid, code: status.code() };
                    self.changed = true;
                }
                bake.child = None;
            }
        }
    }

    pub fn stop(&mut self, recording: &RecordingId) {
        for bake in self.bakes.iter_mut().filter(|bake| bake.recording == *recording) {
            match (&mut bake.child, &bake.state) {
                (Some(child), State::Running { pid }) => {
                    let pid = *pid;
                    let _ = child.kill();
                    bake.state = State::Stopped { pid };
                }
                (None, State::Starting) => bake.state = State::Refused { why: "The recording closed before its bake started.".into() },
                _ => {}
            }
        }
    }

    pub fn stop_all(&mut self) {
        for bake in &mut self.bakes {
            if let (Some(child), State::Running { pid }) = (&mut bake.child, &bake.state) {
                let pid = *pid;
                let _ = child.kill();
                let _ = child.wait();
                bake.state = State::Stopped { pid };
            }
            bake.child = None;
        }
    }

    pub fn of(&self, recording: &RecordingId) -> Option<(u64, &State)> {
        self.bakes.iter().rev().find(|bake| bake.recording == *recording).map(|bake| (bake.branch, &bake.state))
    }

    pub fn all(&self) -> impl Iterator<Item = (&RecordingId, u64, &State)> {
        self.bakes.iter().map(|bake| (&bake.recording, bake.branch, &bake.state))
    }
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

    #[test]
    fn the_bake_is_asked_for_the_shown_branch_into_the_app_s_own_cache() {
        let root = std::env::temp_dir();
        let (exe, recording, cache, game, user, content) = (root.join("bake.exe"), root.join("r.battleplan"), root.join("data"), root.join("game"), root.join("user"), root.join("viewer"));
        let order = order(&exe, &recording, 7, &cache, Some(Content { game: &game, user: &user, cache: &content }));
        let args: Vec<OsString> = [recording.as_os_str(), "--cache".as_ref(), cache.as_os_str(), "--branch".as_ref(), "7".as_ref(), "--game".as_ref(), game.as_os_str(), "--user".as_ref(), user.as_os_str(), "--content-cache".as_ref(), content.as_os_str()].into_iter().map(OsString::from).collect();
        assert_eq!(order, Order { program: exe.clone(), args });
        assert_eq!(start(&order).err().as_deref(), Some(NO_BAKER), "a missing baker is named, never silent");
    }
}
