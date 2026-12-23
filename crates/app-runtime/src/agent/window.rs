use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use app_agent::channel::Call;
use app_agent::registry::Runs;
use app_agent::sessions;
use app_agent::{Failure, Reply, Request};
use app_state::app::AppEvent;
use serde_json::Value;

use super::ops::{Frames, Memory, Operator};
use crate::shell::Shell;

pub const LEASE: Duration = Duration::from_secs(60);
pub(crate) const USER_QUIET: Duration = Duration::from_secs(2);

pub type Step<'a> = dyn FnMut(&mut Shell, f64, Vec<AppEvent>, Vec<egui::Event>) -> Result<(), String> + 'a;
pub type Shoot<'a> = dyn FnMut(&mut Shell) -> Result<app_capture::Shot, String> + 'a;
pub type ShootPopout<'a> = dyn FnMut(&mut Shell) -> Result<Option<(app_capture::Shot, f32)>, String> + 'a;

#[derive(Default)]
pub struct Agents {
    lease: Option<(String, Instant)>,
    stopped: bool,
    memory: Memory,
    job: Option<Job>,
}

struct Job {
    call: Arc<Call>,
    worker: JoinHandle<Reply>,
}

impl Agents {
    pub fn active(&self) -> Option<&str> {
        if let Some(job) = &self.job {
            return Some(job.call.request["agent"].as_str().unwrap_or("agent"));
        }
        self.lease.as_ref().filter(|(_, at)| at.elapsed() < LEASE).map(|(agent, _)| agent.as_str())
    }

    pub fn stop(&mut self) {
        self.stopped = true;
        self.lease = None;
        self.cancel_job();
    }

    pub(crate) fn cancel_job(&self) {
        if let Some(job) = &self.job {
            job.call.cancel.store(true, Ordering::Release);
        }
    }

    pub fn busy(&mut self) -> bool {
        if self.job.as_ref().is_some_and(|job| job.worker.is_finished()) {
            self.finish_job();
        }
        self.job.is_some()
    }

    fn finish_job(&mut self) {
        if let Some(job) = self.job.take() {
            let reply = job.worker.join().unwrap_or_else(|_| Reply::failed(Failure::internal("The window session worker stopped unexpectedly.")));
            finish(&job.call, reply);
        }
    }

    fn start(&mut self, call: Call, request: Request, snapshot: super::SessionSnapshot) {
        let call = Arc::new(call);
        let work = Arc::clone(&call);
        let worker = std::thread::Builder::new().name("battleplan window session".into()).stack_size(crate::window::FRAME_STACK).spawn(move || {
            if work.cancel.load(Ordering::Acquire) {
                return Reply::failed(super::cancelled());
            }
            let progress = |value| work.progress(value);
            let mut ctx = super::Ctx { progress: &progress, cancel: &work.cancel, local: None, started: None };
            super::execute_here(&request, &mut ctx, snapshot)
        });
        match worker {
            Ok(worker) => self.job = Some(Job { call, worker }),
            Err(error) => finish(&call, Reply::failed(Failure::internal(error.to_string()))),
        }
    }
}

impl Drop for Agents {
    fn drop(&mut self) {
        self.stop();
        self.finish_job();
    }
}

pub(crate) fn user_input(event: &egui::Event) -> bool {
    matches!(event, egui::Event::PointerMoved(_) | egui::Event::PointerButton { .. } | egui::Event::MouseWheel { .. } | egui::Event::Key { .. } | egui::Event::Text(_))
}

pub struct Live<'a> {
    pub shell: &'a mut Shell,
    pub step: &'a mut Step<'a>,
    pub shoot: &'a mut Shoot<'a>,
    pub shoot_popout: &'a mut ShootPopout<'a>,
    pub size: [u32; 2],
    pub scale: f32,
    pub user_active: &'a dyn Fn() -> bool,
    pub lease: bool,
}

