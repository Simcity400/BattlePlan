use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::machine::{table, Event, Ignored, Kind, Machine, Mint, Outcome, Token, Transition};
use crate::settings::Theme;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImageUse {
    Backdrop,
    MainBackdrop,
    SidebarIcon(String),
    WidgetIcon(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Job {
    ImportTheme { from: PathBuf },
    ExportTheme { theme: Theme, to: PathBuf },
    StoreImage { from: PathBuf, use_for: ImageUse },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Files {
    Idle,
    Busy { job: Job, token: Token, under: Option<crate::settings::Choice> },
    Failed { job: Job, why: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileJobs {
    state: Files,
    mint: Mint,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FilesEvent {
    Start(Job),
    #[serde(skip)]
    StartUnder(Job, crate::settings::Choice),
    Cancel,
    Retry,
    Dismiss,
    Imported { token: Token, theme: Theme },
    Exported { token: Token },
    Stored { token: Token, image: String },
    NotDone { token: Token, why: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FilesEffect {
    Import { token: Token, from: PathBuf },
    Export { token: Token, theme: Theme, to: PathBuf },
    Store { token: Token, from: PathBuf },
}

impl Kind for FilesEvent {
    fn kind(&self) -> &'static str {
        match self {
            FilesEvent::Start(_) | FilesEvent::StartUnder(..) => "start",
            FilesEvent::Cancel => "cancel",
            FilesEvent::Retry => "retry",
            FilesEvent::Dismiss => "dismiss",
            FilesEvent::Imported { .. } => "imported",
            FilesEvent::Exported { .. } => "exported",
            FilesEvent::Stored { .. } => "stored",
            FilesEvent::NotDone { .. } => "not-done",
        }
    }
}

impl Event for FilesEvent {
    fn reply(&self) -> Option<Token> {
        match self {
            FilesEvent::Imported { token, .. } | FilesEvent::Exported { token } | FilesEvent::Stored { token, .. } | FilesEvent::NotDone { token, .. } => Some(*token),
            _ => None,
        }
    }
}

impl Kind for FilesEffect {
    fn kind(&self) -> &'static str {
        match self {
            FilesEffect::Import { .. } => "import",
            FilesEffect::Export { .. } => "export",
            FilesEffect::Store { .. } => "store",
        }
    }
}

pub fn label(from: &std::path::Path) -> String {
    from.file_stem().map(|stem| stem.to_string_lossy().trim().to_owned()).filter(|stem| !stem.is_empty()).unwrap_or_else(|| "Image".to_owned())
}
pub const WAIT_FOR_FILE: &str = "Another file is still being read or written. Wait for it, or cancel it.";

pub fn job_name(job: &Job) -> &'static str {
    match job {
        Job::ImportTheme { .. } => "theme import",
        Job::ExportTheme { .. } => "theme export",
        Job::StoreImage { .. } => "image copy",
    }
}

pub fn not_chosen(label: &str, backdrop: bool) -> String {
    if backdrop {
        format!("“{label}” was added to your backdrop images but not used, because the backdrop changed or the theme closed while it was copied. Choose it under Backdrop to use it.")
    } else {
        format!("“{label}” wasn’t used, because the icon changed while it was copied. Choose it again to use it.")
    }
}

pub fn not_opened(theme: &str) -> String {
    format!("The theme “{theme}” was imported but not opened, because another theme is being edited. Finish or cancel that one, then import “{theme}” again.")
}

pub fn failure(job: &Job) -> &'static str {
    match job {
        Job::ImportTheme { .. } => "Couldn’t import the theme.",
        Job::ExportTheme { .. } => "Couldn’t save the theme as a file.",
        Job::StoreImage { .. } => "Couldn’t keep that image.",
    }
}

impl Default for FileJobs {
    fn default() -> Self {
        FileJobs { state: Files::Idle, mint: Mint::default() }
    }
}

impl FileJobs {
    pub fn state(&self) -> &Files {
        &self.state
    }

    pub fn job(&self) -> Option<&Job> {
        match &self.state {
            Files::Idle => None,
            Files::Busy { job, .. } | Files::Failed { job, .. } => Some(job),
        }
    }

    pub fn under(&self) -> Option<&crate::settings::Choice> {
        match &self.state {
            Files::Busy { under, .. } => under.as_ref(),
            _ => None,
        }
    }

    fn start(&mut self, job: Job, under: Option<crate::settings::Choice>) -> Outcome<FilesEffect> {
        let token = self.mint.next();
        let effect = match &job {
            Job::ImportTheme { from } => FilesEffect::Import { token, from: from.clone() },
            Job::ExportTheme { theme, to } => FilesEffect::Export { token, theme: theme.clone(), to: to.clone() },
            Job::StoreImage { from, .. } => FilesEffect::Store { token, from: from.clone() },
        };
        self.state = Files::Busy { job, token, under };
        Outcome::one(effect)
    }
}

impl Machine for FileJobs {
    type Event = FilesEvent;
    type Effect = FilesEffect;

    const TABLE: &'static [Transition] = table! {
        "idle", "start" => "busy" ["import"];
        "idle", "start" => "busy" ["export"];
        "idle", "start" => "busy" ["store"];
        "failed", "start" => "busy" ["import"];
        "failed", "start" => "busy" ["export"];
        "failed", "start" => "busy" ["store"];
        "failed", "retry" => "busy" ["import"];
        "failed", "retry" => "busy" ["export"];
        "failed", "retry" => "busy" ["store"];
        "busy", "cancel" => "idle";
        "failed", "dismiss" => "idle";
        "busy", "imported" => "idle";
        "busy", "exported" => "idle";
        "busy", "stored" => "idle";
        "busy", "not-done" => "failed";
    };
    const RESTING: &'static [&'static str] = &["idle", "failed"];

    fn step(&mut self, event: FilesEvent) -> Outcome<FilesEffect> {
        if let Some(token) = event.reply() {
            if !self.awaiting().contains(&token) {
                return Outcome::Ignored(Ignored::Stale);
            }
        }
        match (&self.state, event) {
            (Files::Busy { .. }, FilesEvent::Start(_) | FilesEvent::StartUnder(..)) => Outcome::refuse(WAIT_FOR_FILE),
            (_, FilesEvent::Start(job)) => self.start(job, None),
            (_, FilesEvent::StartUnder(job, under)) => self.start(job, Some(under)),
            (Files::Failed { job, .. }, FilesEvent::Retry) => {
                let job = job.clone();
                self.start(job, None)
            }
            (Files::Busy { .. }, FilesEvent::Cancel) | (Files::Failed { .. }, FilesEvent::Dismiss) => {
                self.state = Files::Idle;
                Outcome::none()
            }
            (Files::Busy { job, .. }, FilesEvent::Imported { .. }) if matches!(job, Job::ImportTheme { .. }) => {
                self.state = Files::Idle;
                Outcome::none()
            }
            (Files::Busy { job, .. }, FilesEvent::Exported { .. }) if matches!(job, Job::ExportTheme { .. }) => {
                self.state = Files::Idle;
                Outcome::none()
            }
            (Files::Busy { job, .. }, FilesEvent::Stored { .. }) if matches!(job, Job::StoreImage { .. }) => {
                self.state = Files::Idle;
                Outcome::none()
            }
            (Files::Busy { job, .. }, FilesEvent::NotDone { why, .. }) => {
                self.state = Files::Failed { job: job.clone(), why };
                Outcome::none()
            }
            _ => Outcome::Ignored(Ignored::NotNow),
        }
    }

    fn kind(&self) -> &'static str {
        match self.state {
            Files::Idle => "idle",
            Files::Busy { .. } => "busy",
            Files::Failed { .. } => "failed",
        }
    }

    fn awaiting(&self) -> Vec<Token> {
        match &self.state {
            Files::Busy { token, .. } => vec![*token],
            _ => Vec::new(),
        }
    }
}
