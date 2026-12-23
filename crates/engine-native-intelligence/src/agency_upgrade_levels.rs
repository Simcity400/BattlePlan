
use engine_native_memory::{
    Memory,
    cpdx_array::{self, Array},
    read,
    walk::Outcome,
};
use engine_native::cpdx_lexer;
use engine_native::{ccountry, cfaction, cproduction_status};
use engine_native_parts::{cdiplomacy_status_layout, civ_factory_consumer};
use engine_native::{modifier_accumulator, modifier_definition::NamedKey};
use crate::cintelligence_agency;

pub const ACQUIRED: usize = 0x60;
pub const ENTRY_STRIDE: usize = 16;
pub use crate::{
    agency_upgrade_branch::{UPGRADES as BRANCH_UPGRADES, VTABLE_RVA as BRANCH_VTABLE_RVA},
    agency_upgrade_branch_database::{
        DEFINITIONS as DATABASE_UPGRADES, ITEMS as DATABASE_BRANCHES,
        SINGLETON_RVA as DATABASE_RVA, VTABLE_RVA as DATABASE_VTABLE_RVA,
    },
    cagency_upgrade::{
        BRANCH as DEFINITION_BRANCH, TOKEN, VALID, VTABLE_RVA as DEFINITION_VTABLE_RVA,
    },
};

pub const STATUS_COUNT: usize = 15;
pub const AUTHENTICATED: u8 = 0;
pub const NULL_DEFINITION: u8 = 1;
pub const DATABASE_UNAVAILABLE: u8 = 2;
pub(crate) const DATABASE_UNSUPPORTED: u8 = 3;
pub(crate) const CATALOG_CAPACITY: u8 = 4;
pub const DEFINITION_NOT_REGISTERED: u8 = 5;
pub(crate) const DEFINITION_VTABLE_MISMATCH: u8 = 6;
pub(crate) const DEFINITION_INVALID: u8 = 7;
pub(crate) const DEFINITION_UNREADABLE: u8 = 8;
pub(crate) const BRANCH_UNAVAILABLE: u8 = 9;
pub(crate) const BRANCH_OWNER_MISMATCH: u8 = 10;
pub(crate) const UPGRADE_TOKEN_UNAVAILABLE: u8 = 11;
pub(crate) const BRANCH_TOKEN_UNAVAILABLE: u8 = 12;
pub(crate) const LEXER_CHANGED: u8 = 13;
pub(crate) const DUPLICATE_MEMBERSHIP: u8 = 14;

