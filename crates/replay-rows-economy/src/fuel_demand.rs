use super::*;
use game_base::fuel_demand::AirInputs;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct FuelDemandUnit {
    pub reference: u64,
    pub parent: u64,
    pub ordinal: u32,
    pub owners: Option<[u32; 3]>,
    pub rate_raw: Option<i64>,
    pub reason: Vec<u8>,
    pub name: Option<Vec<u8>>,
    pub name_reason: Vec<u8>,
    pub group: Option<u64>,
    pub group_reason: Vec<u8>,
}
replay_rows::structure!(FuelDemandUnit {
    reference: u64,
    parent: u64,
    ordinal: u32,
    owners: Option<[u32; 3]>,
    rate_raw: Option<i64>,
    reason: Vec<u8>,
    name: Option<Vec<u8>>,
    name_reason: Vec<u8>,
    group: Option<u64>,
    group_reason: Vec<u8>,
});
impl FuelDemandUnit {
    fn flags(&self) -> u16 {
        u16::from(self.parent != 0)
            | (u16::from(self.ordinal != 0) << 1)
            | (u16::from(self.owners.is_some()) << 2)
            | (u16::from(self.rate_raw.is_some()) << 3)
            | (u16::from(!self.reason.is_empty()) << 4)
            | (u16::from(self.name.is_some()) << 5)
            | (u16::from(!self.name_reason.is_empty()) << 6)
            | (u16::from(self.group.is_some()) << 7)
            | (u16::from(!self.group_reason.is_empty()) << 8)
    }
}
impl Value for FuelDemandUnit {
    #[cfg(any(test, feature = "test-support"))]
    const STRUCT_FIELDS: usize = 10;
    const MINIMUM_ENCODED_BYTES: usize = 3;

    fn heap_bytes(&self) -> usize {
        Value::heap_bytes(&self.reason)
            + Value::heap_bytes(&self.name)
            + Value::heap_bytes(&self.name_reason)
            + Value::heap_bytes(&self.group_reason)
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        let flags = self.flags();
        let mut size = replay_rows::codec::varint_u32_len(u32::from(flags))
            + replay_rows::codec::handle_u64_len(self.reference);
        if self.parent != 0 {
            size += replay_rows::codec::handle_u64_len(self.parent);
        }
        if self.ordinal != 0 {
            size += replay_rows::codec::varint_u32_len(self.ordinal);
        }
        if let Some(owners) = self.owners {
            size += replay_rows::codec::varint_u32_len(owners[0])
                + replay_rows::codec::varint_u32_len(owners[1])
                + replay_rows::codec::varint_u32_len(owners[2]);
        }
        if let Some(rate) = self.rate_raw {
            size += replay_rows::codec::zigzag_i64_len(rate);
        }
        if !self.reason.is_empty() {
            size = allocation::add(size, replay_rows::codec::compact_bytes_len(&self.reason)?)?;
        }
        if let Some(name) = &self.name {
            size = allocation::add(size, replay_rows::codec::compact_bytes_len(name)?)?;
        }
        if !self.name_reason.is_empty() {
            size = allocation::add(size, replay_rows::codec::compact_bytes_len(&self.name_reason)?)?;
        }
        if let Some(group) = self.group {
            size += replay_rows::codec::handle_u64_len(group);
        }
        if !self.group_reason.is_empty() {
            size = allocation::add(size, replay_rows::codec::compact_bytes_len(&self.group_reason)?)?;
        }
        Ok(size)
    }

    fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            reference: self.reference,
            parent: self.parent,
            ordinal: self.ordinal,
            owners: self.owners,
            rate_raw: self.rate_raw,
            reason: Value::try_clone(&self.reason)?,
            name: Value::try_clone(&self.name)?,
            name_reason: Value::try_clone(&self.name_reason)?,
            group: self.group,
            group_reason: Value::try_clone(&self.group_reason)?,
        })
    }

    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        replay_rows::codec::put_varint_u32(output, u32::from(self.flags()));
        replay_rows::codec::put_handle_u64(output, self.reference);
        if self.parent != 0 {
            replay_rows::codec::put_handle_u64(output, self.parent);
        }
        if self.ordinal != 0 {
            replay_rows::codec::put_varint_u32(output, self.ordinal);
        }
        if let Some(owners) = self.owners {
            for owner in owners {
                replay_rows::codec::put_varint_u32(output, owner);
            }
        }
        if let Some(rate) = self.rate_raw {
            replay_rows::codec::put_zigzag_i64(output, rate);
        }
        if !self.reason.is_empty() {
            replay_rows::codec::put_compact_bytes(output, &self.reason)?;
        }
        if let Some(name) = &self.name {
            replay_rows::codec::put_compact_bytes(output, name)?;
        }
        if !self.name_reason.is_empty() {
            replay_rows::codec::put_compact_bytes(output, &self.name_reason)?;
        }
        if let Some(group) = self.group {
            replay_rows::codec::put_handle_u64(output, group);
        }
        if !self.group_reason.is_empty() {
            replay_rows::codec::put_compact_bytes(output, &self.group_reason)?;
        }
        Ok(())
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        let flags = input.varint_u32()?;
        if flags >> 9 != 0 {
            return Err(invalid("invalid fuel demand unit flags"));
        }
        let reference = input.handle_u64()?;
        let parent = if flags & 1 != 0 {
            let value = input.handle_u64()?;
            if value == 0 {
                return Err(invalid("noncanonical zero fuel demand unit parent"));
            }
            value
        } else {
            0
        };
        let ordinal = if flags & 2 != 0 {
            let value = input.varint_u32()?;
            if value == 0 {
                return Err(invalid("noncanonical zero fuel demand unit ordinal"));
            }
            value
        } else {
            0
        };
        let owners = if flags & 4 != 0 {
            Some([input.varint_u32()?, input.varint_u32()?, input.varint_u32()?])
        } else {
            None
        };
        let rate_raw = if flags & 8 != 0 { Some(input.zigzag_i64()?) } else { None };
        let reason = if flags & 16 != 0 {
            let bytes = input.compact_bytes()?;
            if bytes.is_empty() {
                return Err(invalid("noncanonical empty fuel demand unit reason"));
            }
            bytes
        } else {
            Vec::new()
        };
        let name = if flags & 32 != 0 { Some(input.compact_bytes()?) } else { None };
        let name_reason = if flags & 64 != 0 {
            let bytes = input.compact_bytes()?;
            if bytes.is_empty() {
                return Err(invalid("noncanonical empty fuel demand unit name reason"));
            }
            bytes
        } else {
            Vec::new()
        };
        let group = if flags & 128 != 0 { Some(input.handle_u64()?) } else { None };
        let group_reason = if flags & 256 != 0 {
            let bytes = input.compact_bytes()?;
            if bytes.is_empty() {
                return Err(invalid("noncanonical empty fuel demand unit group reason"));
            }
            bytes
        } else {
            Vec::new()
        };
        Ok(Self { reference, parent, ordinal, owners, rate_raw, reason, name, name_reason, group, group_reason })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct FuelDemandGroup {
    pub reference: u64,
    pub country: u32,
    pub parent: u64,
    pub army_group: u8,
    pub name: Option<Vec<u8>>,
    pub name_reason: Vec<u8>,
    pub members: Vec<u64>,
    pub children: Vec<u64>,
}
replay_rows::structure!(FuelDemandGroup {
    reference: u64,
    country: u32,
    parent: u64,
    army_group: u8,
    name: Option<Vec<u8>>,
    name_reason: Vec<u8>,
    members: Vec<u64>,
    children: Vec<u64>,
});
impl Value for FuelDemandGroup {
    #[cfg(any(test, feature = "test-support"))]
    const STRUCT_FIELDS: usize = 8;
    const MINIMUM_ENCODED_BYTES: usize = 4;

