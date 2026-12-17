use super::*;
use replay_rows::value::value_struct;
#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct CombatModifierValue {
    pub id: u32,
    pub value_a: i64,
    pub value_b: i64,
}
replay_rows::structure!(CombatModifierValue {
    id: u32,
    value_a: i64,
    value_b: i64,
});

impl Value for CombatModifierValue {
    #[cfg(any(test, feature = "test-support"))]
    const STRUCT_FIELDS: usize = 3;
    const MINIMUM_ENCODED_BYTES: usize = 1;

    fn heap_bytes(&self) -> usize {
        0
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        let mut size = 1;
        if self.id >= 63 {
            size += replay_rows::codec::varint_len(u128::from(self.id - 63));
        }
        if self.value_a != 0 {
            size += replay_rows::codec::zigzag_i64_len(self.value_a);
        }
        if self.value_b != 0 {
            size += replay_rows::codec::zigzag_i64_len(self.value_b);
        }
        Ok(size)
    }

    fn try_clone(&self) -> io::Result<Self> {
        Ok(self.clone())
    }

    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        let inline_id = self.id.min(63) as u8;
        let flags = u8::from(self.value_a != 0) | (u8::from(self.value_b != 0) << 1) | (inline_id << 2);
        output.push(flags);
        if self.id >= 63 {
            replay_rows::codec::put_varint_u32(output, self.id - 63);
        }
        if self.value_a != 0 {
            replay_rows::codec::put_zigzag_i64(output, self.value_a);
        }
        if self.value_b != 0 {
            replay_rows::codec::put_zigzag_i64(output, self.value_b);
        }
        Ok(())
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        let flags = input.u8()?;
        let inline_id = u32::from(flags >> 2);
        let id = if inline_id == 63 {
            63_u32
                .checked_add(input.varint_u32()?)
                .ok_or_else(|| invalid("combat modifier id overflow"))?
        } else {
            inline_id
        };
        let value_a = if flags & 1 != 0 {
            let value = input.zigzag_i64()?;
            if value == 0 {
                return Err(invalid("noncanonical zero combat modifier value"));
            }
            value
        } else {
            0
        };
        let value_b = if flags & 2 != 0 {
            let value = input.zigzag_i64()?;
            if value == 0 {
                return Err(invalid("noncanonical zero combat modifier value"));
            }
            value
        } else {
            0
        };
        Ok(Self {
            id,
            value_a,
            value_b,
        })
    }
}

impl OpaqueValue for CombatModifierValue {}

#[cfg(test)]
mod compact_modifier_tests {
    use super::*;

    #[test]
    fn combat_modifier_value_compact_round_trips_and_rejects_malformed() {
        let cases = [
            CombatModifierValue { id: 0, value_a: 0, value_b: 0 },
            CombatModifierValue { id: 62, value_a: 10_000, value_b: 0 },
            CombatModifierValue { id: 63, value_a: 0, value_b: -25_000 },
            CombatModifierValue { id: 1_000, value_a: i64::MIN, value_b: i64::MAX },
            CombatModifierValue { id: u32::MAX, value_a: 1, value_b: -1 },
        ];
        for item in cases {
            let mut out = Vec::new();
            item.encode(&mut out).unwrap();
            assert_eq!(out.len(), Value::encoded_bytes(&item).unwrap());
            let mut dec = Decoder::new(&out);
            assert_eq!(CombatModifierValue::decode(&mut dec).unwrap(), item);
            dec.finish().unwrap();
        }
        assert!(CombatModifierValue::decode(&mut Decoder::new(&[1, 0])).is_err());
        assert!(CombatModifierValue::decode(&mut Decoder::new(&[2, 0])).is_err());
        let mut overflow = vec![63 << 2];
        replay_rows::codec::put_varint_u32(&mut overflow, u32::MAX);
        assert!(CombatModifierValue::decode(&mut Decoder::new(&overflow)).is_err());
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct LandCombatCommanderTrait {
    pub token_id: i32,
    pub definition_ordinal: i32,
    pub kind: u32,
    pub relevant: u8,
    pub token: Vec<u8>,
}
replay_rows::structure!(LandCombatCommanderTrait {
    token_id: i32,
    definition_ordinal: i32,
    kind: u32,
    relevant: u8,
    token: Vec<u8>
});
impl Value for LandCombatCommanderTrait {
    #[cfg(any(test, feature = "test-support"))]
    const STRUCT_FIELDS: usize = 5;
    const MINIMUM_ENCODED_BYTES: usize = 3;

    fn heap_bytes(&self) -> usize {
        Value::heap_bytes(&self.token)
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        let mut size = 1
            + replay_rows::codec::zigzag_i32_len(self.token_id)
            + replay_rows::codec::zigzag_i32_len(self.definition_ordinal);
        if self.kind != 0 {
            size += replay_rows::codec::varint_u32_len(self.kind);
        }
        if self.relevant > 1 {
            size += 1;
        }
        if !self.token.is_empty() {
            size = allocation::add(size, replay_rows::codec::compact_bytes_len(&self.token)?)?;
        }
        Ok(size)
    }

    fn try_clone(&self) -> io::Result<Self> {
        Ok(Self { token: Value::try_clone(&self.token)?, ..*self })
    }

    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        let rel_bits = match self.relevant {
            0 => 0_u8,
            1 => 1_u8,
            _ => 2_u8,
        };
        let flags = rel_bits
            | (u8::from(self.kind != 0) << 2)
            | (u8::from(!self.token.is_empty()) << 3);
        output.push(flags);
        replay_rows::codec::put_zigzag_i32(output, self.token_id);
        replay_rows::codec::put_zigzag_i32(output, self.definition_ordinal);
        if self.kind != 0 {
            replay_rows::codec::put_varint_u32(output, self.kind);
        }
        if self.relevant > 1 {
            output.push(self.relevant);
        }
        if !self.token.is_empty() {
            replay_rows::codec::put_compact_bytes(output, &self.token)?;
        }
        Ok(())
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        let flags = input.u8()?;
        if flags & !15 != 0 || flags & 3 == 3 {
            return Err(invalid("invalid commander trait flags"));
        }
        let token_id = input.zigzag_i32()?;
        let definition_ordinal = input.zigzag_i32()?;
        let kind = if flags & 4 != 0 {
            let value = input.varint_u32()?;
            if value == 0 {
                return Err(invalid("noncanonical zero commander trait kind"));
            }
            value
        } else {
            0
        };
        let relevant = match flags & 3 {
            0 => 0,
            1 => 1,
            2 => {
                let value = input.u8()?;
                if value <= 1 {
                    return Err(invalid("noncanonical commander trait relevant"));
                }
                value
            }
            _ => unreachable!(),
        };
        let token = if flags & 8 != 0 {
            let bytes = input.compact_bytes()?;
            if bytes.is_empty() {
                return Err(invalid("noncanonical empty commander trait token"));
            }
            bytes
        } else {
            Vec::new()
        };
        Ok(Self { token_id, definition_ordinal, kind, relevant, token })
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct LandCombatCommanderLearningTrait {
    pub token_id: i32,
    pub definition_ordinal: i32,
    pub required_experience: i32,
    pub experience: i64,
    pub token: Vec<u8>,
}
replay_rows::structure!(LandCombatCommanderLearningTrait {
    token_id: i32,
    definition_ordinal: i32,
    required_experience: i32,
    experience: i64,
    token: Vec<u8>
});
impl Value for LandCombatCommanderLearningTrait {
    #[cfg(any(test, feature = "test-support"))]
    const STRUCT_FIELDS: usize = 5;
    const MINIMUM_ENCODED_BYTES: usize = 5;

    fn heap_bytes(&self) -> usize {
        Value::heap_bytes(&self.token)
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        let size = replay_rows::codec::zigzag_i32_len(self.token_id)
            + replay_rows::codec::zigzag_i32_len(self.definition_ordinal)
            + replay_rows::codec::zigzag_i32_len(self.required_experience)
            + replay_rows::codec::zigzag_i64_len(self.experience);
        allocation::add(size, replay_rows::codec::compact_bytes_len(&self.token)?)
    }

    fn try_clone(&self) -> io::Result<Self> {
        Ok(Self { token: Value::try_clone(&self.token)?, ..*self })
    }

    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        replay_rows::codec::put_zigzag_i32(output, self.token_id);
        replay_rows::codec::put_zigzag_i32(output, self.definition_ordinal);
        replay_rows::codec::put_zigzag_i32(output, self.required_experience);
        replay_rows::codec::put_zigzag_i64(output, self.experience);
        replay_rows::codec::put_compact_bytes(output, &self.token)
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        Ok(Self {
            token_id: input.zigzag_i32()?,
            definition_ordinal: input.zigzag_i32()?,
            required_experience: input.zigzag_i32()?,
            experience: input.zigzag_i64()?,
            token: input.compact_bytes()?,
        })
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct LandCombatCommanderPortraitModifier {
    pub source: u8,
    pub id: u32,
    pub value: i64,
    pub metadata_flags: u32,
    pub category_mask: u32,
    pub feature_selector: u32,
}
value_struct!(LandCombatCommanderPortraitModifier {
    source: u8,
    id: u32,
    value: i64,
    metadata_flags: u32,
    category_mask: u32,
    feature_selector: u32
});

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct LandCombatCommanderPortraitTooltip {
    pub source: u8,
    pub bucket: u32,
    pub key: u32,
    pub text: Vec<u8>,
}
value_struct!(LandCombatCommanderPortraitTooltip { source: u8, bucket: u32, key: u32, text: Vec<u8> });

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct CombatCommanderSkillDefinition {
    pub present: u8,
    pub valid: u8,
    pub level: i32,
    pub required_experience: i32,
    pub category: i32,
}
value_struct!(CombatCommanderSkillDefinition {
    present: u8,
    valid: u8,
    level: i32,
    required_experience: i32,
    category: i32
});

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct CombatCommanderPortraitEntry {
    pub role: u32,
    pub size: u32,
    pub is_set: u8,
    pub kind: u32,
    pub text: Vec<u8>,
}
replay_rows::structure!(CombatCommanderPortraitEntry {
    role: u32,
    size: u32,
    is_set: u8,
    kind: u32,
    text: Vec<u8>
});
impl Value for CombatCommanderPortraitEntry {
    #[cfg(any(test, feature = "test-support"))]
    const STRUCT_FIELDS: usize = 5;
    const MINIMUM_ENCODED_BYTES: usize = 1;

    fn heap_bytes(&self) -> usize {
        Value::heap_bytes(&self.text)
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        let mut size = 1 + usize::from(self.is_set > 1);
        if self.role != 0 {
            size += replay_rows::codec::varint_u32_len(self.role);
        }
        if self.size != 0 {
            size += replay_rows::codec::varint_u32_len(self.size);
        }
        if self.kind != 0 {
            size += replay_rows::codec::varint_u32_len(self.kind);
        }
        if !self.text.is_empty() {
            size = allocation::add(size, replay_rows::codec::compact_bytes_len(&self.text)?)?;
        }
        Ok(size)
    }

    fn try_clone(&self) -> io::Result<Self> {
        Ok(Self { text: Value::try_clone(&self.text)?, ..*self })
    }

    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        let set_bits = match self.is_set {
            0 => 0_u8,
            1 => 1_u8,
            _ => 2_u8,
        };
        let flags = set_bits
            | (u8::from(self.role != 0) << 2)
            | (u8::from(self.size != 0) << 3)
            | (u8::from(self.kind != 0) << 4)
            | (u8::from(!self.text.is_empty()) << 5);
        output.push(flags);
        if self.is_set > 1 {
            output.push(self.is_set);
        }
        if self.role != 0 {
            replay_rows::codec::put_varint_u32(output, self.role);
        }
        if self.size != 0 {
            replay_rows::codec::put_varint_u32(output, self.size);
        }
        if self.kind != 0 {
            replay_rows::codec::put_varint_u32(output, self.kind);
        }
        if !self.text.is_empty() {
            replay_rows::codec::put_compact_bytes(output, &self.text)?;
        }
        Ok(())
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        let flags = input.u8()?;
        if flags & !63 != 0 || flags & 3 == 3 {
            return Err(invalid("invalid commander portrait entry flags"));
        }
        let is_set = match flags & 3 {
            0 => 0,
            1 => 1,
            2 => {
                let value = input.u8()?;
                if value <= 1 {
                    return Err(invalid("noncanonical commander portrait is_set"));
                }
                value
            }
            _ => unreachable!(),
        };
        let role = if flags & 4 != 0 {
            let value = input.varint_u32()?;
            if value == 0 {
                return Err(invalid("noncanonical zero commander portrait role"));
            }
            value
        } else {
            0
        };
        let size = if flags & 8 != 0 {
            let value = input.varint_u32()?;
            if value == 0 {
                return Err(invalid("noncanonical zero commander portrait size"));
            }
            value
        } else {
            0
        };
        let kind = if flags & 16 != 0 {
            let value = input.varint_u32()?;
            if value == 0 {
                return Err(invalid("noncanonical zero commander portrait kind"));
            }
            value
        } else {
            0
        };
        let text = if flags & 32 != 0 {
            let bytes = input.compact_bytes()?;
            if bytes.is_empty() {
                return Err(invalid("noncanonical empty commander portrait text"));
            }
            bytes
        } else {
            Vec::new()
        };
        Ok(Self { role, size, is_set, kind, text })
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct CombatCommanderPresentation {
    pub character: u64,
    pub character_state: u8,
    pub character_country: u32,
    pub character_gender: u32,
    pub character_role_leader: u64,
    pub character_fallback_leader: u64,
    pub character_role_source: u8,
    pub fallback_text: [Vec<u8>; 3],
    pub portraits: Vec<CombatCommanderPortraitEntry>,
    pub role_traits: Vec<LandCombatCommanderTrait>,
}
replay_rows::structure!(CombatCommanderPresentation {
    character: u64,
    character_state: u8,
    character_country: u32,
    character_gender: u32,
    character_role_leader: u64,
    character_fallback_leader: u64,
    character_role_source: u8,
    fallback_text: [Vec<u8>; 3],
    portraits: Vec<CombatCommanderPortraitEntry>,
    role_traits: Vec<LandCombatCommanderTrait>,
});
impl CombatCommanderPresentation {
    fn flags(&self) -> u16 {
        u16::from(self.character != 0)
            | (u16::from(self.character_state != 0) << 1)
            | (u16::from(self.character_country != 0) << 2)
            | (u16::from(self.character_gender != 0) << 3)
            | (u16::from(self.character_role_leader != 0) << 4)
            | (u16::from(self.character_fallback_leader != 0) << 5)
            | (u16::from(self.character_role_source != 0) << 6)
            | (u16::from(!self.fallback_text[0].is_empty()) << 7)
            | (u16::from(!self.fallback_text[1].is_empty()) << 8)
            | (u16::from(!self.fallback_text[2].is_empty()) << 9)
            | (u16::from(!self.portraits.is_empty()) << 10)
            | (u16::from(!self.role_traits.is_empty()) << 11)
    }
}
impl Value for CombatCommanderPresentation {
    #[cfg(any(test, feature = "test-support"))]
    const STRUCT_FIELDS: usize = 10;
    const MINIMUM_ENCODED_BYTES: usize = 1;

    fn heap_bytes(&self) -> usize {
        Value::heap_bytes(&self.fallback_text)
            + Value::heap_bytes(&self.portraits)
            + Value::heap_bytes(&self.role_traits)
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        let mut size = replay_rows::codec::varint_u32_len(u32::from(self.flags()));
        if self.character != 0 { size += replay_rows::codec::handle_u64_len(self.character); }
        if self.character_state != 0 { size += 1; }
        if self.character_country != 0 { size += replay_rows::codec::varint_u32_len(self.character_country); }
        if self.character_gender != 0 { size += replay_rows::codec::varint_u32_len(self.character_gender); }
        if self.character_role_leader != 0 { size += replay_rows::codec::handle_u64_len(self.character_role_leader); }
        if self.character_fallback_leader != 0 { size += replay_rows::codec::handle_u64_len(self.character_fallback_leader); }
        if self.character_role_source != 0 { size += 1; }
        for text in &self.fallback_text {
            if !text.is_empty() {
                size = allocation::add(size, replay_rows::codec::compact_bytes_len(text)?)?;
            }
        }
        if !self.portraits.is_empty() {
            let count = u32::try_from(self.portraits.len())
                .map_err(|_| invalid("nested collection count exceeds u32"))?;
            size = allocation::add(size, replay_rows::codec::varint_u32_len(count))?;
            size = allocation::add(size, Value::encoded_many_bytes(&self.portraits)?)?;
        }
        if !self.role_traits.is_empty() {
            let count = u32::try_from(self.role_traits.len())
                .map_err(|_| invalid("nested collection count exceeds u32"))?;
            size = allocation::add(size, replay_rows::codec::varint_u32_len(count))?;
            size = allocation::add(size, Value::encoded_many_bytes(&self.role_traits)?)?;
        }
        Ok(size)
    }

    fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            character: self.character,
            character_state: self.character_state,
            character_country: self.character_country,
            character_gender: self.character_gender,
            character_role_leader: self.character_role_leader,
            character_fallback_leader: self.character_fallback_leader,
            character_role_source: self.character_role_source,
            fallback_text: Value::try_clone(&self.fallback_text)?,
            portraits: Value::try_clone(&self.portraits)?,
            role_traits: Value::try_clone(&self.role_traits)?,
        })
    }

    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        replay_rows::codec::put_varint_u32(output, u32::from(self.flags()));
        if self.character != 0 { replay_rows::codec::put_handle_u64(output, self.character); }
        if self.character_state != 0 { output.push(self.character_state); }
        if self.character_country != 0 { replay_rows::codec::put_varint_u32(output, self.character_country); }
        if self.character_gender != 0 { replay_rows::codec::put_varint_u32(output, self.character_gender); }
        if self.character_role_leader != 0 { replay_rows::codec::put_handle_u64(output, self.character_role_leader); }
        if self.character_fallback_leader != 0 { replay_rows::codec::put_handle_u64(output, self.character_fallback_leader); }
        if self.character_role_source != 0 { output.push(self.character_role_source); }
        for text in &self.fallback_text {
            if !text.is_empty() {
                replay_rows::codec::put_compact_bytes(output, text)?;
            }
        }
        if !self.portraits.is_empty() {
            replay_rows::codec::put_varint_usize(output, self.portraits.len())?;
            Value::encode_many(&self.portraits, output)?;
        }
        if !self.role_traits.is_empty() {
            replay_rows::codec::put_varint_usize(output, self.role_traits.len())?;
            Value::encode_many(&self.role_traits, output)?;
        }
        Ok(())
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        let flags = input.varint_u32()?;
        if flags >> 12 != 0 {
            return Err(invalid("invalid commander presentation flags"));
        }
        let nz_handle = |input: &mut Decoder<'_>, bit: u32| -> io::Result<u64> {
            if flags & (1 << bit) == 0 {
                return Ok(0);
            }
            let value = input.handle_u64()?;
            if value == 0 {
                return Err(invalid("noncanonical zero commander presentation handle"));
            }
            Ok(value)
        };
        let nz_u8 = |input: &mut Decoder<'_>, bit: u32| -> io::Result<u8> {
            if flags & (1 << bit) == 0 {
                return Ok(0);
            }
            let value = input.u8()?;
            if value == 0 {
                return Err(invalid("noncanonical zero commander presentation byte"));
            }
            Ok(value)
        };
        let nz_u32 = |input: &mut Decoder<'_>, bit: u32| -> io::Result<u32> {
            if flags & (1 << bit) == 0 {
                return Ok(0);
            }
            let value = input.varint_u32()?;
            if value == 0 {
                return Err(invalid("noncanonical zero commander presentation field"));
            }
            Ok(value)
        };
        let nz_bytes = |input: &mut Decoder<'_>, bit: u32| -> io::Result<Vec<u8>> {
            if flags & (1 << bit) == 0 {
                return Ok(Vec::new());
            }
            let bytes = input.compact_bytes()?;
            if bytes.is_empty() {
                return Err(invalid("noncanonical empty commander fallback text"));
            }
            Ok(bytes)
        };
        let character = nz_handle(input, 0)?;
        let character_state = nz_u8(input, 1)?;
        let character_country = nz_u32(input, 2)?;
        let character_gender = nz_u32(input, 3)?;
        let character_role_leader = nz_handle(input, 4)?;
        let character_fallback_leader = nz_handle(input, 5)?;
        let character_role_source = nz_u8(input, 6)?;
        let fallback_text = [
            nz_bytes(input, 7)?,
            nz_bytes(input, 8)?,
            nz_bytes(input, 9)?,
        ];
        let portraits = if flags & (1 << 10) != 0 {
            let count = input.varint_count(CombatCommanderPortraitEntry::MINIMUM_ENCODED_BYTES)?;
            if count == 0 {
                return Err(invalid("noncanonical empty commander portraits"));
            }
            CombatCommanderPortraitEntry::decode_many(count, input)?
        } else {
            Vec::new()
        };
        let role_traits = if flags & (1 << 11) != 0 {
            let count = input.varint_count(LandCombatCommanderTrait::MINIMUM_ENCODED_BYTES)?;
            if count == 0 {
                return Err(invalid("noncanonical empty commander role traits"));
            }
            LandCombatCommanderTrait::decode_many(count, input)?
        } else {
            Vec::new()
        };
        Ok(Self {
            character,
            character_state,
            character_country,
            character_gender,
            character_role_leader,
            character_fallback_leader,
            character_role_source,
            fallback_text,
            portraits,
            role_traits,
        })
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct NavalCommanderInputs {
    pub commander: u64,
    pub country: u32,
    pub category: i32,
    pub experience: i64,
    pub skills: [i32; 5],
    pub skill_definitions: [CombatCommanderSkillDefinition; 5],
    pub next_skill: CombatCommanderSkillDefinition,
    pub name: Vec<u8>,
    pub description: Vec<u8>,
    pub presentation: CombatCommanderPresentation,
    pub traits: Vec<LandCombatCommanderTrait>,
    pub learning_traits: Vec<LandCombatCommanderLearningTrait>,
    pub learning_threshold: i64,
    pub modifiers: Vec<LandCombatCommanderPortraitModifier>,
    pub modifier_feature_flags: u32,
    pub modifier_callback_kind: u8,
    pub tooltips: Vec<LandCombatCommanderPortraitTooltip>,
    pub timed_traits: Recorded<Vec<LandCombatCommanderTimedTrait>>,
}
value_struct!(NavalCommanderInputs { commander: u64, country: u32, category: i32, experience: i64, skills: [i32; 5], skill_definitions: [CombatCommanderSkillDefinition;5], next_skill: CombatCommanderSkillDefinition, name: Vec<u8>, description: Vec<u8>, presentation: CombatCommanderPresentation, traits: Vec<LandCombatCommanderTrait>, learning_traits: Vec<LandCombatCommanderLearningTrait>, learning_threshold: i64, modifiers: Vec<LandCombatCommanderPortraitModifier>, modifier_feature_flags: u32, modifier_callback_kind: u8, tooltips: Vec<LandCombatCommanderPortraitTooltip> } appended NavalCommanderInputs { timed_traits: Recorded<Vec<LandCombatCommanderTimedTrait>> });

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct LandCombatSideDetails {
    pub committed: Vec<u64>,
    pub reserves: Vec<u64>,
    pub tactic_id: i32,
    pub tactic_kind: u8,
    pub tactic_counter_id: u32,
    pub tactic_token: Vec<u8>,
    pub air_counts: Vec<i32>,
    pub anti_air_attack: RetiredKept<i64>,
    pub air_kills: u32,
    pub damage: [i64; 2],
    pub ground_damage: RetiredNested<[i64; 2]>,
    pub prevented_damage: RetiredKept<[i64; 2]>,
    pub organisation_loss_sum: i64,
    pub organisation_loss_count: u32,
    pub commander: u64,
    pub commander_skill: i32,
    pub commander_category: i32,
    pub commander_country: u32,
    pub commander_experience: RetiredNested<i64>,
    pub commander_name_token: Vec<u8>,
    pub commander_description_token: RetiredNested<Vec<u8>>,
    pub commander_formation: u64,
    pub presentation: CombatCommanderPresentation,
    pub traits: Vec<LandCombatCommanderTrait>,
    pub timed_traits: RetiredNested<Vec<LandCombatCommanderTimedTrait>>,
    pub learning_traits: RetiredNested<Vec<LandCombatCommanderLearningTrait>>,
}
impl LandCombatSideDetails {
    pub fn loss_sum(samples: &[i64; 24]) -> i64 {
        samples
            .iter()
            .fold(0_i64, |sum, value| sum.wrapping_add(*value))
    }

