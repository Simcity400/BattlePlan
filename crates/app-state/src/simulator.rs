use std::ops::Deref;
use std::sync::Arc;

use naval_setup::catalogue::{Catalogue, Navy};
use naval_setup::recorded::Recorded;
use naval_setup::report::Report;
use naval_setup::search::{Free, Goal, Limits, Progress, Request};
use naval_setup::setup::{Conditions, Design, Edit, Setup, Side};
use naval_setup::share::{self, Shared};
use serde::{Deserialize, Serialize};

use crate::document::{Document, Persisted, SaveEffect, SaveEvent, Stored};
use crate::machine::{Event, Ignored, Machine, Mint, Outcome, Refusal, Token};
use crate::session::RecordingId;

pub(crate) const NAME_IT: &str = "Give the battle a name first.";
pub(crate) const NO_SHIPS: &str = "Add ships to both sides first.";
pub const NOT_READ: &str = "The game’s ships are still being read.";
pub(crate) const FULL_COMPARE: &str = "Compare holds four battles. Remove one first.";
pub const NOTHING_FOUND: &str = "That fleet is no longer in the results.";
const MOST_COMPARED: usize = 4;
const MOST_UNDONE: usize = 200;

#[derive(Debug)]
pub struct Held<T>(Arc<T>);

impl<T> Held<T> {
    pub fn new(value: T) -> Self {
        Held(Arc::new(value))
    }

    pub fn share(&self) -> Arc<T> {
        Arc::clone(&self.0)
    }
}

impl<T> Clone for Held<T> {
    fn clone(&self) -> Self {
        Held(Arc::clone(&self.0))
    }
}

