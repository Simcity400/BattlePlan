
use std::io;

use crate::kit::codec::{Decoder, invalid_static as invalid};
use crate::kit::display::Step;
use engine_allocation as allocation;

pub trait Value: Sized {
    const MINIMUM_ENCODED_BYTES: usize;
    #[cfg(any(test, feature = "test-support"))]
    const STRUCT_FIELDS: usize = 0;
    const HAS_STEPS: bool = false;
    const HAS_COMPACT_ZERO: bool = false;

    fn is_compact_zero(&self) -> bool {
        false
    }
    fn compact_zero() -> Self {
        unreachable!("compact_zero called when HAS_COMPACT_ZERO is false")
    }

    fn round_display(&mut self) {}
    fn round_to(&mut self, _step: Step) {}
    fn to_units(&self, _step: Step) -> io::Result<Self> {
        Err(invalid("value takes no display step"))
    }
    fn from_units(self, _step: Step) -> io::Result<Self> {
        Err(invalid("value takes no display step"))
    }

    fn encoded_bytes(&self) -> io::Result<usize>;
    fn recorded_bytes(&self) -> io::Result<usize> {
        Value::encoded_bytes(self)
    }
    fn encoded_many_bytes(values: &[Self]) -> io::Result<usize> {
        values.iter().try_fold(0, |size, value| {
            allocation::add(size, Value::encoded_bytes(value)?)
        })
    }
    fn try_clone(&self) -> io::Result<Self>;
    fn try_clone_many(values: &[Self]) -> io::Result<Vec<Self>> {
        let mut owned = allocation::vec(values.len())?;
        for value in values {
            owned.push(Value::try_clone(value)?);
        }
        Ok(owned)
    }
    fn heap_bytes(&self) -> usize;
    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()>;
    fn encode(&self, output: &mut Vec<u8>) -> io::Result<()> {
        allocation::reserve(output, Value::encoded_bytes(self)?)?;
        self.encode_reserved(output)
    }
    fn decode(input: &mut Decoder<'_>) -> io::Result<Self>;
    fn not_recorded() -> io::Result<Self> {
        Err(invalid("uncatalogued absent nested field"))
    }
    fn visit_field_gaps(&self, _visit: &mut dyn FnMut(&'static str)) {}

    fn encode_many(values: &[Self], output: &mut Vec<u8>) -> io::Result<()> {
        for value in values {
            value.encode_reserved(output)?;
        }
        Ok(())
    }

    fn decode_many(count: usize, input: &mut Decoder<'_>) -> io::Result<Vec<Self>> {
        check_count(count, Self::MINIMUM_ENCODED_BYTES, input.remaining())?;
        let mut values = allocation::vec(count)?;
        for _ in 0..count {
            values.push(Self::decode(input)?);
        }
        Ok(values)
    }
}

impl<T: Value> Value for std::sync::Arc<T> {
    const MINIMUM_ENCODED_BYTES: usize = T::MINIMUM_ENCODED_BYTES;
    const HAS_COMPACT_ZERO: bool = T::HAS_COMPACT_ZERO;
    fn is_compact_zero(&self) -> bool {
        (**self).is_compact_zero()
    }
    fn compact_zero() -> Self {
        Self::new(T::compact_zero())
    }
    fn encoded_bytes(&self) -> io::Result<usize> {
        if T::HAS_STEPS {
            return Err(invalid("shared nested operands must be unstepped"));
        }
        (**self).encoded_bytes()
    }
    fn recorded_bytes(&self) -> io::Result<usize> {
        (**self).recorded_bytes()
    }
    fn try_clone(&self) -> io::Result<Self> {
        Ok(Self::clone(self))
    }
    fn heap_bytes(&self) -> usize {
        size_of::<T>() + (**self).heap_bytes()
    }
    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        if T::HAS_STEPS {
            return Err(invalid("shared nested operands must be unstepped"));
        }
        (**self).encode_reserved(output)
    }
    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        if T::HAS_STEPS {
            return Err(invalid("shared nested operands must be unstepped"));
        }
        Ok(Self::new(T::decode(input)?))
    }
    fn visit_field_gaps(&self, visit: &mut dyn FnMut(&'static str)) {
        (**self).visit_field_gaps(visit);
    }
}

impl<T: Value> Value for crate::kit::rows::Recorded<T> {
    fn heap_bytes(&self) -> usize {
        match self {
            Self::Value(value) => Value::heap_bytes(value),
            Self::NotRecorded => 0,
        }
    }
    fn recorded_bytes(&self) -> io::Result<usize> {
        match self {
            Self::Value(value) => Value::recorded_bytes(value),
            Self::NotRecorded => Ok(0),
        }
    }
    const MINIMUM_ENCODED_BYTES: usize = T::MINIMUM_ENCODED_BYTES;
    const HAS_STEPS: bool = T::HAS_STEPS;
    fn round_display(&mut self) {
        if let Self::Value(value) = self {
            value.round_display();
        }
    }
    fn round_to(&mut self, step: Step) {
        if let Self::Value(value) = self {
            value.round_to(step);
        }
    }
    fn to_units(&self, step: Step) -> io::Result<Self> {
        match self {
            Self::Value(value) => value.to_units(step).map(Self::Value),
            Self::NotRecorded => Ok(Self::NotRecorded),
        }
    }
    fn from_units(self, step: Step) -> io::Result<Self> {
        match self {
            Self::Value(value) => value.from_units(step).map(Self::Value),
            Self::NotRecorded => Ok(Self::NotRecorded),
        }
    }
    fn encoded_bytes(&self) -> io::Result<usize> {
        match self {
            Self::Value(value) => Value::encoded_bytes(value),
            Self::NotRecorded => Err(invalid("nested field not recorded")),
        }
    }
    fn try_clone(&self) -> io::Result<Self> {
        match self {
            Self::Value(value) => value.try_clone().map(Self::Value),
            Self::NotRecorded => Ok(Self::NotRecorded),
        }
    }
    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        match self {
            Self::Value(value) => value.encode_reserved(output),
            Self::NotRecorded => Err(invalid("nested field not recorded")),
        }
    }
    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        T::decode(input).map(Self::Value)
    }
    fn not_recorded() -> io::Result<Self> {
        Ok(Self::NotRecorded)
    }
    fn visit_field_gaps(&self, visit: &mut dyn FnMut(&'static str)) {
        if let Self::Value(value) = self {
            value.visit_field_gaps(visit);
        }
    }
}

pub trait EncodeValue {
    fn encoded_bytes(&self) -> io::Result<usize>;
    fn recorded_bytes(&self) -> io::Result<usize>;
    fn encode_value(&self, output: &mut Vec<u8>) -> io::Result<()>;
    fn encode_value_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        self.encode_value(output)
    }
}

