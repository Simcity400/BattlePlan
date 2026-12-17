use super::*;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct DivisionAttackStats {
    pub terrain: Vec<i64>,
    pub river: [i64; 2],
    pub fort: [i64; 2],
    pub snow: i64,
    pub night: i64,
}
replay_rows::structure!(DivisionAttackStats {
    terrain: Vec<i64>,
    river: [i64; 2],
    fort: [i64; 2],
    snow: i64,
    night: i64
});
impl Value for DivisionAttackStats {
    #[cfg(feature = "test-support")]
    const STRUCT_FIELDS: usize = 5;
    const MINIMUM_ENCODED_BYTES: usize = 1;

    fn heap_bytes(&self) -> usize {
        Value::heap_bytes(&self.terrain)
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        let mut size = 1;
        if !self.terrain.is_empty() {
            size = allocation::add(size, replay_rows::codec::sparse_i64_vec_len(&self.terrain)?)?;
        }
        for value in [self.river[0], self.river[1], self.fort[0], self.fort[1], self.snow, self.night] {
            if value != 0 {
                size += replay_rows::codec::zigzag_i64_len(value);
            }
        }
        Ok(size)
    }

    fn try_clone(&self) -> io::Result<Self> {
        Ok(Self { terrain: Value::try_clone(&self.terrain)?, ..*self })
    }

    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        let flags = u8::from(!self.terrain.is_empty())
            | (u8::from(self.river[0] != 0) << 1)
            | (u8::from(self.river[1] != 0) << 2)
            | (u8::from(self.fort[0] != 0) << 3)
            | (u8::from(self.fort[1] != 0) << 4)
            | (u8::from(self.snow != 0) << 5)
            | (u8::from(self.night != 0) << 6);
        output.push(flags);
        if !self.terrain.is_empty() {
            replay_rows::codec::put_sparse_i64_vec(output, &self.terrain)?;
        }
        for value in [self.river[0], self.river[1], self.fort[0], self.fort[1], self.snow, self.night] {
            if value != 0 {
                replay_rows::codec::put_zigzag_i64(output, value);
            }
        }
        Ok(())
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        let flags = input.u8()?;
        if flags & !127 != 0 {
            return Err(invalid("invalid division attack stats flags"));
        }
        let terrain = if flags & 1 != 0 {
            let list = input.sparse_i64_vec()?;
            if list.is_empty() {
                return Err(invalid("noncanonical empty division attack stats terrain"));
            }
            list
        } else {
            Vec::new()
        };
        let mut nz = |bit: u8| -> io::Result<i64> {
            if flags & bit == 0 { return Ok(0); }
            let value = input.zigzag_i64()?;
            if value == 0 { return Err(invalid("noncanonical zero division attack stat")); }
            Ok(value)
        };
        Ok(Self {
            terrain,
            river: [nz(2)?, nz(4)?],
            fort: [nz(8)?, nz(16)?],
            snow: nz(32)?,
            night: nz(64)?,
        })
    }
}
impl OpaqueValue for DivisionAttackStats {}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct DivisionMovementStats {
    pub terrain: Vec<i64>,
    pub scalars: Option<[i64; 3]>,
    pub fuel_rate: i64,
    pub air_defense: i64,
}
replay_rows::structure!(DivisionMovementStats {
    terrain: Vec<i64>,
    scalars: Option<[i64; 3]>,
    fuel_rate: i64,
    air_defense: i64
});
impl Value for DivisionMovementStats {
    #[cfg(feature = "test-support")]
    const STRUCT_FIELDS: usize = 4;
    const MINIMUM_ENCODED_BYTES: usize = 1;

    fn heap_bytes(&self) -> usize {
        Value::heap_bytes(&self.terrain)
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        let mut size = 1;
        if !self.terrain.is_empty() {
            size = allocation::add(size, replay_rows::codec::sparse_i64_vec_len(&self.terrain)?)?;
        }
        if let Some(scalars) = self.scalars {
            size += replay_rows::codec::zigzag_i64_len(scalars[0])
                + replay_rows::codec::zigzag_i64_len(scalars[1])
                + replay_rows::codec::zigzag_i64_len(scalars[2]);
        }
        if self.fuel_rate != 0 { size += replay_rows::codec::zigzag_i64_len(self.fuel_rate); }
        if self.air_defense != 0 { size += replay_rows::codec::zigzag_i64_len(self.air_defense); }
        Ok(size)
    }

