use collector_hooks::hook::Hook;
use collector_hooks::hook::Registers;
use collector_hooks::hook::Tap;
use collector_primitives::clock::qpc;
use collector_primitives::first_reason::FirstReason;
use collector_primitives::shared_lane::SharedLane;
use engine_executable::executable_tables::commands::{self, Target, Token};
use engine_native_memory::{Memory, cpdx_array::Array, memory::LiveMemory, read};
use engine_native::cgame_state;
use engine_native_air::command_inputs as native;
use replay_recording::command_packet::{
    Actor, Batch, Category, ClockAction, Control, Event, Kind, Origin, SPEEDS, Span,
};
use std::{
    borrow::Cow,
    cell::UnsafeCell,
    collections::{HashMap, HashSet},
    io,
    ops::Range,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicPtr, AtomicU64, AtomicUsize, Ordering, fence},
    },
};

mod classes;

const EVENT_ALLOCATION: &str = "command event allocation failed";
const WORLD_CONTEXT_ALLOCATION: &str = "command world context allocation failed";
const PLAYER_STORAGE_ALLOCATION: &str = "command player storage allocation failed";
const OVERLAP: &str = "command observation overlapped another";
const ADMISSION_GAP: &str = "command observer coverage interrupted";

#[derive(Clone, Copy, Default)]
struct Entry {
    order: u64,
    world: u64,
    qpc: u64,
    actor: u64,
    player: i32,
    country: u32,
    sequence: u32,
    kind: u32,
    hour: i32,
    code: u8,
    origin: u8,
    target_present: bool,
    paused: bool,
    speed: i32,
    control: u8,
}

#[derive(Clone, Copy, Default)]
struct ActorEntry {
    order: u64,
    world: u64,
    actor: u64,
    player: i32,
    country: u32,
    since_qpc: u64,
    at_qpc: u64,
    name_len: usize,
    tag_len: usize,
}

#[derive(Clone, Copy)]
pub struct WorldContext {
    pub campaign: [u8; 36],
    pub hour: i32,
    pub load_signal: i64,
    pub qpc: u64,
}

#[derive(Clone, Copy)]
enum Metadata {
    Actor(ActorEntry),
    World {
        order: u64,
        world: u64,
        context: WorldContext,
    },
}

impl Default for Metadata {
    fn default() -> Self {
        Self::Actor(ActorEntry::default())
    }
}

impl Metadata {
    fn order(&self) -> u64 {
        match self {
            Self::Actor(entry) => entry.order,
            Self::World { order, .. } => *order,
        }
    }
}

#[derive(Clone, Copy, Default)]
struct CachedPlayer {
    key: i32,
    actor: u64,
    country: u32,
    seen: bool,
    since_qpc: u64,
}

struct Descriptor {
    vtable: usize,
    id: u32,
    category: Category,
    target: Target,
    roster: bool,
    remove_player: bool,
    clock: Option<Clock>,
}

#[derive(Clone, Copy)]
struct Clock {
    control: Control,
    step: classes::Step,
}

#[derive(Clone, Copy)]
struct Claim {
    order: u64,
    actor: u64,
    player: i32,
    kind: u32,
    clock: Clock,
}

#[derive(Clone, Copy, Default)]
struct Shift {
    paused: bool,
    speed: Option<classes::Step>,
}

impl Descriptor {
    fn captured(&self) -> bool {
        !matches!(
            self.category,
            Category::System | Category::Session | Category::Automatic
        )
    }
}

struct Producer {
    world: u64,
    session: usize,
    state: usize,
    active: bool,
    hour: i32,
    paused: bool,
    speed: i32,
    pending: Option<Claim>,
    dirty: bool,
    roster: (usize, u32),
    players: Vec<CachedPlayer>,
    previous_players: Vec<CachedPlayer>,
    next_actor: u64,
    next_order: u64,
}

struct Live {
    base: usize,
    capture: u64,
    sample_roster: unsafe fn(&LiveMemory, usize),
    kinds: Vec<Descriptor>,
    catalog: Vec<Kind>,
    inputs: native::Inputs,
    events: UnsafeCell<SharedLane<Entry>>,
    metadata: UnsafeCell<SharedLane<Metadata>>,
    producer: UnsafeCell<Producer>,
    occupied: AtomicBool,
    version: AtomicU64,
    closed_qpc: AtomicU64,
    closed_order: AtomicU64,
    closed_world: AtomicU64,
    failed: AtomicU64,
    failed_qpc: AtomicU64,
    coverage_uncertain: AtomicBool,
    coverage_uncertain_until: AtomicU64,
    transition_epoch: AtomicU64,
    first_failure: FirstReason,
    capacity_demand: AtomicUsize,
    name_demand: AtomicUsize,
}

unsafe impl Sync for Live {}
unsafe impl Send for Live {}

static LIVE: AtomicPtr<Live> = AtomicPtr::new(std::ptr::null_mut());
static STORE: Mutex<Option<Box<Live>>> = Mutex::new(None);
static ENABLED: AtomicBool = AtomicBool::new(false);
static ACTIVE: AtomicUsize = AtomicUsize::new(0);