impl<T: Value> EncodeValue for T {
    fn encoded_bytes(&self) -> io::Result<usize> {
        Value::encoded_bytes(self)
    }
    fn recorded_bytes(&self) -> io::Result<usize> {
        Value::recorded_bytes(self)
    }
    fn encode_value(&self, output: &mut Vec<u8>) -> io::Result<()> {
        self.encode(output)
    }
    fn encode_value_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        self.encode_reserved(output)
    }
}

fn check_count(count: usize, minimum_item_bytes: usize, remaining: usize) -> io::Result<()> {
    if count != 0 && (minimum_item_bytes == 0 || count > remaining / minimum_item_bytes) {
        return Err(invalid(
            "nested collection length exceeds remaining payload",
        ));
    }
    Ok(())
}

impl Value for i8 {
    fn heap_bytes(&self) -> usize { 0 }
    const MINIMUM_ENCODED_BYTES: usize = 1;
    const HAS_COMPACT_ZERO: bool = true;
    fn is_compact_zero(&self) -> bool { *self == 0 }
    fn compact_zero() -> Self { 0 }

    fn encoded_bytes(&self) -> io::Result<usize> { Ok(1) }
    fn encoded_many_bytes(values: &[Self]) -> io::Result<usize> { Ok(values.len()) }
    fn try_clone(&self) -> io::Result<Self> { Ok(*self) }
    fn try_clone_many(values: &[Self]) -> io::Result<Vec<Self>> { allocation::copy_vec(values) }
    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        output.push(*self as u8);
        Ok(())
    }
    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        Ok(input.u8()? as i8)
    }
}

impl Value for u16 {
    fn heap_bytes(&self) -> usize { 0 }
    const MINIMUM_ENCODED_BYTES: usize = 1;
    const HAS_COMPACT_ZERO: bool = true;
    fn is_compact_zero(&self) -> bool { *self == 0 }
    fn compact_zero() -> Self { 0 }

    fn encoded_bytes(&self) -> io::Result<usize> { Ok(crate::kit::codec::varint_u32_len(u32::from(*self))) }
    fn try_clone(&self) -> io::Result<Self> { Ok(*self) }
    fn try_clone_many(values: &[Self]) -> io::Result<Vec<Self>> { allocation::copy_vec(values) }
    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        crate::kit::codec::put_varint_u32(output, u32::from(*self));
        Ok(())
    }
    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        Self::try_from(input.varint_u32()?).map_err(|_| invalid("u16 varint out of range"))
    }
}

impl Value for i16 {
    fn heap_bytes(&self) -> usize { 0 }
    const MINIMUM_ENCODED_BYTES: usize = 1;
    const HAS_COMPACT_ZERO: bool = true;
    fn is_compact_zero(&self) -> bool { *self == 0 }
    fn compact_zero() -> Self { 0 }

    fn encoded_bytes(&self) -> io::Result<usize> { Ok(crate::kit::codec::zigzag_i32_len(i32::from(*self))) }
    fn try_clone(&self) -> io::Result<Self> { Ok(*self) }
    fn try_clone_many(values: &[Self]) -> io::Result<Vec<Self>> { allocation::copy_vec(values) }
    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        crate::kit::codec::put_zigzag_i32(output, i32::from(*self));
        Ok(())
    }
    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        Self::try_from(input.zigzag_i32()?).map_err(|_| invalid("i16 zigzag out of range"))
    }
}

impl Value for u32 {
    fn heap_bytes(&self) -> usize { 0 }
    const MINIMUM_ENCODED_BYTES: usize = 1;
    const HAS_COMPACT_ZERO: bool = true;
    fn is_compact_zero(&self) -> bool { *self == 0 }
    fn compact_zero() -> Self { 0 }

    fn encoded_bytes(&self) -> io::Result<usize> { Ok(crate::kit::codec::varint_u32_len(*self)) }
    fn try_clone(&self) -> io::Result<Self> { Ok(*self) }
    fn try_clone_many(values: &[Self]) -> io::Result<Vec<Self>> { allocation::copy_vec(values) }
    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        crate::kit::codec::put_varint_u32(output, *self);
        Ok(())
    }
    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        input.varint_u32()
    }
}

impl Value for i32 {
    fn heap_bytes(&self) -> usize { 0 }
    const MINIMUM_ENCODED_BYTES: usize = 1;
    const HAS_COMPACT_ZERO: bool = true;
    fn is_compact_zero(&self) -> bool { *self == 0 }
    fn compact_zero() -> Self { 0 }

