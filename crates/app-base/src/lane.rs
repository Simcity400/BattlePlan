use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::PathBuf;

use app_state::Token;
use app_state::snapshot::Request;

pub struct Job<D> {
    pub destination: PathBuf,
    pub request: Request,
    pub token: Token,
    pub label: String,
    pub saves: bool,
    pub run: Box<dyn FnOnce() -> D + Send>,
    pub failed: Box<dyn FnOnce(String) -> D + Send>,
    pub stopped: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    pub held: bool,
    pub queued: usize,
    pub started: Vec<String>,
    pub skipped: Vec<String>,
}

pub struct Lane<D> {
    queues: BTreeMap<PathBuf, VecDeque<Job<D>>>,
    busy: BTreeSet<PathBuf>,
    held: bool,
    started: Vec<String>,
    skipped: Vec<String>,
}

impl<D> Default for Lane<D> {
    fn default() -> Self {
        Self { queues: BTreeMap::new(), busy: BTreeSet::new(), held: false, started: Vec::new(), skipped: Vec::new() }
    }
}

impl<D> Lane<D> {
    pub fn push(&mut self, job: Job<D>) {
        self.queues.entry(job.destination.clone()).or_default().push_back(job);
    }

    pub fn hold(&mut self, held: bool) {
        self.held = held;
    }

    pub fn done(&mut self, destination: &PathBuf) {
        self.busy.remove(destination);
    }

    pub fn next(&mut self, awaited: impl Fn(&Request, Token) -> bool) -> Vec<Job<D>> {
        if self.held {
            return Vec::new();
        }
        let mut ready = Vec::new();
        for (destination, queue) in &mut self.queues {
            if self.busy.contains(destination) {
                continue;
            }
            while let Some(job) = queue.pop_front() {
                if awaited(&job.request, job.token) {
                    self.busy.insert(destination.clone());
                    self.started.push(job.label.clone());
                    ready.push(job);
                    break;
                }
                self.skipped.push(job.label);
            }
        }
        self.queues.retain(|_, queue| !queue.is_empty());
        ready
    }

    pub fn view(&self) -> View {
        View { held: self.held, queued: self.queues.values().map(VecDeque::len).sum(), started: self.started.clone(), skipped: self.skipped.clone() }
    }
}
