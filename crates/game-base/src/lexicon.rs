use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

pub type Spellings = BTreeMap<Vec<u8>, Result<u32, String>>;

pub fn spellings<'r>(rows: impl IntoIterator<Item = (u32, &'r [u8])>) -> Spellings {
    let mut names = Spellings::new();
    for (token, literal) in rows {
        match names.entry(literal.to_ascii_lowercase()) {
            Entry::Vacant(entry) => {
                entry.insert(Ok(token));
            }
            Entry::Occupied(mut entry) => {
                *entry.get_mut() = Err(format!("{} names several lexer tokens", String::from_utf8_lossy(literal)));
            }
        }
    }
    names
}

pub fn token_of(spellings: &Spellings, name: &[u8]) -> Result<Option<u32>, String> {
    spellings.get(&name.to_ascii_lowercase()).map(|found| found.clone().map(Some)).unwrap_or(Ok(None))
}