impl Live {
    fn new(
        memory: &impl Memory,
        base: usize,
        sample_roster: unsafe fn(&LiveMemory, usize),
    ) -> io::Result<Self> {
        let tables = engine_executable::executable_tables::commands()?;
        let mut kinds = engine_allocation::vec(tables.kinds.len())?;
        let mut catalog = engine_allocation::vec(tables.kinds.len())?;
        engine_allocation::reserve(&mut catalog, 1)?;
        catalog.push(Kind {
            id: 0,
            token: 0,
            name: engine_allocation::string("Unclassified command")?,
            category: Category::Other,
        });
        let mut known = engine_allocation::vec(
            classes::CATEGORIES
                .iter()
                .map(|(_, names)| names.len())
                .sum(),
        )?;
        for &(category, names) in &classes::CATEGORIES {
            known.extend(names.iter().map(|&name| (name, category, false)));
        }
        known.sort_unstable_by_key(|&(name, ..)| name);
        if known.windows(2).any(|pair| pair[0].0 == pair[1].0) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "player command classes repeat",
            ));
        }
        for (index, native) in tables.kinds.iter().enumerate() {
            let id = u32::try_from(index + 1).map_err(|_| io::ErrorKind::InvalidData)?;
            let name = commands::class_hash(&native.name);
            let class = known
                .binary_search_by_key(&name, |&(name, ..)| name)
                .map_err(|_| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("player command kind unsupported: {}", native.name),
                    )
                })?;
            known[class].2 = true;
            let category = known[class].1;
            if category.counted() && matches!(native.target, Target::Unknown) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("player command ownership unsupported: {}", native.name),
                ));
            }
            kinds.push(Descriptor {
                vtable: base + native.vtable as usize,
                id,
                category,
                target: native.target,
                roster: classes::ROSTER.contains(&name),
                remove_player: name == classes::REMOVE_PLAYER,
                clock: classes::CLOCK
                    .iter()
                    .find(|&&(class, ..)| class == name)
                    .map(|&(_, control, step)| Clock { control, step }),
            });
            let token = match native.token {
                Token::Constant(value) => value,
                Token::Word(offset) => {
                    read(memory, base + offset as usize).ok_or(io::ErrorKind::InvalidData)?
                }
            };
            catalog.push(Kind {
                id,
                token,
                name: engine_allocation::string(&native.name)?,
                category,
            });
        }
        if known.iter().any(|&(.., used)| !used) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "player command classes name kinds this executable lacks",
            ));
        }
        let state = engine_sites::at(base, cgame_state::SINGLETON_RVA)
            .and_then(|at| read::<u64>(memory, at))
            .unwrap_or(0) as usize;
        let roster = Array::read(
            memory,
            state.saturating_add(cgame_state::PLAYER_RECORDS),
            engine_native_parts::chuman_layout::STRIDE,
        );
        let count = roster.map_or(0, |array| array.count as usize);
        let slots = count
            .max(1)
            .checked_mul(2)
            .and_then(usize::checked_next_power_of_two)
            .ok_or_else(engine_allocation::oom)?;
        let mut names = 0;
        if let Some(roster) = roster {
            for index in 0..roster.count {
                let at = roster
                    .element(index, engine_native_parts::chuman_layout::STRIDE)
                    .ok_or(io::ErrorKind::InvalidData)?;
                if let Ok(player) = native::player_at(memory, base, at) {
                    let tag = native::country_tag(memory, base, state, player.country)
                        .map_err(io::Error::other)?;
                    names = names.max(
                        player
                            .name
                            .map_or(0, |name| name.len)
                            .checked_add(tag.map_or(0, |tag| tag.len))
                            .ok_or_else(engine_allocation::oom)?,
                    );
                }
            }
        }
        let mut players = engine_allocation::vec(slots)?;
        players.resize(slots, CachedPlayer::default());
        let events = SharedLane::new(16 * 1024, 0)?;
        let actors = SharedLane::new(
            slots.checked_mul(2).ok_or_else(engine_allocation::oom)?,
            names.max(64),
        )?;
        Ok(Self {
            base,
            capture: u64::try_from(qpc())
                .ok()
                .filter(|&time| time != 0)
                .ok_or(io::ErrorKind::InvalidData)?,
            sample_roster,
            kinds,
            catalog,
            inputs: native::Inputs::new(memory, base)?,
            events: UnsafeCell::new(events),
            metadata: UnsafeCell::new(actors),
            producer: UnsafeCell::new(Producer {
                world: 0,
                session: 0,
                state: 0,
                active: false,
                hour: 0,
                paused: false,
                speed: 0,
                pending: None,
                dirty: true,
                roster: (0, 0),
                previous_players: engine_allocation::copy_vec(&players)?,
                players,
                next_actor: 1,
                next_order: 1,
            }),
            occupied: AtomicBool::new(false),
            version: AtomicU64::new(0),
            closed_qpc: AtomicU64::new(0),
            closed_order: AtomicU64::new(0),
            closed_world: AtomicU64::new(0),
            failed: AtomicU64::new(0),
            failed_qpc: AtomicU64::new(0),
            coverage_uncertain: AtomicBool::new(false),
            coverage_uncertain_until: AtomicU64::new(0),
            transition_epoch: AtomicU64::new(0),
            first_failure: FirstReason::new(),
            capacity_demand: AtomicUsize::new(slots),
            name_demand: AtomicUsize::new(names),
        })
    }

    fn events(&self) -> &SharedLane<Entry> {
        unsafe { &*self.events.get() }
    }
    fn metadata(&self) -> &SharedLane<Metadata> {
        unsafe { &*self.metadata.get() }
    }

    fn grow(&self) -> (bool, bool) {
        let events = self.events();
        let event_capacity = events.required_entries().max(events.len());
        let next_events = (event_capacity > events.len())
            .then(|| engine_allocation::advisory(|| SharedLane::new(event_capacity, 0)).ok())
            .flatten();
        let actors = self.metadata();
        let actor_capacity = self
            .capacity_demand
            .load(Ordering::Relaxed)
            .max(1)
            .checked_next_power_of_two()
            .and_then(|slots| slots.checked_mul(2))
            .map(|slots| actors.required_entries().max(actors.len()).max(slots));
        let stride = self
            .name_demand
            .load(Ordering::Relaxed)
            .max(actors.stride());
        let next_actors = actor_capacity
            .filter(|&capacity| capacity > actors.len() || stride > actors.stride())
            .and_then(|capacity| {
                engine_allocation::advisory(|| SharedLane::new(capacity, stride)).ok()
            });
        if next_events.is_none() && next_actors.is_none() {
            return (false, false);
        }
        if self
            .occupied
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            return (false, false);
        }
        self.version.fetch_add(1, Ordering::AcqRel);
        let mut retired_events = None;
        let mut retired_actors = None;
        let mut changed = (false, false);
        if self.events().is_drained() && self.metadata().is_drained() {
            if let Some(next) = next_events {
                retired_events = Some(unsafe { std::mem::replace(&mut *self.events.get(), next) });
                changed.0 = true;
            }
            if let Some(next) = next_actors {
                retired_actors =
                    Some(unsafe { std::mem::replace(&mut *self.metadata.get(), next) });
                changed.1 = true;
            }
            unsafe { (*self.producer.get()).dirty = true };
        }
        self.version.fetch_add(1, Ordering::Release);
        self.occupied.store(false, Ordering::Release);
        drop((retired_events, retired_actors));
        changed
    }

    fn fail(&self, reason: &'static str) {
        self.first_failure.record(reason);
        self.failed_qpc
            .fetch_max(qpc().max(0) as u64, Ordering::Relaxed);
        self.failed.fetch_add(1, Ordering::Release);
    }

    fn status(&self) -> impl serde::Serialize + use<> {
        collector_status::status::status!({
            "lost": self.failed.load(Ordering::Acquire),
            "first_loss": self.first_failure.get(),
        })
    }

    fn publish(&self, entry: Entry) -> Result<(), &'static str> {
        let slot = self.events().reserve().ok_or(EVENT_ALLOCATION)?;
        slot.publish(entry);
        Ok(())
    }

    fn grow_players(&self, producer: &mut Producer, players: usize) -> Result<(), &'static str> {
        let slots = players
            .checked_mul(2)
            .and_then(usize::checked_next_power_of_two)
            .ok_or(PLAYER_STORAGE_ALLOCATION)?;
        let (mut next, previous) = engine_allocation::advisory(|| {
            Ok::<_, io::Error>((
                engine_allocation::default_vec::<CachedPlayer>(slots)?,
                engine_allocation::default_vec::<CachedPlayer>(slots)?,
            ))
        })
        .map_err(|_| PLAYER_STORAGE_ALLOCATION)?;
        for &player in &producer.players {
            if player.actor == 0 || !player.seen {
                continue;
            }
            let mut index = hash(player.key as u32 as u64, slots);
            while next[index].actor != 0 {
                index = (index + 1) & (slots - 1);
            }
            next[index] = player;
        }
        producer.players = next;
        producer.previous_players = previous;
        Ok(())
    }

    fn roster(
        &self,
        memory: &impl Memory,
        producer: &mut Producer,
        order: u64,
        time: u64,
    ) -> Result<(), &'static str> {
        let rows = Array::read(
            memory,
            producer.state + cgame_state::PLAYER_RECORDS,
            engine_native_parts::chuman_layout::STRIDE,
        )
        .ok_or("command roster invalid")?;
        if !producer.dirty && producer.roster == (rows.data, rows.count) {
            return Ok(());
        }
        self.capacity_demand
            .fetch_max(rows.count as usize * 2, Ordering::Relaxed);
        if rows.count as usize > producer.players.len() / 2 {
            self.grow_players(producer, rows.count as usize)?;
        }
        producer.previous_players.fill(CachedPlayer::default());
        for index in 0..rows.count {
            let pointer = rows
                .element(index, engine_native_parts::chuman_layout::STRIDE)
                .ok_or("command player offset overflow")?;
            let player = native::player_at(memory, self.base, pointer)?;
            let key = player.key;
            if key < 0 {
                continue;
            }
            let mut previous = hash(key as u32 as u64, producer.players.len());
            let mut previous_actor = 0;
            let mut since = time;
            for _ in 0..producer.players.len() {
                let slot = producer.players[previous];
                if slot.actor == 0 {
                    break;
                }
                if slot.key == key {
                    if slot.seen {
                        previous_actor = slot.actor;
                        since = slot.since_qpc;
                    }
                    break;
                }
                previous = (previous + 1) & (producer.players.len() - 1);
            }
            let mut index = hash(key as u32 as u64, producer.previous_players.len());
            for _ in 0..producer.previous_players.len() {
                let slot = &mut producer.previous_players[index];
                if slot.actor == 0 || slot.key == key {
                    if slot.seen {
                        return Err("duplicate command player key");
                    }
                    let actor = if previous_actor == 0 {
                        let id = producer.next_actor;
                        producer.next_actor = id
                            .checked_add(1)
                            .ok_or("command actor sequence exhausted")?;
                        id
                    } else {
                        previous_actor
                    };
                    let text_len = player.name.map_or(0, |name| name.len);
                    let tag =
                        native::country_tag(memory, self.base, producer.state, player.country)?;
                    let needed = text_len
                        .checked_add(tag.map_or(0, |tag| tag.len))
                        .ok_or("command country tag length overflow")?;
                    self.name_demand.fetch_max(needed, Ordering::Relaxed);
                    let mut reservation = self
                        .metadata()
                        .reserve_bytes(needed)
                        .ok_or("command player allocation failed")?;
                    let bytes =
                        unsafe { std::slice::from_raw_parts_mut(reservation.bytes(), needed) };
                    if let Some(name) = player.name {
                        name.copy(memory, &mut bytes[..text_len])?;
                    }
                    if let Some(tag) = tag {
                        tag.copy(memory, &mut bytes[text_len..])?;
                    }
                    reservation.publish(Metadata::Actor(ActorEntry {
                        order,
                        world: producer.world,
                        actor,
                        player: key,
                        country: player.country,
                        since_qpc: since,
                        at_qpc: time,
                        name_len: text_len,
                        tag_len: tag.map_or(0, |tag| tag.len),
                    }));
                    *slot = CachedPlayer {
                        key,
                        actor,
                        country: player.country,
                        seen: true,
                        since_qpc: since,
                    };
                    break;
                }
                index = (index + 1) & (producer.previous_players.len() - 1);
            }
        }
        for old in &producer.players {
            if old.actor == 0 || !old.seen {
                continue;
            }
            let mut index = hash(old.key as u32 as u64, producer.previous_players.len());
            let mut retained = false;
            for _ in 0..producer.previous_players.len() {
                let current = producer.previous_players[index];
                if current.actor == 0 {
                    break;
                }
                if current.key == old.key {
                    retained = current.actor == old.actor;
                    break;
                }
                index = (index + 1) & (producer.previous_players.len() - 1);
            }
            if !retained {
                self.publish(Entry {
                    order,
                    world: producer.world,
                    qpc: time,
                    actor: old.actor,
                    code: 3,
                    ..Entry::default()
                })?;
            }
        }
        self.publish(Entry {
            order,
            world: producer.world,
            qpc: time,
            code: 4,
            ..Entry::default()
        })?;
        std::mem::swap(&mut producer.players, &mut producer.previous_players);
        producer.roster = (rows.data, rows.count);
        producer.dirty = false;
        Ok(())
    }

    fn mode(
        &self,
        memory: &impl Memory,
        producer: &mut Producer,
        world: u64,
        session: usize,
        time: u64,
        order: u64,
    ) -> Result<Shift, &'static str> {
        let paused = if world == 0 {
            None
        } else if let Some(paused) = native::paused(memory, self.base)? {
            let state = read::<i32>(
                memory,
                session
                    .checked_add(native::SESSION_STATE)
                    .ok_or("command session overflow")?,
            )
            .ok_or("command session state unreadable")?;
            matches!(state, 2 | 11 | 12).then_some(paused)
        } else {
            None
        };
        let active = paused.is_some();
        if producer.active && (!active || producer.world != world || producer.session != session) {
            for player in &producer.players {
                if player.actor != 0 && player.seen {
                    self.publish(Entry {
                        order,
                        world: producer.world,
                        qpc: time,
                        actor: player.actor,
                        code: 3,
                        ..Entry::default()
                    })?;
                }
            }
            producer.active = false;
            producer.dirty = true;
            self.publish(Entry {
                order,
                world: producer.world,
                qpc: time,
                code: 2,
                ..Entry::default()
            })?;
        }
        if let Some(paused) = paused {
            if producer.active {
                let hour = read(memory, producer.state + cgame_state::CURRENT_HOUR)
                    .ok_or("command hour unreadable")?;
                let speed = speed(memory, producer.state)?;
                let shift = Shift {
                    paused: paused != producer.paused,
                    speed: (speed != producer.speed).then_some(if speed > producer.speed {
                        classes::Step::Up
                    } else {
                        classes::Step::Down
                    }),
                };
                if hour != producer.hour || shift.paused || shift.speed.is_some() {
                    self.publish(Entry {
                        order,
                        world,
                        qpc: time,
                        hour,
                        paused,
                        speed,
                        code: 5,
                        ..Entry::default()
                    })?;
                    producer.hour = hour;
                    producer.paused = paused;
                    producer.speed = speed;
                }
                return Ok(shift);
            }
            let state = engine_sites::at(self.base, cgame_state::SINGLETON_RVA)
                .and_then(|at| read::<u64>(memory, at))
                .filter(|&pointer| pointer != 0)
                .ok_or("command world unreadable")? as usize;
            let campaign = engine_native_memory::msvc_string::read_text::<36>(
                memory,
                state + cgame_state::CAMPAIGN_ID,
            )
            .filter(|text| text.len == 36)
            .ok_or("command campaign identity unreadable")?;
            let context = WorldContext {
                campaign: campaign.bytes,
                hour: read(memory, state + cgame_state::CURRENT_HOUR)
                    .ok_or("command phase hour unreadable")?,
                load_signal: engine_sites::at(self.base, cgame_state::PLAY_SESSION_STARTED_AT_RVA)
                    .and_then(|at| read(memory, at))
                    .ok_or("command phase load signal unreadable")?,
                qpc: time,
            };
            let speed = speed(memory, state)?;
            let metadata = self.metadata().reserve().ok_or(WORLD_CONTEXT_ALLOCATION)?;
            let event = self.events().reserve().ok_or(EVENT_ALLOCATION)?;
            metadata.publish(Metadata::World {
                order,
                world,
                context,
            });
            event.publish(Entry {
                order,
                world,
                qpc: time,
                code: 1,
                hour: context.hour,
                paused,
                speed,
                ..Entry::default()
            });
            producer.players.fill(CachedPlayer::default());
            producer.previous_players.fill(CachedPlayer::default());
            producer.dirty = true;
            producer.world = world;
            producer.session = session;
            producer.state = state;
            producer.hour = context.hour;
            producer.paused = paused;
            producer.speed = speed;
            producer.pending = None;
            producer.active = true;
        }
        Ok(Shift::default())
    }

    fn claim(
        &self,
        producer: &mut Producer,
        shift: Shift,
        command: Option<Claim>,
        order: u64,
        time: u64,
    ) -> Result<(), &'static str> {
        let pending = producer
            .pending
            .take()
            .filter(|claim| claim.order.checked_add(1) == Some(order));
        let mut spent = false;
        for (control, change) in [
            (Control::Pause, shift.paused.then_some(classes::Step::Any)),
            (Control::Speed, shift.speed),
        ] {
            let Some(change) = change else {
                continue;
            };
            let fits = |claim: Option<Claim>| {
                claim.filter(|claim| {
                    claim.clock.control == control && claim.clock.step.fits(change)
                })
            };
            spent |= fits(command).is_some();
            let ((Some(by), None) | (None, Some(by))) = (fits(pending), fits(command)) else {
                continue;
            };
            self.publish(Entry {
                order,
                world: producer.world,
                qpc: time,
                actor: by.actor,
                player: by.player,
                kind: by.kind,
                control: control as u8,
                code: 6,
                ..Entry::default()
            })?;
        }
        producer.pending = command.filter(|_| !spent);
        Ok(())
    }

    fn observe(&self, registers: &Registers, site: usize) -> Result<(), &'static str> {
        let memory = unsafe { LiveMemory::new() };
        let time = u64::try_from(qpc()).map_err(|_| "command clock negative")?;
        let world = collector_lifetime::world_lifetime::observed_generation().unwrap_or(0);
        self.observe_at(&memory, registers, site, world, time, |state| {
            // SAFETY: The installed command callback uses this session's live shared roster.
            unsafe { (self.sample_roster)(&memory, state) }
        })
    }

    fn kind(&self, vtable: usize) -> Option<&Descriptor> {
        self.kinds
            .binary_search_by_key(&vtable, |kind| kind.vtable)
            .ok()
            .map(|index| &self.kinds[index])
    }

    fn observe_at(
        &self,
        memory: &impl Memory,
        registers: &Registers,
        site: usize,
        world: u64,
        time: u64,
        sample_roster: impl FnOnce(usize),
    ) -> Result<(), &'static str> {
        let producer = unsafe { &mut *self.producer.get() };
        let order = producer.next_order;
        producer.next_order = order
            .checked_add(1)
            .ok_or("command observation sequence exhausted")?;
        let session = match site {
            0 => registers.rcx,
            1 => registers.r14,
            2 => registers.rsi,
            _ if producer.active => producer.session,
            _ => return Ok(()),
        };
        let shift = self.mode(memory, producer, world, session, time, order)?;
        let mut clock = None;
        let command = match site {
            1 => Some(
                read::<u64>(memory, registers.rsi).ok_or("accepted command pointer unreadable")?
                    as usize,
            ),
            2 => Some(registers.rdi),
            _ => None,
        };
        if !producer.active
            && let Some(command) = command
        {
            let vtable = read::<u64>(memory, command).ok_or("command envelope unreadable")?;
            let vtable = usize::try_from(vtable).map_err(|_| "command vtable overflow")?;
            if self.kind(vtable).is_none_or(Descriptor::captured) {
                return Err("command accepted before the game is in play");
            }
        }
        if producer.active {
            sample_roster(producer.state);
            if site == 0 {
                self.roster(memory, producer, order, time)?;
            } else if let Some(command) = command {
                let header = native::header(memory, command)?;
                let kind = self.kind(header.vtable);
                if kind.is_some_and(|kind| kind.roster) {
                    producer.dirty = true;
                }
                if kind.is_some_and(|kind| kind.remove_player) {
                    let removed = read::<i32>(memory, command + native::REMOVED_PLAYER_KEY)
                        .ok_or("removed player key unreadable")?;
                    for player in &mut producer.players {
                        if player.actor != 0 && player.key == removed && player.seen {
                            self.publish(Entry {
                                order,
                                world: producer.world,
                                qpc: time,
                                actor: player.actor,
                                code: 3,
                                ..Entry::default()
                            })?;
                            player.seen = false;
                            break;
                        }
                    }
                }
                if let Some(kind) = kind
                    && let Some(control) = kind.clock
                {
                    let roster_ready = match self.roster(memory, producer, order, time) {
                        Ok(()) => true,
                        Err(reason) => {
                            self.fail(reason);
                            false
                        }
                    };
                    let found = cached(&producer.players, header.player, roster_ready);
                    clock = Some(Claim {
                        order,
                        actor: found.actor,
                        player: header.player,
                        kind: kind.id,
                        clock: control,
                    });
                }
                if kind.is_none_or(Descriptor::captured) {
                    let roster_ready = match self.roster(memory, producer, order, time) {
                        Ok(()) => true,
                        Err(reason) => {
                            self.fail(reason);
                            false
                        }
                    };
                    let found = cached(&producer.players, header.player, roster_ready);
                    let resolution = native::target(
                        memory,
                        self.base,
                        producer.state,
                        &self.inputs,
                        command,
                        kind.map_or(Target::Unknown, |kind| kind.target),
                        header.player,
                        found.country,
                    )
                    .unwrap_or(native::Resolution::Unknown);
                    let target = if let native::Resolution::Country(country) = resolution {
                        Some(country)
                    } else {
                        None
                    };
                    let origin = match resolution {
                        native::Resolution::Country(country) => {
                            match native::autonomous(memory, self.base, producer.state, country) {
                                Ok(true) => Origin::AutonomousCountry,
                                Ok(false)
                                    if found.actor != 0
                                        && native::manual_country(
                                            memory,
                                            self.base,
                                            producer.state,
                                            country,
                                            found.country,
                                        )
                                        .unwrap_or(false) =>
                                {
                                    Origin::PlayerOrder
                                }
                                _ => Origin::Unresolved,
                            }
                        }
                        native::Resolution::Automatic => Origin::AutonomousCountry,
                        native::Resolution::Unknown => Origin::Unresolved,
                    };
                    if origin != Origin::AutonomousCountry {
                        self.publish(Entry {
                            order,
                            world: producer.world,
                            qpc: time,
                            actor: found.actor,
                            player: header.player,
                            country: target.unwrap_or(0),
                            sequence: header.sequence,
                            kind: kind.map_or(0, |kind| kind.id),
                            hour: producer.hour,
                            paused: producer.paused,
                            origin: origin as u8,
                            target_present: target.is_some(),
                            ..Entry::default()
                        })?;
                    }
                }
            }
            self.claim(producer, shift, clock, order, time)?;
        } else {
            producer.pending = None;
        }
        self.closed_qpc.store(time, Ordering::Relaxed);
        self.closed_order.store(order, Ordering::Relaxed);
        self.closed_world.store(
            if producer.active { producer.world } else { 0 },
            Ordering::Relaxed,
        );
        Ok(())
    }
}

