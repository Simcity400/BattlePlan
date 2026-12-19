use super::{Options, active, coverage, failed, last_date, status, stop};
use app_agent::Failure;
use app_base::recorder::{Controller, REFRESH, Status};
use recorder_replay::replay_io;
use serde_json::Value;
use std::{path::PathBuf, process::Child, time::Instant};

pub(super) fn new(options: Options) -> impl Controller {
    Panel {
        options,
        progress: Progress::default(),
    }
}

struct Panel {
    options: Options,
    progress: Progress,
}

impl Controller for Panel {
    fn status(&mut self) -> Status<'_> {
        let progress = &mut self.progress;
        let now = Instant::now();
        if progress.next.is_none_or(|next| next <= now) {
            progress.next = Some(now + REFRESH);
            if let Err(error) = progress.refresh(&self.options) {
                progress.problem = Some(error.message);
            }
        }
        let state = &progress.state;
        Status {
            running: progress.running,
            stopping: progress.stopping,
            recoverable: progress.recoverable.is_some(),
            phase: state["state"].as_str(),
            date: last_date(state),
            missed_hours: state["missedHours"].as_u64().unwrap_or_default(),
            problem: progress
                .problem
                .as_deref()
                .or_else(|| state["error"].as_str()),
            folder: &self.options.target,
            coverage: coverage(state),
        }
    }

    fn launch(&mut self, resume: bool) {
        self.progress.started(self.options.launch(resume));
    }

    fn recover(&mut self) {
        if let Some(session) = &self.progress.recoverable {
            self.progress.started(self.options.recover(session));
        }
    }

    fn stop(&mut self) {
        match stop(&self.options.target, &self.progress.state, false) {
            Ok(()) => self.progress.stopping = true,
            Err(error) => self.progress.problem = Some(error.message),
        }
    }
}

#[derive(Default)]
struct Progress {
    child: Option<Child>,
    next: Option<Instant>,
    running: bool,
    stopping: bool,
    state: Value,
    recoverable: Option<PathBuf>,
    problem: Option<String>,
}

impl Progress {
    fn refresh(&mut self, options: &Options) -> Result<(), Failure> {
        let target = &options.target;
        let running = active(target)?;
        let mut state = if target.join(super::STATUS).try_exists().map_err(failed)? {
            status(target)?
        } else {
            Value::Null
        };
        if let Some(child) = &mut self.child {
            if let Some(exit) = child.try_wait().map_err(failed)? {
                self.child = None;
                if !exit.success() && state["error"].is_null() {
                    self.problem = Some(format!("The recorder exited unexpectedly ({exit})."));
                }
            } else if state["pid"] != child.id() {
                state = Value::Null;
            }
        }
        let running = running || self.child.is_some();
        if running {
            self.recoverable = None;
        } else if self.running || self.state != state {
            self.recoverable = state["id"]
                .as_u64()
                .filter(|_| {
                    !matches!(
                        state["state"].as_str(),
                        Some("saved" | "discarded" | "stopped")
                    )
                })
                .map(|id| target.join("sessions").join(id.to_string()))
                .filter(|session| session.join("native").is_file())
                .filter(|session| {
                    replay_io::written_campaigns(session).is_ok_and(|journals| !journals.is_empty())
                });
        }
        self.running = running;
        self.stopping &= self.running;
        self.state = state;
        Ok(())
    }

    fn started(&mut self, result: Result<Child, Failure>) {
        match result {
            Ok(child) => {
                self.child = Some(child);
                self.next = None;
                self.problem = None;
            }
            Err(error) => self.problem = Some(error.message),
        }
    }
}
