
pub const RECORDS: usize = 0x08;

use engine_native_memory::{
    Memory,
    cpdx_array::Array,
    msvc_string,
    read,
    read_slice,
    walk::Outcome,
};
use engine_native::{ccountry, cgame_state};
use engine_native_parts::{modifier_accumulator, modifier_definition};
use crate::{
    modifier_keys,
    power_balance_definition,
    power_balance_gfx_override,
    power_balance_range,
    power_balance_record,
    power_balance_side,
};

use power_balance_definition::Token;

pub struct Buffers<'a> {
    pub records: engine_native_memory::walk::Buffer<'a, power_balance_record::Row>,
    pub members: engine_native_memory::walk::Buffer<'a, power_balance_record::MemberRow>,
    pub ranges: engine_native_memory::walk::Buffer<'a, power_balance_range::Row>,
    pub overrides: engine_native_memory::walk::Buffer<'a, power_balance_gfx_override::Row>,
    pub text: engine_native_memory::walk::Buffer<'a, u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Census {
    pub records: Outcome,
    pub members: Outcome,
    pub ranges: Outcome,
    pub overrides: Outcome,
    pub text_len: usize,
    pub required_text: usize,
}

#[derive(Default)]
struct Count {
    len: usize,
    unread: u32,
}

impl Count {
    fn omit(&mut self, count: u32) -> Result<(), &'static str> {
        self.unread = self
            .unread
            .checked_add(count)
            .ok_or("power balance row count overflow")?;
        Ok(())
    }

    fn outcome(&self) -> Outcome {
        if self.unread == 0 {
            Outcome::Rows { len: self.len }
        } else {
            Outcome::Truncated {
                len: self.len,
                unread_rows: self.unread,
            }
        }
    }
}