    fn heap_bytes(&self) -> usize {
        Value::heap_bytes(&self.name)
            + Value::heap_bytes(&self.name_reason)
            + Value::heap_bytes(&self.members)
            + Value::heap_bytes(&self.children)
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        let mut size = 1
            + replay_rows::codec::handle_u64_len(self.reference)
            + replay_rows::codec::varint_u32_len(self.country);
        if self.parent != 0 {
            size += replay_rows::codec::handle_u64_len(self.parent);
        }
        if self.army_group > 1 {
            size += 1;
        }
        if let Some(name) = &self.name {
            size = allocation::add(size, replay_rows::codec::compact_bytes_len(name)?)?;
        }
        if !self.name_reason.is_empty() {
            size = allocation::add(size, replay_rows::codec::compact_bytes_len(&self.name_reason)?)?;
        }
        if !self.members.is_empty() {
            size = allocation::add(size, replay_rows::codec::handle_list_len(&self.members)?)?;
        }
        if !self.children.is_empty() {
            size = allocation::add(size, replay_rows::codec::handle_list_len(&self.children)?)?;
        }
        Ok(size)
    }

    fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            reference: self.reference,
            country: self.country,
            parent: self.parent,
            army_group: self.army_group,
            name: Value::try_clone(&self.name)?,
            name_reason: Value::try_clone(&self.name_reason)?,
            members: Value::try_clone(&self.members)?,
            children: Value::try_clone(&self.children)?,
        })
    }

    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        let ag_bits = match self.army_group {
            0 => 0_u8,
            1 => 1_u8,
            _ => 2_u8,
        };
        let flags = ag_bits
            | (u8::from(self.parent != 0) << 2)
            | (u8::from(self.name.is_some()) << 3)
            | (u8::from(!self.name_reason.is_empty()) << 4)
            | (u8::from(!self.members.is_empty()) << 5)
            | (u8::from(!self.children.is_empty()) << 6);
        output.push(flags);
        replay_rows::codec::put_handle_u64(output, self.reference);
        replay_rows::codec::put_varint_u32(output, self.country);
        if self.parent != 0 {
            replay_rows::codec::put_handle_u64(output, self.parent);
        }
        if self.army_group > 1 {
            output.push(self.army_group);
        }
        if let Some(name) = &self.name {
            replay_rows::codec::put_compact_bytes(output, name)?;
        }
        if !self.name_reason.is_empty() {
            replay_rows::codec::put_compact_bytes(output, &self.name_reason)?;
        }
        if !self.members.is_empty() {
            replay_rows::codec::put_handle_list(output, &self.members)?;
        }
        if !self.children.is_empty() {
            replay_rows::codec::put_handle_list(output, &self.children)?;
        }
        Ok(())
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        let flags = input.u8()?;
        if flags & !127 != 0 || flags & 3 == 3 {
            return Err(invalid("invalid fuel demand group flags"));
        }
        let reference = input.handle_u64()?;
        let country = input.varint_u32()?;
        let parent = if flags & 4 != 0 {
            let value = input.handle_u64()?;
            if value == 0 {
                return Err(invalid("noncanonical zero fuel demand group parent"));
            }
            value
        } else {
            0
        };
        let army_group = match flags & 3 {
            0 => 0,
            1 => 1,
            2 => {
                let value = input.u8()?;
                if value <= 1 {
                    return Err(invalid("noncanonical fuel demand army_group"));
                }
                value
            }
            _ => unreachable!(),
        };
        let name = if flags & 8 != 0 { Some(input.compact_bytes()?) } else { None };
        let name_reason = if flags & 16 != 0 {
            let bytes = input.compact_bytes()?;
            if bytes.is_empty() {
                return Err(invalid("noncanonical empty fuel demand group name reason"));
            }
            bytes
        } else {
            Vec::new()
        };
        let members = if flags & 32 != 0 {
            let list = input.handle_list()?;
            if list.is_empty() {
                return Err(invalid("noncanonical empty fuel demand group members"));
            }
            list
        } else {
            Vec::new()
        };
        let children = if flags & 64 != 0 {
            let list = input.handle_list()?;
            if list.is_empty() {
                return Err(invalid("noncanonical empty fuel demand group children"));
            }
            list
        } else {
            Vec::new()
        };
        Ok(Self { reference, country, parent, army_group, name, name_reason, members, children })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct FuelDemandFleet {
    pub reference: u64,
    pub name: Option<Vec<u8>>,
    pub name_reason: Vec<u8>,
}
replay_rows::structure!(FuelDemandFleet {
    reference: u64,
    name: Option<Vec<u8>>,
    name_reason: Vec<u8>,
});
impl Value for FuelDemandFleet {
    #[cfg(any(test, feature = "test-support"))]
    const STRUCT_FIELDS: usize = 3;
    const MINIMUM_ENCODED_BYTES: usize = 3;

