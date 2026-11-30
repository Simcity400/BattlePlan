use std::path::PathBuf;

use playback_clock::Extent;

use serde::{Deserialize, Serialize};

use crate::layout::{PageId, PlacementId};
use crate::machine::{table, Event, Ignored, Kind, Machine, Mint, Outcome, Refusal, Token, Transition};
use crate::session::RecordingId;

pub const BUSY: &str = "Another video export is already running. Wait for it to finish or cancel it first.";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Target {
    Map,
    Widget(PlacementId),
    Page(PageId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Fps {
    Thirty,
    Sixty,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Quality {
    Standard,
    High,
    Max,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Framing {
    FullPage,
    Viewport,
    Portrait,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExportConfig {
    pub from: i32,
    pub to: i32,
    pub hours_per_second: f64,
    pub skip_gaps: bool,
    pub cut_card_seconds: f64,
    pub width: u32,
    pub height: u32,
    pub fps: Fps,
    pub quality: Quality,
    pub framing: Framing,
    pub date_stamp: bool,
    pub audio: bool,
}

impl ExportConfig {
    pub fn new(extent: Extent) -> Self {
        ExportConfig {
            from: extent.first,
            to: extent.last,
            hours_per_second: 24.0,
            skip_gaps: true,
            cut_card_seconds: 1.0,
            width: 1920,
            height: 1080,
            fps: Fps::Sixty,
            quality: Quality::High,
            framing: Framing::FullPage,
            date_stamp: true,
            audio: true,
        }
    }

    pub fn check(&self, extent: Extent) -> Result<(), Refusal> {
        if self.from >= self.to || self.from < extent.first || self.to > extent.last {
            return Err(Refusal(format!("Choose a time range inside the recording, from hour {} to hour {}, that ends after it starts.", extent.first, extent.last)));
        }
        if !(self.hours_per_second.is_finite() && self.hours_per_second > 0.0) {
            return Err(Refusal::new("Choose a speed above zero hours a second."));
        }
        if !(self.cut_card_seconds.is_finite() && self.cut_card_seconds >= 0.0) {
            return Err(Refusal::new("Choose a cut card duration of zero seconds or more."));
        }
        if self.width < 2 || self.height < 2 || self.width % 2 == 1 || self.height % 2 == 1 {
            return Err(Refusal::new("Width and height must be even numbers of pixels."));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub recording: RecordingId,
    pub branch: u64,
    pub extent: Extent,
    pub target: Target,
    pub config: ExportConfig,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Preview {
    Stale,
    Rendering(Token),
    Shown,
    Failed(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    pub frame: u32,
    pub frames: u32,
    pub hour: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Exporting {
    Idle,
    Configuring { job: Job, preview: Preview },
    Running { job: Job, token: Token, progress: Progress },
    Done { job: Job, output: PathBuf, warnings: Vec<String> },
    Failed { job: Job, why: String, partial: Option<PathBuf> },
    Cancelled { job: Job },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Export {
    state: Exporting,
    mint: Mint,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ExportEvent {
    #[serde(skip)]
    Configure { recording: RecordingId, branch: u64, extent: Extent, target: Target },
    #[serde(skip)]
    Moved { recording: RecordingId, branch: u64, extent: Extent },
    Edit(ExportConfig),
    Preview,
    PreviewShown { token: Token },
    PreviewFailed { token: Token, why: String },
    Start,
    Progress { token: Token, progress: Progress },
    Finished { token: Token, output: PathBuf, warnings: Vec<String> },
    NotFinished { token: Token, why: String, partial: Option<PathBuf> },
    Cancel,
    Retry,
    Dismiss,
    #[serde(skip)]
    Closed(RecordingId),
}

#[derive(Clone, Debug, PartialEq)]
pub enum ExportEffect {
    RenderPreview { token: Token, job: Job },
    Start { token: Token, job: Job },
    Cancel { token: Token },
}

impl Kind for ExportEvent {
    fn kind(&self) -> &'static str {
        match self {
            ExportEvent::Configure { .. } => "configure",
            ExportEvent::Moved { .. } => "moved",
            ExportEvent::Edit(_) => "edit",
            ExportEvent::Preview => "preview",
            ExportEvent::PreviewShown { .. } => "preview-shown",
            ExportEvent::PreviewFailed { .. } => "preview-failed",
            ExportEvent::Start => "start",
            ExportEvent::Progress { .. } => "progress",
            ExportEvent::Finished { .. } => "finished",
            ExportEvent::NotFinished { .. } => "not-finished",
            ExportEvent::Cancel => "cancel",
            ExportEvent::Retry => "retry",
            ExportEvent::Dismiss => "dismiss",
            ExportEvent::Closed(_) => "closed",
        }
    }
}

impl Event for ExportEvent {
    fn reply(&self) -> Option<Token> {
        match self {
            ExportEvent::PreviewShown { token }
            | ExportEvent::PreviewFailed { token, .. }
            | ExportEvent::Progress { token, .. }
            | ExportEvent::Finished { token, .. }
            | ExportEvent::NotFinished { token, .. } => Some(*token),
            _ => None,
        }
    }
}

impl Kind for ExportEffect {
    fn kind(&self) -> &'static str {
        match self {
            ExportEffect::RenderPreview { .. } => "render-preview",
            ExportEffect::Start { .. } => "start",
            ExportEffect::Cancel { .. } => "cancel",
        }
    }
}

impl Default for Export {
    fn default() -> Self {
        Export { state: Exporting::Idle, mint: Mint::default() }
    }
}

impl Export {
    pub fn state(&self) -> &Exporting {
        &self.state
    }

    pub fn running(&self) -> bool {
        matches!(self.state, Exporting::Running { .. })
    }

    fn start(&mut self, job: Job) -> Outcome<ExportEffect> {
        let token = self.mint.next();
        self.state = Exporting::Running { job: job.clone(), token, progress: Progress { hour: job.config.from, ..Progress::default() } };
        Outcome::one(ExportEffect::Start { token, job })
    }
}

impl Machine for Export {
    type Event = ExportEvent;
    type Effect = ExportEffect;

    const TABLE: &'static [Transition] = table! {
        "idle", "configure" => "configuring";
        "configuring", "configure" => "configuring";
        "done", "configure" => "configuring";
        "failed", "configure" => "configuring";
        "cancelled", "configure" => "configuring";
        "configuring", "edit" => "configuring";
        "configuring", "preview" => "configuring" ["render-preview"];
        "configuring", "preview-shown" => "configuring";
        "configuring", "preview-failed" => "configuring";
        "configuring", "start" => "running" ["start"];
        "running", "progress" => "running";
        "running", "finished" => "done";
        "running", "not-finished" => "failed";
        "running", "cancel" => "cancelled" ["cancel"];
        "failed", "retry" => "running" ["start"];
        "cancelled", "retry" => "running" ["start"];
        "configuring", "dismiss" => "idle";
        "done", "dismiss" => "idle";
        "failed", "dismiss" => "idle";
        "cancelled", "dismiss" => "idle";
        "configuring", "closed" => "idle";
        "configuring", "moved" => "configuring";
    };
    const RESTING: &'static [&'static str] = &["idle", "configuring", "done", "failed", "cancelled"];

    fn step(&mut self, event: ExportEvent) -> Outcome<ExportEffect> {
        if let Some(token) = event.reply() {
            if !self.awaiting().contains(&token) {
                return Outcome::Ignored(Ignored::Stale);
            }
        }
        match (&mut self.state, event) {
            (Exporting::Running { .. }, ExportEvent::Configure { .. }) => Outcome::refuse(BUSY),
            (_, ExportEvent::Configure { recording, branch, extent, target }) => {
                let job = Job { recording, branch, extent, target, config: ExportConfig::new(extent) };
                self.state = Exporting::Configuring { job, preview: Preview::Stale };
                Outcome::none()
            }
            (Exporting::Configuring { job, .. }, ExportEvent::Moved { recording, branch, .. }) if job.recording == recording && job.branch == branch => Outcome::Ignored(Ignored::Unchanged),
            (Exporting::Configuring { job, preview }, ExportEvent::Moved { recording, branch, extent }) => {
                let config = ExportConfig { from: extent.first, to: extent.last, ..job.config };
                *job = Job { recording, branch, extent, target: job.target.clone(), config };
                *preview = Preview::Stale;
                Outcome::none()
            }
            (Exporting::Configuring { job, preview }, ExportEvent::Edit(config)) => {
                if config == job.config {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                if let Err(refusal) = config.check(job.extent) {
                    return Outcome::Refused(refusal);
                }
                job.config = config;
                *preview = Preview::Stale;
                Outcome::none()
            }
            (Exporting::Configuring { job, preview }, ExportEvent::Preview) => {
                let token = self.mint.next();
                *preview = Preview::Rendering(token);
                Outcome::one(ExportEffect::RenderPreview { token, job: job.clone() })
            }
            (Exporting::Configuring { preview, .. }, ExportEvent::PreviewShown { .. }) => {
                *preview = Preview::Shown;
                Outcome::none()
            }
            (Exporting::Configuring { preview, .. }, ExportEvent::PreviewFailed { why, .. }) => {
                *preview = Preview::Failed(why);
                Outcome::none()
            }
            (Exporting::Configuring { job, .. }, ExportEvent::Start) => {
                if let Err(refusal) = job.config.check(job.extent) {
                    return Outcome::Refused(refusal);
                }
                let job = job.clone();
                self.start(job)
            }
            (Exporting::Running { progress, .. }, ExportEvent::Progress { progress: next, .. }) => {
                if *progress == next {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                *progress = next;
                Outcome::none()
            }
            (Exporting::Running { job, .. }, ExportEvent::Finished { output, warnings, .. }) => {
                self.state = Exporting::Done { job: job.clone(), output, warnings };
                Outcome::none()
            }
            (Exporting::Running { job, .. }, ExportEvent::NotFinished { why, partial, .. }) => {
                self.state = Exporting::Failed { job: job.clone(), why, partial };
                Outcome::none()
            }
            (Exporting::Running { job, token, .. }, ExportEvent::Cancel) => {
                let effect = ExportEffect::Cancel { token: *token };
                self.state = Exporting::Cancelled { job: job.clone() };
                Outcome::one(effect)
            }
            (Exporting::Failed { job, .. } | Exporting::Cancelled { job }, ExportEvent::Retry) => {
                let job = job.clone();
                self.start(job)
            }
            (Exporting::Configuring { .. } | Exporting::Done { .. } | Exporting::Failed { .. } | Exporting::Cancelled { .. }, ExportEvent::Dismiss) => {
                self.state = Exporting::Idle;
                Outcome::none()
            }
            (Exporting::Configuring { job, .. }, ExportEvent::Closed(recording)) if job.recording == recording => {
                self.state = Exporting::Idle;
                Outcome::none()
            }
            _ => Outcome::Ignored(Ignored::NotNow),
        }
    }

    fn kind(&self) -> &'static str {
        match self.state {
            Exporting::Idle => "idle",
            Exporting::Configuring { .. } => "configuring",
            Exporting::Running { .. } => "running",
            Exporting::Done { .. } => "done",
            Exporting::Failed { .. } => "failed",
            Exporting::Cancelled { .. } => "cancelled",
        }
    }

    fn awaiting(&self) -> Vec<Token> {
        match &self.state {
            Exporting::Configuring { preview: Preview::Rendering(token), .. } | Exporting::Running { token, .. } => vec![*token],
            _ => Vec::new(),
        }
    }
}
