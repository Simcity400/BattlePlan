use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use app_state::bake::{Exit, Part, STOP_SECONDS};
use app_state::Token;
use platform::child::Tied;

use crate::pool::off_frame;

pub use app_state::bake::{BUSY_TRIES, STILL_HELD};

pub const NO_BAKER: &str = "The background bake (battleplan-bake) isn’t installed beside BattlePlan, so missing data can’t be prepared.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Order {
    pub program: PathBuf,
    pub args: Vec<OsString>,
}

pub fn order(program: &Path, recording: &Path, branch: u64, from: Option<i32>, cache: &Path, content_cache: &Path, joins: &BTreeMap<u64, u64>) -> Order {
    let mut args: Vec<OsString> = vec![recording.into(), "--cache".into(), cache.into(), "--branch".into(), branch.to_string().into(), "--content-cache".into(), content_cache.into()];
    if let Some(hour) = from {
        args.extend(["--from".into(), hour.to_string().into()]);
    }
    for (segment, parent) in joins {
        args.extend(["--join".into(), format!("{segment}:{parent}").into()]);
    }
    Order { program: program.to_owned(), args }
}

pub fn joins(chosen: &app_state::session::Joins) -> Result<BTreeMap<u64, u64>, String> {
    chosen
        .iter()
        .map(|(segment, parent)| match (segment.parse::<u64>(), parent.parse::<u64>()) {
            (Ok(segment), Ok(parent)) => Ok((segment, parent)),
            _ => Err(format!("The saved history choice {segment} → {parent} names a history this recording cannot hold.")),
        })
        .collect()
}

pub fn part(damage: &dashboard_engine::Damage) -> Part {
    let instance = &damage.instance;
    Part { dataset: instance.name().to_owned(), params: instance.params.iter().map(|(name, value)| (name.to_owned(), value.to_owned())).collect(), first: damage.chunk.first(), last: damage.chunk.last() }
}

pub fn damage(part: &Part) -> Result<dashboard_engine::Damage, String> {
    let descriptor = dataset::find(&part.dataset).ok_or_else(|| format!("No dataset is named {}.", part.dataset))?;
    let params = descriptor.params(part.params.iter().map(|(name, value)| (name.as_str(), value.as_str()))).map_err(|error| error.to_string())?;
    let chunk = timeline::Span::new(part.first, part.last).ok_or_else(|| format!("Hours {} to {} are not a span.", part.first, part.last))?;
    Ok(dashboard_engine::Damage { instance: descriptor.instance(params), chunk })
}

