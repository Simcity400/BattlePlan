use std::io;

use crate::kit::codec::{
    Decoder, handle_u64_len, invalid_static as invalid, put_handle_u64, put_varint_u32,
    put_zigzag_i32, put_zigzag_i64, varint_u32_len, zigzag_i32_len, zigzag_i64_len,
};
use crate::kit::value::Value;
use game_values::fuel_demand::{AirInputs, Modifier};

crate::kit::checkpoint::values::structure!(Modifier {
    raw: Option<i64>,
    present: bool,
    effective: i64,
});

impl Value for Modifier {
    #[cfg(feature = "test-support")]
    const STRUCT_FIELDS: usize = 3;
    const MINIMUM_ENCODED_BYTES: usize = 1;

    fn heap_bytes(&self) -> usize {
        0
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        let mut size = 1;
        if let Some(raw) = self.raw {
            size += zigzag_i64_len(raw);
        }
        if self.effective != self.raw.unwrap_or(0) {
            size += zigzag_i64_len(self.effective);
        }
        Ok(size)
    }

    fn try_clone(&self) -> io::Result<Self> {
        Ok(*self)
    }

    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        let differs = self.effective != self.raw.unwrap_or(0);
        let flags = u8::from(self.present)
            | (u8::from(self.raw.is_some()) << 1)
            | (u8::from(differs) << 2);
        output.push(flags);
        if let Some(raw) = self.raw {
            put_zigzag_i64(output, raw);
        }
        if differs {
            put_zigzag_i64(output, self.effective);
        }
        Ok(())
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        let flags = input.u8()?;
        if flags & !7 != 0 {
            return Err(invalid("invalid fuel demand modifier flags"));
        }
        let present = flags & 1 != 0;
        let raw = if flags & 2 != 0 { Some(input.zigzag_i64()?) } else { None };
        let base = raw.unwrap_or(0);
        let effective = if flags & 4 != 0 {
            let value = input.zigzag_i64()?;
            if value == base {
                return Err(invalid("noncanonical fuel demand modifier effective value"));
            }
            value
        } else {
            base
        };
        Ok(Self { raw, present, effective })
    }
}

crate::kit::checkpoint::values::structure!(AirInputs {
    reached: bool,
    mission_first: u32,
    mission_selected: u32,
    mask: u32,
    veto: u8,
    counter: i32,
    limit: i32,
    override_reference: u64,
    override_resolved: bool,
    planes: i32,
    capacity_threshold: i64,
    capacity_divisor: i32,
    active_count: i32,
    base_fuel: i64,
    country_modifier: Modifier,
    ace: u64,
    ace_alive: u8,
    ace_assigned_wing: u64,
    ace_assigned_planes: Option<i32>,
    ace_count: i64,
    ace_cap: i64,
    ace_modifier: Modifier,
    ace_country_modifier: Modifier,
    air_weight: i64,
    mission_cost: i64,
    period: u8,
    region: Option<u32>,
    context_counts: [i32; 24],
    context_thresholds: [i64; 24],
});

fn mask24_i32(values: &[i32; 24]) -> u32 {
    let mut mask = 0_u32;
    for (index, &value) in values.iter().enumerate() {
        if value != 0 {
            mask |= 1_u32 << index;
        }
    }
    mask
}

fn mask24_i64(values: &[i64; 24]) -> u32 {
    let mut mask = 0_u32;
    for (index, &value) in values.iter().enumerate() {
        if value != 0 {
            mask |= 1_u32 << index;
        }
    }
    mask
}

