use super::{
    ExecutableIdentity, KEYWORDS_DIGEST_1_20_2, KeywordTables, MODIFIERS_DIGEST, canonical_rows,
    leak_string, resolve_modifiers, validate_keywords, verify_digest,
};
use crate::executable_tables::elf;
use std::{collections::BTreeMap, io};

const TOKENS: std::ops::Range<usize> = 0x67e1bb..0x6c5150;
const MODIFIERS: std::ops::Range<usize> = 0x22184b0..0x2237087;
const TOKEN_REGISTRATION: u32 = 0x3613d60;
const MODIFIER_REGISTRATION: u32 = 0x224d4a0;

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "native HOI4 keyword or modifier initializer differs",
    )
}

fn keywords(file: &[u8], layout: elf::CodeLayout) -> io::Result<Vec<(u32, String)>> {
    let mut rows = Vec::new();
    let mut calls = file.get(TOKENS).ok_or_else(invalid)?.chunks_exact(27);
    for (index, call) in calls.by_ref().enumerate() {
        let start = (TOKENS.start + index * 27) as u32;
        if call[7..10] != [0x48, 0x8d, 0x15]
            || call[17] != 0xbe
            || call[22] != 0xe8
            || elf::relative(file, start + 23)? != layout.rva(TOKEN_REGISTRATION)
        {
            return Err(invalid());
        }
        let name = elf::relative(file, start + 10)?;
        rows.push((elf::word(call, 18)?, elf::string(file, name)?.to_owned()));
    }
    if !calls.remainder().is_empty() {
        return Err(invalid());
    }
    validate_keywords(rows)
}

fn modifiers(file: &[u8], layout: elf::CodeLayout) -> io::Result<BTreeMap<u32, u32>> {
    let range = layout.range(MODIFIERS);
    let region = file.get(range.clone()).ok_or_else(invalid)?;
    let mut assignments = BTreeMap::new();
    for offset in memchr::memchr_iter(0xe8, region) {
        let site = range.start + offset;
        if elf::relative(file, site as u32 + 1).ok() != Some(layout.rva(MODIFIER_REGISTRATION)) {
            continue;
        }
        let arguments = &file[site - 42..site];
        let mut pairs = arguments
            .windows(10)
            .filter(|bytes| bytes[0] == 0xbf && (bytes[5] == 0xbe || bytes[5..7] == [0x31, 0xf6]));
        let pair = pairs.next().ok_or_else(invalid)?;
        if pairs.next().is_some() {
            return Err(invalid());
        }
        let index = if pair[5] == 0xbe {
            elf::word(pair, 6)?
        } else {
            0
        };
        assignments.insert(index, elf::word(pair, 1)?);
    }
    Ok(assignments)
}

#[test]
fn recorder_oracle_native_modifiers_skip_non_call_bytes() {
    for (build, shift) in [
        (engine_build::NATIVE_1_20_2, 0),
        (engine_build::NATIVE_1_20_2_1, 0xd0),
    ] {
        let layout = elf::CodeLayout::for_build(&ExecutableIdentity {
            size: build.exe_size,
            sha256: build.exe_sha256,
        })
        .unwrap();
        let mut image = vec![0; MODIFIERS.end + shift];
        let site = MODIFIERS.start + shift + 64;
        image[site - 50..site - 45].copy_from_slice(&[0xe8, 0, 0, 0, 0x80]);
        image[site - 32..site - 22].copy_from_slice(&[0xbf, 24, 0, 0, 0, 0xbe, 9, 0, 0, 0]);
        image[site] = 0xe8;
        let displacement = (MODIFIER_REGISTRATION + shift as u32 - site as u32 - 5) as i32;
        image[site + 1..site + 5].copy_from_slice(&displacement.to_le_bytes());
        assert_eq!(
            modifiers(&image, layout).unwrap(),
            BTreeMap::from([(9, 24)])
        );
        image[site - 32] = 0;
        assert!(modifiers(&image, layout).is_err());
    }
}

pub(in crate::executable_tables) fn decode(
    file: &[u8],
    identity: &ExecutableIdentity,
) -> io::Result<KeywordTables> {
    let layout = elf::CodeLayout::for_build(identity).unwrap_or(elf::CodeLayout::Initial);
    let names = keywords(file, layout)?;
    let modifiers = resolve_modifiers(&names, &modifiers(file, layout)?)?;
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
        names
            .into_iter()
            .map(|(id, name)| (id, leak_string(name)))
            .collect(),
        modifiers
            .into_iter()
            .map(|(_, name)| leak_string(name))
            .collect(),
        Some(identity),
    ))
}