pub fn status_name(status: u8) -> &'static str {
    match status {
        AUTHENTICATED => "authenticated agency upgrade branch membership",
        NULL_DEFINITION => "agency upgrade definition pointer is null",
        DATABASE_UNAVAILABLE => "agency upgrade database unreadable or invalid",
        DATABASE_UNSUPPORTED => "agency upgrade database form unsupported",
        CATALOG_CAPACITY => "agency upgrade identity catalog capacity exceeded",
        DEFINITION_NOT_REGISTERED => {
            "agency upgrade definition not registered in a database branch"
        }
        DEFINITION_VTABLE_MISMATCH => "agency upgrade definition vtable unsupported",
        DEFINITION_INVALID => "agency upgrade definition valid byte is zero",
        DEFINITION_UNREADABLE => "agency upgrade definition fields unreadable",
        BRANCH_UNAVAILABLE => "agency upgrade database branch identity unavailable",
        BRANCH_OWNER_MISMATCH => "agency upgrade stored owner differs from database member branch",
        UPGRADE_TOKEN_UNAVAILABLE => "agency upgrade lexical token unavailable",
        BRANCH_TOKEN_UNAVAILABLE => "agency upgrade branch lexical token unavailable",
        LEXER_CHANGED => "agency upgrade lexical dictionary changed during read",
        DUPLICATE_MEMBERSHIP => {
            "agency upgrade definition pointer repeated in database branch membership"
        }
        _ => "unknown agency upgrade identity status",
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub country: u32,
    pub ordinal: u32,
    pub definition_pointer: u64,
    pub branch_pointer: u64,
    pub upgrade_token: Option<u32>,
    pub branch_token: Option<u32>,
    pub level: i32,
    pub identity_status: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Current {
    pub upgrade_token: Option<u32>,
    pub branch_token: Option<u32>,
    pub level: Option<i32>,
    pub identity_status: u8,
    pub time_modifier_raw: Option<i64>,
    pub factory_use_raw: Option<i64>,
    pub factories_available: Option<i32>,
    pub shared_slots: Option<i32>,
}

impl Default for Current {
    fn default() -> Self {
        Self {
            upgrade_token: None,
            branch_token: None,
            level: None,
            identity_status: NULL_DEFINITION,
            time_modifier_raw: None,
            factory_use_raw: None,
            factories_available: None,
            shared_slots: None,
        }
    }
}

pub(crate) const UPGRADE_TIME_MODIFIER: &[u8] = b"agency_upgrade_time";
pub(crate) const FACTORY_USE_MODIFIER: &[u8] = b"civilian_factory_use";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Refusal {
    pub country: u32,
    pub ordinal: u32,
    pub definition_pointer: u64,
    pub branch_pointer: u64,
    pub upgrade_token: Option<u32>,
    pub branch_token: Option<u32>,
    pub identity_status: u8,
}

pub struct Walk {
    pub outcome: Outcome,
    pub required_rows: usize,
    pub refused_rows: u32,
    pub omitted_rows: u32,
    pub first_refused: Option<Refusal>,
    pub refusal_counts: [u32; STATUS_COUNT],
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Demand {
    pub rows: usize,
    pub catalog: usize,
}

pub fn native_demand(
    memory: &impl Memory,
    base: usize,
    state: usize,
) -> Result<Demand, &'static str> {
    let countries = ccountry::Reader::new(memory, base, state)?;
    let mut demand = Demand::default();
    for slot in 1..countries.count() {
        let Some(country) = countries.at(slot)? else {
            continue;
        };
        let Some(agency) = cintelligence_agency::root(memory, base, country)? else {
            continue;
        };
        let acquired = array(memory, agency, ACQUIRED, ENTRY_STRIDE)?;
        demand.rows = demand
            .rows
            .checked_add(acquired.count as usize)
            .ok_or("agency upgrade row demand overflow")?;
    }
    if demand.rows != 0 {
        let (_, branches) = database(memory, base)?;
        branches_each(memory, base, branches, |_, members| {
            demand.catalog = demand
                .catalog
                .checked_add(members.count as usize)
                .ok_or("agency upgrade catalog demand overflow")?;
            Ok(())
        })?;
    }
    Ok(demand)
}

#[derive(Debug, Default, Clone, Copy)]
struct Identity {
    pointer: usize,
    branch_pointer: u64,
    upgrade_token: Option<u32>,
    branch_token: Option<u32>,
    status: u8,
}

pub struct Catalog {
    definitions: Vec<Identity>,
    growing: bool,
    len: usize,
    required: usize,
    prepared: bool,
    unavailable: Option<u8>,
    witness: Option<cpdx_lexer::PreparedWitness>,
    upgrade_time: NamedKey,
    factory_use: NamedKey,
}

impl Catalog {
    pub fn new(definition_capacity: usize) -> Self {
        Self {
            definitions: engine_allocation::owned_vec(engine_allocation::default_vec(
                definition_capacity,
            )),
            growing: false,
            len: 0,
            required: 0,
            prepared: false,
            unavailable: None,
            witness: None,
            upgrade_time: NamedKey::new(UPGRADE_TIME_MODIFIER),
            factory_use: NamedKey::new(FACTORY_USE_MODIFIER),
        }
    }
    pub fn capacity(&self) -> usize {
        self.definitions.len()
    }
    pub fn required_capacity(&self) -> usize {
        self.required
    }
    pub fn allocated_bytes(&self) -> usize {
        self.definitions.capacity() * std::mem::size_of::<Identity>()
    }
    pub fn resize(&mut self, definition_capacity: usize) {
        if engine_allocation::resize_default(&mut self.definitions, definition_capacity).is_err() {
            return;
        }
        self.reset();
    }
    fn reset(&mut self) {
        self.len = 0;
        self.required = 0;
        self.prepared = false;
        self.unavailable = None;
        self.witness = None;
    }
    fn prepare(&mut self, memory: &impl Memory, base: usize) {
        if self.prepared {
            return;
        }
        self.prepared = true;
        let result = (|| {
            let (globals, branches) = database(memory, base).map_err(|reason| match reason {
                "agency upgrade database vtable mismatch"
                | "agency upgrade database has no native null object slot" => DATABASE_UNSUPPORTED,
                _ => DATABASE_UNAVAILABLE,
            })?;
            let (tokens, witness) = cpdx_lexer::TokenNames::witnessed(memory, base)
                .map_err(|_| UPGRADE_TOKEN_UNAVAILABLE)?;
            self.witness = Some(witness);
            branches_each(memory, base, branches, |branch, members| {
                self.required = self
                    .required
                    .checked_add(members.count as usize)
                    .ok_or("agency upgrade catalog demand overflow")?;
                if self.growing {
                    engine_native_memory::walk::Buffer::Growing(&mut self.definitions).ensure(self.required)?;
                }
                let branch_token = token(memory, tokens, branch).ok();
                cpdx_array::pointers(
                    memory,
                    members,
                    "agency upgrade branch member unreadable",
                    |_, pointer| {
                        if self.len < self.definitions.len() {
                            self.definitions[self.len] =
                                identity(memory, base, tokens, pointer, branch, branch_token);
                            self.len += 1;
                        }
                        Ok(())
                    },
                )
            })
            .map_err(|_| BRANCH_UNAVAILABLE)?;
            if self.required > self.definitions.len() {
                return Err(CATALOG_CAPACITY);
            }
            self.definitions[..self.len].sort_unstable_by_key(|definition| definition.pointer);
            for index in 1..self.len {
                if self.definitions[index - 1].pointer == self.definitions[index].pointer {
                    self.definitions[index - 1].status = DUPLICATE_MEMBERSHIP;
                    self.definitions[index].status = DUPLICATE_MEMBERSHIP;
                }
            }
            let globals = globals
                .slice(1, globals.count - 1, 8)
                .map_err(|_| DATABASE_UNSUPPORTED)?;
            cpdx_array::pointers(
                memory,
                globals,
                "agency upgrade global pointer unreadable",
                |_, pointer| {
                    if self.definitions[..self.len]
                        .binary_search_by_key(&pointer, |d| d.pointer)
                        .is_err()
                    {
                        return Err("agency upgrade global definition has no branch membership");
                    }
                    Ok(())
                },
            )
            .map_err(|_| DATABASE_UNSUPPORTED)?;
            Ok(())
        })();
        self.unavailable = result.err();
    }
    fn resolve(&self, pointer: usize) -> Identity {
        let fallback = Identity {
            pointer,
            status: self.unavailable.unwrap_or(DEFINITION_NOT_REGISTERED),
            ..Default::default()
        };
        if pointer == 0 {
            return Identity {
                status: NULL_DEFINITION,
                ..fallback
            };
        }
        if self.unavailable.is_some() {
            return fallback;
        }
        self.definitions[..self.len]
            .binary_search_by_key(&pointer, |d| d.pointer)
            .map(|index| self.definitions[index])
            .unwrap_or(fallback)
    }
}

pub(crate) struct Capture<'a> {
    output: engine_native_memory::walk::Buffer<'a, Row>,
    catalog: &'a mut Catalog,
    len: usize,
    required_rows: usize,
    shortages: u32,
    refused_rows: u32,
    observed_rows: u32,
    refusal_counts: [u32; STATUS_COUNT],
    first_refused: Option<Refusal>,
    first_row: Option<Row>,
    failure: Option<&'static str>,
}