    fn flags(&self) -> u32 {
        let mut flags = 0_u32;
        if !self.committed.is_empty() { flags |= 1 << 0; }
        if !self.reserves.is_empty() { flags |= 1 << 1; }
        if self.tactic_id != 0 { flags |= 1 << 2; }
        if self.tactic_kind != 0 { flags |= 1 << 3; }
        if self.tactic_counter_id != 0 { flags |= 1 << 4; }
        if !self.tactic_token.is_empty() { flags |= 1 << 5; }
        if !self.air_counts.is_empty() { flags |= 1 << 6; }
        if self.air_kills != 0 { flags |= 1 << 7; }
        if self.damage[0] != 0 { flags |= 1 << 8; }
        if self.damage[1] != 0 { flags |= 1 << 9; }
        if self.organisation_loss_sum != 0 { flags |= 1 << 10; }
        if self.organisation_loss_count != 0 { flags |= 1 << 11; }
        if self.commander != 0 { flags |= 1 << 12; }
        if self.commander_skill != 0 { flags |= 1 << 13; }
        if self.commander_category != 0 { flags |= 1 << 14; }
        if self.commander_country != 0 { flags |= 1 << 15; }
        if !self.commander_name_token.is_empty() { flags |= 1 << 16; }
        if self.commander_formation != 0 { flags |= 1 << 17; }
        if self.presentation != CombatCommanderPresentation::default() { flags |= 1 << 18; }
        if !self.traits.is_empty() { flags |= 1 << 19; }
        flags
    }
}

impl Value for LandCombatSideDetails {
    #[cfg(feature = "test-support")]
    const STRUCT_FIELDS: usize = 26;
    const MINIMUM_ENCODED_BYTES: usize = 1;

    fn heap_bytes(&self) -> usize {
        Value::heap_bytes(&self.committed)
            + Value::heap_bytes(&self.reserves)
            + Value::heap_bytes(&self.tactic_token)
            + Value::heap_bytes(&self.air_counts)
            + Value::heap_bytes(&self.anti_air_attack)
            + Value::heap_bytes(&self.prevented_damage)
            + Value::heap_bytes(&self.commander_name_token)
            + Value::heap_bytes(&self.presentation)
            + Value::heap_bytes(&self.traits)
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        let flags = self.flags();
        let mut size = replay_rows::codec::varint_u32_len(flags);
        if !self.committed.is_empty() {
            size = allocation::add(size, replay_rows::codec::handle_list_len(&self.committed)?)?;
        }
        if !self.reserves.is_empty() {
            size = allocation::add(size, replay_rows::codec::handle_list_len(&self.reserves)?)?;
        }
        if self.tactic_id != 0 { size += replay_rows::codec::zigzag_i32_len(self.tactic_id); }
        if self.tactic_kind != 0 { size += 1; }
        if self.tactic_counter_id != 0 { size += replay_rows::codec::varint_u32_len(self.tactic_counter_id); }
        if !self.tactic_token.is_empty() {
            size = allocation::add(size, replay_rows::codec::compact_bytes_len(&self.tactic_token)?)?;
        }
        if !self.air_counts.is_empty() {
            let count = u32::try_from(self.air_counts.len())
                .map_err(|_| invalid("nested collection count exceeds u32"))?;
            size = allocation::add(size, replay_rows::codec::varint_u32_len(count))?;
            for &value in &self.air_counts {
                size = allocation::add(size, replay_rows::codec::zigzag_i32_len(value))?;
            }
        }
        if self.air_kills != 0 { size += replay_rows::codec::varint_u32_len(self.air_kills); }
        if self.damage[0] != 0 { size += replay_rows::codec::zigzag_i64_len(self.damage[0]); }
        if self.damage[1] != 0 { size += replay_rows::codec::zigzag_i64_len(self.damage[1]); }
        if self.organisation_loss_sum != 0 { size += replay_rows::codec::zigzag_i64_len(self.organisation_loss_sum); }
        if self.organisation_loss_count != 0 { size += replay_rows::codec::varint_u32_len(self.organisation_loss_count); }
        if self.commander != 0 { size += replay_rows::codec::handle_u64_len(self.commander); }
        if self.commander_skill != 0 { size += replay_rows::codec::zigzag_i32_len(self.commander_skill); }
        if self.commander_category != 0 { size += replay_rows::codec::zigzag_i32_len(self.commander_category); }
        if self.commander_country != 0 { size += replay_rows::codec::varint_u32_len(self.commander_country); }
        if !self.commander_name_token.is_empty() {
            size = allocation::add(size, replay_rows::codec::compact_bytes_len(&self.commander_name_token)?)?;
        }
        if self.commander_formation != 0 { size += replay_rows::codec::handle_u64_len(self.commander_formation); }
        if flags & (1 << 18) != 0 {
            size = allocation::add(size, Value::encoded_bytes(&self.presentation)?)?;
        }
        if !self.traits.is_empty() {
            let count = u32::try_from(self.traits.len())
                .map_err(|_| invalid("nested collection count exceeds u32"))?;
            size = allocation::add(size, replay_rows::codec::varint_u32_len(count))?;
            size = allocation::add(size, Value::encoded_many_bytes(&self.traits)?)?;
        }
        Ok(size)
    }

    fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            committed: Value::try_clone(&self.committed)?,
            reserves: Value::try_clone(&self.reserves)?,
            tactic_id: self.tactic_id,
            tactic_kind: self.tactic_kind,
            tactic_counter_id: self.tactic_counter_id,
            tactic_token: Value::try_clone(&self.tactic_token)?,
            air_counts: Value::try_clone(&self.air_counts)?,
            anti_air_attack: Value::try_clone(&self.anti_air_attack)?,
            air_kills: self.air_kills,
            damage: self.damage,
            ground_damage: self.ground_damage,
            prevented_damage: Value::try_clone(&self.prevented_damage)?,
            organisation_loss_sum: self.organisation_loss_sum,
            organisation_loss_count: self.organisation_loss_count,
            commander: self.commander,
            commander_skill: self.commander_skill,
            commander_category: self.commander_category,
            commander_country: self.commander_country,
            commander_experience: self.commander_experience,
            commander_name_token: Value::try_clone(&self.commander_name_token)?,
            commander_description_token: self.commander_description_token,
            commander_formation: self.commander_formation,
            presentation: Value::try_clone(&self.presentation)?,
            traits: Value::try_clone(&self.traits)?,
            timed_traits: self.timed_traits,
            learning_traits: self.learning_traits,
        })
    }

    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        let flags = self.flags();
        replay_rows::codec::put_varint_u32(output, flags);
        if !self.committed.is_empty() {
            replay_rows::codec::put_handle_list(output, &self.committed)?;
        }
        if !self.reserves.is_empty() {
            replay_rows::codec::put_handle_list(output, &self.reserves)?;
        }
        if self.tactic_id != 0 { replay_rows::codec::put_zigzag_i32(output, self.tactic_id); }
        if self.tactic_kind != 0 { output.push(self.tactic_kind); }
        if self.tactic_counter_id != 0 { replay_rows::codec::put_varint_u32(output, self.tactic_counter_id); }
        if !self.tactic_token.is_empty() {
            replay_rows::codec::put_compact_bytes(output, &self.tactic_token)?;
        }
        if !self.air_counts.is_empty() {
            replay_rows::codec::put_varint_usize(output, self.air_counts.len())?;
            for &value in &self.air_counts {
                replay_rows::codec::put_zigzag_i32(output, value);
            }
        }
        if self.air_kills != 0 { replay_rows::codec::put_varint_u32(output, self.air_kills); }
        if self.damage[0] != 0 { replay_rows::codec::put_zigzag_i64(output, self.damage[0]); }
        if self.damage[1] != 0 { replay_rows::codec::put_zigzag_i64(output, self.damage[1]); }
        if self.organisation_loss_sum != 0 { replay_rows::codec::put_zigzag_i64(output, self.organisation_loss_sum); }
        if self.organisation_loss_count != 0 { replay_rows::codec::put_varint_u32(output, self.organisation_loss_count); }
        if self.commander != 0 { replay_rows::codec::put_handle_u64(output, self.commander); }
        if self.commander_skill != 0 { replay_rows::codec::put_zigzag_i32(output, self.commander_skill); }
        if self.commander_category != 0 { replay_rows::codec::put_zigzag_i32(output, self.commander_category); }
        if self.commander_country != 0 { replay_rows::codec::put_varint_u32(output, self.commander_country); }
        if !self.commander_name_token.is_empty() {
            replay_rows::codec::put_compact_bytes(output, &self.commander_name_token)?;
        }
        if self.commander_formation != 0 { replay_rows::codec::put_handle_u64(output, self.commander_formation); }
        if flags & (1 << 18) != 0 {
            self.presentation.encode_reserved(output)?;
        }
        if !self.traits.is_empty() {
            replay_rows::codec::put_varint_usize(output, self.traits.len())?;
            Value::encode_many(&self.traits, output)?;
        }
        Ok(())
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        let flags = input.varint_u32()?;
        if flags >> 20 != 0 {
            return Err(invalid("invalid land combat side flags"));
        }
        let nz_handles = |input: &mut Decoder<'_>, bit: u32| -> io::Result<Vec<u64>> {
            if flags & (1 << bit) == 0 {
                return Ok(Vec::new());
            }
            let list = input.handle_list()?;
            if list.is_empty() {
                return Err(invalid("noncanonical empty land combat side handle list"));
            }
            Ok(list)
        };
        let nz_i32 = |input: &mut Decoder<'_>, bit: u32| -> io::Result<i32> {
            if flags & (1 << bit) == 0 {
                return Ok(0);
            }
            let value = input.zigzag_i32()?;
            if value == 0 {
                return Err(invalid("noncanonical zero land combat side i32"));
            }
            Ok(value)
        };
        let nz_u8 = |input: &mut Decoder<'_>, bit: u32| -> io::Result<u8> {
            if flags & (1 << bit) == 0 {
                return Ok(0);
            }
            let value = input.u8()?;
            if value == 0 {
                return Err(invalid("noncanonical zero land combat side u8"));
            }
            Ok(value)
        };
        let nz_u32 = |input: &mut Decoder<'_>, bit: u32| -> io::Result<u32> {
            if flags & (1 << bit) == 0 {
                return Ok(0);
            }
            let value = input.varint_u32()?;
            if value == 0 {
                return Err(invalid("noncanonical zero land combat side u32"));
            }
            Ok(value)
        };
        let nz_i64 = |input: &mut Decoder<'_>, bit: u32| -> io::Result<i64> {
            if flags & (1 << bit) == 0 {
                return Ok(0);
            }
            let value = input.zigzag_i64()?;
            if value == 0 {
                return Err(invalid("noncanonical zero land combat side i64"));
            }
            Ok(value)
        };
        let nz_handle = |input: &mut Decoder<'_>, bit: u32| -> io::Result<u64> {
            if flags & (1 << bit) == 0 {
                return Ok(0);
            }
            let value = input.handle_u64()?;
            if value == 0 {
                return Err(invalid("noncanonical zero land combat side handle"));
            }
            Ok(value)
        };
        let nz_bytes = |input: &mut Decoder<'_>, bit: u32| -> io::Result<Vec<u8>> {
            if flags & (1 << bit) == 0 {
                return Ok(Vec::new());
            }
            let bytes = input.compact_bytes()?;
            if bytes.is_empty() {
                return Err(invalid("noncanonical empty land combat side bytes"));
            }
            Ok(bytes)
        };

        let committed = nz_handles(input, 0)?;
        let reserves = nz_handles(input, 1)?;
        let tactic_id = nz_i32(input, 2)?;
        let tactic_kind = nz_u8(input, 3)?;
        let tactic_counter_id = nz_u32(input, 4)?;
        let tactic_token = nz_bytes(input, 5)?;
        let air_counts = if flags & (1 << 6) != 0 {
            let count = input.varint_count(1)?;
            if count == 0 {
                return Err(invalid("noncanonical empty land combat side air counts"));
            }
            let mut list = allocation::vec(count)?;
            for _ in 0..count {
                list.push(input.zigzag_i32()?);
            }
            list
        } else {
            Vec::new()
        };
        let air_kills = nz_u32(input, 7)?;
        let damage = [nz_i64(input, 8)?, nz_i64(input, 9)?];
        let organisation_loss_sum = nz_i64(input, 10)?;
        let organisation_loss_count = nz_u32(input, 11)?;
        let commander = nz_handle(input, 12)?;
        let commander_skill = nz_i32(input, 13)?;
        let commander_category = nz_i32(input, 14)?;
        let commander_country = nz_u32(input, 15)?;
        let commander_name_token = nz_bytes(input, 16)?;
        let commander_formation = nz_handle(input, 17)?;
        let presentation = if flags & (1 << 18) != 0 {
            let value = CombatCommanderPresentation::decode(input)?;
            if value == CombatCommanderPresentation::default() {
                return Err(invalid("noncanonical default land combat side presentation"));
            }
            value
        } else {
            CombatCommanderPresentation::default()
        };
        let traits = if flags & (1 << 19) != 0 {
            let count = input.varint_count(LandCombatCommanderTrait::MINIMUM_ENCODED_BYTES)?;
            if count == 0 {
                return Err(invalid("noncanonical empty land combat side traits"));
            }
            LandCombatCommanderTrait::decode_many(count, input)?
        } else {
            Vec::new()
        };
        Ok(Self {
            committed,
            reserves,
            tactic_id,
            tactic_kind,
            tactic_counter_id,
            tactic_token,
            air_counts,
            anti_air_attack: RetiredKept::default(),
            air_kills,
            damage,
            ground_damage: RetiredNested::default(),
            prevented_damage: RetiredKept::default(),
            organisation_loss_sum,
            organisation_loss_count,
            commander,
            commander_skill,
            commander_category,
            commander_country,
            commander_experience: RetiredNested::default(),
            commander_name_token,
            commander_description_token: RetiredNested::default(),
            commander_formation,
            presentation,
            traits,
            timed_traits: RetiredNested::default(),
            learning_traits: RetiredNested::default(),
        })
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct LandCombatCommanderTimedTrait {
    pub token_id: i32,
    pub definition_ordinal: i32,
    pub remaining_days: i32,
}
replay_rows::structure!(LandCombatCommanderTimedTrait {
    token_id: i32,
    definition_ordinal: i32,
    remaining_days: i32
});
impl Value for LandCombatCommanderTimedTrait {
    #[cfg(any(test, feature = "test-support"))]
    const STRUCT_FIELDS: usize = 3;
    const MINIMUM_ENCODED_BYTES: usize = 3;

    fn heap_bytes(&self) -> usize {
        0
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        Ok(replay_rows::codec::zigzag_i32_len(self.token_id)
            + replay_rows::codec::zigzag_i32_len(self.definition_ordinal)
            + replay_rows::codec::zigzag_i32_len(self.remaining_days))
    }

    fn try_clone(&self) -> io::Result<Self> {
        Ok(self.clone())
    }

    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        replay_rows::codec::put_zigzag_i32(output, self.token_id);
        replay_rows::codec::put_zigzag_i32(output, self.definition_ordinal);
        replay_rows::codec::put_zigzag_i32(output, self.remaining_days);
        Ok(())
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        Ok(Self {
            token_id: input.zigzag_i32()?,
            definition_ordinal: input.zigzag_i32()?,
            remaining_days: input.zigzag_i32()?,
        })
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct LandCombatLearningProgress {
    pub token_id: i32,
    pub definition_ordinal: i32,
    pub progress: i64,
    pub token: Vec<u8>,
}
value_struct!(LandCombatLearningProgress {
    token_id: i32,
    definition_ordinal: i32,
    progress @ LandCombatSideInputs::PROGRESS_STEP: i64,
    token: Vec<u8>
});

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct LandCombatSideInputs {
    pub anti_air_attack: i64,
    pub prevented_damage: [i64; 2],
    pub skill_progress: i64,
    pub skill_modifiers: Option<[i64; 2]>,
    pub description_token: Vec<u8>,
    pub timed_traits: Vec<LandCombatCommanderTimedTrait>,
    pub learning_traits: Option<Vec<LandCombatLearningProgress>>,
}
impl LandCombatSideInputs {
    pub const PREVENTED_STEP: replay_rows::display::Step =
        replay_rows::display::Step::fixed5(100_000, replay_rows::display::Rounding::TowardZero);
    pub const PROGRESS_STEP: replay_rows::display::Step =
        replay_rows::display::Step::fixed5(1_000, replay_rows::display::Rounding::TowardZero);
    pub const NO_PROGRESS: i64 = i64::MIN;
    pub const UNREAD_PROGRESS: i64 = i64::MAX;
}
impl Default for LandCombatSideInputs {
    fn default() -> Self {
        Self {
            anti_air_attack: 0,
            prevented_damage: [0; 2],
            skill_progress: Self::NO_PROGRESS,
            skill_modifiers: Some([0; 2]),
            description_token: Vec::new(),
            timed_traits: Vec::new(),
            learning_traits: Some(Vec::new()),
        }
    }
}
value_struct!(LandCombatSideInputs {
    anti_air_attack: i64,
    prevented_damage @ LandCombatSideInputs::PREVENTED_STEP: [i64; 2],
    skill_progress @ LandCombatSideInputs::PROGRESS_STEP: i64,
    skill_modifiers: Option<[i64; 2]>,
    description_token: Vec<u8>,
    timed_traits: Vec<LandCombatCommanderTimedTrait>,
    learning_traits: Option<Vec<LandCombatLearningProgress>>
});

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct LandCombatTacticCountryWeight {
    pub country: u32,
    pub tactic_id: i32,
    pub modifier_key: u32,
    pub metadata_flags: u32,
    pub metadata_gate: i32,
    pub country_factor_raw: i64,
    pub accumulator_raw: i64,
    pub accumulator_entry_present: u8,
}
value_struct!(LandCombatTacticCountryWeight {
    country: u32,
    tactic_id: i32,
    modifier_key: u32,
    metadata_flags: u32,
    metadata_gate: i32,
    country_factor_raw: i64,
    accumulator_raw: i64,
    accumulator_entry_present: u8
});

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct LandCombatTacticInputs {
    pub preferred_tactic_ids: [[i32; 3]; 2],
    pub country_weights: [LandCombatTacticCountryWeight; 2],
    pub country_weight_present: [u8; 2],
}
value_struct!(LandCombatTacticInputs {
    preferred_tactic_ids: [[i32; 3]; 2],
    country_weights: [LandCombatTacticCountryWeight; 2],
    country_weight_present: [u8; 2]
});

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct LandDivisionModifier {
    pub raw: i64,
    pub present: u8,
}
value_struct!(LandDivisionModifier {
    raw: i64,
    present: u8
});

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct LandDivisionWidthTerm {
    pub subunit: u32,
    pub count: i32,
    pub width: i64,
}
value_struct!(LandDivisionWidthTerm {
    subunit: u32,
    count: i32,
    width: i64
});

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct LandCombatExileInputs {
    pub origin_type: i32,
    pub country: i32,
    pub country_fallback: i32,
    pub location_cores: Vec<u32>,
    pub occupiers: Vec<u32>,
}
value_struct!(LandCombatExileInputs { origin_type: i32, country: i32, country_fallback: i32, location_cores: Vec<u32>, occupiers: Vec<u32> });

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct LandDivisionContext {
    pub template: u64,
    pub leader_modifier_kind: u8,
    pub country_modifiers: [LandDivisionModifier; 3],
    pub leader_modifiers: [LandDivisionModifier; 3],
    pub modifier_metadata: [[u32; 2]; 3],
    pub feature_flags: u32,
    pub eligibility_callback: u8,
}
value_struct!(LandDivisionContext {
    template: u64,
    leader_modifier_kind: u8,
    country_modifiers: [LandDivisionModifier; 3],
    leader_modifiers: [LandDivisionModifier; 3],
    modifier_metadata: [[u32; 2]; 3],
    feature_flags: u32,
    eligibility_callback: u8
});

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct NavalCombatSummaryModifier {
    pub raw: i64,
    pub present: u8,
}
value_struct!(NavalCombatSummaryModifier {
    raw: i64,
    present: u8
});

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct NavalCombatSummaryInputs {
    pub recent_join_penalty: i64,
    pub escort_bonus: i64,
    pub countries: Vec<u32>,
    pub secondary_countries: Vec<u32>,
    pub modifiers: [[NavalCombatSummaryModifier; 5]; 5],
    pub modifier_metadata: [[u32; 2]; 5],
    pub feature_flags: u32,
    pub eligibility_callback: u8,
}
value_struct!(NavalCombatSummaryInputs { recent_join_penalty: i64, escort_bonus: i64, countries: Vec<u32>, secondary_countries: Vec<u32>, modifiers: [[NavalCombatSummaryModifier; 5]; 5], modifier_metadata: [[u32; 2]; 5], feature_flags: u32, eligibility_callback: u8 });

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct NavalCombatAirEfficiencyModifier {
    pub raw: i64,
    pub present: u8,
}
value_struct!(NavalCombatAirEfficiencyModifier {
    raw: i64,
    present: u8
});

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct NavalCombatAirEfficiency {
    pub source: u8,
    pub pool_type_flags: u64,
    pub mission: i32,
    pub container_present: u8,
    pub base_crowding: i64,
    pub night: i64,
    pub modifiers: [NavalCombatAirEfficiencyModifier; 3],
    pub modifier_metadata: [[u32; 2]; 4],
    pub feature_flags: u32,
    pub eligibility_callback: u8,
}
value_struct!(NavalCombatAirEfficiency {
    source: u8,
    pool_type_flags: u64,
    mission: i32,
    container_present: u8,
    base_crowding: i64,
    night: i64,
    modifiers: [NavalCombatAirEfficiencyModifier; 3],
    modifier_metadata: [[u32; 2]; 4],
    feature_flags: u32,
    eligibility_callback: u8
});

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct NavalCombatAirWingKill {
    pub wing: u64,
    pub index: u32,
    pub category: u64,
    pub count: i32,
}
value_struct!(NavalCombatAirWingKill {
    wing: u64,
    index: u32,
    category: u64,
    count: i32
});

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct NavalCombatPlane {
    pub wing_types: Vec<u32>,
    pub source: u8,
    pub group_index: u32,
    pub index: u32,
    pub carrier_slot: i32,
    pub carrier_member_present: u8,
    pub carrier_state: u32,
    pub air_base: u64,
    pub wings: [Vec<u64>; 2],
    pub initial_planes: i32,
    pub current_planes: i32,
    pub casualties: i32,
    pub time_duration: i32,
    pub country: u32,
    pub date: i32,
    pub flags: [u8; 2],
    pub variant: u64,
    pub naval_hits: Vec<NavalCombatHit>,
    pub air_hits: [Vec<NavalCombatAirHit>; 2],
    pub kills: Vec<NavalCombatAirWingKill>,
    pub efficiency: NavalCombatAirEfficiency,
}
value_struct!(NavalCombatPlane { wing_types: Vec<u32>, source: u8, group_index: u32, index: u32, carrier_slot: i32, carrier_member_present: u8, carrier_state: u32, air_base: u64, wings: [Vec<u64>;2], initial_planes: i32, current_planes: i32, casualties: i32, time_duration: i32, country: u32, date: i32, flags: [u8; 2], variant: u64, naval_hits: Vec<NavalCombatHit>, air_hits: [Vec<NavalCombatAirHit>;2], kills: Vec<NavalCombatAirWingKill>, efficiency: NavalCombatAirEfficiency });

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct NavalCombatSideDetails {
    pub damage_history: [[i64; 6]; 6],
    pub original_health: i64,
    pub total_damage: i64,
    pub damage_by_type: Vec<NavalDamageSource>,
    pub commander: u64,
    pub engaged: u8,
    pub retreating: u8,
    pub capital_screening: i64,
    pub carrier_screening: i64,
    pub positioning: i64,
    pub anti_air: i64,
    pub planes: Vec<NavalCombatPlane>,
    pub summary: NavalCombatSummaryInputs,
    pub commander_inputs: Option<NavalCommanderInputs>,
    pub units: Vec<u64>,
}
value_struct!(NavalCombatSideDetails { damage_history: [[i64; 6]; 6], original_health: i64, total_damage: i64, damage_by_type: Vec<NavalDamageSource>, commander: u64, engaged: u8, retreating: u8, capital_screening: i64, carrier_screening: i64, positioning: i64, anti_air: i64, planes: Vec<NavalCombatPlane>, summary: NavalCombatSummaryInputs, commander_inputs: Option<NavalCommanderInputs>, units: Vec<u64> });

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct NavalDamageSource {
    pub token: u32,
    pub damage: i64,
}
value_struct!(NavalDamageSource {
    token: u32,
    damage: i64
});

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct NavalCombatDamage {
    pub source: u64,
    pub country: u32,
    pub damage: i64,
}
value_struct!(NavalCombatDamage {
    source: u64,
    country: u32,
    damage: i64
});

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct NavalCombatAirHit {
    pub variant: u64,
    pub count: i32,
    pub country: u32,
}
replay_rows::structure!(NavalCombatAirHit {
    variant: u64,
    count: i32,
    country: u32
});
impl Value for NavalCombatAirHit {
    #[cfg(any(test, feature = "test-support"))]
    const STRUCT_FIELDS: usize = 3;
    const MINIMUM_ENCODED_BYTES: usize = 4;