    fn heap_bytes(&self) -> usize {
        Value::heap_bytes(&self.name) + Value::heap_bytes(&self.name_reason)
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        let mut size = 1 + replay_rows::codec::handle_u64_len(self.reference);
        if let Some(name) = &self.name {
            size = allocation::add(size, replay_rows::codec::compact_bytes_len(name)?)?;
        }
        if !self.name_reason.is_empty() {
            size = allocation::add(size, replay_rows::codec::compact_bytes_len(&self.name_reason)?)?;
        }
        Ok(size)
    }

    fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            reference: self.reference,
            name: Value::try_clone(&self.name)?,
            name_reason: Value::try_clone(&self.name_reason)?,
        })
    }

    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        let flags = u8::from(self.name.is_some()) | (u8::from(!self.name_reason.is_empty()) << 1);
        output.push(flags);
        replay_rows::codec::put_handle_u64(output, self.reference);
        if let Some(name) = &self.name {
            replay_rows::codec::put_compact_bytes(output, name)?;
        }
        if !self.name_reason.is_empty() {
            replay_rows::codec::put_compact_bytes(output, &self.name_reason)?;
        }
        Ok(())
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        let flags = input.u8()?;
        if flags & !3 != 0 {
            return Err(invalid("invalid fuel demand fleet flags"));
        }
        let reference = input.handle_u64()?;
        let name = if flags & 1 != 0 { Some(input.compact_bytes()?) } else { None };
        let name_reason = if flags & 2 != 0 {
            let bytes = input.compact_bytes()?;
            if bytes.is_empty() {
                return Err(invalid("noncanonical empty fuel demand fleet name reason"));
            }
            bytes
        } else {
            Vec::new()
        };
        Ok(Self { reference, name, name_reason })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct FuelDemandWing {
    pub reference: u64,
    pub owner: Option<u32>,
    pub country_override: Option<i32>,
    pub owner_reason: Vec<u8>,
    pub pool_ordinal: u32,
    pub wing_ordinal: u32,
    pub name: Option<Vec<u8>>,
    pub name_reason: Vec<u8>,
    pub inputs: Option<AirInputs>,
    pub context: Option<u32>,
    pub reason: Vec<u8>,
}
replay_rows::structure!(FuelDemandWing {
    reference: u64,
    owner: Option<u32>,
    country_override: Option<i32>,
    owner_reason: Vec<u8>,
    pool_ordinal: u32,
    wing_ordinal: u32,
    name: Option<Vec<u8>>,
    name_reason: Vec<u8>,
    inputs: Option<AirInputs>,
    context: Option<u32>,
    reason: Vec<u8>,
});
impl FuelDemandWing {
    fn flags(&self) -> u16 {
        u16::from(self.owner.is_some())
            | (u16::from(self.country_override.is_some()) << 1)
            | (u16::from(!self.owner_reason.is_empty()) << 2)
            | (u16::from(self.pool_ordinal != 0) << 3)
            | (u16::from(self.wing_ordinal != 0) << 4)
            | (u16::from(self.name.is_some()) << 5)
            | (u16::from(!self.name_reason.is_empty()) << 6)
            | (u16::from(self.inputs.is_some()) << 7)
            | (u16::from(self.context.is_some()) << 8)
            | (u16::from(!self.reason.is_empty()) << 9)
    }
}
impl Value for FuelDemandWing {
    #[cfg(any(test, feature = "test-support"))]
    const STRUCT_FIELDS: usize = 11;
    const MINIMUM_ENCODED_BYTES: usize = 3;

    fn heap_bytes(&self) -> usize {
        Value::heap_bytes(&self.owner_reason)
            + Value::heap_bytes(&self.name)
            + Value::heap_bytes(&self.name_reason)
            + Value::heap_bytes(&self.reason)
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        let mut size = replay_rows::codec::varint_u32_len(u32::from(self.flags()))
            + replay_rows::codec::handle_u64_len(self.reference);
        if let Some(owner) = self.owner {
            size += replay_rows::codec::varint_u32_len(owner);
        }
        if let Some(country_override) = self.country_override {
            size += replay_rows::codec::zigzag_i32_len(country_override);
        }
        if !self.owner_reason.is_empty() {
            size = allocation::add(size, replay_rows::codec::compact_bytes_len(&self.owner_reason)?)?;
        }
        if self.pool_ordinal != 0 {
            size += replay_rows::codec::varint_u32_len(self.pool_ordinal);
        }
        if self.wing_ordinal != 0 {
            size += replay_rows::codec::varint_u32_len(self.wing_ordinal);
        }
        if let Some(name) = &self.name {
            size = allocation::add(size, replay_rows::codec::compact_bytes_len(name)?)?;
        }
        if !self.name_reason.is_empty() {
            size = allocation::add(size, replay_rows::codec::compact_bytes_len(&self.name_reason)?)?;
        }
        if let Some(inputs) = &self.inputs {
            size = allocation::add(size, Value::encoded_bytes(inputs)?)?;
        }
        if let Some(context) = self.context {
            size += replay_rows::codec::varint_u32_len(context);
        }
        if !self.reason.is_empty() {
            size = allocation::add(size, replay_rows::codec::compact_bytes_len(&self.reason)?)?;
        }
        Ok(size)
    }

    fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            reference: self.reference,
            owner: self.owner,
            country_override: self.country_override,
            owner_reason: Value::try_clone(&self.owner_reason)?,
            pool_ordinal: self.pool_ordinal,
            wing_ordinal: self.wing_ordinal,
            name: Value::try_clone(&self.name)?,
            name_reason: Value::try_clone(&self.name_reason)?,
            inputs: self.inputs,
            context: self.context,
            reason: Value::try_clone(&self.reason)?,
        })
    }

    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        replay_rows::codec::put_varint_u32(output, u32::from(self.flags()));
        replay_rows::codec::put_handle_u64(output, self.reference);
        if let Some(owner) = self.owner {
            replay_rows::codec::put_varint_u32(output, owner);
        }
        if let Some(country_override) = self.country_override {
            replay_rows::codec::put_zigzag_i32(output, country_override);
        }
        if !self.owner_reason.is_empty() {
            replay_rows::codec::put_compact_bytes(output, &self.owner_reason)?;
        }
        if self.pool_ordinal != 0 {
            replay_rows::codec::put_varint_u32(output, self.pool_ordinal);
        }
        if self.wing_ordinal != 0 {
            replay_rows::codec::put_varint_u32(output, self.wing_ordinal);
        }
        if let Some(name) = &self.name {
            replay_rows::codec::put_compact_bytes(output, name)?;
        }
        if !self.name_reason.is_empty() {
            replay_rows::codec::put_compact_bytes(output, &self.name_reason)?;
        }
        if let Some(inputs) = &self.inputs {
            inputs.encode_reserved(output)?;
        }
        if let Some(context) = self.context {
            replay_rows::codec::put_varint_u32(output, context);
        }
        if !self.reason.is_empty() {
            replay_rows::codec::put_compact_bytes(output, &self.reason)?;
        }
        Ok(())
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        let flags = input.varint_u32()?;
        if flags >> 10 != 0 {
            return Err(invalid("invalid fuel demand wing flags"));
        }
        let reference = input.handle_u64()?;
        let owner = if flags & 1 != 0 { Some(input.varint_u32()?) } else { None };
        let country_override = if flags & 2 != 0 { Some(input.zigzag_i32()?) } else { None };
        let owner_reason = if flags & 4 != 0 {
            let bytes = input.compact_bytes()?;
            if bytes.is_empty() {
                return Err(invalid("noncanonical empty fuel demand wing owner reason"));
            }
            bytes
        } else {
            Vec::new()
        };
        let pool_ordinal = if flags & 8 != 0 {
            let value = input.varint_u32()?;
            if value == 0 {
                return Err(invalid("noncanonical zero fuel demand wing pool ordinal"));
            }
            value
        } else {
            0
        };
        let wing_ordinal = if flags & 16 != 0 {
            let value = input.varint_u32()?;
            if value == 0 {
                return Err(invalid("noncanonical zero fuel demand wing ordinal"));
            }
            value
        } else {
            0
        };
        let name = if flags & 32 != 0 { Some(input.compact_bytes()?) } else { None };
        let name_reason = if flags & 64 != 0 {
            let bytes = input.compact_bytes()?;
            if bytes.is_empty() {
                return Err(invalid("noncanonical empty fuel demand wing name reason"));
            }
            bytes
        } else {
            Vec::new()
        };
        let inputs = if flags & 128 != 0 { Some(<AirInputs as Value>::decode(input)?) } else { None };
        let context = if flags & 256 != 0 { Some(input.varint_u32()?) } else { None };
        let reason = if flags & 512 != 0 {
            let bytes = input.compact_bytes()?;
            if bytes.is_empty() {
                return Err(invalid("noncanonical empty fuel demand wing reason"));
            }
            bytes
        } else {
            Vec::new()
        };
        Ok(Self {
            reference,
            owner,
            country_override,
            owner_reason,
            pool_ordinal,
            wing_ordinal,
            name,
            name_reason,
            inputs,
            context,
            reason,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct FuelDemandSite {
    pub list: u8,
    pub ordinal: u32,
    pub base: u64,
    pub container_owner: Option<u32>,
    pub capacity_raw: Option<i64>,
    pub demilitarized: Option<u8>,
    pub wings: Vec<FuelDemandWing>,
    pub reason: Vec<u8>,
}
replay_rows::structure!(FuelDemandSite {
    list: u8,
    ordinal: u32,
    base: u64,
    container_owner: Option<u32>,
    capacity_raw: Option<i64>,
    demilitarized: Option<u8>,
    wings: Vec<FuelDemandWing>,
    reason: Vec<u8>,
});
impl Value for FuelDemandSite {
    #[cfg(any(test, feature = "test-support"))]
    const STRUCT_FIELDS: usize = 8;
    const MINIMUM_ENCODED_BYTES: usize = 4;

    fn heap_bytes(&self) -> usize {
        Value::heap_bytes(&self.wings) + Value::heap_bytes(&self.reason)
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        let mut size = 1
            + replay_rows::codec::varint_u32_len(self.ordinal)
            + replay_rows::codec::handle_u64_len(self.base);
        if self.list > 1 {
            size += 1;
        }
        if let Some(owner) = self.container_owner {
            size += replay_rows::codec::varint_u32_len(owner);
        }
        if let Some(capacity) = self.capacity_raw {
            size += replay_rows::codec::zigzag_i64_len(capacity);
        }
        if self.demilitarized.is_some() {
            size += 1;
        }
        if !self.wings.is_empty() {
            let count = u32::try_from(self.wings.len())
                .map_err(|_| invalid("nested collection count exceeds u32"))?;
            size = allocation::add(size, replay_rows::codec::varint_u32_len(count))?;
            size = allocation::add(size, Value::encoded_many_bytes(&self.wings)?)?;
        }
        if !self.reason.is_empty() {
            size = allocation::add(size, replay_rows::codec::compact_bytes_len(&self.reason)?)?;
        }
        Ok(size)
    }

    fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            list: self.list,
            ordinal: self.ordinal,
            base: self.base,
            container_owner: self.container_owner,
            capacity_raw: self.capacity_raw,
            demilitarized: self.demilitarized,
            wings: Value::try_clone(&self.wings)?,
            reason: Value::try_clone(&self.reason)?,
        })
    }

    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        let list_bits = match self.list {
            0 => 0_u8,
            1 => 1_u8,
            _ => 2_u8,
        };
        let flags = list_bits
            | (u8::from(self.container_owner.is_some()) << 2)
            | (u8::from(self.capacity_raw.is_some()) << 3)
            | (u8::from(self.demilitarized.is_some()) << 4)
            | (u8::from(!self.wings.is_empty()) << 5)
            | (u8::from(!self.reason.is_empty()) << 6);
        output.push(flags);
        if self.list > 1 {
            output.push(self.list);
        }
        replay_rows::codec::put_varint_u32(output, self.ordinal);
        replay_rows::codec::put_handle_u64(output, self.base);
        if let Some(owner) = self.container_owner {
            replay_rows::codec::put_varint_u32(output, owner);
        }
        if let Some(capacity) = self.capacity_raw {
            replay_rows::codec::put_zigzag_i64(output, capacity);
        }
        if let Some(demilitarized) = self.demilitarized {
            output.push(demilitarized);
        }
        if !self.wings.is_empty() {
            replay_rows::codec::put_varint_usize(output, self.wings.len())?;
            Value::encode_many(&self.wings, output)?;
        }
        if !self.reason.is_empty() {
            replay_rows::codec::put_compact_bytes(output, &self.reason)?;
        }
        Ok(())
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        let flags = input.u8()?;
        if flags & !127 != 0 || flags & 3 == 3 {
            return Err(invalid("invalid fuel demand site flags"));
        }
        let list = match flags & 3 {
            0 => 0,
            1 => 1,
            2 => {
                let value = input.u8()?;
                if value <= 1 {
                    return Err(invalid("noncanonical fuel demand site list"));
                }
                value
            }
            _ => unreachable!(),
        };
        let ordinal = input.varint_u32()?;
        let base = input.handle_u64()?;
        let container_owner = if flags & 4 != 0 { Some(input.varint_u32()?) } else { None };
        let capacity_raw = if flags & 8 != 0 { Some(input.zigzag_i64()?) } else { None };
        let demilitarized = if flags & 16 != 0 { Some(input.u8()?) } else { None };
        let wings = if flags & 32 != 0 {
            let count = input.varint_count(FuelDemandWing::MINIMUM_ENCODED_BYTES)?;
            if count == 0 {
                return Err(invalid("noncanonical empty fuel demand site wings"));
            }
            FuelDemandWing::decode_many(count, input)?
        } else {
            Vec::new()
        };
        let reason = if flags & 64 != 0 {
            let bytes = input.compact_bytes()?;
            if bytes.is_empty() {
                return Err(invalid("noncanonical empty fuel demand site reason"));
            }
            bytes
        } else {
            Vec::new()
        };
        Ok(Self { list, ordinal, base, container_owner, capacity_raw, demilitarized, wings, reason })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct FuelDemandContext {
    pub region: u32,
    pub sums: [i64; 24],
}
replay_rows::structure!(FuelDemandContext {
    region: u32,
    sums: [i64; 24],
});
impl FuelDemandContext {
    fn mask(&self) -> u32 {
        let mut mask = 0_u32;
        for (index, &value) in self.sums.iter().enumerate() {
            if value != 0 {
                mask |= 1_u32 << index;
            }
        }
        mask
    }
}
impl Value for FuelDemandContext {
    #[cfg(any(test, feature = "test-support"))]
    const STRUCT_FIELDS: usize = 2;
    const MINIMUM_ENCODED_BYTES: usize = 2;

