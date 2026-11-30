use serde::{Deserialize, Serialize};

use crate::machine::{table, Event, Ignored, Kind, Machine, Mint, Outcome, Token, Transition};

pub const FIRST_CHECK_SECONDS: f64 = 15.0;
pub const CHECK_EVERY_SECONDS: f64 = 240.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Offer {
    Update,
    Downgrade,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Found {
    UpToDate { version: String },
    Available { version: String, offer: Offer },
    Disabled { why: String },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Updating {
    Disabled { why: String },
    Idle { due: f64 },
    Checking { token: Token },
    UpToDate { version: String, due: f64 },
    CheckFailed { why: String, due: f64 },
    Available { version: String, offer: Offer },
    Downloading { token: Token, version: String, offer: Offer, percent: u8 },
    DownloadFailed { version: String, offer: Offer, why: String },
    Downloaded { version: String, offer: Offer },
    Blocked { version: String, offer: Offer, why: String },
    Installing { token: Token, version: String, offer: Offer },
    InstallFailed { version: String, offer: Offer, why: String },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Update {
    state: Updating,
    mint: Mint,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum UpdateEvent {
    Check,
    Download,
    #[serde(skip)]
    Install,
    #[serde(skip)]
    ChannelChanged,
    Tick(f64),
    Checked { token: Token, found: Found },
    NotChecked { token: Token, why: String },
    Progress { token: Token, percent: u8 },
    Downloaded { token: Token, blocked: Option<String> },
    NotDownloaded { token: Token, why: String },
    NotInstalled { token: Token, why: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateEffect {
    Check { token: Token },
    Download { token: Token },
    Install { token: Token },
}

impl Kind for UpdateEvent {
    fn kind(&self) -> &'static str {
        match self {
            UpdateEvent::Check => "check",
            UpdateEvent::Download => "download",
            UpdateEvent::Install => "install",
            UpdateEvent::ChannelChanged => "channel-changed",
            UpdateEvent::Tick(_) => "tick",
            UpdateEvent::Checked { .. } => "checked",
            UpdateEvent::NotChecked { .. } => "not-checked",
            UpdateEvent::Progress { .. } => "progress",
            UpdateEvent::Downloaded { .. } => "downloaded",
            UpdateEvent::NotDownloaded { .. } => "not-downloaded",
            UpdateEvent::NotInstalled { .. } => "not-installed",
        }
    }
}

impl Event for UpdateEvent {
    fn reply(&self) -> Option<Token> {
        match self {
            UpdateEvent::Checked { token, .. }
            | UpdateEvent::NotChecked { token, .. }
            | UpdateEvent::Progress { token, .. }
            | UpdateEvent::Downloaded { token, .. }
            | UpdateEvent::NotDownloaded { token, .. }
            | UpdateEvent::NotInstalled { token, .. } => Some(*token),
            _ => None,
        }
    }
}

impl Kind for UpdateEffect {
    fn kind(&self) -> &'static str {
        match self {
            UpdateEffect::Check { .. } => "check",
            UpdateEffect::Download { .. } => "download",
            UpdateEffect::Install { .. } => "install",
        }
    }
}

pub const NOTHING_TO_INSTALL: &str = "No update has been downloaded.";
pub const WAIT_TO_CHANGE: &str = "Wait for the update to finish before changing the channel.";

impl Update {
    pub fn new(disabled: Option<String>) -> Self {
        let state = match disabled {
            Some(why) => Updating::Disabled { why },
            None => Updating::Idle { due: FIRST_CHECK_SECONDS },
        };
        Update { state, mint: Mint::default() }
    }

    pub fn state(&self) -> &Updating {
        &self.state
    }

    pub fn installable(&self) -> bool {
        matches!(self.state, Updating::Downloaded { .. } | Updating::InstallFailed { .. })
    }

    pub fn channel_locked(&self) -> Option<&'static str> {
        matches!(self.state, Updating::Downloading { .. } | Updating::Installing { .. }).then_some(WAIT_TO_CHANGE)
    }

    fn check(&mut self) -> Outcome<UpdateEffect> {
        let token = self.mint.next();
        self.state = Updating::Checking { token };
        Outcome::one(UpdateEffect::Check { token })
    }
}

impl Machine for Update {
    type Event = UpdateEvent;
    type Effect = UpdateEffect;

    const TABLE: &'static [Transition] = table! {
        "idle", "check" => "checking" ["check"];
        "checking", "check" => "checking" ["check"];
        "up-to-date", "check" => "checking" ["check"];
        "check-failed", "check" => "checking" ["check"];
        "available", "check" => "checking" ["check"];
        "download-failed", "check" => "checking" ["check"];
        "idle", "tick" => "idle";
        "idle", "tick" => "checking" ["check"];
        "up-to-date", "tick" => "up-to-date";
        "up-to-date", "tick" => "checking" ["check"];
        "check-failed", "tick" => "check-failed";
        "check-failed", "tick" => "checking" ["check"];
        "idle", "channel-changed" => "checking" ["check"];
        "checking", "channel-changed" => "checking" ["check"];
        "up-to-date", "channel-changed" => "checking" ["check"];
        "check-failed", "channel-changed" => "checking" ["check"];
        "available", "channel-changed" => "checking" ["check"];
        "download-failed", "channel-changed" => "checking" ["check"];
        "downloaded", "channel-changed" => "checking" ["check"];
        "blocked", "channel-changed" => "checking" ["check"];
        "install-failed", "channel-changed" => "checking" ["check"];
        "checking", "checked" => "up-to-date";
        "checking", "checked" => "available";
        "checking", "checked" => "disabled";
        "checking", "not-checked" => "check-failed";
        "available", "download" => "downloading" ["download"];
        "downloading", "download" => "downloading" ["download"];
        "download-failed", "download" => "downloading" ["download"];
        "downloading", "progress" => "downloading";
        "downloading", "downloaded" => "downloaded";
        "downloading", "downloaded" => "blocked";
        "downloading", "not-downloaded" => "download-failed";
        "downloaded", "install" => "installing" ["install"];
        "install-failed", "install" => "installing" ["install"];
        "installing", "not-installed" => "install-failed";
    };
    const RESTING: &'static [&'static str] = &[
        "disabled",
        "idle",
        "checking",
        "up-to-date",
        "check-failed",
        "available",
        "downloading",
        "download-failed",
        "downloaded",
        "blocked",
        "installing",
        "install-failed",
    ];

    fn step(&mut self, event: UpdateEvent) -> Outcome<UpdateEffect> {
        if let Some(token) = event.reply() {
            if !self.awaiting().contains(&token) {
                return Outcome::Ignored(Ignored::Stale);
            }
        }
        match (&mut self.state, event) {
            (Updating::Idle { .. } | Updating::Checking { .. } | Updating::UpToDate { .. } | Updating::CheckFailed { .. } | Updating::Available { .. } | Updating::DownloadFailed { .. }, UpdateEvent::Check) => self.check(),
            (_, UpdateEvent::Tick(seconds)) if !(seconds.is_finite() && seconds > 0.0) => Outcome::Ignored(Ignored::NotNow),
            (Updating::Idle { due } | Updating::UpToDate { due, .. } | Updating::CheckFailed { due, .. }, UpdateEvent::Tick(seconds)) => {
                *due -= seconds;
                if *due > 0.0 { Outcome::none() } else { self.check() }
            }
            (Updating::Disabled { .. } | Updating::Downloading { .. } | Updating::Installing { .. }, UpdateEvent::ChannelChanged) => Outcome::Ignored(Ignored::NotNow),
            (_, UpdateEvent::ChannelChanged) => self.check(),
            (Updating::Checking { .. }, UpdateEvent::Checked { found, .. }) => {
                self.state = match found {
                    Found::UpToDate { version } => Updating::UpToDate { version, due: CHECK_EVERY_SECONDS },
                    Found::Available { version, offer } => Updating::Available { version, offer },
                    Found::Disabled { why } => Updating::Disabled { why },
                };
                Outcome::none()
            }
            (Updating::Checking { .. }, UpdateEvent::NotChecked { why, .. }) => {
                self.state = Updating::CheckFailed { why, due: CHECK_EVERY_SECONDS };
                Outcome::none()
            }
            (Updating::Available { version, offer } | Updating::Downloading { version, offer, .. } | Updating::DownloadFailed { version, offer, .. }, UpdateEvent::Download) => {
                let (version, offer, token) = (version.clone(), *offer, self.mint.next());
                self.state = Updating::Downloading { token, version, offer, percent: 0 };
                Outcome::one(UpdateEffect::Download { token })
            }
            (Updating::Downloading { percent, .. }, UpdateEvent::Progress { percent: next, .. }) => {
                let next = next.min(100);
                if *percent == next {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                *percent = next;
                Outcome::none()
            }
            (Updating::Downloading { version, offer, .. }, UpdateEvent::Downloaded { blocked, .. }) => {
                let (version, offer) = (version.clone(), *offer);
                self.state = match blocked {
                    None => Updating::Downloaded { version, offer },
                    Some(why) => Updating::Blocked { version, offer, why },
                };
                Outcome::none()
            }
            (Updating::Downloading { version, offer, .. }, UpdateEvent::NotDownloaded { why, .. }) => {
                self.state = Updating::DownloadFailed { version: version.clone(), offer: *offer, why };
                Outcome::none()
            }
            (Updating::Blocked { why, .. }, UpdateEvent::Install) => Outcome::refuse(why.clone()),
            (Updating::Downloaded { version, offer } | Updating::InstallFailed { version, offer, .. }, UpdateEvent::Install) => {
                let (version, offer, token) = (version.clone(), *offer, self.mint.next());
                self.state = Updating::Installing { token, version, offer };
                Outcome::one(UpdateEffect::Install { token })
            }
            (Updating::Installing { .. }, UpdateEvent::Install) => Outcome::Ignored(Ignored::Unchanged),
            (_, UpdateEvent::Install) => Outcome::refuse(NOTHING_TO_INSTALL),
            (Updating::Installing { version, offer, .. }, UpdateEvent::NotInstalled { why, .. }) => {
                self.state = Updating::InstallFailed { version: version.clone(), offer: *offer, why };
                Outcome::none()
            }
            _ => Outcome::Ignored(Ignored::NotNow),
        }
    }

    fn kind(&self) -> &'static str {
        match self.state {
            Updating::Disabled { .. } => "disabled",
            Updating::Idle { .. } => "idle",
            Updating::Checking { .. } => "checking",
            Updating::UpToDate { .. } => "up-to-date",
            Updating::CheckFailed { .. } => "check-failed",
            Updating::Available { .. } => "available",
            Updating::Downloading { .. } => "downloading",
            Updating::DownloadFailed { .. } => "download-failed",
            Updating::Downloaded { .. } => "downloaded",
            Updating::Blocked { .. } => "blocked",
            Updating::Installing { .. } => "installing",
            Updating::InstallFailed { .. } => "install-failed",
        }
    }

    fn awaiting(&self) -> Vec<Token> {
        match &self.state {
            Updating::Checking { token } | Updating::Downloading { token, .. } | Updating::Installing { token, .. } => vec![*token],
            _ => Vec::new(),
        }
    }
}
