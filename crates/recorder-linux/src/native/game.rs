mod air;
mod appearance;
mod battle_sounds;
mod buildings;
mod combat_log;
mod commands;
mod cores;
mod counters;
pub(super) mod destruction;
mod diplomacy;
mod equipment;
pub(super) mod experience;
mod features;
mod feed;
pub(super) mod intel;
mod land;
mod lexical;
pub(super) mod map_events;
pub(super) mod market;
mod modifiers;
mod naval;
mod ordered;
mod politics;
pub(super) mod production;
mod progress;
mod projects;
mod research;
mod resources;
mod scripts;
pub(super) mod strikes;
mod supply;
mod weather;

pub(super) use commands::{Observer, Timing};
use engine_native::cproduction_status as production_status;
use engine_native::{cgame_state, chuman_layout};
use engine_native_memory::{
    Memory, country_identity::Country, cpdx_array::Array, memory::Raw, read,
};
use engine_sites::{Rva, linux::Located};
use replay_data::{
    cadence,
    identity::is_campaign_uuid,
    rows::{
        CampaignRow, ClockRow, CountryLinkRow, CountryRow, HumanControllerRow, LocalPlayerRow,
        PlayerRow, ProvinceNameRow, ProvinceRow, Recorded, ReservedCountryIntelSample,
        SliceReadRow, StateFlagRow, StateRow, TableId, TableRows,
    },
};
use std::{collections::HashMap, fs::File, os::unix::fs::FileExt, sync::Arc};

use super::factories;

const CURRENT_GAME: Rva = Rva(0x45b6a70);
const SESSION_STARTED: Rva = Rva(0x45b6d20);
const IDLER: Rva = Rva(0x45b6988);
const IN_GAME_IDLER: Rva = Rva(0x4476b98);
const GAME: Rva = Rva(0x4474b68);
const DATE: Rva = Rva(0x4473858);
const PERSISTENT_DATE: Rva = Rva(0x44738a8);
const COUNTRY: Rva = Rva(0x43a5cd0);
const POLITICAL_STATUS: Rva = Rva(0x43adbc0);
const CONVOYS: Rva = Rva(0x4429080);
const STATE: Rva = Rva(0x43a67b8);
const PROVINCE: Rva = Rva(0x43a6448);
const BUILDING_STATUS: Rva = Rva(0x435e9a8);
const BUILDING: Rva = Rva(0x435e0a0);
const BUILDING_TEMPLATE: Rva = Rva(0x435ec08);
const HUMAN: Rva = Rva(0x4476b20);
const STATE_MANPOWER: Rva = Rva(0x4486c30);
const STATE_CATEGORY: Rva = Rva(0x43a6b80);
const BUILDING_DATABASE: Rva = Rva(0x454d360);
const BUILDING_DATABASE_TYPE: Rva = Rva(0x435e118);
const INFRASTRUCTURE_MOVEMENT_SPEED_IMPACT: Rva = Rva(0x45b04e8);
const INFRASTRUCTURE_IMPACT_TYPE: Rva = Rva(0x445cb50);
const MAX_BUILDING_LEVELS: Rva = Rva(0x45a8ac0);
const MAX_BUILDING_LEVELS_TYPE: Rva = Rva(0x4445ce8);

const CURRENT_DATE: usize = 0x458;
const PLAY_TIME: usize = 0x488;
const START_DATE: usize = 0x498;
const TICK_PROGRESS: usize = 0x4b0;
const SPEED: usize = 0x4b4;
const TICK_BUSY: usize = 0x4b8;
const CAMPAIGN_SEED: usize = 0x710;
const CAMPAIGN_ID: usize = 0x718;
const IN_GAME: usize = 0xa59;
const COUNTRY_POLITICS: usize = 0xf68;
const COUNTRY_PRODUCTION: usize = 0xf40;
const LOCAL_PLAYER: usize = 0x518;
const OBSERVED_COUNTRY: usize = 0x51c;
const COSMETIC_TAG: usize = 0x1448;
type CountryBody = Block<{ COSMETIC_TAG + 32 }>;

const STATE_BUILDINGS: usize = engine_native::cstate::BUILDING_STATUS;
const STATE_CATEGORY_POINTER: usize = 0x848;
const DEMILITARIZED: usize = 0x814;
const BORDER_CONFLICT_ACTIVE: usize = 0x815;
const BEST_VP_INDEX: usize = 0x80c;
type StateBody = Block<{ STATE_CATEGORY_POINTER + 8 }>;

struct Infrastructure {
    movement: buildings::Definition,
    map: Option<buildings::Map>,
    per_level: i64,
}

struct Block<const N: usize>([u8; N]);

impl<const N: usize> Block<N> {
    fn read(game: &Game, object: usize) -> Result<Self> {
        game.field(object, 0).map(Self)
    }

    fn field<T: Raw>(&self, offset: usize) -> Result<T> {
        let bytes = self
            .0
            .get(offset..offset + size_of::<T>())
            .ok_or("native field outside object")?;
        engine_native_memory::memory::scalar_from_bytes(bytes).ok_or("invalid native field")
    }

    fn text(&self, memory: &impl Memory, object: usize, offset: usize) -> Result<Vec<u8>> {
        let address = object
            .checked_add(offset)
            .ok_or("invalid native text offset")?;
        text_value(memory, address, Block(self.field(offset)?))
    }

    fn pointer(&self, offset: usize) -> Result<usize> {
        pointer_value(self.field(offset)?)
    }
}

