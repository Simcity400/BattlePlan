use engine_native_memory::{
    Memory,
    cpdx_array::Array,
    read,
    read_slice,
    walk::{Buffer, Outcome},
};
use engine_native::{ccountry, creferenced_division_template::Span};
use engine_sites::after_strength;
use engine_native_parts::{cequipment_type, csub_unit_definition as definition};

use crate::cdeployment_status::{self, LocalRequirement, archetype_token};
use crate::unit_bonuses::{self, Grant, Stat, category_token};

pub const GLOBAL: u32 = 0;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub scope: u32,
    pub token: u32,
    pub stats: Span,
    pub transport: u32,
    pub fuel_factor: i64,
    pub combat_width: i64,
    pub group: u32,
    pub types: u64,
    pub affects_speed: u8,
    pub requirements: Span,
    pub essentials: Span,
    pub categories: Span,
    pub battalion_mults: Span,
    pub weights: Span,
    pub ordinal: u32,
    pub unlocked: u8,
    pub module_needs: Span,
    pub cost_modifier: u32,
    pub adjusters: Option<Span>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ModuleNeed {
    pub group: u32,
    pub token: u32,
    pub amount: i32,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Counts {
    pub rows: usize,
    pub values: usize,
    pub requirements: usize,
    pub tokens: usize,
    pub grants: usize,
    pub grant_stats: usize,
    pub module_needs: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Walk {
    pub outcome: Outcome,
    pub written: Counts,
    pub required: Counts,
}

pub struct Buffers<'a> {
    pub rows: Buffer<'a, Row>,
    pub values: Buffer<'a, i64>,
    pub requirements: Buffer<'a, LocalRequirement>,
    pub tokens: Buffer<'a, u32>,
    pub grants: Buffer<'a, Grant>,
    pub grant_stats: Buffer<'a, Stat>,
    pub module_needs: Buffer<'a, ModuleNeed>,
}

impl<'a> Buffers<'a> {
    pub fn growing(
        rows: &'a mut Vec<Row>,
        values: &'a mut Vec<i64>,
        requirements: &'a mut Vec<LocalRequirement>,
        tokens: &'a mut Vec<u32>,
        grants: &'a mut Vec<Grant>,
        grant_stats: &'a mut Vec<Stat>,
        module_needs: &'a mut Vec<ModuleNeed>,
    ) -> Self {
        Self {
            rows: Buffer::Growing(rows),
            values: Buffer::Growing(values),
            requirements: Buffer::Growing(requirements),
            tokens: Buffer::Growing(tokens),
            grants: Buffer::Growing(grants),
            grant_stats: Buffer::Growing(grant_stats),
            module_needs: Buffer::Growing(module_needs),
        }
    }

    pub fn demand() -> Self {
        Self {
            rows: Buffer::Count,
            values: Buffer::Count,
            requirements: Buffer::Count,
            tokens: Buffer::Count,
            grants: Buffer::Count,
            grant_stats: Buffer::Count,
            module_needs: Buffer::Count,
        }
    }
}

const OVERFLOW: &str = "sub-unit design count overflow";

struct Sink<'a, T> {
    values: Buffer<'a, T>,
    len: usize,
    required: usize,
}

impl<'a, T: Default> Sink<'a, T> {
    fn new(values: Buffer<'a, T>) -> Self {
        Self { values, len: 0, required: 0 }
    }

    fn push(&mut self, value: T) -> Result<bool, &'static str> {
        self.required = self.required.checked_add(1).ok_or(OVERFLOW)?;
        let end = self.len.checked_add(1).ok_or(OVERFLOW)?;
        if !self.values.ensure(end)? {
            return Ok(false);
        }
        self.values[self.len] = value;
        self.len = end;
        Ok(true)
    }

    fn push_slice(&mut self, items: &[T]) -> Result<bool, &'static str>
    where
        T: Copy,
    {
        if items.is_empty() {
            return Ok(true);
        }
        self.required = self.required.checked_add(items.len()).ok_or(OVERFLOW)?;
        let end = self.len.checked_add(items.len()).ok_or(OVERFLOW)?;
        if !self.values.ensure(end)? {
            return Ok(false);
        }
        self.values[self.len..end].copy_from_slice(items);
        self.len = end;
        Ok(true)
    }

    fn span(&self, start: usize) -> Span {
        Span { start, len: self.len - start }
    }

    fn rewind(&mut self, len: usize, required: usize) {
        self.len = len;
        self.required = required;
    }
}

