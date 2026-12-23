
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Country { capital: Option<u32> },
    State(u32),
    Province(u32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub secondary: String,
    pub display: String,
    pub target: Target,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Fold<'a> {
    table: Option<&'a BTreeMap<u32, u8>>,
}

pub(crate) const UNFOLDED_QUERY: &str = "the query holds a letter outside ASCII, and the \
     game's accent folding table is withheld";
pub const UNFOLDED_NAMES: &str = "names holding letters outside ASCII are left out of \
     the results, as the game's accent folding table is withheld";

impl<'a> Fold<'a> {
    pub fn with_table(table: &'a BTreeMap<u32, u8>) -> Self {
        Self { table: Some(table) }
    }

    pub fn apply(&self, text: &str) -> Option<Vec<u8>> {
        let mut out = Vec::with_capacity(text.len());
        for ch in text.chars() {
            if ch.is_ascii() {
                out.push(ch.to_ascii_lowercase() as u8);
                continue;
            }
            match self.table.map(|table| table.get(&u32::from(ch))) {
                Some(Some(&letter)) => out.push(letter.to_ascii_lowercase()),
                Some(None) => {
                    let mut bytes = [0; 4];
                    out.extend_from_slice(ch.encode_utf8(&mut bytes).as_bytes());
                }
                None if ch.is_alphabetic() => return None,
                None => {
                    let mut bytes = [0; 4];
                    out.extend_from_slice(ch.encode_utf8(&mut bytes).as_bytes());
                }
            }
        }
        Some(out)
    }
}

struct Folded {
    entry: usize,
    name: Vec<u8>,
    secondary: Vec<u8>,
}

#[derive(Default)]
pub struct Index {
    entries: Vec<Entry>,
    folded: Vec<Folded>,
    pub unfolded: usize,
}

pub type Found<'i> = Result<Vec<&'i Entry>, &'static str>;

impl Index {
    pub fn build(entries: Vec<Entry>, fold: Fold<'_>) -> Self {
        let mut unfolded = 0;
        let folded = entries
            .iter()
            .enumerate()
            .filter_map(|(entry, value)| {
                let folded = fold
                    .apply(&value.name)
                    .zip(fold.apply(&value.secondary))
                    .map(|(name, secondary)| Folded {
                        entry,
                        name,
                        secondary,
                    });
                if folded.is_none() {
                    unfolded += 1;
                }
                folded
            })
            .collect();
        Self {
            entries,
            folded,
            unfolded,
        }
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn search(&self, query: &str, fold: Fold<'_>) -> Found<'_> {
        let long_enough =
            query.len() >= 2 || (query.len() == 1 && query.bytes().all(|b| b.is_ascii_digit()));
        if !long_enough {
            return Ok(Vec::new());
        }
        let needle = fold.apply(query).ok_or(UNFOLDED_QUERY)?;
        let mut found: Vec<(usize, usize)> = self
            .folded
            .iter()
            .filter_map(|entry| {
                let at = position(&entry.name, &needle)
                    .or_else(|| position(&entry.secondary, &needle))?;
                Some((at, entry.entry))
            })
            .collect();
        found.sort_by_key(|&(at, _)| at);
        Ok(found
            .into_iter()
            .map(|(_, entry)| &self.entries[entry])
            .collect())
    }
}

fn position(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}
