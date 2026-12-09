use std::{
    collections::VecDeque,
    io,
    sync::{Arc, Condvar, Mutex, OnceLock},
};

pub struct Task<T> {
    id: usize,
    value: Arc<OnceLock<io::Result<T>>>,
}

impl<T> Clone for Task<T> {
    fn clone(&self) -> Self {
        Self {
            id: self.id,
            value: Arc::clone(&self.value),
        }
    }
}

impl<T> Task<T> {
    pub fn id(&self) -> usize {
        self.id
    }

    pub fn read(&self) -> io::Result<&T> {
        self.value
            .get()
            .expect("dependency completed before its consumer")
            .as_ref()
            .map_err(|error| io::Error::new(error.kind(), error.to_string()))
    }

    pub fn take(self) -> io::Result<T> {
        let value = match Arc::try_unwrap(self.value) {
            Ok(value) => value,
            Err(_) => panic!("task consumers must finish before taking their operand"),
        };
        value.into_inner().expect("task completed")
    }
}

type Work<'a> = Box<dyn FnOnce() + Send + 'a>;

struct Node<'a> {
    work: Option<Work<'a>>,
    remaining: usize,
    parents: Vec<usize>,
    consumers: Vec<usize>,
}

#[derive(Default)]
pub struct Dag<'a> {
    nodes: Vec<Node<'a>>,
}

impl<'a> Dag<'a> {
    pub fn add<T: Send + Sync + 'a>(
        &mut self,
        dependencies: &[usize],
        work: impl FnOnce() -> io::Result<T> + Send + 'a,
    ) -> Task<T> {
        let id = self.nodes.len();
        let mut dependencies = dependencies.to_vec();
        dependencies.sort_unstable();
        dependencies.dedup();
        for &dependency in &dependencies {
            assert!(
                dependency < id,
                "a task depends only on previously declared operands"
            );
            self.nodes[dependency].consumers.push(id);
        }
        let value = Arc::new(OnceLock::new());
        let output = Arc::clone(&value);
        let remaining = dependencies.len();
        self.nodes.push(Node {
            work: Some(Box::new(super::carried(move || {
                assert!(output.set(work()).is_ok(), "a task executes once");
            }))),
            remaining,
            parents: dependencies,
            consumers: Vec::new(),
        });
        Task { id, value }
    }

    pub fn run(self) -> io::Result<()> {
        self.run_with_milestone(&[], || {})
    }

    pub fn run_with_milestone(
        self,
        targets: &[usize],
        on_milestone: impl FnOnce() + Send,
    ) -> io::Result<()> {
        struct State<'a, F> {
            nodes: Vec<Node<'a>>,
            urgent: Vec<bool>,
            urgent_ready: VecDeque<usize>,
            late_ready: VecDeque<usize>,
            urgent_remaining: usize,
            milestone: Option<F>,
            milestone_done: bool,
            remaining: usize,
            failed: bool,
        }
        let count = self.nodes.len();
        let mut urgent = vec![false; count];
        let mut stack = Vec::new();
        for &target in targets {
            assert!(target < count, "milestone target refers to an added task");
            if !urgent[target] {
                urgent[target] = true;
                stack.push(target);
            }
        }
        while let Some(id) = stack.pop() {
            for &parent in &self.nodes[id].parents {
                if !urgent[parent] {
                    urgent[parent] = true;
                    stack.push(parent);
                }
            }
        }
        let urgent_remaining = urgent.iter().filter(|&&flag| flag).count();
        let mut urgent_ready = VecDeque::new();
        let mut late_ready = VecDeque::new();
        for (id, node) in self.nodes.iter().enumerate() {
            if node.remaining == 0 {
                if urgent[id] {
                    urgent_ready.push_back(id);
                } else {
                    late_ready.push_back(id);
                }
            }
        }
        let milestone_done = urgent_remaining == 0;
        let milestone = if milestone_done {
            on_milestone();
            None
        } else {
            Some(on_milestone)
        };
        if count == 0 {
            return Ok(());
        }
        let state = Mutex::new(State {
            nodes: self.nodes,
            urgent,
            urgent_ready,
            late_ready,
            urgent_remaining,
            milestone,
            milestone_done,
            remaining: count,
            failed: false,
        });
        let changed = Condvar::new();
        let workers = std::thread::available_parallelism()
            .map_or(1, |count| count.get())
            .min(count);
        super::map_with_limit(&vec![(); workers], workers, |_| {
            loop {
                let (id, work) = {
                    let mut state = state.lock().unwrap_or_else(|error| error.into_inner());
                    loop {
                        if state.failed || state.remaining == 0 || crate::stop::requested() {
                            return;
                        }
                        if let Some(id) = state.urgent_ready.pop_front() {
                            break (
                                id,
                                state.nodes[id].work.take().expect("ready task has work"),
                            );
                        }
                        if state.urgent_remaining == 0
                            && state.milestone_done
                            && let Some(id) = state.late_ready.pop_front()
                        {
                            break (
                                id,
                                state.nodes[id].work.take().expect("ready task has work"),
                            );
                        }
                        state = changed
                            .wait(state)
                            .unwrap_or_else(|error| error.into_inner());
                    }
                };
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
                let fire = {
                    let mut state = state.lock().unwrap_or_else(|error| error.into_inner());
                    if let Err(panic) = result {
                        state.failed = true;
                        changed.notify_all();
                        drop(state);
                        std::panic::resume_unwind(panic);
                    }
                    state.remaining -= 1;
                    if state.urgent[id] {
                        state.urgent_remaining -= 1;
                    }
                    let consumers = std::mem::take(&mut state.nodes[id].consumers);
                    for consumer in consumers {
                        let node = &mut state.nodes[consumer];
                        node.remaining -= 1;
                        if node.remaining == 0 {
                            if state.urgent[consumer] {
                                state.urgent_ready.push_back(consumer);
                            } else {
                                state.late_ready.push_back(consumer);
                            }
                        }
                    }
                    let fire = if state.urgent_remaining == 0 && !state.milestone_done {
                        state.milestone.take()
                    } else {
                        None
                    };
                    changed.notify_all();
                    fire
                };
                if let Some(milestone) = fire {
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(milestone));
                    let mut state = state.lock().unwrap_or_else(|error| error.into_inner());
                    if let Err(panic) = result {
                        state.failed = true;
                        changed.notify_all();
                        drop(state);
                        std::panic::resume_unwind(panic);
                    }
                    state.milestone_done = true;
                    changed.notify_all();
                }
            }
        });
        let state = state.into_inner().unwrap_or_else(|error| error.into_inner());
        if state.remaining == 0 {
            Ok(())
        } else {
            Err(crate::stop::stopped())
        }
    }
}