pub fn walk(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    mut output: Buffers<'_>,
) -> Census {
    let result = (|| {
        let manager = game_state
            .checked_add(cgame_state::POWER_BALANCE_MANAGER)
            .and_then(|p| read::<u64>(memory, p))
            .and_then(|p| usize::try_from(p).ok())
            .filter(|&p| p != 0)
            .ok_or("power balance manager unreadable or null")?;
        let roster = manager
            .checked_add(RECORDS)
            .and_then(|p| Array::read(memory, p, power_balance_record::STRIDE))
            .ok_or("power balance record array unreadable or invalid")?;
        output.records.ensure(roster.count as usize)?;
        let definitions = engine_sites::at(base, modifier_definition::TABLE_RVA)
            .and_then(|p| read::<u64>(memory, p))
            .and_then(|p| usize::try_from(p).ok())
            .filter(|&p| p != 0)
            .ok_or("power balance modifier definitions unreadable or null")?;
        let daily_flags = flags(memory, definitions, modifier_keys::POWER_BALANCE_DAILY)?;
        let weekly_flags = flags(memory, definitions, modifier_keys::POWER_BALANCE_WEEKLY)?;
        let countries = ccountry::Reader::new(memory, base, game_state)?;
        let mut records = Count::default();
        let mut members = Count::default();
        let mut ranges = Count::default();
        let mut overrides = Count::default();
        let mut text_len = 0;
        let mut required_text = 0;
        for ordinal in 0..roster.count {
            let address = roster
                .element(ordinal, power_balance_record::STRIDE)
                .ok_or("power balance record address overflow")?;
            let fixed = read::<[u8; power_balance_record::STRIDE]>(memory, address)
                .ok_or("power balance record unreadable")?;
            if fixed[power_balance_record::VALID] == 0 {
                return Err("power balance record validity byte is zero");
            }
            let sources = [
                identity(
                    memory,
                    &fixed,
                    power_balance_record::DEFINITION,
                    power_balance_definition::IDENTITY,
                )?,
                identity(
                    memory,
                    &fixed,
                    power_balance_record::LEFT_SIDE,
                    power_balance_side::IDENTITY,
                )?,
                identity(
                    memory,
                    &fixed,
                    power_balance_record::RIGHT_SIDE,
                    power_balance_side::IDENTITY,
                )?,
                identity(
                    memory,
                    &fixed,
                    power_balance_record::TRENDING_SIDE,
                    power_balance_side::IDENTITY,
                )?,
                identity(
                    memory,
                    &fixed,
                    power_balance_record::ACTIVE_RANGE,
                    power_balance_range::IDENTITY,
                )?,
            ];
            let tokens = copy_tokens(
                memory,
                sources,
                records.len < output.records.len(),
                &mut output.text,
                &mut text_len,
                &mut required_text,
            )?;
            if let Some([balance, left, right, trending, active_range]) = tokens {
                output.records[records.len] = power_balance_record::Row {
                    ordinal,
                    value_raw: i64::from_le_bytes(
                        fixed[power_balance_record::VALUE..power_balance_record::VALUE + 8]
                            .try_into()
                            .unwrap(),
                    ),
                    balance,
                    left,
                    right,
                    trending,
                    active_range,
                };
                records.len += 1;
            } else {
                records.omit(1)?;
            }

            let member_array = array(
                &fixed,
                power_balance_record::MEMBERS,
                power_balance_record::MEMBER_COUNT,
                power_balance_record::MEMBER_STRIDE,
            )?;
            output.members.ensure(
                members
                    .len
                    .checked_add(member_array.count as usize)
                    .ok_or("power balance members demand overflow")?,
            )?;
            for member_ordinal in 0..member_array.count {
                if members.len == output.members.len() {
                    members.omit(member_array.count - member_ordinal)?;
                    break;
                }
                let raw = member_array
                    .element(member_ordinal, power_balance_record::MEMBER_STRIDE)
                    .and_then(|p| read::<u32>(memory, p))
                    .ok_or("power balance member reference unreadable")?;
                let country = countries.resolve(raw)?;
                let mut values = [engine_native_memory::modifier_cache::Value {
                    raw: 0,
                    present: false,
                }; 2];
                modifier_accumulator::lookup_many(
                    memory,
                    country.pointer,
                    &[
                        modifier_keys::POWER_BALANCE_DAILY,
                        modifier_keys::POWER_BALANCE_WEEKLY,
                    ],
                    &mut values,
                )?;
                output.members[members.len] = power_balance_record::MemberRow {
                    record: ordinal,
                    ordinal: member_ordinal,
                    country: raw,
                    daily_raw: values[0].raw,
                    weekly_raw: values[1].raw,
                    daily_present: values[0].present,
                    weekly_present: values[1].present,
                    daily_flags,
                    weekly_flags,
                };
                members.len += 1;
            }

            let range_array = array(
                &fixed,
                power_balance_record::RANGES,
                power_balance_record::RANGE_COUNT,
                power_balance_record::RANGE_STRIDE,
            )?;
            output.ranges.ensure(
                ranges
                    .len
                    .checked_add(range_array.count as usize)
                    .ok_or("power balance ranges demand overflow")?,
            )?;
            for range_ordinal in 0..range_array.count {
                let pointer = range_array
                    .element(range_ordinal, power_balance_record::RANGE_STRIDE)
                    .and_then(|p| read::<u64>(memory, p))
                    .and_then(|p| usize::try_from(p).ok())
                    .filter(|&p| p != 0)
                    .ok_or("power balance range pointer unreadable or null")?;
                let source = string(
                    memory,
                    pointer
                        .checked_add(power_balance_range::IDENTITY)
                        .ok_or("power balance range identity address overflow")?,
                )?;
                if let Some([identity]) = copy_tokens(
                    memory,
                    [source],
                    ranges.len < output.ranges.len(),
                    &mut output.text,
                    &mut text_len,
                    &mut required_text,
                )? {
                    output.ranges[ranges.len] = power_balance_range::Row {
                        record: ordinal,
                        ordinal: range_ordinal,
                        identity,
                    };
                    ranges.len += 1;
                } else {
                    ranges.omit(1)?;
                }
            }

            let override_array = array(
                &fixed,
                power_balance_record::GFX_OVERRIDES,
                power_balance_record::GFX_OVERRIDE_COUNT,
                power_balance_gfx_override::STRIDE,
            )?;
            let capacity = i32_at(&fixed, power_balance_record::GFX_OVERRIDE_CAPACITY)?;
            if capacity < 0 || override_array.count > capacity as u32 {
                return Err("power balance override capacity invalid");
            }
            output.overrides.ensure(
                overrides
                    .len
                    .checked_add(override_array.count as usize)
                    .ok_or("power balance overrides demand overflow")?,
            )?;
            for override_ordinal in 0..override_array.count {
                let pointer = override_array
                    .element(override_ordinal, power_balance_gfx_override::STRIDE)
                    .ok_or("power balance override address overflow")?;
                let side = string(
                    memory,
                    pointer
                        .checked_add(power_balance_gfx_override::SIDE)
                        .ok_or("power balance override side address overflow")?,
                )?;
                let gfx = string(
                    memory,
                    pointer
                        .checked_add(power_balance_gfx_override::GFX)
                        .ok_or("power balance override gfx address overflow")?,
                )?;
                if let Some([side, gfx]) = copy_tokens(
                    memory,
                    [side, gfx],
                    overrides.len < output.overrides.len(),
                    &mut output.text,
                    &mut text_len,
                    &mut required_text,
                )? {
                    output.overrides[overrides.len] = power_balance_gfx_override::Row {
                        record: ordinal,
                        ordinal: override_ordinal,
                        side,
                        gfx,
                    };
                    overrides.len += 1;
                } else {
                    overrides.omit(1)?;
                }
            }
        }
        Ok(Census {
            records: records.outcome(),
            members: members.outcome(),
            ranges: ranges.outcome(),
            overrides: overrides.outcome(),
            text_len,
            required_text,
        })
    })();
    result.unwrap_or_else(|reason| Census {
        records: Outcome::Unavailable { reason },
        members: Outcome::Unavailable { reason },
        ranges: Outcome::Unavailable { reason },
        overrides: Outcome::Unavailable { reason },
        text_len: 0,
        required_text: 0,
    })
}

