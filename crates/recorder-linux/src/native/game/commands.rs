#[cfg(target_arch = "x86_64")]
mod observe;
mod owners;
mod timeline;

pub(in crate::native) use timeline::Timing;

use super::{Clock, Game, Result, Rva};
use engine_executable::executable_tables::{
    self,
    commands::{Target, Token, class_hash},
};
use engine_native::{ccountry, cgame_state};
use engine_native_air::command_inputs;
use replay_data::rows::{CombatLogEquipmentRow, PeaceSettlementRow};
use replay_recording::command_packet::{Actor, Category, Kind, Origin, SPEEDS, classes};
use std::{
    collections::{HashMap, VecDeque},
    io,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::{self, JoinHandle},
    time::Instant,
};

const GAME_APPLICATION: Rva = Rva(0x44703c0);
const SESSION: Rva = Rva(0x44f2578);
const APPLICATION_SESSION: usize = 0x380;
const EXECUTED_COUNT: usize = 0x6c8;
const EXECUTING: usize = 0x6cc;
const REMOVE_PLAYER_KEY: usize = 0x28;
pub(super) const HUMAN_AI: Rva = Rva(0x45a1799);

#[derive(Clone, Copy, PartialEq, Eq)]
struct Mode {
    hour: i32,
    paused: bool,
    speed: i32,
}

struct Descriptor {
    kind: Kind,
    class: u64,
    target: Target,
}

struct Accepted {
    #[cfg(target_arch = "x86_64")]
    scorch: bool,
    #[cfg(target_arch = "x86_64")]
    controller_change: Option<Result<u32>>,
    mode: Mode,
    roster: Vec<Actor>,
    player: i32,
    sequence: u32,
    kind: u32,
    target: Option<u32>,
    origin: Origin,
    clock: Option<classes::Clock>,
    removed: Option<i32>,
    capture: bool,
    hourly: bool,
}

struct PendingCommand {
    roster: bool,
    lease: Option<Result<Box<super::market::events::LeaseAction>>>,
}

enum Update {
    Begin(Mode, Vec<Kind>, Vec<Actor>),
    Mode(Mode),
    Check(Mode),
    Command(Accepted),
    Choice(Result<super::feed::Choice>),
    EventBoundary {
        hour: i32,
        at_entry: bool,
        damage: Box<super::air::BuildingDamage>,
        produced: u64,
        status: Result<()>,
        presentations: Vec<replay_data::event_feed_rows::EventPresentation>,
    },
    Executed(Mode, Option<Vec<Actor>>),
    PrunedEquipment(Result<Vec<CombatLogEquipmentRow>>),
    Settlement(Result<Box<PeaceSettlementRow>>),
    Production(Box<super::production::deliveries::Batch>),
    AirLosses(Box<super::air::AirLosses>),
    NavalResults(Box<super::naval::sources::NavalResults>),
    LandResults(Box<super::land::LandResults>),
    Engagements(super::land::combat::engagements::Engagements),
    MapEvents(super::map_events::Batch),
    Power(Box<super::politics::power::PowerBatch>),
    Government(Result<Option<Box<super::politics::power::Government>>>),
    Charge(Result<Box<super::politics::power::Charge>>),
    Fuel(Box<super::progress::awards::FuelBatch>),
    Experience(Result<super::experience::Reset>),
    Operations(Box<super::intel::completions::Batch>),
    Attrition(Box<super::destruction::Batch>),
    CombatLosses(Box<super::destruction::Combat>),
    Supplemental(Box<super::destruction::Supplemental>),
    Strikes(Box<super::strikes::Batch>),
    Market(Box<super::market::events::Batch>),
    MarketTick(Result<Box<super::market::events::Tick>>),
    LeaseFuel(Result<super::market::events::LeaseFuel>),
    LeaseAction(Result<Box<super::market::events::LeaseAction>>),
    Lost,
    End,
}

#[derive(Default)]
struct Shared {
    pending: Mutex<VecDeque<(u64, Update)>>,
    failure: OnceLock<Arc<str>>,
    hour: Mutex<Option<HourBoundary>>,
    hold_next_entry: AtomicBool,
    stop: AtomicBool,
    campaign_ended: AtomicBool,
    verify: AtomicBool,
    settlement_sequence: AtomicU64,
}