    fn heap_bytes(&self) -> usize {
        0
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        Ok(replay_rows::codec::handle_u64_len(self.variant)
            + replay_rows::codec::zigzag_i32_len(self.count)
            + replay_rows::codec::varint_u32_len(self.country))
    }

    fn try_clone(&self) -> io::Result<Self> {
        Ok(self.clone())
    }

    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        replay_rows::codec::put_handle_u64(output, self.variant);
        replay_rows::codec::put_zigzag_i32(output, self.count);
        replay_rows::codec::put_varint_u32(output, self.country);
        Ok(())
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        Ok(Self {
            variant: input.handle_u64()?,
            count: input.zigzag_i32()?,
            country: input.varint_u32()?,
        })
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct NavalCombatHit {
    pub target_slot: u32,
    pub target_name: Vec<u8>,
    pub convoy: u8,
    pub damage: i64,
    pub denominator: i64,
    pub last_hit: u8,
}
replay_rows::structure!(NavalCombatHit {
    target_slot: u32,
    target_name: Vec<u8>,
    convoy: u8,
    damage: i64,
    denominator: i64,
    last_hit: u8
});
impl Value for NavalCombatHit {
    #[cfg(any(test, feature = "test-support"))]
    const STRUCT_FIELDS: usize = 6;
    const MINIMUM_ENCODED_BYTES: usize = 1;

    fn heap_bytes(&self) -> usize {
        Value::heap_bytes(&self.target_name)
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        let mut size = 1;
        if self.target_slot != 0 { size += replay_rows::codec::varint_u32_len(self.target_slot); }
        if !self.target_name.is_empty() {
            size = allocation::add(size, replay_rows::codec::compact_bytes_len(&self.target_name)?)?;
        }
        if self.convoy > 1 { size += 1; }
        if self.damage != 0 { size += replay_rows::codec::zigzag_i64_len(self.damage); }
        if self.denominator != 0 { size += replay_rows::codec::zigzag_i64_len(self.denominator); }
        if self.last_hit > 1 { size += 1; }
        Ok(size)
    }

    fn try_clone(&self) -> io::Result<Self> {
        Ok(Self { target_name: Value::try_clone(&self.target_name)?, ..*self })
    }

    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        let convoy_bits = match self.convoy { 0 => 0_u8, 1 => 1_u8, _ => 2_u8 };
        let last_bits = match self.last_hit { 0 => 0_u8, 1 => 1_u8, _ => 2_u8 };
        let flags = convoy_bits
            | (last_bits << 2)
            | (u8::from(self.target_slot != 0) << 4)
            | (u8::from(!self.target_name.is_empty()) << 5)
            | (u8::from(self.damage != 0) << 6)
            | (u8::from(self.denominator != 0) << 7);
        output.push(flags);
        if self.target_slot != 0 { replay_rows::codec::put_varint_u32(output, self.target_slot); }
        if !self.target_name.is_empty() {
            replay_rows::codec::put_compact_bytes(output, &self.target_name)?;
        }
        if self.convoy > 1 { output.push(self.convoy); }
        if self.damage != 0 { replay_rows::codec::put_zigzag_i64(output, self.damage); }
        if self.denominator != 0 { replay_rows::codec::put_zigzag_i64(output, self.denominator); }
        if self.last_hit > 1 { output.push(self.last_hit); }
        Ok(())
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        let flags = input.u8()?;
        if (flags & 3 == 3) || ((flags >> 2) & 3 == 3) {
            return Err(invalid("invalid naval combat hit flags"));
        }
        let target_slot = if flags & 16 != 0 {
            let value = input.varint_u32()?;
            if value == 0 { return Err(invalid("noncanonical zero naval hit target slot")); }
            value
        } else {
            0
        };
        let target_name = if flags & 32 != 0 {
            let bytes = input.compact_bytes()?;
            if bytes.is_empty() { return Err(invalid("noncanonical empty naval hit target name")); }
            bytes
        } else {
            Vec::new()
        };
        let convoy = match flags & 3 {
            0 => 0,
            1 => 1,
            2 => {
                let value = input.u8()?;
                if value <= 1 { return Err(invalid("noncanonical naval hit convoy")); }
                value
            }
            _ => unreachable!(),
        };
        let damage = if flags & 64 != 0 {
            let value = input.zigzag_i64()?;
            if value == 0 { return Err(invalid("noncanonical zero naval hit damage")); }
            value
        } else {
            0
        };
        let denominator = if flags & 128 != 0 {
            let value = input.zigzag_i64()?;
            if value == 0 { return Err(invalid("noncanonical zero naval hit denominator")); }
            value
        } else {
            0
        };
        let last_hit = match (flags >> 2) & 3 {
            0 => 0,
            1 => 1,
            2 => {
                let value = input.u8()?;
                if value <= 1 { return Err(invalid("noncanonical naval hit last_hit")); }
                value
            }
            _ => unreachable!(),
        };
        Ok(Self { target_slot, target_name, convoy, damage, denominator, last_hit })
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct NavalCombatLastTarget {
    pub present: u8,
    pub is_convoy: u8,
    pub target_group_member_count: i32,
}
value_struct!(NavalCombatLastTarget {
    present: u8,
    is_convoy: u8,
    target_group_member_count: i32
});

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct NavalShipModifierTerm {
    pub key: u32,
    pub raw: i64,
    pub metadata_flags: u32,
    pub feature_selector: u32,
}
replay_rows::structure!(NavalShipModifierTerm {
    key: u32,
    raw: i64,
    metadata_flags: u32,
    feature_selector: u32
});
impl Value for NavalShipModifierTerm {
    #[cfg(any(test, feature = "test-support"))]
    const STRUCT_FIELDS: usize = 4;
    const MINIMUM_ENCODED_BYTES: usize = 2;

    fn heap_bytes(&self) -> usize {
        0
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        let mut size = 1 + replay_rows::codec::varint_u32_len(self.key);
        if self.raw != 0 { size += replay_rows::codec::zigzag_i64_len(self.raw); }
        if self.metadata_flags != 0 { size += replay_rows::codec::varint_u32_len(self.metadata_flags); }
        if self.feature_selector != 0 { size += replay_rows::codec::varint_u32_len(self.feature_selector); }
        Ok(size)
    }

    fn try_clone(&self) -> io::Result<Self> {
        Ok(self.clone())
    }

    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        let flags = u8::from(self.raw != 0)
            | (u8::from(self.metadata_flags != 0) << 1)
            | (u8::from(self.feature_selector != 0) << 2);
        output.push(flags);
        replay_rows::codec::put_varint_u32(output, self.key);
        if self.raw != 0 { replay_rows::codec::put_zigzag_i64(output, self.raw); }
        if self.metadata_flags != 0 { replay_rows::codec::put_varint_u32(output, self.metadata_flags); }
        if self.feature_selector != 0 { replay_rows::codec::put_varint_u32(output, self.feature_selector); }
        Ok(())
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        let flags = input.u8()?;
        if flags & !7 != 0 {
            return Err(invalid("invalid naval modifier term flags"));
        }
        let key = input.varint_u32()?;
        let raw = if flags & 1 != 0 {
            let value = input.zigzag_i64()?;
            if value == 0 { return Err(invalid("noncanonical zero naval modifier term raw")); }
            value
        } else {
            0
        };
        let metadata_flags = if flags & 2 != 0 {
            let value = input.varint_u32()?;
            if value == 0 { return Err(invalid("noncanonical zero naval modifier term flags")); }
            value
        } else {
            0
        };
        let feature_selector = if flags & 4 != 0 {
            let value = input.varint_u32()?;
            if value == 0 { return Err(invalid("noncanonical zero naval modifier term selector")); }
            value
        } else {
            0
        };
        Ok(Self { key, raw, metadata_flags, feature_selector })
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct NavalShipModifierSource {
    pub scope: u8,
    pub index: u32,
    pub selector: u32,
    pub reference: u64,
    pub weights: [i64; 2],
    pub movement: i64,
    pub dynamic_keys: [u32; 2],
    pub terms: Vec<NavalShipModifierTerm>,
}
replay_rows::structure!(NavalShipModifierSource {
    scope: u8,
    index: u32,
    selector: u32,
    reference: u64,
    weights: [i64; 2],
    movement: i64,
    dynamic_keys: [u32; 2],
    terms: Vec<NavalShipModifierTerm>
});
impl NavalShipModifierSource {
    fn flags(&self) -> u16 {
        u16::from(self.scope != 0)
            | (u16::from(self.index != 0) << 1)
            | (u16::from(self.selector != 0) << 2)
            | (u16::from(self.reference != 0) << 3)
            | (u16::from(self.weights[0] != 0) << 4)
            | (u16::from(self.weights[1] != 0) << 5)
            | (u16::from(self.movement != 0) << 6)
            | (u16::from(self.dynamic_keys[0] != 0) << 7)
            | (u16::from(self.dynamic_keys[1] != 0) << 8)
            | (u16::from(!self.terms.is_empty()) << 9)
    }
}
impl Value for NavalShipModifierSource {
    #[cfg(any(test, feature = "test-support"))]
    const STRUCT_FIELDS: usize = 8;
    const MINIMUM_ENCODED_BYTES: usize = 1;

    fn heap_bytes(&self) -> usize {
        Value::heap_bytes(&self.terms)
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        let mut size = replay_rows::codec::varint_u32_len(u32::from(self.flags()));
        if self.scope != 0 { size += 1; }
        if self.index != 0 { size += replay_rows::codec::varint_u32_len(self.index); }
        if self.selector != 0 { size += replay_rows::codec::varint_u32_len(self.selector); }
        if self.reference != 0 { size += replay_rows::codec::handle_u64_len(self.reference); }
        if self.weights[0] != 0 { size += replay_rows::codec::zigzag_i64_len(self.weights[0]); }
        if self.weights[1] != 0 { size += replay_rows::codec::zigzag_i64_len(self.weights[1]); }
        if self.movement != 0 { size += replay_rows::codec::zigzag_i64_len(self.movement); }
        if self.dynamic_keys[0] != 0 { size += replay_rows::codec::varint_u32_len(self.dynamic_keys[0]); }
        if self.dynamic_keys[1] != 0 { size += replay_rows::codec::varint_u32_len(self.dynamic_keys[1]); }
        if !self.terms.is_empty() {
            let count = u32::try_from(self.terms.len())
                .map_err(|_| invalid("nested collection count exceeds u32"))?;
            size = allocation::add(size, replay_rows::codec::varint_u32_len(count))?;
            size = allocation::add(size, Value::encoded_many_bytes(&self.terms)?)?;
        }
        Ok(size)
    }

