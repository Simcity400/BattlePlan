use std::cell::RefCell;

use engine_allocation::zstd::{Compressor, Decompressor, Holder};

use crate::refused::Refused;

pub use recording_index::Codec;

static ZSTD_READ: Holder = Holder::new("zstd: recording read");
static ZSTD_WRITE: Holder = Holder::new("zstd: recording write");
static ZSTD_FAST_HOLDER: Holder = Holder::new("zstd: recording fast");

thread_local! {
    static ZSTD: RefCell<Option<Decompressor>> = const { RefCell::new(None) };
    static ZSTD_ENC: RefCell<Option<Compressor>> = const { RefCell::new(None) };
    static ZSTD_SETTLED_ENC: RefCell<Option<Compressor>> = const { RefCell::new(None) };
    static ZSTD_SHARD_ENC: RefCell<Option<Compressor>> = const { RefCell::new(None) };
    static ZSTD_SETTLED_LDM_ENC: RefCell<Option<Compressor>> = const { RefCell::new(None) };
    static ZSTD_FAST: RefCell<Option<Compressor>> = const { RefCell::new(None) };
}

fn new_compressor(holder: &'static Holder, level: i32, window_log: u32) -> Option<Compressor> {
    let mut c = Compressor::new(holder, level).ok()?;
    let _ = c.cap_window(level, window_log);
    let _ = c.disable_content_size();
    Some(c)
}

fn new_ldm_compressor(holder: &'static Holder, level: i32, window_log: u32) -> Option<Compressor> {
    let mut c = Compressor::new(holder, level).ok()?;
    let _ = c.cap_window(level, window_log);
    let _ = c.enable_ldm();
    let _ = c.disable_content_size();
    Some(c)
}

pub(crate) const SETTLED_WINDOW_LOG: u32 = 18;
const SHARD_WINDOW_LOG: u32 = 20;
const SETTLED_LDM_WINDOW_LOG: u32 = 22;
const SETTLED_LDM_MIN: usize = 8 << 20;

pub const ZSTD_FINAL_LEVEL: i32 = 12;
const ZSTD_TIGHT_LEVEL: i32 = 19;
const ZSTD_SHARD_LEVEL: i32 = 17;

pub(crate) fn tight_compressor() -> std::io::Result<Compressor> {
    new_compressor(&ZSTD_WRITE, ZSTD_TIGHT_LEVEL, SETTLED_WINDOW_LOG).ok_or_else(|| std::io::ErrorKind::OutOfMemory.into())
}

pub(crate) fn based_compressor() -> std::io::Result<Compressor> {
    new_compressor(&ZSTD_WRITE, ZSTD_TIGHT_LEVEL, BASE_MAX.ilog2() + 1).ok_or_else(|| std::io::ErrorKind::OutOfMemory.into())
}

pub(crate) const BASE_MAX: usize = 4 << 20;

pub(crate) fn decompress_on(base: &[u8], stored: &[u8], raw: usize, out: &mut Vec<u8>) -> Result<(), Refused> {
    out.clear();
    out.reserve(raw);
    let decompress = |context: &mut Decompressor, out: &mut Vec<u8>| context.decompress_append_prefixed(base, stored, out).map_err(|error| undecompressed(error.refused(|held| held)));
    let kept = ZSTD.try_with(|held| {
        let mut held = held.try_borrow_mut().ok()?;
        if held.is_none() {
            *held = Decompressor::new(&ZSTD_READ).ok();
        }
        Some(decompress(held.as_mut()?, out))
    });
    match kept.ok().flatten() {
        Some(done) => done,
        None => decompress(&mut Decompressor::new(&ZSTD_READ)?, out),
    }?;
    if out.len() != raw {
        return Err(Refused::damaged("a section", format!("decompresses to {} bytes, not {raw}", out.len())));
    }
    Ok(())
}

fn compress_with(c: &mut Compressor, raw: &[u8]) -> Option<Vec<u8>> {
    if raw.len() > (256 << 10) {
        let mut out = Vec::with_capacity((raw.len() / 8).clamp(64 << 10, 512 << 10));
        c.compress_stream(raw, &mut out).ok()?;
        out.shrink_to_fit();
        return Some(out);
    }
    let mut out = engine_allocation::vec(engine_allocation::zstd::bound(raw.len())).ok()?;
    c.compress_append(raw, &mut out).ok()?;
    out.shrink_to_fit();
    Some(out)
}