impl Frames for Live<'_> {
    fn shell(&mut self) -> &mut Shell {
        self.shell
    }

    fn view(&self) -> &Shell {
        self.shell
    }

    fn turn(&mut self, dt: f64, app: Vec<AppEvent>, events: Vec<egui::Event>) -> Result<(), String> {
        (self.step)(self.shell, dt, app, events)
    }

    fn shot(&mut self) -> Result<app_capture::Shot, String> {
        (self.shoot)(self.shell)
    }

    fn popout_shot(&mut self) -> Result<Option<(app_capture::Shot, f32)>, String> {
        (self.shoot_popout)(self.shell)
    }

    fn resize(&mut self, _size: [u32; 2], _scale: Option<f32>) -> Result<(), String> {
        Err("The user owns the window's size.".to_owned())
    }

    fn size(&self) -> [u32; 2] {
        self.size
    }

    fn scale(&self) -> f32 {
        self.scale
    }

    fn window(&self) -> bool {
        true
    }

    fn out(&self) -> PathBuf {
        sessions::agent_dir().map_or_else(|_| std::env::temp_dir().join("battleplan-window"), |agent| agent.join("window").join("out"))
    }

    fn session(&self) -> String {
        sessions::WINDOW.to_owned()
    }

    fn user_active(&self) -> bool {
        (self.user_active)()
    }

    fn lease(&self) -> bool {
        self.lease
    }
}

fn finish(call: &Call, mut reply: Reply) {
    reply.session = Some(sessions::WINDOW.to_owned());
    call.finish(reply.into_envelope(call.request["command"].as_str().unwrap_or("window")));
}

pub fn answer(agents: &mut Agents, mut live: Live<'_>, call: Call) {
    let mut request = match super::session_request(&call.request, call.at.elapsed(), &call.cancel) {
        Ok(request) => request,
        Err(failure) => return finish(&call, Reply::failed(failure)),
    };
    if let Err(failure) = admit(agents, &request, &call.request) {
        return finish(&call, Reply::failed(failure));
    }
    if request.command.runs == Runs::SessionOptional {
        request.args.insert("session".into(), sessions::WINDOW.into());
        let snapshot = super::SessionSnapshot::for_request(&request, live.shell);
        return agents.start(call, request, snapshot);
    }
    live.lease = agents.active().is_some();
    live.shell.agent = agents.active().map(str::to_owned);
    let mut operator = Operator::with(&mut live, std::mem::take(&mut agents.memory));
    let progress = |value| call.progress(value);
    let mut ctx = super::Ctx { progress: &progress, cancel: &call.cancel, local: Some(&mut operator), started: None };
    let reply = super::execute(&request, &mut ctx);
    let picture = operator.picture.take();
    agents.memory = operator.into_memory();
    match picture {
        Some(picture) => live.shell.in_the_background("an agent's picture", move || finish(&call, picture.packed_into(reply))),
        None => finish(&call, reply),
    }
}

pub fn stopped() -> Failure {
    Failure::refused("window.stoppedByUser", "The user pressed Stop on the Agent chip, so agents can't change this window until BattlePlan restarts.").hint("Don't retry. Use a headless session (--session default) instead.")
}

pub fn admit(agents: &mut Agents, request: &Request, value: &Value) -> Result<(), Failure> {
    let handoff = request.command.name == "app open" && value["handoff"].as_bool() == Some(true);
    let agent = value["agent"].as_str().unwrap_or("agent").to_owned();
    if handoff || !request.command.changes_the_app(&request.args) {
        return Ok(());
    }
    if agents.stopped {
        return Err(stopped());
    }
    if request.command.runs == Runs::SessionOptional {
        return Ok(());
    }
    if let Some(holder) = agents.active().filter(|holder| *holder != agent) {
        return Err(Failure::busy("window.otherAgent", format!("Another agent ({holder}) is driving the window.")).hint("Try again in a minute, or use a headless session."));
    }
    agents.lease = Some((agent, Instant::now()));
    Ok(())
}