fn hash(key: u64, slots: usize) -> usize {
    collector_primitives::table_hash::slot(key, slots)
}

fn cached(players: &[CachedPlayer], key: i32, roster_ready: bool) -> CachedPlayer {
    let mut index = hash(key as u32 as u64, players.len());
    for _ in 0..players.len() {
        let player = players[index];
        if player.actor == 0 {
            break;
        }
        if player.key == key {
            return if roster_ready && player.seen {
                player
            } else {
                CachedPlayer::default()
            };
        }
        index = (index + 1) & (players.len() - 1);
    }
    CachedPlayer::default()
}

fn speed(memory: &impl Memory, state: usize) -> Result<i32, &'static str> {
    read::<i32>(
        memory,
        state
            .checked_add(cgame_state::SPEED)
            .ok_or("command game speed unreadable")?,
    )
    .ok_or("command game speed unreadable")
    .and_then(|speed| {
        SPEEDS
            .contains(&speed)
            .then_some(speed)
            .ok_or("command game speed out of range")
    })
}

unsafe extern "system-unwind" fn observe(registers: &Registers, site: usize) {
    let _timing =
        collector_timing::hook_timing::enter(collector_timing::hook_timing::Family::PlayerCommands);
    ACTIVE.fetch_add(1, Ordering::SeqCst);
    struct Call;
    impl Drop for Call {
        fn drop(&mut self) {
            ACTIVE.fetch_sub(1, Ordering::SeqCst);
        }
    }
    let _call = Call;
    if !ENABLED.load(Ordering::Acquire) || collector_memory::terminal::failed() {
        return;
    }
    let pointer = LIVE.load(Ordering::Acquire);
    if pointer.is_null() {
        return;
    }
    let live = unsafe { &*pointer };
    if live
        .occupied
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        live.fail(OVERLAP);
        return;
    }
    struct Writer<'a>(&'a Live);
    impl Drop for Writer<'_> {
        fn drop(&mut self) {
            self.0.version.fetch_add(1, Ordering::Release);
            self.0.occupied.store(false, Ordering::Release);
        }
    }
    live.version.fetch_add(1, Ordering::AcqRel);
    let _writer = Writer(live);
    if let Err(reason) = live.observe(registers, site) {
        live.fail(reason);
        let producer = unsafe { &mut *live.producer.get() };
        live.closed_qpc
            .store(qpc().max(0) as u64, Ordering::Relaxed);
        live.closed_order
            .store(producer.next_order.saturating_sub(1), Ordering::Relaxed);
        live.closed_world.store(
            if producer.active { producer.world } else { 0 },
            Ordering::Relaxed,
        );
    }
}

