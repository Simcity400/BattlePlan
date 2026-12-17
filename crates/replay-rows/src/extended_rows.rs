use super::*;
use crate::value::value_struct;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct NameOperands {
    pub kind: i32,
    pub order: i32,
    pub ordered: u8,
    pub programmatic: u8,
    pub custom: Vec<u8>,
    pub group: Vec<u8>,
}
crate::checkpoint::values::structure!(NameOperands {
    kind: i32,
    order: i32,
    ordered: u8,
    programmatic: u8,
    custom: Vec<u8>,
    group: Vec<u8>
});
impl crate::value::Value for NameOperands {
    #[cfg(any(test, feature = "test-support"))]
    const STRUCT_FIELDS: usize = 6;
    const MINIMUM_ENCODED_BYTES: usize = 1;

    fn heap_bytes(&self) -> usize {
        crate::value::Value::heap_bytes(&self.custom) + crate::value::Value::heap_bytes(&self.group)
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        let mut size = 1;
        if self.kind != 0 { size += crate::codec::zigzag_i32_len(self.kind); }
        if self.order != 0 { size += crate::codec::zigzag_i32_len(self.order); }
        if self.ordered > 1 { size += 1; }
        if self.programmatic > 1 { size += 1; }
        if !self.custom.is_empty() {
            size = engine_allocation::add(size, crate::codec::compact_bytes_len(&self.custom)?)?;
        }
        if !self.group.is_empty() {
            size = engine_allocation::add(size, crate::codec::compact_bytes_len(&self.group)?)?;
        }
        Ok(size)
    }

    fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            kind: self.kind,
            order: self.order,
            ordered: self.ordered,
            programmatic: self.programmatic,
            custom: crate::value::Value::try_clone(&self.custom)?,
            group: crate::value::Value::try_clone(&self.group)?,
        })
    }

    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        let ord_bits = match self.ordered { 0 => 0_u8, 1 => 1_u8, _ => 2_u8 };
        let prog_bits = match self.programmatic { 0 => 0_u8, 1 => 1_u8, _ => 2_u8 };
        let flags = ord_bits
            | (prog_bits << 2)
            | (u8::from(self.kind != 0) << 4)
            | (u8::from(self.order != 0) << 5)
            | (u8::from(!self.custom.is_empty()) << 6)
            | (u8::from(!self.group.is_empty()) << 7);
        output.push(flags);
        if self.kind != 0 { crate::codec::put_zigzag_i32(output, self.kind); }
        if self.order != 0 { crate::codec::put_zigzag_i32(output, self.order); }
        if self.ordered > 1 { output.push(self.ordered); }
        if self.programmatic > 1 { output.push(self.programmatic); }
        if !self.custom.is_empty() {
            crate::codec::put_compact_bytes(output, &self.custom)?;
        }
        if !self.group.is_empty() {
            crate::codec::put_compact_bytes(output, &self.group)?;
        }
        Ok(())
    }

    fn decode(input: &mut crate::codec::Decoder<'_>) -> io::Result<Self> {
        let flags = input.u8()?;
        if (flags & 3 == 3) || ((flags >> 2) & 3 == 3) {
            return Err(crate::codec::invalid_static("invalid name operands flags"));
        }
        let kind = if flags & 16 != 0 {
            let value = input.zigzag_i32()?;
            if value == 0 { return Err(crate::codec::invalid_static("noncanonical zero name kind")); }
            value
        } else {
            0
        };
        let order = if flags & 32 != 0 {
            let value = input.zigzag_i32()?;
            if value == 0 { return Err(crate::codec::invalid_static("noncanonical zero name order")); }
            value
        } else {
            0
        };
        let ordered = match flags & 3 {
            0 => 0,
            1 => 1,
            2 => {
                let value = input.u8()?;
                if value <= 1 { return Err(crate::codec::invalid_static("noncanonical name ordered")); }
                value
            }
            _ => unreachable!(),
        };
        let programmatic = match (flags >> 2) & 3 {
            0 => 0,
            1 => 1,
            2 => {
                let value = input.u8()?;
                if value <= 1 { return Err(crate::codec::invalid_static("noncanonical name programmatic")); }
                value
            }
            _ => unreachable!(),
        };
        let custom = if flags & 64 != 0 {
            let bytes = input.compact_bytes()?;
            if bytes.is_empty() { return Err(crate::codec::invalid_static("noncanonical empty custom name")); }
            bytes
        } else {
            Vec::new()
        };
        let group = if flags & 128 != 0 {
            let bytes = input.compact_bytes()?;
            if bytes.is_empty() { return Err(crate::codec::invalid_static("noncanonical empty group name")); }
            bytes
        } else {
            Vec::new()
        };
        Ok(Self { kind, order, ordered, programmatic, custom, group })
    }
}
opaque_value!(Option<NameOperands>);

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct ConstructionRise {
    pub hour: i32,
    pub count: u32,
}
value_struct!(ConstructionRise { hour: i32, count: u32 });
impl OpaqueValue for ConstructionRise {}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct LandEquipmentLoss {
    pub variant: u64,
    pub amount_raw: i64,
}
crate::checkpoint::values::structure!(LandEquipmentLoss {
    variant: u64,
    amount_raw: i64
});
impl crate::value::Value for LandEquipmentLoss {
    #[cfg(any(test, feature = "test-support"))]
    const STRUCT_FIELDS: usize = 2;
    const MINIMUM_ENCODED_BYTES: usize = 3;