impl<'a> Capture<'a> {
    pub(crate) fn new_buffer(
        output: engine_native_memory::walk::Buffer<'a, Row>,
        catalog: &'a mut Catalog,
    ) -> Self {
        catalog.reset();
        catalog.growing = output.is_growing();
        Self {
            output,
            catalog,
            len: 0,
            required_rows: 0,
            shortages: 0,
            refused_rows: 0,
            observed_rows: 0,
            refusal_counts: [0; STATUS_COUNT],
            first_refused: None,
            first_row: None,
            failure: None,
        }
    }
    pub(crate) fn failed(&mut self, reason: &'static str) {
        self.failure.get_or_insert(reason);
    }
    pub(crate) fn agency<M: Memory>(
        &mut self,
        memory: &M,
        base: usize,
        countries: &ccountry::Reader<'_, M>,
        country: engine_native_memory::country_identity::Country,
        agency: usize,
        current: usize,
    ) -> Current {
        let acquired = self.acquired(memory, base, country.id, agency, current);
        if current == 0 {
            return Current::default();
        }
        self.catalog.prepare(memory, base);
        let identity = self.catalog.resolve(current);
        let modifier = |key: &mut NamedKey| {
            key.get(memory, base)
                .ok()
                .flatten()
                .zip(country.pointer.checked_add(engine_native_memory::country_identity::MODIFIER_ACCUMULATOR))
                .and_then(|(key, accumulator)| {
                    modifier_accumulator::lookup_effective_at(memory, base, accumulator, key).ok()
                })
                .map(|value| value.effective)
        };
        Current {
            upgrade_token: identity.upgrade_token,
            branch_token: identity.branch_token,
            level: acquired.map(|level| level.map_or(1, |level| level.saturating_add(1))),
            identity_status: identity.status,
            time_modifier_raw: modifier(&mut self.catalog.upgrade_time),
            factory_use_raw: modifier(&mut self.catalog.factory_use),
            factories_available: factories_available(memory, base, country).ok(),
            shared_slots: acquired.and_then(|held| {
                shared_slots(memory, base, countries, country, current, held.unwrap_or(0)).ok()
            }),
        }
    }
    fn acquired(
        &mut self,
        memory: &impl Memory,
        base: usize,
        country: u32,
        agency: usize,
        current: usize,
    ) -> Option<Option<i32>> {
        if self.failure.is_some() {
            return None;
        }
        let mut held = None;
        let result = (|| {
            let acquired = array(memory, agency, ACQUIRED, ENTRY_STRIDE)?;
            self.required_rows = self
                .required_rows
                .checked_add(acquired.count as usize)
                .ok_or("agency upgrade row demand overflow")?;
            self.output.ensure(self.required_rows)?;
            if acquired.count != 0 {
                self.catalog.prepare(memory, base);
            }
            for ordinal in 0..acquired.count {
                let entry = read::<[u8; ENTRY_STRIDE]>(
                    memory,
                    acquired
                        .element(ordinal, ENTRY_STRIDE)
                        .ok_or("agency upgrade entry address overflow")?,
                )
                .ok_or("agency upgrade acquired entry unreadable")?;
                let pointer = u64::from_le_bytes(entry[..8].try_into().unwrap());
                if held.is_none() && current != 0 && pointer == current as u64 {
                    held = Some(i32::from_le_bytes(entry[8..12].try_into().unwrap()));
                }
                let identity = usize::try_from(pointer)
                    .ok()
                    .map(|p| self.catalog.resolve(p))
                    .unwrap_or(Identity {
                        status: DEFINITION_NOT_REGISTERED,
                        ..Default::default()
                    });
                let row = Row {
                    country,
                    ordinal,
                    definition_pointer: pointer,
                    branch_pointer: identity.branch_pointer,
                    upgrade_token: identity.upgrade_token,
                    branch_token: identity.branch_token,
                    level: i32::from_le_bytes(entry[8..12].try_into().unwrap()),
                    identity_status: identity.status,
                };
                self.observed_rows = self
                    .observed_rows
                    .checked_add(1)
                    .ok_or("agency upgrade observation count overflow")?;
                self.first_row.get_or_insert(row);
                self.refusal(row)?;
                if self.len == self.output.len() {
                    self.shortages = self
                        .shortages
                        .checked_add(1)
                        .ok_or("agency upgrade shortage count overflow")?;
                } else {
                    self.output[self.len] = row;
                    self.len += 1;
                }
            }
            Ok(())
        })();
        match result {
            Ok(()) => Some(held),
            Err(reason) => {
                self.failed(reason);
                None
            }
        }
    }
    pub(crate) fn lexer_changed(&self, memory: &impl Memory, base: usize) -> bool {
        self.catalog
            .witness
            .is_some_and(|witness| cpdx_lexer::unchanged(memory, base, witness).is_err())
    }
    fn refusal(&mut self, row: Row) -> Result<(), &'static str> {
        if row.identity_status == AUTHENTICATED {
            return Ok(());
        }
        self.refused_rows = self
            .refused_rows
            .checked_add(1)
            .ok_or("agency upgrade refusal count overflow")?;
        let count = &mut self.refusal_counts[usize::from(row.identity_status)];
        *count = count
            .checked_add(1)
            .ok_or("agency upgrade refusal reason count overflow")?;
        self.first_refused.get_or_insert(Refusal {
            country: row.country,
            ordinal: row.ordinal,
            definition_pointer: row.definition_pointer,
            branch_pointer: row.branch_pointer,
            upgrade_token: row.upgrade_token,
            branch_token: row.branch_token,
            identity_status: row.identity_status,
        });
        Ok(())
    }
    pub(crate) fn finish(mut self, lexer_changed: bool) -> Walk {
        if lexer_changed {
            self.first_refused = self.first_row.map(|row| Refusal {
                country: row.country,
                ordinal: row.ordinal,
                definition_pointer: row.definition_pointer,
                branch_pointer: row.branch_pointer,
                upgrade_token: None,
                branch_token: None,
                identity_status: LEXER_CHANGED,
            });
            self.refused_rows = self.observed_rows;
            self.refusal_counts.fill(0);
            self.refusal_counts[LEXER_CHANGED as usize] = self.observed_rows;
            for index in 0..self.len {
                self.output[index].identity_status = LEXER_CHANGED;
                self.output[index].upgrade_token = None;
                self.output[index].branch_token = None;
            }
        }
        let outcome = match self.failure {
            Some(reason) => Outcome::Unavailable { reason },
            None if self.shortages == 0 => Outcome::Rows { len: self.len },
            None => Outcome::Truncated {
                len: self.len,
                unread_rows: self.shortages,
            },
        };
        Walk {
            outcome,
            required_rows: self.required_rows,
            refused_rows: self.refused_rows,
            omitted_rows: self.shortages,
            first_refused: self.first_refused,
            refusal_counts: self.refusal_counts,
        }
    }
}

