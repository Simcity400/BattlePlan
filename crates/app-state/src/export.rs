use std::path::{Path, PathBuf};

use playback_clock::Extent;

use serde::{Deserialize, Serialize};

use crate::layout::{PageId, PlacementId};
use crate::machine::{table, Event, Ignored, Kind, Machine, Mint, Outcome, Refusal, Token, Transition};
use crate::session::RecordingId;

pub const BUSY: &str = "Another video export is already running. Wait for it to finish or cancel it first.";
pub const UHD_LEFT_OUT: &str = "4K export is left out of this BattlePlan: sizes go up to 1440p (2560 × 1440)";
pub const LONG_SIDE: u32 = 2560;
pub const SHORT_SIDE: u32 = 1440;
pub const PRESETS: [(&str, [u32; 2]); 5] = [("720p", [1280, 720]), ("1080p", [1920, 1080]), ("1440p", [2560, 1440]), ("Vertical", [1080, 1920]), ("Square", [1080, 1080])];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Target {
    Map,
    Widget(PageId, PlacementId),
    Page(PageId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Fps {
    Thirty,
    Sixty,
}

impl Fps {
    pub fn per_second(self) -> u32 {
        match self {
            Fps::Thirty => 30,
            Fps::Sixty => 60,
        }
    }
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Output {
    Video,
    Picture,
}

impl Output {
    pub fn extension(self) -> &'static str {
        match self {
            Output::Video => "mp4",
            Output::Picture => "png",
        }
    }
}

pub fn size_refusal(width: u32, height: u32) -> Option<&'static str> {
    if width < 2 || height < 2 || width % 2 == 1 || height % 2 == 1 {
        return Some("Width and height must be even numbers of pixels.");
    }
    (width.max(height) > LONG_SIDE || width.min(height) > SHORT_SIDE).then_some(UHD_LEFT_OUT)
}

pub fn destination_for(path: &Path, output: Output) -> Result<PathBuf, Refusal> {
    let wanted = output.extension();
    match path.extension().and_then(|extension| extension.to_str()) {
        None => Ok(path.with_extension(wanted)),
        Some(extension) if extension.eq_ignore_ascii_case(wanted) => Ok(path.to_owned()),
        Some(_) => Err(Refusal(format!("The file name must end in .{wanted}."))),
    }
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
    #[serde(default = "video")]
    pub output: Output,
    #[serde(default)]
    pub at: f64,
}

fn video() -> Output {
    Output::Video
}

impl ExportConfig {
    pub fn new(extent: Extent) -> Self {
        ExportConfig {
            from: extent.first,
            to: extent.last,
            hours_per_second: if extent.last - extent.first > 2_400 { 72.0 } else { 24.0 },
            skip_gaps: true,
            cut_card_seconds: 1.0,
            width: 1920,
            height: 1080,
            fps: Fps::Sixty,
            quality: Quality::High,
            framing: Framing::FullPage,
            date_stamp: true,
            audio: true,
            output: Output::Video,
            at: f64::from(extent.first),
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
        if !(self.at.is_finite() && self.at >= f64::from(extent.first) && self.at <= f64::from(extent.last)) {
            return Err(Refusal(format!("Choose a picture hour inside the recording, from hour {} to hour {}.", extent.first, extent.last)));
        }
        size_refusal(self.width, self.height).map_or(Ok(()), |why| Err(Refusal::new(why)))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub recording: RecordingId,
    pub branch: u64,
    pub extent: Extent,
    pub target: Target,
    pub config: ExportConfig,
    pub destination: Option<PathBuf>,
}

impl Job {
    pub fn name(&self) -> String {
        let subject = match &self.target {
            Target::Map => "map".to_owned(),
            Target::Page(page) => page.0.clone(),
            Target::Widget(page, placement) => format!("{}-{}", page.0, placement.0),
        };
        format!("battleplan-{subject}.{}", self.config.output.extension())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Preview {
    Stale,
    Rendering(Token),
    Shown,
    Failed(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Phase {
    #[default]
    Preparing,
    Rendering,
    Finalising,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    pub frame: u32,
    pub frames: u32,
    pub hour: i32,
    #[serde(default)]
    pub phase: Phase,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Exporting {
    Idle,
    Configuring { job: Job, preview: Preview, picking: Option<Token> },
    Running { job: Job, token: Token, progress: Progress },
    Done { job: Job, output: PathBuf, warnings: Vec<String> },
    Failed { job: Job, why: String, partial: Option<i32>, token: Token },
    Saving { job: Job, token: Token },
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
    Destination(PathBuf),
    Preview,
    PreviewShown { token: Token },
    PreviewFailed { token: Token, why: String },
    Start,
    Picked { token: Token, path: Option<PathBuf> },
    Progress { token: Token, progress: Progress },
    Finished { token: Token, output: PathBuf, warnings: Vec<String> },
    NotFinished { token: Token, why: String, partial: Option<i32> },
    Cancel,
    Retry,
    SavePartial,
    Reveal,
    Dismiss,
    #[serde(skip)]
    Closed(RecordingId),
}

#[derive(Clone, Debug, PartialEq)]
pub enum ExportEffect {
    RenderPreview { token: Token, job: Job },
    Pick { token: Token, name: String, output: Output },
    Start { token: Token, job: Job },
    Cancel { token: Token },
    SavePartial { token: Token, job: Job },
    Forget { token: Token },
    Reveal { path: PathBuf },
}

impl Kind for ExportEvent {
    fn kind(&self) -> &'static str {
        match self {
            ExportEvent::Configure { .. } => "configure",
            ExportEvent::Moved { .. } => "moved",
            ExportEvent::Edit(_) => "edit",
            ExportEvent::Destination(_) => "destination",
            ExportEvent::Preview => "preview",
            ExportEvent::PreviewShown { .. } => "preview-shown",
            ExportEvent::PreviewFailed { .. } => "preview-failed",
            ExportEvent::Start => "start",
            ExportEvent::Picked { .. } => "picked",
            ExportEvent::Progress { .. } => "progress",
            ExportEvent::Finished { .. } => "finished",
            ExportEvent::NotFinished { .. } => "not-finished",
            ExportEvent::Cancel => "cancel",
            ExportEvent::Retry => "retry",
            ExportEvent::SavePartial => "save-partial",
            ExportEvent::Reveal => "reveal",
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
            | ExportEvent::Picked { token, .. }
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
            ExportEffect::Pick { .. } => "pick",
            ExportEffect::Start { .. } => "start",
            ExportEffect::Cancel { .. } => "cancel",
            ExportEffect::SavePartial { .. } => "save-partial",
            ExportEffect::Forget { .. } => "forget",
            ExportEffect::Reveal { .. } => "reveal",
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
        matches!(self.state, Exporting::Running { .. } | Exporting::Saving { .. })
    }

    fn start(&mut self, job: Job) -> Outcome<ExportEffect> {
        let token = self.mint.next();
        self.state = Exporting::Running { job: job.clone(), token, progress: Progress { hour: job.config.from, ..Progress::default() } };
        Outcome::one(ExportEffect::Start { token, job })
    }

    fn leave_failed(&mut self, next: Exporting) -> Outcome<ExportEffect> {
        let held = match &self.state {
            Exporting::Failed { token, partial: Some(_), .. } => Some(*token),
            _ => None,
        };
        self.state = next;
        held.map_or_else(Outcome::none, |token| Outcome::one(ExportEffect::Forget { token }))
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
        "failed", "configure" => "configuring" ["forget"];
        "cancelled", "configure" => "configuring";
        "configuring", "edit" => "configuring";
        "configuring", "destination" => "configuring";
        "configuring", "preview" => "configuring" ["render-preview"];
        "configuring", "preview-shown" => "configuring";
        "configuring", "preview-failed" => "configuring";
        "configuring", "start" => "configuring" ["pick"];
        "configuring", "start" => "running" ["start"];
        "configuring", "picked" => "configuring";
        "configuring", "picked" => "running" ["start"];
        "running", "progress" => "running";
        "running", "finished" => "done";
        "running", "not-finished" => "failed";
        "running", "cancel" => "cancelled" ["cancel"];
        "failed", "retry" => "running" ["start"];
        "failed", "retry" => "running" ["forget", "start"];
        "cancelled", "retry" => "running" ["start"];
        "failed", "save-partial" => "saving" ["save-partial"];
        "saving", "finished" => "done";
        "saving", "not-finished" => "failed";
        "done", "reveal" => "done" ["reveal"];
        "configuring", "dismiss" => "idle";
        "done", "dismiss" => "idle";
        "failed", "dismiss" => "idle";
        "failed", "dismiss" => "idle" ["forget"];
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
            (Exporting::Running { .. } | Exporting::Saving { .. }, ExportEvent::Configure { .. }) => Outcome::refuse(BUSY),
            (_, ExportEvent::Configure { recording, branch, extent, target }) => {
                let job = Job { recording, branch, extent, target, config: ExportConfig::new(extent), destination: None };
                self.leave_failed(Exporting::Configuring { job, preview: Preview::Stale, picking: None })
            }
            (Exporting::Configuring { job, .. }, ExportEvent::Moved { recording, branch, .. }) if job.recording == recording && job.branch == branch => Outcome::Ignored(Ignored::Unchanged),
            (Exporting::Configuring { job, preview, .. }, ExportEvent::Moved { recording, branch, extent }) => {
                let config = ExportConfig { from: extent.first, to: extent.last, at: f64::from(extent.first), ..job.config };
                *job = Job { recording, branch, extent, target: job.target.clone(), config, destination: job.destination.clone() };
                *preview = Preview::Stale;
                Outcome::none()
            }
            (Exporting::Configuring { job, preview, .. }, ExportEvent::Edit(config)) => {
                if config == job.config {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                if let Err(refusal) = config.check(job.extent) {
                    return Outcome::Refused(refusal);
                }
                if config.output != job.config.output {
                    job.destination = None;
                }
                job.config = config;
                *preview = Preview::Stale;
                Outcome::none()
            }
            (Exporting::Configuring { job, .. }, ExportEvent::Destination(path)) => match destination_for(&path, job.config.output) {
                Ok(path) if job.destination.as_ref() == Some(&path) => Outcome::Ignored(Ignored::Unchanged),
                Ok(path) => {
                    job.destination = Some(path);
                    Outcome::none()
                }
                Err(refusal) => Outcome::Refused(refusal),
            },
            (Exporting::Configuring { job, preview, .. }, ExportEvent::Preview) => {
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
            (Exporting::Configuring { picking: Some(_), .. }, ExportEvent::Start) => Outcome::Ignored(Ignored::NotNow),
            (Exporting::Configuring { job, picking, .. }, ExportEvent::Start) => {
                if let Err(refusal) = job.config.check(job.extent) {
                    return Outcome::Refused(refusal);
                }
                if job.destination.is_none() {
                    let token = self.mint.next();
                    *picking = Some(token);
                    return Outcome::one(ExportEffect::Pick { token, name: job.name(), output: job.config.output });
                }
                let job = job.clone();
                self.start(job)
            }
            (Exporting::Configuring { picking, .. }, ExportEvent::Picked { path: None, .. }) => {
                *picking = None;
                Outcome::none()
            }
            (Exporting::Configuring { job, picking, .. }, ExportEvent::Picked { path: Some(path), .. }) => {
                *picking = None;
                let path = match destination_for(&path, job.config.output) {
                    Ok(path) => path,
                    Err(refusal) => return Outcome::Refused(refusal),
                };
                job.destination = Some(path);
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
            (Exporting::Running { job, .. } | Exporting::Saving { job, .. }, ExportEvent::Finished { output, warnings, .. }) => {
                self.state = Exporting::Done { job: job.clone(), output, warnings };
                Outcome::none()
            }
            (Exporting::Running { job, token, .. } | Exporting::Saving { job, token }, ExportEvent::NotFinished { why, partial, .. }) => {
                self.state = Exporting::Failed { job: job.clone(), why, partial, token: *token };
                Outcome::none()
            }
            (Exporting::Running { job, token, .. }, ExportEvent::Cancel) => {
                let effect = ExportEffect::Cancel { token: *token };
                self.state = Exporting::Cancelled { job: job.clone() };
                Outcome::one(effect)
            }
            (Exporting::Failed { job, .. } | Exporting::Cancelled { job }, ExportEvent::Retry) => {
                let job = job.clone();
                let mut effects = self.leave_failed(Exporting::Idle).effects();
                effects.extend(self.start(job).effects());
                Outcome::Applied(effects)
            }
            (Exporting::Failed { job, partial: Some(_), token, .. }, ExportEvent::SavePartial) => {
                let (job, token) = (job.clone(), *token);
                self.state = Exporting::Saving { job: job.clone(), token };
                Outcome::one(ExportEffect::SavePartial { token, job })
            }
            (Exporting::Done { output, .. }, ExportEvent::Reveal) => Outcome::one(ExportEffect::Reveal { path: output.clone() }),
            (Exporting::Configuring { .. } | Exporting::Done { .. } | Exporting::Failed { .. } | Exporting::Cancelled { .. }, ExportEvent::Dismiss) => self.leave_failed(Exporting::Idle),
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
            Exporting::Saving { .. } => "saving",
            Exporting::Cancelled { .. } => "cancelled",
        }
    }

    fn awaiting(&self) -> Vec<Token> {
        match &self.state {
            Exporting::Configuring { preview: Preview::Rendering(token), picking, .. } => std::iter::once(*token).chain(*picking).collect(),
            Exporting::Configuring { picking: Some(token), .. } | Exporting::Running { token, .. } | Exporting::Saving { token, .. } => vec![*token],
            _ => Vec::new(),
        }
    }
}