    fn heap_bytes(&self) -> usize {
        0
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        let mask = self.mask();
        let mut size = replay_rows::codec::varint_u32_len(self.region)
            + replay_rows::codec::varint_u32_len(mask);
        for &value in &self.sums {
            if value != 0 {
                size += replay_rows::codec::zigzag_i64_len(value);
            }
        }
        Ok(size)
    }

    fn try_clone(&self) -> io::Result<Self> {
        Ok(self.clone())
    }

    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        let mask = self.mask();
        replay_rows::codec::put_varint_u32(output, self.region);
        replay_rows::codec::put_varint_u32(output, mask);
        for &value in &self.sums {
            if value != 0 {
                replay_rows::codec::put_zigzag_i64(output, value);
            }
        }
        Ok(())
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        let region = input.varint_u32()?;
        let mask = input.varint_u32()?;
        if mask >> 24 != 0 {
            return Err(invalid("invalid fuel demand context mask"));
        }
        let mut sums = [0_i64; 24];
        for (index, slot) in sums.iter_mut().enumerate() {
            if mask & (1_u32 << index) != 0 {
                let value = input.zigzag_i64()?;
                if value == 0 {
                    return Err(invalid("noncanonical zero fuel demand context sum"));
                }
                *slot = value;
            }
        }
        Ok(Self { region, sums })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub enum FuelDemandHour {
    #[default]
    Host,
    Stamped(i32),
    Historical(i32),
}

impl FuelDemandHour {
    pub fn at(self, read_hour: i32) -> i32 {
        match self {
            Self::Host => read_hour,
            Self::Stamped(hour) | Self::Historical(hour) => hour,
        }
    }
}

impl Value for FuelDemandHour {
    fn heap_bytes(&self) -> usize {
        0
    }
    const MINIMUM_ENCODED_BYTES: usize = 1;
    fn encoded_bytes(&self) -> io::Result<usize> {
        Ok(match self {
            Self::Host => 1,
            Self::Stamped(_) | Self::Historical(_) => 1 + size_of::<i32>(),
        })
    }
    fn recorded_bytes(&self) -> io::Result<usize> {
        Ok(match self {
            Self::Host => 1,
            Self::Stamped(_) => 1 + size_of::<i32>(),
            Self::Historical(_) => size_of::<i32>(),
        })
    }
    fn try_clone(&self) -> io::Result<Self> {
        Ok(*self)
    }
    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        match *self {
            Self::Host => output.push(0),
            Self::Stamped(hour) | Self::Historical(hour) => {
                output.push(1);
                output.extend_from_slice(&hour.to_le_bytes());
            }
        }
        Ok(())
    }
    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        match input.u8()? {
            0 => Ok(Self::Host),
            1 => input.i32().map(Self::Stamped),
            _ => Err(invalid("invalid fuel demand hour tag")),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct FuelDemandRead {
    pub hour: FuelDemandHour,
    pub country_instance: Option<u32>,
    pub divisions: Vec<FuelDemandUnit>,
    pub army_reason: Vec<u8>,
    pub groups: Vec<FuelDemandGroup>,
    pub group_reason: Vec<u8>,
    pub fleets: Vec<FuelDemandFleet>,
    pub task_forces: Vec<FuelDemandUnit>,
    pub navy_reason: Vec<u8>,
    pub sites: Vec<FuelDemandSite>,
    pub air_reason: Vec<u8>,
    pub contexts: Vec<FuelDemandContext>,
    pub reason: Vec<u8>,
}
value_struct!(FuelDemandRead { hour: FuelDemandHour, country_instance: Option<u32>,
    divisions: Vec<FuelDemandUnit>, army_reason: Vec<u8>, groups: Vec<FuelDemandGroup>, group_reason: Vec<u8>,
    fleets: Vec<FuelDemandFleet>, task_forces: Vec<FuelDemandUnit>, navy_reason: Vec<u8>,
    sites: Vec<FuelDemandSite>, air_reason: Vec<u8>, contexts: Vec<FuelDemandContext>, reason: Vec<u8> });
opaque_value!(FuelDemandRead);

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub enum FuelDemandPart {
    Division(FuelDemandUnit),
    Group(FuelDemandGroup),
    Fleet(FuelDemandFleet),
    TaskForce(FuelDemandUnit),
    Site(FuelDemandSite),
    Context(FuelDemandContext),
}

impl Default for FuelDemandPart {
    fn default() -> Self {
        Self::Division(FuelDemandUnit::default())
    }
}

impl FuelDemandPart {
    pub const KINDS: u8 = 6;

    pub fn kind(&self) -> u8 {
        match self {
            Self::Division(_) => 0,
            Self::Group(_) => 1,
            Self::Fleet(_) => 2,
            Self::TaskForce(_) => 3,
            Self::Site(_) => 4,
            Self::Context(_) => 5,
        }
    }

    pub fn ident(&self) -> u64 {
        match self {
            Self::Division(unit) | Self::TaskForce(unit) => unit.reference,
            Self::Group(group) => group.reference,
            Self::Fleet(fleet) => fleet.reference,
            Self::Site(site) => (u64::from(site.list) << 32) | u64::from(site.ordinal),
            Self::Context(context) => u64::from(context.region),
        }
    }
}

impl Value for FuelDemandPart {
    fn heap_bytes(&self) -> usize {
        match self {
            Self::Division(value) | Self::TaskForce(value) => Value::heap_bytes(value),
            Self::Group(value) => Value::heap_bytes(value),
            Self::Fleet(value) => Value::heap_bytes(value),
            Self::Site(value) => Value::heap_bytes(value),
            Self::Context(value) => Value::heap_bytes(value),
        }
    }
    const MINIMUM_ENCODED_BYTES: usize = 1;
    fn encoded_bytes(&self) -> io::Result<usize> {
        engine_allocation::add(
            1,
            match self {
                Self::Division(unit) | Self::TaskForce(unit) => Value::encoded_bytes(unit)?,
                Self::Group(group) => Value::encoded_bytes(group)?,
                Self::Fleet(fleet) => Value::encoded_bytes(fleet)?,
                Self::Site(site) => Value::encoded_bytes(site)?,
                Self::Context(context) => Value::encoded_bytes(context)?,
            },
        )
    }
    fn try_clone(&self) -> io::Result<Self> {
        Ok(match self {
            Self::Division(unit) => Self::Division(Value::try_clone(unit)?),
            Self::Group(group) => Self::Group(Value::try_clone(group)?),
            Self::Fleet(fleet) => Self::Fleet(Value::try_clone(fleet)?),
            Self::TaskForce(unit) => Self::TaskForce(Value::try_clone(unit)?),
            Self::Site(site) => Self::Site(Value::try_clone(site)?),
            Self::Context(context) => Self::Context(Value::try_clone(context)?),
        })
    }
    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        output.push(self.kind());
        match self {
            Self::Division(unit) | Self::TaskForce(unit) => Value::encode_reserved(unit, output),
            Self::Group(group) => Value::encode_reserved(group, output),
            Self::Fleet(fleet) => Value::encode_reserved(fleet, output),
            Self::Site(site) => Value::encode_reserved(site, output),
            Self::Context(context) => Value::encode_reserved(context, output),
        }
    }
    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        Ok(match input.u8()? {
            0 => Self::Division(Value::decode(input)?),
            1 => Self::Group(Value::decode(input)?),
            2 => Self::Fleet(Value::decode(input)?),
            3 => Self::TaskForce(Value::decode(input)?),
            4 => Self::Site(Value::decode(input)?),
            5 => Self::Context(Value::decode(input)?),
            _ => return Err(invalid("unknown fuel demand part")),
        })
    }
}
opaque_value!(FuelDemandPart);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct FuelDemandPartRow {
    pub country: u32,
    pub kind: u8,
    pub ident: u64,
    pub occurrence: u16,
    pub position: u32,
    pub part: FuelDemandPart,
}
typed_codec!(FuelDemandPartRow, 115,
 |row| (row.country as u128) << 83 | (row.kind as u128) << 80 | (row.ident as u128) << 16 | row.occurrence as u128,
 |key| Self { country: (key >> 83) as u32, kind: ((key >> 80) & 7) as u8, ident: (key >> 16) as u64, occurrence: key as u16, ..Default::default() },
 { 0 => (position): U32, 1 => (part): Opaque },
 |row| { if row.kind >= FuelDemandPart::KINDS || row.part.kind() != row.kind || row.part.ident() != row.ident { return Err(invalid("fuel demand part outside its key")); } Ok(()) });