impl Sink<'_, i64> {
    fn push_stats(&mut self, bytes: &[u8]) -> Result<bool, &'static str> {
        let count = engine_sites::stat_count();
        self.required = self.required.checked_add(count).ok_or(OVERFLOW)?;
        let end = self.len.checked_add(count).ok_or(OVERFLOW)?;
        if !self.values.ensure(end)? {
            return Ok(false);
        }
        for (stat, value) in self.values[self.len..end].iter_mut().enumerate() {
            *value = word(bytes, definition::STATS + engine_sites::native_stat_index(stat) * 8) as i64;
        }
        self.len = end;
        Ok(true)
    }
}

const CACHE_SIZE: usize = 256;
const CACHE_MASK: usize = CACHE_SIZE - 1;

struct LookupCache {
    archetype_tokens: [(usize, u32); CACHE_SIZE],
    archetype_weights: [(usize, i64); CACHE_SIZE],
    category_tokens: [(usize, u32); CACHE_SIZE],
}

impl LookupCache {
    fn new() -> Self {
        Self {
            archetype_tokens: [(0, 0); CACHE_SIZE],
            archetype_weights: [(0, 0); CACHE_SIZE],
            category_tokens: [(0, 0); CACHE_SIZE],
        }
    }

    fn slot(ptr: usize) -> usize {
        (ptr.wrapping_shr(4) ^ ptr.wrapping_shr(12)) & CACHE_MASK
    }

    fn archetype_token(
        &mut self,
        memory: &impl Memory,
        base: usize,
        archetype: usize,
    ) -> Result<u32, &'static str> {
        let idx = Self::slot(archetype);
        let (cached_ptr, cached_token) = self.archetype_tokens[idx];
        if cached_ptr == archetype {
            return Ok(cached_token);
        }
        let token = archetype_token(memory, base, archetype)?;
        self.archetype_tokens[idx] = (archetype, token);
        Ok(token)
    }

    fn fill_weight(&mut self, memory: &impl Memory, archetype: usize) -> Result<i64, &'static str> {
        let idx = Self::slot(archetype);
        let (cached_ptr, cached_weight) = self.archetype_weights[idx];
        if cached_ptr == archetype {
            return Ok(cached_weight);
        }
        let weight = archetype
            .checked_add(after_strength(cequipment_type::FILL_WEIGHT))
            .and_then(|at| read::<i64>(memory, at))
            .ok_or("equipment fill weight unreadable")?;
        self.archetype_weights[idx] = (archetype, weight);
        Ok(weight)
    }

    fn category_token(&mut self, memory: &impl Memory, category: usize) -> Result<u32, &'static str> {
        let idx = Self::slot(category);
        let (cached_ptr, cached_token) = self.category_tokens[idx];
        if cached_ptr == category {
            return Ok(cached_token);
        }
        let token = category_token(memory, category)?;
        self.category_tokens[idx] = (category, token);
        Ok(token)
    }
}

fn read_ptrs<const N: usize>(
    memory: &impl Memory,
    array: Array,
    start: u32,
    count: usize,
    raw: &mut [u8],
    out: &mut [u64; N],
) -> bool {
    let byte_len = count * 8;
    let Some(address) = array.element(start, 8) else {
        return false;
    };
    if !read_slice(memory, address, &mut raw[..byte_len]) {
        return false;
    }
    for (i, dst) in out[..count].iter_mut().enumerate() {
        *dst = word(raw, i * 8);
    }
    true
}

struct Output<'a> {
    rows: Sink<'a, Row>,
    values: Sink<'a, i64>,
    requirements: Sink<'a, LocalRequirement>,
    tokens: Sink<'a, u32>,
    grants: Sink<'a, Grant>,
    grant_stats: Sink<'a, Stat>,
    module_needs: Sink<'a, ModuleNeed>,
    missing: u32,
}

