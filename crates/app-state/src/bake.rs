use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::machine::{table, Event, Ignored, Kind, Machine, Mint, Outcome, Token, Transition};
use crate::session::{Joins, RecordingId};

pub const STOP_SECONDS: f64 = 5.0;
pub const BUSY_TRIES: u32 = 6;
pub const BUSY_FIRST_WAIT: f64 = 1.0;
pub const STILL_HELD: &str = "its timeline was still held";
pub const ABOUT: &str = "background bake";

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Chain {
    pub revision: String,
    pub branch: u64,
    pub joins: Joins,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Holding {
    pub revision: String,
    pub joins: Joins,
}

impl Chain {
    fn holding(&self) -> Holding {
        Holding { revision: self.revision.clone(), joins: self.joins.clone() }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wants {
    pub first: Vec<String>,
    pub also: BTreeSet<String>,
}

impl Wants {
    pub fn covers(&self, wanted: &Wants) -> bool {
        wanted.also.is_subset(&self.also)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Order {
    pub chain: Chain,
    pub recording: RecordingId,
    pub path: PathBuf,
    pub from: Option<i32>,
    pub wants: Wants,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Exit {
    pub code: Option<i32>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Part {
    pub dataset: String,
    pub params: Vec<(String, String)>,
    pub first: i32,
    pub last: i32,
}

impl Part {
    pub fn label(&self) -> String {
        let mut label = self.dataset.clone();
        for (at, (name, value)) in self.params.iter().enumerate() {
            label.push(if at == 0 { '?' } else { '&' });
            label.push_str(&format!("{name}={value}"));
        }
        label
    }

    pub fn rebuilding(&self) -> String {
        format!("rebuild {} {}..{}", self.label(), self.first, self.last)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Child {
    Starting { token: Token, exited: Option<Exit> },
    Running { token: Token, pid: u32 },
    Ended { pid: u32, exit: Exit },
    Refused { why: String },
    Abandoned { token: Token, exited: bool, waited: f64 },
    Unanswered { token: Token, exited: bool },
    Stopping { token: Token, pid: u32, waited: f64 },
    Stuck { token: Token, pid: u32 },
    Gone,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ChildEvent {
    Started { token: Token, pid: u32 },
    NotStarted { token: Token, why: String },
    Exited { token: Token, exit: Exit },
    Unwanted,
    Tick(f64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChildEffect {
    Stop { token: Token },
}

impl Kind for ChildEvent {
    fn kind(&self) -> &'static str {
        match self {
            ChildEvent::Started { .. } => "started",
            ChildEvent::NotStarted { .. } => "not-started",
            ChildEvent::Exited { .. } => "exited",
            ChildEvent::Unwanted => "unwanted",
            ChildEvent::Tick(_) => "tick",
        }
    }
}

impl Event for ChildEvent {
    fn reply(&self) -> Option<Token> {
        match self {
            ChildEvent::Started { token, .. } | ChildEvent::NotStarted { token, .. } | ChildEvent::Exited { token, .. } => Some(*token),
            ChildEvent::Unwanted | ChildEvent::Tick(_) => None,
        }
    }
}

impl Kind for ChildEffect {
    fn kind(&self) -> &'static str {
        "stop"
    }
}

impl Child {
    pub fn start(token: Token) -> Child {
        Child::Starting { token, exited: None }
    }

    pub fn token(&self) -> Option<Token> {
        match self {
            Child::Starting { token, .. } | Child::Running { token, .. } | Child::Abandoned { token, .. } | Child::Unanswered { token, .. } | Child::Stopping { token, .. } | Child::Stuck { token, .. } => Some(*token),
            Child::Ended { .. } | Child::Refused { .. } | Child::Gone => None,
        }
    }

    pub fn pid(&self) -> Option<u32> {
        match self {
            Child::Running { pid, .. } | Child::Ended { pid, .. } | Child::Stopping { pid, .. } | Child::Stuck { pid, .. } => Some(*pid),
            _ => None,
        }
    }

    pub fn live(&self) -> bool {
        matches!(self, Child::Starting { .. } | Child::Running { .. } | Child::Ended { .. } | Child::Refused { .. })
    }

    pub fn in_flight(&self) -> bool {
        matches!(self, Child::Starting { .. } | Child::Running { .. } | Child::Abandoned { .. } | Child::Stopping { .. })
    }

    pub fn holds_files(&self) -> bool {
        matches!(self, Child::Starting { .. } | Child::Running { .. } | Child::Abandoned { .. } | Child::Unanswered { .. } | Child::Stopping { .. } | Child::Stuck { .. })
    }
}

impl Machine for Child {
    type Event = ChildEvent;
    type Effect = ChildEffect;

    const TABLE: &'static [Transition] = table! {
        "starting", "started" => "running";
        "starting", "not-started" => "refused";
        "starting", "exited" => "exited-early";
        "starting", "unwanted" => "abandoned";
        "exited-early", "started" => "ended";
        "exited-early", "not-started" => "refused";
        "exited-early", "unwanted" => "abandoned";
        "running", "exited" => "ended";
        "running", "unwanted" => "stopping" ["stop"];
        "ended", "unwanted" => "gone";
        "refused", "unwanted" => "gone";
        "abandoned", "started" => "stopping" ["stop"];
        "abandoned", "started" => "gone";
        "abandoned", "not-started" => "gone";
        "abandoned", "exited" => "abandoned";
        "abandoned", "tick" => "abandoned";
        "abandoned", "tick" => "unanswered";
        "unanswered", "started" => "stopping" ["stop"];
        "unanswered", "started" => "gone";
        "unanswered", "not-started" => "gone";
        "unanswered", "exited" => "unanswered";
        "stopping", "exited" => "gone";
        "stopping", "tick" => "stopping";
        "stopping", "tick" => "stuck";
        "stuck", "exited" => "gone";
    };
    const RESTING: &'static [&'static str] = &["starting", "exited-early", "running", "ended", "refused", "abandoned", "unanswered", "stopping", "stuck", "gone"];

    fn step(&mut self, event: ChildEvent) -> Outcome<ChildEffect> {
        if let Some(token) = event.reply() {
            if !self.awaiting().contains(&token) {
                return Outcome::Ignored(Ignored::Stale);
            }
        }
        let next = match (&*self, event) {
            (Child::Starting { exited: None, .. }, ChildEvent::Started { token, pid }) => Child::Running { token, pid },
            (Child::Starting { exited: Some(exit), .. }, ChildEvent::Started { pid, .. }) => Child::Ended { pid, exit: *exit },
            (Child::Starting { .. }, ChildEvent::NotStarted { why, .. }) => Child::Refused { why },
            (Child::Starting { token, exited: None }, ChildEvent::Exited { exit, .. }) => Child::Starting { token: *token, exited: Some(exit) },
            (Child::Starting { token, exited }, ChildEvent::Unwanted) => Child::Abandoned { token: *token, exited: exited.is_some(), waited: 0.0 },
            (Child::Running { pid, .. }, ChildEvent::Exited { exit, .. }) => Child::Ended { pid: *pid, exit },
            (Child::Running { token, pid }, ChildEvent::Unwanted) => {
                let (token, pid) = (*token, *pid);
                *self = Child::Stopping { token, pid, waited: 0.0 };
                return Outcome::one(ChildEffect::Stop { token });
            }
            (Child::Ended { .. } | Child::Refused { .. }, ChildEvent::Unwanted) => Child::Gone,
            (Child::Abandoned { exited: false, .. } | Child::Unanswered { exited: false, .. }, ChildEvent::Started { token, pid }) => {
                *self = Child::Stopping { token, pid, waited: 0.0 };
                return Outcome::one(ChildEffect::Stop { token });
            }
            (Child::Abandoned { exited: true, .. } | Child::Unanswered { exited: true, .. }, ChildEvent::Started { .. }) | (Child::Abandoned { .. } | Child::Unanswered { .. }, ChildEvent::NotStarted { .. }) => Child::Gone,
            (Child::Abandoned { token, exited: false, waited }, ChildEvent::Exited { .. }) => Child::Abandoned { token: *token, exited: true, waited: *waited },
            (Child::Unanswered { token, exited: false }, ChildEvent::Exited { .. }) => Child::Unanswered { token: *token, exited: true },
            (Child::Abandoned { token, exited, waited }, ChildEvent::Tick(seconds)) if seconds > 0.0 => {
                let waited = waited + seconds;
                if waited >= STOP_SECONDS { Child::Unanswered { token: *token, exited: *exited } } else { Child::Abandoned { token: *token, exited: *exited, waited } }
            }
            (Child::Stopping { .. } | Child::Stuck { .. }, ChildEvent::Exited { .. }) => Child::Gone,
            (Child::Stopping { token, pid, waited }, ChildEvent::Tick(seconds)) if seconds > 0.0 => {
                let waited = waited + seconds;
                if waited >= STOP_SECONDS { Child::Stuck { token: *token, pid: *pid } } else { Child::Stopping { token: *token, pid: *pid, waited } }
            }
            (_, ChildEvent::Unwanted | ChildEvent::Tick(_)) => return Outcome::Ignored(Ignored::Unchanged),
            _ => return Outcome::Ignored(Ignored::NotNow),
        };
        *self = next;
        Outcome::none()
    }

    fn kind(&self) -> &'static str {
        match self {
            Child::Starting { exited: None, .. } => "starting",
            Child::Starting { exited: Some(_), .. } => "exited-early",
            Child::Running { .. } => "running",
            Child::Ended { .. } => "ended",
            Child::Refused { .. } => "refused",
            Child::Abandoned { .. } => "abandoned",
            Child::Unanswered { .. } => "unanswered",
            Child::Stopping { .. } => "stopping",
            Child::Stuck { .. } => "stuck",
            Child::Gone => "gone",
        }
    }

    fn awaiting(&self) -> Vec<Token> {
        self.token().into_iter().collect()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Launch {
    pub order: Order,
    pub child: Child,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Rebaked {
    Done,
    Held(String),
    Failed(String),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Try {
    Waiting,
    Running { token: Token },
    Due { left: f64 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rebuild {
    pub chain: Chain,
    pub part: Part,
    pub tries: u32,
    pub spent: f64,
    pub now: Try,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bakes {
    launches: BTreeMap<Token, Launch>,
    rebuilds: Vec<Rebuild>,
    unclean: BTreeMap<(Chain, Part), Option<String>>,
    held: BTreeSet<Holding>,
    leaving: bool,
    mint: Mint,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum BakeEvent {
    #[serde(skip)]
    Held { held: BTreeSet<Holding>, leaving: bool },
    #[serde(skip)]
    Missing(Order),
    #[serde(skip)]
    Retry(Order),
    #[serde(skip)]
    Damaged { chain: Chain, part: Part },
    Started { token: Token, pid: u32 },
    NotStarted { token: Token, why: String },
    Exited { token: Token, exit: Exit },
    Rebaked { token: Token, outcome: Rebaked },
    #[serde(skip)]
    Tick(f64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BakeEffect {
    Spawn { token: Token, order: Order },
    Stop { token: Token },
    Rebake { token: Token, chain: Chain, part: Part },
    Tell { about: String, text: String },
}

impl Kind for BakeEvent {
    fn kind(&self) -> &'static str {
        match self {
            BakeEvent::Held { .. } => "held",
            BakeEvent::Missing(_) => "missing",
            BakeEvent::Retry(_) => "retry",
            BakeEvent::Damaged { .. } => "damaged",
            BakeEvent::Started { .. } => "started",
            BakeEvent::NotStarted { .. } => "not-started",
            BakeEvent::Exited { .. } => "exited",
            BakeEvent::Rebaked { .. } => "rebaked",
            BakeEvent::Tick(_) => "tick",
        }
    }
}

impl Event for BakeEvent {
    fn reply(&self) -> Option<Token> {
        match self {
            BakeEvent::Started { token, .. } | BakeEvent::NotStarted { token, .. } | BakeEvent::Exited { token, .. } | BakeEvent::Rebaked { token, .. } => Some(*token),
            _ => None,
        }
    }
}

impl Kind for BakeEffect {
    fn kind(&self) -> &'static str {
        match self {
            BakeEffect::Spawn { .. } => "spawn",
            BakeEffect::Stop { .. } => "stop",
            BakeEffect::Rebake { .. } => "rebake",
            BakeEffect::Tell { .. } => "tell",
        }
    }
}

pub fn stuck(pid: u32) -> String {
    format!("The background bake (process {pid}) didn’t stop within {STOP_SECONDS:.0} seconds of being asked; the system ends it when BattlePlan closes.")
}

pub fn unanswered() -> String {
    format!("A background bake that was no longer wanted didn’t answer within {STOP_SECONDS:.0} seconds of being started; if it starts later, BattlePlan stops it.")
}

pub const SIGNALLED: &str = "ended unexpectedly: the system stopped it before it could finish, so the widgets show only what it had prepared";

pub fn signalled_end(pid: u32) -> String {
    format!("The background bake (process {pid}) {SIGNALLED}.")
}

pub const UNASKED: &str = "Waiting for the background bake to start; it bakes this view’s data.";
pub const QUEUED: &str = "Waiting for the background bake that is running to end: it started before this view asked for its data, and the next bake adds it.";
pub const REBUILDING: &str = "Waiting for a damaged part of this campaign to be rebuilt; the background bake adds this view’s data after it.";

pub fn not_cleaned(text: &str) -> String {
    format!("Not baked while a damaged part of this campaign can’t be removed: {text}")
}

pub fn still_held(part: &Part, tries: u32, spent: f64, reason: &str) -> String {
    format!("Couldn’t rebuild a damaged part of {}: {STILL_HELD} after {tries} tries over {spent:.0} seconds ({reason}), so BattlePlan stopped asking.", part.label())
}

fn wait(tries: u32) -> f64 {
    BUSY_FIRST_WAIT * f64::from(1u32 << (tries - 1))
}

impl Bakes {
    pub fn launches(&self) -> impl Iterator<Item = (Token, &Launch)> {
        self.launches.iter().map(|(token, launch)| (*token, launch))
    }

    pub fn rebuilds(&self) -> &[Rebuild] {
        &self.rebuilds
    }

    pub fn of(&self, chain: &Chain) -> Option<&Launch> {
        self.launches.values().filter(|launch| launch.order.chain == *chain).max_by_key(|launch| launch.child.live())
    }

    pub fn running(&self) -> bool {
        self.launches.values().any(|launch| matches!(launch.child, Child::Starting { .. } | Child::Running { .. }))
    }

    pub fn in_flight(&self) -> bool {
        self.launches.values().any(|launch| launch.child.in_flight())
    }

    pub fn waiting(&self) -> usize {
        self.rebuilds.iter().filter(|rebuild| matches!(rebuild.now, Try::Due { .. })).count()
    }

    pub fn wake(&self) -> Option<f64> {
        let stops = self.launches.values().filter_map(|launch| match launch.child {
            Child::Stopping { waited, .. } | Child::Abandoned { waited, .. } => Some(STOP_SECONDS - waited),
            _ => None,
        });
        let retries = self.rebuilds.iter().filter_map(|rebuild| match rebuild.now {
            Try::Due { left } => Some(left),
            Try::Waiting | Try::Running { .. } => None,
        });
        stops.chain(retries).map(|left| left.max(0.0)).reduce(f64::min)
    }

    pub fn awaiting(&self) -> Vec<Token> {
        self.launches.values().flat_map(|launch| launch.child.awaiting()).collect()
    }

    pub fn rebuilding(&self) -> Vec<Token> {
        self.rebuilds
            .iter()
            .filter_map(|rebuild| match rebuild.now {
                Try::Running { token } => Some(token),
                Try::Waiting | Try::Due { .. } => None,
            })
            .collect()
    }

    pub fn free(&self, chain: &Chain) -> bool {
        !self.launches.values().any(|launch| launch.order.chain == *chain && launch.child.holds_files()) && !self.rebuilds.iter().any(|rebuild| rebuild.chain == *chain && matches!(rebuild.now, Try::Running { .. }))
    }

    pub fn clean(&self, chain: &Chain) -> bool {
        !self.unclean.keys().any(|(unclean, _)| unclean == chain)
    }

    pub fn waits(&self, chain: &Chain, planned: impl Fn(&Wants) -> bool) -> Option<String> {
        if !self.wants(chain) {
            return None;
        }
        let launch = self.of(chain);
        match launch.map(|launch| &launch.child) {
            Some(Child::Refused { why }) => return Some(why.clone()),
            _ if launch.is_some_and(|launch| planned(&launch.order.wants)) => return None,
            Some(child) if child.holds_files() => return Some(QUEUED.to_owned()),
            _ => {}
        }
        if let Some(text) = self.unclean.iter().find_map(|((unclean, _), why)| why.as_ref().filter(|_| unclean == chain)) {
            return Some(not_cleaned(text));
        }
        Some(if self.rebuilds.iter().any(|rebuild| rebuild.chain == *chain) { REBUILDING } else { UNASKED }.to_owned())
    }

    fn advance(&mut self) -> Vec<BakeEffect> {
        let mut effects = Vec::new();
        for at in 0..self.rebuilds.len() {
            if self.rebuilds[at].now != Try::Waiting || !self.wants(&self.rebuilds[at].chain) || !self.free(&self.rebuilds[at].chain) {
                continue;
            }
            let token = self.mint.next();
            let rebuild = &mut self.rebuilds[at];
            rebuild.now = Try::Running { token };
            self.unclean.insert((rebuild.chain.clone(), rebuild.part.clone()), None);
            effects.push(BakeEffect::Rebake { token, chain: rebuild.chain.clone(), part: rebuild.part.clone() });
        }
        effects
    }

    pub fn wants(&self, chain: &Chain) -> bool {
        !self.leaving && self.held.contains(&chain.holding())
    }

    fn unwant(&mut self) -> Vec<BakeEffect> {
        let held = (self.held.clone(), self.leaving);
        let wanted = |chain: &Chain| !held.1 && held.0.contains(&chain.holding());
        let mut effects = Vec::new();
        for launch in self.launches.values_mut().filter(|launch| !wanted(&launch.order.chain)) {
            effects.extend(launch.child.step(ChildEvent::Unwanted).effects().into_iter().map(|ChildEffect::Stop { token }| BakeEffect::Stop { token }));
        }
        self.launches.retain(|_, launch| launch.child != Child::Gone);
        self.rebuilds.retain(|rebuild| wanted(&rebuild.chain) || matches!(rebuild.now, Try::Running { .. }));
        effects.extend(self.advance());
        effects
    }

    fn reply(&mut self, token: Token, event: ChildEvent) -> Outcome<BakeEffect> {
        let Some(launch) = self.launches.get_mut(&token) else { return Outcome::Ignored(Ignored::Stale) };
        let outcome = launch.child.step(event).map(|ChildEffect::Stop { token }| BakeEffect::Stop { token });
        let signalled = match launch.child {
            Child::Ended { pid, exit: Exit { code: None } } if outcome.applied() => Some(pid),
            _ => None,
        };
        if launch.child == Child::Gone {
            self.launches.remove(&token);
        }
        match outcome {
            Outcome::Applied(mut effects) => {
                effects.extend(signalled.map(|pid| BakeEffect::Tell { about: format!("{ABOUT} {pid} ended"), text: signalled_end(pid) }));
                effects.extend(self.advance());
                Outcome::Applied(effects)
            }
            outcome => outcome,
        }
    }

    fn tick(&mut self, seconds: f64) -> Outcome<BakeEffect> {
        if seconds <= 0.0 {
            return Outcome::Ignored(Ignored::Unchanged);
        }
        let mut changed = false;
        let mut effects = Vec::new();
        for launch in self.launches.values_mut() {
            let was = launch.child.kind();
            if launch.child.step(ChildEvent::Tick(seconds)).applied() {
                changed = true;
                if let (Child::Stuck { pid, .. }, true) = (&launch.child, was != "stuck") {
                    effects.push(BakeEffect::Tell { about: format!("{ABOUT} {pid} stopping"), text: stuck(*pid) });
                }
                if let (Child::Unanswered { .. }, true) = (&launch.child, was != "unanswered") {
                    effects.push(BakeEffect::Tell { about: format!("{ABOUT} unanswered"), text: unanswered() });
                }
            }
        }
        for rebuild in &mut self.rebuilds {
            changed = true;
            rebuild.spent += seconds;
            if let Try::Due { left } = rebuild.now {
                let left = left - seconds;
                rebuild.now = if left > 0.0 { Try::Due { left } } else { Try::Waiting };
            }
        }
        effects.extend(self.advance());
        if !changed {
            return Outcome::Ignored(Ignored::Unchanged);
        }
        Outcome::Applied(effects)
    }

    fn rebaked(&mut self, token: Token, outcome: Rebaked) -> Outcome<BakeEffect> {
        let Some(at) = self.rebuilds.iter().position(|rebuild| rebuild.now == Try::Running { token }) else { return Outcome::Ignored(Ignored::Stale) };
        let failed = |rebuild: &Rebuild, text: &str| BakeEffect::Tell { about: format!("{} failed", rebuild.part.rebuilding()), text: text.to_owned() };
        let mut effects = Vec::new();
        let wanted = self.wants(&self.rebuilds[at].chain);
        match outcome {
            Rebaked::Done => {
                let rebuild = self.rebuilds.remove(at);
                self.unclean.remove(&(rebuild.chain.clone(), rebuild.part));
                self.launches.retain(|_, launch| launch.order.chain != rebuild.chain || launch.child.holds_files());
            }
            Rebaked::Failed(why) => {
                let rebuild = self.rebuilds.remove(at);
                effects.push(failed(&rebuild, &why));
                self.unclean.insert((rebuild.chain, rebuild.part), Some(why));
            }
            Rebaked::Held(reason) if !wanted || self.rebuilds[at].tries >= BUSY_TRIES => {
                let rebuild = self.rebuilds.remove(at);
                let text = still_held(&rebuild.part, rebuild.tries, rebuild.spent, &reason);
                effects.push(failed(&rebuild, &text));
                self.unclean.insert((rebuild.chain, rebuild.part), Some(text));
            }
            Rebaked::Held(_) => {
                let rebuild = &mut self.rebuilds[at];
                rebuild.now = Try::Due { left: wait(rebuild.tries) };
                rebuild.tries += 1;
            }
        }
        effects.extend(self.advance());
        Outcome::Applied(effects)
    }

    pub fn step(&mut self, event: BakeEvent) -> Outcome<BakeEffect> {
        match event {
            BakeEvent::Held { held, leaving } => {
                if self.held == held && self.leaving == leaving {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                self.held = held;
                self.leaving = leaving;
                Outcome::Applied(self.unwant())
            }
            BakeEvent::Missing(order) => {
                if !self.wants(&order.chain) {
                    return Outcome::Ignored(Ignored::NotNow);
                }
                let live = self.launches.iter().find(|(_, launch)| launch.order.chain == order.chain && launch.child.live()).map(|(token, launch)| (*token, launch));
                let ended = match live {
                    Some((_, launch)) if matches!(launch.child, Child::Refused { .. }) || launch.order.wants.covers(&order.wants) => return Outcome::Ignored(Ignored::Unchanged),
                    Some((token, Launch { child: Child::Ended { .. }, .. })) => Some(token),
                    Some(_) => return Outcome::Ignored(Ignored::NotNow),
                    None => None,
                };
                if !self.free(&order.chain) || !self.clean(&order.chain) || self.rebuilds.iter().any(|rebuild| rebuild.chain == order.chain) {
                    return Outcome::Ignored(Ignored::NotNow);
                }
                if let Some(token) = ended {
                    self.launches.remove(&token);
                }
                let token = self.mint.next();
                self.launches.insert(token, Launch { order: order.clone(), child: Child::start(token) });
                Outcome::one(BakeEffect::Spawn { token, order })
            }
            BakeEvent::Retry(order) => {
                if !self.wants(&order.chain) {
                    return Outcome::Ignored(Ignored::NotNow);
                }
                let Some(token) = self.launches.iter().find_map(|(token, launch)| (launch.order.chain == order.chain && matches!(launch.child, Child::Refused { .. })).then_some(*token)) else {
                    return Outcome::Ignored(Ignored::Unchanged);
                };
                if !self.free(&order.chain) || !self.clean(&order.chain) || self.rebuilds.iter().any(|rebuild| rebuild.chain == order.chain) {
                    return Outcome::Ignored(Ignored::NotNow);
                }
                self.launches.remove(&token);
                let token = self.mint.next();
                self.launches.insert(token, Launch { order: order.clone(), child: Child::start(token) });
                Outcome::one(BakeEffect::Spawn { token, order })
            }
            BakeEvent::Damaged { chain, part } => {
                if !self.wants(&chain) {
                    return Outcome::Ignored(Ignored::NotNow);
                }
                if self.rebuilds.iter().any(|rebuild| rebuild.chain == chain && rebuild.part == part) {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                let mut effects = Vec::new();
                for launch in self.launches.values_mut().filter(|launch| launch.order.chain == chain && matches!(launch.child, Child::Starting { .. } | Child::Running { .. })) {
                    effects.extend(launch.child.step(ChildEvent::Unwanted).effects().into_iter().map(|ChildEffect::Stop { token }| BakeEffect::Stop { token }));
                }
                self.rebuilds.push(Rebuild { chain, part, tries: 1, spent: 0.0, now: Try::Waiting });
                effects.extend(self.advance());
                Outcome::Applied(effects)
            }
            BakeEvent::Started { token, pid } => self.reply(token, ChildEvent::Started { token, pid }),
            BakeEvent::NotStarted { token, why } => self.reply(token, ChildEvent::NotStarted { token, why }),
            BakeEvent::Exited { token, exit } => self.reply(token, ChildEvent::Exited { token, exit }),
            BakeEvent::Rebaked { token, outcome } => self.rebaked(token, outcome),
            BakeEvent::Tick(seconds) => self.tick(seconds),
        }
    }
}
