use engine_native_memory::{
    Memory,
    cpdx_array::Array,
    read,
    walk::{Buffer, Outcome},
};
use engine_native::{ccountry, cequipment_variant, creferenced_division_template::Span};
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
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Counts {
    pub rows: usize,
    pub values: usize,
    pub requirements: usize,
    pub tokens: usize,
    pub grants: usize,
    pub grant_stats: usize,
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
}

impl<'a> Buffers<'a> {
    pub fn growing(
        rows: &'a mut Vec<Row>,
        values: &'a mut Vec<i64>,
        requirements: &'a mut Vec<LocalRequirement>,
        tokens: &'a mut Vec<u32>,
        grants: &'a mut Vec<Grant>,
        grant_stats: &'a mut Vec<Stat>,
    ) -> Self {
        Self {
            rows: Buffer::Growing(rows),
            values: Buffer::Growing(values),
            requirements: Buffer::Growing(requirements),
            tokens: Buffer::Growing(tokens),
            grants: Buffer::Growing(grants),
            grant_stats: Buffer::Growing(grant_stats),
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

    fn span(&self, start: usize) -> Span {
        Span { start, len: self.len - start }
    }
}

struct Output<'a> {
    rows: Sink<'a, Row>,
    values: Sink<'a, i64>,
    requirements: Sink<'a, LocalRequirement>,
    tokens: Sink<'a, u32>,
    grants: Sink<'a, Grant>,
    grant_stats: Sink<'a, Stat>,
    missing: u32,
}

impl Output<'_> {
    fn marks(&self) -> [usize; 6] {
        [self.rows.len, self.values.len, self.requirements.len, self.tokens.len, self.grants.len, self.grant_stats.len]
    }