fn factories_available(
    memory: &impl Memory,
    base: usize,
    country: engine_native_memory::country_identity::Country,
) -> Result<i32, &'static str> {
    let status = cproduction_status::manager(memory, base, country)?;
    let consumer = at(status, cproduction_status::SPECIAL_PROJECTS)?;
    let vtable = engine_sites::at(base, civ_factory_consumer::SPECIAL_PROJECTS_VTABLE_RVA)
        .ok_or("agency upgrade address overflow")?;
    if read::<u64>(memory, consumer) != Some(vtable as u64) {
        return Err("projects factory consumer vtable mismatch");
    }
    read::<i32>(memory, at(consumer, civ_factory_consumer::AVAILABLE)?)
        .ok_or("projects factory consumer unreadable")
}

fn pointer_at(memory: &impl Memory, address: usize, offset: usize) -> Result<usize, &'static str> {
    read::<u64>(memory, at(address, offset)?)
        .and_then(|pointer| usize::try_from(pointer).ok())
        .ok_or("agency upgrade sharing pointer unreadable")
}

fn faction_at(
    memory: &impl Memory,
    base: usize,
    address: usize,
    offset: usize,
) -> Result<usize, &'static str> {
    let faction = pointer_at(memory, address, offset)?;
    let vtable =
        engine_sites::at(base, cfaction::VTABLE_RVA).ok_or("agency upgrade address overflow")?;
    if faction != 0 && read::<u64>(memory, faction) != Some(vtable as u64) {
        return Err("agency upgrade sharing faction vtable mismatch");
    }
    Ok(faction)
}