pub fn active() -> usize {
    ACTIVE.load(Ordering::SeqCst)
}

pub fn status() -> impl serde::Serialize {
    let store = STORE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    store.as_ref().map(|live| live.status())
}

/// # Safety
/// Only the originating spool may query the live command store. It must finish the query before the
/// runtime releases the installation's store at detach.
pub unsafe fn urgent() -> bool {
    let pointer = LIVE.load(Ordering::Acquire);
    if pointer.is_null() {
        return false;
    }
    let live = unsafe { &*pointer };
    live.events().pending() >= live.events().len() * 3 / 4
        || live.metadata().pending() >= live.metadata().len() * 3 / 4
}

pub struct Drained {
    pub capture: u64,
    pub world: u64,
    pub from: u64,
    pub to: u64,
    pub lost: u64,
    pub context: Option<WorldContext>,
    pub batch: Batch,
}

#[derive(Default)]
pub struct Drain {
    events: Vec<(u64, u64)>,
    actors: Vec<(u64, u64)>,
    committed: Vec<(u64, u64)>,
    windows: HashMap<u64, Option<Span>>,
    failure: u64,
    loss_until: u64,
    last_qpc: u64,
    last_world: u64,
    known_actors: HashMap<(u64, u64), Actor>,
    retired: HashSet<(u64, u64)>,
    contexts: HashMap<u64, WorldContext>,
}

