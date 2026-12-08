use std::path::{Path, PathBuf};

use playback_clock::Extent;

use serde::{Deserialize, Serialize};

use crate::layout::{PageId, PlacementId};
use crate::machine::{table, Event, Ignored, Kind, Machine, Mint, Outcome, Refusal, Token, Transition};
use crate::map::Place;
use crate::session::RecordingId;

pub const BUSY: &str = "Another video export is already running. Wait for it to finish or cancel it first.";
pub const UHD_LEFT_OUT: &str = "4K export is left out of this BattlePlan: sizes go up to 1440p (2560 × 1440)";
pub const LONG_SIDE: u32 = 2560;
pub const SHORT_SIDE: u32 = 1440;
pub const PRESETS: [(&str, [u32; 2]); 5] = [("720p", [1280, 720]), ("1080p", [1920, 1080]), ("1440p", [2560, 1440]), ("Vertical", [1080, 1920]), ("Square", [1080, 1080])];
pub const CROP_MIN: f32 = 0.05;
pub const CUT_SECONDS: std::ops::RangeInclusive<f64> = 0.25..=5.0;
pub const PREVIEW_BOUND: [u32; 2] = [1280, 720];
pub const BAD_CROP: &str = "The crop must lie inside the map's frame.";
pub const NO_VIEW_SIZE: &str = "The shown view has no size.";

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Crop {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Default for Crop {
    fn default() -> Self {
        Crop::FULL
    }
}

impl Crop {
    pub const FULL: Crop = Crop { x: 0.0, y: 0.0, width: 1.0, height: 1.0 };

    pub fn normalized(self) -> Self {
        let finite = |value: f32, otherwise: f32| if value.is_finite() { value } else { otherwise };
        let width = finite(self.width, 1.0).clamp(CROP_MIN, 1.0);
        let height = finite(self.height, 1.0).clamp(CROP_MIN, 1.0);
        Crop { x: finite(self.x, 0.0).clamp(0.0, 1.0 - width), y: finite(self.y, 0.0).clamp(0.0, 1.0 - height), width, height }
    }

    pub fn is_full(self) -> bool {
        self == Crop::FULL
    }

    pub fn fit(source: [u32; 2], output: [u32; 2]) -> Self {
        let aspect = |size: [u32; 2]| size[0].max(1) as f32 / size[1].max(1) as f32;
        let (source, output) = (aspect(source), aspect(output));
        let (width, height) = if output >= source { (1.0, source / output) } else { (output / source, 1.0) };
        Crop { x: (1.0 - width) / 2.0, y: (1.0 - height) / 2.0, width, height }.normalized()
    }
}

pub fn even(value: f64) -> u32 {
    let rounded = (value / 2.0).round() * 2.0;
    if rounded.is_finite() && rounded >= 2.0 { rounded.min(f64::from(u32::MAX - 1)) as u32 } else { 2 }
}

pub fn within(size: [u32; 2], bound: [u32; 2]) -> [u32; 2] {
    let factor = (f64::from(bound[0]) / f64::from(size[0].max(1))).min(f64::from(bound[1]) / f64::from(size[1].max(1))).min(1.0);
    [even(f64::from(size[0]) * factor), even(f64::from(size[1]) * factor)]
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Framed {
    pub hour: i32,
    pub place: Option<Place>,
    pub viewport: Option<[u32; 2]>,
    #[serde(default)]
    pub drill: Option<Drill>,
    #[serde(default)]
    pub map: crate::map::ViewerOptions,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Drill {
    pub path: Vec<String>,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Target {
    Map,
    Widget(PageId, PlacementId),
    Page(PageId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Fps {
    TwentyFour,
    Thirty,
    Sixty,
    OneTwenty,
}

pub const FPS_CHOICES: &str = "a frame rate of 24, 30, 60 or 120";

impl Fps {
    pub const ALL: [Fps; 4] = [Fps::TwentyFour, Fps::Thirty, Fps::Sixty, Fps::OneTwenty];

    pub fn per_second(self) -> u32 {
        match self {
            Fps::TwentyFour => 24,
            Fps::Thirty => 30,
            Fps::Sixty => 60,
            Fps::OneTwenty => 120,
        }
    }

    pub fn of(per_second: u32) -> Option<Fps> {
        Fps::ALL.into_iter().find(|fps| fps.per_second() == per_second)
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
    #[serde(default)]
    pub crop: Crop,
    #[serde(default)]
    pub follow_pinned: bool,
    #[serde(default)]
    pub header: Header,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Header {
    pub title: bool,
    pub country: bool,
    pub path: bool,
    pub total: bool,
}

impl Default for Header {
    fn default() -> Self {
        Header { title: true, country: true, path: false, total: true }
    }
}

fn video() -> Output {
    Output::Video
}

impl ExportConfig {
    pub fn at_playhead(extent: Extent, playhead: i32) -> Self {
        ExportConfig { at: f64::from(playhead.clamp(extent.first, extent.last)), ..ExportConfig::new(extent) }
    }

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
            audio: false,
            output: Output::Video,
            at: f64::from(extent.first),
            crop: Crop::FULL,
            follow_pinned: false,
            header: Header::default(),
        }
    }

    pub fn first_hour(&self) -> i32 {
        match self.output {
            Output::Picture => self.at.floor() as i32,
            Output::Video => self.from,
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
        if self.crop.normalized() != self.crop {
            return Err(Refusal::new(BAD_CROP));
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
    pub framed: Framed,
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

    pub fn source(&self) -> [u32; 2] {
        self.framed.viewport.unwrap_or([self.config.width, self.config.height])
    }

    pub fn whole(&self) -> Job {
        let [width, height] = within(self.source(), PREVIEW_BOUND);
        Job { config: ExportConfig { crop: Crop::FULL, width, height, ..self.config }, ..self.clone() }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Preview {
    Stale,
    Rendering(Token),
    RenderingWhole(Token),
    Shown,
    Whole,
    Failed(String),
}

impl Preview {
    fn rendering(&self) -> Option<Token> {
        match self {
            Preview::Rendering(token) | Preview::RenderingWhole(token) => Some(*token),
            Preview::Stale | Preview::Shown | Preview::Whole | Preview::Failed(_) => None,
        }
    }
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
    behind: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ExportEvent {
    #[serde(skip)]
    Configure { recording: RecordingId, branch: u64, extent: Extent, target: Target, framed: Framed },
    #[serde(skip)]
    Moved { recording: RecordingId, branch: u64, extent: Extent, hour: i32 },
    Edit(ExportConfig),
    Drilled(Option<Drill>),
    Destination(PathBuf),
    Viewport([u32; 2]),
    Preview,
    PreviewWhole,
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
    Hide,
    Show,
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
            ExportEvent::Drilled(_) => "drilled",
            ExportEvent::Destination(_) => "destination",
            ExportEvent::Viewport(_) => "viewport",
            ExportEvent::Preview => "preview",
            ExportEvent::PreviewWhole => "preview-whole",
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
            ExportEvent::Hide => "hide",
            ExportEvent::Show => "show",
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
        Export { state: Exporting::Idle, mint: Mint::default(), behind: false }
    }
}

impl Export {
    pub fn state(&self) -> &Exporting {
        &self.state
    }

    pub fn running(&self) -> bool {
        matches!(self.state, Exporting::Running { .. } | Exporting::Saving { .. })
    }

    pub fn behind(&self) -> bool {
        self.behind
    }

    fn start(&mut self, job: Job) -> Outcome<ExportEffect> {
        let token = self.mint.next();
        self.state = Exporting::Running { job: job.clone(), token, progress: Progress { hour: job.config.first_hour(), ..Progress::default() } };
        Outcome::one(ExportEffect::Start { token, job })
    }

    fn set_behind(&mut self, behind: bool) -> Outcome<ExportEffect> {
        if self.behind == behind {
            return Outcome::Ignored(Ignored::Unchanged);
        }
        self.behind = behind;
        Outcome::none()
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
        "configuring", "drilled" => "configuring";
        "configuring", "destination" => "configuring";
        "configuring", "viewport" => "configuring";
        "configuring", "preview" => "configuring" ["render-preview"];
        "configuring", "preview-whole" => "configuring" ["render-preview"];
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
        "saving", "dismiss" => "idle";
        "running", "hide" => "running";
        "running", "show" => "running";
        "done", "show" => "done";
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
            (_, ExportEvent::Configure { recording, branch, extent, target, framed }) => {
                self.behind = false;
                let job = Job { recording, branch, extent, target, config: ExportConfig::at_playhead(extent, framed.hour), destination: None, framed };
                self.leave_failed(Exporting::Configuring { job, preview: Preview::Stale, picking: None })
            }
            (Exporting::Configuring { job, .. }, ExportEvent::Moved { recording, branch, .. }) if job.recording == recording && job.branch == branch => Outcome::Ignored(Ignored::Unchanged),
            (Exporting::Configuring { job, preview, .. }, ExportEvent::Moved { recording, branch, extent, hour }) => {
                let defaults = ExportConfig::at_playhead(extent, hour);
                let config = ExportConfig { from: defaults.from, to: defaults.to, at: defaults.at, ..job.config };
                let framed = Framed { hour: hour.clamp(extent.first, extent.last), ..job.framed.clone() };
                *job = Job { recording, branch, extent, target: job.target.clone(), config, destination: job.destination.clone(), framed };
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
                let crop_only = ExportConfig { crop: config.crop, ..job.config } == config;
                job.config = config;
                if !(crop_only && *preview == Preview::Whole) {
                    *preview = Preview::Stale;
                }
                Outcome::none()
            }
            (Exporting::Configuring { job, .. }, ExportEvent::Drilled(_)) if !matches!(job.target, Target::Widget(..)) => Outcome::Ignored(Ignored::NotNow),
            (Exporting::Configuring { job, preview, .. }, ExportEvent::Drilled(drill)) => {
                if job.framed.drill == drill {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                job.framed.drill = drill;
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
            (Exporting::Configuring { job, .. }, ExportEvent::Viewport(viewport)) => {
                if job.framed.viewport == Some(viewport) {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                if viewport.contains(&0) {
                    return Outcome::refuse(NO_VIEW_SIZE);
                }
                job.framed.viewport = Some(viewport);
                Outcome::none()
            }
            (Exporting::Configuring { job, preview, .. }, ExportEvent::Preview) => {
                let token = self.mint.next();
                *preview = Preview::Rendering(token);
                Outcome::one(ExportEffect::RenderPreview { token, job: job.clone() })
            }
            (Exporting::Configuring { job, preview, .. }, ExportEvent::PreviewWhole) => {
                let token = self.mint.next();
                *preview = Preview::RenderingWhole(token);
                Outcome::one(ExportEffect::RenderPreview { token, job: job.whole() })
            }
            (Exporting::Configuring { preview, .. }, ExportEvent::PreviewShown { token } | ExportEvent::PreviewFailed { token, .. })
                if preview.rendering() != Some(token) =>
            {
                Outcome::Ignored(Ignored::Stale)
            }
            (Exporting::Configuring { picking, .. }, ExportEvent::Picked { token, .. }) if *picking != Some(token) => Outcome::Ignored(Ignored::Stale),
            (Exporting::Configuring { preview, .. }, ExportEvent::PreviewShown { .. }) => {
                *preview = if matches!(preview, Preview::RenderingWhole(_)) { Preview::Whole } else { Preview::Shown };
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
                let Ok(path) = destination_for(&path, job.config.output) else { return Outcome::none() };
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
                self.behind = false;
                self.state = Exporting::Failed { job: job.clone(), why, partial, token: *token };
                Outcome::none()
            }
            (Exporting::Running { job, token, .. }, ExportEvent::Cancel) => {
                let effect = ExportEffect::Cancel { token: *token };
                self.behind = false;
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
            (Exporting::Configuring { .. } | Exporting::Done { .. } | Exporting::Failed { .. } | Exporting::Cancelled { .. } | Exporting::Saving { .. }, ExportEvent::Dismiss) => {
                self.behind = false;
                self.leave_failed(Exporting::Idle)
            }
            (Exporting::Running { .. }, ExportEvent::Hide) => self.set_behind(true),
            (Exporting::Running { .. } | Exporting::Done { .. }, ExportEvent::Show) => self.set_behind(false),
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
            Exporting::Configuring { preview: Preview::Rendering(token) | Preview::RenderingWhole(token), picking, .. } => std::iter::once(*token).chain(*picking).collect(),
            Exporting::Configuring { picking: Some(token), .. } | Exporting::Running { token, .. } | Exporting::Saving { token, .. } => vec![*token],
            _ => Vec::new(),
        }
    }
}