fn held_level(memory: &impl Memory, agency: usize, current: usize) -> Result<i32, &'static str> {
    let acquired = array(memory, agency, ACQUIRED, ENTRY_STRIDE)?;
    for ordinal in 0..acquired.count {
        let entry = read::<[u8; ENTRY_STRIDE]>(
            memory,
            acquired
                .element(ordinal, ENTRY_STRIDE)
                .ok_or("agency upgrade entry address overflow")?,
        )
        .ok_or("agency upgrade acquired entry unreadable")?;
        if u64::from_le_bytes(entry[..8].try_into().unwrap()) == current as u64 {
            return Ok(i32::from_le_bytes(entry[8..12].try_into().unwrap()));
        }
    }
    Ok(0)
}

fn shared_slots<M: Memory>(
    memory: &M,
    base: usize,
    countries: &ccountry::Reader<'_, M>,
    country: engine_native_memory::country_identity::Country,
    current: usize,
    held: i32,
) -> Result<i32, &'static str> {
    let diplomacy = pointer_at(memory, country.pointer, ccountry::DIPLOMACY_STATUS)?;
    let vtable = engine_sites::at(base, cdiplomacy_status_layout::VTABLE_RVA)
        .ok_or("agency upgrade address overflow")?;
    if diplomacy == 0
        || read::<u64>(memory, diplomacy) != Some(vtable as u64)
        || pointer_at(memory, diplomacy, cdiplomacy_status_layout::COUNTRY)? != country.pointer
    {
        return Err("agency upgrade sharing diplomacy unauthenticated");
    }
    let faction = faction_at(memory, base, diplomacy, cdiplomacy_status_layout::FACTION)?;
    if faction == 0 {
        return Ok(0);
    }
    let slots = Array::read(
        memory,
        at(faction, cfaction::ADVISOR_SLOTS)?,
        cfaction::ADVISOR_SLOT_STRIDE,
    )
    .ok_or("agency upgrade sharing slots unreadable or invalid")?;
    let mut held_slots = 0_i32;
    for ordinal in 0..slots.count {
        let slot = slots
            .element(ordinal, cfaction::ADVISOR_SLOT_STRIDE)
            .ok_or("agency upgrade sharing slot address overflow")?;
        let owner = read::<i32>(memory, at(slot, cfaction::ADVISOR_SLOT_COUNTRY)?)
            .ok_or("agency upgrade sharing slot unreadable")?;
        if owner > 0 {
            held_slots += 1;
        }
    }
    if held_slots == 0 {
        return Ok(0);
    }
    let owner = faction_at(memory, base, faction, cfaction::UPGRADE_STATUS_FACTION)?;
    if owner == 0 {
        return Err("agency upgrade sharing status has no faction");
    }
    let members = Array::read(memory, at(owner, cfaction::MEMBERS)?, 8)
        .ok_or("agency upgrade sharing members unreadable or invalid")?;
    for ordinal in 0..members.count {
        let address = members
            .element(ordinal, 8)
            .ok_or("agency upgrade sharing member address overflow")?;
        let member = countries.of_pointer(pointer_at(memory, address, 0)?)?;
        if member.id == country.id
            || (member.id != 0
                && country.id != 0
                && member.canonical_slot == country.canonical_slot)
        {
            continue;
        }
        let level = match cintelligence_agency::root(memory, base, member)? {
            Some(agency) => held_level(memory, agency, current)?,
            None => 0,
        };
        if level > held {
            return Ok(held_slots);
        }
    }
    Ok(0)
}