impl<T> PartialEq for Held<T> {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl<T> Deref for Held<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    pub name: String,
    pub held: Shared,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shelf {
    #[serde(default)]
    pub current: Option<Box<Setup>>,
    #[serde(default)]
    pub saved: Vec<Saved>,
}

impl Document for Shelf {
    const NAME: &'static str = "naval simulator battles";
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
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Tab {
    #[default]
    Battle,
    Search,
    Compare,
    Advanced,
}

impl Tab {
    pub const ALL: [(Self, &'static str); 4] =
        [(Self::Battle, "Battle"), (Self::Search, "Find Best Fleet"), (Self::Compare, "Compare"), (Self::Advanced, "Advanced")];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Panel {
    Forces,
    Designs,
    Research,
    Doctrine,
    Admiral,
    Spirits,
    Planes,
    Situation,
}

impl Panel {
    pub const ALL: [(Self, &'static str); 8] = [
        (Self::Forces, "Task Forces"),
        (Self::Designs, "Ship Designs"),
        (Self::Research, "Research"),
        (Self::Doctrine, "Doctrine"),
        (Self::Admiral, "Admiral"),
        (Self::Spirits, "Spirits And Advisors"),
        (Self::Planes, "Air Wings"),
        (Self::Situation, "Sea And Air Support"),
    ];

    pub fn label(self) -> &'static str {
        Self::ALL.iter().find(|(panel, _)| *panel == self).map_or("", |(_, label)| *label)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Content {
    #[default]
    Unread,
    Reading(Token),
    Ready(Held<Catalogue>),
    Failed(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Run {
    pub token: Option<Token>,
    pub report: Option<Held<Report>>,
    pub of: u64,
    pub failed: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Compared {
    pub name: String,
    pub setup: Held<Setup>,
    pub report: Held<Report>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hunt {
    pub side: u8,
    pub goal: Goal,
    pub free: Free,
    pub limits: Limits,
    pub enemies: Vec<(String, Side)>,
    pub fleets: u32,
}

impl Default for Hunt {
    fn default() -> Self {
        Self {
            side: 0,
            goal: Goal::default(),
            free: Free::default(),
            limits: Limits { production: 0, year: 1936, navy_experience: 0, rewards: 0, admiral_level: 1 },
            enemies: Vec::new(),
            fleets: 1_000,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Searching {
    pub token: Option<Token>,
    pub request: Option<Held<Request>>,
    pub progress: Option<Held<Progress>>,
    pub failed: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Taken {
    Fleets { side: u8, at: Option<usize>, held: Box<Side> },
    Battle(Box<Setup>),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct View {
    pub tab: Tab,
    pub panel: Option<(u8, Panel)>,
    pub nation: [usize; 2],
    pub design: [usize; 2],
    pub hour: Option<usize>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum SimulatorEvent {
    Retry,
    #[serde(skip)]
    Read { token: Token, result: Result<Held<Catalogue>, String> },
    Tab(Tab),
    Panel(Option<(u8, Panel)>),
    Nation { side: u8, at: usize },
    Design { side: u8, at: usize },
    Hour(Option<usize>),
    Change { setup: Box<Setup>, step: Option<String> },
    Undo,
    Redo,
    New,
    Country { side: u8, at: Option<usize>, tag: String, year: i32 },
    #[serde(skip)]
    Sailed { token: Token, side: u8, at: Option<usize>, result: Result<Box<Navy>, String> },
    Enemy(usize),
    List { branch: u64, hour: i32 },
    #[serde(skip)]
    Listed { token: Token, result: Result<Held<Recorded>, String> },
    TakeFleets { side: u8, at: Option<usize>, ids: Vec<u64> },
    TakeBattle { battle: usize, hour: i32 },
    #[serde(skip)]
    Taken { token: Token, result: Result<Taken, String> },
    Run,
    Stop,
    #[serde(skip)]
    Fought { token: Token, report: Held<Report> },
    #[serde(skip)]
    Ended { token: Token, failed: Option<String> },
    Hunt(Box<Hunt>),
    Search,
    #[serde(skip)]
    Searched { token: Token, progress: Held<Progress> },
    UseFound(usize),
    Compare,
    Uncompare(usize),
    UseCompared(usize),
    Save(String),
    Load(usize),
    Delete(usize),
    Import(String),
    ShareBattle,
    ShareFleet(u8),
    ShareDesign { side: u8, at: usize },
    Write(SaveEvent<Shelf>),
}

impl PartialEq for SimulatorEvent {
    fn eq(&self, _: &Self) -> bool {
        false
    }
}

impl Event for SimulatorEvent {
    fn reply(&self) -> Option<Token> {
        match self {
            Self::Read { token, .. } | Self::Sailed { token, .. } | Self::Listed { token, .. } | Self::Taken { token, .. } | Self::Fought { token, .. } | Self::Ended { token, .. } | Self::Searched { token, .. } => {
                Some(*token)
            }
            Self::Write(event) => event.reply(),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum SimulatorEffect {
    Read { token: Token, recording: Option<RecordingId> },
    Sail { token: Token, side: u8, at: Option<usize>, tag: String, year: i32 },
    List { token: Token, branch: u64, hour: i32 },
    TakeFleets { token: Token, side: u8, at: Option<usize>, ids: Vec<u64>, branch: u64, hour: i32 },
    TakeBattle { token: Token, battle: usize, branch: u64, hour: i32 },
    Fight { token: Token, setup: Held<Setup> },
    Search { token: Token, request: Held<Request> },
    Stop { token: Token },
    Copy(String),
    Write(SaveEffect<Shelf>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Berth {
    Whole,
    Side(u8),
    Ally(u8),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Simulator {
    content: Content,
    source: Option<RecordingId>,
    setup: Held<Setup>,
    revision: u64,
    undo: Vec<Held<Setup>>,
    redo: Vec<Held<Setup>>,
    step: Option<String>,
    sailing: Vec<(Token, Berth)>,
    listing: Option<Token>,
    recorded: Option<Held<Recorded>>,
    view: View,
    run: Run,
    hunt: Hunt,
    limited: bool,
    searching: Searching,
    compared: Vec<Compared>,
    shelf: Persisted<Shelf>,
    mint: Mint,
}

impl Simulator {
    pub fn new(shelf: Shelf) -> Self {
        let setup = shelf.current.as_deref().cloned().unwrap_or_default();
        Self {
            content: Content::Unread,
            source: None,
            setup: Held::new(setup),
            revision: 0,
            undo: Vec::new(),
            redo: Vec::new(),
            step: None,
            sailing: Vec::new(),
            listing: None,
            recorded: None,
            view: View::default(),
            run: Run::default(),
            hunt: Hunt::default(),
            limited: false,
            searching: Searching::default(),
            compared: Vec::new(),
            shelf: Persisted::loaded(shelf),
            mint: Mint::default(),
        }
    }

    pub fn content(&self) -> &Content {
        &self.content
    }

    pub fn source(&self) -> Option<&RecordingId> {
        self.source.as_ref()
    }

    fn read(&mut self) -> Vec<SimulatorEffect> {
        let mut effects = self.stop();
        effects.extend(self.abandon());
        self.run = Run::default();
        self.sailing.clear();
        let token = self.mint.next();
        self.content = Content::Reading(token);
        effects.push(SimulatorEffect::Read { token, recording: self.source.clone() });
        effects
    }

    pub fn follow(&mut self, source: Option<&RecordingId>) -> Vec<SimulatorEffect> {
        if self.content != Content::Unread && self.source.as_ref() == source {
            return Vec::new();
        }
        self.source = source.cloned();
        self.recorded = None;
        self.listing = None;
        self.read()
    }

    pub fn forget(&mut self) {
        self.content = Content::Unread;
    }

    pub fn catalogue(&self) -> Option<&Catalogue> {
        match &self.content {
            Content::Ready(held) => Some(held),
            _ => None,
        }
    }

    pub fn setup(&self) -> &Setup {
        &self.setup
    }

    pub fn view(&self) -> View {
        self.view
    }

    pub fn run(&self) -> &Run {
        &self.run
    }

    pub fn running(&self) -> bool {
        self.run.token.is_some()
    }

    pub fn stale(&self) -> bool {
        self.run.report.is_some() && self.run.of != self.revision
    }

    pub fn hunt(&self) -> &Hunt {
        &self.hunt
    }

    pub fn searching(&self) -> &Searching {
        &self.searching
    }

    pub fn compared(&self) -> &[Compared] {
        &self.compared
    }

    pub fn shelf(&self) -> &Persisted<Shelf> {
        &self.shelf
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn recorded(&self) -> Option<&Recorded> {
        self.recorded.as_deref()
    }

    pub fn listing(&self) -> bool {
        self.listing.is_some()
    }

    pub fn sailing(&self) -> bool {
        !self.sailing.is_empty()
    }

    pub fn ready(&self) -> bool {
        let armed = |side: &Side| side.convoys > 0 || side.nations.iter().flat_map(|nation| &nation.forces).any(|force| force.ships.iter().any(|group| group.count > 0));
        self.setup.sides.iter().all(armed)
    }

    fn settle(&mut self) {
        for side in 0..2 {
            let nations = &self.setup.sides[side].nations;
            self.view.nation[side] = self.view.nation[side].min(nations.len().saturating_sub(1));
            let designs = nations.get(self.view.nation[side]).map_or(0, |nation| nation.designs.len());
            self.view.design[side] = self.view.design[side].min(designs.saturating_sub(1));
        }
    }

    fn place(&mut self, setup: Setup) -> Outcome<SimulatorEffect> {
        self.setup = Held::new(setup);
        self.revision += 1;
        self.settle();
        let abandoned = if self.searched() { Vec::new() } else { self.abandon() };
        let mut shelf = self.shelf.value().clone();
        shelf.current = Some(Box::new(self.setup().clone()));
        let mut effects = self.shelve(shelf);
        effects.extend(abandoned);
        effects.extend(self.fight());
        Outcome::Applied(effects)
    }

    fn change(&mut self, setup: Setup, step: Option<String>) -> Outcome<SimulatorEffect> {
        if setup == *self.setup {
            return Outcome::Ignored(Ignored::Unchanged);
        }
        if step.is_none() || self.step != step {
            self.undo.push(self.setup.clone());
            if self.undo.len() > MOST_UNDONE {
                self.undo.remove(0);
            }
        }
        self.step = step;
        self.redo.clear();
        self.place(setup)
    }

    fn shelve(&mut self, shelf: Shelf) -> Vec<SimulatorEffect> {
        self.shelf.step(SaveEvent::Change(shelf)).effects().into_iter().map(SimulatorEffect::Write).collect()
    }

    fn abandon(&mut self) -> Vec<SimulatorEffect> {
        let token = std::mem::take(&mut self.searching).token;
        token.map(|token| SimulatorEffect::Stop { token }).into_iter().collect()
    }

    fn searched(&self) -> bool {
        let Some(request) = &self.searching.request else { return true };
        let side = usize::from(request.side.min(1));
        let (now, then) = (self.setup(), &request.setup);
        now.sides[1 - side] == then.sides[1 - side] && now.conditions == then.conditions && now.edits == then.edits
    }

    fn stop(&mut self) -> Vec<SimulatorEffect> {
        self.run.token.take().map(|token| SimulatorEffect::Stop { token }).into_iter().collect()
    }

    fn fight(&mut self) -> Vec<SimulatorEffect> {
        let mut effects = self.stop();
        if self.catalogue().is_some() && self.ready() {
            let token = self.mint.next();
            self.run.token = Some(token);
            self.run.failed = None;
            effects.push(SimulatorEffect::Fight { token, setup: self.setup.clone() });
        } else {
            self.run = Run::default();
        }
        effects
    }

    fn start(&mut self, catalogue: &Catalogue) -> Vec<SimulatorEffect> {
        let latest = |setup: &Setup| setup.sides.iter().any(|side| !side.nations.is_empty());
        if latest(&self.setup) {
            return self.fight();
        }
        let tag = |side: &Side| side.nations.first().map(|nation| nation.tag.clone());
        let first = catalogue.enemies.first().map(|(_, side)| side);
        let second = catalogue.enemies.iter().map(|(_, side)| side).find(|side| first.is_some_and(|first| tag(first) != tag(side)));
        if let (Some(first), Some(second)) = (first, second) {
            let conditions = Conditions { year: catalogue.years.first().copied().unwrap_or(self.setup.conditions.year), ..self.setup.conditions.clone() };
            self.setup = Held::new(Setup { sides: [first.clone(), second.clone()], conditions, ..Setup::default() });
            self.revision += 1;
            self.settle();
        }
        self.fight()
    }

    fn sail(&mut self, side: u8, at: Option<usize>, tag: String, year: i32) -> Vec<SimulatorEffect> {
        let token = self.board(at.map_or(Berth::Side(side), |_| Berth::Ally(side)));
        vec![SimulatorEffect::Sail { token, side, at, tag, year }]
    }

    fn board(&mut self, berth: Berth) -> Token {
        let token = self.mint.next();
        match berth {
            Berth::Whole => self.sailing.clear(),
            Berth::Side(side) => self.relieve(side),
            Berth::Ally(_) => self.sailing.retain(|(_, held)| *held != Berth::Whole),
        }
        self.sailing.push((token, berth));
        token
    }

    fn relieve(&mut self, side: u8) {
        self.sailing.retain(|(_, held)| !matches!(held, Berth::Whole) && !matches!(held, Berth::Side(at) | Berth::Ally(at) if *at == side));
    }

    fn landed(&mut self, token: Token) -> bool {
        let before = self.sailing.len();
        self.sailing.retain(|(held, _)| *held != token);
        self.sailing.len() < before
    }

    fn replace(&mut self, setup: Setup) -> Outcome<SimulatorEffect> {
        self.sailing.clear();
        self.change(setup, None)
    }

    fn boarded(setup: &mut Setup, side: u8, at: Option<usize>, mut arrived: Side) {
        let held = &mut setup.sides[usize::from(side.min(1))];
        if at.is_none() {
            *held = arrived;
            return;
        }
        if arrived.commander.title().is_some() {
            for force in arrived.nations.iter_mut().flat_map(|nation| &mut nation.forces) {
                force.admiral.get_or_insert_with(|| arrived.commander.clone());
            }
        }
        held.nations.append(&mut arrived.nations);
        for admiral in arrived.admirals {
            if !held.admirals.contains(&admiral) {
                held.admirals.push(admiral);
            }
        }
        for gap in arrived.gaps {
            if !held.gaps.contains(&gap) {
                held.gaps.push(gap);
            }
        }
    }

    fn taken(&mut self, taken: Taken) -> Outcome<SimulatorEffect> {
        let mut setup = self.setup().clone();
        match taken {
            Taken::Fleets { side, at, held } => Self::boarded(&mut setup, side, at, *held),
            Taken::Battle(battle) => setup = *battle,
        }
        self.change(setup, None)
    }

    fn sailed(&mut self, side: u8, at: Option<usize>, navy: Navy) -> Outcome<SimulatorEffect> {
        let mut setup = self.setup().clone();
        Self::boarded(&mut setup, side, at, navy.side);
        if self.setup.sides.iter().all(|side| side.nations.is_empty()) {
            setup.conditions = Conditions { year: navy.year, ..setup.conditions };
        }
        self.change(setup, None)
    }

    fn import(&mut self, text: &str) -> Outcome<SimulatorEffect> {
        let shared = match share::decode(text) {
            Ok(shared) => shared,
            Err(why) => return Outcome::refuse(format!("The code was not used: {why}.")),
        };
        self.take(shared)
    }

    fn take(&mut self, shared: Shared) -> Outcome<SimulatorEffect> {
        let side = usize::from(self.view.panel.map_or(0, |(side, _)| side).min(1));
        let berth = match shared {
            Shared::Battle(_) => Berth::Whole,
            Shared::Fleet(_) => Berth::Side(u8::from(side == 1)),
            Shared::Design(_) => Berth::Ally(u8::from(side == 1)),
        };
        let mut setup = self.setup().clone();
        match shared {
            Shared::Battle(battle) => setup = *battle,
            Shared::Fleet(fleet) => setup.sides[side] = *fleet,
            Shared::Design(mut design) => {
                let nation = self.view.nation[side];
                let Some(nation) = setup.sides[side].nations.get_mut(nation) else { return Outcome::refuse("Choose a country first.") };
                design.name = nation.unused_name(&design.name);
                nation.designs.push(*design);
                self.view.design[side] = nation.designs.len() - 1;
            }
        }
        if let Some(catalogue) = self.catalogue() {
            let missing = catalogue.missing(&setup);
            if !missing.is_empty() {
                return Outcome::refuse(format!("Your game and mods don’t have {}. Turn on the mods this was made with.", missing.join(", ")));
            }
        }
        match berth {
            Berth::Whole => self.sailing.clear(),
            Berth::Side(side) => self.relieve(side),
            Berth::Ally(_) => {}
        }
        self.change(setup, None)
    }

    fn copied(shared: &Shared) -> Outcome<SimulatorEffect> {
        match share::encode(shared) {
            Ok(code) => Outcome::one(SimulatorEffect::Copy(code)),
            Err(why) => Outcome::refuse(format!("The code could not be made: {why}.")),
        }
    }

    fn save(&mut self, name: &str) -> Outcome<SimulatorEffect> {
        let name = name.trim();
        if name.is_empty() {
            return Outcome::refuse(NAME_IT);
        }
        let mut setup = self.setup().clone();
        setup.name = name.to_owned();
        self.setup = Held::new(setup.clone());
        let mut shelf = self.shelf.value().clone();
        shelf.current = Some(Box::new(setup.clone()));
        let entry = Saved { name: name.to_owned(), held: Shared::Battle(Box::new(setup)) };
        match shelf.saved.iter_mut().find(|held| held.name == entry.name) {
            Some(held) => *held = entry,
            None => shelf.saved.push(entry),
        }
        Outcome::Applied(self.shelve(shelf))
    }

    fn usual_limits(&mut self) {
        if self.limited {
            return;
        }
        if let Some(report) = &self.run.report {
            let side = self.hunt.side;
            let cost = report.sides[usize::from(side.min(1))].cost;
            self.hunt.limits = Limits::usual(&self.setup, side, naval_setup::wording::of_whole(cost.ceil()));
        }
    }

    fn found(&self, at: usize) -> Option<(usize, Side)> {
        let side = usize::from(self.searching.request.as_ref()?.side.min(1));
        self.searching.progress.as_ref()?.best.get(at).map(|found| (side, found.side.clone()))
    }

    fn search(&mut self) -> Outcome<SimulatorEffect> {
        if self.catalogue().is_none() {
            return Outcome::refuse(NOT_READ);
        }
        if !self.ready() {
            return Outcome::refuse(NO_SHIPS);
        }
        let mut effects = self.abandon();
        let token = self.mint.next();
        let hunt = &self.hunt;
        let request = Request {
            setup: self.setup().clone(),
            side: hunt.side,
            goal: hunt.goal,
            free: hunt.free,
            limits: hunt.limits.clone(),
            enemies: hunt.enemies.clone(),
            admirals: self.setup.sides[usize::from(hunt.side.min(1))].admirals.clone(),
            fleets: hunt.fleets,
        };
        let request = Held::new(request);
        self.searching = Searching { token: Some(token), request: Some(request.clone()), progress: None, failed: None };
        effects.push(SimulatorEffect::Search { token, request });
        Outcome::Applied(effects)
    }

    pub fn step(&mut self, event: SimulatorEvent) -> Outcome<SimulatorEffect> {
        match event {
            SimulatorEvent::Retry => {
                if !matches!(self.content, Content::Failed(_)) {
                    return Outcome::Ignored(Ignored::NotNow);
                }
                Outcome::Applied(self.read())
            }
            SimulatorEvent::Read { token, result } => {
                if self.content != Content::Reading(token) {
                    return Outcome::Ignored(Ignored::Stale);
                }
                match result {
                    Ok(catalogue) => {
                        self.content = Content::Ready(catalogue.clone());
                        Outcome::Applied(self.start(&catalogue))
                    }
                    Err(why) => {
                        self.content = Content::Failed(why);
                        Outcome::none()
                    }
                }
            }
            SimulatorEvent::Tab(tab) => {
                self.view.tab = tab;
                Outcome::none()
            }
            SimulatorEvent::Panel(panel) => {
                self.view.panel = panel;
                Outcome::none()
            }
            SimulatorEvent::Nation { side, at } => {
                self.view.nation[usize::from(side.min(1))] = at;
                self.settle();
                Outcome::none()
            }
            SimulatorEvent::Design { side, at } => {
                self.view.design[usize::from(side.min(1))] = at;
                self.settle();
                Outcome::none()
            }
            SimulatorEvent::Hour(hour) => {
                self.view.hour = hour;
                Outcome::none()
            }
            SimulatorEvent::Change { setup, step } => self.change(*setup, step),
            SimulatorEvent::Undo => match self.undo.pop() {
                Some(before) => {
                    self.redo.push(self.setup.clone());
                    self.step = None;
                    self.sailing.clear();
                    self.place((*before).clone())
                }
                None => Outcome::Ignored(Ignored::NotNow),
            },
            SimulatorEvent::Redo => match self.redo.pop() {
                Some(after) => {
                    self.undo.push(self.setup.clone());
                    self.step = None;
                    self.sailing.clear();
                    self.place((*after).clone())
                }
                None => Outcome::Ignored(Ignored::NotNow),
            },
            SimulatorEvent::New => {
                let conditions = Conditions { year: self.setup.conditions.year, ..Conditions::default() };
                self.view.panel = None;
                self.replace(Setup { conditions, ..Setup::default() })
            }
            SimulatorEvent::Country { side, at, tag, year } => Outcome::Applied(self.sail(side.min(1), at, tag, year)),
            SimulatorEvent::Sailed { token, side, at, result } => {
                if !self.landed(token) {
                    return Outcome::Ignored(Ignored::Stale);
                }
                match result {
                    Ok(navy) => self.sailed(side, at, *navy),
                    Err(why) => Outcome::Refused(Refusal(why)),
                }
            }
            SimulatorEvent::Enemy(at) => {
                let Some((_, side)) = self.catalogue().and_then(|catalogue| catalogue.enemies.get(at)).cloned() else {
                    return Outcome::Ignored(Ignored::NotNow);
                };
                let mut setup = self.setup().clone();
                setup.sides[1] = side;
                self.relieve(1);
                self.change(setup, None)
            }
            SimulatorEvent::List { branch, hour } => {
                if self.source.is_none() {
                    return Outcome::Ignored(Ignored::NotNow);
                }
                if self.listing.is_some() || self.recorded().is_some_and(|held| (held.branch, held.hour) == (branch, hour)) {
                    return Outcome::Ignored(Ignored::Unchanged);
                }
                let token = self.mint.next();
                self.listing = Some(token);
                Outcome::one(SimulatorEffect::List { token, branch, hour })
            }
            SimulatorEvent::Listed { token, result } => {
                if self.listing != Some(token) {
                    return Outcome::Ignored(Ignored::Stale);
                }
                self.listing = None;
                match result {
                    Ok(recorded) => {
                        self.recorded = Some(recorded);
                        Outcome::none()
                    }
                    Err(why) => Outcome::Refused(Refusal(why)),
                }
            }
            SimulatorEvent::TakeFleets { side, at, ids } => {
                let Some((branch, hour)) = self.recorded().map(|held| (held.branch, held.hour)) else { return Outcome::Ignored(Ignored::NotNow) };
                let token = self.board(at.map_or(Berth::Side(side.min(1)), |_| Berth::Ally(side.min(1))));
                Outcome::one(SimulatorEffect::TakeFleets { token, side, at, ids, branch, hour })
            }
            SimulatorEvent::TakeBattle { battle, hour } => {
                let Some(branch) = self.recorded().map(|held| held.branch) else { return Outcome::Ignored(Ignored::NotNow) };
                let token = self.board(Berth::Whole);
                Outcome::one(SimulatorEffect::TakeBattle { token, battle, branch, hour })
            }
            SimulatorEvent::Taken { token, result } => {
                if !self.landed(token) {
                    return Outcome::Ignored(Ignored::Stale);
                }
                match result {
                    Ok(taken) => self.taken(taken),
                    Err(why) => Outcome::Refused(Refusal(why)),
                }
            }
            SimulatorEvent::Run => {
                if self.catalogue().is_none() {
                    return Outcome::refuse(NOT_READ);
                }
                if !self.ready() {
                    return Outcome::refuse(NO_SHIPS);
                }
                Outcome::Applied(self.fight())
            }
            SimulatorEvent::Stop => Outcome::Applied(self.searching.token.take().map(|token| SimulatorEffect::Stop { token }).into_iter().collect()),
            SimulatorEvent::Fought { token, report } => {
                if self.run.token != Some(token) {
                    return Outcome::Ignored(Ignored::Stale);
                }
                if self.view.hour.is_some_and(|hour| hour >= report.hours.len()) {
                    self.view.hour = None;
                }
                self.run.report = Some(report);
                self.run.of = self.revision;
                self.usual_limits();
                Outcome::none()
            }
            SimulatorEvent::Ended { token, failed } => {
                if self.run.token == Some(token) {
                    self.run.token = None;
                    self.run.failed = failed;
                    Outcome::none()
                } else if self.searching.token == Some(token) {
                    self.searching.token = None;
                    self.searching.failed = failed;
                    Outcome::none()
                } else {
                    Outcome::Ignored(Ignored::Stale)
                }
            }
            SimulatorEvent::Hunt(hunt) => {
                self.limited |= hunt.limits != self.hunt.limits;
                self.hunt = *hunt;
                self.usual_limits();
                Outcome::none()
            }
            SimulatorEvent::Search => self.search(),
            SimulatorEvent::Searched { token, progress } => {
                if self.searching.token != Some(token) {
                    return Outcome::Ignored(Ignored::Stale);
                }
                self.searching.progress = Some(progress);
                Outcome::none()
            }
            SimulatorEvent::UseFound(at) => {
                let Some((side, fleet)) = self.found(at) else { return Outcome::refuse(NOTHING_FOUND) };
                let mut setup = self.setup().clone();
                setup.sides[side] = fleet;
                self.relieve(u8::from(side == 1));
                self.view.tab = Tab::Battle;
                self.change(setup, None)
            }
            SimulatorEvent::Compare => {
                let Some(report) = self.run.report.clone().filter(|_| !self.stale() && !self.running()) else { return Outcome::Ignored(Ignored::NotNow) };
                if self.compared.len() >= MOST_COMPARED {
                    return Outcome::refuse(FULL_COMPARE);
                }
                let taken = |name: &str| self.compared.iter().any(|held| held.name == name);
                let own = Some(self.setup.name.as_str()).filter(|name| !name.is_empty());
                let numbered = (1 + usize::from(own.is_some())..).map(|number| format!("{} {number}", own.unwrap_or("Battle")));
                let name = own.map(str::to_owned).into_iter().chain(numbered).find(|name| !taken(name)).unwrap_or_default();
                self.compared.push(Compared { name, setup: self.setup.clone(), report });
                Outcome::none()
            }
            SimulatorEvent::Uncompare(at) => {
                if at >= self.compared.len() {
                    return Outcome::Ignored(Ignored::NotNow);
                }
                self.compared.remove(at);
                Outcome::none()
            }
            SimulatorEvent::UseCompared(at) => {
                let Some(setup) = self.compared.get(at).map(|held| (*held.setup).clone()) else { return Outcome::Ignored(Ignored::NotNow) };
                self.view.tab = Tab::Battle;
                self.replace(setup)
            }
            SimulatorEvent::Save(name) => self.save(&name),
            SimulatorEvent::Load(at) => {
                let Some(shared) = self.shelf.value().saved.get(at).map(|held| held.held.clone()) else { return Outcome::Ignored(Ignored::NotNow) };
                self.take(shared)
            }
            SimulatorEvent::Delete(at) => {
                let mut shelf = self.shelf.value().clone();
                if at >= shelf.saved.len() {
                    return Outcome::Ignored(Ignored::NotNow);
                }
                shelf.saved.remove(at);
                Outcome::Applied(self.shelve(shelf))
            }
            SimulatorEvent::Import(text) => self.import(&text),
            SimulatorEvent::ShareBattle => Self::copied(&Shared::Battle(Box::new(self.setup().clone()))),
            SimulatorEvent::ShareFleet(side) => Self::copied(&Shared::Fleet(Box::new(self.setup.sides[usize::from(side.min(1))].clone()))),
            SimulatorEvent::ShareDesign { side, at } => {
                let side = usize::from(side.min(1));
                let design: Option<Design> = self.setup.sides[side].nations.get(self.view.nation[side]).and_then(|nation| nation.designs.get(at)).cloned();
                match design {
                    Some(design) => Self::copied(&Shared::Design(Box::new(design))),
                    None => Outcome::Ignored(Ignored::NotNow),
                }
            }
            SimulatorEvent::Write(event) => self.shelf.step(event).map(SimulatorEffect::Write),
        }
    }
}

pub fn edited<'a>(setup: &'a Setup, matches: impl Fn(&Edit) -> bool) -> Option<&'a Edit> {
    setup.edits.iter().rev().find(|edit| matches(edit))
}