    fn try_clone(&self) -> io::Result<Self> {
        Ok(Self { terrain: Value::try_clone(&self.terrain)?, ..*self })
    }

    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        let flags = u8::from(!self.terrain.is_empty())
            | (u8::from(self.scalars.is_some()) << 1)
            | (u8::from(self.fuel_rate != 0) << 2)
            | (u8::from(self.air_defense != 0) << 3);
        output.push(flags);
        if !self.terrain.is_empty() {
            replay_rows::codec::put_sparse_i64_vec(output, &self.terrain)?;
        }
        if let Some(scalars) = self.scalars {
            for value in scalars {
                replay_rows::codec::put_zigzag_i64(output, value);
            }
        }
        if self.fuel_rate != 0 { replay_rows::codec::put_zigzag_i64(output, self.fuel_rate); }
        if self.air_defense != 0 { replay_rows::codec::put_zigzag_i64(output, self.air_defense); }
        Ok(())
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        let flags = input.u8()?;
        if flags & !15 != 0 {
            return Err(invalid("invalid division movement stats flags"));
        }
        let terrain = if flags & 1 != 0 {
            let list = input.sparse_i64_vec()?;
            if list.is_empty() {
                return Err(invalid("noncanonical empty division movement stats terrain"));
            }
            list
        } else {
            Vec::new()
        };
        let scalars = if flags & 2 != 0 {
            Some([input.zigzag_i64()?, input.zigzag_i64()?, input.zigzag_i64()?])
        } else {
            None
        };
        let fuel_rate = if flags & 4 != 0 {
            let value = input.zigzag_i64()?;
            if value == 0 { return Err(invalid("noncanonical zero division movement fuel rate")); }
            value
        } else {
            0
        };
        let air_defense = if flags & 8 != 0 {
            let value = input.zigzag_i64()?;
            if value == 0 { return Err(invalid("noncanonical zero division movement air defense")); }
            value
        } else {
            0
        };
        Ok(Self { terrain, scalars, fuel_rate, air_defense })
    }
}
impl OpaqueValue for DivisionMovementStats {}

impl DivisionMovementStats {
    pub fn fort(&self) -> Option<i64> {
        self.scalars.map(|[fort, _, _]| fort)
    }
    pub fn river(&self) -> Option<i64> {
        self.scalars.map(|[_, river, _]| river)
    }
    pub fn snow(&self) -> Option<i64> {
        self.scalars.map(|[_, _, snow]| snow)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct CommanderMovementStats {
    pub terrain: Vec<i64>,
}
replay_rows::structure!(CommanderMovementStats { terrain: Vec<i64> });
impl Value for CommanderMovementStats {
    #[cfg(feature = "test-support")]
    const STRUCT_FIELDS: usize = 1;
    const MINIMUM_ENCODED_BYTES: usize = 1;

    fn heap_bytes(&self) -> usize {
        Value::heap_bytes(&self.terrain)
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        replay_rows::codec::sparse_i64_vec_len(&self.terrain)
    }

    fn try_clone(&self) -> io::Result<Self> {
        Ok(Self { terrain: Value::try_clone(&self.terrain)? })
    }

    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        replay_rows::codec::put_sparse_i64_vec(output, &self.terrain)
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        Ok(Self { terrain: input.sparse_i64_vec()? })
    }
}
impl OpaqueValue for CommanderMovementStats {}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct CommanderAttackStats {
    pub leader: u64,
    pub terrain: Vec<i64>,
    pub fort: i64,
    pub river: i64,
    pub snow: i64,
    pub night: i64,
}
replay_rows::structure!(CommanderAttackStats {
    leader: u64,
    terrain: Vec<i64>,
    fort: i64,
    river: i64,
    snow: i64,
    night: i64
});
impl Value for CommanderAttackStats {
    #[cfg(feature = "test-support")]
    const STRUCT_FIELDS: usize = 6;
    const MINIMUM_ENCODED_BYTES: usize = 1;