    fn heap_bytes(&self) -> usize {
        0
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        Ok(crate::codec::handle_u64_len(self.variant) + crate::codec::zigzag_i64_len(self.amount_raw))
    }

    fn try_clone(&self) -> io::Result<Self> {
        Ok(self.clone())
    }

    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        crate::codec::put_handle_u64(output, self.variant);
        crate::codec::put_zigzag_i64(output, self.amount_raw);
        Ok(())
    }

    fn decode(input: &mut crate::codec::Decoder<'_>) -> io::Result<Self> {
        Ok(Self {
            variant: input.handle_u64()?,
            amount_raw: input.zigzag_i64()?,
        })
    }
}
impl OpaqueValue for LandEquipmentLoss {}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum OutputPurpose {
    #[default]
    Unknown = 0,
    New = 1,
    Converted = 2,
    Refit = 3,
}

impl OutputPurpose {
    pub const fn raw(self) -> u8 {
        self as u8
    }

    pub fn from_raw(raw: u8) -> Option<Self> {
        Some(match raw {
            0 => Self::Unknown,
            1 => Self::New,
            2 => Self::Converted,
            3 => Self::Refit,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum ConversionSource {
    #[default]
    Design = 0,
    NoStock = 1,
    Unverified = 2,
    Unreadable = 3,
}

impl ConversionSource {
    pub const NO_STOCK: &'static str = "No equipment in stock to convert from";
    pub const UNVERIFIED: &'static str = "The conversion source's layout is not verified on this game build";
    pub const UNREADABLE: &'static str = "The line's conversion source could not be read";

    pub const fn raw(self) -> u8 {
        self as u8
    }

    pub fn from_raw(raw: u8) -> Option<Self> {
        Some(match raw {
            0 => Self::Design,
            1 => Self::NoStock,
            2 => Self::Unverified,
            3 => Self::Unreadable,
            _ => return None,
        })
    }

    pub fn refusal(self) -> Option<&'static str> {
        match self {
            Self::Design | Self::NoStock => None,
            Self::Unverified => Some(Self::UNVERIFIED),
            Self::Unreadable => Some(Self::UNREADABLE),
        }
    }
}

#[path = "extended_rows/packet_hour.rs"]
mod packet_hour;
pub use packet_hour::*;

opaque_value!(Option<Vec<u8>>);
opaque_value!(Option<Vec<u32>>);
opaque_value!(Option<std::sync::Arc<Vec<u32>>>);
opaque_value!(Option<Vec<Vec<u32>>>);
opaque_value!(Option<Vec<u64>>);
opaque_value!(Vec<i64>);
opaque_value!(Vec<i32>);
opaque_value!(Option<Option<i32>>);
opaque_value!(Option<i16>);

opaque_value!(Option<bool>);
opaque_value!(Option<[i64; 7]>);
opaque_value!(Option<Vec<Option<i32>>>);
opaque_value!(Option<[Option<bool>; 2]>);
opaque_value!(std::sync::Arc<Vec<u64>>);
opaque_value!(Option<[i64; 2]>);
opaque_value!(Option<Option<i64>>);
opaque_value!(Option<Vec<Option<i64>>>);
opaque_value!(Option<[u64; 2]>);
opaque_value!(Option<Vec<i16>>);
opaque_value!(Option<[Option<i64>; 5]>);
opaque_value!(Option<[u64; 3]>);
opaque_value!([u8; 3]);
opaque_value!([u8; 2]);
opaque_value!([Vec<u8>; 2]);
opaque_value!(Option<[i64; 3]>);
opaque_value!([i64; 2]);
opaque_value!([i64; 3]);
opaque_value!([i64; 4]);
opaque_value!([i64; 5]);
opaque_value!(RetiredKept<[i64; 2]>);
opaque_value!(RetiredKept<[i64; 4]>);
opaque_value!(RetiredKept<[i64; 5]>);
opaque_value!([i64; 6]);
opaque_value!([[i64; 6]; 6]);
opaque_value!([u32; 2]);
opaque_value!([u32; 4]);
opaque_value!(Option<[i64; 5]>);
opaque_value!(Option<[Option<i64>; 10]>);
opaque_value!(Option<[u8; 2]>);
opaque_value!(Option<[Option<i64>; 4]>);
opaque_value!(Vec<Vec<u32>>);
opaque_value!(Option<[u8; 3]>);
opaque_value!([i64; 7]);
opaque_value!([u8; 4]);
opaque_value!(Vec<[i32; 2]>);
opaque_value!(Option<Option<u32>>);
opaque_value!(Option<Vec<Vec<u8>>>);
opaque_value!(Option<std::sync::Arc<[Vec<u64>; 5]>>);
opaque_value!(Option<u8>);
opaque_value!(Option<[Option<i64>; 2]>);
opaque_value!(Option<[Option<i64>; 1]>);

#[cfg(any(test, feature = "test-support"))]
pub fn round_trip<T: RowCodec + std::fmt::Debug + PartialEq>(row: &T) -> usize {
    let mut bytes = Vec::new();
    encode_row(row, 0, &mut bytes).unwrap();
    let mut input = Decoder::new(&bytes);
    assert_eq!(&decode_row::<T>(0, &mut input).unwrap(), row);
    input.finish().unwrap();
    bytes.len()
}