    fn encoded_bytes(&self) -> io::Result<usize> { Ok(crate::kit::codec::zigzag_i32_len(*self)) }
    fn try_clone(&self) -> io::Result<Self> { Ok(*self) }
    fn try_clone_many(values: &[Self]) -> io::Result<Vec<Self>> { allocation::copy_vec(values) }
    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        crate::kit::codec::put_zigzag_i32(output, *self);
        Ok(())
    }
    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        input.zigzag_i32()
    }
}

impl Value for u64 {
    fn heap_bytes(&self) -> usize { 0 }
    const MINIMUM_ENCODED_BYTES: usize = 2;
    const HAS_COMPACT_ZERO: bool = true;
    fn is_compact_zero(&self) -> bool { *self == 0 }
    fn compact_zero() -> Self { 0 }

    fn encoded_bytes(&self) -> io::Result<usize> { Ok(crate::kit::codec::handle_u64_len(*self)) }
    fn try_clone(&self) -> io::Result<Self> { Ok(*self) }
    fn try_clone_many(values: &[Self]) -> io::Result<Vec<Self>> { allocation::copy_vec(values) }
    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        crate::kit::codec::put_handle_u64(output, *self);
        Ok(())
    }
    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        input.handle_u64()
    }
}

impl Value for i64 {
    fn heap_bytes(&self) -> usize {
        0
    }
    const MINIMUM_ENCODED_BYTES: usize = 1;
    const HAS_COMPACT_ZERO: bool = true;
    fn is_compact_zero(&self) -> bool {
        *self == 0
    }
    fn compact_zero() -> Self {
        0
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        Ok(crate::kit::codec::zigzag_i64_len(*self))
    }
    fn try_clone(&self) -> io::Result<Self> {
        Ok(*self)
    }
    fn try_clone_many(values: &[Self]) -> io::Result<Vec<Self>> {
        allocation::copy_vec(values)
    }
    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        crate::kit::codec::put_zigzag_i64(output, *self);
        Ok(())
    }
    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        input.zigzag_i64()
    }
    fn round_to(&mut self, step: Step) {
        *self = step.round(*self);
    }
    fn to_units(&self, step: Step) -> io::Result<Self> {
        Ok(step.units(*self))
    }
    fn from_units(self, step: Step) -> io::Result<Self> {
        step.value(self)
    }
}

impl Value for u8 {
    fn heap_bytes(&self) -> usize {
        0
    }
    const MINIMUM_ENCODED_BYTES: usize = 1;
    const HAS_COMPACT_ZERO: bool = true;
    fn is_compact_zero(&self) -> bool {
        *self == 0
    }
    fn compact_zero() -> Self {
        0
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        Ok(1)
    }
    fn encoded_many_bytes(values: &[Self]) -> io::Result<usize> {
        Ok(values.len())
    }
    fn try_clone(&self) -> io::Result<Self> {
        Ok(*self)
    }
    fn try_clone_many(values: &[Self]) -> io::Result<Vec<Self>> {
        allocation::copy_vec(values)
    }
    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        output.push(*self);
        Ok(())
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        input.u8()
    }

    fn encode_many(values: &[Self], output: &mut Vec<u8>) -> io::Result<()> {
        output.extend_from_slice(values);
        Ok(())
    }

    fn decode_many(count: usize, input: &mut Decoder<'_>) -> io::Result<Vec<Self>> {
        let bytes = input.take(count)?;
        let mut values = allocation::vec(count)?;
        values.extend_from_slice(bytes);
        Ok(values)
    }
}

impl Value for bool {
    fn heap_bytes(&self) -> usize {
        0
    }
    const MINIMUM_ENCODED_BYTES: usize = 1;
    const HAS_COMPACT_ZERO: bool = true;
    fn is_compact_zero(&self) -> bool {
        !*self
    }
    fn compact_zero() -> Self {
        false
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        Ok(1)
    }
    fn encoded_many_bytes(values: &[Self]) -> io::Result<usize> {
        Ok(values.len())
    }
    fn try_clone(&self) -> io::Result<Self> {
        Ok(*self)
    }
    fn try_clone_many(values: &[Self]) -> io::Result<Vec<Self>> {
        allocation::copy_vec(values)
    }
    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        output.push(u8::from(*self));
        Ok(())
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        input.bool()
    }
}

impl<T: Value> Value for Option<T> {
    fn heap_bytes(&self) -> usize {
        self.as_ref().map_or(0, Value::heap_bytes)
    }
    fn recorded_bytes(&self) -> io::Result<usize> {
        allocation::add(1, self.as_ref().map_or(Ok(0), Value::recorded_bytes)?)
    }
    const MINIMUM_ENCODED_BYTES: usize = 1;
    const HAS_COMPACT_ZERO: bool = true;
    fn is_compact_zero(&self) -> bool {
        self.is_none()
    }
    fn compact_zero() -> Self {
        None
    }
    fn encoded_bytes(&self) -> io::Result<usize> {
        allocation::add(
            1,
            match self {
                Some(value) => Value::encoded_bytes(value)?,
                None => 0,
            },
        )
    }
    fn try_clone(&self) -> io::Result<Self> {
        self.as_ref().map(Value::try_clone).transpose()
    }
    const HAS_STEPS: bool = T::HAS_STEPS;
    fn round_display(&mut self) {
        if let Some(value) = self {
            value.round_display();
        }
    }
    fn round_to(&mut self, step: Step) {
        if let Some(value) = self {
            value.round_to(step);
        }
    }
    fn to_units(&self, step: Step) -> io::Result<Self> {
        self.as_ref().map(|value| value.to_units(step)).transpose()
    }
    fn from_units(self, step: Step) -> io::Result<Self> {
        self.map(|value| value.from_units(step)).transpose()
    }
    fn visit_field_gaps(&self, visit: &mut dyn FnMut(&'static str)) {
        if let Some(value) = self {
            value.visit_field_gaps(visit);
        }
    }
    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        match self {
            None => output.push(0),
            Some(value) => {
                output.push(1);
                value.encode_reserved(output)?;
            }
        }
        Ok(())
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        match input.u8()? {
            0 => Ok(None),
            1 => T::decode(input).map(Some),
            _ => Err(invalid("invalid nested option tag")),
        }
    }
}

