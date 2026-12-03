use crate::bits::{Bytes, Out};
use crate::ids::Key;
use crate::keys::{unzig128, zig128};
use crate::refused::Refused;

pub const FACT_TABLE: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Fact {
    Number(i64),
    Text(String),
    Bytes(Vec<u8>),
    None,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct FactTable {
    pub columns: Vec<String>,
    pub rows: Vec<(Key, Vec<Fact>)>,
}

impl FactTable {
    pub fn column(&self, name: &str) -> Option<usize> {
        self.columns.iter().position(|column| column == name)
    }

    pub fn row(&self, key: Key) -> Option<&[Fact]> {
        self.rows.iter().find(|(held, _)| *held == key).map(|(_, facts)| facts.as_slice())
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = Out::new();
        out.varint(self.columns.len() as u64);
        for column in &self.columns {
            out.blob(column.as_bytes());
        }
        out.varint(self.rows.len() as u64);
        let mut previous = 0u128;
        for (key, facts) in &self.rows {
            out.varint128(zig128(key.wrapping_sub(previous) as i128));
            previous = *key;
            debug_assert!(facts.len() == self.columns.len(), "every fact row holds one fact per column");
            for fact in facts {
                match fact {
                    Fact::None => out.u8(0),
                    Fact::Number(value) => {
                        out.u8(1);
                        out.zigzag(*value);
                    }
                    Fact::Text(text) => {
                        out.u8(2);
                        out.blob(text.as_bytes());
                    }
                    Fact::Bytes(bytes) => {
                        out.u8(3);
                        out.blob(bytes);
                    }
                }
            }
        }
        out.bytes
    }

    pub fn decode(raw: &[u8]) -> Result<FactTable, Refused> {
        let bad = |detail: &'static str| Refused::damaged("a fact table", detail);
        let mut bytes = Bytes::new(raw);
        let count = bytes.count()?;
        let mut columns = Vec::with_capacity(count.min(bytes.remaining()));
        for _ in 0..count {
            columns.push(String::from_utf8(bytes.blob()?.to_vec()).map_err(|_| bad("names a column in text that is not UTF-8"))?);
        }
        let count = bytes.count()?;
        let mut rows = Vec::with_capacity(count.min(bytes.remaining()));
        let mut previous = 0u128;
        for _ in 0..count {
            previous = previous.wrapping_add(unzig128(bytes.varint128()?) as u128);
            let mut facts = Vec::with_capacity(columns.len());
            for _ in 0..columns.len() {
                facts.push(match bytes.u8()? {
                    0 => Fact::None,
                    1 => Fact::Number(bytes.zigzag()?),
                    2 => Fact::Text(String::from_utf8(bytes.blob()?.to_vec()).map_err(|_| bad("holds text that is not UTF-8"))?),
                    3 => Fact::Bytes(bytes.blob()?.to_vec()),
                    _ => return Err(bad("holds an unknown kind of fact")),
                });
            }
            rows.push((previous, facts));
        }
        bytes.finish("a fact table")?;
        Ok(FactTable { columns, rows })
    }
}