    fn withdraw(&mut self, marks: [usize; 6]) -> Result<(), &'static str> {
        [self.rows.len, self.values.len, self.requirements.len, self.tokens.len, self.grants.len, self.grant_stats.len] = marks;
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

pub fn walk(memory: &impl Memory, base: usize, game_state: usize, buffers: Buffers<'_>) -> Walk {
    let mut output = Output {
        rows: Sink::new(buffers.rows),
        values: Sink::new(buffers.values),
        requirements: Sink::new(buffers.requirements),
        tokens: Sink::new(buffers.tokens),
        grants: Sink::new(buffers.grants),
        grant_stats: Sink::new(buffers.grant_stats),
        missing: 0,
    };
    let captured = (|| {
        let vtable = engine_sites::at(base, definition::VTABLE_RVA)
            .map(|vtable| vtable as u64)
            .ok_or("sub-unit design module address overflow")?;
        let globals = definition::Database::read(memory, base)?.vector();
        for index in 1..globals.count {
            let global = globals
                .element(index, 8)
                .and_then(|at| read::<u64>(memory, at))
                .and_then(pointer)
                .ok_or("sub-unit database entry unreadable or null")?;
            read_definition(memory, base, vtable, GLOBAL, global, &mut output)?;
        }
        let countries = ccountry::Reader::new(memory, base, game_state)?;
        for slot in 1..countries.count() {
            let Some(country) = countries.at(slot)? else {
                continue;
            };
            let clones = cdeployment_status::deployment(memory, base, country)?.clones;
            for index in 0..clones.count {
                let clone = clones
                    .element(index, 8)
                    .and_then(|at| read::<u64>(memory, at))
                    .and_then(pointer)
                    .ok_or("local sub-unit pointer unreadable or null")?;
                read_definition(memory, base, vtable, country.id, clone, &mut output)?;
            }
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
    scope: u32,
    at: usize,
    output: &mut Output<'_>,
) -> Result<(), &'static str> {
    let bytes = read::<[u8; definition::DESIGN_SPAN]>(memory, at).ok_or("sub-unit definition unreadable")?;
    let token = dword(&bytes, definition::TOKEN);
    if word(&bytes, 0) != vtable || bytes[definition::IS_REAL] != 1 || token == 0 {
        return Err("sub-unit definition identity mismatch");
    }
    let requirements = header(&bytes, definition::ARCHETYPE_REQUIREMENTS_DATA, definition::ARCHETYPE_REQUIREMENT_STRIDE)
        .ok_or("sub-unit requirement vector invalid")?;
    let essentials = header(&bytes, definition::ESSENTIAL_ARCHETYPES, 8).ok_or("sub-unit essential archetype vector invalid")?;
    let (requirements_vector, essentials_vector) = (requirements, essentials);
    let categories = header(&bytes, definition::CATEGORIES, 8).ok_or("sub-unit category vector invalid")?;
    let mults = header(&bytes, definition::BATTALION_MULTS, definition::BATTALION_MULT_STRIDE)
        .ok_or("sub-unit battalion multiplier vector invalid")?;
    let transport = match pointer(word(&bytes, definition::TRANSPORT)) {
        Some(equipment) => archetype_token(memory, base, equipment)?,
        None => 0,
    };
    let marks = output.marks();
    let mut fits = true;
    let first_value = output.values.len;
    for stat in 0..cequipment_variant::STAT_COUNT {
        fits &= output.values.push(word(&bytes, definition::STATS + stat * 8) as i64)?;
    }
    let stats = output.values.span(first_value);
    let first_requirement = output.requirements.len;
    for index in 0..requirements.count {
        let entry = definition::requirement(memory, requirements, index)?;
        fits &= output.requirements.push(LocalRequirement {
            archetype_token: archetype_token(memory, base, entry.archetype)?,
            amount_raw: entry.amount,
        })?;
    }
    let requirements = output.requirements.span(first_requirement);
    let essentials = tokens(memory, essentials, output, &mut fits, |archetype| archetype_token(memory, base, archetype))?;
    let categories = tokens(memory, categories, output, &mut fits, |category| category_token(memory, category))?;
    let first_grant = output.grants.len;
    for index in 0..mults.count {
        let mult = mults
            .element(index, definition::BATTALION_MULT_STRIDE)
            .and_then(|at| read::<[u8; definition::BATTALION_MULT_STRIDE]>(memory, at))
            .ok_or("sub-unit battalion multiplier unreadable")?;
        let recipient = pointer(word(&mult, unit_bonuses::GRANT_CATEGORY)).ok_or("sub-unit battalion multiplier category null")?;
        let sparse = header(&mult, unit_bonuses::GRANT_STATS, unit_bonuses::GRANT_STAT_STRIDE)
            .ok_or("sub-unit battalion multiplier stat vector invalid")?;
        let start = output.grant_stats.len;
        for entry in 0..sparse.count {
            let stat = sparse
                .element(entry, unit_bonuses::GRANT_STAT_STRIDE)
                .and_then(|at| read::<[u8; unit_bonuses::GRANT_STAT_STRIDE]>(memory, at))
                .ok_or("sub-unit battalion multiplier stat unreadable")?;
            let selector = dword(&stat, 0);
            if selector as usize >= cequipment_variant::STAT_COUNT {
                return Err("sub-unit battalion multiplier stat selector outside the stat block");
            }
            fits &= output.grant_stats.push(Stat { selector, value_raw: word(&stat, unit_bonuses::GRANT_STAT_AMOUNT) as i64 })?;
        }
        fits &= output.grants.push(Grant {
            category_token: category_token(memory, recipient)?,
            add: mult[unit_bonuses::GRANT_ADD],
            display_as_percentage: mult[unit_bonuses::GRANT_DISPLAY_AS_PERCENTAGE],
            stats: output.grant_stats.span(start),
        })?;
    }
    let battalion_mults = output.grants.span(first_grant);
    let first_weight = output.requirements.len;
    for (vector, stride) in [(requirements_vector, definition::ARCHETYPE_REQUIREMENT_STRIDE), (essentials_vector, 8)] {
        for index in 0..vector.count {
            let archetype = vector
                .element(index, stride)
                .and_then(|at| read::<u64>(memory, at))
                .and_then(pointer)
                .ok_or("sub-unit archetype reference unreadable or null")?;
            let weight = archetype
                .checked_add(cequipment_type::FILL_WEIGHT)
                .and_then(|at| read::<i64>(memory, at))
                .ok_or("equipment fill weight unreadable")?;
            fits &= output.requirements.push(LocalRequirement { archetype_token: archetype_token(memory, base, archetype)?, amount_raw: weight })?;
        }
    }
    let weights = output.requirements.span(first_weight);
    fits &= output.rows.push(Row {
        scope,
        token,
        stats,
        transport,
        fuel_factor: word(&bytes, definition::EQUIPMENT_FUEL_FACTOR) as i64,
        combat_width: word(&bytes, definition::COMBAT_WIDTH) as i64,
        group: dword(&bytes, definition::GROUP),
        types: word(&bytes, definition::AIR_FLAGS),
        affects_speed: bytes[definition::AFFECTS_SPEED],
        requirements,
        essentials,
        categories,
        battalion_mults,
        weights,
    })?;
    if !fits {
        output.withdraw(marks)?;
    }
    Ok(())
}

fn tokens(
    memory: &impl Memory,
    vector: Array,
    output: &mut Output<'_>,
    fits: &mut bool,
    token: impl Fn(usize) -> Result<u32, &'static str>,
) -> Result<Span, &'static str> {
    let first = output.tokens.len;
    for index in 0..vector.count {
        let object = vector
            .element(index, 8)
            .and_then(|at| read::<u64>(memory, at))
            .and_then(pointer)
            .ok_or("sub-unit token reference unreadable or null")?;
        *fits &= output.tokens.push(token(object)?)?;
    }
    Ok(output.tokens.span(first))
}

#[cfg(test)]
mod tests;