fn read_blocks<const N: usize>(
    pid: libc::pid_t,
    roster: &[usize],
    mut visit: impl FnMut(usize, usize, Block<N>) -> Result<()>,
) -> Result<()> {
    const BATCH: usize = libc::UIO_MAXIOV as usize;
    let capacity = roster.len().min(BATCH);
    let mut remote = Vec::with_capacity(capacity);
    let mut buffer = vec![[0_u8; N]; capacity];
    for (page, pointers) in roster.chunks(BATCH).enumerate() {
        remote.clear();
        remote.extend(
            pointers
                .iter()
                .filter(|&&p| p != 0)
                .map(|&pointer| libc::iovec {
                    iov_base: pointer as *mut libc::c_void,
                    iov_len: N,
                }),
        );
        if remote.is_empty() {
            continue;
        }
        let local = libc::iovec {
            iov_base: buffer.as_mut_ptr().cast(),
            iov_len: remote.len() * N,
        };
        // SAFETY: both vectors live through the call. The sole local range is
        // within buffer. The kernel validates each address in the game child.
        let copied = unsafe {
            libc::process_vm_readv(
                pid,
                &raw const local,
                1,
                remote.as_ptr(),
                remote.len() as libc::c_ulong,
                0,
            )
        };
        if copied != local.iov_len as isize {
            return Err("native object batch unreadable or incomplete");
        }
        let present = pointers.iter().enumerate().filter(|&(_, &p)| p != 0);
        for ((index, &pointer), &body) in present.zip(&buffer) {
            visit(page * BATCH + index, pointer, Block(body))?;
        }
    }
    Ok(())
}

fn pointer_value(pointer: u64) -> Result<usize> {
    if pointer >= 1 << 47 {
        return Err("invalid native game pointer");
    }
    Ok(pointer as usize)
}

type Result<T> = std::result::Result<T, &'static str>;

fn operand<T>(read: Result<T>) -> (Option<T>, Vec<u8>) {
    match read {
        Ok(value) => (Some(value), Vec::new()),
        Err(reason) => (None, reason.as_bytes().to_vec()),
    }
}

fn complete<T>(outcome: engine_native_memory::walk::Outcome, mut rows: Vec<T>) -> Result<Vec<T>> {
    use engine_native_memory::walk::Outcome;
    match outcome {
        Outcome::Rows { len } => {
            if len > rows.len() {
                return Err("native reader returned a short roster");
            }
            rows.truncate(len);
            Ok(rows)
        }
        Outcome::Truncated { .. } => Err("native reader returned a partial roster"),
        Outcome::Unavailable { reason } => Err(reason),
    }
}

pub(super) struct Game {
    pub sharing_roster: bool,
    pub pid: libc::pid_t,
    pub image: Located,
    pub memory: File,
}

#[derive(Default)]
pub(super) struct CaptureHistory {
    retries: cadence::Retries,
    shared_counter: Option<u32>,
    lexical_max: Option<u32>,
    research: Vec<Arc<research::Research>>,
    projects: Vec<Arc<projects::Pool>>,
    designs: Option<equipment::DesignBaseline>,
    division_mark: Option<equipment::DivisionMark>,
    intel_sample: Recorded<Option<ReservedCountryIntelSample>>,
    intel: intel::History,
    feed: feed::History,
}

#[derive(Clone, Copy)]
struct CaptureHour<'a> {
    hour: i32,
    previous: Option<&'a CaptureHistory>,
    full: bool,
}

impl<'a> CaptureHour<'a> {
    fn cached(self) -> Option<&'a CaptureHistory> {
        self.previous.filter(|_| !self.full)
    }

    fn part(self) -> Snapshot {
        let mut part = Snapshot::default();
        if let Some(previous) = self.cached() {
            part.history.retries.clone_from(&previous.retries);
        }
        part
    }
}

#[derive(Default)]
pub(super) struct Snapshot {
    pub(super) balances: Vec<engine_events::politics_sites::BalanceSnapshot>,
    pub(super) captures_unallocated: bool,
    pub tables: Vec<TableRows>,
    pub(super) shared_tables: Vec<Arc<TableRows>>,
    pub unavailable: Vec<(TableId, &'static str)>,
    pub history: CaptureHistory,
    pub(super) experience: Option<Result<experience::Census>>,
    pub(super) market: Option<Result<market::events::Census>>,
    pub(super) shared_allocations: Vec<(u32, Rva)>,
    reads: Vec<SliceReadRow>,
}

impl Snapshot {
    fn extend(&mut self, part: Self) {
        self.tables.extend(part.tables);
        self.shared_tables.extend(part.shared_tables);
        self.unavailable.extend(part.unavailable);
        self.reads.extend(part.reads);
    }

    fn include(&mut self, part: Self, outcome: Result<()>, tables: &[TableId]) {
        match outcome {
            Ok(()) => self.extend(part),
            Err(reason) => self
                .unavailable
                .extend(tables.iter().map(|&table| (table, reason))),
        }
    }

    fn scheduled(
        &mut self,
        table: TableId,
        hour: i32,
        full: bool,
        read: impl FnOnce() -> Result<TableRows>,
    ) {
        let rows = if self.history.retries.should_walk(table, hour, full) {
            read()
        } else {
            Err(cadence::SKIPPED_REASON)
        };
        self.record(table, rows);
    }

    fn group<const N: usize>(&mut self, tables: [TableId; N], result: Result<[TableRows; N]>) {
        match result {
            Ok(rows) => self.tables.extend(rows),
            Err(reason) => self.unavailable.extend(tables.map(|table| (table, reason))),
        }
    }

