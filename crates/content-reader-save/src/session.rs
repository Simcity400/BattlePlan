
use std::io;

use super::{Decimal, GameDate, block, bytes, field, integer, invalid, required_bytes, scalar};
use content_reader_parser::parser::Item;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pack {
    pub speed: Option<i32>,
    pub threat_sources: Option<Vec<ThreatSource>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreatSource {
    pub ordinal: u32,
    pub tag: Option<Vec<u8>>,
    pub target: Option<Vec<u8>>,
    pub threat: Decimal,
    pub final_threat: Decimal,
    pub daily: Decimal,
    pub date: GameDate,
    pub label: Option<Vec<u8>>,
    pub extra_keys: Vec<Vec<u8>>,
}

pub fn parse(items: &[Item]) -> io::Result<Pack> {
    let speed = field(items, b"speed")?
        .map(|value| integer_word(scalar(value)?))
        .transpose()?;
    let threat_sources = field(items, b"threat")?
        .map(|value| {
            let mut sources = Vec::new();
            for item in block(value)? {
                if item.key.as_deref() != Some(b"threat") {
                    return Err(invalid("world threat block holds a non-threat entry"));
                }
                let fields = block(&item.value)?;
                sources.push(ThreatSource {
                    ordinal: u32::try_from(sources.len())
                        .map_err(|_| invalid("saved threat source count exceeds u32"))?,
                    tag: bytes(fields, b"tag")?,
                    target: bytes(fields, b"target")?,
                    threat: Decimal::parse(&required_bytes(fields, b"threat")?)?,
                    final_threat: Decimal::parse(&required_bytes(fields, b"final_threat")?)?,
                    daily: Decimal::parse(&required_bytes(fields, b"daily")?)?,
                    date: GameDate::parse(&required_bytes(fields, b"date")?)?,
                    label: bytes(fields, b"label")?,
                    extra_keys: fields
                        .iter()
                        .filter_map(|field| field.key.clone())
                        .filter(|key| {
                            !matches!(
                                key.as_slice(),
                                b"tag"
                                    | b"target"
                                    | b"threat"
                                    | b"final_threat"
                                    | b"daily"
                                    | b"date"
                                    | b"label"
                            )
                        })
                        .collect(),
                });
            }
            Ok(sources)
        })
        .transpose()?;
    Ok(Pack {
        speed,
        threat_sources,
    })
}

fn integer_word(bytes: &[u8]) -> io::Result<i32> {
    if matches!(bytes, b"yes" | b"no") {
        return Err(invalid("saved speed is a boolean, not an integer index"));
    }
    integer(bytes)
}