fn air_flags(value: &AirInputs) -> (u32, u32, u32) {
    let counts_mask = mask24_i32(&value.context_counts);
    let thresholds_mask = mask24_i64(&value.context_thresholds);
    let mut flags = 0_u32;
    if value.reached { flags |= 1 << 0; }
    if value.override_resolved { flags |= 1 << 1; }
    if value.mission_first != 0 { flags |= 1 << 2; }
    if value.mission_selected != 0 { flags |= 1 << 3; }
    if value.mask != 0 { flags |= 1 << 4; }
    if value.veto != 0 { flags |= 1 << 5; }
    if value.counter != 0 { flags |= 1 << 6; }
    if value.limit != 0 { flags |= 1 << 7; }
    if value.override_reference != 0 { flags |= 1 << 8; }
    if value.planes != 0 { flags |= 1 << 9; }
    if value.capacity_threshold != 0 { flags |= 1 << 10; }
    if value.capacity_divisor != 0 { flags |= 1 << 11; }
    if value.active_count != 0 { flags |= 1 << 12; }
    if value.base_fuel != 0 { flags |= 1 << 13; }
    if value.country_modifier != Modifier::default() { flags |= 1 << 14; }
    if value.ace != 0 { flags |= 1 << 15; }
    if value.ace_alive != 0 { flags |= 1 << 16; }
    if value.ace_assigned_wing != 0 { flags |= 1 << 17; }
    if value.ace_assigned_planes.is_some() { flags |= 1 << 18; }
    if value.ace_count != 0 { flags |= 1 << 19; }
    if value.ace_cap != 0 { flags |= 1 << 20; }
    if value.ace_modifier != Modifier::default() { flags |= 1 << 21; }
    if value.ace_country_modifier != Modifier::default() { flags |= 1 << 22; }
    if value.air_weight != 0 { flags |= 1 << 23; }
    if value.mission_cost != 0 { flags |= 1 << 24; }
    if value.period != 0 { flags |= 1 << 25; }
    if value.region.is_some() { flags |= 1 << 26; }
    if counts_mask != 0 { flags |= 1 << 27; }
    if thresholds_mask != 0 { flags |= 1 << 28; }
    (flags, counts_mask, thresholds_mask)
}

impl Value for AirInputs {
    #[cfg(feature = "test-support")]
    const STRUCT_FIELDS: usize = 29;
    const MINIMUM_ENCODED_BYTES: usize = 1;

    fn heap_bytes(&self) -> usize {
        0
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        let (flags, counts_mask, thresholds_mask) = air_flags(self);
        let mut size = varint_u32_len(flags);
        if self.mission_first != 0 { size += varint_u32_len(self.mission_first); }
        if self.mission_selected != 0 { size += varint_u32_len(self.mission_selected); }
        if self.mask != 0 { size += varint_u32_len(self.mask); }
        if self.veto != 0 { size += 1; }
        if self.counter != 0 { size += zigzag_i32_len(self.counter); }
        if self.limit != 0 { size += zigzag_i32_len(self.limit); }
        if self.override_reference != 0 { size += handle_u64_len(self.override_reference); }
        if self.planes != 0 { size += zigzag_i32_len(self.planes); }
        if self.capacity_threshold != 0 { size += zigzag_i64_len(self.capacity_threshold); }
        if self.capacity_divisor != 0 { size += zigzag_i32_len(self.capacity_divisor); }
        if self.active_count != 0 { size += zigzag_i32_len(self.active_count); }
        if self.base_fuel != 0 { size += zigzag_i64_len(self.base_fuel); }
        if flags & (1 << 14) != 0 { size += Value::encoded_bytes(&self.country_modifier)?; }
        if self.ace != 0 { size += handle_u64_len(self.ace); }
        if self.ace_alive != 0 { size += 1; }
        if self.ace_assigned_wing != 0 { size += handle_u64_len(self.ace_assigned_wing); }
        if let Some(planes) = self.ace_assigned_planes { size += zigzag_i32_len(planes); }
        if self.ace_count != 0 { size += zigzag_i64_len(self.ace_count); }
        if self.ace_cap != 0 { size += zigzag_i64_len(self.ace_cap); }
        if flags & (1 << 21) != 0 { size += Value::encoded_bytes(&self.ace_modifier)?; }
        if flags & (1 << 22) != 0 { size += Value::encoded_bytes(&self.ace_country_modifier)?; }
        if self.air_weight != 0 { size += zigzag_i64_len(self.air_weight); }
        if self.mission_cost != 0 { size += zigzag_i64_len(self.mission_cost); }
        if self.period != 0 { size += 1; }
        if let Some(region) = self.region { size += varint_u32_len(region); }
        if counts_mask != 0 {
            size += varint_u32_len(counts_mask);
            for &value in &self.context_counts {
                if value != 0 {
                    size += zigzag_i32_len(value);
                }
            }
        }
        if thresholds_mask != 0 {
            size += varint_u32_len(thresholds_mask);
            for &value in &self.context_thresholds {
                if value != 0 {
                    size += zigzag_i64_len(value);
                }
            }
        }
        Ok(size)
    }