    fn heap_bytes(&self) -> usize {
        Value::heap_bytes(&self.terrain)
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        let mut size = 1;
        if self.leader != 0 { size += replay_rows::codec::handle_u64_len(self.leader); }
        if !self.terrain.is_empty() {
            size = allocation::add(size, replay_rows::codec::sparse_i64_vec_len(&self.terrain)?)?;
        }
        for value in [self.fort, self.river, self.snow, self.night] {
            if value != 0 { size += replay_rows::codec::zigzag_i64_len(value); }
        }
        Ok(size)
    }

    fn try_clone(&self) -> io::Result<Self> {
        Ok(Self { terrain: Value::try_clone(&self.terrain)?, ..*self })
    }

    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        let flags = u8::from(self.leader != 0)
            | (u8::from(!self.terrain.is_empty()) << 1)
            | (u8::from(self.fort != 0) << 2)
            | (u8::from(self.river != 0) << 3)
            | (u8::from(self.snow != 0) << 4)
            | (u8::from(self.night != 0) << 5);
        output.push(flags);
        if self.leader != 0 { replay_rows::codec::put_handle_u64(output, self.leader); }
        if !self.terrain.is_empty() {
            replay_rows::codec::put_sparse_i64_vec(output, &self.terrain)?;
        }
        for value in [self.fort, self.river, self.snow, self.night] {
            if value != 0 { replay_rows::codec::put_zigzag_i64(output, value); }
        }
        Ok(())
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        let flags = input.u8()?;
        if flags & !63 != 0 {
            return Err(invalid("invalid commander attack stats flags"));
        }
        let leader = if flags & 1 != 0 {
            let value = input.handle_u64()?;
            if value == 0 { return Err(invalid("noncanonical zero commander attack leader")); }
            value
        } else {
            0
        };
        let terrain = if flags & 2 != 0 {
            let list = input.sparse_i64_vec()?;
            if list.is_empty() { return Err(invalid("noncanonical empty commander attack terrain")); }
            list
        } else {
            Vec::new()
        };
        let mut nz = |bit: u8| -> io::Result<i64> {
            if flags & bit == 0 { return Ok(0); }
            let value = input.zigzag_i64()?;
            if value == 0 { return Err(invalid("noncanonical zero commander attack stat")); }
            Ok(value)
        };
        Ok(Self {
            leader,
            terrain,
            fort: nz(4)?,
            river: nz(8)?,
            snow: nz(16)?,
            night: nz(32)?,
        })
    }
}
impl OpaqueValue for CommanderAttackStats {}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct CountryAttackModifiers {
    pub land_night_attack: Option<i64>,
    pub land_bunker_effectiveness_factor: Option<i64>,
}
value_struct!(CountryAttackModifiers { land_night_attack: Option<i64>, land_bunker_effectiveness_factor: Option<i64> });
impl OpaqueValue for CountryAttackModifiers {}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct CountryMovementModifiers {
    pub army_speed_factor: Option<i64>,
    pub army_armor_speed_factor: Option<i64>,
    pub attrition: Option<i64>,
    pub winter_attrition_factor: Option<i64>,
    pub heat_attrition_factor: Option<i64>,
    pub out_of_supply_factor: Option<i64>,
    pub special_forces_out_of_supply_factor: Option<i64>,
    pub army_attack_speed_factor: Option<i64>,
    pub army_retreat_speed_factor: Option<i64>,
}
value_struct!(CountryMovementModifiers { army_speed_factor: Option<i64>,
    army_armor_speed_factor: Option<i64>, attrition: Option<i64>,
    winter_attrition_factor: Option<i64>, heat_attrition_factor: Option<i64>,
    out_of_supply_factor: Option<i64>, special_forces_out_of_supply_factor: Option<i64>,
    army_attack_speed_factor: Option<i64>, army_retreat_speed_factor: Option<i64> });
impl OpaqueValue for CountryMovementModifiers {}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct RegionCombatWeather {
    pub army_attack_factor: Option<i64>,
    pub breakthrough_factor: Option<i64>,
    pub army_speed_factor: Option<i64>,
    pub army_attack_speed_factor: Option<i64>,
}
value_struct!(RegionCombatWeather { army_attack_factor: Option<i64>, breakthrough_factor: Option<i64>,
    army_speed_factor: Option<i64>, army_attack_speed_factor: Option<i64> });