impl Output<'_> {
    fn marks(&self) -> [usize; 7] {
        [self.rows.len, self.values.len, self.requirements.len, self.tokens.len, self.grants.len, self.grant_stats.len, self.module_needs.len]
    }

    fn withdraw(&mut self, marks: [usize; 7]) -> Result<(), &'static str> {
        [self.rows.len, self.values.len, self.requirements.len, self.tokens.len, self.grants.len, self.grant_stats.len, self.module_needs.len] = marks;
        self.missing = self.missing.checked_add(1).ok_or(OVERFLOW)?;
        Ok(())
    }

    fn counts(&self, count: impl Fn(usize, usize) -> usize) -> Counts {
        Counts {
            rows: count(self.rows.len, self.rows.required),
            values: count(self.values.len, self.values.required),
            requirements: count(self.requirements.len, self.requirements.required),
            tokens: count(self.tokens.len, self.tokens.required),
            grants: count(self.grants.len, self.grants.required),
            grant_stats: count(self.grant_stats.len, self.grant_stats.required),
            module_needs: count(self.module_needs.len, self.module_needs.required),
        }
    }
}

fn word(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap())
}

fn dword(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

fn header(bytes: &[u8], at: usize, stride: usize) -> Option<Array> {
    Array::from_header(bytes[at..at + 16].try_into().unwrap(), stride)
}

fn pointer(word: u64) -> Option<usize> {
    usize::try_from(word).ok().filter(|pointer| *pointer != 0)
}

#[derive(Clone, Copy, Debug)]
pub struct HeldDesigns<'a> {
    pub rows: &'a [Row],
    pub values: &'a [i64],
    pub requirements: &'a [LocalRequirement],
    pub tokens: &'a [u32],
    pub grants: &'a [Grant],
    pub grant_stats: &'a [Stat],
    pub module_needs: &'a [ModuleNeed],
}

#[derive(Clone, Copy, Debug)]
pub enum DesignSelection<'a> {
    Read,
    Share {
        confirm: Option<cdeployment_status::Deployment>,
    },
    Carry(HeldDesigns<'a>),
    Confirm {
        deployment: cdeployment_status::Deployment,
        held: HeldDesigns<'a>,
    },
}

#[derive(Clone, Debug)]
pub struct DesignVisit {
    pub country: engine_native_memory::country_identity::Country,
    pub deployment: Option<cdeployment_status::Deployment>,
    pub rows: std::ops::Range<usize>,
    pub read: bool,
}

fn copy_held(held: HeldDesigns<'_>, output: &mut Output<'_>) -> Result<(), &'static str> {
    for &row in held.rows {
        let marks = output.marks();
        let mut fits = true;
        let first_value = output.values.len;
        let src_stats = held
            .values
            .get(row.stats.start..row.stats.start + row.stats.len)
            .ok_or("held sub-unit stats outside arena")?;
        fits &= output.values.push_slice(src_stats)?;
        let stats = output.values.span(first_value);

        let first_req = output.requirements.len;
        let src_reqs = held
            .requirements
            .get(row.requirements.start..row.requirements.start + row.requirements.len)
            .ok_or("held sub-unit requirements outside arena")?;
        fits &= output.requirements.push_slice(src_reqs)?;
        let requirements = output.requirements.span(first_req);

        let first_ess = output.tokens.len;
        let src_ess = held
            .tokens
            .get(row.essentials.start..row.essentials.start + row.essentials.len)
            .ok_or("held sub-unit essentials outside arena")?;
        fits &= output.tokens.push_slice(src_ess)?;
        let essentials = output.tokens.span(first_ess);

        let first_cat = output.tokens.len;
        let src_cat = held
            .tokens
            .get(row.categories.start..row.categories.start + row.categories.len)
            .ok_or("held sub-unit categories outside arena")?;
        fits &= output.tokens.push_slice(src_cat)?;
        let categories = output.tokens.span(first_cat);

        let first_grant = output.grants.len;
        let src_grants = held
            .grants
            .get(row.battalion_mults.start..row.battalion_mults.start + row.battalion_mults.len)
            .ok_or("held sub-unit grants outside arena")?;
        for &grant in src_grants {
            let start = output.grant_stats.len;
            let src_gstats = held
                .grant_stats
                .get(grant.stats.start..grant.stats.start + grant.stats.len)
                .ok_or("held sub-unit grant stats outside arena")?;
            fits &= output.grant_stats.push_slice(src_gstats)?;
            fits &= output.grants.push(Grant {
                category_token: grant.category_token,
                add: grant.add,
                display_as_percentage: grant.display_as_percentage,
                stats: output.grant_stats.span(start),
            })?;
        }
        let battalion_mults = output.grants.span(first_grant);

        let first_weight = output.requirements.len;
        let src_weights = held
            .requirements
            .get(row.weights.start..row.weights.start + row.weights.len)
            .ok_or("held sub-unit weights outside arena")?;
        fits &= output.requirements.push_slice(src_weights)?;
        let weights = output.requirements.span(first_weight);

        let first_need = output.module_needs.len;
        let src_needs = held
            .module_needs
            .get(row.module_needs.start..row.module_needs.start + row.module_needs.len)
            .ok_or("held sub-unit module needs outside arena")?;
        fits &= output.module_needs.push_slice(src_needs)?;
        let module_needs = output.module_needs.span(first_need);

        let adjusters = match row.adjusters {
            Some(span) => {
                let first = output.values.len;
                let src = held.values.get(span.start..span.start + span.len).ok_or("held sub-unit adjusters outside arena")?;
                fits &= output.values.push_slice(src)?;
                Some(output.values.span(first))
            }
            None => None,
        };

        fits &= output.rows.push(Row {
            scope: row.scope,
            token: row.token,
            stats,
            transport: row.transport,
            fuel_factor: row.fuel_factor,
            combat_width: row.combat_width,
            group: row.group,
            types: row.types,
            affects_speed: row.affects_speed,
            requirements,
            essentials,
            categories,
            battalion_mults,
            weights,
            ordinal: row.ordinal,
            unlocked: row.unlocked,
            module_needs,
            cost_modifier: row.cost_modifier,
            adjusters,
        })?;
        if !fits {
            output.withdraw(marks)?;
        }
    }
    Ok(())
}