pub fn zstd_compress_fast(raw: &[u8]) -> Option<Vec<u8>> {
    let kept = ZSTD_FAST.try_with(|held| {
        let mut held = held.try_borrow_mut().ok()?;
        if held.is_none() {
            *held = new_compressor(&ZSTD_FAST_HOLDER, 1, 15);
        }
        compress_with(held.as_mut()?, raw)
    });
    match kept.ok().flatten() {
        Some(done) => Some(done),
        None => compress_with(&mut new_compressor(&ZSTD_FAST_HOLDER, 1, 15)?, raw),
    }
}

pub fn zstd_decompress_exact(stored: &[u8], raw: usize) -> Result<Vec<u8>, Refused> {
    let mut out = Vec::with_capacity(raw);
    zstd_into(stored, &mut out)?;
    sized(out, raw)
}

fn compress_parts_with(c: &mut Compressor, parts: &[&[u8]], total: usize) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity((total / 8).clamp(64 << 10, 512 << 10));
    c.compress_stream_parts(parts, &mut out).ok()?;
    out.shrink_to_fit();
    Some(out)
}

fn zstd_compress_parts_level(parts: &[&[u8]], total: usize, level: i32) -> Option<Vec<u8>> {
    if level == ZSTD_FINAL_LEVEL {
        if total >= SETTLED_LDM_MIN {
            let kept = ZSTD_SETTLED_LDM_ENC.try_with(|held| {
                let mut held = held.try_borrow_mut().ok()?;
                if held.is_none() {
                    *held = new_ldm_compressor(&ZSTD_WRITE, ZSTD_FINAL_LEVEL, SETTLED_LDM_WINDOW_LOG);
                }
                compress_parts_with(held.as_mut()?, parts, total)
            });
            return match kept.ok().flatten() {
                Some(done) => Some(done),
                None => compress_parts_with(&mut new_ldm_compressor(&ZSTD_WRITE, ZSTD_FINAL_LEVEL, SETTLED_LDM_WINDOW_LOG)?, parts, total),
            };
        }
        let kept = ZSTD_SETTLED_ENC.try_with(|held| {
            let mut held = held.try_borrow_mut().ok()?;
            if held.is_none() {
                *held = new_compressor(&ZSTD_WRITE, ZSTD_FINAL_LEVEL, SETTLED_WINDOW_LOG);
            }
            compress_parts_with(held.as_mut()?, parts, total)
        });
        return match kept.ok().flatten() {
            Some(done) => Some(done),
            None => compress_parts_with(&mut new_compressor(&ZSTD_WRITE, ZSTD_FINAL_LEVEL, SETTLED_WINDOW_LOG)?, parts, total),
        };
    }
    let kept = ZSTD_ENC.try_with(|held| {
        let mut held = held.try_borrow_mut().ok()?;
        if held.is_none() {
            *held = new_compressor(&ZSTD_WRITE, ZSTD_LEVEL, ZSTD_WINDOW_LOG);
        }
        compress_parts_with(held.as_mut()?, parts, total)
    });
    match kept.ok().flatten() {
        Some(done) => Some(done),
        None => compress_parts_with(&mut new_compressor(&ZSTD_WRITE, ZSTD_LEVEL, ZSTD_WINDOW_LOG)?, parts, total),
    }
}

fn zstd_compress_level(raw: &[u8], level: i32) -> Option<Vec<u8>> {
    if level == ZSTD_FINAL_LEVEL {
        if raw.len() >= SETTLED_LDM_MIN {
            let kept = ZSTD_SETTLED_LDM_ENC.try_with(|held| {
                let mut held = held.try_borrow_mut().ok()?;
                if held.is_none() {
                    *held = new_ldm_compressor(&ZSTD_WRITE, ZSTD_FINAL_LEVEL, SETTLED_LDM_WINDOW_LOG);
                }
                compress_with(held.as_mut()?, raw)
            });
            return match kept.ok().flatten() {
                Some(done) => Some(done),
                None => compress_with(&mut new_ldm_compressor(&ZSTD_WRITE, ZSTD_FINAL_LEVEL, SETTLED_LDM_WINDOW_LOG)?, raw),
            };
        }
        let kept = ZSTD_SETTLED_ENC.try_with(|held| {
            let mut held = held.try_borrow_mut().ok()?;
            if held.is_none() {
                *held = new_compressor(&ZSTD_WRITE, ZSTD_FINAL_LEVEL, SETTLED_WINDOW_LOG);
            }
            compress_with(held.as_mut()?, raw)
        });
        return match kept.ok().flatten() {
            Some(done) => Some(done),
            None => compress_with(&mut new_compressor(&ZSTD_WRITE, ZSTD_FINAL_LEVEL, SETTLED_WINDOW_LOG)?, raw),
        };
    }
    let kept = ZSTD_ENC.try_with(|held| {
        let mut held = held.try_borrow_mut().ok()?;
        if held.is_none() {
            *held = new_compressor(&ZSTD_WRITE, ZSTD_LEVEL, ZSTD_WINDOW_LOG);
        }
        compress_with(held.as_mut()?, raw)
    });
    match kept.ok().flatten() {
        Some(done) => Some(done),
        None => compress_with(&mut new_compressor(&ZSTD_WRITE, ZSTD_LEVEL, ZSTD_WINDOW_LOG)?, raw),
    }
}

