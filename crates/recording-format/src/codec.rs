use std::cell::RefCell;

use crate::refused::Refused;

thread_local! {
    static ZSTD: RefCell<Option<zstd::bulk::Decompressor<'static>>> = const { RefCell::new(None) };
}

fn undecompressed(error: impl std::fmt::Display) -> Refused {
    Refused::damaged("a section", format!("does not decompress: {error}"))
}

fn zstd_into(stored: &[u8], out: &mut Vec<u8>) -> Result<usize, Refused> {
    let held = ZSTD.try_with(|held| {
        let mut held = held.try_borrow_mut().ok()?;
        if held.is_none() {
            *held = zstd::bulk::Decompressor::new().ok();
        }
        Some(held.as_mut()?.decompress_to_buffer(stored, out).map_err(undecompressed))
    });
    match held.ok().flatten() {
        Some(done) => done,
        None => zstd::bulk::Decompressor::new().and_then(|mut once| once.decompress_to_buffer(stored, out)).map_err(undecompressed),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Codec {
    Packed,
    Lz4,
    Zstd,
}

pub const CHOSEN: Codec = Codec::Zstd;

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
        if self == Codec::Packed {
            return sized(stored, raw);
        }
        let mut out = Vec::new();
        self.decompress_into(&stored, raw, &mut out)?;
        Ok(out)
    }

    pub fn decompress_into(self, stored: &[u8], raw: usize, out: &mut Vec<u8>) -> Result<(), Refused> {
        out.clear();
        match self {
            Codec::Packed => out.extend_from_slice(stored),
            Codec::Lz4 => {
                out.resize(raw, 0);
                let length = lz4_flex::block::decompress_into(stored, out).map_err(undecompressed)?;
                out.truncate(length);
            }
            Codec::Zstd => {
                out.reserve(raw);
                zstd_into(stored, out)?;
            }
        }
        if out.len() != raw {
            return Err(Refused::damaged("a section", format!("decompresses to {} bytes, not {raw}", out.len())));
        }
        Ok(())
    }
}

fn sized(out: Vec<u8>, raw: usize) -> Result<Vec<u8>, Refused> {
    if out.len() != raw {
        return Err(Refused::damaged("a section", format!("decompresses to {} bytes, not {raw}", out.len())));
    }
    Ok(out)
}