impl OpaqueValue for RegionCombatWeather {}


#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct DivisionAttackInputs {
    pub sample_hour: PacketHour,
    pub template: Option<u64>,
    pub stats: AttackStats,
    pub terrain: Option<Vec<AttackTerrain>>,
    pub acclimatization: Option<i64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct AttackStats {
    pub river: [Option<i64>; 2],
    pub fort: [Option<i64>; 2],
    pub snow: Option<i64>,
    pub night: Option<i64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct AttackTerrain {
    pub terrain: i32,
    pub attack: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct OrdersGroupAttackInputs {
    pub sample_hour: PacketHour,
    pub commander: Option<Option<CommanderAttackInputs>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct CommanderAttackInputs {
    pub leader: u64,
    pub fort: Option<i64>,
    pub river: Option<i64>,
    pub snow: Option<i64>,
    pub night: Option<i64>,
    pub terrain: Option<Vec<AttackTerrain>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct WeatherRegionAttackInputs {
    pub sample_hour: PacketHour,
    pub attack: Option<i64>,
    pub breakthrough: Option<i64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct CountryAttackInputs {
    pub sample_hour: PacketHour,
    pub land_night_attack: Option<i64>,
    pub land_bunker_effectiveness_factor: Option<i64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct ProvinceAttackInputs {
    pub sample_hour: PacketHour,
    pub fort_sum: Option<i32>,
    pub land_bunker_effectiveness_factor: Option<i64>,
}

replay_rows::structure!(AttackStats {
    river: [Option<i64>; 2],
    fort: [Option<i64>; 2],
    snow: Option<i64>,
    night: Option<i64>
});
impl Value for AttackStats {
    #[cfg(feature = "test-support")]
    const STRUCT_FIELDS: usize = 4;
    const MINIMUM_ENCODED_BYTES: usize = 1;

    fn heap_bytes(&self) -> usize {
        0
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        let mut size = 1;
        for opt in [self.river[0], self.river[1], self.fort[0], self.fort[1], self.snow, self.night] {
            if let Some(value) = opt {
                size += replay_rows::codec::zigzag_i64_len(value);
            }
        }
        Ok(size)
    }

    fn try_clone(&self) -> io::Result<Self> {
        Ok(*self)
    }

    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        let fields = [self.river[0], self.river[1], self.fort[0], self.fort[1], self.snow, self.night];
        let mut flags = 0_u8;
        for (bit, opt) in fields.iter().enumerate() {
            if opt.is_some() {
                flags |= 1_u8 << bit;
            }
        }
        output.push(flags);
        for opt in fields {
            if let Some(value) = opt {
                replay_rows::codec::put_zigzag_i64(output, value);
            }
        }
        Ok(())
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        let flags = input.u8()?;
        if flags & !63 != 0 {
            return Err(invalid("invalid attack stats flags"));
        }
        let mut opt = |bit: u8| -> io::Result<Option<i64>> {
            if flags & bit != 0 {
                Ok(Some(input.zigzag_i64()?))
            } else {
                Ok(None)
            }
        };
        Ok(Self {
            river: [opt(1)?, opt(2)?],
            fort: [opt(4)?, opt(8)?],
            snow: opt(16)?,
            night: opt(32)?,
        })
    }
}

replay_rows::structure!(AttackTerrain { terrain: i32, attack: Option<i64> });
impl Value for AttackTerrain {
    #[cfg(feature = "test-support")]
    const STRUCT_FIELDS: usize = 2;
    const MINIMUM_ENCODED_BYTES: usize = 2;

    fn heap_bytes(&self) -> usize {
        0
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        Ok(1
            + replay_rows::codec::zigzag_i32_len(self.terrain)
            + self.attack.map_or(0, replay_rows::codec::zigzag_i64_len))
    }

    fn try_clone(&self) -> io::Result<Self> {
        Ok(*self)
    }

    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        output.push(u8::from(self.attack.is_some()));
        replay_rows::codec::put_zigzag_i32(output, self.terrain);
        if let Some(attack) = self.attack {
            replay_rows::codec::put_zigzag_i64(output, attack);
        }
        Ok(())
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        let has_attack = match input.u8()? {
            0 => false,
            1 => true,
            _ => return Err(invalid("invalid attack terrain tag")),
        };
        let terrain = input.zigzag_i32()?;
        let attack = if has_attack {
            Some(input.zigzag_i64()?)
        } else {
            None
        };
        Ok(Self { terrain, attack })
    }
}

fn attack_terrain_list_len(list: &[AttackTerrain]) -> io::Result<usize> {
    let count = u32::try_from(list.len()).map_err(|_| invalid("attack terrain list overflow"))?;
    let mut size = replay_rows::codec::varint_u32_len(count);
    for entry in list {
        size = allocation::add(size, Value::encoded_bytes(entry)?)?;
    }
    Ok(size)
}

fn put_attack_terrain_list(output: &mut Vec<u8>, list: &[AttackTerrain]) -> io::Result<()> {
    let count = u32::try_from(list.len()).map_err(|_| invalid("attack terrain list overflow"))?;
    replay_rows::codec::put_varint_u32(output, count);
    for entry in list {
        entry.encode_reserved(output)?;
    }
    Ok(())
}

fn decode_attack_terrain_list(input: &mut Decoder<'_>) -> io::Result<Vec<AttackTerrain>> {
    let count = input.varint_count(AttackTerrain::MINIMUM_ENCODED_BYTES)?;
    let mut out = Vec::new();
    allocation::reserve(&mut out, count)?;
    for _ in 0..count {
        out.push(AttackTerrain::decode(input)?);
    }
    Ok(out)
}

replay_rows::structure!(DivisionAttackInputs {
    sample_hour: PacketHour,
    template: Option<u64>,
    stats: AttackStats,
    terrain: Option<Vec<AttackTerrain>>,
    acclimatization: Option<i64>
});
impl Value for DivisionAttackInputs {
    #[cfg(feature = "test-support")]
    const STRUCT_FIELDS: usize = 5;
    const MINIMUM_ENCODED_BYTES: usize = 1 + PacketHour::MINIMUM_ENCODED_BYTES;

    fn heap_bytes(&self) -> usize {
        Value::heap_bytes(&self.terrain)
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        let mut size = allocation::add(1, Value::encoded_bytes(&self.sample_hour)?)?;
        if let Some(template) = self.template {
            size += replay_rows::codec::handle_u64_len(template);
        }
        if self.stats != AttackStats::default() {
            size = allocation::add(size, Value::encoded_bytes(&self.stats)?)?;
        }
        if let Some(terrain) = &self.terrain {
            size = allocation::add(size, attack_terrain_list_len(terrain)?)?;
        }
        if let Some(acclimatization) = self.acclimatization {
            size += replay_rows::codec::zigzag_i64_len(acclimatization);
        }
        Ok(size)
    }

    fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            terrain: Value::try_clone(&self.terrain)?,
            ..*self
        })
    }

    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        let has_stats = self.stats != AttackStats::default();
        let flags = u8::from(self.template.is_some())
            | (u8::from(has_stats) << 1)
            | (u8::from(self.terrain.is_some()) << 2)
            | (u8::from(self.acclimatization.is_some()) << 3);
        output.push(flags);
        self.sample_hour.encode_reserved(output)?;
        if let Some(template) = self.template {
            replay_rows::codec::put_handle_u64(output, template);
        }
        if has_stats {
            self.stats.encode_reserved(output)?;
        }
        if let Some(terrain) = &self.terrain {
            put_attack_terrain_list(output, terrain)?;
        }
        if let Some(acclimatization) = self.acclimatization {
            replay_rows::codec::put_zigzag_i64(output, acclimatization);
        }
        Ok(())
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        let flags = input.u8()?;
        if flags & !15 != 0 {
            return Err(invalid("invalid division attack inputs flags"));
        }
        let sample_hour = PacketHour::decode(input)?;
        let template = if flags & 1 != 0 {
            Some(input.handle_u64()?)
        } else {
            None
        };
        let stats = if flags & 2 != 0 {
            let stats = AttackStats::decode(input)?;
            if stats == AttackStats::default() {
                return Err(invalid("noncanonical empty division attack stats"));
            }
            stats
        } else {
            AttackStats::default()
        };
        let terrain = if flags & 4 != 0 {
            Some(decode_attack_terrain_list(input)?)
        } else {
            None
        };
        let acclimatization = if flags & 8 != 0 {
            Some(input.zigzag_i64()?)
        } else {
            None
        };
        Ok(Self {
            sample_hour,
            template,
            stats,
            terrain,
            acclimatization,
        })
    }
}

