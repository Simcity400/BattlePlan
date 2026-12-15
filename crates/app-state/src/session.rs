use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use playback_clock::Extent;
use serde::{Deserialize, Serialize};

use crate::document::{Document, Stored};
use crate::machine::{table, Event, Ignored, Kind, Machine, Mint, Outcome, Refusal, Token, Transition};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct RecordingId(pub String);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Role(pub u16);

pub type Joins = BTreeMap<String, String>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Evidence {
    Confirmed,
    Unconfirmed,
    Unrecorded,
    Chosen,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinChoice {
    pub segment: String,
    #[serde(with = "crate::machine::ExtentDef")]
    pub extent: Extent,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Join {
    pub segment: String,
    pub at: i32,
    pub evidence: Evidence,
    pub parent: String,
    pub choices: Vec<JoinChoice>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Branch {
    pub id: u64,
    #[serde(default)]
    pub player_slot: Option<u32>,
    #[serde(with = "crate::machine::ExtentDef")]
    pub extent: Extent,
    #[serde(with = "crate::machine::extents")]
    pub gaps: Vec<Extent>,
    pub fork: Option<i32>,
    pub joins: Vec<Join>,
    pub main: bool,
}

pub fn default_branch(branches: &[Branch]) -> Option<&Branch> {
    branches.iter().find(|branch| branch.main).or_else(|| branches.iter().min_by_key(|branch| branch.id))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Notice {
    Partial { detail: String },
    Damaged { parts: u32, detail: String },
    UnrecognisedBuild { version: String },
    Mods { detail: String },
    ArtMissing { detail: String },
    MapOnly { omits: String },
    EventLoss { after: i32, hour: i32 },
    Analytics { detail: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recording {
    pub id: RecordingId,
    #[serde(default)]
    pub origin: Box<str>,
    #[serde(default)]
    pub revision: String,
    pub path: PathBuf,
    pub name: String,
    pub branches: Vec<Branch>,
    pub notices: Vec<Notice>,
    #[serde(default)]
    pub map_levels: Box<crate::speeds::MapLevels>,
}

impl Recording {
    pub fn branch(&self, id: u64) -> Option<&Branch> {
        self.branches.iter().find(|branch| branch.id == id)
    }

    pub fn join(&self, segment: &str) -> Option<&Join> {
        self.branches.iter().flat_map(|branch| &branch.joins).find(|join| join.segment == segment)
    }

    pub fn join_key(&self, segment: &str) -> String {
        format!("{}:{segment}", self.origin)
    }

    pub fn default_branch(&self) -> Option<&Branch> {
        default_branch(&self.branches)
    }

    pub fn check(&self) -> Result<(), String> {
        match self.branches.iter().find(|branch| branch.extent.first > branch.extent.last) {
            Some(branch) => Err(inverted(branch)),
            None => Ok(()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Selection {
    pub recording: RecordingId,
    pub revision: String,
    pub branch: u64,
    pub joins: Joins,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Campaign {
    Empty,
    Opening { path: PathBuf, joins: Joins, token: Token, branch: Option<u64> },
    Open { recording: Recording, branch: u64, joins: Joins, moving: Option<Moving>, lost: bool, following: Option<Following> },
    Failed { path: PathBuf, joins: Joins, why: String, gone: bool },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moving {
    pub token: Token,
    pub to: Vec<PathBuf>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Following {
    pub token: Token,
    pub hour: Option<i32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slot {
    state: Campaign,
    mint: Mint,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CampaignEvent {
    Open(PathBuf),
    Retry,
    Close,
    ChooseBranch(u64),
    #[serde(skip)]
    ChooseJoin { segment: String, parent: Option<String> },
    #[serde(skip)]
    Rejoin(Joins),
    Moved(Vec<PathBuf>),
    Opened { token: Token, recording: Recording },
    NotOpened {
        token: Token,
        why: String,
        #[serde(default)]
        gone: bool,
    },
    Repointed { token: Token, to: PathBuf },
    NotRepointed { token: Token, why: String },
    #[serde(skip)]
    Superseded { revision: String, hour: Option<i32> },
    #[serde(skip)]
    AnalyticsUpdated { from_revision: String, recording: Recording },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CampaignEffect {
    Open { token: Token, path: PathBuf, joins: Joins, revision: Option<String> },
    Release { recording: RecordingId },
    Check { token: Token, revision: String, paths: Vec<PathBuf> },
    Repoint { recording: RecordingId, path: PathBuf },
    Follow { token: Token, path: PathBuf, joins: Joins },
}

impl Kind for CampaignEvent {
    fn kind(&self) -> &'static str {
        match self {
            CampaignEvent::Open(_) => "open",
            CampaignEvent::Retry => "retry",
            CampaignEvent::Close => "close",
            CampaignEvent::ChooseBranch(_) => "choose-branch",
            CampaignEvent::ChooseJoin { .. } => "choose-join",
            CampaignEvent::Rejoin(_) => "rejoin",
            CampaignEvent::Moved(_) => "moved",
            CampaignEvent::Opened { .. } => "opened",
            CampaignEvent::NotOpened { .. } => "not-opened",
            CampaignEvent::Repointed { .. } => "repointed",
            CampaignEvent::NotRepointed { .. } => "not-repointed",
            CampaignEvent::Superseded { .. } => "superseded",
            CampaignEvent::AnalyticsUpdated { .. } => "analytics-updated",
        }
    }
}

impl Event for CampaignEvent {
    fn reply(&self) -> Option<Token> {
        match self {
            CampaignEvent::Opened { token, .. } | CampaignEvent::NotOpened { token, .. } | CampaignEvent::Repointed { token, .. } | CampaignEvent::NotRepointed { token, .. } => Some(*token),
            _ => None,
        }
    }
}

impl Kind for CampaignEffect {
    fn kind(&self) -> &'static str {
        match self {
            CampaignEffect::Open { .. } => "open",
            CampaignEffect::Release { .. } => "release",
            CampaignEffect::Check { .. } => "check",
            CampaignEffect::Repoint { .. } => "repoint",
            CampaignEffect::Follow { .. } => "follow",
        }
    }
}

pub fn inverted(branch: &Branch) -> String {
    format!("This recording can’t be shown: its history {} runs from hour {} to hour {}, which ends before it starts.", branch.id, branch.extent.first, branch.extent.last)
}

pub const NO_HOURS: &str = "This recording holds no recorded hours yet.";
pub const NO_HISTORY: &str = "That history isn’t in this recording. Choose one the recording lists.";
pub const NOT_IN_NEWEST: &str = "The recorder rewrote this recording, and its newest revision no longer holds the history and hour that were shown.";
pub const NO_JOIN: &str ="That play can’t go on from there. Choose one of the plays the recording lists.";

impl Default for Slot {
    fn default() -> Self {
        Slot { state: Campaign::Empty, mint: Mint::default() }
    }
}

impl Slot {
    pub fn state(&self) -> &Campaign {
        &self.state
    }

    pub fn path(&self) -> Option<&PathBuf> {
        match &self.state {
            Campaign::Empty => None,
            Campaign::Opening { path, .. } | Campaign::Failed { path, .. } => Some(path),
            Campaign::Open { recording, .. } => Some(&recording.path),
        }
    }

    pub fn joins(&self) -> Option<&Joins> {
        match &self.state {
            Campaign::Empty => None,
            Campaign::Opening { joins, .. } | Campaign::Failed { joins, .. } | Campaign::Open { joins, .. } => Some(joins),
        }
    }

    pub fn shown(&self) -> Option<(&Recording, &Branch)> {
        match &self.state {
            Campaign::Open { recording, branch, .. } => recording.branch(*branch).map(|b| (recording, b)),
            _ => None,
        }
    }

    pub fn holds(&self, path: &PathBuf) -> bool {
        !matches!(self.state, Campaign::Open { lost: true, .. }) && self.path() == Some(path)
    }

    pub fn followed(&self) -> Option<(&Recording, &Joins)> {
        match &self.state {
            Campaign::Open { recording, joins, lost: false, .. } => Some((recording, joins)),
            _ => None,
        }
    }

    pub fn selection(&self) -> Option<Selection> {
        match &self.state {
            Campaign::Open { recording, branch, joins, .. } => Some(Selection { recording: recording.id.clone(), revision: recording.revision.clone(), branch: *branch, joins: joins.clone() }),
            _ => None,
        }
    }

    fn open(&mut self, path: PathBuf, joins: Joins, branch: Option<u64>, revision: Option<String>, mut effects: Vec<CampaignEffect>) -> Outcome<CampaignEffect> {
        let token = self.mint.next();
        effects.push(CampaignEffect::Open { token, path: path.clone(), joins: joins.clone(), revision });
        self.state = Campaign::Opening { path, joins, token, branch };
        Outcome::Applied(effects)
    }

    fn reopen(&mut self, joins: Joins) -> Outcome<CampaignEffect> {
        let Campaign::Open { recording, branch, joins: held, .. } = &self.state else { return Outcome::Ignored(Ignored::NotNow) };
        if *held == joins {
            return Outcome::Ignored(Ignored::Unchanged);
        }
        let (path, branch, revision, release) = (recording.path.clone(), *branch, recording.revision.clone(), CampaignEffect::Release { recording: recording.id.clone() });
        self.open(path, joins, Some(branch), Some(revision), vec![release])
    }
}

impl Machine for Slot {
    type Event = CampaignEvent;
    type Effect = CampaignEffect;

    const TABLE: &'static [Transition] = table! {
        "empty", "open" => "opening" ["open"];
        "opening", "open" => "opening" ["open"];
        "open", "open" => "opening" ["release", "open"];
        "failed", "open" => "opening" ["open"];
        "failed", "retry" => "opening" ["open"];
        "opening", "close" => "empty";
        "open", "close" => "empty" ["release"];
        "failed", "close" => "empty";
        "opening", "opened" => "open";
        "opening", "opened" => "failed";
        "opening", "not-opened" => "failed";
        "open", "choose-branch" => "open";
        "open", "choose-join" => "opening" ["release", "open"];
        "open", "rejoin" => "opening" ["release", "open"];
        "open", "moved" => "moving" ["check"];
        "moving", "moved" => "moving" ["check"];
        "moving", "repointed" => "open" ["repoint"];
        "moving", "repointed" => "open";
        "moving", "not-repointed" => "open";
        "moving", "open" => "opening" ["release", "open"];
        "moving", "close" => "empty" ["release"];
        "moving", "choose-branch" => "moving";
        "moving", "choose-join" => "opening" ["release", "open"];
        "moving", "rejoin" => "opening" ["release", "open"];
        "open", "superseded" => "following" ["follow"];
        "following", "opened" => "open";
        "following", "opened" => "failed" ["release"];
        "following", "not-opened" => "failed" ["release"];
        "following", "open" => "opening" ["release", "open"];
        "following", "close" => "empty" ["release"];
        "following", "choose-branch" => "following";
        "following", "choose-join" => "opening" ["release", "open"];
        "following", "rejoin" => "opening" ["release", "open"];
        "open", "analytics-updated" => "open";
        "moving", "analytics-updated" => "open";
    };
    const RESTING: &'static [&'static str] = &["empty", "open", "failed"];

    fn step(&mut self, event: CampaignEvent) -> Outcome<CampaignEffect> {
        if let Some(token) = event.reply() {
            if !self.awaiting().contains(&token) {
                return Outcome::Ignored(Ignored::Stale);
            }
        }
        match (&self.state, event) {
            (_, CampaignEvent::Open(path)) if self.path() == Some(&path) && !matches!(self.state, Campaign::Failed { .. }) => Outcome::Ignored(Ignored::Unchanged),
            (Campaign::Open { recording, .. }, CampaignEvent::Open(path)) => {
                let release = CampaignEffect::Release { recording: recording.id.clone() };
                self.open(path, Joins::new(), None, None, vec![release])
            }
            (_, CampaignEvent::Open(path)) => self.open(path, Joins::new(), None, None, Vec::new()),
            (Campaign::Failed { path, .. }, CampaignEvent::Retry) => {
                let path = path.clone();
                self.open(path, Joins::new(), None, None, Vec::new())
            }
            (Campaign::Empty, CampaignEvent::Close) => Outcome::Ignored(Ignored::NotNow),
            (Campaign::Open { recording, .. }, CampaignEvent::Close) => {
                let release = CampaignEffect::Release { recording: recording.id.clone() };
                self.state = Campaign::Empty;
                Outcome::one(release)
            }
            (_, CampaignEvent::Close) => {
                self.state = Campaign::Empty;
                Outcome::none()
            }
            (Campaign::Opening { path, joins, branch: back, .. }, CampaignEvent::Opened { recording, .. }) => {
                let branch = back.filter(|id| recording.branch(*id).is_some()).or_else(|| recording.default_branch().map(|branch| branch.id));
                let joins = joins.clone();
                self.state = match (recording.check(), branch) {
                    (Err(why), _) => Campaign::Failed { path: path.clone(), joins, why, gone: false },
                    (Ok(()), Some(branch)) => Campaign::Open { recording, branch, joins, moving: None, lost: false, following: None },
                    (Ok(()), None) => Campaign::Failed { path: path.clone(), joins, why: NO_HOURS.into(), gone: false },
                };
                Outcome::none()
            }
            (Campaign::Opening { path, joins, .. }, CampaignEvent::NotOpened { why, gone, .. }) => {
                self.state = Campaign::Failed { path: path.clone(), joins: joins.clone(), why, gone };
                Outcome::none()
            }
            (Campaign::Open { recording: held, branch, joins, following: Some(Following { hour, .. }), .. }, CampaignEvent::Opened { recording, .. }) => {
                let (branch, hour, joins, path, release) = (*branch, *hour, joins.clone(), held.path.clone(), CampaignEffect::Release { recording: held.id.clone() });
                let holds = recording.id == held.id && recording.origin == held.origin
                    && recording.branch(branch).is_some_and(|shown| hour.is_none_or(|hour| (shown.extent.first..=shown.extent.last).contains(&hour)));
                match recording.check() {
                    Ok(()) if holds => {
                        self.state = Campaign::Open { recording, branch, joins, moving: None, lost: false, following: None };
                        Outcome::none()
                    }
                    Ok(()) => {
                        self.state = Campaign::Failed { path, joins, why: NOT_IN_NEWEST.into(), gone: false };
                        Outcome::one(release)
                    }
                    Err(why) => {
                        self.state = Campaign::Failed { path, joins, why, gone: false };
                        Outcome::one(release)
                    }
                }
            }
            (Campaign::Open { recording, joins, following: Some(_), .. }, CampaignEvent::NotOpened { why, gone, .. }) => {
                let release = CampaignEffect::Release { recording: recording.id.clone() };
                self.state = Campaign::Failed { path: recording.path.clone(), joins: joins.clone(), why, gone };
                Outcome::one(release)
            }
            (Campaign::Open { recording, moving: None, lost: false, following: None, .. }, CampaignEvent::Superseded { revision, hour }) => {
                if recording.revision != revision {
                    return Outcome::Ignored(Ignored::Stale);
                }
                let (token, path) = (self.mint.next(), recording.path.clone());
                let Campaign::Open { joins, following, .. } = &mut self.state else { return Outcome::Ignored(Ignored::NotNow) };
                *following = Some(Following { token, hour });
                Outcome::one(CampaignEffect::Follow { token, path, joins: joins.clone() })
            }
            (Campaign::Open { following: Some(_), .. }, CampaignEvent::Superseded { .. }) => Outcome::Ignored(Ignored::Unchanged),
            (Campaign::Open { recording, branch, .. }, CampaignEvent::ChooseBranch(chosen)) => {
                if *branch == chosen {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                if recording.branch(chosen).is_none() {
                    return Outcome::refuse(NO_HISTORY);
                }
                if let Campaign::Open { branch, .. } = &mut self.state {
                    *branch = chosen;
                }
                Outcome::none()
            }
            (Campaign::Open { recording, joins, .. }, CampaignEvent::ChooseJoin { segment, parent }) => {
                let Some(join) = recording.join(&segment) else { return Outcome::refuse(NO_JOIN) };
                let mut next = joins.clone();
                match parent {
                    Some(parent) if join.choices.iter().any(|choice| choice.segment == parent) => next.insert(segment, parent),
                    Some(_) => return Outcome::refuse(NO_JOIN),
                    None => next.remove(&segment),
                };
                self.reopen(next)
            }
            (Campaign::Open { .. }, CampaignEvent::Rejoin(joins)) => self.reopen(joins),
            (Campaign::Open { recording, moving, following: None, .. }, CampaignEvent::Moved(paths)) => {
                if paths.is_empty() || moving.as_ref().is_some_and(|moving| moving.to == paths) {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                let (token, revision) = (self.mint.next(), recording.revision.clone());
                if let Campaign::Open { moving, .. } = &mut self.state {
                    *moving = Some(Moving { token, to: paths.clone() });
                }
                Outcome::one(CampaignEffect::Check { token, revision, paths })
            }
            (Campaign::Open { moving: Some(Moving { to: candidates, .. }), .. }, CampaignEvent::Repointed { to, .. }) => {
                if !candidates.contains(&to) {
                    return Outcome::Ignored(Ignored::Stale);
                }
                let Campaign::Open { recording, moving, lost, .. } = &mut self.state else { return Outcome::Ignored(Ignored::NotNow) };
                (*moving, *lost) = (None, false);
                if recording.path == to {
                    return Outcome::none();
                }
                recording.path = to.clone();
                Outcome::one(CampaignEffect::Repoint { recording: recording.id.clone(), path: to })
            }
            (Campaign::Open { moving: Some(_), .. }, CampaignEvent::NotRepointed { .. }) => {
                if let Campaign::Open { moving, lost, .. } = &mut self.state {
                    (*moving, *lost) = (None, true);
                }
                Outcome::none()
            }
            (Campaign::Open { recording: held, branch, joins, following: None, .. }, CampaignEvent::AnalyticsUpdated { from_revision, recording }) => {
                if held.revision != from_revision || held.id != recording.id || held.origin != recording.origin || recording.check().is_err() || recording.branch(*branch).is_none() {
                    return Outcome::Ignored(Ignored::Stale);
                }
                let (branch, joins) = (*branch, joins.clone());
                self.state = Campaign::Open { recording, branch, joins, moving: None, lost: false, following: None };
                Outcome::none()
            }
            _ => Outcome::Ignored(Ignored::NotNow),
        }
    }

    fn kind(&self) -> &'static str {
        match self.state {
            Campaign::Empty => "empty",
            Campaign::Opening { .. } => "opening",
            Campaign::Open { following: Some(_), .. } => "following",
            Campaign::Open { moving: None, .. } => "open",
            Campaign::Open { moving: Some(_), .. } => "moving",
            Campaign::Failed { .. } => "failed",
        }
    }

    fn awaiting(&self) -> Vec<Token> {
        match &self.state {
            Campaign::Opening { token, .. } | Campaign::Open { moving: Some(Moving { token, .. }), .. } | Campaign::Open { following: Some(Following { token, .. }), .. } => vec![*token],
            _ => Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Campaigns {
    slots: Vec<Slot>,
    shown: Option<Role>,
}

pub const STILL_OPENING: &str = "That recording is still opening. Choose it again once it has loaded.";
pub const NOT_OPENED: &str = "That recording couldn’t be opened. The notice above the dashboard or the sidebar shows why.";
pub const NO_CAMPAIGN: &str = "No campaign is loaded in that slot. Load one from the library first.";

impl Campaigns {
    pub fn slot(&self, role: Role) -> Option<&Slot> {
        self.slots.get(usize::from(role.0))
    }

    pub fn roles(&self) -> impl Iterator<Item = (Role, &Slot)> {
        self.slots.iter().enumerate().filter(|(_, slot)| slot.state != Campaign::Empty).map(|(at, slot)| (Role(at as u16), slot))
    }

    pub fn shown_role(&self) -> Option<Role> {
        self.shown
    }

    pub fn shown(&self) -> Option<(&Recording, &Branch)> {
        self.shown.and_then(|role| self.slot(role)).and_then(Slot::shown)
    }

    pub fn holding(&self, path: &PathBuf) -> Option<Role> {
        self.roles().find(|(_, slot)| slot.holds(path)).map(|(role, _)| role)
    }


    pub fn load(&mut self, path: PathBuf) -> (Role, Outcome<CampaignEffect>) {
        if let Some(role) = self.holding(&path) {
            if matches!(self.slot(role).map(Slot::state), Some(Campaign::Failed { .. })) {
                self.shown = Some(role);
                return (role, self.step(role, CampaignEvent::Retry));
            }
            if self.shown == Some(role) {
                return (role, Outcome::Ignored(Ignored::Unchanged));
            }
            self.shown = Some(role);
            return (role, Outcome::none());
        }
        let at = self.slots.iter().position(|slot| slot.state == Campaign::Empty).unwrap_or_else(|| {
            self.slots.push(Slot::default());
            self.slots.len() - 1
        });
        let role = Role(at as u16);
        let outcome = self.slots[at].step(CampaignEvent::Open(path));
        self.shown = self.shown.filter(|shown| self.slot(*shown).is_some_and(|slot| slot.state != Campaign::Empty)).or(Some(role));
        (role, outcome)
    }

    pub fn show(&mut self, role: Role) -> Outcome<CampaignEffect> {
        match self.slot(role).map(Slot::state) {
            None | Some(Campaign::Empty) => Outcome::refuse(NO_CAMPAIGN),
            Some(_) if self.shown == Some(role) => Outcome::Ignored(Ignored::Unchanged),
            Some(_) => {
                self.shown = Some(role);
                Outcome::none()
            }
        }
    }

    pub fn step(&mut self, role: Role, event: CampaignEvent) -> Outcome<CampaignEffect> {
        let Some(slot) = self.slots.get_mut(usize::from(role.0)) else { return Outcome::Ignored(if event.reply().is_some() { Ignored::Stale } else { Ignored::NotNow }) };
        let outcome = slot.step(event);
        if self.shown == Some(role) && slot.state == Campaign::Empty {
            let next = self.roles().map(|(role, _)| role).next();
            self.shown = next;
        }
        outcome
    }

    pub fn assignable(&self, role: Role) -> Result<(), Refusal> {
        match self.slot(role).map(Slot::state) {
            Some(Campaign::Open { .. }) => Ok(()),
            Some(Campaign::Opening { .. }) => Err(Refusal::new(STILL_OPENING)),
            Some(Campaign::Failed { .. }) => Err(Refusal::new(NOT_OPENED)),
            None | Some(Campaign::Empty) => Err(Refusal::new(NO_CAMPAIGN)),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rgb(pub u8, pub u8, pub u8);

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Faction {
    pub colour: Option<Rgb>,
    pub name: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notes {
    pub name: Option<String>,
    pub flag: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub pins: BTreeSet<PathBuf>,
    pub factions: BTreeMap<String, Faction>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub country_colours: Arc<BTreeMap<String, [u8; 3]>>,
    pub joins: Joins,
    pub aircraft: Option<String>,
    #[serde(default)]
    pub branch: Option<u64>,
    #[serde(default)]
    pub place: Option<Place>,
}

impl Notes {
    pub fn joins_for(&self, recording: &Recording) -> (Joins, bool) {
        let mut joins = Joins::new();
        let mut skipped = false;
        for (key, parent) in &self.joins {
            let Some((origin, segment)) = key.split_once(':') else {
                skipped = true;
                continue;
            };
            if origin != recording.origin.as_ref() {
                continue;
            }
            if recording.join(segment).is_some_and(|join| join.choices.iter().any(|choice| choice.segment == *parent)) {
                joins.insert(segment.to_owned(), parent.clone());
            } else {
                skipped = true;
            }
        }
        (joins, skipped)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pick {
    pub tag: String,
    pub slot: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub hour: i32,
    pub header: Option<Pick>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Last {
    pub path: PathBuf,
    pub recording: RecordingId,
    pub location: crate::app::Location,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetEntry {
    pub faction: String,
    pub colour: Rgb,
    pub name: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColourSet {
    pub id: String,
    pub name: String,
    pub entries: Vec<SetEntry>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CampaignNotes {
    pub campaigns: BTreeMap<RecordingId, Notes>,
    pub shared: BTreeMap<String, Rgb>,
    pub sets: Vec<ColourSet>,
    #[serde(default)]
    pub last: Option<Last>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NoteEdit {
    Rename(RecordingId, String),
    Flag(RecordingId, Option<String>),
    Pin(RecordingId, PathBuf, bool),
    Faction(RecordingId, String, Faction),
    CountryColour(RecordingId, String, Option<[u8; 3]>),
    Join(RecordingId, String, Option<String>),
    Aircraft(RecordingId, Option<String>),
    #[serde(skip)]
    Branch(RecordingId, Option<u64>),
    #[serde(skip)]
    Place(RecordingId, Option<Place>),
    #[serde(skip)]
    Last(Option<Last>),
    Shared(String, Option<Rgb>),
    ColourSet(ColourSet),
    DropColourSet(String),
}

pub const NAME_A_SET: &str = "Enter a name for the colour set.";

impl Document for CampaignNotes {
    const NAME: &'static str = "campaign notes";
    const VERSION: u32 = 1;

    fn read(bytes: &[u8]) -> serde_json::Result<Stored<Self>> {
        serde_json::from_slice(bytes)
    }

    fn write(stored: &Stored<Self>, out: &mut dyn std::io::Write) -> serde_json::Result<()> {
        serde_json::to_writer_pretty(out, stored)
    }

    fn json(&self) -> serde_json::Result<serde_json::Value> {
        serde_json::to_value(self)
    }

    fn check(&self) -> Result<(), Refusal> {
        let mut ids = std::collections::BTreeSet::new();
        for set in &self.sets {
            if set.name.trim().is_empty() {
                return Err(Refusal::new(NAME_A_SET));
            }
            if !ids.insert(&set.id) {
                return Err(Refusal(format!("Two colour sets share the id {}.", set.id)));
            }
        }
        Ok(())
    }
}

impl CampaignNotes {
    pub fn name<'a>(&'a self, recording: &'a Recording) -> &'a str {
        self.campaigns.get(&recording.id).and_then(|notes| notes.name.as_deref()).unwrap_or(&recording.name)
    }

    pub fn of(&self, recording: &RecordingId) -> Option<&Notes> {
        self.campaigns.get(recording)
    }

    pub fn pinned(&self, recording: &RecordingId, path: &Path) -> bool {
        self.of(recording).is_some_and(|notes| notes.pins.contains(path))
    }

    pub fn colour(&self, recording: &RecordingId, identity: &str) -> Option<Rgb> {
        self.of(recording).and_then(|notes| notes.factions.get(identity)).and_then(|faction| faction.colour).or_else(|| self.shared.get(identity).copied())
    }

    pub fn country_colours(&self, recording: &RecordingId) -> Option<&Arc<BTreeMap<String, [u8; 3]>>> {
        self.of(recording).map(|notes| &notes.country_colours).filter(|colours| !colours.is_empty())
    }

    fn campaign(&mut self, id: RecordingId, change: impl FnOnce(&mut Notes)) {
        let notes = self.campaigns.entry(id.clone()).or_default();
        change(notes);
        if *notes == Notes::default() {
            self.campaigns.remove(&id);
        }
    }

    pub fn edited(&self, edit: NoteEdit) -> CampaignNotes {
        let mut next = self.clone();
        match edit {
            NoteEdit::Rename(id, name) => next.campaign(id, |notes| notes.name = Some(name.trim().to_owned()).filter(|name| !name.is_empty())),
            NoteEdit::Flag(id, flag) => next.campaign(id, |notes| notes.flag = flag.filter(|tag| !tag.trim().is_empty())),
            NoteEdit::Pin(id, path, pinned) => next.campaign(id, |notes| {
                if pinned {
                    notes.pins.insert(path);
                } else {
                    notes.pins.remove(&path);
                }
            }),
            NoteEdit::CountryColour(id, holder, colour) => next.campaign(id, |notes| {
                let colours = Arc::make_mut(&mut notes.country_colours);
                if let Some(rgb) = colour {
                    colours.insert(holder, rgb);
                } else {
                    colours.remove(&holder);
                }
            }),
            NoteEdit::Faction(id, identity, faction) => next.campaign(id, |notes| {
                if faction == Faction::default() {
                    notes.factions.remove(&identity);
                } else {
                    notes.factions.insert(identity, faction);
                }
            }),
            NoteEdit::Join(id, segment, parent) => next.campaign(id, |notes| match parent {
                Some(parent) => {
                    notes.joins.insert(segment, parent);
                }
                None => {
                    notes.joins.remove(&segment);
                }
            }),
            NoteEdit::Aircraft(id, aircraft) => next.campaign(id, |notes| notes.aircraft = aircraft),
            NoteEdit::Branch(id, branch) => next.campaign(id, |notes| notes.branch = branch),
            NoteEdit::Place(id, place) => next.campaign(id, |notes| notes.place = place),
            NoteEdit::Last(last) => next.last = last,
            NoteEdit::Shared(identity, Some(colour)) => {
                next.shared.insert(identity, colour);
            }
            NoteEdit::Shared(identity, None) => {
                next.shared.remove(&identity);
            }
            NoteEdit::ColourSet(set) => match next.sets.iter_mut().find(|held| held.id == set.id) {
                Some(held) => *held = set,
                None => next.sets.push(set),
            },
            NoteEdit::DropColourSet(id) => next.sets.retain(|set| set.id != id),
        }
        next
    }
}