pub(in crate::native) struct HourBoundary {
    pub(in crate::native) at_entry: bool,
    worker: thread::Thread,
    captured: Arc<AtomicBool>,
}

impl Drop for HourBoundary {
    fn drop(&mut self) {
        self.captured.store(true, Ordering::Release);
        self.worker.unpark();
    }
}

impl Shared {
    fn report(&self, reason: impl std::fmt::Display) {
        self.failure.get_or_init(|| {
            eprintln!("Native command coverage interrupted: {reason}");
            reason.to_string().into()
        });
    }

    fn lost(&self, epoch: Instant) {
        self.push(epoch, Update::Lost);
        #[cfg(target_arch = "x86_64")]
        {
            let reason = "native event observation interrupted";
            let mut batch = super::production::deliveries::Batch::default();
            batch.fail(reason);
            self.push(epoch, Update::Production(Box::new(batch)));
            self.push(epoch, Update::PrunedEquipment(Err(reason)));
        }
    }

    #[cfg(target_arch = "x86_64")]
    fn hold_hour(&self, at_entry: bool, collector: &crate::native::collector::Collector) {
        let captured = Arc::new(AtomicBool::new(false));
        let boundary = HourBoundary {
            at_entry,
            worker: thread::current(),
            captured: captured.clone(),
        };
        *self
            .hour
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(boundary);
        while !captured.load(Ordering::Acquire) && !self.stop.load(Ordering::Acquire) {
            collector.heartbeat();
            thread::park_timeout(std::time::Duration::from_millis(500));
        }
    }

    fn push(&self, epoch: Instant, update: Update) {
        let mut queue = self
            .pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        queue.push_back((epoch.elapsed().as_nanos() as u64, update));
    }
}

#[derive(Default)]
pub(in crate::native) struct Observer {
    shared: Arc<Shared>,
    worker: Option<JoinHandle<()>>,
}

impl Observer {
    pub(in crate::native) fn request_entry(&self) {
        self.shared.hold_next_entry.store(true, Ordering::Release);
    }

    pub(in crate::native) fn lost(&self, epoch: Instant, reason: &'static str) {
        self.shared.hold_next_entry.store(false, Ordering::Release);
        self.shared.report(reason);
        self.shared.lost(epoch);
    }

    pub(in crate::native) fn failure(&self) -> Arc<str> {
        self.shared
            .failure
            .get()
            .cloned()
            .unwrap_or_else(|| "Command observation was unavailable or interrupted.".into())
    }

    pub(in crate::native) fn hour_boundary(&self) -> Option<HourBoundary> {
        self.shared
            .hour
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
    }

    pub(in crate::native) fn campaign_ended(&self) -> bool {
        self.shared.campaign_ended.load(Ordering::Acquire)
    }

    pub(in crate::native) fn tracing(&self) -> bool {
        self.worker
            .as_ref()
            .is_some_and(|thread| !thread.is_finished())
    }

    pub(in crate::native) fn stop(&mut self) {
        if let Some(worker) = self.worker.take() {
            self.shared.stop.store(true, Ordering::Release);
            worker.thread().unpark();
            if worker.join().is_err() {
                eprintln!("Native player command observation stopped unexpectedly");
            }
            drop(self.hour_boundary());
            self.shared.hold_next_entry.store(false, Ordering::Release);
        }
    }

    pub(in crate::native) fn drain(&self, timing: &mut Timing, until: u64) {
        self.shared.verify.store(true, Ordering::Release);
        let mut queue = self
            .shared
            .pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        while queue.front().is_some_and(|(time, _)| *time <= until) {
            if let Some((time, update)) = queue.pop_front() {
                timing.apply(time, update);
            }
        }
    }

    pub(in crate::native) fn start(
        &mut self,
        game: &Game,
        clock: &Clock,
        epoch: Instant,
    ) -> Option<u64> {
        self.stop();
        self.shared.stop.store(false, Ordering::Release);
        self.shared.campaign_ended.store(false, Ordering::Release);
        self.spawn(game, clock, epoch).unwrap_or_else(|error| {
            self.shared.report(error);
            Some(epoch.elapsed().as_nanos() as u64)
        })
    }

    #[cfg(not(target_arch = "x86_64"))]
    fn spawn(&mut self, _: &Game, _: &Clock, _: Instant) -> io::Result<Option<u64>> {
        Err(io::Error::other(
            "command observation requires x86-64 Linux",
        ))
    }