fn copy_actor(entry: ActorEntry, bytes: &[u8]) -> io::Result<Actor> {
    let name_end = entry.name_len;
    let tag_end = name_end + entry.tag_len;
    Ok(Actor {
        id: entry.actor,
        player: entry.player,
        country: entry.country,
        since_qpc: entry.since_qpc,
        at_qpc: entry.at_qpc,
        name: engine_allocation::copy_vec(&bytes[..name_end])?,
        tag: engine_allocation::copy_vec(&bytes[name_end..tag_end])?,
    })
}

fn group_for<'a>(
    groups: &'a mut Vec<Drained>,
    index: &mut HashMap<u64, usize>,
    world: u64,
    from: u64,
    to: u64,
    capture: u64,
) -> io::Result<&'a mut Drained> {
    if let Some(&slot) = index.get(&world) {
        return Ok(&mut groups[slot]);
    }
    engine_allocation::reserve(groups, 1)?;
    engine_allocation::reserve_map(index, 1)?;
    let slot = groups.len();
    groups.push(Drained {
        capture,
        world,
        from,
        to,
        lost: 0,
        context: None,
        batch: Batch::default(),
    });
    index.insert(world, slot);
    Ok(&mut groups[slot])
}

impl Drain {
    /// # Safety
    /// Only the originating installation's spool consumer may drain these lanes. Keep that
    /// installation live, and use a final drain only after command callbacks are quiet.
    pub unsafe fn take(&mut self, final_drain: bool) -> io::Result<Vec<Drained>> {
        let mut out = Vec::new();
        // SAFETY: The caller holds the same installation and final-drain guarantees.
        unsafe { self.take_into(final_drain, &mut out) }?;
        Ok(out)
    }

