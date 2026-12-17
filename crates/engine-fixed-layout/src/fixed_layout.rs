use engine_executable::fixed_tokens::FixedToken;
use engine_native_memory::{Memory, cpdx_lexer, msvc_string, read};
use engine_native_parts::modifier_definition as definition;

pub use crate::build::FIXED_MODIFIER_GAP as GAP;

pub const FIXED_MODIFIERS_WITHHELD: &str = "fixed modifier names are withheld on this build";

pub const TOKENS: &[FixedToken] = &[
    FixedToken::StateInfrastructureBuilding,
    FixedToken::NuclearBomb,
    FixedToken::ThermonuclearBomb,
    FixedToken::IdleResearch,
    FixedToken::Fixed15Formatter,
    FixedToken::MaximumSpeed,
];

fn modifier_names() -> std::io::Result<&'static [&'static str]> {
    crate::executable_tables::keywords()?.fixed_modifiers()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Failure {
    pub name: &'static str,
    pub index: u32,
    pub reason: &'static str,
}

impl std::fmt::Display for Failure {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "{} ({:#x}): {}", self.name, self.index, self.reason)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Report {
    pub static_token_maximum: u32,
    pub gap: Result<(), &'static str>,
    pub modifiers: [Result<(), &'static str>; GAP as usize],
    pub tokens: [Result<(), &'static str>; TOKENS.len()],
}

impl Report {
    pub fn is_verified(&self) -> bool {
        self.gap.is_ok() && self.modifiers.iter().chain(&self.tokens).all(Result::is_ok)
    }

    pub fn failures(&self) -> impl Iterator<Item = Failure> + Clone + '_ {
        self.layout_failures().chain(self.token_failures())
    }

    fn layout_failures(&self) -> impl Iterator<Item = Failure> + Clone + '_ {
        let gap = self.gap.err().map(|reason| Failure {
            name: "modifier definition gap",
            index: GAP,
            reason,
        });
        let rows = modifier_names()
            .expect("a report exists only after its names were read")
            .iter()
            .zip(&self.modifiers)
            .enumerate()
            .filter_map(|(index, (&name, result))| {
                result.err().map(|reason| Failure {
                    name,
                    index: index as u32,
                    reason,
                })
            });
        gap.into_iter().chain(rows)
    }

    fn token_failures(&self) -> impl Iterator<Item = Failure> + Clone + '_ {
        TOKENS.iter().zip(&self.tokens).filter_map(|(token, result)| {
            result.err().map(|reason| Failure {
                name: token.label(),
                index: token.id(),
                reason,
            })
        })
    }

    pub fn failure(&self, keys: &[u32], tokens: &[FixedToken]) -> Option<Failure> {
        (!keys.is_empty())
            .then(|| self.layout_failures().next())
            .flatten()
            .or_else(|| {
                self.token_failures()
                    .find(|failure| tokens.iter().any(|token| token.id() == failure.index))
            })
    }
}

const _: () = assert!(definition::TOKEN == definition::INDEX + 4);

pub fn check(memory: &impl Memory, base: usize, buffer: &mut [u8]) -> Result<Report, &'static str> {
    let names = modifier_names().map_err(|_| FIXED_MODIFIERS_WITHHELD)?;
    let (dictionary, witness) = cpdx_lexer::TokenNames::witnessed(memory, base)?;
    let table = definition::table(memory, base)?;
    let mut spells = |token: u32, name: &str| -> Result<bool, &'static str> {
        let text = dictionary.text(memory, token)?;
        if text.len() != name.len() {
            return Ok(false);
        }
        text.copy(memory, buffer)?;
        Ok(&buffer[..name.len()] == name.as_bytes())
    };
    let gap = match table.element(GAP, definition::STRIDE) {
        None => Err("gap row missing"),
        Some(address) => {
            let row =
                read::<[u8; definition::STRIDE]>(memory, address).ok_or("gap row unreadable")?;
            if row == gap_bytes() {
                Ok(())
            } else {
                Err("row is not the default-constructed gap")
            }
        }
    };
    let mut modifiers = [Ok(()); GAP as usize];
    for (key, (result, &name)) in modifiers.iter_mut().zip(names).enumerate() {
        let key = key as u32;
        let Some(address) = table.element(key, definition::STRIDE) else {
            *result = Err("definition row missing");
            continue;
        };
        let words = read::<[u8; 8]>(memory, address + definition::INDEX)
            .ok_or("definition index/token unreadable")?;
        let index = u32::from_le_bytes(words[..4].try_into().unwrap());
        let token = u32::from_le_bytes(words[4..].try_into().unwrap());
        if index != key || token == 0 {
            *result = Err("definition index/token inconsistent");
        } else if !spells(token, name)? {
            *result = Err("definition token spells a different script name");
        }
    }
    let static_token_maximum = witness.static_maximum();
    let mut tokens = [Ok(()); TOKENS.len()];
    for (result, &token) in tokens.iter_mut().zip(TOKENS) {
        match spelling(token) {
            Err(reason) => *result = Err(reason),
            Ok(_) if token.id() > static_token_maximum => {
                *result = Err("exceeds the static token maximum");
            }
            Ok(name) if !spells(token.id(), name)? => {
                *result = Err("token spells a different name");
            }
            Ok(_) => {}
        }
    }
    cpdx_lexer::unchanged(memory, base, witness)?;
    if definition::table(memory, base)? != table {
        return Err("modifier definition table changed during layout check");
    }
    Ok(Report {
        static_token_maximum,
        gap,
        modifiers,
        tokens,
    })
}

pub fn longest_name() -> usize {
    let names = modifier_names().map_or(&[][..], |names| names);
    names
        .iter()
        .map(|name| name.len())
        .chain(TOKENS.iter().filter_map(|&token| spelling(token).ok()).map(str::len))
        .max()
        .unwrap_or(0)
}

fn spelling(token: FixedToken) -> Result<&'static str, &'static str> {
    crate::executable_tables::keywords()
        .map_err(|_| token.unproven())?
        .fixed(token)
}

fn gap_bytes() -> [u8; definition::STRIDE] {
    let mut bytes = [0; definition::STRIDE];
    for string in [
        definition::NAME_KEY,
        definition::POSTFIX_KEY,
        definition::ARGUMENT,
    ] {
        let at = string + msvc_string::CAPACITY;
        bytes[at..at + 8].copy_from_slice(&msvc_string::INLINE_CAPACITY.to_le_bytes());
    }
    bytes[definition::CATEGORY_MASK..definition::CATEGORY_MASK + 4]
        .copy_from_slice(&u32::MAX.to_le_bytes());
    bytes
}