fn database(memory: &impl Memory, base: usize) -> Result<(Array, Array), &'static str> {
    let pointer = read::<u64>(
        memory,
        engine_sites::at(base, DATABASE_RVA).ok_or("agency upgrade address overflow")?,
    )
    .and_then(|p| usize::try_from(p).ok())
    .filter(|&p| p != 0)
    .ok_or("agency upgrade database pointer unreadable or null")?;
    if read::<u64>(memory, pointer)
        != Some(
            engine_sites::at(base, DATABASE_VTABLE_RVA).ok_or("agency upgrade address overflow")?
                as u64,
        )
    {
        return Err("agency upgrade database vtable mismatch");
    }
    let globals = array(memory, pointer, DATABASE_UPGRADES, 8)?;
    let branches = array(memory, pointer, DATABASE_BRANCHES, 8)?;
    if globals.count == 0 || branches.count == 0 {
        return Err("agency upgrade database has no native null object slot");
    }
    Ok((globals, branches))
}

fn branches_each(
    memory: &impl Memory,
    base: usize,
    branches: Array,
    mut each: impl FnMut(usize, Array) -> Result<(), &'static str>,
) -> Result<(), &'static str> {
    cpdx_array::pointers(
        memory,
        branches.slice(1, branches.count - 1, 8)?,
        "agency upgrade database branch pointer unreadable",
        |_, pointer| {
            if pointer == 0
                || read::<u64>(memory, pointer)
                    != Some(
                        engine_sites::at(base, BRANCH_VTABLE_RVA)
                            .ok_or("agency upgrade address overflow")?
                            as u64,
                    )
            {
                return Err("agency upgrade database branch vtable mismatch");
            }
            if read::<u8>(memory, at(pointer, VALID)?).is_none_or(|valid| valid == 0) {
                return Err("agency upgrade database branch valid byte mismatch");
            }
            each(pointer, array(memory, pointer, BRANCH_UPGRADES, 8)?)
        },
    )
}