impl FuelDemandRead {
    pub fn splittable(&self) -> bool {
        fn fits(mut idents: impl ExactSizeIterator<Item = u64>) -> bool {
            if u32::try_from(idents.len().saturating_sub(1)).is_err() {
                return false;
            }
            let mut seen: std::collections::BTreeMap<u64, u32> = std::collections::BTreeMap::new();
            idents.all(|ident| {
                let count = seen.entry(ident).or_insert(0);
                *count += 1;
                *count <= u32::from(u16::MAX) + 1
            })
        }
        fits(self.divisions.iter().map(|unit| unit.reference))
            && fits(self.groups.iter().map(|group| group.reference))
            && fits(self.fleets.iter().map(|fleet| fleet.reference))
            && fits(self.task_forces.iter().map(|unit| unit.reference))
            && fits(
                self.sites
                    .iter()
                    .map(|site| (u64::from(site.list) << 32) | u64::from(site.ordinal)),
            )
            && fits(
                self.contexts
                    .iter()
                    .map(|context| u64::from(context.region)),
            )
    }

    pub fn split(mut self, country: u32) -> io::Result<(Self, Vec<FuelDemandPartRow>)> {
        let lists: [Vec<FuelDemandPart>; FuelDemandPart::KINDS as usize] = [
            std::mem::take(&mut self.divisions)
                .into_iter()
                .map(FuelDemandPart::Division)
                .collect(),
            std::mem::take(&mut self.groups)
                .into_iter()
                .map(FuelDemandPart::Group)
                .collect(),
            std::mem::take(&mut self.fleets)
                .into_iter()
                .map(FuelDemandPart::Fleet)
                .collect(),
            std::mem::take(&mut self.task_forces)
                .into_iter()
                .map(FuelDemandPart::TaskForce)
                .collect(),
            std::mem::take(&mut self.sites)
                .into_iter()
                .map(FuelDemandPart::Site)
                .collect(),
            std::mem::take(&mut self.contexts)
                .into_iter()
                .map(FuelDemandPart::Context)
                .collect(),
        ];
        let mut rows = Vec::new();
        engine_allocation::reserve(&mut rows, lists.iter().map(Vec::len).sum())?;
        for list in lists {
            let mut seen: std::collections::BTreeMap<u64, u32> = std::collections::BTreeMap::new();
            for (position, part) in list.into_iter().enumerate() {
                let ident = part.ident();
                let next = seen.entry(ident).or_insert(0);
                let occurrence = u16::try_from(*next)
                    .map_err(|_| invalid("fuel demand part identity repeats beyond its key"))?;
                *next += 1;
                rows.push(FuelDemandPartRow {
                    country,
                    kind: part.kind(),
                    ident,
                    occurrence,
                    position: u32::try_from(position)
                        .map_err(|_| invalid("fuel demand list too long"))?,
                    part,
                });
            }
        }
        rows.sort_unstable_by_key(RowCodec::key);
        Ok((self, rows))
    }