impl<T: Value> Value for Vec<T> {
    fn heap_bytes(&self) -> usize {
        self.capacity() * size_of::<T>() + self.iter().map(Value::heap_bytes).sum::<usize>()
    }
    fn recorded_bytes(&self) -> io::Result<usize> {
        let count = u32::try_from(self.len())
            .map_err(|_| invalid("nested collection count exceeds u32"))?;
        self.iter().try_fold(crate::kit::codec::varint_u32_len(count), |size, value| {
            allocation::add(size, Value::recorded_bytes(value)?)
        })
    }
    const MINIMUM_ENCODED_BYTES: usize = 1;
    const HAS_COMPACT_ZERO: bool = true;
    fn is_compact_zero(&self) -> bool {
        self.is_empty()
    }
    fn compact_zero() -> Self {
        Vec::new()
    }
    fn encoded_bytes(&self) -> io::Result<usize> {
        let count = u32::try_from(self.len())
            .map_err(|_| invalid("nested collection count exceeds u32"))?;
        allocation::add(crate::kit::codec::varint_u32_len(count), T::encoded_many_bytes(self)?)
    }
    fn try_clone(&self) -> io::Result<Self> {
        T::try_clone_many(self)
    }
    const HAS_STEPS: bool = T::HAS_STEPS;
    fn round_display(&mut self) {
        if T::HAS_STEPS {
            for value in self {
                value.round_display();
            }
        }
    }
    fn round_to(&mut self, step: Step) {
        for (index, value) in self.iter_mut().enumerate() {
            if step.applies(index) {
                value.round_to(step.whole());
            }
        }
    }
    fn to_units(&self, step: Step) -> io::Result<Self> {
        let mut values = allocation::vec(self.len())?;
        for (index, value) in self.iter().enumerate() {
            values.push(if step.applies(index) {
                value.to_units(step.whole())?
            } else {
                value.try_clone()?
            });
        }
        Ok(values)
    }
    fn from_units(mut self, step: Step) -> io::Result<Self> {
        for (index, value) in self.iter_mut().enumerate() {
            if step.applies(index) {
                *value = value.try_clone()?.from_units(step.whole())?;
            }
        }
        Ok(self)
    }
    fn visit_field_gaps(&self, visit: &mut dyn FnMut(&'static str)) {
        for value in self {
            value.visit_field_gaps(visit);
        }
    }
    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        let count = u32::try_from(self.len())
            .map_err(|_| invalid("nested collection count exceeds u32"))?;
        if count != 0 && T::MINIMUM_ENCODED_BYTES == 0 {
            return Err(invalid(
                "nonempty nested collection has zero-width elements",
            ));
        }
        crate::kit::codec::put_varint_u32(output, count);
        T::encode_many(self, output)
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        let count = input.varint_u32()? as usize;
        T::decode_many(count, input)
    }
}

impl<T: Value, const N: usize> Value for [T; N] {
    fn heap_bytes(&self) -> usize {
        self.iter().map(Value::heap_bytes).sum()
    }
    fn recorded_bytes(&self) -> io::Result<usize> {
        self.iter().try_fold(0, |size, value| {
            allocation::add(size, Value::recorded_bytes(value)?)
        })
    }
    fn visit_field_gaps(&self, visit: &mut dyn FnMut(&'static str)) {
        for value in self {
            value.visit_field_gaps(visit);
        }
    }
    const MINIMUM_ENCODED_BYTES: usize = T::MINIMUM_ENCODED_BYTES.saturating_mul(N);
    const HAS_STEPS: bool = T::HAS_STEPS;
    const HAS_COMPACT_ZERO: bool = T::HAS_COMPACT_ZERO;
    fn is_compact_zero(&self) -> bool {
        T::HAS_COMPACT_ZERO && self.iter().all(Value::is_compact_zero)
    }
    fn compact_zero() -> Self {
        std::array::from_fn(|_| T::compact_zero())
    }
    fn round_display(&mut self) {
        if T::HAS_STEPS {
            for value in self {
                value.round_display();
            }
        }
    }
    fn round_to(&mut self, step: Step) {
        for (index, value) in self.iter_mut().enumerate() {
            if step.applies(index) {
                value.round_to(step.whole());
            }
        }
    }
    fn to_units(&self, step: Step) -> io::Result<Self> {
        let mut units = self.try_clone()?;
        for (index, (unit, value)) in units.iter_mut().zip(self).enumerate() {
            if step.applies(index) {
                *unit = value.to_units(step.whole())?;
            }
        }
        Ok(units)
    }
    fn from_units(mut self, step: Step) -> io::Result<Self> {
        for (index, value) in self.iter_mut().enumerate() {
            if step.applies(index) {
                *value = value.try_clone()?.from_units(step.whole())?;
            }
        }
        Ok(self)
    }

    fn encoded_bytes(&self) -> io::Result<usize> {
        T::encoded_many_bytes(self)
    }
    fn try_clone(&self) -> io::Result<Self> {
        let mut values = std::array::from_fn::<_, N, _>(|_| None);
        for (target, value) in values.iter_mut().zip(self) {
            *target = Some(Value::try_clone(value)?);
        }
        Ok(values.map(|value| value.expect("all array elements cloned")))
    }
    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        T::encode_many(self, output)
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        if Self::MINIMUM_ENCODED_BYTES > input.remaining() {
            return Err(invalid("nested array exceeds remaining payload"));
        }
        let mut values = std::array::from_fn::<_, N, _>(|_| None);
        for value in &mut values {
            *value = Some(T::decode(input)?);
        }
        Ok(values.map(|value| value.expect("all array elements initialized")))
    }
}

