use crate::setup::{Design, Setup, Side};
use serde::{Deserialize, Serialize};
use std::fmt;

const MARK: &str = "BPN1";
const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
const LARGEST: usize = 4 << 20;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Shared {
    Battle(Box<Setup>),
    Fleet(Box<Side>),
    Design(Box<Design>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShareError {
    NotACode,
    NewerVersion,
    Damaged(String),
}

impl fmt::Display for ShareError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotACode => out.write_str("this is not a BattlePlan naval code"),
            Self::NewerVersion => out.write_str("this code was made with a newer BattlePlan"),
            Self::Damaged(_) => out.write_str("part of this code is missing or changed"),
        }
    }
}

impl std::error::Error for ShareError {}

fn check(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811c_9dc5, |sum, &byte| (sum ^ u32::from(byte)).wrapping_mul(0x0100_0193))
}

fn spelled(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let held = chunk.iter().fold(0_u32, |sum, &byte| (sum << 8) | u32::from(byte)) << (8 * (3 - chunk.len()));
        for place in 0..=chunk.len() {
            text.push(char::from(DIGITS[(held >> (18 - 6 * place) & 63) as usize]));
        }
    }
    text
}

fn read(text: &str) -> Option<Vec<u8>> {
    let digits: Vec<u32> = text
        .bytes()
        .map(|byte| DIGITS.iter().position(|&digit| digit == byte).and_then(|at| u32::try_from(at).ok()))
        .collect::<Option<_>>()?;
    let mut bytes = Vec::with_capacity(digits.len() * 3 / 4);
    for chunk in digits.chunks(4) {
        if chunk.len() == 1 {
            return None;
        }
        let held = chunk.iter().fold(0, |sum, digit| (sum << 6) | digit) << (6 * (4 - chunk.len()));
        for place in 0..chunk.len() - 1 {
            bytes.push((held >> (16 - 8 * place) & 255) as u8);
        }
    }
    Some(bytes)
}

pub fn encode(shared: &Shared) -> Result<String, ShareError> {
    let plain = serde_json::to_vec(shared).map_err(|error| ShareError::Damaged(error.to_string()))?;
    let packed = zstd::bulk::compress(&plain, 19).map_err(|error| ShareError::Damaged(error.to_string()))?;
    let mut bytes = check(&packed).to_le_bytes().to_vec();
    bytes.extend(packed);
    Ok(format!("{MARK}.{}", spelled(&bytes)))
}

pub fn decode(text: &str) -> Result<Shared, ShareError> {
    let text: String = text.chars().filter(|held| !held.is_whitespace()).collect();
    let Some((mark, body)) = text.split_once('.') else { return Err(ShareError::NotACode) };
    if mark != MARK {
        return Err(if mark.starts_with("BPN") { ShareError::NewerVersion } else { ShareError::NotACode });
    }
    let bytes = read(body).ok_or_else(|| ShareError::Damaged("spelling".into()))?;
    let Some((sum, packed)) = bytes.split_first_chunk::<4>() else { return Err(ShareError::Damaged("length".into())) };
    if check(packed) != u32::from_le_bytes(*sum) {
        return Err(ShareError::Damaged("checksum".into()));
    }
    let plain = zstd::bulk::decompress(packed, LARGEST).map_err(|error| ShareError::Damaged(error.to_string()))?;
    serde_json::from_slice(&plain).map_err(|error| ShareError::Damaged(error.to_string()))
}