value_struct!(OrdersGroupAttackInputs { sample_hour: PacketHour, commander: Option<Option<CommanderAttackInputs>> });

replay_rows::structure!(CommanderAttackInputs {
    leader: u64,
    fort: Option<i64>,
    river: Option<i64>,
    snow: Option<i64>,
    night: Option<i64>,
    terrain: Option<Vec<AttackTerrain>>
});
impl Value for CommanderAttackInputs {
    #[cfg(feature = "test-support")]
    const STRUCT_FIELDS: usize = 6;
    const MINIMUM_ENCODED_BYTES: usize = 1;

    fn heap_bytes(&self) -> usize {
        Value::heap_bytes(&self.terrain)
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        let mut size = 1;
        if self.leader != 0 {
            size += replay_rows::codec::handle_u64_len(self.leader);
        }
        for opt in [self.fort, self.river, self.snow, self.night] {
            if let Some(value) = opt {
                size += replay_rows::codec::zigzag_i64_len(value);
            }
        }
        if let Some(terrain) = &self.terrain {
            size = allocation::add(size, attack_terrain_list_len(terrain)?)?;
        }
        Ok(size)
    }

    fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            terrain: Value::try_clone(&self.terrain)?,
            ..*self
        })
    }

    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        let flags = u8::from(self.leader != 0)
            | (u8::from(self.fort.is_some()) << 1)
            | (u8::from(self.river.is_some()) << 2)
            | (u8::from(self.snow.is_some()) << 3)
            | (u8::from(self.night.is_some()) << 4)
            | (u8::from(self.terrain.is_some()) << 5);
        output.push(flags);
        if self.leader != 0 {
            replay_rows::codec::put_handle_u64(output, self.leader);
        }
        for opt in [self.fort, self.river, self.snow, self.night] {
            if let Some(value) = opt {
                replay_rows::codec::put_zigzag_i64(output, value);
            }
        }
        if let Some(terrain) = &self.terrain {
            put_attack_terrain_list(output, terrain)?;
        }
        Ok(())
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        let flags = input.u8()?;
        if flags & !63 != 0 {
            return Err(invalid("invalid commander attack inputs flags"));
        }
        let leader = if flags & 1 != 0 {
            let value = input.handle_u64()?;
            if value == 0 {
                return Err(invalid("noncanonical zero commander attack inputs leader"));
            }
            value
        } else {
            0
        };
        let mut opt = |bit: u8| -> io::Result<Option<i64>> {
            if flags & bit != 0 {
                Ok(Some(input.zigzag_i64()?))
            } else {
                Ok(None)
            }
        };
        let fort = opt(2)?;
        let river = opt(4)?;
        let snow = opt(8)?;
        let night = opt(16)?;
        let terrain = if flags & 32 != 0 {
            Some(decode_attack_terrain_list(input)?)
        } else {
            None
        };
        Ok(Self {
            leader,
            fort,
            river,
            snow,
            night,
            terrain,
        })
    }
}