#[macro_export]
#[doc(hidden)]
macro_rules! display_step {
    () => {
        None::<$crate::kit::display::Step>
    };
    ($step:path) => {
        Some::<$crate::kit::display::Step>($step)
    };
}

pub use crate::display_step;

pub const fn any(flags: &[bool]) -> bool {
    let mut index = 0;
    while index < flags.len() {
        if flags[index] {
            return true;
        }
        index += 1;
    }
    false
}

pub const fn all(flags: &[bool]) -> bool {
    let mut index = 0;
    while index < flags.len() {
        if !flags[index] {
            return false;
        }
        index += 1;
    }
    true
}

pub fn round_field<T: Value>(value: &mut T, step: Option<Step>) {
    match step {
        Some(step) => value.round_to(step),
        None if T::HAS_STEPS => value.round_display(),
        None => {}
    }
}

pub fn field_is_compact_zero<T: Value>(value: &T, step: Option<Step>) -> bool {
    if !T::HAS_COMPACT_ZERO {
        return false;
    }
    match step {
        Some(step) => value.to_units(step).is_ok_and(|units| units.is_compact_zero()),
        None => value.is_compact_zero(),
    }
}

pub fn field_encoded_bytes<T: Value>(value: &T, step: Option<Step>) -> io::Result<usize> {
    match step {
        Some(step) => value.to_units(step)?.encoded_bytes(),
        None => value.encoded_bytes(),
    }
}

pub fn encode_field<T: Value>(
    value: &T,
    step: Option<Step>,
    output: &mut Vec<u8>,
) -> io::Result<()> {
    match step {
        Some(step) => value.to_units(step)?.encode_reserved(output),
        None => value.encode_reserved(output),
    }
}

pub fn from_stored<T: Value>(value: T, step: Option<Step>) -> io::Result<T> {
    match step {
        Some(step) => value.from_units(step),
        _ => Ok(value),
    }
}

#[inline]
pub fn varint_u128_len(mut value: u128) -> usize {
    let mut len = 1;
    while value >= 0x80 {
        value >>= 7;
        len += 1;
    }
    len
}