    /// # Safety
    /// Only the originating installation's spool consumer may drain these lanes. Keep that
    /// installation live, and use a final drain only after command callbacks are quiet.
    pub unsafe fn take_into(
        &mut self,
        final_drain: bool,
        out: &mut Vec<Drained>,
    ) -> io::Result<()> {
        let pointer = LIVE.load(Ordering::Acquire);
        if pointer.is_null() {
            return Ok(());
        }
        let live = unsafe { &*pointer };
        self.take_live_into(live, final_drain, out)
    }


    fn take_live_into(
        &mut self,
        live: &Live,
        final_drain: bool,
        out: &mut Vec<Drained>,
    ) -> io::Result<()> {
        let transition = live.transition_epoch.load(Ordering::Acquire);
        if transition & 1 != 0 {
            return if final_drain {
                Err(io::Error::other(
                    "command observer transition is still pending at final drain",
                ))
            } else {
                Ok(())
            };
        }
        let version = live.version.load(Ordering::Acquire);
        if version & 1 != 0 {
            return if final_drain {
                Err(io::Error::other(
                    "command observer is still active at final drain",
                ))
            } else {
                Ok(())
            };
        }
        let (time, order, world) = (
            live.closed_qpc.load(Ordering::Relaxed),
            live.closed_order.load(Ordering::Relaxed),
            live.closed_world.load(Ordering::Relaxed),
        );
        fence(Ordering::Acquire);
        if version != live.version.load(Ordering::Relaxed) {
            return if final_drain {
                Err(io::Error::other(
                    "command observer changed during final drain",
                ))
            } else {
                Ok(())
            };
        }
        let failed = live.failed.load(Ordering::Acquire);
        let failed_qpc = live.failed_qpc.load(Ordering::Relaxed);
        let uncertain = live.coverage_uncertain.load(Ordering::Acquire);
        let uncertain_until = live.coverage_uncertain_until.load(Ordering::Acquire);
        fence(Ordering::Acquire);
        if transition != live.transition_epoch.load(Ordering::Relaxed) {
            return if final_drain {
                Err(io::Error::other(
                    "command observer transition changed during final drain",
                ))
            } else {
                Ok(())
            };
        }
        if time == 0 {
            return Ok(());
        }
        live.events()
            .published_into(&mut self.events, |entry| entry.order)
            .map_err(|_| io::Error::from(io::ErrorKind::OutOfMemory))?;
        live.metadata()
            .published_into(&mut self.actors, Metadata::order)
            .map_err(|_| io::Error::from(io::ErrorKind::OutOfMemory))?;
        self.committed.clear();
        for &(_, index) in &self.events {
            let (entry, _) = live.events().record(index);
            if entry.order <= order && entry.code == 4 {
                engine_allocation::reserve(&mut self.committed, 1)?;
                self.committed.push((entry.world, entry.order));
            }
        }
        self.committed.sort_unstable();
        self.committed.dedup();
        let mut groups = Vec::new();
        let mut group_index = HashMap::new();
        let mut staged_contexts = HashMap::new();
        let mut staged_actors: Vec<(u64, Actor)> = Vec::new();
        let mut staged_known = HashMap::new();
        let mut staged_windows = HashMap::new();
        let mut staged_retired = HashSet::new();
        for &(_, index) in &self.actors {
            let (entry, bytes) = live.metadata().record(index);
            if entry.order() > order {
                continue;
            }
            let entry = match entry {
                Metadata::World {
                    order: world_order,
                    world,
                    context,
                } => {
                    if !self.contexts.contains_key(&world) && !staged_contexts.contains_key(&world) {
                        let start = self
                            .events
                            .partition_point(|&(entry_order, _)| entry_order < world_order);
                        if self.events[start..]
                            .iter()
                            .take_while(|&&(entry_order, _)| entry_order == world_order)
                            .any(|&(_, event_index)| {
                                let (entry, _) = live.events().record(event_index);
                                entry.world == world && entry.code == 1
                            })
                        {
                            engine_allocation::reserve_map(&mut staged_contexts, 1)?;
                            staged_contexts.insert(world, context);
                        }
                    }
                    continue;
                }
                Metadata::Actor(entry) => entry,
            };
            if self
                .committed
                .binary_search(&(entry.world, entry.order))
                .is_err()
            {
                continue;
            }
            let key = (entry.world, entry.actor);
            let existing = staged_known
                .get(&key)
                .map(|&slot: &usize| &staged_actors[slot].1)
                .or_else(|| self.known_actors.get(&key));
            if existing.is_some_and(|old| {
                old.player == entry.player
                    && old.country == entry.country
                    && old.since_qpc == entry.since_qpc
                    && old.name == bytes[..entry.name_len]
                    && old.tag == bytes[entry.name_len..entry.name_len + entry.tag_len]
            }) {
                continue;
            }
            let batch_actor = copy_actor(entry, bytes)?;
            let known_actor = copy_actor(entry, bytes)?;
            let group = group_for(
                &mut groups,
                &mut group_index,
                entry.world,
                self.last_qpc.min(time),
                time,
                live.capture,
            )?;
            engine_allocation::reserve(&mut group.batch.actors, 1)?;
            engine_allocation::reserve(&mut staged_actors, 1)?;
            let slot = staged_actors.len();
            if let Some(existing_slot) = staged_known.get_mut(&key) {
                *existing_slot = slot;
            } else {
                engine_allocation::reserve_map(&mut staged_known, 1)?;
                staged_known.insert(key, slot);
            }
            staged_actors.push((entry.world, known_actor));
            group.batch.actors.push(batch_actor);
        }
        for &(_, index) in &self.events {
            let (entry, _) = live.events().record(index);
            if entry.order > order {
                continue;
            }
            let from = if self.last_qpc == 0 {
                entry.qpc
            } else {
                self.last_qpc
            };
            let group = group_for(
                &mut groups,
                &mut group_index,
                entry.world,
                from,
                time,
                live.capture,
            )?;
            match entry.code {
                4 => {}
                3 => {
                    let key = (entry.world, entry.actor);
                    if !self.retired.contains(&key) && !staged_retired.contains(&key) {
                        engine_allocation::reserve_set(&mut staged_retired, 1)?;
                        engine_allocation::reserve(&mut group.batch.departures, 1)?;
                        staged_retired.insert(key);
                        group.batch.departures.push((entry.actor, entry.qpc));
                    }
                }
                1 | 2 | 5 => {
                    let next = (entry.code != 2).then_some(Span {
                        from_qpc: entry.qpc,
                        to_qpc: entry.qpc,
                        complete: true,
                        hour: entry.hour,
                        paused: entry.paused,
                        speed: Some(entry.speed),
                    });
                    let previous = match staged_windows.get_mut(&entry.world) {
                        Some(slot) => std::mem::replace(slot, next),
                        None => {
                            engine_allocation::reserve_map(&mut staged_windows, 1)?;
                            let previous = self.windows.get(&entry.world).copied().flatten();
                            staged_windows.insert(entry.world, next);
                            previous
                        }
                    };
                    if let Some(previous) = previous {
                        engine_allocation::reserve(&mut group.batch.spans, 1)?;
                        group.batch.spans.push(Span {
                            from_qpc: previous.from_qpc.max(group.from),
                            to_qpc: entry.qpc,
                            ..previous
                        });
                    }
                }
                6 => {
                    engine_allocation::reserve(&mut group.batch.clock, 1)?;
                    group.batch.clock.push(ClockAction {
                        qpc: entry.qpc,
                        control: if entry.control == Control::Speed as u8 {
                            Control::Speed
                        } else {
                            Control::Pause
                        },
                        actor: entry.actor,
                        player: entry.player,
                        kind: entry.kind,
                    });
                }
                _ => {
                    engine_allocation::reserve(&mut group.batch.events, 1)?;
                    group.batch.events.push(Event {
                        qpc: entry.qpc,
                        hour: entry.hour,
                        actor: entry.actor,
                        player: entry.player,
                        kind: entry.kind,
                        command_country: entry.target_present.then_some(entry.country),
                        origin: match entry.origin {
                            1 => Origin::PlayerOrder,
                            2 => Origin::AutonomousCountry,
                            _ => Origin::Unresolved,
                        },
                        sequence: entry.sequence,
                        paused: entry.paused,
                    });
                }
            }
        }
        let mut loss_until = if failed != self.failure {
            self.loss_until.max(failed_qpc)
        } else {
            self.loss_until
        }
        .max(uncertain_until);
        if uncertain {
            loss_until = loss_until.max(time);
        }
        let event_refused = live.events().rejected();
        let actor_refused = live.metadata().rejected();
        let lost = failed.saturating_sub(self.failure);
        let world = if world == 0 && groups.is_empty() && lost != 0 {
            self.last_world
        } else {
            world
        };
        if world != 0 {
            group_for(
                &mut groups,
                &mut group_index,
                world,
                self.last_qpc.min(time),
                time,
                live.capture,
            )?;
        }
        groups.sort_unstable_by_key(|group| group.world);
        for group in &mut groups {
            group.context = staged_contexts
                .get(&group.world)
                .or_else(|| self.contexts.get(&group.world))
                .copied();
            let current_window = staged_windows
                .get(&group.world)
                .copied()
                .or_else(|| self.windows.get(&group.world).copied())
                .flatten();
            let incomplete =
                uncertain || lost != 0 || (loss_until != 0 && loss_until >= group.from);
            if let Some(mut window) = current_window {
                engine_allocation::reserve(&mut group.batch.spans, 1)?;
                group.batch.spans.push(Span {
                    from_qpc: window.from_qpc.max(group.from),
                    to_qpc: time,
                    complete: !incomplete,
                    ..window
                });
                window.from_qpc = time;
                if let Some(slot) = staged_windows.get_mut(&group.world) {
                    *slot = Some(window);
                } else {
                    engine_allocation::reserve_map(&mut staged_windows, 1)?;
                    staged_windows.insert(group.world, Some(window));
                }
            }
            if incomplete {
                for span in &mut group.batch.spans {
                    span.complete = false;
                }
            }
        }
        if let Some(latest) = groups.last_mut() {
            latest.lost = lost;
        }
        engine_allocation::reserve_map(&mut self.contexts, staged_contexts.len())?;
        engine_allocation::reserve_map(&mut self.known_actors, staged_actors.len())?;
        engine_allocation::reserve_set(&mut self.retired, staged_retired.len())?;
        engine_allocation::reserve_map(&mut self.windows, staged_windows.len())?;
        engine_allocation::reserve(out, groups.len())?;
        for (world, context) in staged_contexts {
            self.contexts.entry(world).or_insert(context);
        }
        for (world, actor) in staged_actors {
            let key = (world, actor.id);
            if let Some(slot) = self.known_actors.get_mut(&key) {
                *slot = actor;
            } else {
                self.known_actors.insert(key, actor);
            }
        }
        for key in staged_retired {
            self.retired.insert(key);
        }
        for (world, window) in staged_windows {
            if let Some(slot) = self.windows.get_mut(&world) {
                *slot = window;
            } else {
                self.windows.insert(world, window);
            }
        }
        self.loss_until = loss_until;
        if let Some(latest) = groups.last() {
            self.last_world = latest.world;
            self.last_qpc = time;
            self.failure = failed;
        }
        for &(_, index) in &self.actors {
            if live.metadata().record(index).0.order() <= order {
                live.metadata().release(index);
            }
        }
        for &(_, index) in &self.events {
            if live.events().record(index).0.order <= order {
                live.events().release(index);
            }
        }
        live.events().advance(event_refused);
        live.metadata().advance(actor_refused);
        out.extend(groups);
        let _ = live.grow();
        Ok(())
    }