#[derive(Clone)]
pub struct Exits {
    sender: Sender<(Token, Exit)>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

pub fn start(token: Token, order: &Order, exits: Exits) -> Result<Tied, String> {
    off_frame();
    if !order.program.is_file() {
        return Err(NO_BAKER.into());
    }
    let mut command = Command::new(&order.program);
    command.args(&order.args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let (tied, waiting) = platform::child::spawn(&mut command, true).map_err(|error| format!("Couldn’t start the background bake: {error}"))?;
    std::thread::Builder::new()
        .name(format!("battleplan bake {}", tied.pid()))
        .spawn(move || {
            let code = waiting.wait().ok().flatten();
            if exits.sender.send((token, Exit { code })).is_ok() {
                (exits.wake)();
            }
        })
        .map_err(|error| format!("Couldn’t watch the background bake: {error}"))?;
    Ok(tied)
}

pub struct Children {
    held: BTreeMap<Token, Tied>,
    stopped: BTreeSet<Token>,
    ended: BTreeSet<Token>,
    exits: Receiver<(Token, Exit)>,
    sender: Exits,
}

pub const BAKE_WAIT: Duration = Duration::from_secs(120);

impl Children {
    pub fn new(wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let (sender, exits) = mpsc::channel();
        Self { held: BTreeMap::new(), stopped: BTreeSet::new(), ended: BTreeSet::new(), exits, sender: Exits { sender, wake } }
    }

    pub fn exits(&self) -> Exits {
        self.sender.clone()
    }

    pub fn adopt(&mut self, token: Token, tied: Tied) {
        if !self.ended.remove(&token) {
            self.held.insert(token, tied);
        }
    }

    pub fn forget(&mut self, token: Token) {
        self.held.remove(&token);
        self.stopped.remove(&token);
    }

    pub fn stop(&mut self, token: Token) {
        if let Some(tied) = self.held.get(&token) {
            tied.stop();
            self.stopped.insert(token);
        }
    }

    fn ended(&mut self, token: Token) {
        self.stopped.remove(&token);
        if self.held.remove(&token).is_none() {
            self.ended.insert(token);
        }
    }

    pub fn exited(&mut self) -> Vec<(Token, Exit)> {
        let out: Vec<(Token, Exit)> = self.exits.try_iter().collect();
        for (token, _) in &out {
            self.ended(*token);
        }
        out
    }

    fn wait_for(&mut self, bound: Duration, done: impl Fn(&Self) -> bool) -> Vec<(Token, Exit)> {
        off_frame();
        let until = Instant::now() + bound;
        let mut out = self.exited();
        while !done(self) {
            match self.exits.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok((token, exit)) => {
                    self.ended(token);
                    out.push((token, exit));
                }
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => break,
            }
        }
        out
    }

    pub fn settle(&mut self) -> Vec<(Token, Exit)> {
        self.wait_for(Duration::from_secs_f64(STOP_SECONDS), |children| children.stopped.is_empty())
    }

    pub fn finished(&mut self) -> Vec<(Token, Exit)> {
        self.wait_for(BAKE_WAIT, |children| children.held.is_empty())
    }

    pub fn close(&mut self) {
        let tokens: Vec<Token> = self.held.keys().copied().collect();
        for token in tokens {
            self.stop(token);
        }
        self.wait_for(Duration::from_secs_f64(STOP_SECONDS), |children| children.held.is_empty());
        self.held.clear();
        self.stopped.clear();
    }

    pub fn held(&self) -> usize {
        self.held.len()
    }
}

impl Drop for Children {
    fn drop(&mut self) {
        self.held.clear();
    }
}

pub fn beside(exe: &Path) -> PathBuf {
    let name = if cfg!(windows) { "battleplan-bake.exe" } else { "battleplan-bake" };
    exe.with_file_name(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token(raw: u64) -> Token {
        let mut mint = app_state::machine::Mint::default();
        (1..=raw).map(|_| mint.next()).last().unwrap_or_else(|| mint.next())
    }

    fn lingering() -> Order {
        if cfg!(windows) {
            let root = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_default();
            Order { program: root.join("System32").join("PING.EXE"), args: ["-n", "60", "127.0.0.1"].map(OsString::from).into() }
        } else {
            Order { program: PathBuf::from("/bin/sleep"), args: vec!["60".into()] }
        }
    }

    #[test]
    fn a_stop_returns_at_once_and_its_exit_arrives_as_a_reply() {
        let mut children = Children::new(Arc::new(|| {}));
        let token = token(7);
        let tied = start(token, &lingering(), children.exits()).expect("the stand-in bake starts");
        children.adopt(token, tied);
        children.stop(token);
        assert_eq!(children.held(), 1, "the stop asked; the child is held until its exit is seen");
        let exits = children.settle();
        assert_eq!(exits.iter().map(|(token, _)| *token).collect::<Vec<_>>(), vec![token], "the stopped child's exit arrives with its own token");
        assert_eq!(children.held(), 0);
    }

    #[test]
    fn an_exit_seen_before_its_spawn_reply_is_not_held_afterwards() {
        let mut children = Children::new(Arc::new(|| {}));
        let token = token(8);
        let tied = start(token, &lingering(), children.exits()).expect("the stand-in bake starts");
        tied.stop();
        let exits = children.wait_for(Duration::from_secs_f64(STOP_SECONDS), |children| children.ended.contains(&token));
        assert_eq!(exits.len(), 1, "the exit came first");
        children.adopt(token, tied);
        assert_eq!(children.held(), 0, "a child already gone is not held when its spawn reply comes");
    }

    #[test]
    fn closing_ends_every_child_it_holds() {
        let mut children = Children::new(Arc::new(|| {}));
        for raw in [1, 2] {
            let token = token(raw);
            let tied = start(token, &lingering(), children.exits()).expect("the stand-in bake starts");
            children.adopt(token, tied);
        }
        children.close();
        assert_eq!(children.held(), 0);
    }

    #[test]
    fn the_bake_is_asked_for_the_shown_branch_into_the_app_s_own_cache() {
        let root = std::env::temp_dir();
        let (exe, recording, cache, content) = (root.join("bake.exe"), root.join("r.battleplan"), root.join("data"), root.join("viewer"));
        let order = order(&exe, &recording, 7, Some(40), &cache, &content, &[(3, 2)].into());
        let args: Vec<OsString> = [recording.as_os_str(), "--cache".as_ref(), cache.as_os_str(), "--branch".as_ref(), "7".as_ref(), "--content-cache".as_ref(), content.as_os_str(), "--from".as_ref(), "40".as_ref(), "--join".as_ref(), "3:2".as_ref()].into_iter().map(OsString::from).collect();
        assert_eq!(order, Order { program: exe, args });
        let children = Children::new(Arc::new(|| {}));
        assert_eq!(start(token(1), &order, children.exits()).err().as_deref(), Some(NO_BAKER), "a missing baker is named, never silent");
    }
}