    fn record(&mut self, table: TableId, result: Result<TableRows>) {
        match result {
            Ok(rows) => self.tables.push(rows),
            Err(reason) => self.unavailable.push((table, reason)),
        }
    }
}

impl Memory for Game {
    fn copy(&self, address: usize, destination: &mut [u8]) -> bool {
        self.memory
            .read_exact_at(destination, address as u64)
            .is_ok()
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Clock {
    state: usize,
    pub campaign: Vec<u8>,
    pub paused: Option<bool>,
    pub row: ClockRow,
}

impl Clock {
    pub(super) fn same_session(&self, previous: &Self) -> bool {
        self.state == previous.state
            && self.campaign == previous.campaign
            && self.row.play_session_started_at == previous.row.play_session_started_at
    }

    pub fn follows(&self, previous: &Self) -> bool {
        self.same_session(previous) && previous.row.hour.checked_add(1) == Some(self.row.hour)
    }

    pub fn same_hour(&self, previous: &Self) -> bool {
        self.same_session(previous) && self.row.hour == previous.row.hour
    }
}

impl Game {
    fn campaign_start(&self, clock: &Clock) -> Recorded<Option<i32>> {
        let date = clock.state + START_DATE;
        if self.check(date, DATE, "invalid native start date").is_err()
            || self
                .check(
                    date + 16,
                    PERSISTENT_DATE,
                    "invalid native persistent start date",
                )
                .is_err()
        {
            return Recorded::NotRecorded;
        }
        let hour = self
            .field::<i32>(date, 8)
            .ok()
            .filter(|start| (0..=clock.row.hour).contains(start));
        hour.into()
    }

    fn field<T: Raw>(&self, object: usize, offset: usize) -> Result<T> {
        object
            .checked_add(offset)
            .and_then(|address| read(self, address))
            .ok_or("native game field unreadable")
    }

    fn pointer(&self, object: usize, offset: usize) -> Result<usize> {
        pointer_value(self.field(object, offset)?)
    }

    pub(super) fn site(&self, rva: Rva) -> Result<usize> {
        self.image.at(rva).ok_or("native HOI4 site unverified")
    }

    fn check(&self, object: usize, vtable: Rva, reason: &'static str) -> Result<()> {
        if object == 0 || self.pointer(object, 0)? != self.site(vtable)? {
            return Err(reason);
        }
        Ok(())
    }

    fn array(&self, object: usize, offset: usize, stride: usize) -> Result<Array> {
        Array::from_header(self.field(object, offset)?, stride).ok_or("invalid native game array")
    }

    fn slots(&self, object: usize, offset: usize) -> Result<Vec<usize>> {
        let array = self.array(object, offset, 8)?;
        self.read_slots(array)
    }

    fn read_slots(&self, array: Array) -> Result<Vec<usize>> {
        let mut pointers = Vec::new();
        let mut page = [0; 4096];
        for first in (0..array.count).step_by(page.len() / 8) {
            let count = (array.count - first) as usize;
            let size = page.len().min(count * 8);
            let address = array.element(first, 8).ok_or("invalid native roster")?;
            if !self.copy(address, &mut page[..size]) {
                return Err("unreadable native roster");
            }
            for &bytes in page[..size].as_chunks::<8>().0 {
                pointers.push(pointer_value(u64::from_le_bytes(bytes))?);
            }
        }
        Ok(pointers)
    }

    fn pointers(&self, object: usize, offset: usize) -> Result<Vec<usize>> {
        let pointers = self.slots(object, offset)?;
        if pointers.contains(&0) {
            return Err("null entry in native roster");
        }
        Ok(pointers)
    }

    fn reference(&self, object: usize, class: Rva, expected: u32) -> Result<u64> {
        if object == 0 {
            return Ok(0);
        }
        let header = Block::<16>(self.field(object, 0)?);
        let handle: u64 = header.field(8)?;
        if header.pointer(0)? != self.site(class)? || handle as u32 != expected || handle >> 32 == 0
        {
            return Err("invalid referenced native game object");
        }
        Ok(handle)
    }

    fn province_id(&self, pointer: usize, provinces: Array) -> Result<u32> {
        self.check(pointer, PROVINCE, "invalid native unit province")?;
        let id = self.field(pointer, engine_native::cprovince::ID)?;
        let slot = provinces
            .element(id, 8)
            .ok_or("native unit province outside roster")?;
        if self.pointer(slot, 0)? != pointer {
            return Err("native unit province differs from its registered slot");
        }
        Ok(id)
    }

    fn text(&self, address: usize) -> Result<Vec<u8>> {
        read_text(self, address)
    }

    fn paused(&self) -> Result<bool> {
        let idler = self.pointer(self.site(IDLER)?, 0)?;
        self.check(
            idler,
            IN_GAME_IDLER,
            "native game clock is outside a campaign",
        )?;
        engine_native_air::command_inputs::idler_paused(self, idler)
    }

    fn in_game(&self, state: usize) -> Result<bool> {
        Ok(self.field::<u8>(state, IN_GAME)? == 1)
    }

    pub fn clock(&self) -> Result<Option<Clock>> {
        let state = self.pointer(self.site(CURRENT_GAME)?, 0)?;
        if state == 0 || !self.in_game(state)? || self.field::<u8>(state, TICK_BUSY)? != 0 {
            return Ok(None);
        }
        self.check(state, GAME, "native campaign type mismatch")?;
        let started: i64 = self.field(self.site(SESSION_STARTED)?, 0)?;
        if started <= 0 || self.field::<u64>(state, CAMPAIGN_ID + 8)? == 0 {
            return Ok(None);
        }
        self.check(state + CURRENT_DATE, DATE, "native campaign date mismatch")?;
        self.check(
            state + CURRENT_DATE + 16,
            PERSISTENT_DATE,
            "native persistent date mismatch",
        )?;
        let campaign = self.text(state + CAMPAIGN_ID)?;
        if !is_campaign_uuid(&campaign) {
            return Err("the native campaign has no valid campaign UUID");
        }
        let paused = self.paused().ok();
        let row = ClockRow {
            hour: self.field(state, CURRENT_DATE + 8)?,
            play_time: self.field(state, PLAY_TIME)?,
            play_session_started_at: started,
            seed: self.field(state, CAMPAIGN_SEED)?,
            speed: self.field(state, SPEED)?,
            ..ClockRow::default()
        };
        if self.pointer(self.site(CURRENT_GAME)?, 0)? != state
            || self.field::<u8>(state, TICK_BUSY)? != 0
            || self.field::<i32>(state, CURRENT_DATE + 8)? != row.hour
            || self.field::<i64>(self.site(SESSION_STARTED)?, 0)? != started
            || !self.in_game(state)?
        {
            return Ok(None);
        }
        Ok(Some(Clock {
            state,
            campaign,
            paused,
            row,
        }))
    }

    pub fn snapshot(
        &self,
        clock: &Clock,
        previous: Option<&CaptureHistory>,
        refresh: bool,
    ) -> Result<Snapshot> {
        let capture = CaptureHour {
            hour: clock.row.hour,
            previous,
            full: refresh || previous.is_none(),
        };
        let state = clock.state;
        let counters = self.allocation_counters(clock);
        let shared = counters.debug_current_ref_id;
        let mut snapshot = Snapshot {
            tables: vec![
                TableRows::Clock(vec![counters]),
                TableRows::Campaign(vec![CampaignRow {
                    id: clock.campaign.clone(),
                    start: self.campaign_start(clock),
                }]),
                TableRows::LocalPlayer(vec![LocalPlayerRow {
                    country: self.field(state, LOCAL_PLAYER)?,
                    observer_country: self.field(state, OBSERVED_COUNTRY)?,
                }]),
            ],
            ..capture.part()
        };
        snapshot.history.shared_counter = shared;
        if let Some((last, current)) = previous
            .and_then(|history| history.shared_counter)
            .zip(shared)
        {
            snapshot.shared_allocations = self.shared_allocations(last, current);
        }
        snapshot.record(
            TableId::Players,
            self.players(state).map(TableRows::Players),
        );
        snapshot.record(TableId::SimulationFeatures, self.simulation_features(state));
        self.lexical_tokens(capture, &mut snapshot);
        let mut territory = capture.part();
        let mut air_rows = capture.part();
        let (air_result, territory_result, weather, roster) =
            std::thread::scope(|scope| -> Result<_> {
                let regions = scope.spawn(|| self.territory(clock, capture.full, &mut territory));
                let air = scope.spawn(|| self.air(clock, capture.full, &mut air_rows));
                let countries = scope.spawn(|| self.countries(clock, capture, &mut snapshot));
                let weather = weather::stable(
                    || self.weather(state),
                    || !countries.is_finished() || !regions.is_finished() || !air.is_finished(),
                );
                let roster = countries
                    .join()
                    .map_err(|_| "native country reader stopped")??;
                let air_result = air.join().map_err(|_| "native air reader stopped")?;
                if let Err(reason) = weather
                    && weather::refreshing(reason)
                {
                    return Err(reason);
                }
                let territory_result = regions
                    .join()
                    .map_err(|_| "native territory reader stopped")?;
                Ok((air_result, territory_result, weather, roster))
            })?;
        snapshot.group(
            [TableId::WeatherProvinces, TableId::WeatherRegions],
            weather,
        );
        air::carrier_names(&snapshot.tables, &mut air_rows.tables);
        snapshot.include(air_rows, air_result, air::TABLES);
        snapshot.include(
            territory,
            territory_result,
            &[
                TableId::StateBaseResources,
                TableId::States,
                TableId::StateFlags,
                TableId::StateBuildings,
                TableId::Provinces,
                TableId::StateCores,
                TableId::ProvinceNames,
                TableId::ProvinceUnitOrder,
                TableId::NavalProvinceCombats,
                TableId::ProvinceBuildings,
                TableId::RailCooldowns,
                TableId::RailEdges,
                TableId::BorderConflicts,
            ],
        );
        snapshot.experience = Some(experience::Census::read(self, &roster));
        self.fuel_demand(state, &roster, &mut snapshot)?;
        snapshot
            .reads
            .sort_unstable_by_key(|row| (row.table, row.owner));
        snapshot
            .tables
            .push(TableRows::SliceReads(std::mem::take(&mut snapshot.reads)));
        snapshot.history.retries = cadence::Retries::after(&snapshot.unavailable);
        Ok(snapshot)
    }

    fn player_records(&self, state: usize) -> Result<Array> {
        self.array(state, cgame_state::PLAYER_RECORDS, chuman_layout::STRIDE)
    }

    pub(super) fn ready_to_join(&self, clock: &Clock) -> Result<bool> {
        Ok(clock.paused.is_some() && self.player_records(clock.state)?.count != 0)
    }

    fn players(&self, state: usize) -> Result<Vec<PlayerRow>> {
        let players = self.player_records(state)?;
        let mut rows = Vec::new();
        for ordinal in 0..players.count {
            let player = players
                .element(ordinal, chuman_layout::STRIDE)
                .ok_or("native player outside roster")?;
            self.check(player, HUMAN, "native player type mismatch")?;
            let mut name = self.text(player + chuman_layout::NAME)?;
            if name == self.text(player + chuman_layout::PLATFORM_USER)? {
                name.clear();
            }
            rows.push(PlayerRow {
                ordinal: ordinal.into(),
                id: self.field(player, chuman_layout::PLAYER_KEY)?,
                country: self.field(player, chuman_layout::COUNTRY_TAG)?,
                flags: self.field(player, 0x94)?,
                name,
                user: Default::default(),
            });
        }
        rows.sort_by_key(|player| player.id as u32);
        Ok(rows)
    }

    fn country_reader(
        &self,
        slots: Array,
        links: Array,
    ) -> Result<engine_native::ccountry::Reader<'_, Self>> {
        engine_native::ccountry::Reader::from_located_arrays(
            self,
            [slots, links],
            self.site(COUNTRY)?,
        )
    }

    fn countries(
        &self,
        clock: &Clock,
        capture: CaptureHour<'_>,
        snapshot: &mut Snapshot,
    ) -> Result<Vec<Country>> {
        use engine_native::cgame_state::{COUNTRIES, COUNTRY_LINKS, COUNTRY_TAGS, HUMAN_STATUS};
        let state = clock.state;
        let CaptureHour { hour, full, .. } = capture;
        let cached = capture.cached();
        let slots = self.array(state, COUNTRIES, 8)?;
        let links = self.array(state, COUNTRY_LINKS, 4)?;
        let tags = self.array(state, COUNTRY_TAGS, 32)?;
        let humans = self.array(state, HUMAN_STATUS, 1)?;
        if slots.count < 2 || tags.count != links.count || humans.count < slots.count {
            return Err("inconsistent native country roster");
        }
        let mut mappings = Vec::new();
        let mut countries = Vec::new();
        let mut controllers = Vec::new();
        let mut appearances = Vec::new();
        let mut diplomatic_statuses = Vec::new();
        let mut roster = Vec::new();
        let (boundary, mut reserved) = self.reserved_naming(state, slots, links, tags)?;
        let mut politics = politics::Politics::default();
        let provinces = self.array(state, engine_native::cgame_state::PROVINCES, 8)?;
        let mut factories = Vec::new();
        let mut sources = Vec::new();
        let vtables = factories::vtables(self)?;
        let reader = self.country_reader(slots, links)?;
        for id in 1..links.count {
            let Some(country) = reader.resolve_link(id)? else {
                continue;
            };
            let Country {
                canonical_slot,
                pointer,
                ..
            } = country;
            mappings.push(CountryLinkRow { id, canonical_slot });
            if id != country.id {
                continue;
            }
            let body = CountryBody::read(self, pointer)?;
            if body.pointer(0)? != self.site(COUNTRY)?
                || body.field::<u32>(engine_native::ccountry::ID)? != id
            {
                return Err("native country changed while reading the roster");
            }
            roster.push(country);
            let tag = self.text(tags.element(id, 32).ok_or("missing native country tag")?)?;
            if tag.is_empty() {
                return Err("empty native country tag");
            }
            let status = self.political_status(pointer)?;
            let diplomacy = self.diplomacy(pointer)?;
            diplomatic_statuses.push((country, diplomacy));
            let row = self.country(country, tag, status, &body)?;
            snapshot
                .balances
                .push(engine_events::politics_sites::BalanceSnapshot {
                    country: id,
                    instance: body.field(engine_native::ccountry::SURRENDER_TARGET)?,
                    pp: row.political_power_raw,
                    cp: row.command_power_raw,
                    party: politics.country(self, country, status, diplomacy)?,
                });
            countries.push(row);
            appearances.push(self.appearance(country, tags, boundary, diplomacy, status, &body)?);
            controllers.push(HumanControllerRow {
                country: id,
                count: self.field(humans.data, canonical_slot as usize)?,
            });
            let status = body.pointer(COUNTRY_PRODUCTION)?;
            let production = Block::<
                { production_status::MILITARY_FACTORIES + production_status::FACTORY_SPAN },
            >::read(self, status)?;
            let totals = production_status::decode_factories(
                &vtables,
                country,
                production.field(0)?,
                production.field(production_status::COUNTRY)?,
                &production.0[production_status::MILITARY_FACTORIES..],
                3,
            )?;
            sources.push((id, status));
            let sinks = self.factory_sinks(country, status, &totals);
            factories.push(collector_output::country_factories::row(&totals, sinks));
        }
        if countries.is_empty() {
            return Err("empty native country roster");
        }
        snapshot.captures_unallocated = self.captures_unallocated(slots, &diplomatic_statuses);
        let mut military = capture.part();
        let mut battles = capture.part();
        let mut production = capture.part();
        let mut government = capture.part();
        let mut intelligence = capture.part();
        let mut scripts = capture.part();
        let mut equipment = capture.part();
        let mut navy = naval::Navy::default();
        let mut naval_result = Ok(());
        let mut land_result = Ok(());
        rayon::scope(|scope| {
            scope.spawn(|_| {
                naval_result = roster
                    .iter()
                    .try_for_each(|&country| navy.country(self, country, provinces));
                navy.history(self, state, &roster, provinces, hour, full);
            });
            scope.spawn(|_| {
                reserved.country_intel_sample =
                    self.intel(state, &roster, links, capture, &mut intelligence);
            });
            scope.spawn(|_| {
                self.equipment(state, &sources, capture, &mut equipment);
            });
            scope.spawn(|_| {
                self.scripts(state, &roster, &mut scripts);
            });
            scope.spawn(|_| {
                let mut land = land::Land::default();
                land_result = roster
                    .iter()
                    .try_for_each(|&country| land.country(self, country, links, provinces))
                    .map(|()| {
                        self.division_equipment(&land.equipment, hour, cached, &mut military);
                        self.army_upgrades(&land.equipment, hour, full, &mut military);
                        military.record(TableId::DivisionCensus, land.census(&roster, links.count));
                        land.speed_terms(self, state, &roster, links, provinces, &mut military);
                        land.publish(self, &mut military);
                    });
            });
            scope.spawn(|_| {
                self.battles(state, provinces, &roster, &mut battles);
                battles.record(TableId::BattleSounds, self.battle_sounds());
                self.combat_log(state, &roster, hour, &mut battles);
                self.supply(state, &roster, links, hour, full, &mut battles);
                self.projects(&roster, links, provinces, hour, cached, &mut battles);
                battles.group(
                    [
                        TableId::NavalBases,
                        TableId::NavalRepairBases,
                        TableId::NavalRepairQueue,
                    ],
                    self.naval_bases(state, provinces, tags, &reserved.tag),
                );
            });
            scope.spawn(|_| {
                self.diplomacy_tables(
                    state,
                    &diplomatic_statuses,
                    links,
                    hour,
                    full,
                    &mut government,
                );
                self.modifiers(&roster, hour, full, &mut government);
                government.scheduled(TableId::CountryCounterInputs, hour, full, || {
                    self.country_counters(state, &roster)
                });
                self.scores(state, slots, &roster, &mut government);
                self.air_rosters(state, &roster, links, hour, full, &mut government);
                self.progress(state, &roster, hour, full, &mut government);
                self.governance(state, &roster, hour, full, &mut government);
                self.feed(state, &roster, links, capture, &mut government);
            });
            scope.spawn(|_| {
                self.resources(&roster, links, &mut production);
                production.group(
                    [TableId::DivisionTemplates, TableId::DivisionTemplateIcons],
                    self.templates(&roster),
                );
                production.record(
                    TableId::CountryTemplateState,
                    self.template_states(&roster, links),
                );
                self.production(&sources, hour, full, &mut production);
                self.market(state, &roster, links, hour, full, &mut production);
                production.scheduled(TableId::Stockpiles, hour, full, || {
                    self.stockpiles(&sources)
                });
                production.scheduled(TableId::StockpileArchetypes, hour, full, || {
                    self.stockpile_archetypes(&roster)
                });
            });
            self.research(&roster, links, &mut countries, clock, cached, snapshot);
        });
        if let Some(previous) = cached
            && matches!(reserved.country_intel_sample, Recorded::NotRecorded)
        {
            reserved.country_intel_sample = previous.intel_sample.clone();
        }
        snapshot.history.intel_sample = reserved.country_intel_sample.clone();
        snapshot.history.intel = std::mem::take(&mut intelligence.history.intel);
        snapshot.history.projects = std::mem::take(&mut battles.history.projects);
        snapshot.history.designs = equipment.history.designs.take();
        snapshot.history.division_mark = military.history.division_mark;
        snapshot.history.feed = std::mem::take(&mut government.history.feed);
        snapshot.market = production.market.take();
        snapshot.extend(intelligence);
        snapshot.extend(scripts);
        snapshot.extend(equipment);
        snapshot.extend(battles);
        snapshot.extend(government);
        snapshot.extend(production);
        snapshot.include(military, land_result, land::TABLES);
        navy.publish(naval_result, snapshot);
        let tables = &mut snapshot.tables;
        tables.extend([
            TableRows::ReservedCountryNaming(vec![reserved]),
            TableRows::CountryAppearance(appearances),
            TableRows::CountryLinks(mappings),
            TableRows::Countries(countries),
            TableRows::HumanControllers(controllers),
            TableRows::CountryFactories(factories),
        ]);
        politics.publish(tables);
        Ok(roster)
    }

    fn political_status(&self, pointer: usize) -> Result<usize> {
        use engine_native_parts::cpolitical_status_layout as status;
        let politics = self.pointer(pointer, COUNTRY_POLITICS)?;
        self.check(
            politics,
            POLITICAL_STATUS,
            "native political status type mismatch",
        )?;
        if self.pointer(politics, status::COUNTRY)? != pointer {
            return Err("native political status country mismatch");
        }
        Ok(politics)
    }

    fn country(
        &self,
        country: Country,
        tag: Vec<u8>,
        politics: usize,
        body: &CountryBody,
    ) -> Result<CountryRow> {
        let Country {
            id, canonical_slot, ..
        } = country;
        let political_power_raw = Some(self.field(
            politics,
            engine_native_parts::cpolitical_status_layout::POLITICAL_POWER,
        )?);
        const CONVOY_STATUS: usize = 0x11c8;
        if body.pointer(CONVOY_STATUS)? != self.site(CONVOYS)? {
            return Err("native convoy type mismatch");
        }
        Ok(CountryRow {
            id,
            canonical_slot,
            tag,
            political_power_raw,
            command_power_raw: body.field(0x1f0)?,
            stability_raw: body.field(0x10a8)?,
            war_support_raw: body.field(0x10b0)?,
            convoys_raw: match body.field::<u8>(CONVOY_STATUS + 0x78)? {
                0 => None,
                1 => Some(body.field(CONVOY_STATUS + 0x80)?),
                _ => return Err("invalid native convoy cache flag"),
            },
            peace_conference_participant: body.field(0x1418)?,
            manpower_residual: body.field(0x334)?,
            border_land_doctrine_level: Recorded::NotRecorded,
        })
    }

    fn infrastructure(&self) -> Result<Infrastructure> {
        let database = self.pointer(self.site(BUILDING_DATABASE)?, 0)?;
        self.check(
            database,
            BUILDING_DATABASE_TYPE,
            "native building database type mismatch",
        )?;
        let template = self.pointer(database, 0x3b0)?;
        let impact = self.site(INFRASTRUCTURE_MOVEMENT_SPEED_IMPACT)?;
        self.check(
            impact + 8,
            INFRASTRUCTURE_IMPACT_TYPE,
            "native infrastructure movement define mismatch",
        )?;
        Ok(Infrastructure {
            movement: buildings::Definition::read(self, database, template)?,
            map: buildings::Map::read(self, database).ok(),
            per_level: self.field(impact, 0)?,
        })
    }

    fn movement(
        &self,
        state: buildings::State<'_>,
        infrastructure: &Infrastructure,
    ) -> Result<(
        i64,
        Option<i64>,
        Option<replay_data::rows::StateInfrastructure>,
    )> {
        let definition = &infrastructure.movement;
        let building = definition.building(self, state.pointer, state.body)?;
        let level = building
            .as_ref()
            .map_or(0, |building| i32::from(building.healthy));
        let movement = engine_native::cstate::infrastructure_value(
            definition.maximum,
            level,
            infrastructure.per_level,
        );
        let fraction = if building.is_none() {
            Some(0)
        } else {
            game_base::movement::unit::eta_ratio(
                i64::from(level) * 100_000,
                i64::from(definition.maximum) * 100_000,
            )
            .ok()
        };
        let map = infrastructure
            .map
            .as_ref()
            .and_then(|map| map.value(self, &state, definition, building.as_ref()).ok());
        Ok((movement, fraction, map))
    }

    fn territory(&self, clock: &Clock, full: bool, snapshot: &mut Snapshot) -> Result<()> {
        use engine_native::cstate;
        use replay_data::rows::{Retired, Witnessed};

        let game = clock.state;
        let links = cores::words(
            self,
            self.array(game, engine_native::cgame_state::COUNTRY_LINKS, 4)?,
        )?;
        let continents = cores::Continents::read(self).ok();
        let states = self.slots(game, engine_native::cgame_state::STATES)?;
        snapshot.scheduled(TableId::StateBaseResources, clock.row.hour, full, || {
            self.base_resources(&states)
        });
        let mut cores = Ok(cores::Cores::default());
        let mut state_buildings = Ok(buildings::Buildings::default());
        let mut province_buildings = Ok(buildings::Buildings::default());
        let infrastructure = self.infrastructure()?;
        let mut state_rows = Vec::new();
        let mut state_flags = Vec::new();
        let mut owners = HashMap::new();
        for (slot, state) in states.into_iter().enumerate().skip(1) {
            let id = slot as u32;
            if state == 0 {
                continue;
            }
            const MANPOWER: usize = 0x7e8;
            let body = StateBody::read(self, state)?;
            if body.pointer(0)? != self.site(STATE)?
                || body.pointer(MANPOWER)? != self.site(STATE_MANPOWER)?
                || body.pointer(STATE_BUILDINGS)? != self.site(BUILDING_STATUS)?
            {
                return Err("native state, manpower or building status type mismatch");
            }
            if body.field::<u32>(0x48)? != id
                || body.pointer(MANPOWER + 8)? != state
                || body.field::<u32>(0x18c)? != id
            {
                return Err("native state identity mismatch");
            }
            let owner = body.field(0xc8)?;
            if let Ok(buildings) = &mut state_buildings
                && let Err(reason) =
                    buildings.location(self, &body, STATE_BUILDINGS, state + STATE_BUILDINGS, false)
            {
                state_buildings = Err(reason);
            }
            owners.insert(state, (id, owner));
            if let Ok(roster) = &mut cores
                && let Err(reason) = roster.state(self, id, &body)
            {
                cores = Err(reason);
            }
            let category = match body.pointer(STATE_CATEGORY_POINTER)? {
                0 => None,
                category => {
                    self.check(
                        category,
                        STATE_CATEGORY,
                        "native state category type mismatch",
                    )?;
                    Some(self.field(category, 8)?)
                }
            };
            let active = body.field::<u8>(BORDER_CONFLICT_ACTIVE)?;
            let marked = Array::from_header(body.field(cstate::CONTESTED_OWNERS)?, 4)
                .and_then(|array| cores::words(self, array).ok());
            let continent = continents
                .as_ref()
                .and_then(|all| all.token(self, &body, id).ok());
            state_flags.push(StateFlagRow {
                state: id,
                demilitarized: body.field(DEMILITARIZED)?,
                border_conflict_active: Recorded::Value(active),
                border_conflict_countries: if active == 0 {
                    Recorded::Value(Vec::new())
                } else {
                    Recorded::Value(cores::conflict_countries(self, state)?)
                },
            });
            let location = buildings::State {
                session: game,
                pointer: state,
                body: &body,
                links: &links,
            };
            let (movement_infrastructure, railway, map) =
                self.movement(location, &infrastructure)?;
            state_rows.push(StateRow {
                id,
                owner,
                controller: body.field(0xcc)?,
                movement_infrastructure,
                manpower_available: body.field(MANPOWER + 0x10)?,
                manpower_locked: Recorded::Value(body.field(MANPOWER + 0x14)?),
                population: Recorded::Value(body.field(MANPOWER + 0x18)?),
                custom_name: body.text(self, state, 0x28)?,
                owner_name: body.text(self, state, 0xe8)?,
                category: Recorded::Value(category),
                infrastructure: Recorded::Value(map),
                continent: Recorded::Value(continent),
                railway_infrastructure: Recorded::Value(railway),
                best_vp_index: Recorded::Value(Some(body.field(BEST_VP_INDEX)?)),
                single_controller: Recorded::Value(Some(u32::from(
                    body.field::<i32>(cstate::CONTROLLER_GROUP_COUNT)? == 1,
                ))),
                marked_owners: Recorded::Value(marked),
            });
        }
        snapshot.tables.push(TableRows::States(state_rows));
        snapshot.tables.push(TableRows::StateFlags(state_flags));
        snapshot.record(
            TableId::StateBuildings,
            state_buildings.map(|data| TableRows::StateBuildings(data.rows)),
        );
        let mut names = Vec::new();
        let provinces = self.slots(game, engine_native::cgame_state::PROVINCES)?;
        let mut rows = Vec::with_capacity(provinces.len());
        let mut fort_weights = HashMap::new();
        let mut bunkers = HashMap::new();
        let province_type = self.site(PROVINCE)?;
        let status_type = self.site(BUILDING_STATUS)?;
        const BUILDINGS: usize = 0x1b0;
        const DEFINITION: usize = 0xd8;
        const NEIGHBOURS: usize = engine_native::cprovince::definition::NEIGHBOUR_COUNT;
        const DEFINITION_ID: usize = 0xc4 - NEIGHBOURS;
        const STATE_POINTER: usize = 0xe0;
        const CONTROLLER: usize = 0x1a8;
        const OWNER_AREA: usize = 0xf8;
        const BORDER_CONFLICT: usize = 0xd0;
        let mut bodies = Vec::with_capacity(provinces.len());
        let mut definitions = Vec::with_capacity(provinces.len());
        read_blocks::<0x224>(
            self.pid,
            provinces.get(1..).unwrap_or_default(),
            |index, province, body| {
                let id = index as u32 + 1;
                if body.pointer(0)? != province_type || body.pointer(BUILDINGS)? != status_type {
                    return Err("native province or building status type mismatch");
                }
                if body.field::<u32>(engine_native::cprovince::ID)? != id
                    || body.field::<u32>(BUILDINGS + 0x6c)? != id
                {
                    return Err("native province identity mismatch");
                }
                let pointer = body.pointer(DEFINITION)?;
                if pointer == 0 {
                    return Err("native province definition missing");
                }
                definitions.push(pointer + NEIGHBOURS);
                bodies.push((id, province, body));
                Ok(())
            },
        )?;
        snapshot.record(
            TableId::ProvinceUnitOrder,
            self.province_units(&bodies, provinces.len()),
        );
        snapshot.record(
            TableId::NavalProvinceCombats,
            self.province_combats(&bodies, provinces.len()),
        );
        let mut neighbours = vec![0; provinces.len()];
        read_blocks::<{ DEFINITION_ID + 16 }>(self.pid, &definitions, |index, _, definition| {
            let (id, province, ref body) = bodies[index];
            if definition.field::<u32>(DEFINITION_ID)? != id {
                return Err("native province definition identity mismatch");
            }
            neighbours[id as usize] = definition.field::<u32>(0)?;
            let state_pointer = body.pointer(STATE_POINTER)?;
            let (state, owner) = match state_pointer {
                0 => (0, 0),
                pointer => *owners
                    .get(&pointer)
                    .ok_or("native province points outside state roster")?,
            };
            let null_area = definition.field::<u8>(DEFINITION_ID + 0x0e)? & 3 == 1
                && body.pointer(OWNER_AREA)? == 0;
            if state != 0
                && let Ok(roster) = &mut cores
                && let Err(reason) = roster.province(province, state, id, body)
            {
                cores = Err(reason);
            }
            let conflict = body.field::<u64>(BORDER_CONFLICT)? != 0;
            if body.field::<u64>(engine_native::cprovince::NAME_OVERRIDE + 8)? != 0 {
                names.push(ProvinceNameRow {
                    province: id,
                    name: body.text(self, province, engine_native::cprovince::NAME_OVERRIDE)?,
                });
            }
            let controller = body.field::<u32>(CONTROLLER)?;
            let fort_positive = self.fort_sum(
                province + BUILDINGS,
                body,
                BUILDINGS,
                &mut province_buildings,
                &mut fort_weights,
            )? > 0;
            let fort_bunker = if fort_positive && (controller as i32) > 0 {
                *bunkers
                    .entry((state_pointer, controller))
                    .or_insert_with(|| {
                        supply::logistics::bunker(self, state_pointer, controller, &links).ok()
                    })
            } else {
                None
            };
            rows.push(ProvinceRow {
                id,
                state,
                owner,
                controller,
                victory_points: body.field(engine_native::cprovince::VICTORY_POINTS)?,
                fort_positive: u8::from(fort_positive),
                move_gate: u8::from(null_area) * ProvinceRow::MOVE_NULL_OWNER_AREA
                    | u8::from(conflict) * ProvinceRow::MOVE_BORDER_CONFLICT,
                port_sea: definition.field(DEFINITION_ID + 4)?,
                attack: Recorded::Value(Witnessed(None)),
                selected_areas: Recorded::Value(Retired),
                fort_bunker: Recorded::Value(fort_bunker),
                controller_area: Recorded::NotRecorded,
                owner_area: Recorded::NotRecorded,
                area_node: Recorded::NotRecorded,
            });
            Ok(())
        })?;
        if rows.is_empty() {
            return Err("empty native province roster");
        }
        snapshot.group(
            [TableId::RailCooldowns, TableId::RailEdges],
            self.railways(game, clock.row.hour, &provinces, &bodies, &neighbours),
        );
        snapshot.record(
            TableId::BorderConflicts,
            cores::conflict_groups(self, &bodies),
        );
        cores::areas(self, &bodies, &mut rows)?;
        snapshot.tables.push(TableRows::Provinces(rows));
        let cores = cores.and_then(|roster| roster.finish(self));
        if let Ok(rows) = &cores {
            snapshot.reads.extend(rows.iter().map(|row| SliceReadRow {
                table: TableId::StateCores.index() as u32,
                owner: row.state,
                sample_hour: clock.row.hour,
            }));
        }
        snapshot.record(TableId::StateCores, cores.map(TableRows::StateCores));
        snapshot.tables.push(TableRows::ProvinceNames(names));
        snapshot.record(
            TableId::ProvinceBuildings,
            province_buildings.map(|data| TableRows::ProvinceBuildings(data.rows)),
        );
        Ok(())
    }

    fn fort_sum<const N: usize>(
        &self,
        status: usize,
        body: &Block<N>,
        offset: usize,
        capture: &mut Result<buildings::Buildings>,
        weights: &mut HashMap<usize, i32>,
    ) -> Result<i32> {
        use buildings::{FORT_WEIGHT, OWNER, TEMPLATE};
        use engine_native::{cbuilding, cprovince::buildings::ACTIVE_BUILDINGS};
        if let Ok(buildings) = capture {
            match buildings.location(self, body, offset, status, true) {
                Ok(fort) => return Ok(fort),
                Err(reason) => *capture = Err(reason),
            }
        }
        let active = Array::from_header(body.field(offset + ACTIVE_BUILDINGS)?, 8)
            .ok_or("invalid native province building roster")?;
        let mut sum = 0_i32;
        for index in 0..active.count {
            let building = self.pointer(active.data, index as usize * 8)?;
            let body = Block::<{ TEMPLATE + 8 }>::read(self, building)?;
            if body.pointer(0)? != self.site(BUILDING)? || body.pointer(OWNER)? != status {
                return Err("native province building identity mismatch");
            }
            let template = body.pointer(TEMPLATE)?;
            let weight = match weights.entry(template) {
                std::collections::hash_map::Entry::Occupied(entry) => *entry.get(),
                std::collections::hash_map::Entry::Vacant(entry) => {
                    self.check(
                        template,
                        BUILDING_TEMPLATE,
                        "native building template type mismatch",
                    )?;
                    *entry.insert(self.field(template, FORT_WEIGHT)?)
                }
            };
            let healthy = body.field::<i16>(cbuilding::HEALTHY_LEVEL)?;
            sum = sum.wrapping_add(i32::from(healthy).wrapping_mul(weight));
        }
        Ok(sum)
    }
}

fn read_text(memory: &impl Memory, address: usize) -> Result<Vec<u8>> {
    let header = Block(read(memory, address).ok_or("invalid native game string")?);
    text_value(memory, address, header)
}

fn text_value(memory: &impl Memory, address: usize, header: Block<32>) -> Result<Vec<u8>> {
    let invalid = "invalid native game string";
    let data = header.pointer(0)?;
    let len = header.field::<u64>(8)? as usize;
    if data == address + 16 {
        let inline = &header.0[16..];
        if inline.get(len) != Some(&0) {
            return Err(invalid);
        }
        return Ok(inline[..len].to_vec());
    }
    let capacity = header.field::<u64>(16)? as usize;
    if data == 0 || len > capacity || data.checked_add(len).is_none() {
        return Err(invalid);
    }
    let mut text = Vec::new();
    text.try_reserve_exact(len + 1)
        .map_err(|_| "native game string is too large")?;
    text.resize(len + 1, 0);
    if !memory.copy(data, &mut text) || text.pop() != Some(0) {
        return Err(invalid);
    }
    Ok(text)
}