    fn holds_lists(&self) -> bool {
        !(self.divisions.is_empty()
            && self.groups.is_empty()
            && self.fleets.is_empty()
            && self.task_forces.is_empty()
            && self.sites.is_empty()
            && self.contexts.is_empty())
    }

    fn assemble(&mut self, parts: &[FuelDemandPartRow]) -> Result<(), &'static str> {
        let mut lists: [Vec<(u32, &FuelDemandPart)>; FuelDemandPart::KINDS as usize] =
            Default::default();
        for row in parts {
            lists
                .get_mut(usize::from(row.kind))
                .ok_or("fuel demand part kind unknown")?
                .push((row.position, &row.part));
        }
        for list in &mut lists {
            list.sort_unstable_by_key(|(position, _)| *position);
            if list
                .iter()
                .enumerate()
                .any(|(index, (position, _))| *position as usize != index)
            {
                return Err("fuel demand part positions do not make one list");
            }
        }
        let [divisions, groups, fleets, task_forces, sites, contexts] = lists;
        macro_rules! fill {
            ($list:ident, $field:ident, $variant:ident) => {
                self.$field = $list
                    .into_iter()
                    .map(|(_, part)| match part {
                        FuelDemandPart::$variant(value) => Ok(value.clone()),
                        _ => Err("fuel demand part differs from its list"),
                    })
                    .collect::<Result<_, _>>()?;
            };
        }
        fill!(divisions, divisions, Division);
        fill!(groups, groups, Group);
        fill!(fleets, fleets, Fleet);
        fill!(task_forces, task_forces, TaskForce);
        fill!(sites, sites, Site);
        fill!(contexts, contexts, Context);
        Ok(())
    }

    pub fn wing_rate(&self, wing: &FuelDemandWing) -> Result<i64, &'static str> {
        let inputs = wing
            .inputs
            .as_ref()
            .ok_or("fuel current wing operands unavailable")?;
        let sums = match wing.context {
            Some(index) => {
                let context = self
                    .contexts
                    .get(index as usize)
                    .filter(|context| Some(context.region) == inputs.region)
                    .ok_or("fuel current wing context identity unavailable")?;
                Some(&context.sums)
            }
            None => None,
        };
        game_base::fuel_demand::wing_rate_with_context(inputs, sums)
    }

    pub fn native_rates(&self) -> [Result<i64, &'static str>; 3] {
        if !self.reason.is_empty() {
            return [Err("fuel current demand read identity unavailable"); 3];
        }
        let units = |rows: &[FuelDemandUnit], reason: &[u8]| {
            if !reason.is_empty() {
                return Err("fuel current cached-unit census incomplete");
            }
            rows.iter().try_fold(0_i64, |sum, row| {
                row.rate_raw
                    .map(|value| sum.wrapping_add(value))
                    .ok_or("fuel current cached-unit rate unavailable")
            })
        };
        let air = (|| {
            if !self.air_reason.is_empty() {
                return Err("fuel current air-site census incomplete");
            }
            self.sites.iter().try_fold(0_i64, |sum, site| {
                if !site.reason.is_empty() {
                    return Err("fuel current air-site closure incomplete");
                }
                site.wings.iter().try_fold(sum, |sum, wing| {
                    self.wing_rate(wing).map(|value| sum.wrapping_add(value))
                })
            })
        })();
        [
            units(&self.divisions, &self.army_reason),
            units(&self.task_forces, &self.navy_reason),
            air,
        ]
    }
}