pub fn countries_match(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    expected_len: usize,
    mut matches: impl FnMut(usize, engine_native_memory::country_identity::Country) -> bool,
) -> bool {
    let Ok(countries) = ccountry::Reader::new(memory, base, game_state) else {
        return false;
    };
    let mut matched = 0usize;
    for slot in 1..countries.count() {
        let Ok(entry) = countries.at(slot) else {
            return false;
        };
        let Some(country) = entry else {
            continue;
        };
        if matched >= expected_len || !matches(matched, country) {
            return false;
        }
        matched += 1;
    }
    matched == expected_len
}

pub fn walk(memory: &impl Memory, base: usize, game_state: usize, buffers: Buffers<'_>) -> Walk {
    walk_selected(memory, base, game_state, buffers, None, |_| {}, |_| DesignSelection::Read, |_| {})
}

pub fn walk_selected<'a>(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    buffers: Buffers<'_>,
    held_globals: Option<HeldDesigns<'a>>,
    mut visit_globals: impl FnMut(std::ops::Range<usize>),
    mut select: impl FnMut(engine_native_memory::country_identity::Country) -> DesignSelection<'a>,
    mut visit: impl FnMut(DesignVisit),
) -> Walk {
    let mut output = Output {
        rows: Sink::new(buffers.rows),
        values: Sink::new(buffers.values),
        requirements: Sink::new(buffers.requirements),
        tokens: Sink::new(buffers.tokens),
        grants: Sink::new(buffers.grants),
        grant_stats: Sink::new(buffers.grant_stats),
        module_needs: Sink::new(buffers.module_needs),
        missing: 0,
    };
    let captured = (|| {
        let mut cache = LookupCache::new();
        let vtable = engine_sites::at(base, definition::VTABLE_RVA)
            .map(|vtable| vtable as u64)
            .ok_or("sub-unit design module address overflow")?;
        let mut ptr_raw = [0u8; 64 * 8];
        let mut ptrs = [0u64; 64];
        let global_start = output.rows.len;
        if let Some(held) = held_globals {
            copy_held(held, &mut output)?;
        } else {
            let globals = definition::Database::read(memory, base)?.vector();
            let mut index = 1u32;
            while index < globals.count {
                let chunk = ((globals.count - index) as usize).min(64);
                if !read_ptrs(memory, globals, index, chunk, &mut ptr_raw, &mut ptrs) {
                    return Err("sub-unit database entry unreadable or null");
                }
                for (offset, &raw_ptr) in ptrs[..chunk].iter().enumerate() {
                    let global = pointer(raw_ptr).ok_or("sub-unit database entry unreadable or null")?;
                    read_definition(memory, base, vtable, (GLOBAL, index + offset as u32), global, &mut output, &mut cache)?;
                }
                index += chunk as u32;
            }
        }
        visit_globals(global_start..output.rows.len);
        let countries = ccountry::Reader::new(memory, base, game_state)?;
        for slot in 1..countries.count() {
            let Some(country) = countries.at(slot)? else {
                continue;
            };
            let first = output.rows.len;
            let (current, held) = match select(country) {
                DesignSelection::Read => (Some(cdeployment_status::deployment(memory, base, country)?), None),
                DesignSelection::Share { confirm } => {
                    let current = confirm.map(|_| cdeployment_status::deployment(memory, base, country)).transpose()?;
                    if current == confirm {
                        visit(DesignVisit { country, deployment: current, rows: first..first, read: false });
                        continue;
                    }
                    (current, None)
                }
                DesignSelection::Carry(held) => (None, Some(held)),
                DesignSelection::Confirm { deployment, held } => {
                    let current = cdeployment_status::deployment(memory, base, country)?;
                    if current == deployment {
                        (Some(current), Some(held))
                    } else {
                        (Some(current), None)
                    }
                }
            };
            let read = held.is_none();
            if let Some(held) = held {
                copy_held(held, &mut output)?;
            } else {
                let clones = current.expect("read selection loads deployment").clones;
                let mut cidx = 0u32;
                while cidx < clones.count {
                    let chunk = ((clones.count - cidx) as usize).min(64);
                    if !read_ptrs(memory, clones, cidx, chunk, &mut ptr_raw, &mut ptrs) {
                        return Err("local sub-unit pointer unreadable or null");
                    }
                    for (offset, &raw_ptr) in ptrs[..chunk].iter().enumerate() {
                        let clone = pointer(raw_ptr).ok_or("local sub-unit pointer unreadable or null")?;
                        read_definition(memory, base, vtable, (country.id, cidx + offset as u32), clone, &mut output, &mut cache)?;
                    }
                    cidx += chunk as u32;
                }
            }
            visit(DesignVisit {
                country,
                deployment: current,
                rows: first..output.rows.len,
                read,
            });
        }
        Ok(())
    })();
    Walk {
        outcome: match captured {
            Ok(()) if output.missing == 0 => Outcome::Rows { len: output.rows.len },
            Ok(()) => Outcome::Truncated { len: output.rows.len, unread_rows: output.missing },
            Err(reason) => Outcome::Unavailable { reason },
        },
        written: output.counts(|len, _| len),
        required: output.counts(|_, required| required),
    }
}