    #[cfg(target_arch = "x86_64")]
    fn spawn(&mut self, game: &Game, clock: &Clock, epoch: Instant) -> io::Result<Option<u64>> {
        let context =
            Context::new(game, clock, epoch, self.shared.clone()).map_err(io::Error::other)?;
        let shared = self.shared.clone();
        let (ready, armed) = std::sync::mpsc::sync_channel(0);
        let initial = Mode {
            hour: clock.row.hour,
            speed: clock.row.speed,
            paused: clock
                .paused
                .ok_or_else(|| io::Error::other("native pause state unavailable"))?,
        };
        self.worker = Some(
            thread::Builder::new()
                .name("native commands".into())
                .spawn(move || {
                    if let Err(error) = observe::run(context, &shared.stop, initial, &ready) {
                        shared.report(error);
                        shared.lost(epoch);
                    }
                    shared.push(epoch, Update::End);
                })?,
        );
        Ok(armed
            .recv()
            .unwrap_or_else(|_| Some(epoch.elapsed().as_nanos() as u64)))
    }
}

impl Drop for Observer {
    fn drop(&mut self) {
        self.stop();
    }
}

struct Context {
    game: Game,
    state: usize,
    idler: usize,
    application: usize,
    session: usize,
    start: i64,
    epoch: Instant,
    shared: Arc<Shared>,
    kinds: HashMap<usize, Descriptor>,
    unclassified: Descriptor,
    expected_count: Option<u32>,
    pending_commands: Vec<PendingCommand>,
    #[cfg(target_arch = "x86_64")]
    feed: super::feed::Observer,
    #[cfg(target_arch = "x86_64")]
    destruction: super::destruction::Observer,
    #[cfg(target_arch = "x86_64")]
    damage: super::air::BuildingDamage,
}

impl Context {
    fn new(game: &Game, clock: &Clock, epoch: Instant, shared: Arc<Shared>) -> Result<Self> {
        let idler = game.pointer(game.site(super::IDLER)?, 0)?;
        game.check(idler, super::IN_GAME_IDLER, "native command idler mismatch")?;
        let application = game.pointer(idler, engine_native_parts::cin_game_idler::MAP_DELEGATE)?;
        game.check(
            application,
            GAME_APPLICATION,
            "native game application mismatch",
        )?;
        let session = game.pointer(application, APPLICATION_SESSION)?;
        game.check(session, SESSION, "native command session mismatch")?;
        let mut kinds = HashMap::new();
        let tables =
            executable_tables::commands().map_err(|_| "native command registry unavailable")?;
        for (index, entry) in tables.kinds.iter().enumerate() {
            let class = class_hash(&entry.name);
            let category = classes::CATEGORIES
                .iter()
                .find_map(|(category, names)| names.contains(&class).then_some(*category))
                .ok_or("unclassified native command")?;
            let token = match entry.token {
                Token::Constant(value) => value,
                Token::Word(offset) => game.field(game.site(Rva(offset as usize))?, 0)?,
            };
            let kind = Kind {
                id: u32::try_from(index + 1).map_err(|_| "native command kind overflow")?,
                name: entry.name.clone(),
                category,
                token,
            };
            let address = game.site(Rva(entry.vtable as usize))?;
            if kinds
                .insert(
                    address,
                    Descriptor {
                        kind,
                        class,
                        target: entry.target,
                    },
                )
                .is_some()
            {
                return Err("duplicate native command type");
            }
        }
        if kinds.is_empty() {
            return Err("empty native command registry");
        }
        Ok(Self {
            game: Game {
                timers: game.timers.clone(),
                labels: game.labels.clone(),
                #[cfg(target_arch = "x86_64")]
                collector: game.collector.clone(),
                sharing_roster: game.sharing_roster,
                image: game.image.clone(),
                memory: game
                    .memory
                    .try_clone()
                    .map_err(|_| "native command memory unavailable")?,
                pid: game.pid,
            },
            state: clock.state,
            idler,
            application,
            session,
            start: clock.row.play_session_started_at,
            epoch,
            shared,
            kinds,
            unclassified: Descriptor {
                kind: Kind {
                    id: 0,
                    name: "Unclassified command".to_owned(),
                    token: 0,
                    category: Category::Other,
                },
                class: 0,
                target: Target::Unknown,
            },
            expected_count: None,
            pending_commands: Vec::new(),
            #[cfg(target_arch = "x86_64")]
            feed: Default::default(),
            #[cfg(target_arch = "x86_64")]
            destruction: Default::default(),
            #[cfg(target_arch = "x86_64")]
            damage: Default::default(),
        })
    }