    fn try_clone(&self) -> io::Result<Self> {
        Ok(Self { terms: Value::try_clone(&self.terms)?, ..*self })
    }

    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        replay_rows::codec::put_varint_u32(output, u32::from(self.flags()));
        if self.scope != 0 { output.push(self.scope); }
        if self.index != 0 { replay_rows::codec::put_varint_u32(output, self.index); }
        if self.selector != 0 { replay_rows::codec::put_varint_u32(output, self.selector); }
        if self.reference != 0 { replay_rows::codec::put_handle_u64(output, self.reference); }
        if self.weights[0] != 0 { replay_rows::codec::put_zigzag_i64(output, self.weights[0]); }
        if self.weights[1] != 0 { replay_rows::codec::put_zigzag_i64(output, self.weights[1]); }
        if self.movement != 0 { replay_rows::codec::put_zigzag_i64(output, self.movement); }
        if self.dynamic_keys[0] != 0 { replay_rows::codec::put_varint_u32(output, self.dynamic_keys[0]); }
        if self.dynamic_keys[1] != 0 { replay_rows::codec::put_varint_u32(output, self.dynamic_keys[1]); }
        if !self.terms.is_empty() {
            replay_rows::codec::put_varint_usize(output, self.terms.len())?;
            Value::encode_many(&self.terms, output)?;
        }
        Ok(())
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        let flags = input.varint_u32()?;
        if flags >> 10 != 0 {
            return Err(invalid("invalid naval modifier source flags"));
        }
        let nz_u8 = |input: &mut Decoder<'_>, bit: u32| -> io::Result<u8> {
            if flags & (1 << bit) == 0 { return Ok(0); }
            let value = input.u8()?;
            if value == 0 { return Err(invalid("noncanonical zero naval modifier source byte")); }
            Ok(value)
        };
        let nz_u32 = |input: &mut Decoder<'_>, bit: u32| -> io::Result<u32> {
            if flags & (1 << bit) == 0 { return Ok(0); }
            let value = input.varint_u32()?;
            if value == 0 { return Err(invalid("noncanonical zero naval modifier source u32")); }
            Ok(value)
        };
        let nz_i64 = |input: &mut Decoder<'_>, bit: u32| -> io::Result<i64> {
            if flags & (1 << bit) == 0 { return Ok(0); }
            let value = input.zigzag_i64()?;
            if value == 0 { return Err(invalid("noncanonical zero naval modifier source i64")); }
            Ok(value)
        };
        let scope = nz_u8(input, 0)?;
        let index = nz_u32(input, 1)?;
        let selector = nz_u32(input, 2)?;
        let reference = if flags & (1 << 3) != 0 {
            let value = input.handle_u64()?;
            if value == 0 { return Err(invalid("noncanonical zero naval modifier source handle")); }
            value
        } else {
            0
        };
        let weights = [nz_i64(input, 4)?, nz_i64(input, 5)?];
        let movement = nz_i64(input, 6)?;
        let dynamic_keys = [nz_u32(input, 7)?, nz_u32(input, 8)?];
        let terms = if flags & (1 << 9) != 0 {
            let count = input.varint_count(NavalShipModifierTerm::MINIMUM_ENCODED_BYTES)?;
            if count == 0 { return Err(invalid("noncanonical empty naval modifier source terms")); }
            NavalShipModifierTerm::decode_many(count, input)?
        } else {
            Vec::new()
        };
        Ok(Self { scope, index, selector, reference, weights, movement, dynamic_keys, terms })
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct NavalShipWeaponContext {
    pub task_force: u64,
    pub country: u32,
    pub commander: u64,
    pub ship_class: u32,
    pub subunit: u32,
    pub weapon_bases: [i64; 5],
    pub weather_factor: i64,
    pub fuel: [i64; 2],
    pub night: i64,
    pub formation_flags: u64,
    pub detection_base: i64,
    pub air_base: u64,
    pub air_base_maximum: i32,
    pub air_detection_base: i64,
    pub terrain_name: Vec<u8>,
    pub sources: Vec<NavalShipModifierSource>,
}
value_struct!(NavalShipWeaponContext { task_force: u64, country: u32, commander: u64, ship_class: u32, subunit: u32, weapon_bases: [i64; 5], weather_factor: i64, fuel: [i64; 2], night: i64, formation_flags: u64, detection_base: i64, air_base: u64, air_base_maximum: i32, air_detection_base: i64, terrain_name: Vec<u8>, sources: Vec<NavalShipModifierSource> });

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct NavalResultShip {
    pub member: u64,
    pub owner: u32,
    pub subunit_index: i32,
    pub formation_type: i32,
    pub build_cost_ic: i64,
    pub strength_ratio: i64,
    pub pride: u8,
    pub is_convoy: u8,
    pub name: Vec<u8>,
    pub type_name: Vec<u8>,
    pub sprite: Vec<u8>,
    pub sunk_by: Vec<u8>,
    pub variant: u64,
    pub convoy_client: u64,
    pub convoy_index: i32,
    pub naval_hits: Vec<NavalCombatHit>,
    pub air_hits: [Vec<NavalCombatAirHit>; 2],
}
replay_rows::structure!(NavalResultShip {
    member: u64,
    owner: u32,
    subunit_index: i32,
    formation_type: i32,
    build_cost_ic: i64,
    strength_ratio: i64,
    pride: u8,
    is_convoy: u8,
    name: Vec<u8>,
    type_name: Vec<u8>,
    sprite: Vec<u8>,
    sunk_by: Vec<u8>,
    variant: u64,
    convoy_client: u64,
    convoy_index: i32,
    naval_hits: Vec<NavalCombatHit>,
    air_hits: [Vec<NavalCombatAirHit>; 2]
});
impl NavalResultShip {
    fn flags(&self) -> u32 {
        let mut flags = 0_u32;
        if self.member != 0 { flags |= 1 << 0; }
        if self.owner != 0 { flags |= 1 << 1; }
        if self.subunit_index != 0 { flags |= 1 << 2; }
        if self.formation_type != 0 { flags |= 1 << 3; }
        if self.build_cost_ic != 0 { flags |= 1 << 4; }
        if self.strength_ratio != 0 { flags |= 1 << 5; }
        if self.pride != 0 { flags |= 1 << 6; }
        if self.is_convoy != 0 { flags |= 1 << 7; }
        if !self.name.is_empty() { flags |= 1 << 8; }
        if !self.type_name.is_empty() { flags |= 1 << 9; }
        if !self.sprite.is_empty() { flags |= 1 << 10; }
        if !self.sunk_by.is_empty() { flags |= 1 << 11; }
        if self.variant != 0 { flags |= 1 << 12; }
        if self.convoy_client != 0 { flags |= 1 << 13; }
        if self.convoy_index != 0 { flags |= 1 << 14; }
        if !self.naval_hits.is_empty() { flags |= 1 << 15; }
        if !self.air_hits[0].is_empty() { flags |= 1 << 16; }
        if !self.air_hits[1].is_empty() { flags |= 1 << 17; }
        flags
    }
}
impl Value for NavalResultShip {
    #[cfg(any(test, feature = "test-support"))]
    const STRUCT_FIELDS: usize = 17;
    const MINIMUM_ENCODED_BYTES: usize = 1;

    fn heap_bytes(&self) -> usize {
        Value::heap_bytes(&self.name)
            + Value::heap_bytes(&self.type_name)
            + Value::heap_bytes(&self.sprite)
            + Value::heap_bytes(&self.sunk_by)
            + Value::heap_bytes(&self.naval_hits)
            + Value::heap_bytes(&self.air_hits)
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        let mut size = replay_rows::codec::varint_u32_len(self.flags());
        if self.member != 0 { size += replay_rows::codec::handle_u64_len(self.member); }
        if self.owner != 0 { size += replay_rows::codec::varint_u32_len(self.owner); }
        if self.subunit_index != 0 { size += replay_rows::codec::zigzag_i32_len(self.subunit_index); }
        if self.formation_type != 0 { size += replay_rows::codec::zigzag_i32_len(self.formation_type); }
        if self.build_cost_ic != 0 { size += replay_rows::codec::zigzag_i64_len(self.build_cost_ic); }
        if self.strength_ratio != 0 { size += replay_rows::codec::zigzag_i64_len(self.strength_ratio); }
        if self.pride != 0 { size += 1; }
        if self.is_convoy != 0 { size += 1; }
        for text in [&self.name, &self.type_name, &self.sprite, &self.sunk_by] {
            if !text.is_empty() {
                size = allocation::add(size, replay_rows::codec::compact_bytes_len(text)?)?;
            }
        }
        if self.variant != 0 { size += replay_rows::codec::handle_u64_len(self.variant); }
        if self.convoy_client != 0 { size += replay_rows::codec::handle_u64_len(self.convoy_client); }
        if self.convoy_index != 0 { size += replay_rows::codec::zigzag_i32_len(self.convoy_index); }
        if !self.naval_hits.is_empty() {
            let count = u32::try_from(self.naval_hits.len())
                .map_err(|_| invalid("nested collection count exceeds u32"))?;
            size = allocation::add(size, replay_rows::codec::varint_u32_len(count))?;
            size = allocation::add(size, Value::encoded_many_bytes(&self.naval_hits)?)?;
        }
        for hits in &self.air_hits {
            if !hits.is_empty() {
                let count = u32::try_from(hits.len())
                    .map_err(|_| invalid("nested collection count exceeds u32"))?;
                size = allocation::add(size, replay_rows::codec::varint_u32_len(count))?;
                size = allocation::add(size, Value::encoded_many_bytes(hits)?)?;
            }
        }
        Ok(size)
    }

    fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            member: self.member,
            owner: self.owner,
            subunit_index: self.subunit_index,
            formation_type: self.formation_type,
            build_cost_ic: self.build_cost_ic,
            strength_ratio: self.strength_ratio,
            pride: self.pride,
            is_convoy: self.is_convoy,
            name: Value::try_clone(&self.name)?,
            type_name: Value::try_clone(&self.type_name)?,
            sprite: Value::try_clone(&self.sprite)?,
            sunk_by: Value::try_clone(&self.sunk_by)?,
            variant: self.variant,
            convoy_client: self.convoy_client,
            convoy_index: self.convoy_index,
            naval_hits: Value::try_clone(&self.naval_hits)?,
            air_hits: Value::try_clone(&self.air_hits)?,
        })
    }

    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        replay_rows::codec::put_varint_u32(output, self.flags());
        if self.member != 0 { replay_rows::codec::put_handle_u64(output, self.member); }
        if self.owner != 0 { replay_rows::codec::put_varint_u32(output, self.owner); }
        if self.subunit_index != 0 { replay_rows::codec::put_zigzag_i32(output, self.subunit_index); }
        if self.formation_type != 0 { replay_rows::codec::put_zigzag_i32(output, self.formation_type); }
        if self.build_cost_ic != 0 { replay_rows::codec::put_zigzag_i64(output, self.build_cost_ic); }
        if self.strength_ratio != 0 { replay_rows::codec::put_zigzag_i64(output, self.strength_ratio); }
        if self.pride != 0 { output.push(self.pride); }
        if self.is_convoy != 0 { output.push(self.is_convoy); }
        for text in [&self.name, &self.type_name, &self.sprite, &self.sunk_by] {
            if !text.is_empty() {
                replay_rows::codec::put_compact_bytes(output, text)?;
            }
        }
        if self.variant != 0 { replay_rows::codec::put_handle_u64(output, self.variant); }
        if self.convoy_client != 0 { replay_rows::codec::put_handle_u64(output, self.convoy_client); }
        if self.convoy_index != 0 { replay_rows::codec::put_zigzag_i32(output, self.convoy_index); }
        if !self.naval_hits.is_empty() {
            replay_rows::codec::put_varint_usize(output, self.naval_hits.len())?;
            Value::encode_many(&self.naval_hits, output)?;
        }
        for hits in &self.air_hits {
            if !hits.is_empty() {
                replay_rows::codec::put_varint_usize(output, hits.len())?;
                Value::encode_many(hits, output)?;
            }
        }
        Ok(())
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        let flags = input.varint_u32()?;
        if flags >> 18 != 0 {
            return Err(invalid("invalid naval result ship flags"));
        }
        let nz_handle = |input: &mut Decoder<'_>, bit: u32| -> io::Result<u64> {
            if flags & (1 << bit) == 0 { return Ok(0); }
            let value = input.handle_u64()?;
            if value == 0 { return Err(invalid("noncanonical zero naval result ship handle")); }
            Ok(value)
        };
        let nz_u32 = |input: &mut Decoder<'_>, bit: u32| -> io::Result<u32> {
            if flags & (1 << bit) == 0 { return Ok(0); }
            let value = input.varint_u32()?;
            if value == 0 { return Err(invalid("noncanonical zero naval result ship u32")); }
            Ok(value)
        };
        let nz_i32 = |input: &mut Decoder<'_>, bit: u32| -> io::Result<i32> {
            if flags & (1 << bit) == 0 { return Ok(0); }
            let value = input.zigzag_i32()?;
            if value == 0 { return Err(invalid("noncanonical zero naval result ship i32")); }
            Ok(value)
        };
        let nz_i64 = |input: &mut Decoder<'_>, bit: u32| -> io::Result<i64> {
            if flags & (1 << bit) == 0 { return Ok(0); }
            let value = input.zigzag_i64()?;
            if value == 0 { return Err(invalid("noncanonical zero naval result ship i64")); }
            Ok(value)
        };
        let nz_u8 = |input: &mut Decoder<'_>, bit: u32| -> io::Result<u8> {
            if flags & (1 << bit) == 0 { return Ok(0); }
            let value = input.u8()?;
            if value == 0 { return Err(invalid("noncanonical zero naval result ship byte")); }
            Ok(value)
        };
        let nz_bytes = |input: &mut Decoder<'_>, bit: u32| -> io::Result<Vec<u8>> {
            if flags & (1 << bit) == 0 { return Ok(Vec::new()); }
            let bytes = input.compact_bytes()?;
            if bytes.is_empty() { return Err(invalid("noncanonical empty naval result ship text")); }
            Ok(bytes)
        };
        let member = nz_handle(input, 0)?;
        let owner = nz_u32(input, 1)?;
        let subunit_index = nz_i32(input, 2)?;
        let formation_type = nz_i32(input, 3)?;
        let build_cost_ic = nz_i64(input, 4)?;
        let strength_ratio = nz_i64(input, 5)?;
        let pride = nz_u8(input, 6)?;
        let is_convoy = nz_u8(input, 7)?;
        let name = nz_bytes(input, 8)?;
        let type_name = nz_bytes(input, 9)?;
        let sprite = nz_bytes(input, 10)?;
        let sunk_by = nz_bytes(input, 11)?;
        let variant = nz_handle(input, 12)?;
        let convoy_client = nz_handle(input, 13)?;
        let convoy_index = nz_i32(input, 14)?;
        let naval_hits = if flags & (1 << 15) != 0 {
            let count = input.varint_count(NavalCombatHit::MINIMUM_ENCODED_BYTES)?;
            if count == 0 { return Err(invalid("noncanonical empty naval result ship hits")); }
            NavalCombatHit::decode_many(count, input)?
        } else {
            Vec::new()
        };
        let mut decode_air = |bit: u32| -> io::Result<Vec<NavalCombatAirHit>> {
            if flags & (1 << bit) == 0 { return Ok(Vec::new()); }
            let count = input.varint_count(NavalCombatAirHit::MINIMUM_ENCODED_BYTES)?;
            if count == 0 { return Err(invalid("noncanonical empty naval result air hits")); }
            NavalCombatAirHit::decode_many(count, input)
        };
        let air_hits = [decode_air(16)?, decode_air(17)?];
        Ok(Self {
            member,
            owner,
            subunit_index,
            formation_type,
            build_cost_ic,
            strength_ratio,
            pride,
            is_convoy,
            name,
            type_name,
            sprite,
            sunk_by,
            variant,
            convoy_client,
            convoy_index,
            naval_hits,
            air_hits,
        })
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct NavalResultPlane {
    pub variant: u64,
    pub variant_summary_inputs: [i64; 2],
    pub initial_planes: i32,
    pub current_planes: i32,
    pub lost_planes: i32,
    pub country: u32,
    pub name: Vec<u8>,
    pub naval_hits: Vec<NavalCombatHit>,
    pub air_hits: [Vec<NavalCombatAirHit>; 2],
}
replay_rows::structure!(NavalResultPlane {
    variant: u64,
    variant_summary_inputs: [i64; 2],
    initial_planes: i32,
    current_planes: i32,
    lost_planes: i32,
    country: u32,
    name: Vec<u8>,
    naval_hits: Vec<NavalCombatHit>,
    air_hits: [Vec<NavalCombatAirHit>; 2]
});
impl NavalResultPlane {
    fn flags(&self) -> u16 {
        u16::from(self.variant != 0)
            | (u16::from(self.variant_summary_inputs[0] != 0) << 1)
            | (u16::from(self.variant_summary_inputs[1] != 0) << 2)
            | (u16::from(self.initial_planes != 0) << 3)
            | (u16::from(self.current_planes != 0) << 4)
            | (u16::from(self.lost_planes != 0) << 5)
            | (u16::from(self.country != 0) << 6)
            | (u16::from(!self.name.is_empty()) << 7)
            | (u16::from(!self.naval_hits.is_empty()) << 8)
            | (u16::from(!self.air_hits[0].is_empty()) << 9)
            | (u16::from(!self.air_hits[1].is_empty()) << 10)
    }
}
impl Value for NavalResultPlane {
    #[cfg(any(test, feature = "test-support"))]
    const STRUCT_FIELDS: usize = 9;
    const MINIMUM_ENCODED_BYTES: usize = 1;

