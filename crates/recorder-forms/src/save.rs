use std::collections::BTreeMap;
use std::io;
use std::sync::Arc;

use dataset::history::{Declared, Presence};
use dataset::stream::{Dark, Reading};
use dataset::stream_out::Light;
use dataset::stream_replay::SeriesReplay;
use widget_core::Codec;
use widget_core::model::{Cell, CodecError, Reader, RowKey, Writer};

use crate::chain::Row;

pub const VERSION: u8 = 29;

pub fn invalid(what: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.into())
}

pub fn codec(why: CodecError) -> io::Error {
    invalid(format!("the derived forms' saved state does not read: {why:?}"))
}

pub fn light(w: &mut Writer, light: &Light) {
    match light {
        Light::Never => w.u8(0),
        Light::Lit => w.u8(1),
        Light::Dark(Dark::Gap(why)) => {
            w.u8(2);
            w.str(why);
        }
        Light::Dark(Dark::Blind(why)) => {
            w.u8(3);
            w.str(why);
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

fn reading(w: &mut Writer, reading: &Reading) {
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

fn reading_of(r: &mut Reader<'_>) -> Result<Reading, CodecError> {
    Ok(match r.u8()? {
        0 => Reading::Value(r.i64()?),
        1 => Reading::AtLeast(r.i64()?, r.str()?),
        2 => Reading::Missing(r.str()?),
        tag => return Err(CodecError::BadTag(tag)),
    })
}

pub fn hour(w: &mut Writer, hour: i32) {
    w.i64(i64::from(hour));
}

pub fn hour_of(r: &mut Reader<'_>) -> Result<i32, CodecError> {
    i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)
}

pub fn series(w: &mut Writer, replay: &SeriesReplay, held: &Light) {
    light(w, held);
    w.opt(&replay.absent().cloned(), |w, absent| w.str(absent));
    w.usize(replay.lines.len());
    for (&key, (value, at)) in &replay.lines {
        w.u64(key);
        reading(w, value);
        hour(w, *at);
    }
}

pub fn series_of(r: &mut Reader<'_>) -> Result<(SeriesReplay, Light), CodecError> {
    let held = light_of(r)?;
    let absent: Option<Arc<str>> = r.opt(Reader::str)?;
    let mut lines = BTreeMap::new();
    for _ in 0..r.usize()? {
        let key = r.u64()?;
        let value = reading_of(r)?;
        lines.insert(key, (value, hour_of(r)?));
    }
    let dark = match &held {
        Light::Dark(dark) => Some(dark.clone()),
        Light::Never | Light::Lit => None,
    };
    Ok((SeriesReplay::resume_with(lines, dark, absent), held))
}

pub fn declared(w: &mut Writer, declared: &Declared) {
    light(w, &declared.light);
    w.usize(declared.open.len());
    for (&key, presence) in &declared.open {
        w.u64(key);
        w.u64(presence.lane);
        w.i64(presence.id);
        w.u8(u8::from(presence.began));
    }
}

pub fn declared_of(r: &mut Reader<'_>) -> Result<Declared, CodecError> {
    let light = light_of(r)?;
    let mut open = BTreeMap::new();
    for _ in 0..r.usize()? {
        let key = r.u64()?;
        open.insert(key, Presence { lane: r.u64()?, id: r.i64()?, began: r.u8()? != 0 });
    }
    Ok(Declared { light, open })
}

pub fn chain(w: &mut Writer, columns: &[Option<u32>], rows: &[Row]) {
    w.list(columns, |w, column| w.opt(column, |w, id| w.u64(u64::from(*id))));
    w.list(rows, |w, row| {
        w.str(row.key.as_str());
        w.uv(row.id);
        w.u64(row.rank);
    });
}

pub fn chain_of(r: &mut Reader<'_>) -> Result<(Vec<Option<u32>>, Vec<Row>), CodecError> {
    let id = |r: &mut Reader<'_>| u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber);
    let columns = r.list(|r| r.opt(id))?;
    let rows = r.list(|r| Ok(Row { key: RowKey::new(r.str()?), id: r.uv()?, rank: r.u64()? }))?;
    Ok((columns, rows))
}

pub fn cells(w: &mut Writer, cells: &[Cell]) {
    w.list(cells, |w, cell| cell.encode(w));
}

pub fn cells_of(r: &mut Reader<'_>) -> Result<Vec<Cell>, CodecError> {
    r.list(Cell::decode)
}

pub fn records(w: &mut Writer, records: &[(u128, Vec<u8>)]) {
    w.usize(records.len());
    for (key, record) in records {
        w.uv(*key);
        w.usize(record.len());
        w.bytes.extend_from_slice(record);
    }
}

pub fn records_of(r: &mut Reader<'_>) -> Result<Vec<(u128, Vec<u8>)>, CodecError> {
    let count = r.usize()?;
    let mut out = Vec::with_capacity(count.min(4096));
    for _ in 0..count {
        let key = r.uv()?;
        let len = r.usize()?;
        out.push((key, r.raw(len)?.to_vec()));
    }
    Ok(out)
}