value_struct!(WeatherRegionAttackInputs { sample_hour: PacketHour, attack: Option<i64>, breakthrough: Option<i64> });
value_struct!(CountryAttackInputs { sample_hour: PacketHour, land_night_attack: Option<i64>, land_bunker_effectiveness_factor: Option<i64> });
value_struct!(ProvinceAttackInputs { sample_hour: PacketHour, fort_sum: Option<i32>, land_bunker_effectiveness_factor: Option<i64> });
impl OpaqueValue for DivisionAttackInputs {}
impl OpaqueValue for OrdersGroupAttackInputs {}
impl OpaqueValue for WeatherRegionAttackInputs {}
impl OpaqueValue for CountryAttackInputs {}
impl OpaqueValue for ProvinceAttackInputs {}

pub fn attack_terrain(domain: &[AttackTerrain], terrain: i32) -> Result<Option<i64>, String> {
    if !domain
        .windows(2)
        .all(|pair| pair[0].terrain < pair[1].terrain)
    {
        return Err("attack terrain domain is not sorted and unique".into());
    }
    domain
        .binary_search_by_key(&terrain, |entry| entry.terrain)
        .map(|at| domain[at].attack)
        .map_err(|_| format!("terrain {terrain} is outside the recorded terrain domain"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use replay_rows::codec::Decoder;

    fn round_trip<T: Value + PartialEq + std::fmt::Debug>(value: &T) -> Vec<u8> {
        let mut bytes = Vec::new();
        Value::encode(value, &mut bytes).unwrap();
        assert_eq!(Value::encoded_bytes(value).unwrap(), bytes.len());
        let mut input = Decoder::new(&bytes);
        assert_eq!(&T::decode(&mut input).unwrap(), value);
        input.finish().unwrap();
        bytes
    }

    #[test]
    fn inputs_round_trip_exact_signed_words() {
        round_trip(&Some(DivisionAttackStats {
            terrain: vec![i64::MIN, -15_000, 0, i64::MAX],
            river: [-30_000, i64::MIN + 1],
            fort: [0, -1],
            snow: 7,
            night: -50_000,
        }));
        round_trip(&Some(Some(CommanderAttackStats {
            leader: (9_u64 << 32) | 45,
            terrain: vec![10_000],
            fort: 1,
            river: -1,
            snow: i64::MAX,
            night: 0,
        })));
        round_trip(&Some(None::<CommanderAttackStats>));
        round_trip(&Some(CountryAttackModifiers {
            land_night_attack: None,
            land_bunker_effectiveness_factor: Some(-25_000),
        }));
        round_trip(&Some(RegionCombatWeather {
            army_attack_factor: Some(-10_000),
            breakthrough_factor: None,
            army_speed_factor: Some(i64::MIN),
            army_attack_speed_factor: Some(0),
        }));
        round_trip(&Some(CountryMovementModifiers {
            army_speed_factor: Some(-5_000),
            army_retreat_speed_factor: Some(i64::MAX),
            ..Default::default()
        }));
        round_trip(&Some(Some(CommanderMovementStats {
            terrain: vec![-1, 2],
        })));
        round_trip(&Some(DivisionMovementStats {
            terrain: vec![7],
            scalars: None,
            fuel_rate: -1,
            air_defense: 2,
        }));
    }

    #[test]
    fn witnessed_packets_are_empty_unless_a_payload_holds_one() {
        let empty = Witnessed::<CountryAttackInputs>(None);
        assert!(round_trip(&empty).is_empty());
        assert_eq!(
            Witnessed::<CountryAttackInputs>::decode(&mut Decoder::new(&[])).unwrap(),
            empty
        );
        let packet = CountryAttackInputs {
            sample_hour: PacketHour::Host,
            land_night_attack: Some(-20_000),
            land_bunker_effectiveness_factor: None,
        };
        let witnessed = Witnessed(Some(packet));
        assert!(!round_trip(&witnessed).is_empty());
    }

    #[test]
    fn recorded_terrain_domains_are_searched_by_index() {
        let domain = [
            AttackTerrain {
                terrain: 1,
                attack: Some(-5_000),
            },
            AttackTerrain {
                terrain: 4,
                attack: None,
            },
        ];
        assert_eq!(attack_terrain(&domain, 1), Ok(Some(-5_000)));
        assert_eq!(attack_terrain(&domain, 4), Ok(None));
        assert!(attack_terrain(&domain, 2).is_err());
        let unsorted = [domain[1], domain[0]];
        assert!(attack_terrain(&unsorted, 1).is_err());
    }

    #[test]
    fn default_division_attack_inputs_collection_round_trips() {
        let items = vec![
            DivisionAttackInputs {
                sample_hour: PacketHour::Host,
                template: None,
                stats: AttackStats::default(),
                terrain: None,
                acclimatization: None,
            };
            4
        ];
        let encoded = round_trip(&items);
        assert_eq!(encoded.len(), 1 + 4);
    }
}