    fn heap_bytes(&self) -> usize {
        Value::heap_bytes(&self.name)
            + Value::heap_bytes(&self.naval_hits)
            + Value::heap_bytes(&self.air_hits)
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        let mut size = replay_rows::codec::varint_u32_len(u32::from(self.flags()));
        if self.variant != 0 { size += replay_rows::codec::handle_u64_len(self.variant); }
        if self.variant_summary_inputs[0] != 0 { size += replay_rows::codec::zigzag_i64_len(self.variant_summary_inputs[0]); }
        if self.variant_summary_inputs[1] != 0 { size += replay_rows::codec::zigzag_i64_len(self.variant_summary_inputs[1]); }
        if self.initial_planes != 0 { size += replay_rows::codec::zigzag_i32_len(self.initial_planes); }
        if self.current_planes != 0 { size += replay_rows::codec::zigzag_i32_len(self.current_planes); }
        if self.lost_planes != 0 { size += replay_rows::codec::zigzag_i32_len(self.lost_planes); }
        if self.country != 0 { size += replay_rows::codec::varint_u32_len(self.country); }
        if !self.name.is_empty() {
            size = allocation::add(size, replay_rows::codec::compact_bytes_len(&self.name)?)?;
        }
        if !self.naval_hits.is_empty() {
            let count = u32::try_from(self.naval_hits.len())
                .map_err(|_| invalid("nested collection count exceeds u32"))?;
            size = allocation::add(size, replay_rows::codec::varint_u32_len(count))?;
            size = allocation::add(size, Value::encoded_many_bytes(&self.naval_hits)?)?;
        }
        for hits in &self.air_hits {
            if !hits.is_empty() {
                let count = u32::try_from(hits.len())
                    .map_err(|_| invalid("nested collection count exceeds u32"))?;
                size = allocation::add(size, replay_rows::codec::varint_u32_len(count))?;
                size = allocation::add(size, Value::encoded_many_bytes(hits)?)?;
            }
        }
        Ok(size)
    }

    fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            variant: self.variant,
            variant_summary_inputs: self.variant_summary_inputs,
            initial_planes: self.initial_planes,
            current_planes: self.current_planes,
            lost_planes: self.lost_planes,
            country: self.country,
            name: Value::try_clone(&self.name)?,
            naval_hits: Value::try_clone(&self.naval_hits)?,
            air_hits: Value::try_clone(&self.air_hits)?,
        })
    }

    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        replay_rows::codec::put_varint_u32(output, u32::from(self.flags()));
        if self.variant != 0 { replay_rows::codec::put_handle_u64(output, self.variant); }
        if self.variant_summary_inputs[0] != 0 { replay_rows::codec::put_zigzag_i64(output, self.variant_summary_inputs[0]); }
        if self.variant_summary_inputs[1] != 0 { replay_rows::codec::put_zigzag_i64(output, self.variant_summary_inputs[1]); }
        if self.initial_planes != 0 { replay_rows::codec::put_zigzag_i32(output, self.initial_planes); }
        if self.current_planes != 0 { replay_rows::codec::put_zigzag_i32(output, self.current_planes); }
        if self.lost_planes != 0 { replay_rows::codec::put_zigzag_i32(output, self.lost_planes); }
        if self.country != 0 { replay_rows::codec::put_varint_u32(output, self.country); }
        if !self.name.is_empty() {
            replay_rows::codec::put_compact_bytes(output, &self.name)?;
        }
        if !self.naval_hits.is_empty() {
            replay_rows::codec::put_varint_usize(output, self.naval_hits.len())?;
            Value::encode_many(&self.naval_hits, output)?;
        }
        for hits in &self.air_hits {
            if !hits.is_empty() {
                replay_rows::codec::put_varint_usize(output, hits.len())?;
                Value::encode_many(hits, output)?;
            }
        }
        Ok(())
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        let flags = input.varint_u32()?;
        if flags >> 11 != 0 {
            return Err(invalid("invalid naval result plane flags"));
        }
        let variant = if flags & 1 != 0 {
            let value = input.handle_u64()?;
            if value == 0 { return Err(invalid("noncanonical zero naval result plane variant")); }
            value
        } else {
            0
        };
        let nz_i64 = |input: &mut Decoder<'_>, bit: u32| -> io::Result<i64> {
            if flags & (1 << bit) == 0 { return Ok(0); }
            let value = input.zigzag_i64()?;
            if value == 0 { return Err(invalid("noncanonical zero naval result plane i64")); }
            Ok(value)
        };
        let nz_i32 = |input: &mut Decoder<'_>, bit: u32| -> io::Result<i32> {
            if flags & (1 << bit) == 0 { return Ok(0); }
            let value = input.zigzag_i32()?;
            if value == 0 { return Err(invalid("noncanonical zero naval result plane i32")); }
            Ok(value)
        };
        let variant_summary_inputs = [nz_i64(input, 1)?, nz_i64(input, 2)?];
        let initial_planes = nz_i32(input, 3)?;
        let current_planes = nz_i32(input, 4)?;
        let lost_planes = nz_i32(input, 5)?;
        let country = if flags & (1 << 6) != 0 {
            let value = input.varint_u32()?;
            if value == 0 { return Err(invalid("noncanonical zero naval result plane country")); }
            value
        } else {
            0
        };
        let name = if flags & (1 << 7) != 0 {
            let bytes = input.compact_bytes()?;
            if bytes.is_empty() { return Err(invalid("noncanonical empty naval result plane name")); }
            bytes
        } else {
            Vec::new()
        };
        let naval_hits = if flags & (1 << 8) != 0 {
            let count = input.varint_count(NavalCombatHit::MINIMUM_ENCODED_BYTES)?;
            if count == 0 { return Err(invalid("noncanonical empty naval result plane hits")); }
            NavalCombatHit::decode_many(count, input)?
        } else {
            Vec::new()
        };
        let mut decode_air = |bit: u32| -> io::Result<Vec<NavalCombatAirHit>> {
            if flags & (1 << bit) == 0 { return Ok(Vec::new()); }
            let count = input.varint_count(NavalCombatAirHit::MINIMUM_ENCODED_BYTES)?;
            if count == 0 { return Err(invalid("noncanonical empty naval result plane air hits")); }
            NavalCombatAirHit::decode_many(count, input)
        };
        let air_hits = [decode_air(9)?, decode_air(10)?];
        Ok(Self {
            variant,
            variant_summary_inputs,
            initial_planes,
            current_planes,
            lost_planes,
            country,
            name,
            naval_hits,
            air_hits,
        })
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct NavalResultSideDetails {
    pub leader: u64,
    pub hq_leader: u64,
    pub hq_influences: Vec<u64>,
    pub ships: Vec<NavalResultShip>,
    pub planes: Vec<NavalResultPlane>,
    pub hq_modifiers: Vec<NavalShipModifierSource>,
    pub commander_context: Option<NavalCommanderInputs>,
    pub hq_commander_context: Option<NavalCommanderInputs>,
}
replay_rows::structure!(NavalResultSideDetails {
    leader: u64,
    hq_leader: u64,
    hq_influences: Vec<u64>,
    ships: Vec<NavalResultShip>,
    planes: Vec<NavalResultPlane>,
    hq_modifiers: Vec<NavalShipModifierSource>,
    commander_context: Option<NavalCommanderInputs>,
    hq_commander_context: Option<NavalCommanderInputs>
});
impl NavalResultSideDetails {
    fn flags(&self) -> u8 {
        u8::from(self.leader != 0)
            | (u8::from(self.hq_leader != 0) << 1)
            | (u8::from(!self.hq_influences.is_empty()) << 2)
            | (u8::from(!self.ships.is_empty()) << 3)
            | (u8::from(!self.planes.is_empty()) << 4)
            | (u8::from(!self.hq_modifiers.is_empty()) << 5)
            | (u8::from(self.commander_context.is_some()) << 6)
            | (u8::from(self.hq_commander_context.is_some()) << 7)
    }
}
impl Value for NavalResultSideDetails {
    #[cfg(any(test, feature = "test-support"))]
    const STRUCT_FIELDS: usize = 8;
    const MINIMUM_ENCODED_BYTES: usize = 1;

    fn heap_bytes(&self) -> usize {
        Value::heap_bytes(&self.hq_influences)
            + Value::heap_bytes(&self.ships)
            + Value::heap_bytes(&self.planes)
            + Value::heap_bytes(&self.hq_modifiers)
            + Value::heap_bytes(&self.commander_context)
            + Value::heap_bytes(&self.hq_commander_context)
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        let mut size = 1;
        if self.leader != 0 { size += replay_rows::codec::handle_u64_len(self.leader); }
        if self.hq_leader != 0 { size += replay_rows::codec::handle_u64_len(self.hq_leader); }
        if !self.hq_influences.is_empty() {
            size = allocation::add(size, replay_rows::codec::handle_list_len(&self.hq_influences)?)?;
        }
        if !self.ships.is_empty() {
            let count = u32::try_from(self.ships.len())
                .map_err(|_| invalid("nested collection count exceeds u32"))?;
            size = allocation::add(size, replay_rows::codec::varint_u32_len(count))?;
            size = allocation::add(size, Value::encoded_many_bytes(&self.ships)?)?;
        }
        if !self.planes.is_empty() {
            let count = u32::try_from(self.planes.len())
                .map_err(|_| invalid("nested collection count exceeds u32"))?;
            size = allocation::add(size, replay_rows::codec::varint_u32_len(count))?;
            size = allocation::add(size, Value::encoded_many_bytes(&self.planes)?)?;
        }
        if !self.hq_modifiers.is_empty() {
            let count = u32::try_from(self.hq_modifiers.len())
                .map_err(|_| invalid("nested collection count exceeds u32"))?;
            size = allocation::add(size, replay_rows::codec::varint_u32_len(count))?;
            size = allocation::add(size, Value::encoded_many_bytes(&self.hq_modifiers)?)?;
        }
        if let Some(ctx) = &self.commander_context {
            size = allocation::add(size, Value::encoded_bytes(ctx)?)?;
        }
        if let Some(ctx) = &self.hq_commander_context {
            size = allocation::add(size, Value::encoded_bytes(ctx)?)?;
        }
        Ok(size)
    }

    fn recorded_bytes(&self) -> io::Result<usize> {
        let mut size = 1;
        if self.leader != 0 { size += replay_rows::codec::handle_u64_len(self.leader); }
        if self.hq_leader != 0 { size += replay_rows::codec::handle_u64_len(self.hq_leader); }
        if !self.hq_influences.is_empty() {
            size = allocation::add(size, replay_rows::codec::handle_list_len(&self.hq_influences)?)?;
        }
        if !self.ships.is_empty() {
            let count = u32::try_from(self.ships.len())
                .map_err(|_| invalid("nested collection count exceeds u32"))?;
            size = allocation::add(size, replay_rows::codec::varint_u32_len(count))?;
            size = allocation::add(size, Value::encoded_many_bytes(&self.ships)?)?;
        }
        if !self.planes.is_empty() {
            let count = u32::try_from(self.planes.len())
                .map_err(|_| invalid("nested collection count exceeds u32"))?;
            size = allocation::add(size, replay_rows::codec::varint_u32_len(count))?;
            size = allocation::add(size, Value::encoded_many_bytes(&self.planes)?)?;
        }
        if !self.hq_modifiers.is_empty() {
            let count = u32::try_from(self.hq_modifiers.len())
                .map_err(|_| invalid("nested collection count exceeds u32"))?;
            size = allocation::add(size, replay_rows::codec::varint_u32_len(count))?;
            size = allocation::add(size, Value::encoded_many_bytes(&self.hq_modifiers)?)?;
        }
        if let Some(ctx) = &self.commander_context {
            size = allocation::add(size, Value::recorded_bytes(ctx)?)?;
        }
        if let Some(ctx) = &self.hq_commander_context {
            size = allocation::add(size, Value::recorded_bytes(ctx)?)?;
        }
        Ok(size)
    }

    fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            leader: self.leader,
            hq_leader: self.hq_leader,
            hq_influences: Value::try_clone(&self.hq_influences)?,
            ships: Value::try_clone(&self.ships)?,
            planes: Value::try_clone(&self.planes)?,
            hq_modifiers: Value::try_clone(&self.hq_modifiers)?,
            commander_context: Value::try_clone(&self.commander_context)?,
            hq_commander_context: Value::try_clone(&self.hq_commander_context)?,
        })
    }

    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        output.push(self.flags());
        if self.leader != 0 { replay_rows::codec::put_handle_u64(output, self.leader); }
        if self.hq_leader != 0 { replay_rows::codec::put_handle_u64(output, self.hq_leader); }
        if !self.hq_influences.is_empty() {
            replay_rows::codec::put_handle_list(output, &self.hq_influences)?;
        }
        if !self.ships.is_empty() {
            replay_rows::codec::put_varint_usize(output, self.ships.len())?;
            Value::encode_many(&self.ships, output)?;
        }
        if !self.planes.is_empty() {
            replay_rows::codec::put_varint_usize(output, self.planes.len())?;
            Value::encode_many(&self.planes, output)?;
        }
        if !self.hq_modifiers.is_empty() {
            replay_rows::codec::put_varint_usize(output, self.hq_modifiers.len())?;
            Value::encode_many(&self.hq_modifiers, output)?;
        }
        if let Some(ctx) = &self.commander_context {
            ctx.encode_reserved(output)?;
        }
        if let Some(ctx) = &self.hq_commander_context {
            ctx.encode_reserved(output)?;
        }
        Ok(())
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        let flags = input.u8()?;
        let leader = if flags & 1 != 0 {
            let value = input.handle_u64()?;
            if value == 0 { return Err(invalid("noncanonical zero naval result leader")); }
            value
        } else {
            0
        };
        let hq_leader = if flags & 2 != 0 {
            let value = input.handle_u64()?;
            if value == 0 { return Err(invalid("noncanonical zero naval result hq leader")); }
            value
        } else {
            0
        };
        let hq_influences = if flags & 4 != 0 {
            let list = input.handle_list()?;
            if list.is_empty() { return Err(invalid("noncanonical empty naval result hq influences")); }
            list
        } else {
            Vec::new()
        };
        let ships = if flags & 8 != 0 {
            let count = input.varint_count(NavalResultShip::MINIMUM_ENCODED_BYTES)?;
            if count == 0 { return Err(invalid("noncanonical empty naval result ships")); }
            NavalResultShip::decode_many(count, input)?
        } else {
            Vec::new()
        };
        let planes = if flags & 16 != 0 {
            let count = input.varint_count(NavalResultPlane::MINIMUM_ENCODED_BYTES)?;
            if count == 0 { return Err(invalid("noncanonical empty naval result planes")); }
            NavalResultPlane::decode_many(count, input)?
        } else {
            Vec::new()
        };
        let hq_modifiers = if flags & 32 != 0 {
            let count = input.varint_count(NavalShipModifierSource::MINIMUM_ENCODED_BYTES)?;
            if count == 0 { return Err(invalid("noncanonical empty naval result hq modifiers")); }
            NavalShipModifierSource::decode_many(count, input)?
        } else {
            Vec::new()
        };
        let commander_context = if flags & 64 != 0 {
            Some(NavalCommanderInputs::decode(input)?)
        } else {
            None
        };
        let hq_commander_context = if flags & 128 != 0 {
            Some(NavalCommanderInputs::decode(input)?)
        } else {
            None
        };
        Ok(Self {
            leader,
            hq_leader,
            hq_influences,
            ships,
            planes,
            hq_modifiers,
            commander_context,
            hq_commander_context,
        })
    }

    fn visit_field_gaps(&self, visit: &mut dyn FnMut(&'static str)) {
        Value::visit_field_gaps(&self.commander_context, visit);
        Value::visit_field_gaps(&self.hq_commander_context, visit);
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct LandBorderWarSide {
    pub country: i32,
    pub state: i32,
    pub win_event: Vec<u8>,
    pub lose_event: Vec<u8>,
}
value_struct!(LandBorderWarSide { country: i32, state: i32, win_event: Vec<u8>, lose_event: Vec<u8> });
#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct LandBorderWarInputs {
    pub transfer_state: u8,
    pub sides: [LandBorderWarSide; 2],
    pub combat_width: Recorded<i64>,
}
value_struct!(LandBorderWarInputs {
    transfer_state: u8,
    sides: [LandBorderWarSide; 2]
} appended LandBorderWarInputs {
    combat_width: Recorded<i64>
});

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct LandCombatDetailsRow {
    pub combat: u64,
    pub province: u32,
    pub phase: i32,
    pub width_factor: i64,
    pub attacker_bonus: i64,
    pub defender_bonus: i64,
    pub stored_terrain_valid: u8,
    pub stored_terrain_name: Vec<u8>,
    pub sides: [LandCombatSideDetails; 2],
    pub tactic_inputs: LandCombatTacticInputs,
    pub border_war: Recorded<Option<LandBorderWarInputs>>,
    pub side_inputs: Recorded<[LandCombatSideInputs; 2]>,
}
typed_codec!(LandCombatDetailsRow, 64, |row| row.combat as u128,
 |key| Self { combat: key as u64, ..Default::default() },
 { 0 => (province): U32, 1 => (phase): I32, 2 => (width_factor): I64, 3 => (attacker_bonus): I64, 4 => (defender_bonus): I64, 5 => (stored_terrain_valid): U8, 6 => (stored_terrain_name): Bytes, 7 => (sides): Opaque, 8 => (tactic_inputs): Opaque, 9 => (border_war): Opaque, 10 => (side_inputs): Opaque }, |row| { let _ = row; Ok(()) });

impl LandCombatDetailsRow {
    pub fn cas_inputs(&self, side: usize) -> Option<(i64, [i64; 2])> {
        match &self.side_inputs {
            Recorded::Value(inputs) => {
                Some((inputs[side].anti_air_attack, inputs[side].prevented_damage))
            }
            Recorded::NotRecorded => None,
        }
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct LandCombatMemberValues {
    pub naming: NameOperands,
    pub strength_combat_factor: i64,
    pub fuel_inputs: [i64; 2],
    pub stat_values: [i64; 5],
    pub armour: i64,
    pub piercing: i64,
    pub air_attack: i64,
    pub reconnaissance: i64,
    pub initiative: i64,
    pub base_speed: i64,
}
value_struct!(LandCombatMemberValues {
    naming: NameOperands,
    strength_combat_factor: i64,
    fuel_inputs: [i64; 2],
    stat_values: [i64; 5],
    armour: i64,
    piercing: i64,
    air_attack: i64,
    reconnaissance: i64,
    initiative: i64,
    base_speed: i64
});
impl OpaqueValue for LandCombatMemberValues {}

impl LandCombatMemberValues {
    pub const STATS: [usize; 5] = [11, 12, 20, 9, 10];
    pub const ARMOUR: usize = 13;
    pub const PIERCING: usize = 14;
    pub const RECONNAISSANCE: usize = 3;
    pub const INITIATIVE: usize = 15;

    pub fn joined(
        panel: &DivisionPanelStatsRow,
        status: &DivisionStatusRow,
        movement: &DivisionMovementRow,
    ) -> Option<Self> {
        Self::joined_of(
            &|at| panel.panel_stats[at],
            &status.naming,
            &status.movement_stats,
            status.strength_factor,
            movement.fuel,
        )
    }

    pub fn joined_of(
        word: &dyn Fn(usize) -> Option<i64>,
        naming: &Recorded<Option<NameOperands>>,
        movement_stats: &Recorded<Option<DivisionMovementStats>>,
        strength_factor: i64,
        fuel: Recorded<Option<i64>>,
    ) -> Option<Self> {
        let Recorded::Value(Some(naming)) = naming else {
            return None;
        };
        let Recorded::Value(Some(stats)) = movement_stats else {
            return None;
        };
        let Recorded::Value(Some(fuel)) = fuel else {
            return None;
        };
        let mut stat_values = [0; 5];
        for (value, at) in stat_values.iter_mut().zip(Self::STATS) {
            *value = word(at)?;
        }
        Some(Self {
            naming: naming.clone(),
            strength_combat_factor: strength_factor,
            fuel_inputs: [fuel, stats.fuel_rate],
            stat_values,
            armour: word(Self::ARMOUR)?,
            piercing: word(Self::PIERCING)?,
            air_attack: stats.air_defense,
            reconnaissance: word(Self::RECONNAISSANCE)?,
            initiative: word(Self::INITIATIVE)?,
            base_speed: word(DivisionPanelStatsRow::MAXIMUM_SPEED)?,
        })
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct LandCombatDivisionRow {
    pub combat: u64,
    pub side: u8,
    pub ordinal: u32,
    pub role: u8,
    pub province: u32,
    pub division: u64,
    pub commander: u64,
    pub scales: [i64; 4],
    pub context: LandDivisionContext,
    pub width_terms: Vec<LandDivisionWidthTerm>,
    pub direction_group: i32,
    pub exile: Option<LandCombatExileInputs>,
    pub categories: u64,
    pub reinforcement_speed: Option<i64>,
    pub own: Option<LandCombatMemberValues>,
}
impl LandCombatDivisionRow {
    pub fn values(
        &self,
        panel: Option<&DivisionPanelStatsRow>,
        status: Option<&DivisionStatusRow>,
        movement: Option<&DivisionMovementRow>,
    ) -> Option<LandCombatMemberValues> {
        Self::values_of(self.own.as_ref(), || LandCombatMemberValues::joined(panel?, status?, movement?))
    }

    pub fn values_of(
        own: Option<&LandCombatMemberValues>,
        joined: impl FnOnce() -> Option<LandCombatMemberValues>,
    ) -> Option<LandCombatMemberValues> {
        if let Some(own) = own {
            return Some(own.clone());
        }
        joined()
    }
    pub const SPEED_SHARE_MAXIMUM: i64 = 200_000;
}

#[derive(Debug, Clone, Copy)]
pub struct LandCombatMember<'a> {
    pub row: &'a LandCombatDivisionRow,
    pub values: Option<&'a LandCombatMemberValues>,
}
impl std::ops::Deref for LandCombatMember<'_> {
    type Target = LandCombatDivisionRow;
    fn deref(&self) -> &LandCombatDivisionRow {
        self.row
    }
}

pub fn land_combat_member_values(
    members: &[LandCombatDivisionRow],
    panels: &[DivisionPanelStatsRow],
    statuses: &[DivisionStatusRow],
    movements: &[DivisionMovementRow],
) -> Vec<Option<LandCombatMemberValues>> {
    fn find<T>(rows: &[T], division: u64, key: impl Fn(&T) -> u64) -> Option<&T> {
        rows.binary_search_by_key(&division, key)
            .ok()
            .map(|at| &rows[at])
    }
    members
        .iter()
        .map(|member| {
            member.values(
                find(panels, member.division, |row| row.division),
                find(statuses, member.division, |row| row.division),
                find(movements, member.division, |row| row.division),
            )
        })
        .collect()
}

pub fn land_combat_members<'a>(
    members: &'a [LandCombatDivisionRow],
    values: &'a [Option<LandCombatMemberValues>],
) -> impl Iterator<Item = LandCombatMember<'a>> + Clone {
    members
        .iter()
        .zip(values)
        .map(|(row, values)| LandCombatMember {
            row,
            values: values.as_ref(),
        })
}
typed_codec!(LandCombatDivisionRow, 97, |row| (row.combat as u128) << 33 | (row.side as u128) << 32 | row.ordinal as u128,
 |key| Self { combat: (key >> 33) as u64, side: ((key >> 32) & 1) as u8, ordinal: key as u32, ..Default::default() },
 { 0 => (role): U8, 1 => (province): U32, 2 => (division): U64, 3 => (commander): U64, 4 => (scales[0]): I64, 5 => (scales[1]): I64, 6 => (scales[2]): I64, 7 => (scales[3]): I64, 8 => (context): Opaque, 9 => (width_terms): Opaque, 10 => (direction_group): I32, 11 => (exile): Opaque, 12 => (categories): U64, 13 => (reinforcement_speed): OptionalI64, 14 => (own): Opaque }, |row, mask| { if row.side > 1 { return Err(invalid("invalid combat side")); }
    if mask & (1_u64 << 13) != 0 && matches!(row.reinforcement_speed, Some(share) if !(0..=LandCombatDivisionRow::SPEED_SHARE_MAXIMUM).contains(&share)) { return Err(invalid("reserve speed share outside reinforcement bounds")); } Ok(()) });

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct LandCombatModifierRow {
    pub combat: u64,
    pub side: u8,
    pub border_values: Option<[i64; 3]>,
    pub divisions: Retired,
}
typed_codec!(LandCombatModifierRow, 65, |row| (row.combat as u128) << 1 | row.side as u128,
 |key| Self { combat: (key >> 1) as u64, side: (key & 1) as u8, ..Default::default() },
 { 0 => (border_values): Opaque, 1 => (divisions): Opaque }, |row| { let _ = row; if row.side > 1 { return Err(invalid("invalid combat side")); } Ok(()) });

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct LandCombatDivisionModifierRow {
    pub combat: u64,
    pub side: u8,
    pub ordinal: u32,
    pub entries: Vec<CombatModifierValue>,
    pub division: Option<u64>,
}
impl LandCombatDivisionModifierRow {
    pub fn division_in(&self, members: &[LandCombatDivisionRow]) -> Option<u64> {
        self.division.or_else(|| {
            members
                .binary_search_by_key(&self.key(), RowCodec::key)
                .ok()
                .map(|at| members[at].division)
        })
    }
}
typed_codec!(LandCombatDivisionModifierRow, 97, |row| (row.combat as u128) << 33 | (row.side as u128) << 32 | row.ordinal as u128,
 |key| Self { combat: (key >> 33) as u64, side: ((key >> 32) & 1) as u8, ordinal: key as u32, ..Default::default() },
 { 0 => (entries): Opaque, 1 => (division): OptionalU64 }, |row| { if row.side > 1 { return Err(invalid("invalid combat side")); } Ok(()) });

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct LandCombatSideRow {
    pub combat: u64,
    pub indicator: u8,
    pub flags: [u32; 2],
    pub attacker_primary: Vec<u32>,
    pub attacker_secondary: Vec<u32>,
    pub defender_primary: Vec<u32>,
    pub defender_secondary: Vec<u32>,
}
typed_codec!(LandCombatSideRow, 64, |row| row.combat as u128,
|key| Self { combat: key as u64, ..Default::default() },
{ 0 => (indicator): U8, 1 => (flags): Opaque, 2 => (attacker_primary): U32List, 3 => (attacker_secondary): U32List, 4 => (defender_primary): U32List, 5 => (defender_secondary): U32List }, |_row| Ok(()));

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct CombatEngagementRefreshRow {
    pub kind: u8,
    pub target: u64,
    pub side: u8,
    pub viewer: u32,
    pub triggers: u8,
}

impl CombatEngagementRefreshRow {
    pub const LAND_SIDE: u8 = 0;
    pub const NAVAL_SIDE: u8 = 1;
    pub const CONTROLLER_TARGET: u8 = 2;
    pub const LOCAL_ALL_SIDES: u8 = 3;
    pub const TRIGGER_RECORDED: u8 = 1;
    pub const TRIGGER_UNITS: u8 = 2;
    pub const TRIGGER_CACHE_WRITE: u8 = 4;
}

typed_codec!(
    CombatEngagementRefreshRow,
    99,
    |row| {
        (((row.kind & 3) as u128) << 97)
            | ((row.target as u128) << 33)
            | (((row.side & 1) as u128) << 32)
            | (row.viewer as u128)
    },
    |key| Self {
        kind: (key >> 97) as u8,
        target: (key >> 33) as u64,
        side: ((key >> 32) & 1) as u8,
        viewer: key as u32,
        ..Default::default()
    },
    { 0 => (triggers): U8 },
    |row, mask| {
        match row.kind {
            CombatEngagementRefreshRow::LAND_SIDE | CombatEngagementRefreshRow::NAVAL_SIDE => {
                if row.target == 0 {
                    return Err(invalid("invalid combat engagement refresh combat handle"));
                }
                if row.side > 1 {
                    return Err(invalid("invalid combat engagement refresh side"));
                }
                if row.viewer > i32::MAX as u32 {
                    return Err(invalid("invalid combat engagement refresh side viewer"));
                }
                if mask & 1 != 0 && (row.triggers == 0 || (row.triggers & !3) != 0) {
                    return Err(invalid("invalid combat engagement refresh triggers"));
                }
            }
            CombatEngagementRefreshRow::CONTROLLER_TARGET => {
                if row.side != 0 {
                    return Err(invalid("invalid combat engagement refresh side for kind"));
                }
                if row.viewer != 0 {
                    return Err(invalid("invalid combat engagement refresh viewer for kind"));
                }
                if row.target == 0 || row.target > i32::MAX as u64 {
                    return Err(invalid("invalid combat engagement refresh controller target"));
                }
                if mask & 1 != 0 && row.triggers != CombatEngagementRefreshRow::TRIGGER_RECORDED {
                    return Err(invalid("invalid combat engagement refresh triggers for kind"));
                }
            }
            CombatEngagementRefreshRow::LOCAL_ALL_SIDES => {
                if row.side != 0 {
                    return Err(invalid("invalid combat engagement refresh side for kind"));
                }
                if row.viewer != 0 {
                    return Err(invalid("invalid combat engagement refresh viewer for kind"));
                }
                if row.target > i32::MAX as u64 {
                    return Err(invalid("invalid combat engagement refresh local viewer"));
                }
                if mask & 1 != 0
                    && row.triggers != CombatEngagementRefreshRow::TRIGGER_RECORDED
                    && row.triggers
                        != (CombatEngagementRefreshRow::TRIGGER_RECORDED
                            | CombatEngagementRefreshRow::TRIGGER_CACHE_WRITE)
                {
                    return Err(invalid("invalid combat engagement refresh triggers for kind"));
                }
            }
            _ => return Err(invalid("invalid combat engagement refresh kind")),
        }
        Ok(())
    }
);

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct NavalCombatDetailsRow {
    pub combat: u64,
    pub province: u32,
    pub day: i32,
    pub duration: i32,
    pub progress: i64,
    pub sides: [NavalCombatSideDetails; 2],
    pub custom_sea: Option<Vec<u8>>,
    pub custom_sea_error: u8,
}
typed_codec!(NavalCombatDetailsRow, 64, |row| row.combat as u128,
 |key| Self { combat: key as u64, ..Default::default() },
 { 0 => (province): U32, 1 => (day): I32, 2 => (duration): I32, 3 => (progress): I64, 4 => (sides): Opaque, 5 => (custom_sea): Opaque, 6 => (custom_sea_error): U8 }, |row, mask| {
    if mask & (1_u64 << 5) != 0 && row.custom_sea.as_ref().is_some_and(|sea| sea.len() % 2 != 0) { return Err(invalid("odd custom sea i16 bytes")); }
    if mask & (1_u64 << 6) != 0 && row.custom_sea_error > 1 { return Err(invalid("custom sea capture status conflicts with values")); }
    if mask & ((1_u64 << 5) | (1_u64 << 6)) == ((1_u64 << 5) | (1_u64 << 6)) && (row.custom_sea.is_some() == (row.custom_sea_error != 0)) { return Err(invalid("custom sea capture status conflicts with values")); }
    Ok(())
 });

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct NavalCombatAirBaseWingHandlesRow {
    pub base: u64,
    pub wings: Vec<u64>,
}
typed_codec!(NavalCombatAirBaseWingHandlesRow, 64, |row| row.base as u128,
 |key| Self { base: key as u64, ..Default::default() },
 { 0 => (wings): U64List }, |_row| Ok(()));

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct NavalCombatShipRow {
    pub combat: u64,
    pub side: u8,
    pub battle_slot: u32,
    pub ship: u64,
    pub owner: u32,
    pub state: u32,
    pub member_source: u8,
    pub group_index: u32,
    pub member_index: u32,
    pub convoy: u64,
    pub subunit_index: i32,
    pub formation_type: i32,
    pub build_cost_ic: i64,
    pub cached_strength_ratio: i64,
    pub pride: u8,
    pub is_convoy: u8,
    pub name: Vec<u8>,
    pub type_name: Vec<u8>,
    pub sprite: Vec<u8>,
    pub sunk_by: Vec<u8>,
    pub variant: u64,
    pub arrival_hours: i32,
    pub received_criticals: i32,
    pub evacuation_state: i32,
    pub detection_state: i32,
    pub escape_progress: i64,
    pub escape_speed_base: i64,
    pub last_target: NavalCombatLastTarget,
    pub received_damage: [i64; 6],
    pub live_ship: u8,
    pub live_convoy: u8,
    pub strength: i64,
    pub organisation: i64,
    pub base_organisation: i64,
    pub maximum_hit_points: i64,
    pub formation_flags: u64,
    pub weapon_context: NavalShipWeaponContext,
    pub damage_entries: Vec<NavalCombatDamage>,
    pub air_hits: [Vec<NavalCombatAirHit>; 2],
    pub naval_hits: Vec<NavalCombatHit>,
}
typed_codec!(NavalCombatShipRow, 97, |row| (row.combat as u128) << 33 | (row.side as u128) << 32 | row.battle_slot as u128,
 |key| Self { combat: (key >> 33) as u64, side: ((key >> 32) & 1) as u8, battle_slot: key as u32, ..Default::default() },
 { 0 => (ship): U64, 1 => (owner): U32, 2 => (state): U32, 3 => (member_source): U8, 4 => (group_index): U32, 5 => (member_index): U32, 6 => (convoy): U64, 7 => (subunit_index): I32, 8 => (formation_type): I32, 9 => (build_cost_ic): I64, 10 => (cached_strength_ratio): I64, 11 => (pride): U8, 12 => (is_convoy): U8, 13 => (name): Bytes, 14 => (type_name): Bytes, 15 => (sprite): Bytes, 16 => (sunk_by): Bytes, 17 => (variant): U64, 18 => (arrival_hours): I32, 19 => (received_criticals): I32, 20 => (evacuation_state): I32, 21 => (detection_state): I32, 22 => (escape_progress): I64, 23 => (escape_speed_base): I64, 24 => (last_target): Opaque, 25 => (received_damage): Opaque, 26 => (live_ship): U8, 27 => (live_convoy): U8, 28 => (strength): I64, 29 => (organisation): I64, 30 => (base_organisation): I64, 31 => (maximum_hit_points): I64, 32 => (formation_flags): U64, 33 => (weapon_context): Opaque, 34 => (damage_entries): Opaque, 35 => (air_hits): Opaque, 36 => (naval_hits): Opaque }, |row| { let _ = row; if row.side > 1 { return Err(invalid("invalid combat side")); } Ok(()) });

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct NavalCombatResultDetailsRow {
    pub result: u64,
    pub sides: [NavalResultSideDetails; 2],
}
typed_codec!(NavalCombatResultDetailsRow, 64, |row| row.result as u128,
 |key| Self { result: key as u64, ..Default::default() },
 { 0 => (sides): Opaque }, |row| { let _ = row; Ok(()) });

opaque_value!(LandCombatTacticInputs);
impl OpaqueValue for LandBorderWarInputs {}
opaque_value!(LandDivisionContext);
opaque_value!(NavalCombatLastTarget);
opaque_value!(NavalShipWeaponContext);
impl OpaqueValue for LandCombatExileInputs {}
impl OpaqueValue for LandDivisionWidthTerm {}
impl OpaqueValue for NavalCombatDamage {}
impl OpaqueValue for NavalCombatHit {}
impl OpaqueValue for LandCombatSideDetails {}
impl OpaqueValue for LandCombatSideInputs {}
impl OpaqueValue for NavalCombatSideDetails {}
impl OpaqueValue for NavalResultSideDetails {}
impl OpaqueValue for NavalCombatAirHit {}

replay_rows::structure!(LandCombatSideDetails {
    committed: Vec<u64>, reserves: Vec<u64>, tactic_id: i32, tactic_kind: u8,
    tactic_counter_id: u32, tactic_token: Vec<u8>, air_counts: Vec<i32>,
    anti_air_attack: RetiredKept<i64>, air_kills: u32, damage: [i64; 2],
    ground_damage: RetiredNested<[i64; 2]>, prevented_damage: RetiredKept<[i64; 2]>,
    organisation_loss_sum: i64, organisation_loss_count: u32, commander: u64,
    commander_skill: i32, commander_category: i32, commander_country: u32,
    commander_experience: RetiredNested<i64>, commander_name_token: Vec<u8>,
    commander_description_token: RetiredNested<Vec<u8>>, commander_formation: u64,
    presentation: CombatCommanderPresentation, traits: Vec<LandCombatCommanderTrait>,
    timed_traits: RetiredNested<Vec<LandCombatCommanderTimedTrait>>,
    learning_traits: RetiredNested<Vec<LandCombatCommanderLearningTrait>>,
});

#[cfg(test)]
mod combat_engagement_refresh_tests {
    use super::*;

    #[test]
    fn rejects_malformed_combat_engagement_refresh_rows_on_decode() {
        for bad in [
            CombatEngagementRefreshRow {
                kind: CombatEngagementRefreshRow::LAND_SIDE,
                target: 0,
                side: 0,
                viewer: 0,
                triggers: CombatEngagementRefreshRow::TRIGGER_RECORDED,
            },
            CombatEngagementRefreshRow {
                kind: CombatEngagementRefreshRow::NAVAL_SIDE,
                target: 0,
                side: 1,
                viewer: 0,
                triggers: CombatEngagementRefreshRow::TRIGGER_UNITS,
            },
            CombatEngagementRefreshRow {
                kind: CombatEngagementRefreshRow::LAND_SIDE,
                target: 7,
                side: 0,
                viewer: i32::MAX as u32 + 1,
                triggers: CombatEngagementRefreshRow::TRIGGER_RECORDED,
            },
            CombatEngagementRefreshRow {
                kind: CombatEngagementRefreshRow::LOCAL_ALL_SIDES,
                target: i32::MAX as u64 + 1,
                side: 0,
                viewer: 0,
                triggers: CombatEngagementRefreshRow::TRIGGER_RECORDED,
            },
            CombatEngagementRefreshRow {
                kind: CombatEngagementRefreshRow::LOCAL_ALL_SIDES,
                target: 0,
                side: 0,
                viewer: 1,
                triggers: CombatEngagementRefreshRow::TRIGGER_RECORDED,
            },
            CombatEngagementRefreshRow {
                kind: CombatEngagementRefreshRow::LOCAL_ALL_SIDES,
                target: 0,
                side: 0,
                viewer: 0,
                triggers: CombatEngagementRefreshRow::TRIGGER_UNITS,
            },
            CombatEngagementRefreshRow {
                kind: CombatEngagementRefreshRow::CONTROLLER_TARGET,
                target: 0,
                side: 0,
                viewer: 0,
                triggers: CombatEngagementRefreshRow::TRIGGER_RECORDED,
            },
            CombatEngagementRefreshRow {
                kind: CombatEngagementRefreshRow::CONTROLLER_TARGET,
                target: i32::MAX as u64 + 1,
                side: 0,
                viewer: 0,
                triggers: CombatEngagementRefreshRow::TRIGGER_RECORDED,
            },
            CombatEngagementRefreshRow {
                kind: CombatEngagementRefreshRow::CONTROLLER_TARGET,
                target: 7,
                side: 0,
                viewer: 1,
                triggers: CombatEngagementRefreshRow::TRIGGER_RECORDED,
            },
            CombatEngagementRefreshRow {
                kind: CombatEngagementRefreshRow::CONTROLLER_TARGET,
                target: 7,
                side: 0,
                viewer: 0,
                triggers: CombatEngagementRefreshRow::TRIGGER_UNITS,
            },
            CombatEngagementRefreshRow {
                kind: CombatEngagementRefreshRow::LOCAL_ALL_SIDES,
                target: 0,
                side: 0,
                viewer: 0,
                triggers: CombatEngagementRefreshRow::TRIGGER_CACHE_WRITE,
            },
            CombatEngagementRefreshRow {
                kind: CombatEngagementRefreshRow::LOCAL_ALL_SIDES,
                target: 0,
                side: 0,
                viewer: 0,
                triggers: CombatEngagementRefreshRow::TRIGGER_RECORDED
                    | CombatEngagementRefreshRow::TRIGGER_UNITS
                    | CombatEngagementRefreshRow::TRIGGER_CACHE_WRITE,
            },
            CombatEngagementRefreshRow {
                kind: CombatEngagementRefreshRow::LAND_SIDE,
                target: 7,
                side: 0,
                viewer: 0,
                triggers: CombatEngagementRefreshRow::TRIGGER_RECORDED
                    | CombatEngagementRefreshRow::TRIGGER_CACHE_WRITE,
            },
            CombatEngagementRefreshRow {
                kind: CombatEngagementRefreshRow::CONTROLLER_TARGET,
                target: 7,
                side: 0,
                viewer: 0,
                triggers: CombatEngagementRefreshRow::TRIGGER_RECORDED
                    | CombatEngagementRefreshRow::TRIGGER_CACHE_WRITE,
            },
        ] {
            assert!(bad.check_selected_fields(1).is_err(), "{bad:?}");
        }
        for good in [
            CombatEngagementRefreshRow {
                kind: CombatEngagementRefreshRow::LOCAL_ALL_SIDES,
                target: 0,
                side: 0,
                viewer: 0,
                triggers: CombatEngagementRefreshRow::TRIGGER_RECORDED,
            },
            CombatEngagementRefreshRow {
                kind: CombatEngagementRefreshRow::LOCAL_ALL_SIDES,
                target: 7,
                side: 0,
                viewer: 0,
                triggers: CombatEngagementRefreshRow::TRIGGER_RECORDED
                    | CombatEngagementRefreshRow::TRIGGER_CACHE_WRITE,
            },
        ] {
            assert!(good.check_selected_fields(1).is_ok(), "{good:?}");
        }
    }
}
