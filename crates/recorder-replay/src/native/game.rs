mod air;
mod appearance;
mod buildings;
mod cores;
mod counters;
mod diplomacy;
mod equipment;
mod land;
mod modifiers;
mod naval;
mod politics;
mod progress;
mod projects;
mod research;
mod resources;
mod supply;
mod weather;

use engine_native::cproduction_status as production;
use engine_native_memory::{Memory, country_identity::Country, cpdx_array::Array, memory::Raw, read};
use engine_sites::{Rva, linux::Located};
use replay_data::{
    cadence,
    identity::is_campaign_uuid,
    rows::{
        CampaignRow, ClockRow, CountryLinkRow, CountryRow, HumanControllerRow, LocalPlayerRow, PlayerRow,
        ProvinceNameRow, ProvinceRow, Recorded, SliceReadRow, StateFlagRow, StateRow, TableId, TableRows,
    },
};
pub(super) use research::ResearchHistory;
use std::{collections::HashMap, fs::File, os::unix::fs::FileExt};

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
const SPEED: usize = 0x4b4;
const TICK_BUSY: usize = 0x4b8;
const CAMPAIGN_SEED: usize = 0x710;
const CAMPAIGN_ID: usize = 0x718;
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
    template: usize,
    maximum: i32,
    per_level: i64,
    ordinal: Option<u32>,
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
        let address = object.checked_add(offset).ok_or("invalid native text offset")?;
        text_value(memory, address, Block(self.field(offset)?))
    }

    fn pointer(&self, offset: usize) -> Result<usize> {
        pointer_value(self.field(offset)?)
    }
}

// Preserve original slot indices across holes. Never decode a short kernel read.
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
        remote.extend(pointers.iter().filter(|&&p| p != 0).map(|&pointer| libc::iovec {
            iov_base: pointer as *mut libc::c_void,
            iov_len: N,
        }));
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
    pub pid: libc::pid_t,
    pub image: Located,
    pub memory: File,
}

#[derive(Default)]
pub(super) struct Snapshot {
    pub tables: Vec<TableRows>,
    pub unavailable: Vec<(TableId, &'static str)>,
    pub research: ResearchHistory,
    reads: Vec<SliceReadRow>,
}

impl Snapshot {
    fn extend(&mut self, part: Self) {
        self.tables.extend(part.tables);
        self.unavailable.extend(part.unavailable);
        self.reads.extend(part.reads);
    }

    fn include(&mut self, part: Self, outcome: Result<()>, tables: &[TableId]) {
        match outcome {
            Ok(()) => self.extend(part),
            Err(reason) => self.unavailable.extend(tables.iter().map(|&table| (table, reason))),
        }
    }