#[macro_export]
#[doc(hidden)]
macro_rules! value_struct {
    ($ty:ty { $($field:ident $(@ $step:path)? : $field_ty:ty),* $(,)? } $(appended $record:ident { $($appended:ident $(@ $appended_step:path)? : $appended_ty:ty),* $(,)? })?) => {
        $crate::kit::checkpoint::values::structure!($ty { $($field: $field_ty,)* $($($appended: $appended_ty,)*)? });
        impl $crate::kit::value::Value for $ty {
            #[cfg(any(test, feature = "test-support"))]
            const STRUCT_FIELDS: usize = [$(stringify!($field)),*].len()
                $(+ [$(stringify!($appended)),*].len())?;
            const MINIMUM_ENCODED_BYTES: usize = 1;
            const HAS_STEPS: bool = $crate::kit::value::any(&[
                $($crate::kit::value::display_step!($($step)?).is_some()
                    || <$field_ty as $crate::kit::value::Value>::HAS_STEPS,)*
                $($($crate::kit::value::display_step!($($appended_step)?).is_some()
                    || <$appended_ty as $crate::kit::value::Value>::HAS_STEPS,)*)?
            ]);
            const HAS_COMPACT_ZERO: bool = $crate::kit::value::all(&[
                $(<$field_ty as $crate::kit::value::Value>::HAS_COMPACT_ZERO,)*
                $($(<$appended_ty as $crate::kit::value::Value>::HAS_COMPACT_ZERO,)*)?
            ]);

            fn is_compact_zero(&self) -> bool {
                Self::HAS_COMPACT_ZERO
                    $(&& $crate::kit::value::field_is_compact_zero::<$field_ty>(&self.$field, $crate::kit::value::display_step!($($step)?)))*
                    $($(&& $crate::kit::value::field_is_compact_zero::<$appended_ty>(&self.$appended, $crate::kit::value::display_step!($($appended_step)?)))*)?
            }

            fn compact_zero() -> Self {
                Self {
                    $($field: <$field_ty as $crate::kit::value::Value>::compact_zero(),)*
                    $($($appended: <$appended_ty as $crate::kit::value::Value>::compact_zero(),)*)?
                }
            }

            fn heap_bytes(&self) -> usize {
                0 $(+ <$field_ty as $crate::kit::value::Value>::heap_bytes(&self.$field))*
                $($(+ <$appended_ty as $crate::kit::value::Value>::heap_bytes(&self.$appended))*)?
            }
            fn round_display(&mut self) {
                $($crate::kit::value::round_field(&mut self.$field, $crate::kit::value::display_step!($($step)?));)*
                $($($crate::kit::value::round_field(&mut self.$appended, $crate::kit::value::display_step!($($appended_step)?));)*)?
            }
            fn recorded_bytes(&self) -> std::io::Result<usize> {
                let mut mask: u128 = 0;
                let mut bit: u32 = 0;
                let mut size: usize = 0;
                $(
                    if !$crate::kit::value::field_is_compact_zero::<$field_ty>(&self.$field, $crate::kit::value::display_step!($($step)?)) {
                        mask |= 1_u128 << bit;
                        size = $crate::kit::__allocation::add(size, <$field_ty as $crate::kit::value::Value>::recorded_bytes(&self.$field)?)?;
                    }
                    bit += 1;
                )*
                $($(
                    if !$crate::kit::value::field_is_compact_zero::<$appended_ty>(&self.$appended, $crate::kit::value::display_step!($($appended_step)?)) {
                        mask |= 1_u128 << bit;
                        size = $crate::kit::__allocation::add(size, <$appended_ty as $crate::kit::value::Value>::recorded_bytes(&self.$appended)?)?;
                    }
                    bit += 1;
                )*)?
                let _ = bit;
                $crate::kit::__allocation::add($crate::kit::value::varint_u128_len(mask), size)
            }
            fn encoded_bytes(&self) -> std::io::Result<usize> {
                let mut mask: u128 = 0;
                let mut bit: u32 = 0;
                let mut size: usize = 0;
                $(
                    if !$crate::kit::value::field_is_compact_zero::<$field_ty>(&self.$field, $crate::kit::value::display_step!($($step)?)) {
                        mask |= 1_u128 << bit;
                        size = $crate::kit::__allocation::add(size, $crate::kit::value::field_encoded_bytes::<$field_ty>(&self.$field, $crate::kit::value::display_step!($($step)?))?)?;
                    }
                    bit += 1;
                )*
                $($(
                    if !$crate::kit::value::field_is_compact_zero::<$appended_ty>(&self.$appended, $crate::kit::value::display_step!($($appended_step)?)) {
                        mask |= 1_u128 << bit;
                        size = $crate::kit::__allocation::add(size, $crate::kit::value::field_encoded_bytes::<$appended_ty>(&self.$appended, $crate::kit::value::display_step!($($appended_step)?))?)?;
                    }
                    bit += 1;
                )*)?
                let _ = bit;
                $crate::kit::__allocation::add($crate::kit::value::varint_u128_len(mask), size)
            }
            fn try_clone(&self) -> std::io::Result<Self> {
                Ok(Self { $($field: <$field_ty as $crate::kit::value::Value>::try_clone(&self.$field)?,)*
                    $($($appended: <$appended_ty as $crate::kit::value::Value>::try_clone(&self.$appended)?,)*)? })
            }
            fn encode_reserved(&self, output: &mut Vec<u8>) -> std::io::Result<()> {
                let mut mask: u128 = 0;
                let mut bit: u32 = 0;
                $(
                    if !$crate::kit::value::field_is_compact_zero::<$field_ty>(&self.$field, $crate::kit::value::display_step!($($step)?)) {
                        mask |= 1_u128 << bit;
                    }
                    bit += 1;
                )*
                $($(
                    if !$crate::kit::value::field_is_compact_zero::<$appended_ty>(&self.$appended, $crate::kit::value::display_step!($($appended_step)?)) {
                        mask |= 1_u128 << bit;
                    }
                    bit += 1;
                )*)?
                let _ = bit;
                $crate::kit::codec::put_varint(output, mask);
                let mut bit: u32 = 0;
                $(
                    if (mask & (1_u128 << bit)) != 0 {
                        $crate::kit::value::encode_field::<$field_ty>(&self.$field, $crate::kit::value::display_step!($($step)?), output)?;
                    }
                    bit += 1;
                )*
                $($(
                    if (mask & (1_u128 << bit)) != 0 {
                        $crate::kit::value::encode_field::<$appended_ty>(&self.$appended, $crate::kit::value::display_step!($($appended_step)?), output)?;
                    }
                    bit += 1;
                )*)?
                let _ = bit;
                Ok(())
            }

            fn decode(input: &mut $crate::kit::codec::Decoder<'_>) -> std::io::Result<Self> {
                let mask = input.varint()?;
                let mut bit: u32 = 0;
                let out = Self {
                    $($field: {
                        let present = (mask & (1_u128 << bit)) != 0;
                        bit += 1;
                        if present {
                            let value = <$field_ty as $crate::kit::value::Value>::decode(input)?;
                            let value = $crate::kit::value::from_stored(value, $crate::kit::value::display_step!($($step)?))?;
                            if $crate::kit::value::field_is_compact_zero::<$field_ty>(&value, $crate::kit::value::display_step!($($step)?)) {
                                return Err($crate::kit::codec::invalid_static("non-canonical zero field in compact struct"));
                            }
                            value
                        } else if <$field_ty as $crate::kit::value::Value>::HAS_COMPACT_ZERO {
                            <$field_ty as $crate::kit::value::Value>::compact_zero()
                        } else {
                            return Err($crate::kit::codec::invalid_static("missing required field in compact struct"));
                        }
                    },)*
                    $($($appended: {
                        let present = (mask & (1_u128 << bit)) != 0;
                        bit += 1;
                        if present {
                            let value = <$appended_ty as $crate::kit::value::Value>::decode(input)?;
                            let value = $crate::kit::value::from_stored(value, $crate::kit::value::display_step!($($appended_step)?))?;
                            if $crate::kit::value::field_is_compact_zero::<$appended_ty>(&value, $crate::kit::value::display_step!($($appended_step)?)) {
                                return Err($crate::kit::codec::invalid_static("non-canonical zero field in compact struct"));
                            }
                            value
                        } else if <$appended_ty as $crate::kit::value::Value>::HAS_COMPACT_ZERO {
                            <$appended_ty as $crate::kit::value::Value>::compact_zero()
                        } else {
                            return Err($crate::kit::codec::invalid_static("missing required field in compact struct"));
                        }
                    },)*)?
                };
                if bit < 128 && (mask >> bit) != 0 {
                    return Err($crate::kit::codec::invalid_static("unknown field bits in compact struct"));
                }
                Ok(out)
            }
            fn visit_field_gaps(&self, visit: &mut dyn FnMut(&'static str)) {
                $(<$field_ty as $crate::kit::value::Value>::visit_field_gaps(&self.$field, visit);)*
                $($(if matches!(self.$appended, $crate::kit::rows::Recorded::NotRecorded) {
                    visit(concat!(stringify!($record), ".", stringify!($appended)));
                } else {
                    <$appended_ty as $crate::kit::value::Value>::visit_field_gaps(&self.$appended, visit);
                })*)?
            }
        }
    };
}

pub use crate::value_struct;

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq, Eq)]
    struct Reading {
        name: Vec<u8>,
        flags: [bool; 2],
        raw: i64,
        samples: Vec<Option<[i16; 2]>>,
    }

    value_struct!(Reading {
        name: Vec<u8>,
        flags: [bool; 2],
        raw: i64,
        samples: Vec<Option<[i16; 2]>>,
    });

    #[test]
    fn primitive_values_round_trip_compact_bytes() {
        fn check<T: Value + std::fmt::Debug + PartialEq>(value: T, expected: &[u8]) {
            let mut bytes = Vec::new();
            value.encode(&mut bytes).unwrap();
            assert_eq!(bytes, expected);
            assert!(bytes.len() >= T::MINIMUM_ENCODED_BYTES);
            assert_eq!(bytes.len(), value.encoded_bytes().unwrap());
            let mut input = Decoder::new(&bytes);
            assert_eq!(T::decode(&mut input).unwrap(), value);
            input.finish().unwrap();
        }
        check(false, &[0]);
        check(true, &[1]);
        check(u8::MAX, &[0xff]);
        check(i8::MIN, &[0x80]);
        check(0_u16, &[0]);
        check(0xabcd_u16, &[0xcd, 0xd7, 0x02]);
        check(0_i16, &[0]);
        check(i16::MIN, &[0xff, 0xff, 0x03]);
        check(0_u32, &[0]);
        check(0x1234_abcd_u32, &[0xcd, 0xd7, 0xd2, 0x91, 0x01]);
        check(0_i32, &[0]);
        check(i32::MIN, &[0xff, 0xff, 0xff, 0xff, 0x0f]);
        check(0_u64, &[0, 0]);
        check(u64::MAX, &[0xff, 0xff, 0xff, 0xff, 0x0f, 0xff, 0xff, 0xff, 0xff, 0x0f]);
        check(0_i64, &[0]);
        check(i64::MIN, &[0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01]);
        check(i64::MAX, &[0xfe, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01]);
    }

    #[test]
    fn nested_structs_preserve_order_raw_bytes_and_optional_native_extrema() {
        let rows = vec![
            Reading {
                name: vec![0xff, 0, 0xc3, 0x28],
                flags: [true, false],
                raw: i64::MIN,
                samples: vec![None, Some([i16::MIN, i16::MAX]), None],
            },
            Reading {
                name: vec![0xff, 0, 0xc3, 0x28],
                flags: [false, true],
                raw: i64::MAX,
                samples: vec![Some([0, -1]), Some([0, -1])],
            },
            Reading {
                name: Vec::new(),
                flags: [false, false],
                raw: 0,
                samples: Vec::new(),
            },
        ];
        assert_eq!(Reading::MINIMUM_ENCODED_BYTES, 1);
        let mut encoded = vec![0xa5];
        let borrowed: &dyn EncodeValue = &rows;
        borrowed.encode_value(&mut encoded).unwrap();
        assert_eq!(&encoded[..2], &[0xa5, 3]);
        let payload_end = encoded.len();
        encoded.push(0x5a);
        let mut input = Decoder::new(&encoded[1..]);
        assert_eq!(Vec::<Reading>::decode(&mut input).unwrap(), rows);
        assert_eq!(input.u8().unwrap(), 0x5a);
        input.finish().unwrap();
        for end in 1..payload_end {
            assert!(Vec::<Reading>::decode(&mut Decoder::new(&encoded[1..end])).is_err());
        }
        let mut zero_bytes = Vec::new();
        rows[2].encode(&mut zero_bytes).unwrap();
        assert_eq!(zero_bytes, &[0]);
        assert!(Reading::decode(&mut Decoder::new(&[0x04, 0])).is_err());
        assert!(Reading::decode(&mut Decoder::new(&[0x10])).is_err());
    }

    #[test]
    fn hostile_counts_invalid_tags_and_partial_elements_are_rejected() {
        let excessive = [0xff_u8, 0xff, 0xff, 0xff, 0x0f];
        assert!(Vec::<u8>::decode(&mut Decoder::new(&excessive)).is_err());
        assert!(Vec::<Reading>::decode(&mut Decoder::new(&excessive)).is_err());
        assert!(
            Vec::<Vec<i64>>::decode(&mut Decoder::new(&[1, 0xff, 0xff, 0xff, 0xff, 0x0f]))
                .is_err()
        );
        assert!(
            Vec::<[i64; 2]>::decode(&mut Decoder::new(&[1, 0]))
                .is_err()
        );
        for tag in [2, 127, 255] {
            assert!(bool::decode(&mut Decoder::new(&[tag])).is_err());
            assert!(Option::<i64>::decode(&mut Decoder::new(&[tag])).is_err());
        }
        assert!(Option::<i64>::decode(&mut Decoder::new(&[1, 0x80])).is_err());
        assert!(<[Option<i64>; 2]>::decode(&mut Decoder::new(&[0, 2])).is_err());

        let mut input = Decoder::new(&[0, 0xff]);
        assert_eq!(Option::<u64>::decode(&mut input).unwrap(), None);
        assert_eq!(input.u8().unwrap(), 0xff);
        let mut bytes = Vec::new();
        Some(0_i64).encode(&mut bytes).unwrap();
        assert_eq!(bytes, [1, 0]);
    }

    #[test]
    fn empty_arrays_and_collections_remain_distinct_and_bounded() {
        let empty_array: [i64; 0] = [];
        let mut bytes = Vec::new();
        empty_array.encode(&mut bytes).unwrap();
        assert!(bytes.is_empty());
        assert_eq!(
            <[i64; 0]>::decode(&mut Decoder::new(&[])).unwrap(),
            [0_i64; 0]
        );

        Vec::<[u8; 0]>::new().encode(&mut bytes).unwrap();
        assert_eq!(bytes, [0]);
        assert!(
            Vec::<[u8; 0]>::decode(&mut Decoder::new(&bytes))
                .unwrap()
                .is_empty()
        );
        assert!(vec![[0_u8; 0]].encode(&mut Vec::new()).is_err());
        assert!(Vec::<[u8; 0]>::decode(&mut Decoder::new(&[1])).is_err());
    }
}