fn read_definition(
    memory: &impl Memory,
    base: usize,
    vtable: u64,
    (scope, ordinal): (u32, u32),
    at: usize,
    output: &mut Output<'_>,
    cache: &mut LookupCache,
) -> Result<(), &'static str> {
    let mut bytes = [0; definition::DESIGNER_SPAN + 8];
    if !read_slice(memory, at, &mut bytes[..after_strength(definition::DESIGNER_SPAN)]) {
        return Err("sub-unit definition unreadable");
    }
    let token = dword(&bytes, definition::TOKEN);
    if word(&bytes, 0) != vtable || bytes[definition::IS_REAL] != 1 || token == 0 {
        return Err("sub-unit definition identity mismatch");
    }
    let requirements = header(&bytes, after_strength(definition::ARCHETYPE_REQUIREMENTS_DATA), definition::ARCHETYPE_REQUIREMENT_STRIDE)
        .ok_or("sub-unit requirement vector invalid")?;
    let essentials = header(&bytes, after_strength(definition::ESSENTIAL_ARCHETYPES), 8).ok_or("sub-unit essential archetype vector invalid")?;
    let (requirements_vector, essentials_vector) = (requirements, essentials);
    let categories = header(&bytes, after_strength(definition::CATEGORIES), 8).ok_or("sub-unit category vector invalid")?;
    let mults = header(&bytes, definition::BATTALION_MULTS, definition::BATTALION_MULT_STRIDE)
        .ok_or("sub-unit battalion multiplier vector invalid")?;
    let transport = match pointer(word(&bytes, definition::TRANSPORT)) {
        Some(equipment) => cache.archetype_token(memory, base, equipment)?,
        None => 0,
    };
    let marks = output.marks();
    let mut fits = true;
    let first_value = output.values.len;
    fits &= output.values.push_stats(&bytes)?;
    let stats = output.values.span(first_value);
    const WEIGHT_BUF: usize = 32;
    let mut weight_buf = [LocalRequirement::default(); WEIGHT_BUF];
    let mut weight_len = 0usize;
    let mut weight_overflow = false;
    let first_requirement = output.requirements.len;
    if requirements.count > 0 {
        let mut req_raw = [0u8; 32 * definition::ARCHETYPE_REQUIREMENT_STRIDE];
        let mut index = 0u32;
        while index < requirements.count {
            let chunk = ((requirements.count - index) as usize).min(32);
            let address = requirements
                .element(index, definition::ARCHETYPE_REQUIREMENT_STRIDE)
                .ok_or("subunit requirement unreadable")?;
            if !read_slice(
                memory,
                address,
                &mut req_raw[..chunk * definition::ARCHETYPE_REQUIREMENT_STRIDE],
            ) {
                return Err("subunit requirement unreadable");
            }
            for i in 0..chunk {
                let off = i * definition::ARCHETYPE_REQUIREMENT_STRIDE;
                let archetype = pointer(word(&req_raw, off))
                    .ok_or("subunit requirement archetype null")?;
                let amount_raw = word(&req_raw, off + 8) as i64;
                let archetype_token = cache.archetype_token(memory, base, archetype)?;
                fits &= output.requirements.push(LocalRequirement {
                    archetype_token,
                    amount_raw,
                })?;
                if weight_len < WEIGHT_BUF {
                    let weight = cache.fill_weight(memory, archetype)?;
                    weight_buf[weight_len] = LocalRequirement {
                        archetype_token,
                        amount_raw: weight,
                    };
                    weight_len += 1;
                } else {
                    weight_overflow = true;
                }
            }
            index += chunk as u32;
        }
    }
    let requirements = output.requirements.span(first_requirement);
    let first_essential = output.tokens.len;
    if essentials.count > 0 {
        let mut ptr_raw = [0u8; 32 * 8];
        let mut ptrs = [0u64; 32];
        let mut index = 0u32;
        while index < essentials.count {
            let chunk = ((essentials.count - index) as usize).min(32);
            if !read_ptrs(memory, essentials, index, chunk, &mut ptr_raw, &mut ptrs) {
                return Err("sub-unit token reference unreadable or null");
            }
            for &raw_ptr in &ptrs[..chunk] {
                let archetype = pointer(raw_ptr).ok_or("sub-unit token reference unreadable or null")?;
                let archetype_token = cache.archetype_token(memory, base, archetype)?;
                fits &= output.tokens.push(archetype_token)?;
                if !weight_overflow && weight_len < WEIGHT_BUF {
                    let weight = cache.fill_weight(memory, archetype)?;
                    weight_buf[weight_len] = LocalRequirement {
                        archetype_token,
                        amount_raw: weight,
                    };
                    weight_len += 1;
                } else {
                    weight_overflow = true;
                }
            }
            index += chunk as u32;
        }
    }
    let essentials = output.tokens.span(first_essential);
    let first_category = output.tokens.len;
    if categories.count > 0 {
        let mut ptr_raw = [0u8; 32 * 8];
        let mut ptrs = [0u64; 32];
        let mut index = 0u32;
        while index < categories.count {
            let chunk = ((categories.count - index) as usize).min(32);
            if !read_ptrs(memory, categories, index, chunk, &mut ptr_raw, &mut ptrs) {
                return Err("sub-unit token reference unreadable or null");
            }
            for &raw_ptr in &ptrs[..chunk] {
                let category = pointer(raw_ptr).ok_or("sub-unit token reference unreadable or null")?;
                fits &= output.tokens.push(cache.category_token(memory, category)?)?;
            }
            index += chunk as u32;
        }
    }
    let categories = output.tokens.span(first_category);
    let first_grant = output.grants.len;
    if mults.count > 0 {
        let mut mult_raw = [0u8; 16 * definition::BATTALION_MULT_STRIDE];
        let mut stat_raw = [0u8; 16 * unit_bonuses::GRANT_STAT_STRIDE];
        let mut index = 0u32;
        while index < mults.count {
            let chunk = ((mults.count - index) as usize).min(16);
            let address = mults
                .element(index, definition::BATTALION_MULT_STRIDE)
                .ok_or("sub-unit battalion multiplier unreadable")?;
            if !read_slice(
                memory,
                address,
                &mut mult_raw[..chunk * definition::BATTALION_MULT_STRIDE],
            ) {
                return Err("sub-unit battalion multiplier unreadable");
            }
            for i in 0..chunk {
                let mult = &mult_raw[i * definition::BATTALION_MULT_STRIDE
                    ..(i + 1) * definition::BATTALION_MULT_STRIDE];
                let recipient = pointer(word(mult, unit_bonuses::GRANT_CATEGORY))
                    .ok_or("sub-unit battalion multiplier category null")?;
                let sparse = header(
                    mult,
                    unit_bonuses::GRANT_STATS,
                    unit_bonuses::GRANT_STAT_STRIDE,
                )
                .ok_or("sub-unit battalion multiplier stat vector invalid")?;
                let start = output.grant_stats.len;
                let mut entry = 0u32;
                while entry < sparse.count {
                    let stat_chunk = ((sparse.count - entry) as usize).min(16);
                    let stat_address = sparse
                        .element(entry, unit_bonuses::GRANT_STAT_STRIDE)
                        .ok_or("sub-unit battalion multiplier stat unreadable")?;
                    if !read_slice(
                        memory,
                        stat_address,
                        &mut stat_raw[..stat_chunk * unit_bonuses::GRANT_STAT_STRIDE],
                    ) {
                        return Err("sub-unit battalion multiplier stat unreadable");
                    }
                    for s in 0..stat_chunk {
                        let stat = &stat_raw[s * unit_bonuses::GRANT_STAT_STRIDE
                            ..(s + 1) * unit_bonuses::GRANT_STAT_STRIDE];
                        let selector = dword(stat, 0);
                        if selector as usize >= engine_sites::stat_count() {
                            return Err("sub-unit battalion multiplier stat selector outside the stat block");
                        }
                        fits &= output.grant_stats.push(Stat {
                            selector: engine_sites::stat_index(selector as usize) as u32,
                            value_raw: word(stat, unit_bonuses::GRANT_STAT_AMOUNT) as i64,
                        })?;
                    }
                    entry += stat_chunk as u32;
                }
                fits &= output.grants.push(Grant {
                    category_token: cache.category_token(memory, recipient)?,
                    add: mult[unit_bonuses::GRANT_ADD],
                    display_as_percentage: mult[unit_bonuses::GRANT_DISPLAY_AS_PERCENTAGE],
                    stats: output.grant_stats.span(start),
                })?;
            }
            index += chunk as u32;
        }
    }
    let battalion_mults = output.grants.span(first_grant);
    let first_weight = output.requirements.len;
    if !weight_overflow {
        for &w in &weight_buf[..weight_len] {
            fits &= output.requirements.push(w)?;
        }
    } else {
        for (vector, stride) in [(requirements_vector, definition::ARCHETYPE_REQUIREMENT_STRIDE), (essentials_vector, 8)] {
            for index in 0..vector.count {
                let archetype = vector
                    .element(index, stride)
                    .and_then(|at| read::<u64>(memory, at))
                    .and_then(pointer)
                    .ok_or("sub-unit archetype reference unreadable or null")?;
                let weight = cache.fill_weight(memory, archetype)?;
                fits &= output.requirements.push(LocalRequirement {
                    archetype_token: cache.archetype_token(memory, base, archetype)?,
                    amount_raw: weight,
                })?;
            }
        }
    }
    let weights = output.requirements.span(first_weight);
    let first_need = output.module_needs.len;
    let groups = header(&bytes, after_strength(definition::MODULE_NEEDS), definition::MODULE_NEED_GROUP_STRIDE)
        .ok_or("sub-unit module need vector invalid")?;
    for group in 0..groups.count {
        let at = groups
            .element(group, definition::MODULE_NEED_GROUP_STRIDE)
            .ok_or("sub-unit module need group unreadable")?;
        let mut group_header = [0u8; 16];
        if !read_slice(memory, at, &mut group_header) {
            return Err("sub-unit module need group unreadable");
        }
        let entries = Array::from_header(group_header, definition::MODULE_NEED_STRIDE)
            .ok_or("sub-unit module need group vector invalid")?;
        for entry in 0..entries.count {
            let need = entries
                .element(entry, definition::MODULE_NEED_STRIDE)
                .and_then(|at| read::<[u8; definition::MODULE_NEED_STRIDE]>(memory, at))
                .ok_or("sub-unit module need unreadable")?;
            let token = dword(&need, 0);
            if token == 0 {
                return Err("sub-unit module need token null");
            }
            fits &= output.module_needs.push(ModuleNeed {
                group,
                token,
                amount: i32::from_le_bytes(need[4..8].try_into().unwrap()),
            })?;
        }
    }
    let module_needs = output.module_needs.span(first_need);
    let first_adjuster = output.values.len;
    let adjusters = match push_adjusters(memory, base, &bytes, &mut output.values)? {
        Some(pushed) => {
            fits &= pushed;
            Some(output.values.span(first_adjuster))
        }
        None => None,
    };
    fits &= output.rows.push(Row {
        scope,
        token,
        stats,
        transport,
        fuel_factor: word(&bytes, definition::EQUIPMENT_FUEL_FACTOR) as i64,
        combat_width: word(&bytes, definition::COMBAT_WIDTH) as i64,
        group: dword(&bytes, after_strength(definition::GROUP)),
        types: word(&bytes, after_strength(definition::AIR_FLAGS)),
        affects_speed: bytes[after_strength(definition::AFFECTS_SPEED)],
        requirements,
        essentials,
        categories,
        battalion_mults,
        weights,
        ordinal,
        unlocked: bytes[after_strength(definition::UNLOCKED)],
        module_needs,
        cost_modifier: dword(&bytes, after_strength(definition::DESIGN_COST_MODIFIER)),
        adjusters,
    })?;
    if !fits {
        output.withdraw(marks)?;
    }
    Ok(())
}

