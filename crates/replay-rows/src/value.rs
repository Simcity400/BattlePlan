
use std::io;

use crate::codec::{Decoder, invalid_static as invalid};
use crate::display::Step;
use engine_allocation as allocation;

pub trait Value: Sized {
    const MINIMUM_ENCODED_BYTES: usize;
    #[cfg(feature = "test-support")]
    const STRUCT_FIELDS: usize = 0;
    const HAS_STEPS: bool = false;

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

impl<T: Value> Value for crate::rows::Recorded<T> {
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

macro_rules! integer {
    ($($ty:ty),+ $(,)?) => {
        $(impl Value for $ty {
            fn heap_bytes(&self) -> usize { 0 }
            const MINIMUM_ENCODED_BYTES: usize = size_of::<Self>();

            fn encoded_bytes(&self) -> io::Result<usize> { Ok(size_of::<Self>()) }
            fn encoded_many_bytes(values: &[Self]) -> io::Result<usize> { allocation::mul(values.len(), size_of::<Self>()) }
            fn try_clone(&self) -> io::Result<Self> { Ok(*self) }
            fn try_clone_many(values: &[Self]) -> io::Result<Vec<Self>> { allocation::copy_vec(values) }
            fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
                output.extend_from_slice(&self.to_le_bytes());
                Ok(())
            }

            fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
                Ok(Self::from_le_bytes(
                    input.take(size_of::<Self>())?.try_into().unwrap(),
                ))
            }
        })+
    };
}

integer!(i8, u16, i16, u32, i32, u64);

impl Value for i64 {
    fn heap_bytes(&self) -> usize {
        0
    }
    const MINIMUM_ENCODED_BYTES: usize = 8;

    fn encoded_bytes(&self) -> io::Result<usize> {
        Ok(8)
    }
    fn encoded_many_bytes(values: &[Self]) -> io::Result<usize> {
        allocation::mul(values.len(), 8)
    }
    fn try_clone(&self) -> io::Result<Self> {
        Ok(*self)
    }
    fn try_clone_many(values: &[Self]) -> io::Result<Vec<Self>> {
        allocation::copy_vec(values)
    }
    fn encode_reserved(&self, output: &mut Vec<u8>) -> io::Result<()> {
        output.extend_from_slice(&self.to_le_bytes());
        Ok(())
    }
    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        Ok(Self::from_le_bytes(input.take(8)?.try_into().unwrap()))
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
        self.iter().try_fold(4, |size, value| {
            allocation::add(size, Value::recorded_bytes(value)?)
        })
    }
    const MINIMUM_ENCODED_BYTES: usize = 4;
    fn encoded_bytes(&self) -> io::Result<usize> {
        allocation::add(4, T::encoded_many_bytes(self)?)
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
        output.extend_from_slice(&count.to_le_bytes());
        T::encode_many(self, output)
    }

    fn decode(input: &mut Decoder<'_>) -> io::Result<Self> {
        let count = input.u32()? as usize;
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
        None::<$crate::display::Step>
    };
    ($step:path) => {
        Some::<$crate::display::Step>($step)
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

pub fn round_field<T: Value>(value: &mut T, step: Option<Step>) {
    match step {
        Some(step) => value.round_to(step),
        None if T::HAS_STEPS => value.round_display(),
        None => {}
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

#[macro_export]
#[doc(hidden)]
macro_rules! value_struct {
    ($ty:ty { $($field:ident $(@ $step:path)? : $field_ty:ty),* $(,)? } $(appended $record:ident { $($appended:ident $(@ $appended_step:path)? : $appended_ty:ty),* $(,)? })?) => {
        $crate::checkpoint::values::structure!($ty { $($field: $field_ty,)* $($($appended: $appended_ty,)*)? });
        impl $crate::value::Value for $ty {
            #[cfg(any(test, feature = "test-support"))]
            const STRUCT_FIELDS: usize = [$(stringify!($field)),*].len()
                $(+ [$(stringify!($appended)),*].len())?;
            const MINIMUM_ENCODED_BYTES: usize = 0_usize
                $(.saturating_add(<$field_ty as $crate::value::Value>::MINIMUM_ENCODED_BYTES))*;
            const HAS_STEPS: bool = $crate::value::any(&[
                $($crate::value::display_step!($($step)?).is_some()
                    || <$field_ty as $crate::value::Value>::HAS_STEPS,)*
                $($($crate::value::display_step!($($appended_step)?).is_some()
                    || <$appended_ty as $crate::value::Value>::HAS_STEPS,)*)?
            ]);

            fn heap_bytes(&self) -> usize {
                0 $(+ <$field_ty as $crate::value::Value>::heap_bytes(&self.$field))*
                $($(+ <$appended_ty as $crate::value::Value>::heap_bytes(&self.$appended))*)?
            }
            fn round_display(&mut self) {
                $($crate::value::round_field(&mut self.$field, $crate::value::display_step!($($step)?));)*
                $($($crate::value::round_field(&mut self.$appended, $crate::value::display_step!($($appended_step)?));)*)?
            }
            fn recorded_bytes(&self) -> std::io::Result<usize> {
                let size = 0;
                $(let size = $crate::__allocation::add(size, <$field_ty as $crate::value::Value>::recorded_bytes(&self.$field)?)?;)*
                $($(let size = $crate::__allocation::add(size, <$appended_ty as $crate::value::Value>::recorded_bytes(&self.$appended)?)?;)*)?
                Ok(size)
            }
            fn encoded_bytes(&self) -> std::io::Result<usize> {
                let size = 0;
                $(let size = $crate::__allocation::add(size, <$field_ty as $crate::value::Value>::encoded_bytes(&self.$field)?)?;)*
                $($(let size = $crate::__allocation::add(size, <$appended_ty as $crate::value::Value>::encoded_bytes(&self.$appended)?)?;)*)?
                Ok(size)
            }
            fn try_clone(&self) -> std::io::Result<Self> {
                Ok(Self { $($field: <$field_ty as $crate::value::Value>::try_clone(&self.$field)?,)*
                    $($($appended: <$appended_ty as $crate::value::Value>::try_clone(&self.$appended)?,)*)? })
            }
            fn encode_reserved(&self, output: &mut Vec<u8>) -> std::io::Result<()> {
                $($crate::value::encode_field::<$field_ty>(&self.$field, $crate::value::display_step!($($step)?), output)?;)*
                $($($crate::value::encode_field::<$appended_ty>(&self.$appended, $crate::value::display_step!($($appended_step)?), output)?;)*)?
                Ok(())
            }

            fn decode(input: &mut $crate::codec::Decoder<'_>) -> std::io::Result<Self> {
                Ok(Self {
                    $($field: {
                        let value = <$field_ty as $crate::value::Value>::decode(input)?;
                        $crate::value::from_stored(value, $crate::value::display_step!($($step)?))?
                    },)*
                    $($($appended: {
                        let value = <$appended_ty as $crate::value::Value>::decode(input)?;
                        $crate::value::from_stored(value, $crate::value::display_step!($($appended_step)?))?
                    },)*)?
                })
            }
            fn visit_field_gaps(&self, visit: &mut dyn FnMut(&'static str)) {
                $(<$field_ty as $crate::value::Value>::visit_field_gaps(&self.$field, visit);)*
                $($(if matches!(self.$appended, $crate::rows::Recorded::NotRecorded) {
                    visit(concat!(stringify!($record), ".", stringify!($appended)));
                } else {
                    <$appended_ty as $crate::value::Value>::visit_field_gaps(&self.$appended, visit);
                })*)?
            }
        }
    };
}

pub use crate::value_struct;