#[cfg(test)]
mod fleet_membership_tests {
    use super::*;
    use std::sync::Arc;
    #[test]
    fn immutable_memberships_share_payload_and_keep_repeats() {
        fn check<T: Value + PartialEq + std::fmt::Debug>(values: Arc<Vec<T>>)
        where
            Arc<Vec<T>>: Value,
        {
            let cloned = Value::try_clone(&values).unwrap();
            assert!(Arc::ptr_eq(&values, &cloned));
            let mut bytes = Vec::new();
            values.encode(&mut bytes).unwrap();
            assert_eq!(
                Arc::<Vec<T>>::decode(&mut Decoder::new(&bytes)).unwrap(),
                values
            );
        }
        check(Arc::new(vec![u64::MAX, 0, u64::MAX]));
        check(Arc::new(vec![2_u32, 2, 7]));
    }

    #[test]
    fn optional_fleet_membership_native_and_prepared_codecs_keep_absence_and_repeats() {
        use crate::kit::rows::{Kind, NativeValue, checkpoint::Native};
        type Membership = Option<Arc<Vec<u32>>>;
        for values in [None, Some(Arc::new(vec![])), Some(Arc::new(vec![2, 2, 7]))] {
            let cloned = NativeValue::try_clone(&values).unwrap();
            if let Some(values) = &values {
                assert!(Arc::ptr_eq(values, cloned.as_ref().unwrap()));
            } else {
                assert!(cloned.is_none());
            }
            let mut bytes = Vec::new();
            NativeValue::field(&values).encode(&mut bytes).unwrap();
            let mut input = Decoder::new(&bytes);
            let decoded = Membership::from_field(Kind::Opaque.decode(&mut input).unwrap()).unwrap();
            input.finish().unwrap();
            assert_eq!(decoded, values);

            let mut bytes = Vec::new();
            Native::encode(&values, &mut bytes).unwrap();
            let mut input = Decoder::new(&bytes);
            let decoded = <Membership as Native>::decode(Kind::Opaque, &mut input).unwrap();
            input.finish().unwrap();
            assert_eq!(decoded, values);
        }
    }