fn flags(memory: &impl Memory, definitions: usize, key: u32) -> Result<u32, &'static str> {
    let pointer = (key as usize)
        .checked_mul(modifier_definition::STRIDE)
        .and_then(|p| definitions.checked_add(p))
        .ok_or("power balance modifier definition address overflow")?;
    let feature = pointer
        .checked_add(modifier_definition::FEATURE_SELECTOR)
        .and_then(|p| read::<u32>(memory, p))
        .ok_or("power balance modifier feature unreadable")?;
    if feature != 0 {
        return Err("power balance modifier feature requires an engine callback");
    }
    pointer
        .checked_add(modifier_definition::FLAGS)
        .and_then(|p| read::<u32>(memory, p))
        .ok_or("power balance modifier flags unreadable")
}

fn i32_at(fixed: &[u8], offset: usize) -> Result<i32, &'static str> {
    let bytes = fixed
        .get(
            offset
                ..offset
                    .checked_add(4)
                    .ok_or("power balance field address overflow")?,
        )
        .ok_or("power balance field outside record")?;
    Ok(i32::from_le_bytes(bytes.try_into().unwrap()))
}

fn pointer_at(fixed: &[u8], offset: usize) -> Result<usize, &'static str> {
    let bytes = fixed
        .get(
            offset
                ..offset
                    .checked_add(8)
                    .ok_or("power balance field address overflow")?,
        )
        .ok_or("power balance field outside record")?;
    usize::try_from(u64::from_le_bytes(bytes.try_into().unwrap()))
        .map_err(|_| "power balance pointer overflow")
}

fn array(fixed: &[u8], data: usize, count: usize, stride: usize) -> Result<Array, &'static str> {
    let data = pointer_at(fixed, data)?;
    let count = i32_at(fixed, count)?;
    if count < 0 || (count != 0 && data == 0) {
        return Err("power balance child array invalid");
    }
    data.checked_add(
        (count as usize)
            .checked_mul(stride)
            .ok_or("power balance child array size overflow")?,
    )
    .ok_or("power balance child array address overflow")?;
    Ok(Array {
        data,
        count: count as u32,
    })
}

#[derive(Clone, Copy)]
struct Source {
    address: usize,
    len: usize,
}

fn identity(
    memory: &impl Memory,
    fixed: &[u8],
    field: usize,
    offset: usize,
) -> Result<Source, &'static str> {
    let pointer = pointer_at(fixed, field)?;
    if pointer == 0 {
        return Err("power balance definition pointer is null");
    }
    string(
        memory,
        pointer
            .checked_add(offset)
            .ok_or("power balance identity address overflow")?,
    )
}

fn string(memory: &impl Memory, address: usize) -> Result<Source, &'static str> {
    let header = read::<[u8; msvc_string::STRIDE]>(memory, address)
        .ok_or("power balance string header unreadable")?;
    let len = pointer_at(&header, msvc_string::LENGTH)?;
    let capacity = pointer_at(&header, msvc_string::CAPACITY)?;
    if capacity < msvc_string::INLINE_CAPACITY as usize || len > capacity {
        return Err("power balance string header invalid");
    }
    let source = if capacity == msvc_string::INLINE_CAPACITY as usize {
        address
    } else {
        pointer_at(&header, 0)?
    };
    if source == 0 {
        return Err("power balance string source is null");
    }
    if source.checked_add(len).and_then(|p| read::<u8>(memory, p)) != Some(0) {
        return Err("power balance string terminator unreadable or invalid");
    }
    Ok(Source {
        address: source,
        len,
    })
}

fn copy_tokens<const N: usize>(
    memory: &impl Memory,
    sources: [Source; N],
    row_fits: bool,
    arena: &mut engine_native_memory::walk::Buffer<'_, u8>,
    used: &mut usize,
    required: &mut usize,
) -> Result<Option<[Token; N]>, &'static str> {
    let mut total = 0usize;
    for source in sources {
        total = total
            .checked_add(source.len)
            .ok_or("power balance token bytes overflow")?;
    }
    *required = required
        .checked_add(total)
        .ok_or("power balance arena size overflow")?;
    arena.ensure(*required)?;
    if !row_fits || total > arena.len() - *used {
        return Ok(None);
    }
    let mut tokens = [Token::default(); N];
    for (token, source) in tokens.iter_mut().zip(sources) {
        *token = Token {
            start: *used,
            len: source.len,
        };
        if !read_slice(
            memory,
            source.address,
            &mut arena[*used..*used + source.len],
        ) {
            return Err("power balance string bytes unreadable");
        }
        *used += source.len;
    }
    Ok(Some(tokens))
}