fn identity(
    memory: &impl Memory,
    base: usize,
    tokens: cpdx_lexer::TokenNames,
    pointer: usize,
    branch: usize,
    branch_token: Option<u32>,
) -> Identity {
    let mut identity = Identity {
        pointer,
        status: NULL_DEFINITION,
        ..Default::default()
    };
    if pointer == 0 {
        return identity;
    }
    let Some(vtable) = read::<u64>(memory, pointer) else {
        identity.status = DEFINITION_UNREADABLE;
        return identity;
    };
    if engine_sites::at(base, DEFINITION_VTABLE_RVA).map(|p| p as u64) != Some(vtable) {
        identity.status = DEFINITION_VTABLE_MISMATCH;
        return identity;
    }
    let result = (|| {
        let valid = read::<u8>(
            memory,
            at(pointer, VALID).map_err(|_| DEFINITION_UNREADABLE)?,
        )
        .ok_or(DEFINITION_UNREADABLE)?;
        if valid == 0 {
            return Err(DEFINITION_INVALID);
        }
        identity.branch_pointer = read::<u64>(
            memory,
            at(pointer, DEFINITION_BRANCH).map_err(|_| DEFINITION_UNREADABLE)?,
        )
        .ok_or(DEFINITION_UNREADABLE)?;
        if identity.branch_pointer != branch as u64 {
            return Err(BRANCH_OWNER_MISMATCH);
        }
        identity.upgrade_token =
            Some(token(memory, tokens, pointer).map_err(|_| UPGRADE_TOKEN_UNAVAILABLE)?);
        identity.branch_token = Some(branch_token.ok_or(BRANCH_TOKEN_UNAVAILABLE)?);
        Ok(())
    })();
    identity.status = result.err().unwrap_or(AUTHENTICATED);
    identity
}

fn token(
    memory: &impl Memory,
    tokens: cpdx_lexer::TokenNames,
    pointer: usize,
) -> Result<u32, &'static str> {
    let token = read::<u32>(memory, at(pointer, TOKEN)?)
        .ok_or("agency upgrade lexical token unreadable")?;
    if tokens.text(memory, token)?.is_empty() {
        return Err("agency upgrade lexical token is empty");
    }
    Ok(token)
}
fn at(pointer: usize, offset: usize) -> Result<usize, &'static str> {
    pointer
        .checked_add(offset)
        .ok_or("agency upgrade address overflow")
}
fn array(
    memory: &impl Memory,
    pointer: usize,
    offset: usize,
    stride: usize,
) -> Result<Array, &'static str> {
    Array::read(memory, at(pointer, offset)?, stride)
        .ok_or("agency upgrade array header unreadable or invalid")
}

#[cfg(test)]
#[path = "agency_upgrade_levels/tests.rs"]
mod tests;