    fn hold_hour(&mut self, at_entry: bool) {
        #[cfg(target_arch = "x86_64")]
        if let Ok(mode) = self.mode() {
            let (produced, settled, presentations) = self.feed.finish();
            let accounted = self.game.collector.accounted();
            let mut losses = self.destruction.finish();
            if let Err(reason) = accounted {
                losses.fail(reason);
                self.damage.fail(reason);
            }
            self.publish(Ok(Update::Supplemental(Box::new(losses))));
            let status = accounted.and(settled);
            if let Err(reason) = status {
                eprintln!("Native event feed at {}: {reason}", mode.hour);
            }
            let damage = Box::new(std::mem::take(&mut self.damage));
            self.publish(Ok(Update::EventBoundary {
                hour: mode.hour,
                at_entry,
                damage,
                produced,
                status,
                presentations,
            }));
        }
        #[cfg(target_arch = "x86_64")]
        self.shared.hold_hour(at_entry, &self.game.collector);
    }

    fn begin(&mut self) -> Result<()> {
        let mode = self.mode()?;
        let roster = self.roster()?;
        self.expected_count = Some(self.game.field(self.session, EXECUTED_COUNT)?);
        let mut catalog: Vec<_> = self
            .kinds
            .values()
            .map(|entry| entry.kind.clone())
            .collect();
        catalog.push(self.unclassified.kind.clone());
        catalog.sort_unstable_by_key(|kind| kind.id);
        println!(
            "Observing {} native command kinds, hourly updates, pause, speed and peace settlements",
            self.kinds.len()
        );
        self.shared
            .push(self.epoch, Update::Begin(mode, catalog, roster));
        Ok(())
    }

    fn executing(&self) -> Result<bool> {
        Ok(self.game.field::<u8>(self.session, EXECUTING)? != 0)
    }

    fn verify(&mut self) -> Option<Mode> {
        let expected = self.expected_count?;
        let result = (|| {
            let mode = self.mode()?;
            let count: u32 = self.game.field(self.session, EXECUTED_COUNT)?;
            let returning = !self.pending_commands.is_empty() && expected.wrapping_add(1) == count;
            if count != expected && !returning {
                self.expected_count = Some(count);
                return Err("native command execution counter skipped");
            }
            Ok(mode)
        })();
        match result {
            Ok(mode) => Some(mode),
            Err(reason) => {
                self.publish(Err(reason));
                None
            }
        }
    }

    fn check_campaign(&self) -> Result<()> {
        let game = &self.game;
        if game.pointer(game.site(super::CURRENT_GAME)?, 0)? != self.state
            || !game.in_game(self.state)?
            || game.pointer(game.site(super::IDLER)?, 0)? != self.idler
            || game.field::<i64>(game.site(super::SESSION_STARTED)?, 0)? != self.start
            || game.pointer(self.application, APPLICATION_SESSION)? != self.session
        {
            self.shared.campaign_ended.store(true, Ordering::Release);
            self.shared.stop.store(true, Ordering::Release);
            return Err("native command campaign changed");
        }
        Ok(())
    }

    fn mode(&self) -> Result<Mode> {
        self.check_campaign()?;
        let game = &self.game;
        let speed = game.field(self.state, super::SPEED)?;
        let hour = game.field(self.state, super::CURRENT_DATE + 8)?;
        let paused = command_inputs::idler_paused(game, self.idler);
        self.check_campaign()?;
        if !SPEEDS.contains(&speed) {
            return Err("native command speed invalid");
        }
        Ok(Mode {
            hour,
            paused: paused?,
            speed,
        })
    }

