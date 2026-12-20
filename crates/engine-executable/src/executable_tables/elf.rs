pub(super) use engine_build::linux::CodeLayout;
use std::{io, ops::Range};

const TEXT: Range<u32> = 0x5171c0..0x368f0de;
const READ_ONLY: Range<u32> = 0x3690000..0x3b04299;
const RELOCATED: Range<u32> = 0x43581b0..0x451b9f8;
const DATA_BIAS: u32 = 4 * 1024;

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "invalid native executable table reference",
    )
}

pub(super) fn bytes<const N: usize>(file: &[u8], rva: u32) -> io::Result<[u8; N]> {
    let offset = if rva >= RELOCATED.start {
        rva - DATA_BIAS
    } else {
        rva
    };
    file.get(offset as usize..)
        .and_then(|bytes| bytes.first_chunk())
        .copied()
        .ok_or_else(invalid)
}

pub(super) fn word(file: &[u8], rva: u32) -> io::Result<u32> {
    Ok(u32::from_le_bytes(bytes(file, rva)?))
}

pub(super) fn relative(file: &[u8], rva: u32) -> io::Result<u32> {
    let displacement = word(file, rva)? as i32;
    rva.checked_add(4)
        .and_then(|next| next.checked_add_signed(displacement))
        .ok_or_else(invalid)
}

pub(super) fn pointer(file: &[u8], rva: u32) -> io::Result<u32> {
    u32::try_from(u64::from_le_bytes(bytes(file, rva)?)).map_err(|_| invalid())
}

pub(super) fn string(file: &[u8], rva: u32) -> io::Result<&str> {
    if !READ_ONLY.contains(&rva) {
        return Err(invalid());
    }
    let tail = file
        .get(rva as usize..READ_ONLY.end as usize)
        .ok_or_else(invalid)?;
    let end = memchr::memchr(0, tail).ok_or_else(invalid)?;
    std::str::from_utf8(&tail[..end]).map_err(|_| invalid())
}

pub(super) fn class_parts(raw: &str) -> Option<(Vec<&str>, bool)> {
    let mut rest = match raw.strip_prefix('N') {
        Some(nested) => nested.strip_suffix('E')?,
        None => raw,
    };
    let mut parts = Vec::new();
    while !rest.is_empty() {
        let digits = rest.find(|ch: char| !ch.is_ascii_digit())?;
        let length = rest[..digits].parse::<usize>().ok()?;
        let (name, tail) = rest[digits..].split_at_checked(length)?;
        if name.is_empty() || !name.is_ascii() {
            return None;
        }
        parts.push(name);
        if tail.starts_with('I') {
            return Some((parts, true));
        }
        rest = tail;
    }
    (!parts.is_empty()).then_some((parts, false))
}

pub(super) fn vtables(file: &[u8]) -> impl Iterator<Item = (u32, &str)> {
    (RELOCATED.start + 16..RELOCATED.end)
        .step_by(8)
        .filter_map(move |vtable| {
            if pointer(file, vtable - 16).ok()? != 0 || !TEXT.contains(&pointer(file, vtable).ok()?)
            {
                return None;
            }
            let type_info = pointer(file, vtable - 8).ok()?;
            if !RELOCATED.contains(&type_info) {
                return None;
            }
            let name = pointer(file, type_info + 8).ok()?;
            Some((vtable, string(file, name).ok()?))
        })
}