    #[test]
    fn sparse_i64_vec_round_trips_sparse_and_dense_fallback() {
        use crate::kit::codec::{MAX_SPARSE_I64_VEC_LEN, put_sparse_i64_vec, sparse_i64_vec_len};

        let sparse = vec![0, -5, 0, 0, 42, 0];
        let mut bytes = Vec::new();
        put_sparse_i64_vec(&mut bytes, &sparse).unwrap();
        assert_eq!(bytes.len(), sparse_i64_vec_len(&sparse).unwrap());
        let mut dec = Decoder::new(&bytes);
        assert_eq!(dec.sparse_i64_vec().unwrap(), sparse);
        dec.finish().unwrap();

        let mut huge = vec![0i64; MAX_SPARSE_I64_VEC_LEN + 2];
        huge[0] = 7;
        huge[MAX_SPARSE_I64_VEC_LEN + 1] = -9;
        let mut dense_bytes = Vec::new();
        put_sparse_i64_vec(&mut dense_bytes, &huge).unwrap();
        assert_eq!(dense_bytes.len(), sparse_i64_vec_len(&huge).unwrap());
        let mut dec = Decoder::new(&dense_bytes);
        let got = dec.sparse_i64_vec().unwrap();
        dec.finish().unwrap();
        assert_eq!(got.len(), huge.len());
        assert_eq!(got[0], 7);
        assert_eq!(got[MAX_SPARSE_I64_VEC_LEN + 1], -9);

        let mut bad = Vec::new();
        crate::kit::codec::put_varint_u32(&mut bad, (MAX_SPARSE_I64_VEC_LEN + 10) as u32);
        crate::kit::codec::put_varint_u32(&mut bad, 0);
        let mut dec = Decoder::new(&bad);
        assert!(dec.sparse_i64_vec().is_err());
    }
}
