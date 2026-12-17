
use super::PeImage;
use iced_x86::{Code, OpKind, Register};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io;

const MIN_PAIRS: usize = 16;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FoldingTable {
    pub letters: BTreeMap<u32, u8>,
}

impl FoldingTable {
    pub fn decode(image: &PeImage) -> io::Result<Self> {
        let mut runs = Vec::new();
        for &(start, end) in image.executable_ranges() {
            let code = image.bytes(start, (end - start) as usize)?;
            runs.extend(candidate_runs(code).map(|(at, stores)| (start + at as u32, stores)));
        }
        let [(at, stores)] = runs[..] else {
            return Err(invalid(format!(
                "the executable holds {} runs of code point and character stores, not one",
                runs.len()
            )));
        };
        let words = verified_stores(image, at, stores)?;
        Self::from_pairs(words.chunks_exact(2).map(|pair| (pair[0], pair[1])))
    }

    pub fn from_pairs(pairs: impl IntoIterator<Item = (u32, u32)>) -> io::Result<Self> {
        let mut letters = BTreeMap::new();
        for (point, letter) in pairs {
            if !folded_point(point) || !folded_letter(letter) {
                return Err(invalid(format!(
                    "pair {point:#x} -> {letter:#x} is not a non-ASCII code point and an ASCII character"
                )));
            }
            letters.entry(point).or_insert(letter as u8);
        }
        Ok(Self { letters })
    }

    pub(super) fn content_digest(&self) -> [u8; 32] {
        let mut digest = Sha256::new();
        for (point, letter) in &self.letters {
            digest.update(point.to_le_bytes());
            digest.update([*letter]);
        }
        digest.finalize().into()
    }
}

fn folded_point(point: u32) -> bool {
    char::from_u32(point).is_some_and(|point| !point.is_ascii())
}

fn folded_letter(letter: u32) -> bool {
    (0x21..=0x7e).contains(&letter)
}

fn stack_store(code: &[u8]) -> Option<(usize, bool, i32, u32)> {
    let [0xc7, modrm, ..] = *code else {
        return None;
    };
    let (mode, reg, rm) = (modrm >> 6, (modrm >> 3) & 7, modrm & 7);
    if reg != 0 || !matches!(mode, 1 | 2) {
        return None;
    }
    let (rbp, mut at) = match rm {
        4 if code.get(2) == Some(&0x24) => (false, 3),
        5 => (true, 2),
        _ => return None,
    };
    let displacement = if mode == 1 {
        i32::from(*code.get(at)? as i8)
    } else {
        i32::from_le_bytes(code.get(at..at + 4)?.try_into().ok()?)
    };
    at += if mode == 1 { 1 } else { 4 };
    let immediate = u32::from_le_bytes(code.get(at..at + 4)?.try_into().ok()?);
    Some((at + 4, rbp, displacement, immediate))
}

fn candidate_runs(code: &[u8]) -> impl Iterator<Item = (usize, usize)> + '_ {
    let mut at = 0;
    std::iter::from_fn(move || {
        while at < code.len() {
            let start = at;
            let mut words = 0;
            let mut previous: Option<(bool, i32)> = None;
            let mut pairs_hold = true;
            while let Some((len, rbp, displacement, immediate)) = stack_store(&code[at..]) {
                if previous.is_some_and(|(was_rbp, was)| was_rbp == rbp && was + 4 != displacement)
                {
                    break;
                }
                pairs_hold &= if words % 2 == 0 {
                    folded_point(immediate)
                } else {
                    folded_letter(immediate)
                };
                previous = Some((rbp, displacement));
                words += 1;
                at += len;
            }
            if words == 0 {
                at += 1;
            } else if pairs_hold && words % 2 == 0 && words / 2 >= MIN_PAIRS {
                return Some((start, words));
            }
        }
        None
    })
}

fn verified_stores(image: &PeImage, at: u32, stores: usize) -> io::Result<Vec<u32>> {
    let start = image.base + u64::from(at);
    let instructions = image.function_instructions(at)?;
    let first = instructions
        .iter()
        .position(|instruction| instruction.ip() == start)
        .ok_or_else(|| invalid("the run does not start on one of its function's instructions"))?;
    let run = instructions
        .get(first..first + stores)
        .ok_or_else(|| invalid("the run outlasts its function"))?;
    run.iter()
        .map(|instruction| {
            let store = instruction.code() == Code::Mov_rm32_imm32
                && instruction.op0_kind() == OpKind::Memory
                && matches!(instruction.memory_base(), Register::RSP | Register::RBP)
                && instruction.memory_index() == Register::None;
            store
                .then(|| instruction.immediate32())
                .ok_or_else(|| invalid("the run holds an instruction other than a stack store"))
        })
        .collect()
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}
