use std::marker::PhantomData;

use serde::{Deserializer, Serializer, de};

pub trait Record: Sized {
    const BYTES: usize;

    fn put(&self, out: &mut Vec<u8>);

    fn take(bytes: &mut &[u8]) -> Self;

    fn put_all(records: &[Self]) -> Vec<u8> {
        let mut out = Vec::with_capacity(records.len() * Self::BYTES);
        for record in records {
            record.put(&mut out);
        }
        out
    }

    fn take_all(mut bytes: &[u8]) -> Vec<Self> {
        let mut records = Vec::with_capacity(bytes.len() / Self::BYTES);
        while !bytes.is_empty() {
            records.push(Self::take(&mut bytes));
        }
        records
    }
}

impl Record for u8 {
    const BYTES: usize = 1;

    fn put(&self, out: &mut Vec<u8>) {
        out.push(*self);
    }

    fn take(bytes: &mut &[u8]) -> Self {
        let byte = bytes[0];
        *bytes = &bytes[1..];
        byte
    }

    fn put_all(records: &[Self]) -> Vec<u8> {
        records.to_vec()
    }

    fn take_all(bytes: &[u8]) -> Vec<Self> {
        bytes.to_vec()
    }
}

macro_rules! numbers {
    ($($number:ty),*) => { $(
        impl Record for $number {
            const BYTES: usize = size_of::<$number>();

            fn put(&self, out: &mut Vec<u8>) {
                out.extend_from_slice(&self.to_le_bytes());
            }

            fn take(bytes: &mut &[u8]) -> Self {
                let (number, rest) = bytes.split_at(Self::BYTES);
                *bytes = rest;
                Self::from_le_bytes(number.try_into().expect("a number's own bytes"))
            }
        }
    )* };
}

numbers!(u32, f32);

impl<T: Record, const N: usize> Record for [T; N] {
    const BYTES: usize = N * T::BYTES;

    fn put(&self, out: &mut Vec<u8>) {
        for part in self {
            part.put(out);
        }
    }

    fn take(bytes: &mut &[u8]) -> Self {
        std::array::from_fn(|_| T::take(bytes))
    }
}

impl<A: Record, B: Record> Record for (A, B) {
    const BYTES: usize = A::BYTES + B::BYTES;

    fn put(&self, out: &mut Vec<u8>) {
        self.0.put(out);
        self.1.put(out);
    }

    fn take(bytes: &mut &[u8]) -> Self {
        let first = A::take(bytes);
        (first, B::take(bytes))
    }
}

pub fn serialize<S: Serializer, T: Record>(records: &[T], to: S) -> Result<S::Ok, S::Error> {
    to.serialize_bytes(&T::put_all(records))
}

pub fn deserialize<'de, D: Deserializer<'de>, T: Record>(from: D) -> Result<Vec<T>, D::Error> {
    struct Block<T>(PhantomData<T>);

    impl<T: Record> de::Visitor<'_> for Block<T> {
        type Value = Vec<T>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(formatter, "one block of records of {} bytes", T::BYTES)
        }

        fn visit_bytes<E: de::Error>(self, bytes: &[u8]) -> Result<Vec<T>, E> {
            if bytes.len().is_multiple_of(T::BYTES) { Ok(T::take_all(bytes)) } else { Err(E::custom("a block ends in the middle of a record")) }
        }
    }

    from.deserialize_bytes(Block(PhantomData))
}