pub fn assemble_demand_parts(
    rows: &mut [CountryFuelRow],
    parts: Result<&[FuelDemandPartRow], &'static str>,
) {
    for row in rows {
        let Recorded::Value(pack) = &mut row.demand else {
            continue;
        };
        if pack.holds_lists() {
            continue;
        }
        let assembled = parts.and_then(|parts| {
            let start = parts.partition_point(|part| part.country < row.country);
            let end = parts.partition_point(|part| part.country <= row.country);
            pack.assemble(&parts[start..end])
        });
        if let Err(reason) = assembled {
            *pack = FuelDemandRead {
                hour: pack.hour,
                country_instance: pack.country_instance,
                reason: if pack.reason.is_empty() {
                    reason.as_bytes().to_vec()
                } else {
                    std::mem::take(&mut pack.reason)
                },
                ..Default::default()
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_surrender_metadata_keeps_exact_rates_and_family_refusals_independent() {
        let mut pack = FuelDemandRead {
            country_instance: None,
            divisions: vec![FuelDemandUnit {
                rate_raw: Some(17),
                ..Default::default()
            }],
            task_forces: vec![FuelDemandUnit {
                rate_raw: Some(23),
                ..Default::default()
            }],
            ..Default::default()
        };
        assert_eq!(pack.native_rates(), [Ok(17), Ok(23), Ok(0)]);
        pack.army_reason = b"synthetic army acquisition failure".to_vec();
        assert!(pack.native_rates()[0].is_err());
        assert_eq!(&pack.native_rates()[1..], &[Ok(23), Ok(0)]);
        pack.reason = b"synthetic country acquisition failure".to_vec();
        assert!(pack.native_rates().iter().all(Result::is_err));
    }
    #[test]
    fn supplying_read_roundtrip_retains_repeated_wing_occurrences_one_context_and_signed_known_values()
     {
        let input = AirInputs {
            reached: true,
            mission_first: 1,
            mission_selected: 1,
            active_count: -1,
            base_fuel: 100_000,
            air_weight: 100_000,
            mission_cost: 100_000,
            period: 1,
            region: Some(7001),
            context_counts: [2; 24],
            context_thresholds: [50_000; 24],
            ..Default::default()
        };
        let mut pack = FuelDemandRead {
            hour: FuelDemandHour::Stamped(77),
            country_instance: Some(9),
            divisions: vec![FuelDemandUnit {
                reference: 1 << 32 | 29,
                rate_raw: Some(i64::MAX),
                name: None,
                name_reason: b"synthetic retained name failure".to_vec(),
                ..Default::default()
            }],
            contexts: vec![FuelDemandContext {
                region: 7001,
                sums: [150_000; 24],
            }],
            ..Default::default()
        };
        for list in 0..2 {
            pack.sites.push(FuelDemandSite {
                list,
                ordinal: 0,
                base: 1 << 32 | 62,
                wings: (0..25)
                    .map(|ordinal| FuelDemandWing {
                        reference: 1 << 32 | 30,
                        owner: Some(7),
                        pool_ordinal: ordinal / 10,
                        wing_ordinal: ordinal % 10,
                        inputs: Some(AirInputs {
                            active_count: if list == 0 && ordinal == 0 { 0 } else { -1 },
                            ..input
                        }),
                        context: Some(0),
                        ..Default::default()
                    })
                    .collect(),
                ..Default::default()
            });
        }
        assert_eq!(pack.native_rates(), [Ok(i64::MAX), Ok(0), Ok(-4_900_000)]);
        let row = CountryFuelRow {
            country: 7,
            country_instance: Recorded::Value(Some(9)),
            demand: Recorded::Value(pack),
            ..Default::default()
        };
        let restored = row
            .delta(None)
            .unwrap()
            .unwrap()
            .apply::<CountryFuelRow>(None)
            .unwrap();
        assert_eq!(restored, row);
        let mut changed = restored.clone();
        let Recorded::Value(pack) = &mut changed.demand else {
            panic!()
        };
        pack.sites[1].wings[24].context = Some(1);
        assert_eq!(pack.native_rates()[0], Ok(i64::MAX));
        assert!(pack.native_rates()[2].is_err());
        assert_eq!(
            changed
                .delta(Some(&restored))
                .unwrap()
                .unwrap()
                .apply(Some(restored))
                .unwrap(),
            changed
        );
    }
}

replay_rows::wire_value!(
    FuelDemandHour,
);

use replay_rows::checkpoint::values::CheckpointValue;

impl CheckpointValue for FuelDemandPart {
    const MINIMUM_BYTES: usize = 1;
    fn encode(&self, output: &mut Vec<u8>) -> io::Result<()> {
        Value::encode(&self.kind(), output)?;
        match self {
            Self::Division(value) | Self::TaskForce(value) => {
                CheckpointValue::encode(value, output)
            }
            Self::Group(value) => CheckpointValue::encode(value, output),
            Self::Fleet(value) => CheckpointValue::encode(value, output),
            Self::Site(value) => CheckpointValue::encode(value, output),
            Self::Context(value) => CheckpointValue::encode(value, output),
        }
    }
    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        Ok(match input.u8()? {
            0 => Self::Division(CheckpointValue::decode(input)?),
            1 => Self::Group(CheckpointValue::decode(input)?),
            2 => Self::Fleet(CheckpointValue::decode(input)?),
            3 => Self::TaskForce(CheckpointValue::decode(input)?),
            4 => Self::Site(CheckpointValue::decode(input)?),
            5 => Self::Context(CheckpointValue::decode(input)?),
            _ => return Err(invalid("invalid checkpoint fuel demand part")),
        })
    }
}
