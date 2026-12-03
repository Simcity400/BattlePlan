use engine_allocation::zstd::{Decompressor, Holder};

use crate::refused::Refused;

static ZSTD_READ: Holder = Holder::new("zstd: recording read");

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Codec {
    Packed,
    Lz4,
    Zstd,
}

pub const CHOSEN: Codec = Codec::Packed;

pub const ZSTD_LEVEL: i32 = 3;

impl Codec {
    pub fn tag(self) -> u8 {
        match self {
            Codec::Packed => 0,
            Codec::Lz4 => 1,
            Codec::Zstd => 2,
        }
    }

    pub fn from_tag(tag: u8) -> Result<Codec, Refused> {
        match tag {
            0 => Ok(Codec::Packed),
            1 => Ok(Codec::Lz4),
            2 => Ok(Codec::Zstd),
            _ => Err(Refused::Codec { tag }),
        }
    }

    pub fn compress(self, raw: Vec<u8>) -> (Codec, Vec<u8>) {
        let stored = match self {
            Codec::Packed => return (Codec::Packed, raw),
            Codec::Lz4 => lz4_flex::block::compress(&raw),
            Codec::Zstd => match zstd::bulk::compress(&raw, ZSTD_LEVEL) {
                Ok(stored) => stored,
                Err(_) => return (Codec::Packed, raw),
            },
        };
        if stored.len() < raw.len() { (self, stored) } else { (Codec::Packed, raw) }
    }

    pub fn decompress(self, stored: Vec<u8>, raw: usize) -> Result<Vec<u8>, Refused> {
        let out = match self {
            Codec::Packed => stored,
            Codec::Lz4 => lz4_flex::block::decompress(&stored, raw)
                .map_err(|error| Refused::damaged("a section", format!("does not decompress: {error}")))?,
            Codec::Zstd => zstd_read(&stored, raw)?,
        };
        if out.len() != raw {
            return Err(Refused::damaged("a section", format!("decompresses to {} bytes, not {raw}", out.len())));
        }
        Ok(out)
    }
}

fn zstd_read(stored: &[u8], raw: usize) -> Result<Vec<u8>, Refused> {
    let mut out = Vec::with_capacity(raw);
    let mut context = Decompressor::new(&ZSTD_READ)?;
    context.decompress_append(stored, &mut out).map_err(|error| match error.refused(|held| held) {
        held if held.kind() == std::io::ErrorKind::InvalidData => Refused::damaged("a section", format!("does not decompress: {held}")),
        held => Refused::from(held),
    })?;
    Ok(out)
}
