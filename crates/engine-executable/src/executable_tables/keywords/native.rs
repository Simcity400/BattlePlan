use super::{
    ExecutableIdentity, KEYWORDS_DIGEST_1_20_2, KeywordTables, MODIFIERS_DIGEST, canonical_rows, leak_string,
    resolve_modifiers, validate_keywords, verify_digest,
};
use std::{collections::BTreeMap, io};

// File offsets in the x86-64 ELF image. The initializer and its string
// literals are in load segments whose file and virtual offsets coincide.
const TOKENS: std::ops::Range<usize> = 0x67e1bb..0x6c5150;
const READ_ONLY: std::ops::Range<usize> = 0x3690000..0x3b04299;
const MODIFIERS: std::ops::Range<usize> = 0x22184b0..0x2237087;
const TOKEN_REGISTRATION: usize = 0x3613d60;
const MODIFIER_REGISTRATION: usize = 0x224d4a0;

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "native HOI4 keyword or modifier initializer differs",
    )
}

fn word(bytes: &[u8], at: usize) -> io::Result<u32> {
    Ok(u32::from_le_bytes(
        bytes.get(at..at + 4).ok_or_else(invalid)?.try_into().unwrap(),
    ))
}

fn relative(bytes: &[u8], at: usize) -> io::Result<usize> {
    (at + 4)
        .checked_add_signed(word(bytes, at)? as i32 as isize)
        .ok_or_else(invalid)
}

fn keywords(file: &[u8]) -> io::Result<Vec<(u32, String)>> {
    let mut rows = Vec::new();
    let strings = file.get(READ_ONLY).ok_or_else(invalid)?;
    let mut calls = file.get(TOKENS).ok_or_else(invalid)?.chunks_exact(27);
    for (index, call) in calls.by_ref().enumerate() {
        let start = TOKENS.start + index * 27;
        // System V register arguments: the keyword name in RDX and the id in ESI.
        if call[7..10] != [0x48, 0x8d, 0x15]
            || call[17] != 0xbe
            || call[22] != 0xe8
            || relative(file, start + 23)? != TOKEN_REGISTRATION
        {
            return Err(invalid());
        }
        let name = relative(file, start + 10)?
            .checked_sub(READ_ONLY.start)
            .ok_or_else(invalid)?;
        let bytes = strings.get(name..).ok_or_else(invalid)?;
        let end = memchr::memchr(0, bytes).ok_or_else(invalid)?;
        let text = std::str::from_utf8(&bytes[..end]).map_err(|_| invalid())?;
        rows.push((word(call, 18)?, text.to_owned()));
    }
    if !calls.remainder().is_empty() {
        return Err(invalid());
    }
    validate_keywords(rows)
}

fn modifiers(file: &[u8]) -> io::Result<BTreeMap<u32, u32>> {
    let region = file.get(MODIFIERS).ok_or_else(invalid)?;
    let mut assignments = BTreeMap::new();
    for offset in memchr::memchr_iter(0xe8, region) {
        let site = MODIFIERS.start + offset;
        if relative(file, site + 1).ok() != Some(MODIFIER_REGISTRATION) {
            continue;
        }
        // Each registration sets the token in EDI and the index in ESI.
        // The compiler zeroes ESI with XOR for the first index.
        let arguments = &file[site - 42..site];
        let mut pairs = arguments
            .windows(10)
            .filter(|bytes| bytes[0] == 0xbf && (bytes[5] == 0xbe || bytes[5..7] == [0x31, 0xf6]));
        let pair = pairs.next().ok_or_else(invalid)?;
        if pairs.next().is_some() {
            return Err(invalid());
        }
        let index = if pair[5] == 0xbe { word(pair, 6)? } else { 0 };
        assignments.insert(index, word(pair, 1)?);
    }
    Ok(assignments)
}

#[test]
fn recorder_oracle_native_modifiers_skip_non_call_bytes() {
    let mut image = vec![0; MODIFIERS.end];
    let site = MODIFIERS.start + 64;
    // An immediate contains E8 followed by bytes that would point before the image.
    image[site - 50..site - 45].copy_from_slice(&[0xe8, 0, 0, 0, 0x80]);
    image[site - 32..site - 22].copy_from_slice(&[0xbf, 24, 0, 0, 0, 0xbe, 9, 0, 0, 0]);
    image[site] = 0xe8;
    let displacement = (MODIFIER_REGISTRATION - site - 5) as i32;
    image[site + 1..site + 5].copy_from_slice(&displacement.to_le_bytes());
    assert_eq!(modifiers(&image).unwrap(), BTreeMap::from([(9, 24)]));
    image[site - 32] = 0;
    assert!(modifiers(&image).is_err());
}

pub(in crate::executable_tables) fn decode(file: &[u8], identity: &ExecutableIdentity) -> io::Result<KeywordTables> {
    let names = keywords(file)?;
    let modifiers = resolve_modifiers(&names, &modifiers(file)?)?;
    verify_digest(
        "native keywords",
        canonical_rows(&names).as_bytes(),
        KEYWORDS_DIGEST_1_20_2,
    )?;
    verify_digest(
        "native modifiers",
        canonical_rows(&modifiers).as_bytes(),
        MODIFIERS_DIGEST,
    )?;
    Ok(KeywordTables::recorded(
        names.into_iter().map(|(id, name)| (id, leak_string(name))).collect(),
        modifiers.into_iter().map(|(_, name)| leak_string(name)).collect(),
        Some(identity),
    ))
}