fn adjuster_values(entry: &[u8]) -> [i64; 3] {
    [definition::UNIT_ADJUSTER_ATTACK, definition::UNIT_ADJUSTER_DEFENCE, definition::UNIT_ADJUSTER_MOVEMENT].map(|at| word(entry, at) as i64)
}

fn push_adjusters(memory: &impl Memory, base: usize, bytes: &[u8], values: &mut Sink<'_, i64>) -> Result<Option<bool>, &'static str> {
    const STRIDE: usize = definition::UNIT_ADJUSTER_STRIDE;
    const BATCH: usize = 32;
    let vtable = engine_sites::at(base, definition::UNIT_ADJUSTER_VTABLE_RVA).ok_or("sub-unit design module address overflow")? as u64;
    let (len, required) = (values.len, values.required);
    let mut fits = true;
    for at in definition::DESIGNER_ADJUSTERS {
        let entry = &bytes[after_strength(at)..after_strength(at) + STRIDE];
        if word(entry, 0) != vtable {
            values.rewind(len, required);
            return Ok(None);
        }
        fits &= values.push_slice(&adjuster_values(entry))?;
    }
    let Some(terrain) = header(bytes, after_strength(definition::MOVEMENT_TERRAIN_ADJUSTERS), STRIDE) else {
        values.rewind(len, required);
        return Ok(None);
    };
    let mut raw = [0u8; BATCH * STRIDE];
    let mut index = 0u32;
    while index < terrain.count {
        let chunk = ((terrain.count - index) as usize).min(BATCH);
        let read = terrain.element(index, STRIDE).is_some_and(|address| read_slice(memory, address, &mut raw[..chunk * STRIDE]));
        if !read || raw[..chunk * STRIDE].chunks_exact(STRIDE).any(|entry| word(entry, 0) != vtable) {
            values.rewind(len, required);
            return Ok(None);
        }
        for entry in raw[..chunk * STRIDE].chunks_exact(STRIDE) {
            fits &= values.push_slice(&adjuster_values(entry))?;
        }
        index += chunk as u32;
    }
    Ok(Some(fits))
}

#[cfg(test)]
mod tests;