pub fn release_encoder() {
    let _ = ZSTD_FAST.try_with(|held| {
        if let Ok(mut held) = held.try_borrow_mut() {
            held.take();
        }
    });
    let _ = ZSTD_ENC.try_with(|held| {
        if let Ok(mut held) = held.try_borrow_mut() {
            held.take();
        }
    });
    let _ = ZSTD_SETTLED_ENC.try_with(|held| {
        if let Ok(mut held) = held.try_borrow_mut() {
            held.take();
        }
    });
    let _ = ZSTD_SHARD_ENC.try_with(|held| {
        if let Ok(mut held) = held.try_borrow_mut() {
            held.take();
        }
    });
    let _ = ZSTD_SETTLED_LDM_ENC.try_with(|held| {
        if let Ok(mut held) = held.try_borrow_mut() {
            held.take();
        }
    });
}

pub fn release_thread_scratch() {
    release_encoder();
    let _ = ZSTD.try_with(|held| {
        if let Ok(mut held) = held.try_borrow_mut() {
            held.take();
        }
    });
    engine_allocation::collect();
}

fn undecompressed(error: impl std::fmt::Display) -> Refused {
    Refused::damaged("a section", format!("does not decompress: {error}"))
}

fn zstd_append(context: &mut Decompressor, stored: &[u8], out: &mut Vec<u8>) -> Result<(), Refused> {
    context.decompress_append(stored, out).map_err(|error| match error.refused(|held| held) {
        held if held.kind() == std::io::ErrorKind::InvalidData => undecompressed(held),
        held => Refused::from(held),
    })?;
    Ok(())
}

fn zstd_into(stored: &[u8], out: &mut Vec<u8>) -> Result<(), Refused> {
    let kept = ZSTD.try_with(|held| {
        let mut held = held.try_borrow_mut().ok()?;
        if held.is_none() {
            *held = Decompressor::new(&ZSTD_READ).ok();
        }
        Some(zstd_append(held.as_mut()?, stored, out))
    });
    match kept.ok().flatten() {
        Some(done) => done,
        None => zstd_append(&mut Decompressor::new(&ZSTD_READ)?, stored, out),
    }
}

pub const CHOSEN: Codec = Codec::Zstd;

pub const ZSTD_LEVEL: i32 = 6;

const ZSTD_WINDOW_LOG: u32 = 18;

pub trait Compression {
    fn tag(self) -> u8;
    fn from_tag(tag: u8) -> Result<Codec, Refused>;
    fn compress(self, raw: Vec<u8>) -> (Codec, Vec<u8>);
    fn compress_settled(self, raw: Vec<u8>) -> (Codec, Vec<u8>);
    fn compress_parts(self, parts: &[&[u8]]) -> (Codec, Vec<u8>);
    fn compress_parts_settled(self, parts: &[&[u8]]) -> (Codec, Vec<u8>);
    fn decompress(self, stored: Vec<u8>, raw: usize) -> Result<Vec<u8>, Refused>;
    fn decompress_into(self, stored: &[u8], raw: usize, out: &mut Vec<u8>) -> Result<(), Refused>;
}

impl Compression for Codec {
    fn tag(self) -> u8 {
        match self {
            Codec::Packed => 0,
            Codec::Lz4 => 1,
            Codec::Zstd => 2,
            Codec::ZstdOn => 3,
        }
    }

    fn from_tag(tag: u8) -> Result<Codec, Refused> {
        match tag {
            0 => Ok(Codec::Packed),
            1 => Ok(Codec::Lz4),
            2 => Ok(Codec::Zstd),
            3 => Ok(Codec::ZstdOn),
            _ => Err(Refused::Codec { tag }),
        }
    }

