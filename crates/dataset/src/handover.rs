use widget_core::model::{CodecError, Reader, Writer};

use crate::stream::{Dark, Reading};
use crate::stream_out::Light;

pub const SHOWN: u8 = 0;
pub const SERIES: u8 = 1;
pub const HISTORY: u8 = 2;
pub const LOG: u8 = 3;
pub const OWN: u8 = 8;

const SHIFT: u32 = 120;
pub const LOW: u128 = (1 << SHIFT) - 1;

pub fn key(part: u8, low: u128) -> u128 {
    assert!(low <= LOW, "a handed-over record's key {low:#x} is wider than the 120 bits a part holds");
    (u128::from(part) << SHIFT) | low
}

pub fn part(key: u128) -> u8 {
    (key >> SHIFT) as u8
}

pub fn low(key: u128) -> u128 {
    key & LOW
}

pub fn of(records: &[(u128, Vec<u8>)], part: u8) -> impl Iterator<Item = (u128, &[u8])> + '_ {
    records.iter().filter(move |(key, _)| self::part(*key) == part).map(|(key, bytes)| (low(*key), bytes.as_slice()))
}

pub fn claimed(records: &[(u128, Vec<u8>)], parts: &[u8]) -> Result<(), String> {
    match records.iter().find(|(key, _)| !parts.contains(&part(*key))) {
        Some((key, _)) => Err(format!("a handed-over record belongs to part {} of the state, which this fold does not keep", part(*key))),
        None => Ok(()),
    }
}

pub fn read<T>(what: &str, bytes: &[u8], f: impl FnOnce(&mut Reader<'_>) -> Result<T, CodecError>) -> Result<T, String> {
    let mut r = Reader::new(bytes);
    let value = f(&mut r).map_err(|why| format!("the handed-over {what} does not read: {why}"))?;
    if r.is_done() { Ok(value) } else { Err(format!("the handed-over {what} has bytes past its end")) }
}

pub fn bytes(f: impl FnOnce(&mut Writer)) -> Vec<u8> {
    let mut w = Writer::default();
    f(&mut w);
    w.bytes
}

pub trait StateKey: Sized + Copy {
    fn put(self, w: &mut Writer);
    fn take(r: &mut Reader<'_>) -> Result<Self, CodecError>;
}

impl StateKey for u8 {
    fn put(self, w: &mut Writer) {
        w.u8(self);
    }

    fn take(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        r.u8()
    }
}

impl StateKey for u32 {
    fn put(self, w: &mut Writer) {
        w.u64(u64::from(self));
    }

    fn take(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)
    }
}

impl StateKey for u64 {
    fn put(self, w: &mut Writer) {
        w.u64(self);
    }

    fn take(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        r.u64()
    }
}

impl StateKey for u128 {
    fn put(self, w: &mut Writer) {
        w.uv(self);
    }

    fn take(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        r.uv()
    }
}

impl StateKey for i32 {
    fn put(self, w: &mut Writer) {
        w.i64(i64::from(self));
    }

    fn take(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)
    }
}

impl StateKey for i64 {
    fn put(self, w: &mut Writer) {
        w.i64(self);
    }

    fn take(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        r.i64()
    }
}

macro_rules! tuple_key {
    ($($name:ident $at:tt),+) => {
        impl<$($name: StateKey),+> StateKey for ($($name,)+) {
            fn put(self, w: &mut Writer) {
                $(self.$at.put(w);)+
            }

            fn take(r: &mut Reader<'_>) -> Result<Self, CodecError> {
                Ok(($($name::take(r)?,)+))
            }
        }
    };
}

tuple_key!(A 0, B 1);
tuple_key!(A 0, B 1, C 2);
tuple_key!(A 0, B 1, C 2, D 3);
tuple_key!(A 0, B 1, C 2, D 3, E 4);

pub fn light(w: &mut Writer, light: &Light) {
    match light {
        Light::Never => w.u8(0),
        Light::Lit => w.u8(1),
        Light::Dark(dark) => {
            w.u8(if matches!(dark, Dark::Gap(_)) { 2 } else { 3 });
            w.str(dark.reason());
        }
    }
}

pub fn light_of(r: &mut Reader<'_>) -> Result<Light, CodecError> {
    Ok(match r.u8()? {
        0 => Light::Never,
        1 => Light::Lit,
        2 => Light::Dark(Dark::Gap(r.str()?)),
        3 => Light::Dark(Dark::Blind(r.str()?)),
        tag => return Err(CodecError::BadTag(tag)),
    })
}

pub fn reading(w: &mut Writer, reading: &Reading) {
    match reading {
        Reading::Value(value) => {
            w.u8(0);
            w.i64(*value);
        }
        Reading::AtLeast(value, why) => {
            w.u8(1);
            w.i64(*value);
            w.str(why);
        }
        Reading::Missing(why) => {
            w.u8(2);
            w.str(why);
        }
    }
}

pub fn reading_of(r: &mut Reader<'_>) -> Result<Reading, CodecError> {
    Ok(match r.u8()? {
        0 => Reading::Value(r.i64()?),
        1 => Reading::AtLeast(r.i64()?, r.str()?),
        2 => Reading::Missing(r.str()?),
        tag => return Err(CodecError::BadTag(tag)),
    })
}