    /// # Safety
    /// Read the catalog only for the current installation's first command packet, before retiring
    /// its store and before any later attachment.
    pub unsafe fn catalog() -> io::Result<Vec<Kind>> {
        let pointer = LIVE.load(Ordering::Acquire);
        if pointer.is_null() {
            return Ok(Vec::new());
        }
        let live = unsafe { &*pointer };
        let mut kinds = engine_allocation::vec(live.catalog.len())?;
        for kind in &live.catalog {
            kinds.push(Kind {
                id: kind.id,
                token: kind.token,
                name: engine_allocation::string(&kind.name)?,
                category: kind.category,
            });
        }
        Ok(kinds)
    }
}

fn verified_span(site: &native::Site, code: &[u8; 16]) -> bool {
    collector_hooks::hook::tap_span(code).is_ok_and(|span| site.spans.contains(&span))
}

pub struct Hooks {
    taps: Vec<Tap>,
    live: *const Live,
    owns_live: bool,
    publication_attempted: bool,
    was_enabled: bool,
    transition_open: bool,
}

impl Hooks {
    /// # Safety
    /// `base` identifies the authenticated executable in this process. The caller owns these sites
    /// exclusively and restores the hooks and quiesces native calls before releasing code or unloading.
    /// Publish the state required by `sample_roster` before enabling the taps and retain it until
    /// every admitted callback has returned. Keep exclusive installation ownership until this
    /// handle drops, including after releasing its store.
    pub unsafe fn new(
        memory: &impl Memory,
        base: usize,
        sample_roster: unsafe fn(&LiveMemory, usize),
    ) -> Self {
        let mut live_pointer: *const Live = std::ptr::null();
        let result = (|| -> Result<Vec<Tap>, Cow<'static, str>> {
            let mut located = [(0, [0; 16]); native::SITES.len()];
            for (site, slot) in native::SITES.iter().zip(&mut located) {
                *slot = engine_sites::hook(base, site.rva)
                    .and_then(|code| Ok((code.address, code.sentinel::<16>()?)))?;
                if !verified_span(site, &slot.1) {
                    return Err("command observer site instruction span differs".into());
                }
            }
            let live = engine_allocation::boxed(
                Live::new(memory, base, sample_roster)
                    .map_err(|error| Cow::Owned(error.to_string()))?,
            )
            .map_err(|_| "command observer storage allocation failed")?;
            let pointer = std::ptr::from_ref(&*live).cast_mut();
            live_pointer = pointer;
            *STORE
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(live);
            LIVE.store(pointer, Ordering::Release);
            located
                .into_iter()
                .enumerate()
                .map(|(index, (at, original))| unsafe {
                    Tap::new(at, observe, index, original).map_err(|reason| {
                        Cow::Owned(format!("player command site {index}: {reason}"))
                    })
                })
                .collect::<Result<Vec<_>, _>>()
        })();
        let owns_live = !live_pointer.is_null();
        Self {
            taps: result.unwrap_or_else(|reason| {
                collector_hooks::hook::installation::refused(
                    collector_hooks::hook::installation::Kind::Construction,
                    None,
                    reason.as_ref(),
                );
                Vec::new()
            }),
            live: live_pointer,
            owns_live,
            publication_attempted: false,
            was_enabled: false,
            transition_open: false,
        }
    }

    fn live(&self) -> Option<&Live> {
        (!self.live.is_null()).then(|| unsafe { &*self.live })
    }

    fn begin_transition(&mut self) {
        if !self.transition_open {
            if let Some(live) = self.live() {
                live.transition_epoch.fetch_add(1, Ordering::SeqCst);
            }
            self.transition_open = true;
        }
    }

    fn end_transition(&mut self) {
        if self.transition_open {
            self.transition_open = false;
            if let Some(live) = self.live() {
                live.transition_epoch.fetch_add(1, Ordering::SeqCst);
            }
        }
    }

    fn record_coverage_loss(&self, reason: &'static str) {
        if let Some(live) = self.live() {
            live.fail(reason);
        }
    }

    fn mark_coverage_uncertain(&self, reason: &'static str) {
        if let Some(live) = self.live()
            && !live.coverage_uncertain.swap(true, Ordering::AcqRel)
        {
            live.fail(reason);
        }
    }

    fn coverage_uncertain(&self) -> bool {
        self.live()
            .is_some_and(|live| live.coverage_uncertain.load(Ordering::Acquire))
    }

    fn clear_coverage_uncertain(&self) {
        if let Some(live) = self.live()
            && live.coverage_uncertain.load(Ordering::Acquire)
        {
            let until = (qpc().max(0) as u64).max(live.closed_qpc.load(Ordering::Relaxed));
            live.coverage_uncertain_until
                .fetch_max(until, Ordering::Release);
            live.coverage_uncertain.store(false, Ordering::Release);
        }
    }

    fn taps_published(&self) -> bool {
        !self.taps.is_empty() && self.taps.iter().all(Tap::is_published)
    }

    fn any_tap_enabled(&self) -> bool {
        self.taps.iter().any(Tap::is_enabled)
    }

    /// # Safety
    /// Only the owning runtime may toggle these taps in attach or detach order. Keep them alive
    /// until any shared publication round finishes and all admitted callbacks are quiet.
    pub unsafe fn set_enabled(&mut self, enabled: bool) -> Result<bool, &'static str> {
        let outcome = if enabled {
            collector_hooks::hook::shared::attach_outcome()
        } else {
            None
        };
        if enabled && outcome.is_none() && self.taps_published() && ENABLED.load(Ordering::Acquire)
        {
            return Ok(true);
        }
        let previous = ENABLED.load(Ordering::Acquire);
        self.begin_transition();
        if enabled && outcome.is_none() && !previous {
            let _ = collector_hooks::hook::shared::defer_preparation(|| {
                ENABLED.store(false, Ordering::SeqCst);
            });
        }
        let result = match outcome {
            Some(outcome) => outcome.map_err(|_| "command observer publication failed"),
            None => {
                self.publication_attempted |= enabled;
                Hook::set_enabled_iter(
                    self.taps.iter_mut().map(Tap::publication_hook),
                    enabled,
                )
                .map_err(|_| "command observer publication failed")
            }
        };
        let deferred = (collector_hooks::hook::shared::attach_collecting()
            && (enabled || !collector_hooks::hook::restoration::active())
            && matches!(result, Ok(true)))
            || (!enabled
                && collector_hooks::hook::restoration::collecting()
                && matches!(result, Ok(false)));
        if deferred {
            return result;
        }
        match result {
            Ok(true) => {
                if enabled {
                    if self.taps_published() {
                        let was_uncertain = self.coverage_uncertain();
                        if self.was_enabled && !was_uncertain {
                            self.record_coverage_loss(ADMISSION_GAP);
                        }
                        self.clear_coverage_uncertain();
                        self.was_enabled = true;
                        ENABLED.store(true, Ordering::Release);
                    }
                } else if !self.any_tap_enabled() {
                    ENABLED.store(false, Ordering::SeqCst);
                    self.clear_coverage_uncertain();
                }
                self.end_transition();
                Ok(true)
            }
            Ok(false) => {
                if previous {
                    if self.taps_published() {
                        self.clear_coverage_uncertain();
                    } else {
                        self.mark_coverage_uncertain(ADMISSION_GAP);
                    }
                }
                self.end_transition();
                Ok(false)
            }
            Err(error) => {
                if previous {
                    if self.taps_published() {
                        self.clear_coverage_uncertain();
                    } else {
                        self.mark_coverage_uncertain(ADMISSION_GAP);
                    }
                }
                self.end_transition();
                Err(error)
            }
        }
    }

    pub fn executable_ranges(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        self.taps.iter().flat_map(Tap::executable_ranges)
    }

    /// # Safety
    /// Restore taps and wait for callback and publication quiescence before release. Drop this
    /// handle before any new player-command installation can publish or it can clear that
    /// installation's store.
    pub unsafe fn release_after_quiet(&mut self) {
        self.end_transition();
        self.publication_attempted = false;
        self.live = std::ptr::null();
        if self.owns_live {
            self.owns_live = false;
            LIVE.store(std::ptr::null_mut(), Ordering::Release);
            STORE
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take();
        }
    }
}

impl Drop for Hooks {
    fn drop(&mut self) {
        self.end_transition();
        if !self.publication_attempted {
            // SAFETY: The owning hook handle has no published taps or live callbacks here.
            unsafe { self.release_after_quiet() };
        }
    }
}