    fn scheduled(&mut self, table: TableId, hour: i32, full: bool, read: impl FnOnce() -> Result<TableRows>) {
        let rows = if cadence::should_walk(table, hour, full) {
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
        self.memory.read_exact_at(destination, address as u64).is_ok()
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
    fn same_session(&self, previous: &Self) -> bool {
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
        if header.pointer(0)? != self.site(class)? || handle as u32 != expected || handle >> 32 == 0 {
            return Err("invalid referenced native game object");
        }
        Ok(handle)
    }

    fn province_id(&self, pointer: usize, provinces: Array) -> Result<u32> {
        self.check(pointer, PROVINCE, "invalid native unit province")?;
        let id = self.field(pointer, engine_native::cprovince::ID)?;
        let slot = provinces.element(id, 8).ok_or("native unit province outside roster")?;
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
        self.check(idler, IN_GAME_IDLER, "native game clock is outside a campaign")?;
        engine_native_air::command_inputs::idler_paused(self, idler)
    }

    pub fn clock(&self) -> Result<Option<Clock>> {
        let state = self.pointer(self.site(CURRENT_GAME)?, 0)?;
        if state == 0 || self.field::<u8>(state, TICK_BUSY)? != 0 {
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
        if self.field::<u8>(state, TICK_BUSY)? != 0
            || self.pointer(self.site(CURRENT_GAME)?, 0)? != state
            || self.field::<i32>(state, CURRENT_DATE + 8)? != row.hour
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

    pub fn snapshot(&self, clock: &Clock, previous: Option<&ResearchHistory>) -> Result<Snapshot> {
        let state = clock.state;
        let mut snapshot = Snapshot {
            tables: vec![
                TableRows::Clock(vec![clock.row.clone()]),
                TableRows::Campaign(vec![CampaignRow {
                    id: clock.campaign.clone(),
                }]),
                TableRows::LocalPlayer(vec![LocalPlayerRow {
                    country: self.field(state, LOCAL_PLAYER)?,
                    observer_country: self.field(state, OBSERVED_COUNTRY)?,
                }]),
            ],
            ..Snapshot::default()
        };
        snapshot.record(TableId::Players, self.players(state).map(TableRows::Players));
        let mut territory = Snapshot::default();
        let mut air_rows = Snapshot::default();
        let (air_result, territory_result, weather) = std::thread::scope(|scope| -> Result<_> {
            let regions = scope.spawn(|| self.territory(clock, previous.is_none(), &mut territory));
            let air = scope.spawn(|| self.air(clock, previous.is_none(), &mut air_rows));
            let countries = scope.spawn(|| self.countries(clock, previous, &mut snapshot));
            let weather = weather::stable(
                || self.weather(state),
                || !countries.is_finished() || !regions.is_finished() || !air.is_finished(),
            );
            countries.join().map_err(|_| "native country reader stopped")??;
            let air_result = air.join().map_err(|_| "native air reader stopped")?;
            if let Err(reason) = weather
                && weather::refreshing(reason)
            {
                return Err(reason);
            }
            let territory_result = regions.join().map_err(|_| "native territory reader stopped")?;
            Ok((air_result, territory_result, weather))
        })?;
        snapshot.group([TableId::WeatherProvinces, TableId::WeatherRegions], weather);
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
                TableId::ProvinceBuildings,
            ],
        );
        snapshot
            .tables
            .push(TableRows::SliceReads(std::mem::take(&mut snapshot.reads)));
        Ok(snapshot)
    }

    fn players(&self, state: usize) -> Result<Vec<PlayerRow>> {
        let players = self.array(state, 0xf8, 0xa0)?;
        let mut rows = Vec::new();
        for ordinal in 0..players.count {
            let player = players.element(ordinal, 0xa0).ok_or("native player outside roster")?;
            self.check(player, HUMAN, "native player type mismatch")?;
            let mut name = self.text(player + 0x40)?;
            if name == self.text(player + 0x20)? {
                name.clear();
            }
            rows.push(PlayerRow {
                ordinal: ordinal.into(),
                id: self.field(player, 0x98)?,
                country: self.field(player, 0x70)?,
                flags: self.field(player, 0x94)?,
                name,
                user: Default::default(),
            });
        }
        rows.sort_by_key(|player| player.id as u32);
        Ok(rows)
    }

    fn countries(&self, clock: &Clock, previous: Option<&ResearchHistory>, snapshot: &mut Snapshot) -> Result<()> {
        use engine_native::cgame_state::{COUNTRIES, COUNTRY_LINKS, COUNTRY_TAGS, HUMAN_STATUS};
        let state = clock.state;
        let hour = clock.row.hour;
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
        let (boundary, reserved) = self.reserved_naming(slots, links, tags)?;
        let mut politics = politics::Politics::default();
        let provinces = self.array(state, engine_native::cgame_state::PROVINCES, 8)?;
        let mut factories = Vec::new();
        let mut sources = Vec::new();
        let vtables = factories::vtables(self)?;
        let canonical = |id| self.field::<u32>(links.element(id, 4).ok_or("native country link missing")?, 0);
        for id in 1..links.count {
            let canonical_slot = canonical(id)?;
            if canonical_slot == 0 {
                continue;
            }
            let address = slots
                .element(canonical_slot, 8)
                .ok_or("native country link outside roster")?;
            let pointer = self.pointer(address, 0)?;
            let body = CountryBody::read(self, pointer)?;
            if body.pointer(0)? != self.site(COUNTRY)? {
                return Err("native country type mismatch");
            }
            let current = body.field::<u32>(engine_native::ccountry::ID)?;
            if canonical(current)? != canonical_slot || canonical(canonical_slot)? != canonical_slot {
                return Err("inconsistent native country aliases");
            }
            mappings.push(CountryLinkRow { id, canonical_slot });
            if id != current {
                continue;
            }
            let country = Country {
                id,
                canonical_slot,
                pointer,
            };
            roster.push(country);
            let tag = self.text(tags.element(id, 32).ok_or("missing native country tag")?)?;
            if tag.is_empty() {
                return Err("empty native country tag");
            }
            let status = self.political_status(pointer)?;
            let diplomacy = self.diplomacy(pointer)?;
            diplomatic_statuses.push((country, diplomacy));
            countries.push(self.country(country, tag, status, &body)?);
            politics.country(self, country, status, diplomacy)?;
            appearances.push(self.appearance(country, tags, boundary, diplomacy, status, &body)?);
            controllers.push(HumanControllerRow {
                country: id,
                count: self.field(humans.data, canonical_slot as usize)?,
            });
            let status = body.pointer(COUNTRY_PRODUCTION)?;
            let production =
                Block::<{ production::MILITARY_FACTORIES + production::FACTORY_SPAN }>::read(self, status)?;
            let totals = production::decode_factories(
                &vtables,
                country,
                production.field(0)?,
                production.field(production::COUNTRY)?,
                &production.0[production::MILITARY_FACTORIES..],
                3,
            )?;
            sources.push((id, status));
            factories.push(factories::row(totals));
        }
        if countries.is_empty() {
            return Err("empty native country roster");
        }
        let full = previous.is_none();
        let mut military = Snapshot::default();
        let mut battles = Snapshot::default();
        let mut production = Snapshot::default();
        let mut government = Snapshot::default();
        let mut navy = naval::Navy::default();
        let mut naval_result = Ok(());
        let mut land_result = Ok(());
        rayon::scope(|scope| {
            scope.spawn(|_| {
                naval_result = roster
                    .iter()
                    .try_for_each(|&country| navy.country(self, country, provinces));
            });
            scope.spawn(|_| {
                let mut land = land::Land::default();
                land_result = roster
                    .iter()
                    .try_for_each(|&country| land.country(self, country, links, provinces))
                    .map(|()| {
                        military.scheduled(TableId::DivisionEquipment, hour, full, || {
                            self.division_equipment(&land.equipment)
                        });
                        military.record(TableId::DivisionCensus, land.census(&roster, links.count));
                        land.publish(self, &mut military);
                    });
            });
            scope.spawn(|_| {
                self.battles(state, provinces, &mut battles);
                self.supply(state, &roster, links, hour, full, &mut battles);
                self.projects(&roster, links, provinces.count, hour, full, &mut battles);
                battles.record(
                    TableId::NavalBases,
                    self.naval_bases(state, provinces, tags, &reserved.tag),
                );
            });
            scope.spawn(|_| {
                self.diplomacy_tables(state, &diplomatic_statuses, links, hour, &mut government);
                self.modifiers(&roster, hour, full, &mut government);
                government.scheduled(TableId::CountryCounterInputs, hour, full, || {
                    self.country_counters(state, &roster)
                });
                self.air_rosters(&roster, hour, full, &mut government);
                self.progress(&roster, hour, full, &mut government);
            });
            scope.spawn(|_| {
                self.resources(&roster, links, &mut production);
                production.group(
                    [TableId::DivisionTemplates, TableId::DivisionTemplateIcons],
                    self.templates(&roster),
                );
                production.record(TableId::CountryTemplateState, self.template_states(&roster, links));
                production.scheduled(TableId::ProductionLines, hour, full, || self.production_lines(&sources));
                production.scheduled(TableId::Stockpiles, hour, full, || self.stockpiles(&sources));
            });
            self.research(&roster, &mut countries, hour, previous, snapshot);
        });
        snapshot.extend(battles);
        snapshot.extend(government);
        snapshot.extend(production);
        snapshot.include(military, land_result, land::TABLES);
        snapshot.group(
            [TableId::Fleets, TableId::TaskForces, TableId::Ships],
            naval_result.map(|()| navy.tables()),
        );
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
        Ok(())
    }

    fn political_status(&self, pointer: usize) -> Result<usize> {
        use engine_native_parts::cpolitical_status_layout as status;
        let politics = self.pointer(pointer, COUNTRY_POLITICS)?;
        self.check(politics, POLITICAL_STATUS, "native political status type mismatch")?;
        if self.pointer(politics, status::COUNTRY)? != pointer {
            return Err("native political status country mismatch");
        }
        Ok(politics)
    }

    fn country(&self, country: Country, tag: Vec<u8>, politics: usize, body: &CountryBody) -> Result<CountryRow> {
        let Country { id, canonical_slot, .. } = country;
        let political_power_raw =
            Some(self.field(politics, engine_native_parts::cpolitical_status_layout::POLITICAL_POWER)?);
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
        let definition = Block::<0x2bc>::read(self, template)?;
        if definition.pointer(0)? != self.site(BUILDING_TEMPLATE)? {
            return Err("native infrastructure template mismatch");
        }
        let mut maximum = definition.field::<i32>(0x294)?;
        if maximum < 1 {
            maximum = definition.field(0x290)?;
        }
        if maximum < 1 {
            let levels = self.site(MAX_BUILDING_LEVELS)?;
            self.check(levels + 8, MAX_BUILDING_LEVELS_TYPE, "native building limit mismatch")?;
            maximum = self.field(levels, 0)?;
        }
        let impact = self.site(INFRASTRUCTURE_MOVEMENT_SPEED_IMPACT)?;
        self.check(
            impact + 8,
            INFRASTRUCTURE_IMPACT_TYPE,
            "native infrastructure movement define mismatch",
        )?;
        Ok(Infrastructure {
            template,
            maximum,
            per_level: self.field(impact, 0)?,
            ordinal: (definition.0[0x18] != 0).then(|| definition.field(0x2b8)).transpose()?,
        })
    }

    fn movement(&self, state: usize, body: &StateBody, infrastructure: &Infrastructure) -> Result<i64> {
        use engine_native::cprovince::buildings;
        let indices = Array::from_header(body.field(STATE_BUILDINGS + buildings::BUILDING_INDICES)?, 4)
            .ok_or("invalid native state building indices")?;
        let mut level = 0;
        if let Some(ordinal) = infrastructure.ordinal
            && indices.count != 0
        {
            let field = indices
                .element(ordinal, 4)
                .ok_or("native infrastructure index missing")?;
            let index = self.field::<i32>(field, 0)?;
            if index != buildings::NO_BUILDING_INDEX {
                let roster = Array::from_header(body.field(STATE_BUILDINGS + buildings::BUILDINGS)?, 8)
                    .ok_or("invalid native state buildings")?;
                let address = roster.element(index as u32, 8).ok_or("native infrastructure missing")?;
                let building = Block::<0x1c8>::read(self, self.pointer(address, 0)?)?;
                if building.pointer(0)? != self.site(BUILDING)?
                    || building.pointer(0x1c0)? != infrastructure.template
                    || building.pointer(0x1b8)? != state + STATE_BUILDINGS
                {
                    return Err("native infrastructure identity mismatch");
                }
                level = i32::from(building.field::<i16>(engine_native_parts::cbuilding::HEALTHY_LEVEL)?);
            }
        }
        Ok(engine_native::cstate::infrastructure_value(
            infrastructure.maximum,
            level,
            infrastructure.per_level,
        ))
    }

    fn territory(&self, clock: &Clock, full: bool, snapshot: &mut Snapshot) -> Result<()> {
        let game = clock.state;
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
            if body.field::<u32>(0x48)? != id || body.pointer(MANPOWER + 8)? != state || body.field::<u32>(0x18c)? != id
            {
                return Err("native state identity mismatch");
            }
            let owner = body.field(0xc8)?;
            if let Ok(buildings) = &mut state_buildings
                && let Err(reason) = buildings.location(self, &body, STATE_BUILDINGS, state + STATE_BUILDINGS, false)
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
                    self.check(category, STATE_CATEGORY, "native state category type mismatch")?;
                    Some(self.field(category, 8)?)
                }
            };
            let active = body.field::<u8>(BORDER_CONFLICT_ACTIVE)?;
            state_flags.push(StateFlagRow {
                state: id,
                demilitarized: body.field(DEMILITARIZED)?,
                border_conflict_active: Recorded::Value(active),
                border_conflict_countries: if active == 0 {
                    Recorded::Value(Vec::new())
                } else {
                    Recorded::NotRecorded
                },
            });
            state_rows.push(StateRow {
                id,
                owner,
                controller: body.field(0xcc)?,
                movement_infrastructure: self.movement(state, &body, &infrastructure)?,
                manpower_available: body.field(MANPOWER + 0x10)?,
                manpower_locked: Recorded::Value(body.field(MANPOWER + 0x14)?),
                population: Recorded::Value(body.field(MANPOWER + 0x18)?),
                custom_name: body.text(self, state, 0x28)?,
                owner_name: body.text(self, state, 0xe8)?,
                category: Recorded::Value(category),
                infrastructure: Recorded::NotRecorded,
                continent: Recorded::NotRecorded,
                railway_infrastructure: Recorded::NotRecorded,
                best_vp_index: Recorded::Value(Some(body.field(BEST_VP_INDEX)?)),
                single_controller: Recorded::NotRecorded,
                marked_owners: Recorded::NotRecorded,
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
        let province_type = self.site(PROVINCE)?;
        let status_type = self.site(BUILDING_STATUS)?;
        const BUILDINGS: usize = 0x1b0;
        const DEFINITION: usize = 0xd8;
        const DEFINITION_ID: usize = 0xc4;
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
                if body.field::<u32>(engine_native::cprovince::ID)? != id || body.field::<u32>(BUILDINGS + 0x6c)? != id
                {
                    return Err("native province identity mismatch");
                }
                let pointer = body.pointer(DEFINITION)?;
                if pointer == 0 {
                    return Err("native province definition missing");
                }
                definitions.push(pointer + DEFINITION_ID);
                bodies.push((id, province, body));
                Ok(())
            },
        )?;
        snapshot.record(
            TableId::ProvinceUnitOrder,
            self.province_units(&bodies, provinces.len()),
        );
        read_blocks::<16>(self.pid, &definitions, |index, _, definition| {
            let (id, province, ref body) = bodies[index];
            if definition.field::<u32>(0)? != id {
                return Err("native province definition identity mismatch");
            }
            let active = Array::from_header(body.field(BUILDINGS + 0x50)?, 8)
                .ok_or("invalid native province building roster")?;
            if let Ok(buildings) = &mut province_buildings
                && let Err(reason) = buildings.location(self, body, BUILDINGS, province + BUILDINGS, true)
            {
                province_buildings = Err(reason);
            }
            let (state, owner) = match body.pointer(STATE_POINTER)? {
                0 => (0, 0),
                pointer => *owners
                    .get(&pointer)
                    .ok_or("native province points outside state roster")?,
            };
            let null_area = definition.field::<u8>(0x0e)? & 3 == 1 && body.pointer(OWNER_AREA)? == 0;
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
            rows.push(ProvinceRow {
                id,
                state,
                owner,
                controller: body.field(CONTROLLER)?,
                victory_points: body.field(engine_native::cprovince::VICTORY_POINTS)?,
                fort_positive: u8::from(self.fort_sum(province + BUILDINGS, active, &mut fort_weights)? > 0),
                move_gate: u8::from(null_area) * ProvinceRow::MOVE_NULL_OWNER_AREA
                    | u8::from(conflict) * ProvinceRow::MOVE_BORDER_CONFLICT,
                port_sea: definition.field(4)?,
                attack: Recorded::NotRecorded,
                selected_areas: Recorded::NotRecorded,
                fort_bunker: Recorded::NotRecorded,
                controller_area: Recorded::NotRecorded,
                owner_area: Recorded::NotRecorded,
                area_node: Recorded::NotRecorded,
            });
            Ok(())
        })?;
        if rows.is_empty() {
            return Err("empty native province roster");
        }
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

    fn fort_sum(&self, status: usize, active: Array, weights: &mut HashMap<usize, i32>) -> Result<i32> {
        const HEALTHY: usize = 0x42;
        const STATUS: usize = 0x1b8;
        const TEMPLATE: usize = 0x1c0;
        const FORT_WEIGHT: usize = 0x2e0;
        let mut sum = 0_i32;
        for index in 0..active.count {
            let building = self.pointer(active.data, index as usize * 8)?;
            let body = Block::<{ TEMPLATE + 8 }>::read(self, building)?;
            if body.pointer(0)? != self.site(BUILDING)? || body.pointer(STATUS)? != status {
                return Err("native province building identity mismatch");
            }
            let template = body.pointer(TEMPLATE)?;
            let weight = match weights.entry(template) {
                std::collections::hash_map::Entry::Occupied(entry) => *entry.get(),
                std::collections::hash_map::Entry::Vacant(entry) => {
                    self.check(template, BUILDING_TEMPLATE, "native building template type mismatch")?;
                    *entry.insert(self.field(template, FORT_WEIGHT)?)
                }
            };
            let healthy = body.field::<i16>(HEALTHY)?;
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

#[test]
fn recorder_oracle_native_failed_roster_discards_partial_data_and_keeps_other_readings() {
    let mut snapshot = Snapshot::default();
    snapshot.tables.push(TableRows::Clock(vec![ClockRow::default()]));
    let mut roster = Snapshot::default();
    roster.tables.push(TableRows::AirBaseRegistrations(Vec::new()));
    roster.reads.push(SliceReadRow {
        table: TableId::AirBases.index() as u32,
        owner: 1,
        sample_hour: 20,
    });
    let reason = "native wing identity or pool mismatch";
    let tables = [TableId::AirBaseRegistrations, TableId::AirBases, TableId::AirWings];
    snapshot.include(roster, Err(reason), &tables);
    assert!(matches!(snapshot.tables.as_slice(), [TableRows::Clock(_)]));
    assert!(snapshot.reads.is_empty());
    assert_eq!(snapshot.unavailable, tables.map(|table| (table, reason)));
}

#[test]
fn recorder_oracle_native_daily_reads_restart_after_a_gap_or_load() {
    let mut clock = Clock {
        state: 1,
        campaign: vec![1],
        paused: Some(false),
        row: ClockRow {
            hour: 1,
            ..Default::default()
        },
    };
    let previous = Clock {
        state: clock.state,
        campaign: clock.campaign.clone(),
        paused: Some(true),
        row: ClockRow::default(),
    };
    let read = |clock: &Clock| {
        let mut snapshot = Snapshot::default();
        snapshot.scheduled(TableId::Stockpiles, clock.row.hour, !clock.follows(&previous), || {
            Ok(TableRows::Stockpiles(Vec::new()))
        });
        snapshot
    };
    assert_eq!(
        read(&clock).unavailable,
        [(TableId::Stockpiles, cadence::SKIPPED_REASON)]
    );
    clock.row.hour = 3;
    assert_eq!(read(&clock).tables.len(), 1);
    clock.row.hour = 1;
    clock.row.play_session_started_at += 1;
    assert_eq!(read(&clock).tables.len(), 1);
}

#[test]
fn recorder_oracle_native_text_is_copied_with_its_terminator() {
    use engine_native_memory::memory::{CountedMemory, ReadCounts, SliceMemory};

    let base = 0x1000_usize;
    for (offset, value, reads) in [(16, &b"country"[..], 1), (32, &b"an extended name"[..], 2)] {
        let mut data = vec![0; 32.max(offset + value.len() + 1)];
        data[..8].copy_from_slice(&(base + offset).to_le_bytes());
        data[8..16].copy_from_slice(&value.len().to_le_bytes());
        data[16..24].copy_from_slice(&value.len().to_le_bytes());
        data[offset..offset + value.len()].copy_from_slice(value);
        let memory = CountedMemory::new(SliceMemory { base, bytes: &data });
        ReadCounts::take_current();
        assert_eq!(read_text(&memory, base).unwrap(), value);
        assert_eq!(ReadCounts::take_current().copy_calls, reads);
        let object = Block::<32>(data[..32].try_into().unwrap());
        let text = object.text(&memory, base, 0).unwrap();
        assert_eq!(text, value);
        assert_eq!(ReadCounts::take_current().copy_calls, reads - 1);
        data[offset + value.len()] = b'X';
        assert!(read_text(&SliceMemory { base, bytes: &data }, base).is_err());
    }
}