    fn try_clone(&self) -> io::Result<Self> {
        Ok(*self)
    }

    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        let (flags, counts_mask, thresholds_mask) = air_flags(self);
        put_varint_u32(output, flags);
        if self.mission_first != 0 { put_varint_u32(output, self.mission_first); }
        if self.mission_selected != 0 { put_varint_u32(output, self.mission_selected); }
        if self.mask != 0 { put_varint_u32(output, self.mask); }
        if self.veto != 0 { output.push(self.veto); }
        if self.counter != 0 { put_zigzag_i32(output, self.counter); }
        if self.limit != 0 { put_zigzag_i32(output, self.limit); }
        if self.override_reference != 0 { put_handle_u64(output, self.override_reference); }
        if self.planes != 0 { put_zigzag_i32(output, self.planes); }
        if self.capacity_threshold != 0 { put_zigzag_i64(output, self.capacity_threshold); }
        if self.capacity_divisor != 0 { put_zigzag_i32(output, self.capacity_divisor); }
        if self.active_count != 0 { put_zigzag_i32(output, self.active_count); }
        if self.base_fuel != 0 { put_zigzag_i64(output, self.base_fuel); }
        if flags & (1 << 14) != 0 { self.country_modifier.encode_reserved(output)?; }
        if self.ace != 0 { put_handle_u64(output, self.ace); }
        if self.ace_alive != 0 { output.push(self.ace_alive); }
        if self.ace_assigned_wing != 0 { put_handle_u64(output, self.ace_assigned_wing); }
        if let Some(planes) = self.ace_assigned_planes { put_zigzag_i32(output, planes); }
        if self.ace_count != 0 { put_zigzag_i64(output, self.ace_count); }
        if self.ace_cap != 0 { put_zigzag_i64(output, self.ace_cap); }
        if flags & (1 << 21) != 0 { self.ace_modifier.encode_reserved(output)?; }
        if flags & (1 << 22) != 0 { self.ace_country_modifier.encode_reserved(output)?; }
        if self.air_weight != 0 { put_zigzag_i64(output, self.air_weight); }
        if self.mission_cost != 0 { put_zigzag_i64(output, self.mission_cost); }
        if self.period != 0 { output.push(self.period); }
        if let Some(region) = self.region { put_varint_u32(output, region); }
        if counts_mask != 0 {
            put_varint_u32(output, counts_mask);
            for &value in &self.context_counts {
                if value != 0 {
                    put_zigzag_i32(output, value);
                }
            }
        }
        if thresholds_mask != 0 {
            put_varint_u32(output, thresholds_mask);
            for &value in &self.context_thresholds {
                if value != 0 {
                    put_zigzag_i64(output, value);
                }
            }
        }
        Ok(())
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        let flags = input.varint_u32()?;
        if flags >> 29 != 0 {
            return Err(invalid("invalid air fuel demand input flags"));
        }
        let nz_u32 = |input: &mut Decoder<'_>, bit: u32| -> io::Result<u32> {
            if flags & (1 << bit) == 0 {
                return Ok(0);
            }
            let value = input.varint_u32()?;
            if value == 0 {
                return Err(invalid("noncanonical zero air fuel demand field"));
            }
            Ok(value)
        };
        let nz_u8 = |input: &mut Decoder<'_>, bit: u32| -> io::Result<u8> {
            if flags & (1 << bit) == 0 {
                return Ok(0);
            }
            let value = input.u8()?;
            if value == 0 {
                return Err(invalid("noncanonical zero air fuel demand field"));
            }
            Ok(value)
        };
        let nz_i32 = |input: &mut Decoder<'_>, bit: u32| -> io::Result<i32> {
            if flags & (1 << bit) == 0 {
                return Ok(0);
            }
            let value = input.zigzag_i32()?;
            if value == 0 {
                return Err(invalid("noncanonical zero air fuel demand field"));
            }
            Ok(value)
        };
        let nz_i64 = |input: &mut Decoder<'_>, bit: u32| -> io::Result<i64> {
            if flags & (1 << bit) == 0 {
                return Ok(0);
            }
            let value = input.zigzag_i64()?;
            if value == 0 {
                return Err(invalid("noncanonical zero air fuel demand field"));
            }
            Ok(value)
        };
        let nz_handle = |input: &mut Decoder<'_>, bit: u32| -> io::Result<u64> {
            if flags & (1 << bit) == 0 {
                return Ok(0);
            }
            let value = input.handle_u64()?;
            if value == 0 {
                return Err(invalid("noncanonical zero air fuel demand handle"));
            }
            Ok(value)
        };
        let nz_modifier = |input: &mut Decoder<'_>, bit: u32| -> io::Result<Modifier> {
            if flags & (1 << bit) == 0 {
                return Ok(Modifier::default());
            }
            let value = Modifier::decode(input)?;
            if value == Modifier::default() {
                return Err(invalid("noncanonical default air fuel demand modifier"));
            }
            Ok(value)
        };

        let reached = flags & (1 << 0) != 0;
        let override_resolved = flags & (1 << 1) != 0;
        let mission_first = nz_u32(input, 2)?;
        let mission_selected = nz_u32(input, 3)?;
        let mask = nz_u32(input, 4)?;
        let veto = nz_u8(input, 5)?;
        let counter = nz_i32(input, 6)?;
        let limit = nz_i32(input, 7)?;
        let override_reference = nz_handle(input, 8)?;
        let planes = nz_i32(input, 9)?;
        let capacity_threshold = nz_i64(input, 10)?;
        let capacity_divisor = nz_i32(input, 11)?;
        let active_count = nz_i32(input, 12)?;
        let base_fuel = nz_i64(input, 13)?;
        let country_modifier = nz_modifier(input, 14)?;
        let ace = nz_handle(input, 15)?;
        let ace_alive = nz_u8(input, 16)?;
        let ace_assigned_wing = nz_handle(input, 17)?;
        let ace_assigned_planes = if flags & (1 << 18) != 0 { Some(input.zigzag_i32()?) } else { None };
        let ace_count = nz_i64(input, 19)?;
        let ace_cap = nz_i64(input, 20)?;
        let ace_modifier = nz_modifier(input, 21)?;
        let ace_country_modifier = nz_modifier(input, 22)?;
        let air_weight = nz_i64(input, 23)?;
        let mission_cost = nz_i64(input, 24)?;
        let period = nz_u8(input, 25)?;
        let region = if flags & (1 << 26) != 0 { Some(input.varint_u32()?) } else { None };
        let mut context_counts = [0_i32; 24];
        if flags & (1 << 27) != 0 {
            let counts_mask = input.varint_u32()?;
            if counts_mask == 0 || counts_mask >> 24 != 0 {
                return Err(invalid("invalid air fuel demand context counts mask"));
            }
            for (index, slot) in context_counts.iter_mut().enumerate() {
                if counts_mask & (1_u32 << index) != 0 {
                    let value = input.zigzag_i32()?;
                    if value == 0 {
                        return Err(invalid("noncanonical zero air fuel demand context count"));
                    }
                    *slot = value;
                }
            }
        }
        let mut context_thresholds = [0_i64; 24];
        if flags & (1 << 28) != 0 {
            let thresholds_mask = input.varint_u32()?;
            if thresholds_mask == 0 || thresholds_mask >> 24 != 0 {
                return Err(invalid("invalid air fuel demand context thresholds mask"));
            }
            for (index, slot) in context_thresholds.iter_mut().enumerate() {
                if thresholds_mask & (1_u32 << index) != 0 {
                    let value = input.zigzag_i64()?;
                    if value == 0 {
                        return Err(invalid("noncanonical zero air fuel demand context threshold"));
                    }
                    *slot = value;
                }
            }
        }
        Ok(Self {
            reached,
            mission_first,
            mission_selected,
            mask,
            veto,
            counter,
            limit,
            override_reference,
            override_resolved,
            planes,
            capacity_threshold,
            capacity_divisor,
            active_count,
            base_fuel,
            country_modifier,
            ace,
            ace_alive,
            ace_assigned_wing,
            ace_assigned_planes,
            ace_count,
            ace_cap,
            ace_modifier,
            ace_country_modifier,
            air_weight,
            mission_cost,
            period,
            region,
            context_counts,
            context_thresholds,
        })
    }
}