    fn roster(&self) -> Result<Vec<Actor>> {
        let game = &self.game;
        let tags = game.array(self.state, cgame_state::COUNTRY_TAGS, 32)?;
        let mut players = Vec::new();
        for player in game.players(self.state)? {
            if player.id < 0 {
                continue;
            }
            let tag = if player.country == 0 {
                Vec::new()
            } else {
                let canonical = self.canonical(player.country)?;
                let id = game.field(canonical.pointer, ccountry::ID)?;
                game.text(tags.element(id, 32).ok_or("native player tag missing")?)?
            };
            players.push(Actor {
                id: 0,
                player: player.id,
                country: player.country,
                since_qpc: 0,
                at_qpc: 0,
                name: player.name,
                tag,
            });
        }
        if players
            .windows(2)
            .any(|pair| pair[0].player == pair[1].player)
        {
            return Err("duplicate native player key");
        }
        Ok(players)
    }

    fn accept(&mut self, command: usize) -> Result<Update> {
        let mode = self.mode()?;
        let count: u32 = self.game.field(self.session, EXECUTED_COUNT)?;
        if Some(count) != self.expected_count {
            self.publish(Err("native command execution counter skipped"));
        }
        self.expected_count = Some(count);
        let header = command_inputs::header(&self.game, command)?;
        let hourly = header.vtable == self.game.site(engine_sites::linux::HOURLY_TICK_COMMAND)?;
        if hourly && self.shared.hold_next_entry.swap(false, Ordering::AcqRel) {
            self.hold_hour(true);
        }
        let descriptor = self.kinds.get(&header.vtable).unwrap_or(&self.unclassified);
        self.pending_commands.push(PendingCommand {
            roster: classes::ROSTER.contains(&descriptor.class),
            lease: super::market::events::LeaseAction::read(
                &self.game,
                self.state,
                &descriptor.kind.name,
                mode.hour,
            ),
        });
        let clock = classes::Clock::for_class(descriptor.class);
        let removed = (descriptor.class == classes::REMOVE_PLAYER)
            .then(|| self.game.field(command, REMOVE_PLAYER_KEY))
            .transpose()?;
        let capture = descriptor.kind.category.captured();
        let roster = self.roster()?;
        let country = roster
            .iter()
            .find(|actor| actor.player == header.player)
            .map(|actor| actor.country);
        let (origin, target) = if capture {
            self.origin(command, descriptor.target, country, header.player)
        } else {
            (Origin::Unresolved, None)
        };
        if hourly {
            let tick = super::market::events::Tick::read(&self.game, self.state, mode.hour);
            self.shared.push(self.epoch, Update::MarketTick(tick));
        }
        Ok(Update::Command(Accepted {
            #[cfg(target_arch = "x86_64")]
            scorch: descriptor.kind.name == "CSetScorchedStateCommand",
            #[cfg(target_arch = "x86_64")]
            controller_change: (descriptor.kind.name == "CChangeCountryControllerCommand")
                .then(|| engine_native::combat_engagement::controller_target(&self.game, command)),
            mode,
            roster,
            player: header.player,
            sequence: header.sequence,
            kind: descriptor.kind.id,
            target,
            origin,
            clock,
            removed,
            capture,
            hourly,
        }))
    }

    fn executed(&mut self) -> Result<Update> {
        let mode = self.mode()?;
        let count: u32 = self.game.field(self.session, EXECUTED_COUNT)?;
        let complete = self
            .expected_count
            .replace(count)
            .is_some_and(|old| old.wrapping_add(1) == count);
        if !complete {
            self.publish(Err("native command return counter skipped"));
        }
        let pending = self
            .pending_commands
            .pop()
            .ok_or("unpaired native command return")?;
        if let Some(action) = pending.lease {
            let result = if complete {
                action.and_then(|action| action.finish(&self.game))
            } else {
                Err("unverified native lend-lease command return")
            };
            self.publish(Ok(Update::LeaseAction(result)));
        }
        let roster = pending.roster.then(|| self.roster()).transpose()?;
        Ok(Update::Executed(mode, roster))
    }

    fn settlement(&self, conference: usize) -> Result<Box<PeaceSettlementRow>> {
        let sequence = self
            .shared
            .settlement_sequence
            .fetch_add(1, Ordering::Relaxed);
        let hour = self.mode().ok().map(|mode| mode.hour);
        self.game
            .peace_settlement(conference, sequence, hour)
            .map(Box::new)
    }

    fn publish(&mut self, update: Result<Update>) {
        if self.shared.campaign_ended.load(Ordering::Acquire) {
            return;
        }
        let update = update.unwrap_or_else(|reason| {
            self.shared.report(reason);
            Update::Lost
        });
        self.shared.push(self.epoch, update);
    }
}