    fn compress(self, raw: Vec<u8>) -> (Codec, Vec<u8>) {
        compress_at(self, raw, ZSTD_LEVEL)
    }

    fn compress_settled(self, raw: Vec<u8>) -> (Codec, Vec<u8>) {
        if self == Codec::Zstd && !raw.is_empty() && raw.len() <= (16 << 10) {
            let lz4 = lz4_flex::block::compress(&raw);
            if lz4.len() < raw.len() {
                return (Codec::Lz4, lz4);
            }
        }
        compress_at(self, raw, ZSTD_FINAL_LEVEL)
    }

    fn compress_parts(self, parts: &[&[u8]]) -> (Codec, Vec<u8>) {
        compress_parts_at(self, parts, ZSTD_LEVEL)
    }

    fn compress_parts_settled(self, parts: &[&[u8]]) -> (Codec, Vec<u8>) {
        compress_parts_at(self, parts, ZSTD_FINAL_LEVEL)
    }

    fn decompress(self, stored: Vec<u8>, raw: usize) -> Result<Vec<u8>, Refused> {
        if self == Codec::Packed {
            return sized(stored, raw);
        }
        let mut out = Vec::new();
        self.decompress_into(&stored, raw, &mut out)?;
        Ok(out)
    }

    fn decompress_into(self, stored: &[u8], raw: usize, out: &mut Vec<u8>) -> Result<(), Refused> {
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
            Codec::ZstdOn => return Err(Refused::damaged("a section", "is read without the one it builds on")),
        }
        if out.len() != raw {
            return Err(Refused::damaged("a section", format!("decompresses to {} bytes, not {raw}", out.len())));
        }
        Ok(())
    }
}

pub fn compress_zstd_final(codec: Codec, raw: Vec<u8>) -> (Codec, Vec<u8>) {
    let stored = match codec {
        Codec::Packed | Codec::ZstdOn => return (Codec::Packed, raw),
        Codec::Lz4 => lz4_flex::block::compress(&raw),
        Codec::Zstd => {
            if raw.len() < 48 {
                return (Codec::Packed, raw);
            }
            let kept = ZSTD_SHARD_ENC.try_with(|held| {
                let mut held = held.try_borrow_mut().ok()?;
                if held.is_none() {
                    *held = new_compressor(&ZSTD_WRITE, ZSTD_SHARD_LEVEL, SHARD_WINDOW_LOG);
                }
                compress_with(held.as_mut()?, &raw)
            });
            match kept.ok().flatten().or_else(|| {
                compress_with(&mut new_compressor(&ZSTD_WRITE, ZSTD_SHARD_LEVEL, SHARD_WINDOW_LOG)?, &raw)
            }) {
                Some(stored) => stored,
                None => return (Codec::Packed, raw),
            }
        }
    };
    if stored.len() < raw.len() { (codec, stored) } else { (Codec::Packed, raw) }
}

fn compress_at(codec: Codec, raw: Vec<u8>, level: i32) -> (Codec, Vec<u8>) {
    let stored = match codec {
        Codec::Packed | Codec::ZstdOn => return (Codec::Packed, raw),
        Codec::Lz4 => lz4_flex::block::compress(&raw),
        Codec::Zstd => {
            if raw.len() < 48 {
                return (Codec::Packed, raw);
            }
            match zstd_compress_level(&raw, level) {
                Some(stored) => stored,
                None => return (Codec::Packed, raw),
            }
        }
    };
    if stored.len() < raw.len() { (codec, stored) } else { (Codec::Packed, raw) }
}

fn compress_parts_at(codec: Codec, parts: &[&[u8]], level: i32) -> (Codec, Vec<u8>) {
    let total: usize = parts.iter().map(|p| p.len()).sum();
    if codec == Codec::Zstd && total > (256 << 10) && let Some(stored) = zstd_compress_parts_level(parts, total, level) && stored.len() < total {
        return (Codec::Zstd, stored);
    }
    let mut raw = Vec::with_capacity(total);
    for part in parts {
        raw.extend_from_slice(part);
    }
    compress_at(codec, raw, level)
}

fn sized(out: Vec<u8>, raw: usize) -> Result<Vec<u8>, Refused> {
    if out.len() != raw {
        return Err(Refused::damaged("a section", format!("decompresses to {} bytes, not {raw}", out.len())));
    }
    Ok(out)
}
